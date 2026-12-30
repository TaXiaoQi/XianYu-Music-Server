//! 每日推荐应用服务层：编排领域规则、仓储与进程内缓存，不依赖 HTTP 框架。

use serde_json::{json, Value};
use sqlx::MySqlPool;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use crate::recommend::engine::EngineSnapshot;
use std::time::{Duration, Instant};
use xianyu_core::music::recommend::build_algorithm;

use crate::recommend::domain::{
    self, DailyProfile, ParsedRecommendEvent, PendingCatalog, ScoreCommand,
};
use crate::recommend::engine;
use crate::recommend::repo;

const ALGO_CACHE_TTL: Duration = Duration::from_secs(600);
const ALGO_CACHE_MAX_ENTRIES: usize = 1024;
const SCORE_CACHE_TTL: Duration = Duration::from_secs(300);
const SCORE_CACHE_MAX_ENTRIES: usize = 512;
const PROFILE_CACHE_TTL: Duration = Duration::from_secs(300);
const PROFILE_CACHE_MAX_ENTRIES: usize = 512;

// ─── 日推 v2 快照原子缓存与代数计数（由 service 统一持有内存状态）───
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

#[derive(Debug)]
pub enum RecommendError {
    Unavailable,
    Database(sqlx::Error),
}

impl std::fmt::Display for RecommendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RecommendError::Unavailable => write!(f, "recommend service unavailable"),
            RecommendError::Database(e) => write!(f, "recommend storage error: {e}"),
        }
    }
}

impl From<sqlx::Error> for RecommendError {
    fn from(value: sqlx::Error) -> Self {
        RecommendError::Database(value)
    }
}

pub struct EventReportOutcome {
    pub accepted: i64,
    pub received: usize,
}

// ─── 服务端内存缓存 ────────────────────────────────────────────────

struct AlgoCacheEntry {
    date: String,
    gen: u64,
    algo: Value,
    at: Instant,
}

struct ScoreCacheEntry {
    at: Instant,
    value: Value,
}

struct ProfileCacheEntry {
    profile: DailyProfile,
    at: Instant,
}

static ALGO_CACHE: OnceLock<Mutex<HashMap<String, AlgoCacheEntry>>> = OnceLock::new();
static SCORE_CACHE: OnceLock<Mutex<HashMap<String, ScoreCacheEntry>>> = OnceLock::new();
static PROFILE_CACHE: OnceLock<Mutex<HashMap<String, ProfileCacheEntry>>> = OnceLock::new();

fn profile_cache_get(ciyuanxi_id: &str) -> Option<DailyProfile> {
    let cache = PROFILE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock().ok()?;
    match guard.get(ciyuanxi_id) {
        Some(entry) if entry.at.elapsed() <= PROFILE_CACHE_TTL => Some(entry.profile.clone()),
        Some(_) => {
            guard.remove(ciyuanxi_id);
            None
        }
        None => None,
    }
}

fn profile_cache_put(ciyuanxi_id: String, profile: DailyProfile) {
    let cache = PROFILE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= PROFILE_CACHE_MAX_ENTRIES {
            guard.retain(|_, e| e.at.elapsed() <= PROFILE_CACHE_TTL);
            if guard.len() >= PROFILE_CACHE_MAX_ENTRIES {
                guard.clear();
            }
        }
        guard.insert(ciyuanxi_id, ProfileCacheEntry { profile, at: Instant::now() });
    }
}

fn profile_cache_remove(ciyuanxi_id: &str) {
    if let Some(cache) = PROFILE_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            guard.remove(ciyuanxi_id);
        }
    }
}

/// 画像聚合（7 条 play_history / daily_like / 排除表查询）按用户缓存 5 分钟，
/// 避免每次打开日推时 get_daily_recommend 与 score_daily_recommend 各查一遍。
async fn load_profile_cached(pool: &MySqlPool, ciyuanxi_id: &str) -> DailyProfile {
    if let Some(cached) = profile_cache_get(ciyuanxi_id) {
        return cached;
    }
    let profile = repo::load_daily_profile(pool, ciyuanxi_id).await;
    profile_cache_put(ciyuanxi_id.to_string(), profile.clone());
    profile
}

fn algo_cache_get(ciyuanxi_id: &str, date: &str) -> Option<Value> {
    let cache = ALGO_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock().ok()?;
    let cur_gen = generation();
    let expired = |e: &AlgoCacheEntry| {
        e.date != date || e.at.elapsed() > ALGO_CACHE_TTL || e.gen != cur_gen
    };
    match guard.get(ciyuanxi_id) {
        Some(entry) if !expired(entry) => Some(entry.algo.clone()),
        Some(_) => {
            guard.remove(ciyuanxi_id);
            None
        }
        None => None,
    }
}

