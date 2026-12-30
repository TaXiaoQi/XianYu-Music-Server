//! 在线精排（LR 融合 + MMR 多样性 + 艺术家上限 + 探索槽位）、查询词扩展与 A/B 分桶（纯函数）。

use super::*;
use crate::recommend::domain::{Candidate, DailyProfile, ScoreContext, ScoredItem, ARTIST_CAP};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// 预计算候选间相似度矩阵（n≤300 → 仅 n² 个浮点，MMR 内层只做 O(1) 查表，避免 O(L·N·S·K) 重复嵌套计算）
fn build_similarity_matrix(
    unique: &[RankedEntry],
    neighbors: &HashMap<String, Vec<(String, f32)>>,
) -> Vec<f32> {
    let n = unique.len();
    let mut mat = vec![0.0_f32; n * n];
    for i in 0..n {
        mat[i * n + i] = 1.0;
    }
    let top_sets: Vec<HashMap<&str, f32>> = unique
        .iter()
        .map(|e| {
            let mut m = HashMap::new();
            if let Some(ns) = neighbors.get(&e.item.candidate.song_key) {
                for (k, s) in ns.iter().take(12) {
                    m.insert(k.as_str(), *s);
                }
            }
            m
        })
        .collect();
    for i in 0..n {
        let ai = &unique[i].item.candidate.normalized_artist;
        for j in (i + 1)..n {
            let aj = &unique[j].item.candidate.normalized_artist;
            let sim = if !ai.is_empty() && ai == aj {
                1.0
            } else {
                let (ma, mb) = (&top_sets[i], &top_sets[j]);
                if ma.is_empty() || mb.is_empty() {
                    0.0
                } else {
                    let mut acc = 0.0_f32;
                    for (k, s) in ma {
                        if mb.contains_key(k) {
                            acc += *s;
                        }
                    }
                    (acc as f64 / ma.len().max(mb.len()).max(1) as f64) as f32
                }
            };
            mat[i * n + j] = sim;
            mat[j * n + i] = sim;
        }
    }
    mat
}

struct RankedEntry {
    item: ScoredItem,
    feats: [f64; FEATURE_DIM],
}

