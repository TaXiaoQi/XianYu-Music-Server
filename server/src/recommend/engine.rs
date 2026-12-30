//! 工业级日推引擎（纯 Rust 实现，零外部框架依赖，可单线程在后台跑完训练与预计算）：
//! - 协同过滤共现：item-item 与 artist-artist 余弦相似度邻居（带听众数与流行度数据）
//! - 离线预计算：每用户个性化候选池（CF 邻居 / 相似歌手 / 热门新鲜兜底 + 排除与去重）
//! - 曝光疲劳：近 7 天被曝光但未产生播放/点击/收藏的正向次数统计
//! - 学习排序：L2 逻辑回归（类别平衡 + 隐式负样本采样），留出验证 AUC 守门，融合权重随样本量渐进放大
//! - 在线精排：CF/疲劳特征 + 模型融合分 + MMR 多样性 + 艺术家上限 + ε-greedy 探索槽位
//! - 查询词扩展：把 CF 相似歌手/邻居歌曲写入现有 3 个策略的 queries（已发布客户端无需升级自动受益）
//! - A/B 实验：按用户哈希确定性分桶，治疗组 `daily-lr-cf-v2` 对照旧规则 `daily-v1-rules`

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Instant;

use crate::recommend::domain::{
    self, BaseParts, Candidate, DailyProfile, ScoredItem, ScoreContext, ARTIST_CAP,
};

/// 与线上候选同口径的 song_key（正式构建可用；domain::song_key 仅测试构建开放）。
fn song_key_of(title: &str, artist: &str) -> String {
    domain::song_key_from_normalized(&domain::normalize_text(title), &domain::normalize_text(artist))
}

pub const MODEL_LR_CF: &str = "daily-lr-cf-v2";
pub const FEATURE_DIM: usize = 11;

const POOL_TOP_N: usize = 200;
const POOL_PREVIEW_N: usize = 40;
const COOC_TOP_NEIGHBORS: usize = 25;
const ARTIST_TOP_NEIGHBORS: usize = 15;
const COOC_USER_SONGS: usize = 100;
const TOP_SONGS_STORE: usize = 150;
const TOP_ARTISTS_STORE: usize = 30;
const LR_ACTIVATE_AUC: f64 = 0.55;
const MIN_TRAIN_POS: usize = 20;
const MIN_TRAIN_NEG: usize = 20;
const MAX_TRAIN_SAMPLES: usize = 20_000;
const EXPLORATION_RATIO: f64 = 0.12;
const MMR_LAMBDA: f64 = 0.82;

// ─── 内存快照与原子发布（预计算后台跑完一次性换指针，读侧零阻塞）────────────

#[derive(Clone, Debug, Default)]
pub struct ItemStat {
    pub title: String,
    pub artist: String,
    pub listeners: u32,
    pub plays: u32,
    pub latest_ts: i64,
}