fn algo_cache_put(ciyuanxi_id: String, date: String, algo: Value) {
    let cache = ALGO_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= ALGO_CACHE_MAX_ENTRIES {
            guard.clear();
        }
        guard.insert(ciyuanxi_id, AlgoCacheEntry { date, gen: generation(), algo, at: Instant::now() });
    }
}

fn algo_cache_remove(ciyuanxi_id: &str) {
    if let Some(cache) = ALGO_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            guard.remove(ciyuanxi_id);
        }
    }
}

fn score_cache_get(key: &str) -> Option<Value> {
    let cache = SCORE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock().ok()?;
    match guard.get(key) {
        Some(entry) if entry.at.elapsed() <= SCORE_CACHE_TTL => Some(entry.value.clone()),
        Some(_) => {
            guard.remove(key);
            None
        }
        None => None,
    }
}

fn score_cache_put(key: String, value: Value) {
    let cache = SCORE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= SCORE_CACHE_MAX_ENTRIES {
            guard.retain(|_, e| e.at.elapsed() <= SCORE_CACHE_TTL);
            if guard.len() >= SCORE_CACHE_MAX_ENTRIES {
                guard.clear();
            }
        }
        guard.insert(key, ScoreCacheEntry { at: Instant::now(), value });
    }
}

fn score_cache_remove_user(ciyuanxi_id: &str) {
    if let Some(cache) = SCORE_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            let prefix = format!("{ciyuanxi_id}|");
            guard.retain(|k, _| !k.starts_with(&prefix));
        }
    }
}

/// 用户画像/反馈变化后清理该用户的两级服务端缓存。
pub fn invalidate_user(ciyuanxi_id: &str) {
    algo_cache_remove(ciyuanxi_id);
    score_cache_remove_user(ciyuanxi_id);
    profile_cache_remove(ciyuanxi_id);
}

async fn current_date(pool: &MySqlPool) -> Result<String, RecommendError> {
    let today = repo::current_cn_date(pool).await?;
    if today.is_empty() {
        return Err(RecommendError::Unavailable);
    }
    Ok(today)
}

fn build_algo_value(ciyuanxi_id: &str, today: &str, profile: &DailyProfile, snap: &engine::EngineSnapshot) -> Value {
    let algo_dsl = build_algorithm(
        ciyuanxi_id,
        today,
        &profile.top_artists,
        &profile.top_songs,
        profile.total_plays,
        profile.active_days,
        profile.exclusions.clone(),
    );
    let mut val = serde_json::to_value(&algo_dsl).unwrap_or_else(|_| json!({}));
    engine::expand_algorithm_queries(&mut val, snap, ciyuanxi_id, profile);
    val["model_version"] = json!(if snap.built_at > 0 && engine::in_treatment_bucket(ciyuanxi_id) {
        engine::MODEL_LR_CF
    } else {
        domain::MODEL_VERSION
    });
    val
}

// ─── 日推算法下发 ─────────────────────────────────────────────────

pub async fn get_daily_algorithm(
    pool: &MySqlPool,
    ciyuanxi_id: &str,
) -> Result<Value, RecommendError> {
    let today = current_date(pool).await?;
    if let Some(algo) = algo_cache_get(ciyuanxi_id, &today) {
        return Ok(algo);
    }
    let profile = load_profile_cached(pool, ciyuanxi_id).await;
    let snap = snapshot();
    let algo = build_algo_value(ciyuanxi_id, &today, &profile, &snap);
    algo_cache_put(ciyuanxi_id.to_string(), today, algo.clone());
    Ok(algo)
}

// ─── 统一打分 ────────────────────────────────────────────────────