pub fn rank_treatment(
    candidates: Vec<Candidate>,
    ctx: &ScoreContext,
    snap: &EngineSnapshot,
    ciyuanxi_id: &str,
    limit: usize,
) -> (Vec<ScoredItem>, usize, usize) {
    let total_in = candidates.len();
    let empty_user = UserPrecompute::default();
    let user = snap.users.get(ciyuanxi_id).unwrap_or(&empty_user);
    let model = &snap.model;

    let mut scored: Vec<RankedEntry> = Vec::new();
    for c in candidates {
        let Some(bp) = ctx.base_parts(&c) else {
            continue;
        };
        let cf_item = user
            .cf_song_scores
            .get(&bp.candidate.song_key)
            .copied()
            .unwrap_or(0.0) as f64;
        let cf_artist = user
            .cf_artist_scores
            .get(&bp.candidate.normalized_artist)
            .copied()
            .unwrap_or(0.0) as f64;
        let fat_raw = user
            .fatigue
            .get(&bp.candidate.song_key)
            .copied()
            .unwrap_or(0)
            .min(3) as f64;
        let fat_norm = fat_raw / 3.0;
        let x = feature_vec(&bp, cf_item, cf_artist, fat_norm);
        let r2 = rule_v2_score(&x, bp.new_release_aff);
        let score = if model.alpha > 0.0 {
            (model.alpha * sigmoid(dot(&model.weights, &x)) + (1.0 - model.alpha) * r2)
                .clamp(0.0, 1.0)
        } else {
            r2
        };
        let mut reason = bp.reason;
        if cf_item >= 0.35 && reason == "为你推荐" {
            reason = "和你口味相近的听众也在听".to_string();
        } else if cf_artist >= 0.45 && reason == "为你推荐" {
            reason = "根据你常听的歌手发现相似歌手".to_string();
        }
        scored.push(RankedEntry {
            item: ScoredItem {
                candidate: bp.candidate,
                score,
                reason,
            },
            feats: x,
        });
    }
    let excluded = total_in - scored.len();

    scored.sort_by(|a, b| {
        b.item
            .score
            .partial_cmp(&a.item.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                tie_hash(&a.item.candidate.song_key, ctx.daily_seed)
                    .cmp(&tie_hash(&b.item.candidate.song_key, ctx.daily_seed))
            })
    });

    let before_dedup = scored.len();
    let mut seen: HashSet<String> = HashSet::with_capacity(scored.len());
    let mut unique: Vec<RankedEntry> = Vec::with_capacity(scored.len());
    for s in scored {
        if seen.insert(s.item.candidate.song_key.clone()) {
            unique.push(s);
        }
    }
    let duplicates = before_dedup - unique.len();
    if limit == 0 || unique.is_empty() {
        return (Vec::new(), excluded, duplicates);
    }

    let explore_slots = ((limit as f64) * EXPLORATION_RATIO).round() as usize;
    let main_target = limit.saturating_sub(explore_slots);
    let mut selected_idx: Vec<usize> = Vec::with_capacity(limit);
    let mut used = vec![false; unique.len()];
    let mut artist_counts: HashMap<String, usize> = HashMap::new();
    let sims = build_similarity_matrix(&unique, &snap.cooc.item_neighbors);
    let n_unique = unique.len();

    let try_pick_mmr = |count_needed: usize,
                        enforce_cap: bool,
                        used: &mut Vec<bool>,
                        selected_idx: &mut Vec<usize>,
                        artist_counts: &mut HashMap<String, usize>| {
        for _ in 0..count_needed {
            if selected_idx.len() >= limit {
                break;
            }
            let mut best: Option<(usize, f64)> = None;
            for (i, e) in unique.iter().enumerate() {
                if used[i] {
                    continue;
                }
                let art = &e.item.candidate.normalized_artist;
                if enforce_cap
                    && !art.is_empty()
                    && artist_counts.get(art).copied().unwrap_or(0) >= ARTIST_CAP
                {
                    continue;
                }
                let mut max_sim = 0.0_f64;
                for &si in selected_idx.iter() {
                    let sim = sims[i * n_unique + si] as f64;
                    if sim > max_sim {
                        max_sim = sim;
                    }
                }
                let mmr = MMR_LAMBDA * e.item.score - (1.0 - MMR_LAMBDA) * max_sim;
                if best.map(|(_, bs)| mmr > bs).unwrap_or(true) {
                    best = Some((i, mmr));
                }
            }
            if let Some((i, _)) = best {
                used[i] = true;
                let art = unique[i].item.candidate.normalized_artist.clone();
                if !art.is_empty() {
                    *artist_counts.entry(art).or_insert(0) += 1;
                }
                selected_idx.push(i);
            } else {
                break;
            }
        }
    };

    let remaining_first = main_target.saturating_sub(selected_idx.len());
    try_pick_mmr(
        remaining_first,
        true,
        &mut used,
        &mut selected_idx,
        &mut artist_counts,
    );
    if selected_idx.len() < main_target {
        try_pick_mmr(
            main_target - selected_idx.len(),
            false,
            &mut used,
            &mut selected_idx,
            &mut artist_counts,
        );
    }

    // 探索槽位：偏向非本端高热高亲和 + 有 CF/流行/新鲜度的惊喜候选（种子固定保证当天稳定）
    let mut explore_order: Vec<usize> = (0..unique.len()).filter(|&i| !used[i]).collect();
    explore_order.sort_by(|&a, &b| {
        let ea = &unique[a];
        let eb = &unique[b];
        let score_of = |e: &RankedEntry| {
            0.40 * e.feats[6] + 0.25 * e.feats[4] + 0.20 * e.feats[5] + 0.15 * (1.0 - e.feats[2])
        };
        score_of(eb)
            .partial_cmp(&score_of(ea))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                tie_hash(&ea.item.candidate.song_key, ctx.daily_seed)
                    .cmp(&tie_hash(&eb.item.candidate.song_key, ctx.daily_seed))
            })
    });
    let explore_taken = explore_order
        .into_iter()
        .take(explore_slots)
        .collect::<Vec<usize>>();
    for i in explore_taken {
        used[i] = true;
        let art = unique[i].item.candidate.normalized_artist.clone();
        if !art.is_empty() {
            *artist_counts.entry(art).or_insert(0) += 1;
        }
        selected_idx.push(i);
    }
    if selected_idx.len() < limit {
        // 顺序按现有得分顺序补足
        let mut leftovers: Vec<usize> = (0..unique.len()).filter(|&i| !used[i]).collect();
        leftovers.sort_by(|&a, &b| {
            unique[b]
                .item
                .score
                .partial_cmp(&unique[a].item.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for i in leftovers {
            if selected_idx.len() >= limit {
                break;
            }
            selected_idx.push(i);
        }
    }

    // 探索槽追加在尾部以保留高分主推荐在前，同时首轮重排按 λ 全局顺序已基本稳定
    let out: Vec<ScoredItem> = selected_idx
        .into_iter()
        .map(|i| unique[i].item.clone())
        .collect();
    (out, excluded, duplicates)
}

pub fn expand_algorithm_queries(
    algo: &mut Value,
    snap: &EngineSnapshot,
    ciyuanxi_id: &str,
    profile: &DailyProfile,
) {
    let mut extra_obj = json!({ "cf_ready": false });
    if snap.built_at > 0 {
        if let Some(pool_user) = snap.users.get(ciyuanxi_id) {
            let preview: Vec<Value> = pool_user
                .pool
                .iter()
                .take(POOL_PREVIEW_N)
                .map(|p| {
                    json!({
                        "song_name": p.title,
                        "singer": p.artist,
                        "song_key": p.song_key,
                        "recall_score": (p.score * 1000.0).round() / 1000.0,
                        "recall": p.recall,
                        "reason": p.reason,
                    })
                })
                .collect();
            extra_obj["precomputed_pool"] = Value::Array(preview);
            extra_obj["pool_size"] = json!(pool_user.pool.len());
        }
        extra_obj["cf_ready"] = json!(true);
        extra_obj["generation"] = json!(snap.generation);

        // 收集用户已存在的查询词，避免重复
        let mut existing_queries: HashSet<String> = HashSet::new();
        if let Some(arr) = algo.get("strategies").and_then(|v| v.as_array()) {
            for st in arr {
                if let Some(qs) = st.get("queries").and_then(|v| v.as_array()) {
                    for q in qs {
                        if let Some(s) = q.as_str() {
                            existing_queries.insert(s.trim().to_string());
                        }
                    }
                }
            }
        }

        let mut cf_artists: Vec<String> = Vec::new();
        let mut artist_acc: HashMap<String, f32> = HashMap::new();
        if let Some(tops) = snap.cooc.user_top_artists.get(ciyuanxi_id) {
            for (na, aff) in tops.iter().take(8) {
                if let Some(nbrs) = snap.cooc.artist_neighbors.get(na) {
                    for (nn, sim) in nbrs {
                        *artist_acc.entry(nn.clone()).or_insert(0.0) += aff * sim;
                    }
                }
            }
        }
        let mut alist: Vec<(String, f32)> = artist_acc.into_iter().collect();
        alist.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        for (na, _) in alist {
            let disp = snap
                .cooc
                .artist_display
                .get(&na)
                .cloned()
                .unwrap_or(na.clone());
            if existing_queries.contains(&disp) || cf_artists.len() >= 2 {
                continue;
            }
            existing_queries.insert(disp.clone());
            cf_artists.push(disp);
        }

        // 邻居歌曲（排除用户已会/已在查询里的歌）
        let top_user_keys: HashSet<String> = profile
            .top_songs
            .iter()
            .map(|(t, a, _)| song_key_of(t, a))
            .collect();
        let mut song_acc: HashMap<String, f32> = HashMap::new();
        if let Some(tops) = snap.cooc.user_top_songs.get(ciyuanxi_id) {
            for (sk, aff) in tops.iter().take(10) {
                if let Some(nbrs) = snap.cooc.item_neighbors.get(sk) {
                    for (nk, sim) in nbrs {
                        if top_user_keys.contains(nk) {
                            continue;
                        }
                        *song_acc.entry(nk.clone()).or_insert(0.0) += aff * sim;
                    }
                }
            }
        }
        let mut slist: Vec<(String, f32)> = song_acc.into_iter().collect();
        slist.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut cf_songs: Vec<String> = Vec::new();
        for (sk, _) in slist {
            if cf_songs.len() >= 2 {
                break;
            }
            if let Some(st) = snap.cooc.items.get(&sk) {
                let t = st.title.trim().to_string();
                if t.is_empty() || existing_queries.contains(&t) {
                    continue;
                }
                existing_queries.insert(t.clone());
                cf_songs.push(t);
            }
        }

        // 新鲜发现补充 1 个预计算池中的高探索分歌名
        let mut fresh_extra: Vec<String> = Vec::new();
        if let Some(u) = snap.users.get(ciyuanxi_id) {
            for p in &u.pool {
                if !fresh_extra.is_empty() {
                    break;
                }
                if (p.recall == "fresh" || p.recall == "popular")
                    && !existing_queries.contains(&p.title)
                {
                    existing_queries.insert(p.title.clone());
                    fresh_extra.push(p.title.clone());
                }
            }
        }

        // ── 喜欢的歌手发新歌专属召回词：优先取预计算池的 artist_release，其次用户 Top 歌手 ──
        let mut release_queries: Vec<String> = Vec::new();
        if let Some(u) = snap.users.get(ciyuanxi_id) {
            for p in &u.pool {
                if release_queries.len() >= ARTIST_RELEASE_QUERY_MAX {
                    break;
                }
                if p.recall != "artist_release" {
                    continue;
                }
                let artist_raw = p.artist.trim();
                if artist_raw.is_empty() {
                    continue;
                }
                let q = format!("{} 新歌", domain::clip_chars(artist_raw, 40));
                if existing_queries.contains(&q) {
                    continue;
                }
                existing_queries.insert(q.clone());
                release_queries.push(q);
            }
        }
        if release_queries.len() < ARTIST_RELEASE_QUERY_MAX {
            if let Some(tops) = snap.cooc.user_top_artists.get(ciyuanxi_id) {
                for (na, _) in tops.iter().take(ARTIST_RELEASE_TOP_ARTISTS) {
                    if release_queries.len() >= ARTIST_RELEASE_QUERY_MAX {
                        break;
                    }
                    let disp = snap
                        .cooc
                        .artist_display
                        .get(na)
                        .cloned()
                        .unwrap_or_else(|| na.clone());
                    if disp.trim().is_empty() {
                        continue;
                    }
                    let q = format!("{} 新歌", domain::clip_chars(disp.trim(), 40));
                    if existing_queries.contains(&q) {
                        continue;
                    }
                    existing_queries.insert(q.clone());
                    release_queries.push(q);
                }
            }
        }

        if let Some(arr) = algo.get_mut("strategies").and_then(|v| v.as_array_mut()) {
            for st in arr.iter_mut() {
                let id = st
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let additions: &[String] = match id.as_str() {
                    "artist_explore" => &cf_artists,
                    "song_recall" => &cf_songs,
                    "fresh_discover" => &fresh_extra,
                    _ => &[],
                };
                if additions.is_empty() {
                    continue;
                }
                if let Some(qs) = st.get_mut("queries").and_then(|v| v.as_array_mut()) {
                    for q in additions {
                        qs.push(json!(q));
                    }
                }
            }
            let already = arr
                .iter()
                .any(|s| s.get("id").and_then(|v| v.as_str()) == Some("artist_release"));
            if !already && !release_queries.is_empty() {
                arr.push(json!({
                    "id": "artist_release",
                    "type": "keyword_search",
                    "weight": ARTIST_RELEASE_STRATEGY_WEIGHT,
                    "queries": release_queries.clone(),
                    "reason": "你喜欢的歌手发新歌了",
                }));
            }
        }
        extra_obj["artist_release_queries"] = json!(release_queries);
        if snap.built_at > 0 {
            extra_obj["release_aware"] = json!(true);
        }
    }
    algo["rec_v2"] = extra_obj;
}

#[derive(Clone, Debug)]
pub struct GuessLikePick {
    pub song_key: String,
    pub title: String,
    pub artist: String,
    pub reason: String,
    pub recall: String,
    pub score: f64,
}

/// 猜你喜欢：在候选池内做确定性小抖动排序（保留高分优先，同时打破死板固定顺序），
/// 再按批次偏移做无重叠循环切片；配合客户端传入的 exclude 保证换一批不撞车。
pub fn pick_guess_like(
    pool: &[PoolItem],
    ciyuanxi_id: &str,
    date: &str,
    limit: usize,
    batch: u32,
    exclude: &HashSet<String>,
) -> Vec<GuessLikePick> {
    let limit = limit.clamp(1, 30);
    let mut ranked: Vec<(f64, &PoolItem)> = pool
        .iter()
        .filter(|p| !exclude.contains(&p.song_key) && !p.title.trim().is_empty())
        .map(|p| {
            let jitter = (fnv_hash_u64(
                format!("guess|{date}|{ciyuanxi_id}|{}", p.song_key).as_bytes(),
            ) % 1000) as f64
                / 1000.0;
            (p.score as f64 + 0.08 * jitter, p)
        })
        .collect();
    let n = ranked.len();
    if n == 0 {
        return Vec::new();
    }
    ranked.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.song_key.cmp(&b.1.song_key))
    });
    let start = (batch as usize)
        .wrapping_mul(limit)
        .wrapping_add((batch as usize).wrapping_div(3) * 2)
        % n;
    let take = limit.min(n);
    (0..take)
        .map(|i| {
            let p = ranked[(start + i) % n].1;
            GuessLikePick {
                song_key: p.song_key.clone(),
                title: p.title.clone(),
                artist: p.artist.clone(),
                reason: if p.reason.trim().is_empty() {
                    "猜你喜欢".to_string()
                } else {
                    p.reason.clone()
                },
                recall: p.recall.clone(),
                score: (p.score as f64 * 10000.0).round() / 10000.0,
            }
        })
        .collect()
}

pub(crate) fn bucket_of(ciyuanxi_id: &str, treatment_pct: u32) -> bool {
    if treatment_pct >= 100 {
        return true;
    }
    if treatment_pct == 0 || ciyuanxi_id.is_empty() {
        return false;
    }
    let h = fnv_hash_u64(format!("rec_ab_v2|{ciyuanxi_id}").as_bytes());
    (h % 100) < treatment_pct as u64
}

pub fn in_treatment_bucket(ciyuanxi_id: &str) -> bool {
    let pct = std::env::var("REC_TREATMENT_PCT")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(85)
        .min(100);
    bucket_of(ciyuanxi_id, pct)
}