#[derive(Clone, Debug, Default)]
pub struct CooccurrenceModel {
    pub items: HashMap<String, ItemStat>,
    pub artist_display: HashMap<String, String>,
    pub item_neighbors: HashMap<String, Vec<(String, f32)>>,
    pub artist_neighbors: HashMap<String, Vec<(String, f32)>>,
    pub user_top_songs: HashMap<String, Vec<(String, f32)>>,
    pub user_top_artists: HashMap<String, Vec<(String, f32)>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PoolItem {
    pub song_key: String,
    pub title: String,
    pub artist: String,
    pub score: f32,
    pub recall: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct UserPrecompute {
    pub pool: Vec<PoolItem>,
    pub cf_song_scores: HashMap<String, f32>,
    pub cf_artist_scores: HashMap<String, f32>,
    pub fatigue: HashMap<String, i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LinearModel {
    pub weights: Vec<f64>,
    pub alpha: f64,
    pub auc: f64,
    pub samples: usize,
    pub trained_at: i64,
}

impl Default for LinearModel {
    fn default() -> Self {
        Self { weights: vec![0.0; FEATURE_DIM], alpha: 0.0, auc: 0.0, samples: 0, trained_at: 0 }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SnapshotStats {
    pub users: usize,
    pub play_rows: usize,
    pub distinct_songs: usize,
    pub pool_items: usize,
    pub train_pos: usize,
    pub train_neg: usize,
    pub auc: f64,
    pub alpha: f64,
    pub build_ms: u64,
}

#[derive(Clone, Debug)]
pub struct EngineSnapshot {
    pub generation: u64,
    pub built_at: i64,
    pub cooc: CooccurrenceModel,
    pub users: HashMap<String, UserPrecompute>,
    pub model: LinearModel,
    pub stats: SnapshotStats,
}

impl Default for EngineSnapshot {
    fn default() -> Self {
        Self {
            generation: 0,
            built_at: 0,
            cooc: CooccurrenceModel::default(),
            users: HashMap::new(),
            model: LinearModel::default(),
            stats: SnapshotStats::default(),
        }
    }
}

static SNAPSHOT: OnceLock<RwLock<Arc<EngineSnapshot>>> = OnceLock::new();
static GENERATION: AtomicU64 = AtomicU64::new(0);

fn cell() -> &'static RwLock<Arc<EngineSnapshot>> {
    SNAPSHOT.get_or_init(|| RwLock::new(Arc::new(EngineSnapshot::default())))
}

pub fn snapshot() -> Arc<EngineSnapshot> {
    cell()
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|_| Arc::new(EngineSnapshot::default()))
}

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

pub fn publish(mut snap: EngineSnapshot) {
    let gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    snap.generation = gen;
    if let Ok(mut g) = cell().write() {
        *g = Arc::new(snap);
    }
}

// ─── 原始输入数据（由 repo 一次性拉入内存后转交纯函数计算）───────────────────

#[derive(Clone, Debug)]
pub struct RawPlayRow {
    pub user: String,
    pub title: String,
    pub artist: String,
    pub played_ts: i64,
}

#[derive(Clone, Debug)]
pub struct RawEventRow {
    pub user: String,
    pub song_key: String,
    pub event_type: String,
    pub created_ts: i64,
}

#[derive(Clone, Debug)]
pub struct RawUserSongRow {
    pub user: String,
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Debug, Default)]
pub struct RawEngineInput {
    pub plays: Vec<RawPlayRow>,
    pub events: Vec<RawEventRow>,
    pub likes: Vec<RawUserSongRow>,
    pub dislikes: Vec<RawUserSongRow>,
    pub now_ts: i64,
}

// ─── 特征向量与打分公式 ───────────────────────────────────────────────────

/// 11 维特征：[bias, source_quality, artist_aff, song_aff, popularity, freshness, cf_item, cf_artist, skip_rate, dislike_rate, fatigue_norm]
fn feature_vec(bp: &BaseParts, cf_item: f64, cf_artist: f64, fatigue_norm: f64) -> [f64; FEATURE_DIM] {
    [
        1.0,
        bp.source_quality.clamp(0.0, 1.0),
        bp.artist_aff.clamp(0.0, 1.0),
        bp.song_aff.clamp(0.0, 1.0),
        bp.popularity.clamp(0.0, 1.0),
        bp.freshness.clamp(0.0, 1.0),
        cf_item.clamp(0.0, 1.0),
        cf_artist.clamp(0.0, 1.0),
        bp.skip_rate.clamp(0.0, 1.0),
        bp.dislike_rate.clamp(0.0, 1.0),
        fatigue_norm.clamp(0.0, 1.0),
    ]
}

fn rule_v2_score(x: &[f64; FEATURE_DIM]) -> f64 {
    (0.26 * x[1]
        + 0.20 * x[2]
        + 0.10 * x[3]
        + 0.13 * x[4]
        + 0.06 * x[5]
        + 0.16 * x[6]
        + 0.08 * x[7]
        - 0.15 * x[8]
        - 0.35 * x[9]
        - 0.16 * x[10])
        .clamp(0.0, 1.0)
}

fn sigmoid(z: f64) -> f64 {
    if z >= 0.0 {
        1.0 / (1.0 + (-z).exp())
    } else {
        let e = z.exp();
        e / (1.0 + e)
    }
}

fn dot(w: &[f64], x: &[f64; FEATURE_DIM]) -> f64 {
    w.iter().zip(x.iter()).map(|(a, b)| a * b).sum()
}

fn fnv_hash_u64(input: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in input {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn tie_hash(song_key: &str, seed: i64) -> u64 {
    fnv_hash_u64(format!("{song_key}|{seed}").as_bytes())
}

// ─── 学习排序：L2 逻辑回归 + holdout AUC 守门 ─────────────────────────────

#[derive(Clone, Debug)]
pub struct TrainSample {
    pub x: [f64; FEATURE_DIM],
    pub y: f64,
    pub w: f64,
}

pub fn compute_auc(pairs: &mut [(f64, f64)]) -> f64 {
    // (score, label)
    pairs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let n_pos: f64 = pairs.iter().map(|(_, y)| *y).sum();
    let total: f64 = pairs.len() as f64;
    let n_neg = total - n_pos;
    if n_pos <= 0.0 || n_neg <= 0.0 {
        return 0.5;
    }
    // Mann-Whitney 秩和（并列分数取平均秩）
    let mut rank_sum = 0.0;
    let mut i = 0;
    while i < pairs.len() {
        let mut j = i + 1;
        while j < pairs.len() && (pairs[j].0 - pairs[i].0).abs() < 1e-12 {
            j += 1;
        }
        let avg_rank = ((i + 1 + j) as f64) / 2.0;
        for r in i..j {
            rank_sum += pairs[r].1 * avg_rank;
        }
        i = j;
    }
    ((rank_sum - n_pos * (n_pos + 1.0) / 2.0) / (n_pos * n_neg)).clamp(0.0, 1.0)
}

pub fn train_logistic(samples: &[TrainSample], epochs: usize) -> (Vec<f64>, f64) {
    let mut w = vec![0.0_f64; FEATURE_DIM];
    if samples.is_empty() {
        return (w, 0.5);
    }
    // 固定种子确定性切分：每 7 条抽 1 条做 holdout
    let mut train_idx = Vec::with_capacity(samples.len());
    let mut hold_idx = Vec::new();
    for i in 0..samples.len() {
        if samples.len() >= 80 && i % 7 == 3 {
            hold_idx.push(i);
        } else {
            train_idx.push(i);
        }
    }
    let pos_mass: f64 = train_idx.iter().map(|&i| samples[i].y * samples[i].w).sum();
    let neg_mass: f64 = train_idx.iter().map(|&i| (1.0 - samples[i].y) * samples[i].w).sum();
    if pos_mass <= 0.0 || neg_mass <= 0.0 {
        return (w, 0.5);
    }
    let pos_w = (pos_mass + neg_mass) / (2.0 * pos_mass);
    let neg_w = (pos_mass + neg_mass) / (2.0 * neg_mass);

    let mut lcg: u64 = 0x9e3779b97f4a7c15;
    for ep in 0..epochs {
        let lr = 0.09 / (1.0 + ep as f64 * 0.06);
        let lambda = 0.015;
        let n_train = train_idx.len().max(1) as f64;
        // Fisher-Yates 确定性 shuffle
        for i in (1..train_idx.len()).rev() {
            lcg = lcg.wrapping_mul(6364136223846793005).wrapping_add(1);
            let j = (lcg % ((i + 1) as u64)) as usize;
            train_idx.swap(i, j);
        }
        for &idx in &train_idx {
            let s = &samples[idx];
            let weight = s.w * if s.y > 0.5 { pos_w } else { neg_w };
            let p = sigmoid(dot(&w, &s.x));
            let err = (p - s.y) * weight;
            for k in 0..FEATURE_DIM {
                let reg = if k == 0 { 0.0 } else { lambda * w[k] / n_train };
                w[k] -= lr * (err * s.x[k] + reg);
            }
        }
    }

    let eval_idx = if hold_idx.is_empty() { train_idx } else { hold_idx };
    let mut pairs: Vec<(f64, f64)> = eval_idx
        .iter()
        .map(|&i| (sigmoid(dot(&w, &samples[i].x)), samples[i].y))
        .collect();
    let auc = compute_auc(&mut pairs);
    (w, auc)
}

// ─── 预计算主过程（纯内存计算，由调用方放进 spawn_blocking）────────────────

fn lcg_next(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *state
}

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
            recent_played.entry(r.user.clone()).or_default().insert(sk.clone());
        }
        if !na.is_empty() {
            *user_artist_counts
                .entry(r.user.clone())
                .or_default()
                .entry(na.clone())
                .or_insert(0) += 1;
            artist_display.entry(na).or_insert_with(|| domain::clip_chars(r.artist.trim(), 200));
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
        *user_song_counts.entry(r.user.clone()).or_default().entry(sk.clone()).or_insert(0) += 2;
        if !na.is_empty() {
            *user_artist_counts.entry(r.user.clone()).or_default().entry(na.clone()).or_insert(0) += 2;
            artist_display.entry(na).or_insert_with(|| domain::clip_chars(r.artist.trim(), 200));
        }
        items.entry(sk).or_insert_with(|| ItemStat {
            title: domain::clip_chars(r.title.trim(), 200),
            artist: domain::clip_chars(r.artist.trim(), 200),
            plays: 2,
            ..Default::default()
        });
    }

    // 听众数（每首歌有多少独立用户听过）
    for map in user_song_counts.values() {
        for (sk, _) in map {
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
                let like_bonus = if liked_keys.get(user).map(|s| s.contains(sk)).unwrap_or(false) {
                    2.0
                } else {
                    0.0
                };
                (sk.clone(), (1.0 + c as f64 + like_bonus).ln())
            })
            .collect();
        let max = list.iter().map(|(_, v)| *v).fold(0.0_f64, f64::max).max(1e-6);
        list.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        list.truncate(TOP_SONGS_STORE);
        let norm: Vec<(String, f32)> = list.iter().map(|(k, v)| (k.clone(), (v / max) as f32)).collect();
        user_song_aff.insert(user.clone(), norm.iter().cloned().collect());
        user_top_songs.insert(user.clone(), norm);
    }

    for (user, map) in &user_artist_counts {
        let mut list: Vec<(String, f64)> = map
            .iter()
            .map(|(a, &c)| (a.clone(), (1.0 + c as f64).ln()))
            .collect();
        let max = list.iter().map(|(_, v)| *v).fold(0.0_f64, f64::max).max(1e-6);
        list.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        list.truncate(TOP_ARTISTS_STORE);
        let norm: Vec<(String, f32)> = list.iter().map(|(k, v)| (k.clone(), (v / max) as f32)).collect();
        user_artist_aff.insert(user.clone(), norm.iter().cloned().collect());
        user_top_artists.insert(user.clone(), norm);
    }

    // 热度分（听众数权重更高，避免刷播放头部独大）
    let mut raw_pop: HashMap<String, f64> = HashMap::new();
    for (sk, st) in &items {
        raw_pop.insert(sk.clone(), (1.0 + st.listeners as f64).ln() * 0.7 + (1.0 + st.plays as f64).ln() * 0.3);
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
        user_dislikes.entry(d.user.clone()).or_default().insert(sk.clone());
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
                *exp_map.entry((ev.user.clone(), ev.song_key.clone())).or_insert(0) += 1;
            } else if matches!(ev.event_type.as_str(), "click" | "play" | "finish" | "favorite" | "playlist") {
                *pos_map.entry((ev.user.clone(), ev.song_key.clone())).or_insert(0) += 1;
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
            fatigue_by_user.entry(u.clone()).or_default().insert(sk.clone(), fat.min(5));
        }
    }