/// 猜你喜欢独立板块：从 v2 预计算池按用户口味稳定排序后做批次切片，
/// 供独立板块分页/换一批消费；无画像的新用户回落到服务端热歌/新歌候选池。
pub async fn get_guess_like(
    pool: &MySqlPool,
    ciyuanxi_id: &str,
    limit: usize,
    batch: u32,
    exclude: &HashSet<String>,
) -> Result<Value, RecommendError> {
    let today = current_date(pool).await.unwrap_or_default();
    let snap = snapshot();
    let (items, total, cold_start) = if let Some(user) = snap.users.get(ciyuanxi_id) {
        let picks = engine::pick_guess_like(&user.pool, ciyuanxi_id, &today, limit, batch, exclude);
        let items: Vec<Value> = picks
            .iter()
            .enumerate()
            .map(|(i, p)| {
                json!({
                    "position": i + 1,
                    "song_key": p.song_key,
                    "song_name": p.title,
                    "singer": p.artist,
                    "reason": p.reason,
                    "recall": p.recall,
                    "score": p.score,
                    "source": "guess_like",
                })
            })
            .collect();
        (items, user.pool.len(), false)
    } else {
        let candidates = repo::load_pool_candidates(pool).await;
        let fallback_pool: Vec<engine::PoolItem> = candidates
            .iter()
            .map(|c| {
                let fresh = c.strategy_id == "server_fresh";
                engine::PoolItem {
                    song_key: c.song_key.clone(),
                    title: c.title.clone(),
                    artist: c.artist.clone(),
                    score: (0.45 + 0.4 * c.weight) as f32,
                    recall: if fresh { "fresh" } else { "hot" }.to_string(),
                    reason: if fresh { "新鲜发现" } else { "热门推荐" }.to_string(),
                }
            })
            .collect();
        let total = fallback_pool.len();
        let picks = engine::pick_guess_like(&fallback_pool, ciyuanxi_id, &today, limit, batch, exclude);
        let items: Vec<Value> = picks
            .iter()
            .enumerate()
            .map(|(i, p)| {
                json!({
                    "position": i + 1,
                    "song_key": p.song_key,
                    "song_name": p.title,
                    "singer": p.artist,
                    "reason": p.reason,
                    "recall": p.recall,
                    "score": p.score,
                    "source": "guess_like",
                })
            })
            .collect();
        (items, total, true)
    };
    Ok(json!({
        "items": items,
        "total": total,
        "batch": batch,
        "cold_start": cold_start,
        "engine_generation": snap.generation,
    }))
}

pub async fn score_daily_recommend(
    pool: &MySqlPool,
    ciyuanxi_id: &str,
    mut cmd: ScoreCommand,
) -> Result<Value, RecommendError> {
    let today = current_date(pool).await?;
    let snap = snapshot();
    let use_treatment = snap.built_at > 0 && engine::in_treatment_bucket(ciyuanxi_id);
    let model_version = if use_treatment { engine::MODEL_LR_CF } else { domain::MODEL_VERSION };
    let signature = domain::candidates_signature(&cmd.candidates, cmd.include_pool);
    let cache_key = format!("{ciyuanxi_id}|{today}|{model_version}|{}|{}|{signature}", cmd.limit, snap.generation);
    if let Some(cached) = score_cache_get(&cache_key) {
        return Ok(cached);
    }

    let profile = load_profile_cached(pool, ciyuanxi_id).await;
    let algo = build_algo_value(ciyuanxi_id, &today, &profile, &snap);

    if cmd.include_pool {
        let pool_candidates = repo::load_pool_candidates(pool).await;
        cmd.candidates.extend(pool_candidates);
    }

    let song_keys: Vec<String> = cmd.candidates.iter().map(|c| c.song_key.clone()).collect();
    let catalog = repo::load_catalog_stats(pool, &song_keys).await;
    let now_ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let score_ctx = domain::build_context(&profile, &algo, catalog, now_ts);
    let (selected, excluded, duplicates) = if use_treatment {
        engine::rank_treatment(cmd.candidates.clone(), &score_ctx, &snap, ciyuanxi_id, cmd.limit)
    } else {
        domain::rank_candidates(cmd.candidates.clone(), &score_ctx, cmd.limit)
    };

    // 候选元数据逐步沉淀到统一目录与来源别名（只保留实际可复用的来源 ID）。
    // 打分结果不依赖落库，放到后台异步执行，不占本次响应关键路径。
    let total_candidates = cmd.candidates.len();
    let bg_pool = pool.clone();
    let bg_candidates = cmd.candidates;
    tokio::spawn(async move {
        repo::upsert_catalog(&bg_pool, &bg_candidates).await;
        repo::upsert_aliases(&bg_pool, &bg_candidates).await;
    });

    let items: Vec<Value> = selected
        .iter()
        .enumerate()
        .map(|(idx, item)| item.to_item_json(idx + 1))
        .collect();

    let result = json!({
        "version": if use_treatment { 2 } else { 1 },
        "date": today,
        "model_version": model_version,
        "experiment_bucket": if use_treatment { "treatment" } else { "control" },
        "daily_seed": score_ctx.daily_seed,
        "limit": cmd.limit,
        "total_candidates": total_candidates,
        "excluded": excluded,
        "duplicates": duplicates,
        "items": items,
    });

    score_cache_put(cache_key, result.clone());
    Ok(result)
}

// ─── 行为事件 / 反馈 ──────────────────────────────────────────────

