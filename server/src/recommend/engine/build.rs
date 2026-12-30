//! 离线快照预计算：画像统计、CF 共现、每用户候选池与训练样本组装（纯函数，无 SQL/HTTP）。

use super::*;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

pub fn build_snapshot(input: RawEngineInput) -> EngineSnapshot {
    let start = Instant::now();
    let day: i64 = 86_400;
    let now = input.now_ts.max(1);
    let win14_ts = now - 14 * day;
    let win7_ts = now - 7 * day;

    let mut user_song_counts: HashMap<String, HashMap<String, u32>> = HashMap::new();
    let mut recent_played: HashMap<String, HashSet<String>> = HashMap::new();
    let mut items: HashMap<String, ItemStat> = HashMap::new();
    let mut artist_display: HashMap<String, String> = HashMap::new();
    let mut user_artist_counts: HashMap<String, HashMap<String, u32>> = HashMap::new();

    // 目录条目先入 items（含用户没听过的新歌）：仅用于目录新鲜度/新歌召回，plays/listeners 为 0
    let mut catalog_info: HashMap<String, RawCatalogItem> = HashMap::new();
    for c in &input.catalog {
        if c.song_key.is_empty() || c.title.trim().is_empty() {
            continue;
        }
        catalog_info.insert(c.song_key.clone(), c.clone());
        items.entry(c.song_key.clone()).or_insert_with(|| ItemStat {
            title: domain::clip_chars(c.title.trim(), 200),
            artist: domain::clip_chars(c.artist.trim(), 200),
            ..Default::default()
        });
    }

    for r in &input.plays {
        if r.user.is_empty() || r.title.trim().is_empty() {
            continue;
        }
        let nt = domain::normalize_text(&r.title);
        let na = domain::normalize_text(&r.artist);
        if nt.is_empty() {
            continue;
        }
        let sk = song_key_of(&r.title, &r.artist);
        let entry = user_song_counts
            .entry(r.user.clone())
            .or_default()
            .entry(sk.clone())
            .or_insert(0);
        *entry += 1;
        if r.played_ts >= win14_ts {
            recent_played
                .entry(r.user.clone())
                .or_default()
                .insert(sk.clone());
        }
        if !na.is_empty() {
            *user_artist_counts
                .entry(r.user.clone())
                .or_default()
                .entry(na.clone())
                .or_insert(0) += 1;
            artist_display
                .entry(na)
                .or_insert_with(|| domain::clip_chars(r.artist.trim(), 200));
        }
        let st = items.entry(sk).or_insert_with(|| ItemStat {
            title: domain::clip_chars(r.title.trim(), 200),
            artist: domain::clip_chars(r.artist.trim(), 200),
            ..Default::default()
        });
        st.plays += 1;
        st.latest_ts = st.latest_ts.max(r.played_ts);
    }

    // 喜欢信号同时计入用户喜好权重与独立正样本
    for r in &input.likes {
        let nt = domain::normalize_text(&r.title);
        if nt.is_empty() {
            continue;
        }
        let sk = song_key_of(&r.title, &r.artist);
        let na = domain::normalize_text(&r.artist);
        *user_song_counts
            .entry(r.user.clone())
            .or_default()
            .entry(sk.clone())
            .or_insert(0) += 2;
        if !na.is_empty() {
            *user_artist_counts
                .entry(r.user.clone())
                .or_default()
                .entry(na.clone())
                .or_insert(0) += 2;
            artist_display
                .entry(na)
                .or_insert_with(|| domain::clip_chars(r.artist.trim(), 200));
        }
        items.entry(sk).or_insert_with(|| ItemStat {
            title: domain::clip_chars(r.title.trim(), 200),
            artist: domain::clip_chars(r.artist.trim(), 200),
            plays: 2,
            ..Default::default()
        });
    }

    // 收藏（favorites.json 快照）：独立于 daily_like，按 FAVORITE_WEIGHT 计入用户歌曲/歌手口味，
    // 并记录收藏歌手集合以确保「喜欢的歌手发新歌」召回覆盖到只收藏少播的歌手。
    let mut favorite_artists: HashMap<String, HashSet<String>> = HashMap::new();
    for f in &input.favorites {
        if f.title.trim().is_empty() {
            continue;
        }
        let nt = domain::normalize_text(&f.title);
        if nt.is_empty() {
            continue;
        }
        let sk = song_key_of(&f.title, &f.artist);
        let na = domain::normalize_text(&f.artist);
        *user_song_counts
            .entry(f.user.clone())
            .or_default()
            .entry(sk.clone())
            .or_insert(0) += FAVORITE_WEIGHT;
        if !na.is_empty() {
            *user_artist_counts
                .entry(f.user.clone())
                .or_default()
                .entry(na.clone())
                .or_insert(0) += FAVORITE_WEIGHT;
            favorite_artists
                .entry(f.user.clone())
                .or_default()
                .insert(na.clone());
            artist_display
                .entry(na)
                .or_insert_with(|| domain::clip_chars(f.artist.trim(), 200));
        }
        items.entry(sk).or_insert_with(|| ItemStat {
            title: domain::clip_chars(f.title.trim(), 200),
            artist: domain::clip_chars(f.artist.trim(), 200),
            plays: 1,
            ..Default::default()
        });
    }

    // 纯函数：歌曲新鲜度（优先真实发行时间，缺失时仅用目录首次入库年龄兜底；
    // 不再使用 play_history.latest_ts，避免把“最近有人听过的老歌”当新歌）。
    let freshness_of = |sk: &str| -> (f64, f64) {
        if let Some(c) = catalog_info.get(sk) {
            let rel = c.release_at;
            let sane = rel > 0 && rel >= now - 20 * 365 * day && rel <= now + 7 * day;
            if sane {
                let age = (now - rel).max(0) as f64 / day as f64;
                let fresh = if age <= 14.0 {
                    1.0
                } else if age <= 30.0 {
                    0.7
                } else if age <= 90.0 {
                    0.25
                } else {
                    0.0
                };
                let strength = if age <= 14.0 {
                    1.0
                } else if age <= 30.0 {
                    0.6
                } else {
                    0.0
                };
                return (fresh, strength);
            }
            let age = (now - c.first_seen_ts).max(0) as f64 / day as f64;
            let fresh = if age <= 14.0 {
                0.8
            } else if age <= 30.0 {
                0.5
            } else if age <= 90.0 {
                0.15
            } else {
                0.0
            };
            let strength = if age <= 7.0 { 0.5 } else { 0.0 };
            return (fresh, strength);
        }
        (0.0, 0.0)
    };

    // 听众数（每首歌有多少独立用户听过）
    for map in user_song_counts.values() {
        for sk in map.keys() {
            if let Some(st) = items.get_mut(sk) {
                st.listeners += 1;
            }
        }
    }

    // 喜欢权重补充到用户歌手/歌曲亲和（不重复累加播放计数）
    let mut liked_keys: HashMap<String, HashSet<String>> = HashMap::new();
    for l in &input.likes {
        let sk = song_key_of(&l.title, &l.artist);
        liked_keys.entry(l.user.clone()).or_default().insert(sk);
    }

    // 用户 Top 歌曲 / Top 歌手（对数归一到 0..1）
    let mut user_top_songs: HashMap<String, Vec<(String, f32)>> = HashMap::new();
    let mut user_song_aff: HashMap<String, HashMap<String, f32>> = HashMap::new();
    let mut user_top_artists: HashMap<String, Vec<(String, f32)>> = HashMap::new();
    let mut user_artist_aff: HashMap<String, HashMap<String, f32>> = HashMap::new();

    for (user, map) in &user_song_counts {
        let mut list: Vec<(String, f64)> = map
            .iter()
            .map(|(sk, &c)| {
                let like_bonus = if liked_keys
                    .get(user)
                    .map(|s| s.contains(sk))
                    .unwrap_or(false)
                {
                    2.0
                } else {
                    0.0
                };
                (sk.clone(), (1.0 + c as f64 + like_bonus).ln())
            })
            .collect();
        let max = list
            .iter()
            .map(|(_, v)| *v)
            .fold(0.0_f64, f64::max)
            .max(1e-6);
        list.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        list.truncate(TOP_SONGS_STORE);
        let norm: Vec<(String, f32)> = list
            .iter()
            .map(|(k, v)| (k.clone(), (v / max) as f32))
            .collect();
        user_song_aff.insert(user.clone(), norm.iter().cloned().collect());
        user_top_songs.insert(user.clone(), norm);
    }

    for (user, map) in &user_artist_counts {
        let mut list: Vec<(String, f64)> = map
            .iter()
            .map(|(a, &c)| (a.clone(), (1.0 + c as f64).ln()))
            .collect();
        let max = list
            .iter()
            .map(|(_, v)| *v)
            .fold(0.0_f64, f64::max)
            .max(1e-6);
        list.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        list.truncate(TOP_ARTISTS_STORE);
        let norm: Vec<(String, f32)> = list
            .iter()
            .map(|(k, v)| (k.clone(), (v / max) as f32))
            .collect();
        user_artist_aff.insert(user.clone(), norm.iter().cloned().collect());
        user_top_artists.insert(user.clone(), norm);
    }

    // 热度分（听众数权重更高，避免刷播放头部独大）
    let mut raw_pop: HashMap<String, f64> = HashMap::new();
    for (sk, st) in &items {
        raw_pop.insert(
            sk.clone(),
            (1.0 + st.listeners as f64).ln() * 0.7 + (1.0 + st.plays as f64).ln() * 0.3,
        );
    }
    let max_pop = raw_pop.values().cloned().fold(0.0_f64, f64::max).max(1.0);
    let pop_norm = |sk: &str| raw_pop.get(sk).copied().unwrap_or(0.0) / max_pop;

    // 不喜欢集合
    let mut user_dislikes: HashMap<String, HashSet<String>> = HashMap::new();
    for d in &input.dislikes {
        let nt = domain::normalize_text(&d.title);
        if nt.is_empty() {
            continue;
        }
        let sk = song_key_of(&d.title, &d.artist);
        user_dislikes
            .entry(d.user.clone())
            .or_default()
            .insert(sk.clone());
    }

    // 曝光疲劳（近 7 天曝光次数 - 正向行为次数，>0 即视为疲劳）
    let mut exp_map: HashMap<(String, String), i64> = HashMap::new();
    let mut pos_map: HashMap<(String, String), i64> = HashMap::new();
    let mut global_skip: HashMap<String, (i64, i64)> = HashMap::new();
    for ev in &input.events {
        if ev.song_key.is_empty() {
            continue;
        }
        if ev.created_ts >= win7_ts {
            if ev.event_type == "expose" {
                *exp_map
                    .entry((ev.user.clone(), ev.song_key.clone()))
                    .or_insert(0) += 1;
            } else if matches!(
                ev.event_type.as_str(),
                "click" | "play" | "finish" | "favorite" | "playlist"
            ) {
                *pos_map
                    .entry((ev.user.clone(), ev.song_key.clone()))
                    .or_insert(0) += 1;
            }
        }
        match ev.event_type.as_str() {
            "skip" => global_skip.entry(ev.song_key.clone()).or_insert((0, 0)).0 += 1,
            "expose" => global_skip.entry(ev.song_key.clone()).or_insert((0, 0)).1 += 1,
            _ => {}
        }
    }
    let mut fatigue_by_user: HashMap<String, HashMap<String, i64>> = HashMap::new();
    for ((u, sk), exps) in &exp_map {
        let pos = pos_map.get(&(u.clone(), sk.clone())).copied().unwrap_or(0);
        let fat = (exps - pos).max(0);
        if fat > 0 {
            fatigue_by_user
                .entry(u.clone())
                .or_default()
                .insert(sk.clone(), fat.min(5));
        }
    }

    // item-item 共现矩阵（限制每用户 Top COOC_USER_SONGS 个歌曲防 O(K^2) 爆炸）
    let mut pair_counts: HashMap<(String, String), f32> = HashMap::new();
    let mut pair_lists: Vec<(String, Vec<String>)> = Vec::new();
    for (user, list) in &user_top_songs {
        let keys: Vec<String> = list
            .iter()
            .take(COOC_USER_SONGS)
            .map(|(k, _)| k.clone())
            .collect();
        pair_lists.push((user.clone(), keys.clone()));
        for i in 0..keys.len() {
            for j in (i + 1)..keys.len() {
                let (a, b) = if keys[i] < keys[j] {
                    (keys[i].clone(), keys[j].clone())
                } else {
                    (keys[j].clone(), keys[i].clone())
                };
                *pair_counts.entry((a, b)).or_insert(0.0) += 1.0;
            }
        }
    }
    let mut pair_neighbors: HashMap<String, Vec<(String, f32)>> = HashMap::new();
    for ((a, b), cnt) in &pair_counts {
        let la = items.get(a).map(|s| s.listeners).unwrap_or(1).max(1) as f32;
        let lb = items.get(b).map(|s| s.listeners).unwrap_or(1).max(1) as f32;
        let sim = (*cnt / (la * lb).sqrt()).clamp(0.0, 1.0);
        pair_neighbors
            .entry(a.clone())
            .or_default()
            .push((b.clone(), sim));
        pair_neighbors
            .entry(b.clone())
            .or_default()
            .push((a.clone(), sim));
    }
    drop(pair_counts);
    drop(pair_lists);
    let mut item_neighbors: HashMap<String, Vec<(String, f32)>> = HashMap::new();
    for (k, mut v) in pair_neighbors {
        v.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal));
        v.truncate(COOC_TOP_NEIGHBORS);
        item_neighbors.insert(k, v);
    }

    // artist-artist 共现
    let mut artist_pair_counts: HashMap<(String, String), f32> = HashMap::new();
    let mut artist_listeners: HashMap<String, f32> = HashMap::new();
    for umap in user_artist_counts.values() {
        for a in umap.keys() {
            *artist_listeners.entry(a.clone()).or_insert(0.0) += 1.0;
        }
        let mut alist: Vec<&String> = umap.keys().collect();
        alist.sort();
        alist.truncate(20);
        for i in 0..alist.len() {
            for j in (i + 1)..alist.len() {
                *artist_pair_counts
                    .entry((alist[i].clone(), alist[j].clone()))
                    .or_insert(0.0) += 1.0;
            }
        }
    }
    let mut artist_neighbors: HashMap<String, Vec<(String, f32)>> = HashMap::new();
    for ((a, b), cnt) in &artist_pair_counts {
        let la = artist_listeners.get(a).copied().unwrap_or(1.0).max(1.0);
        let lb = artist_listeners.get(b).copied().unwrap_or(1.0).max(1.0);
        let sim = (*cnt / (la * lb).sqrt()).clamp(0.0, 1.0);
        artist_neighbors
            .entry(a.clone())
            .or_default()
            .push((b.clone(), sim));
        artist_neighbors
            .entry(b.clone())
            .or_default()
            .push((a.clone(), sim));
    }
    for v in artist_neighbors.values_mut() {
        v.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal));
        v.truncate(ARTIST_TOP_NEIGHBORS);
    }

    // 歌手热门歌曲索引（相似歌手召回用）
    let mut artist_songs_all: HashMap<String, Vec<(String, f64)>> = HashMap::new();
    for (sk, st) in &items {
        let na = domain::normalize_text(&st.artist);
        if !na.is_empty() {
            artist_songs_all
                .entry(na)
                .or_default()
                .push((sk.clone(), pop_norm(sk)));
        }
    }
    let mut artist_top_songs: HashMap<String, Vec<(String, f32)>> = HashMap::new();
    for (a, mut v) in artist_songs_all {
        v.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal));
        v.truncate(40);
        artist_top_songs.insert(
            a,
            v.into_iter()
                .map(|(k, s)| (k, (0.3 + 0.7 * s) as f32))
                .collect(),
        );
    }

    let mut popular_songs: Vec<String> = items.keys().cloned().collect();
    popular_songs.sort_by(|a, b| {
        let sa = raw_pop.get(a).copied().unwrap_or(0.0);
        let sb = raw_pop.get(b).copied().unwrap_or(0.0);
        sb.partial_cmp(&sa)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.cmp(b))
    });
    popular_songs.truncate(400);
    let mut fresh_songs: Vec<String> = items
        .iter()
        .filter(|(k, _)| freshness_of(k).0 >= 0.5)
        .map(|(k, _)| k.clone())
        .collect();
    fresh_songs.sort_by(|a, b| {
        let fa = freshness_of(a).0;
        let fb = freshness_of(b).0;
        fb.partial_cmp(&fa)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                raw_pop
                    .get(b)
                    .partial_cmp(&raw_pop.get(a))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    fresh_songs.truncate(120);

    // 近期新歌按歌手分组（喜欢的歌手发新歌召回）
    let mut release_index: HashMap<String, Vec<RawCatalogItem>> = HashMap::new();
    for c in &input.catalog {
        if c.title.trim().is_empty() {
            continue;
        }
        let na = domain::normalize_text(&c.artist);
        if na.is_empty() || freshness_of(&c.song_key).1 <= 0.0 {
            continue;
        }
        release_index.entry(na).or_default().push(c.clone());
    }
    for v in release_index.values_mut() {
        v.sort_by(|a, b| {
            let sa = freshness_of(&a.song_key).1;
            let sb = freshness_of(&b.song_key).1;
            sb.partial_cmp(&sa)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    b.hot_score
                        .partial_cmp(&a.hot_score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
    }

    // 每用户预计算候选池与 CF 分数
    let mut users: HashMap<String, UserPrecompute> = HashMap::new();
    let all_users: HashSet<String> = user_song_counts
        .keys()
        .cloned()
        .chain(recent_played.keys().cloned())
        .collect();
    let mut pool_item_total = 0usize;

    for user in &all_users {
        let dislikes = user_dislikes.get(user).cloned().unwrap_or_default();
        let known: HashSet<String> = user_song_counts
            .get(user)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        let known_artists: HashSet<String> = user_artist_counts
            .get(user)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();

        // 1) 基于用户 Top 歌曲的 CF 邻居打分
        let mut cf_raw: HashMap<String, f32> = HashMap::new();
        if let Some(top) = user_top_songs.get(user) {
            for (sk, aff) in top.iter().take(20) {
                if let Some(nbrs) = item_neighbors.get(sk) {
                    for (nk, sim) in nbrs {
                        *cf_raw.entry(nk.clone()).or_insert(0.0) += aff * sim;
                    }
                }
            }
        }
        let max_cf = cf_raw.values().cloned().fold(0.0_f32, f32::max).max(1e-6);
        let cf_song_scores: HashMap<String, f32> = cf_raw
            .iter()
            .map(|(k, v)| (k.clone(), (v / max_cf).clamp(0.0, 1.0)))
            .collect();

        // 2) 相似歌手打分（排除用户已在常听的歌手）
        let mut art_cf_raw: HashMap<String, f32> = HashMap::new();
        if let Some(top) = user_top_artists.get(user) {
            for (na, aff) in top.iter().take(8) {
                if let Some(nbrs) = artist_neighbors.get(na) {
                    for (an, sim) in nbrs {
                        if known_artists.contains(an) {
                            continue;
                        }
                        *art_cf_raw.entry(an.clone()).or_insert(0.0) += aff * sim;
                    }
                }
            }
        }
        let max_a = art_cf_raw
            .values()
            .cloned()
            .fold(0.0_f32, f32::max)
            .max(1e-6);
        let cf_artist_scores: HashMap<String, f32> = art_cf_raw
            .iter()
            .map(|(k, v)| (k.clone(), (v / max_a).clamp(0.0, 1.0)))
            .collect();

        let fresh_norm = |sk: &str| freshness_of(sk).0;

        // (score, recall, reason, is_new_to_user)
        let mut acc: HashMap<String, (f32, &'static str, String, bool)> = HashMap::new();
        for (sk, cfn) in &cf_song_scores {
            if dislikes.contains(sk) || known.contains(sk) {
                continue;
            }
            let s = (0.70 * cfn + 0.30 * pop_norm(sk) as f32).clamp(0.0, 1.0);
            acc.insert(
                sk.clone(),
                (s, "cf_item", "和你口味相近的听众也在听".to_string(), true),
            );
        }
        // 相似歌手的代表歌曲召回
        let mut art_list: Vec<(&String, &f32)> = cf_artist_scores.iter().collect();
        art_list.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap_or(std::cmp::Ordering::Equal));
        for (an, af) in art_list.into_iter().take(10) {
            if let Some(ts) = artist_top_songs.get(an) {
                for (sk, ts_score) in ts.iter().take(4) {
                    if dislikes.contains(sk) || known.contains(sk) {
                        continue;
                    }
                    let s =
                        (0.40 * af + 0.45 * ts_score + 0.15 * pop_norm(sk) as f32).clamp(0.0, 0.99);
                    acc.entry(sk.clone())
                        .and_modify(|e| {
                            if s > e.0 {
                                e.0 = s;
                                e.1 = "cf_artist";
                                e.2 = "根据你常听的歌手发现相似歌手".to_string();
                            }
                        })
                        .or_insert_with(|| {
                            (
                                s,
                                "cf_artist",
                                "根据你常听的歌手发现相似歌手".to_string(),
                                true,
                            )
                        });
                }
            }
        }
        for sk in popular_songs.iter().take(40) {
            if dislikes.contains(sk) || known.contains(sk) || acc.contains_key(sk) {
                continue;
            }
            let s = (0.65 * pop_norm(sk) as f32 + 0.20 * fresh_norm(sk) as f32).clamp(0.0, 0.85);
            acc.insert(sk.clone(), (s, "popular", "近期热门推荐".to_string(), true));
        }
        for sk in fresh_songs.iter().take(30) {
            if dislikes.contains(sk) || known.contains(sk) || acc.contains_key(sk) {
                continue;
            }
            let s = (0.45 * fresh_norm(sk) as f32 + 0.35 * pop_norm(sk) as f32).clamp(0.0, 0.85);
            acc.insert(sk.clone(), (s, "fresh", "新鲜发现".to_string(), true));
        }

        // 6) 喜欢的歌手发新歌（artist_release 专属召回）：
        // 偏好歌手来自「收藏歌手 + Top 常听歌手」合并，候选来自 catalog 近期发行/首次入库作品，
        // 排除已听、已收藏、点过不喜欢的曲目；冷启动高分保证进入每用户池前部。
        let mut artist_pref: HashMap<String, f32> = user_top_artists
            .get(user)
            .map(|list| {
                list.iter()
                    .take(ARTIST_RELEASE_TOP_ARTISTS)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if let Some(fav) = favorite_artists.get(user) {
            for na in fav {
                if let Some((_, aff)) = user_top_artists
                    .get(user)
                    .and_then(|list| list.iter().find(|(k, _)| k == na))
                {
                    artist_pref.insert(na.clone(), *aff);
                } else {
                    artist_pref.entry(na.clone()).or_insert(0.6);
                }
            }
        }
        let mut release_hits: Vec<(String, f32, String)> = Vec::new();
        for (an, aff) in &artist_pref {
            if let Some(list) = release_index.get(an) {
                for c in list.iter().take(3) {
                    let sk = &c.song_key;
                    if dislikes.contains(sk) || known.contains(sk) {
                        continue;
                    }
                    let (_, strength) = freshness_of(sk);
                    let s =
                        (0.55 * aff + 0.30 * strength as f32 + 0.15 * pop_norm(sk) as f32 + 0.30)
                            .clamp(0.0, 0.99);
                    let reason = format!(
                        "你喜欢的歌手 {} 的新歌",
                        domain::clip_chars(c.artist.trim(), 30)
                    );
                    release_hits.push((sk.clone(), s, reason));
                }
            }
        }
        release_hits.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        release_hits.truncate(ARTIST_RELEASE_POOL_MAX);
        for (sk, s, reason) in release_hits {
            // 专属召回覆盖同名低优先级条目（不复用 popular/fresh 泛化理由）
            acc.insert(sk, (s, "artist_release", reason, true));
        }

        let mut pool_list: Vec<(String, f32, &'static str, String, bool)> = acc
            .into_iter()
            .map(|(k, (s, r, reason, is_new))| (k, s, r, reason, is_new))
            .collect();
        pool_list.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| tie_hash(&a.0, now).cmp(&tie_hash(&b.0, now)))
        });
        // 新客兜底：如果全新推荐不足 40 首，允许少量重温常听曲填满最小池
        if pool_list.len() < 40 {
            let existing: HashSet<String> = pool_list.iter().map(|x| x.0.clone()).collect();
            let mut re_listen: Vec<String> = known
                .iter()
                .filter(|k| !dislikes.contains(*k) && !existing.contains(*k))
                .cloned()
                .collect();
            re_listen.sort_by(|a, b| {
                pop_norm(b)
                    .partial_cmp(&pop_norm(a))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for sk in re_listen.into_iter().take(40 - pool_list.len()) {
                pool_list.push((sk, 0.25, "relisten", "重温你常听的歌曲".to_string(), false));
            }
        }
        pool_list.truncate(POOL_TOP_N);

        let pool: Vec<PoolItem> = pool_list
            .into_iter()
            .filter_map(|(sk, s, recall, reason, _)| {
                let st = items.get(&sk)?;
                Some(PoolItem {
                    song_key: sk,
                    title: st.title.clone(),
                    artist: st.artist.clone(),
                    score: s,
                    recall: recall.to_string(),
                    reason,
                })
            })
            .collect();
        pool_item_total += pool.len();
        users.insert(
            user.clone(),
            UserPrecompute {
                pool,
                cf_song_scores,
                cf_artist_scores,
                fatigue: fatigue_by_user.get(user).cloned().unwrap_or_default(),
            },
        );
    }

    // 组装共现模型容器（供在线精排与查询扩展使用）
    let cooc = CooccurrenceModel {
        items,
        artist_display,
        item_neighbors,
        artist_neighbors,
        user_top_songs,
        user_top_artists,
    };

    // 构造训练样本（显式正负 + 曝光未播放 + 流行未播放隐式负采样）
    let mut samples: Vec<TrainSample> = Vec::new();
    let mut user_pos: HashMap<String, HashMap<String, (f64, f64)>> = HashMap::new(); // (y, weight)
    let mut user_neg: HashMap<String, HashMap<String, (f64, f64)>> = HashMap::new();

    for r in &input.plays {
        let sk = song_key_of(&r.title, &r.artist);
        let w = if r.played_ts >= win14_ts { 1.15 } else { 1.0 };
        let e = user_pos
            .entry(r.user.clone())
            .or_default()
            .entry(sk)
            .or_insert((1.0, 0.0));
        e.1 = (e.1 + w).min(8.0);
    }
    for l in &input.likes {
        let sk = song_key_of(&l.title, &l.artist);
        user_pos
            .entry(l.user.clone())
            .or_default()
            .insert(sk, (1.0, 6.0));
    }
    for f in &input.favorites {
        if f.title.trim().is_empty() {
            continue;
        }
        let sk = song_key_of(&f.title, &f.artist);
        let e = user_pos
            .entry(f.user.clone())
            .or_default()
            .entry(sk)
            .or_insert((1.0, 0.0));
        e.1 = e.1.max(4.0);
    }
    for d in &input.dislikes {
        let sk = song_key_of(&d.title, &d.artist);
        if d.title.trim().is_empty() {
            continue;
        }
        user_neg
            .entry(d.user.clone())
            .or_default()
            .insert(sk, (0.0, 4.0));
    }
    let mut event_skip: HashMap<(String, String), i64> = HashMap::new();
    let mut event_expose: HashMap<(String, String), i64> = HashMap::new();
    for ev in &input.events {
        if ev.song_key.is_empty() {
            continue;
        }
        match ev.event_type.as_str() {
            "finish" | "favorite" | "playlist" => {
                user_pos
                    .entry(ev.user.clone())
                    .or_default()
                    .insert(ev.song_key.clone(), (1.0, 5.0));
            }
            "play" | "click" => {
                let e = user_pos
                    .entry(ev.user.clone())
                    .or_default()
                    .entry(ev.song_key.clone())
                    .or_insert((1.0, 2.0));
                e.1 = (e.1 + 2.0).min(5.0);
            }
            "skip" => {
                *event_skip
                    .entry((ev.user.clone(), ev.song_key.clone()))
                    .or_insert(0) += 1;
                user_neg
                    .entry(ev.user.clone())
                    .or_default()
                    .insert(ev.song_key.clone(), (0.0, 2.0));
            }
            "expose" => {
                *event_expose
                    .entry((ev.user.clone(), ev.song_key.clone()))
                    .or_insert(0) += 1;
            }
            _ => {}
        }
    }
    for ((u, sk), exps) in &event_expose {
        let played = user_pos
            .get(u)
            .and_then(|m| m.get(sk))
            .map(|_| true)
            .unwrap_or(false);
        if !played && *exps >= 2 {
            let e = user_neg
                .entry(u.clone())
                .or_default()
                .entry(sk.clone())
                .or_insert((0.0, 0.0));
            e.1 = e.1.max(0.8);
        }
    }

    // 特征计算辅助（不依赖 BaseParts，直接组装特征数组）
    let make_train_x = |user: &str, sk: &str| -> [f64; FEATURE_DIM] {
        let st = cooc.items.get(sk);
        let na = st
            .map(|s| domain::normalize_text(&s.artist))
            .unwrap_or_default();
        let aa = user_artist_aff
            .get(user)
            .and_then(|m| m.get(&na))
            .copied()
            .unwrap_or(0.0) as f64;
        let sa = user_song_aff
            .get(user)
            .and_then(|m| m.get(sk))
            .copied()
            .unwrap_or(0.0) as f64;
        let up = users.get(user);
        let cf_item = up
            .and_then(|u| u.cf_song_scores.get(sk))
            .copied()
            .unwrap_or(0.0) as f64;
        let cf_art = up
            .and_then(|u| u.cf_artist_scores.get(&na))
            .copied()
            .unwrap_or(0.0) as f64;
        let fat = up.and_then(|u| u.fatigue.get(sk)).copied().unwrap_or(0) as f64 / 3.0;
        let fresh = freshness_of(sk).0;
        let (skips, exps) = global_skip.get(sk).copied().unwrap_or((0, 0));
        let skip_rate = if exps > 0 {
            (skips as f64 / exps as f64).min(1.0)
        } else {
            0.0
        };
        [
            1.0,
            0.5,
            aa,
            sa,
            pop_norm(sk),
            fresh,
            cf_item,
            cf_art,
            skip_rate,
            0.0,
            fat.clamp(0.0, 1.0),
        ]
    };

    let mut npos = 0usize;
    let mut nneg = 0usize;
    for (user, pos_map) in &user_pos {
        let mut pairs: Vec<(String, f64)> =
            pos_map.iter().map(|(k, (_, w))| (k.clone(), *w)).collect();
        pairs.sort_by_key(|p| tie_hash(&p.0, 17));
        for (sk, w) in pairs.into_iter().take(160) {
            samples.push(TrainSample {
                x: make_train_x(user, &sk),
                y: 1.0,
                w,
            });
            npos += 1;
        }
        // 隐式负采样：从未听过/喜欢的热门歌曲
        let known = user_song_counts.get(user);
        let mut neg_rng: u64 = fnv_hash_u64(user.as_bytes());
        let mut negs: Vec<(String, f64)> = Vec::new();
        if let Some(nm) = user_neg.get(user) {
            for (sk, (_, w)) in nm {
                negs.push((sk.clone(), *w));
            }
        }
        negs.sort_by_key(|p| tie_hash(&p.0, 31));
        for (sk, w) in negs.into_iter().take(150) {
            samples.push(TrainSample {
                x: make_train_x(user, &sk),
                y: 0.0,
                w,
            });
            nneg += 1;
        }
        let mut added_neg = 0usize;
        let target_rand = 80usize;
        let mut attempts = 0usize;
        while added_neg < target_rand && attempts < 300 {
            attempts += 1;
            let idx = (lcg_next(&mut neg_rng) % popular_songs.len().max(1) as u64) as usize;
            let Some(sk) = popular_songs.get(idx) else {
                break;
            };
            let already_known = known.map(|m| m.contains_key(sk)).unwrap_or(false);
            if already_known
                || pos_map.contains_key(sk)
                || user_neg
                    .get(user)
                    .map(|m| m.contains_key(sk))
                    .unwrap_or(false)
            {
                continue;
            }
            samples.push(TrainSample {
                x: make_train_x(user, sk),
                y: 0.0,
                w: 0.35,
            });
            added_neg += 1;
            nneg += 1;
        }
    }
    // 裁剪全局样本上限（确定性步长抽取）
    if samples.len() > MAX_TRAIN_SAMPLES {
        let ratio = samples.len() as f64 / MAX_TRAIN_SAMPLES as f64;
        let mut filtered = Vec::with_capacity(MAX_TRAIN_SAMPLES);
        for (i, s) in samples.into_iter().enumerate() {
            if ((i as f64) / ratio) >= filtered.len() as f64 {
                filtered.push(s);
            }
        }
        samples = filtered;
    }

    let can_train = npos >= MIN_TRAIN_POS && nneg >= MIN_TRAIN_NEG && !samples.is_empty();
    let model = if can_train {
        let (weights, auc) = train_logistic(&samples, 45);
        let alpha = if auc >= LR_ACTIVATE_AUC && auc.is_finite() {
            (samples.len() as f64 / 30_000.0).clamp(0.05, 0.65)
        } else {
            0.0
        };
        LinearModel {
            weights,
            alpha,
            auc,
            samples: samples.len(),
            trained_at: now,
        }
    } else {
        LinearModel::default()
    };

    let distinct_songs = cooc.items.len();
    let model_auc = model.auc;
    let model_alpha = model.alpha;
    EngineSnapshot {
        generation: 0,
        built_at: now,
        cooc,
        users,
        model,
        stats: SnapshotStats {
            users: all_users.len(),
            play_rows: input.plays.len(),
            distinct_songs,
            pool_items: pool_item_total,
            train_pos: npos,
            train_neg: nneg,
            auc: model_auc,
            alpha: model_alpha,
            build_ms: start.elapsed().as_millis() as u64,
        },
    }
}