    // item-item 共现矩阵（限制每用户 Top COOC_USER_SONGS 个歌曲防 O(K^2) 爆炸）
    let mut pair_counts: HashMap<(String, String), f32> = HashMap::new();
    let mut pair_lists: Vec<(String, Vec<String>)> = Vec::new();
    for (user, list) in &user_top_songs {
        let keys: Vec<String> = list.iter().take(COOC_USER_SONGS).map(|(k, _)| k.clone()).collect();
        pair_lists.push((user.clone(), keys.clone()));
        for i in 0..keys.len() {
            for j in (i + 1)..keys.len() {
                let (a, b) = if keys[i] < keys[j] { (keys[i].clone(), keys[j].clone()) } else { (keys[j].clone(), keys[i].clone()) };
                *pair_counts.entry((a, b)).or_insert(0.0) += 1.0;
            }
        }
    }
    let mut pair_neighbors: HashMap<String, Vec<(String, f32)>> = HashMap::new();
    for ((a, b), cnt) in &pair_counts {
        let la = items.get(a).map(|s| s.listeners).unwrap_or(1).max(1) as f32;
        let lb = items.get(b).map(|s| s.listeners).unwrap_or(1).max(1) as f32;
        let sim = (*cnt / (la * lb).sqrt()).clamp(0.0, 1.0);
        pair_neighbors.entry(a.clone()).or_default().push((b.clone(), sim));
        pair_neighbors.entry(b.clone()).or_default().push((a.clone(), sim));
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
        for (a, _) in umap {
            *artist_listeners.entry(a.clone()).or_insert(0.0) += 1.0;
        }
        let mut alist: Vec<&String> = umap.keys().collect();
        alist.sort();
        alist.truncate(20);
        for i in 0..alist.len() {
            for j in (i + 1)..alist.len() {
                *artist_pair_counts.entry((alist[i].clone(), alist[j].clone())).or_insert(0.0) += 1.0;
            }
        }
    }
    let mut artist_neighbors: HashMap<String, Vec<(String, f32)>> = HashMap::new();
    for ((a, b), cnt) in &artist_pair_counts {
        let la = artist_listeners.get(a).copied().unwrap_or(1.0).max(1.0);
        let lb = artist_listeners.get(b).copied().unwrap_or(1.0).max(1.0);
        let sim = (*cnt / (la * lb).sqrt()).clamp(0.0, 1.0);
        artist_neighbors.entry(a.clone()).or_default().push((b.clone(), sim));
        artist_neighbors.entry(b.clone()).or_default().push((a.clone(), sim));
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
            artist_songs_all.entry(na).or_default().push((sk.clone(), pop_norm(sk)));
        }
    }
    let mut artist_top_songs: HashMap<String, Vec<(String, f32)>> = HashMap::new();
    for (a, mut v) in artist_songs_all {
        v.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal));
        v.truncate(40);
        artist_top_songs.insert(a, v.into_iter().map(|(k, s)| (k, (0.3 + 0.7 * s) as f32)).collect());
    }

    let mut popular_songs: Vec<String> = items.keys().cloned().collect();
    popular_songs.sort_by(|a, b| {
        let sa = raw_pop.get(a).copied().unwrap_or(0.0);
        let sb = raw_pop.get(b).copied().unwrap_or(0.0);
        sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.cmp(b))
    });
    popular_songs.truncate(400);
    let mut fresh_songs: Vec<String> = items
        .iter()
        .filter(|(_, st)| st.latest_ts >= win7_ts)
        .map(|(k, _)| k.clone())
        .collect();
    fresh_songs.sort_by(|a, b| {
        let ta = items.get(a).map(|s| s.latest_ts).unwrap_or(0);
        let tb = items.get(b).map(|s| s.latest_ts).unwrap_or(0);
        tb.cmp(&ta).then_with(|| raw_pop.get(b).partial_cmp(&raw_pop.get(a)).unwrap_or(std::cmp::Ordering::Equal))
    });
    fresh_songs.truncate(120);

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
        let cf_song_scores: HashMap<String, f32> =
            cf_raw.iter().map(|(k, v)| (k.clone(), (v / max_cf).clamp(0.0, 1.0))).collect();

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
        let max_a = art_cf_raw.values().cloned().fold(0.0_f32, f32::max).max(1e-6);
        let cf_artist_scores: HashMap<String, f32> =
            art_cf_raw.iter().map(|(k, v)| (k.clone(), (v / max_a).clamp(0.0, 1.0))).collect();

        let fresh_norm = |sk: &str| {
            let ts = items.get(sk).map(|s| s.latest_ts).unwrap_or(0);
            let age_days = ((now - ts).max(0)) as f64 / day as f64;
            if age_days <= 7.0 {
                1.0
            } else if age_days <= 21.0 {
                0.5
            } else {
                0.0
            }
        };

        // (score, recall, reason, is_new_to_user)
        let mut acc: HashMap<String, (f32, &'static str, String, bool)> = HashMap::new();
        for (sk, cfn) in &cf_song_scores {
            if dislikes.contains(sk) || known.contains(sk) {
                continue;
            }
            let s = (0.70 * cfn + 0.30 * pop_norm(sk) as f32).clamp(0.0, 1.0);
            acc.insert(sk.clone(), (s, "cf_item", "和你口味相近的听众也在听".to_string(), true));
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
                    let s = (0.40 * af + 0.45 * ts_score + 0.15 * pop_norm(sk) as f32).clamp(0.0, 0.99);
                    acc.entry(sk.clone())
                        .and_modify(|e| {
                            if s > e.0 {
                                e.0 = s;
                                e.1 = "cf_artist";
                                e.2 = "根据你常听的歌手发现相似歌手".to_string();
                            }
                        })
                        .or_insert_with(|| (s, "cf_artist", "根据你常听的歌手发现相似歌手".to_string(), true));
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
            let mut re_listen: Vec<String> = known.iter().filter(|k| !dislikes.contains(*k) && !existing.contains(*k)).cloned().collect();
            re_listen.sort_by(|a, b| pop_norm(b).partial_cmp(&pop_norm(a)).unwrap_or(std::cmp::Ordering::Equal));
            for sk in re_listen.into_iter().take(40 - pool_list.len()) {
                pool_list.push((sk, 0.25, "relisten", "重温你常听的歌曲".to_string(), false));
            }
        }
        pool_list.truncate(POOL_TOP_N);

        let pool: Vec<PoolItem> = pool_list
            .into_iter()
            .filter_map(|(sk, s, recall, reason, _)| {
                let st = items.get(&sk)?;
                Some(PoolItem { song_key: sk, title: st.title.clone(), artist: st.artist.clone(), score: s, recall: recall.to_string(), reason })
            })
            .collect();
        pool_item_total += pool.len();
        users.insert(user.clone(), UserPrecompute {
            pool,
            cf_song_scores,
            cf_artist_scores,
            fatigue: fatigue_by_user.get(user).cloned().unwrap_or_default(),
        });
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
        let e = user_pos.entry(r.user.clone()).or_default().entry(sk).or_insert((1.0, 0.0));
        e.1 = (e.1 + w).min(8.0);
    }
    for l in &input.likes {
        let sk = song_key_of(&l.title, &l.artist);
        user_pos.entry(l.user.clone()).or_default().insert(sk, (1.0, 6.0));
    }
    for d in &input.dislikes {
        let sk = song_key_of(&d.title, &d.artist);
        if d.title.trim().is_empty() {
            continue;
        }
        user_neg.entry(d.user.clone()).or_default().insert(sk, (0.0, 4.0));
    }
    let mut event_skip: HashMap<(String, String), i64> = HashMap::new();
    let mut event_expose: HashMap<(String, String), i64> = HashMap::new();
    for ev in &input.events {
        if ev.song_key.is_empty() {
            continue;
        }
        match ev.event_type.as_str() {
            "finish" | "favorite" | "playlist" => {
                user_pos.entry(ev.user.clone()).or_default().insert(ev.song_key.clone(), (1.0, 5.0));
            }
            "play" | "click" => {
                let e = user_pos.entry(ev.user.clone()).or_default().entry(ev.song_key.clone()).or_insert((1.0, 2.0));
                e.1 = (e.1 + 2.0).min(5.0);
            }
            "skip" => {
                *event_skip.entry((ev.user.clone(), ev.song_key.clone())).or_insert(0) += 1;
                user_neg.entry(ev.user.clone()).or_default().insert(ev.song_key.clone(), (0.0, 2.0));
            }
            "expose" => {
                *event_expose.entry((ev.user.clone(), ev.song_key.clone())).or_insert(0) += 1;
            }
            _ => {}
        }
    }
    for ((u, sk), exps) in &event_expose {
        let played = user_pos.get(u).and_then(|m| m.get(sk)).map(|_| true).unwrap_or(false);
        if !played && *exps >= 2 {
            let e = user_neg.entry(u.clone()).or_default().entry(sk.clone()).or_insert((0.0, 0.0));
            e.1 = e.1.max(0.8);
        }
    }

    // 特征计算辅助（不依赖 BaseParts，直接组装特征数组）
    let make_train_x = |user: &str, sk: &str| -> [f64; FEATURE_DIM] {
        let st = cooc.items.get(sk);
        let na = st.map(|s| domain::normalize_text(&s.artist)).unwrap_or_default();
        let aa = user_artist_aff.get(user).and_then(|m| m.get(&na)).copied().unwrap_or(0.0) as f64;
        let sa = user_song_aff.get(user).and_then(|m| m.get(sk)).copied().unwrap_or(0.0) as f64;
        let up = users.get(user);
        let cf_item = up.and_then(|u| u.cf_song_scores.get(sk)).copied().unwrap_or(0.0) as f64;
        let cf_art = up.and_then(|u| u.cf_artist_scores.get(&na)).copied().unwrap_or(0.0) as f64;
        let fat = up.and_then(|u| u.fatigue.get(sk)).copied().unwrap_or(0) as f64 / 3.0;
        let age_days = st.map(|s| ((now - s.latest_ts).max(0)) as f64 / day as f64).unwrap_or(90.0);
        let fresh = if age_days <= 14.0 { 1.0 } else if age_days <= 30.0 { 0.4 } else { 0.0 };
        let (skips, exps) = global_skip.get(sk).copied().unwrap_or((0, 0));
        let skip_rate = if exps > 0 { (skips as f64 / exps as f64).min(1.0) } else { 0.0 };
        [1.0, 0.5, aa, sa, pop_norm(sk), fresh, cf_item, cf_art, skip_rate, 0.0, fat.clamp(0.0, 1.0)]
    };

    let mut npos = 0usize;
    let mut nneg = 0usize;
    for (user, pos_map) in &user_pos {
        let mut pairs: Vec<(String, f64)> = pos_map.iter().map(|(k, (_, w))| (k.clone(), *w)).collect();
        pairs.sort_by(|a, b| tie_hash(&a.0, 17).cmp(&tie_hash(&b.0, 17)));
        for (sk, w) in pairs.into_iter().take(160) {
            samples.push(TrainSample { x: make_train_x(user, &sk), y: 1.0, w });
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
        negs.sort_by(|a, b| tie_hash(&a.0, 31).cmp(&tie_hash(&b.0, 31)));
        for (sk, w) in negs.into_iter().take(150) {
            samples.push(TrainSample { x: make_train_x(user, &sk), y: 0.0, w });
            nneg += 1;
        }
        let mut added_neg = 0usize;
        let target_rand = 80usize;
        let mut attempts = 0usize;
        while added_neg < target_rand && attempts < 300 {
            attempts += 1;
            let idx = (lcg_next(&mut neg_rng) % popular_songs.len().max(1) as u64) as usize;
            let Some(sk) = popular_songs.get(idx) else { break };
            let already_known = known.map(|m| m.contains_key(sk)).unwrap_or(false);
            if already_known || pos_map.contains_key(sk) || user_neg.get(user).map(|m| m.contains_key(sk)).unwrap_or(false) {
                continue;
            }
            samples.push(TrainSample { x: make_train_x(user, sk), y: 0.0, w: 0.35 });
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
        LinearModel { weights, alpha, auc, samples: samples.len(), trained_at: now }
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

// ─── 在线精排（治疗组：CF + 疲劳 + LR 融合 + MMR + 探索槽位）────────────────

/// 预计算候选间相似度矩阵（n≤300 → 仅 n² 个浮点，MMR 内层只做 O(1) 查表，避免 O(L·N·S·K) 重复嵌套计算）
fn build_similarity_matrix(unique: &[RankedEntry], neighbors: &HashMap<String, Vec<(String, f32)>>) -> Vec<f32> {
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
        let Some(bp) = ctx.base_parts(&c) else { continue };
        let cf_item = user.cf_song_scores.get(&bp.candidate.song_key).copied().unwrap_or(0.0) as f64;
        let cf_artist = user.cf_artist_scores.get(&bp.candidate.normalized_artist).copied().unwrap_or(0.0) as f64;
        let fat_raw = user.fatigue.get(&bp.candidate.song_key).copied().unwrap_or(0).min(3) as f64;
        let fat_norm = fat_raw / 3.0;
        let x = feature_vec(&bp, cf_item, cf_artist, fat_norm);
        let r2 = rule_v2_score(&x);
        let score = if model.alpha > 0.0 {
            (model.alpha * sigmoid(dot(&model.weights, &x)) + (1.0 - model.alpha) * r2).clamp(0.0, 1.0)
        } else {
            r2
        };
        let mut reason = bp.reason;
        if cf_item >= 0.35 && reason == "为你推荐" {
            reason = "和你口味相近的听众也在听".to_string();
        } else if cf_artist >= 0.45 && reason == "为你推荐" {
            reason = "根据你常听的歌手发现相似歌手".to_string();
        }
        scored.push(RankedEntry { item: ScoredItem { candidate: bp.candidate, score, reason }, feats: x });
    }
    let excluded = total_in - scored.len();

    scored.sort_by(|a, b| {
        b.item.score
            .partial_cmp(&a.item.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| tie_hash(&a.item.candidate.song_key, ctx.daily_seed).cmp(&tie_hash(&b.item.candidate.song_key, ctx.daily_seed)))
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

    let try_pick_mmr = |count_needed: usize, enforce_cap: bool, used: &mut Vec<bool>, selected_idx: &mut Vec<usize>, artist_counts: &mut HashMap<String, usize>| {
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
    try_pick_mmr(remaining_first, true, &mut used, &mut selected_idx, &mut artist_counts);
    if selected_idx.len() < main_target {
        try_pick_mmr(main_target - selected_idx.len(), false, &mut used, &mut selected_idx, &mut artist_counts);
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
            .then_with(|| tie_hash(&ea.item.candidate.song_key, ctx.daily_seed).cmp(&tie_hash(&eb.item.candidate.song_key, ctx.daily_seed)))
    });
    let explore_taken = explore_order.into_iter().take(explore_slots).collect::<Vec<usize>>();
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
            unique[b].item.score.partial_cmp(&unique[a].item.score).unwrap_or(std::cmp::Ordering::Equal)
        });
        for i in leftovers {
            if selected_idx.len() >= limit {
                break;
            }
            selected_idx.push(i);
        }
    }

    // 探索槽追加在尾部以保留高分主推荐在前，同时首轮重排按 λ 全局顺序已基本稳定
    let out: Vec<ScoredItem> = selected_idx.into_iter().map(|i| unique[i].item.clone()).collect();
    (out, excluded, duplicates)
}

// ─── 算法查询词扩展（写入现有 3 个策略的 queries，老客户端零改动自动生效）────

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
            let disp = snap.cooc.artist_display.get(&na).cloned().unwrap_or(na.clone());
            if existing_queries.contains(&disp) || cf_artists.len() >= 2 {
                continue;
            }
            existing_queries.insert(disp.clone());
            cf_artists.push(disp);
        }

        // 邻居歌曲（排除用户已会/已在查询里的歌）
        let top_user_keys: HashSet<String> = profile.top_songs.iter().map(|(t, a, _)| song_key_of(t, a)).collect();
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
                if fresh_extra.len() >= 1 {
                    break;
                }
                if (p.recall == "fresh" || p.recall == "popular") && !existing_queries.contains(&p.title) {
                    existing_queries.insert(p.title.clone());
                    fresh_extra.push(p.title.clone());
                }
            }
        }

        if let Some(arr) = algo.get_mut("strategies").and_then(|v| v.as_array_mut()) {
            for st in arr.iter_mut() {
                let id = st.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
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
        }
    }
    algo["rec_v2"] = extra_obj;
}