pub async fn report_recommend_events(
    pool: &MySqlPool,
    ciyuanxi_id: &str,
    events: &[ParsedRecommendEvent],
    received: usize,
) -> Result<EventReportOutcome, RecommendError> {
    let mut accepted: i64 = 0;
    let mut pending: HashMap<String, PendingCatalog> = HashMap::new();

    for ev in events {
        match repo::insert_recommend_event(pool, ciyuanxi_id, ev).await {
            Ok(true) => {
                accepted += 1;
                match pending.get_mut(&ev.song_key) {
                    Some(entry) => entry.merge_event(ev),
                    None => {
                        let mut entry = PendingCatalog::new(ev);
                        entry.merge_event(ev);
                        pending.insert(ev.song_key.clone(), entry);
                    }
                }
            }
            Ok(false) => {}
            Err(e) => {
                tracing::warn!("recommend_events insert failed: {e}");
                return Err(RecommendError::Database(e));
            }
        }
    }

    for (key, p) in &pending {
        if let Err(e) = repo::apply_catalog_event_counts(pool, key, p).await {
            tracing::warn!("song_catalog counter update failed: {e}");
        }
    }

    Ok(EventReportOutcome { accepted, received })
}

pub async fn report_daily_dislike(
    pool: &MySqlPool,
    ciyuanxi_id: &str,
    song_name: &str,
    singer: &str,
) {
    let _ = repo::insert_daily_dislike(pool, ciyuanxi_id, song_name, singer).await;
    invalidate_user(ciyuanxi_id);
}

pub async fn report_daily_like(
    pool: &MySqlPool,
    ciyuanxi_id: &str,
    songs: &[(String, String)],
    signal_type: &str,
) -> i64 {
    let mut saved = 0i64;
    for (song_name, singer) in songs {
        let song_name = domain::clip_chars(song_name.trim(), 200);
        let singer = domain::clip_chars(singer.trim(), 200);
        if song_name.is_empty() {
            continue;
        }
        if repo::insert_daily_like(pool, ciyuanxi_id, &song_name, &singer, signal_type).await {
            saved += 1;
        }
    }
    invalidate_user(ciyuanxi_id);
    saved
}

// ─── 后台维护 ─────────────────────────────────────────────────────

/// 单轮维护（供后台任务与测试调用）。
pub async fn run_maintenance_once(pool: &MySqlPool) {
    let pruned = repo::prune_recommend_events(pool).await;
    repo::prune_candidate_pool(pool).await;
    if let Err(e) = repo::aggregate_recommend_metrics(pool).await {
        tracing::warn!("recommend metrics aggregate failed: {e}");
    }
    if let Err(e) = repo::refresh_catalog_hot_score(pool).await {
        tracing::warn!("recommend hot score refresh failed: {e}");
    }
    if let Err(e) = repo::rebuild_candidate_pool(pool).await {
        tracing::warn!("recommend candidate pool rebuild failed: {e}");
    }
    if pruned > 0 {
        tracing::info!("recommend maintenance pruned {pruned} expired events");
    }
}

/// 后台低频维护循环：启动 2 分钟后跑首轮，此后每 30 分钟一轮。
pub async fn maintenance_loop(pool: MySqlPool) {
    tokio::time::sleep(Duration::from_secs(120)).await;
    loop {
        run_maintenance_once(&pool).await;
        tokio::time::sleep(Duration::from_secs(1800)).await;
    }
}

// ─── 工业级日推引擎：预计算与模型训练循环 ─────────────────────────────────

/// 拉取原始播放/反馈流水 → 单线程纯计算（协同共现 + 用户预计算 + 逻辑回归训练）
/// → 原子替换内存快照并异步/分批落库（供排查、持久化与跨进程诊断）。
pub async fn run_precompute_once(pool: &MySqlPool) {
    let raw = repo::load_engine_raw(pool).await;
    let built = tokio::task::spawn_blocking(move || engine::build_snapshot(raw)).await;
    match built {
        Ok(snap) => {
            tracing::info!(
                "recommend v2 precompute built: users={} songs={} pools={} train_pos={} train_neg={} auc={:.4} alpha={:.3} ms={}",
                snap.stats.users,
                snap.stats.distinct_songs,
                snap.stats.pool_items,
                snap.stats.train_pos,
                snap.stats.train_neg,
                snap.stats.auc,
                snap.stats.alpha,
                snap.stats.build_ms
            );
            publish(snap);
            let latest = snapshot();
            if let Err(e) = repo::save_precomputed_tables(pool, &latest).await {
                tracing::warn!("recommend v2 precomputed persist failed (memory snapshot active): {e}");
            }
        }
        Err(e) => {
            tracing::error!("recommend v2 precompute join failed: {e}");
        }
    }
}

/// 启动 8 秒后跑首轮，此后默认每 15 分钟（`REC_PRECOMPUTE_INTERVAL_SECS`，限 300~86400 秒）重算一次。
pub async fn precompute_loop(pool: MySqlPool) {
    tokio::time::sleep(Duration::from_secs(8)).await;
    loop {
        run_precompute_once(&pool).await;
        let secs = std::env::var("REC_PRECOMPUTE_INTERVAL_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(900)
            .clamp(300, 86_400);
        tokio::time::sleep(Duration::from_secs(secs)).await;
    }
}