// ─── A/B 分桶（按用户确定性哈希，保证同一用户同一天稳定在同一组）───────────

pub fn bucket_of(ciyuanxi_id: &str, treatment_pct: u32) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logistic_regression_learns_linear_signal_and_auc() {
        let mut samples = Vec::new();
        for i in 0..400 {
            let pos = i % 2 == 0;
            let val = if pos { 0.85 } else { 0.15 };
            let mut x = [0.0; FEATURE_DIM];
            x[0] = 1.0;
            x[6] = val;
            samples.push(TrainSample { x, y: if pos { 1.0 } else { 0.0 }, w: 1.0 });
        }
        let (w, auc) = train_logistic(&samples, 30);
        assert!(auc > 0.95, "expected high AUC, got {auc}");
        assert!(w[6] > 1.0, "weight should point to positive feature");
        let pos_x = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.9, 0.0, 0.0, 0.0, 0.0];
        let neg_x = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.0, 0.0, 0.0, 0.0];
        assert!(sigmoid(dot(&w, &pos_x)) > sigmoid(dot(&w, &neg_x)));
    }

    #[test]
    fn cooccurrence_and_precomputed_pool_respect_dislike_and_exclusion() {
        let mut plays = Vec::new();
        // 三个用户共听 SongA+SongB，使 A->B 成为强邻居
        for u in ["u1", "u2", "u3"] {
            for t in ["SongA", "SongB", "SongD"] {
                plays.push(RawPlayRow { user: u.into(), title: t.into(), artist: "SingerX".into(), played_ts: 100 });
            }
            plays.push(RawPlayRow { user: u.into(), title: "SongC".into(), artist: "SingerY".into(), played_ts: 100 });
        }
        // u1 最近常听 SongA，排除了 SongB
        for _ in 0..5 {
            plays.push(RawPlayRow { user: "u1".into(), title: "SongA".into(), artist: "SingerX".into(), played_ts: 1_700_000_000 });
        }
        let now = 1_700_000_000 + 40 * 86_400;
        let input = RawEngineInput {
            plays,
            events: vec![],
            likes: vec![RawUserSongRow { user: "u1".into(), title: "SongA".into(), artist: "SingerX".into() }],
            dislikes: vec![RawUserSongRow { user: "u1".into(), title: "SongB".into(), artist: "SingerX".into() }],
            now_ts: now,
        };
        let snap = build_snapshot(input);
        assert!(snap.built_at > 0);
        let sk_a = song_key_of("SongA", "SingerX");
        let sk_b = song_key_of("SongB", "SingerX");
        let sk_c = song_key_of("SongC", "SingerY");
        assert!(snap.cooc.item_neighbors.get(&sk_a).map(|v| !v.is_empty()).unwrap_or(false));
        let u = snap.users.get("u1").unwrap();
        assert!(u.cf_song_scores.len() >= 1);
        assert!(!u.pool.iter().any(|p| p.song_key == sk_b), "disliked song must be excluded from pool");
        assert!(
            !u.pool.iter().any(|p| (p.song_key == sk_a || p.song_key == sk_c) && p.recall != "relisten"),
            "known played song should not be in primary CF recall pool"
        );
    }

    #[test]
    fn bucket_distribution_and_determinism() {
        assert!(bucket_of("user-a", 100));
        assert!(!bucket_of("user-a", 0));
        assert_eq!(bucket_of("user-a", 50), bucket_of("user-a", 50));
        let n = (0..1000).filter(|i| bucket_of(&format!("u{i}"), 85)).count();
        assert!(n > 780 && n < 910, "85% bucket approx, got {n}");
    }
}
