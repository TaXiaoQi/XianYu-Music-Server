//! 每日推荐服务端统一打分 / 行为反馈 / 候选池与指标维护。
//!
//! 设计目标（轻量完整日推闭环）：
//! - `score_daily_recommend`：客户端（插件 / 网盘 / 本地曲库）只负责收集候选，
//!   服务端用同一套规则模型做规范化、元数据入库、排除过滤、统一打分、去重与
//!   多样性重排；后续改权重 / 模型只发服务端。
//! - `report_recommend_events`：记录曝光→点击→播放→完播/跳过→收藏/不喜欢
//!   漏斗事件，并增量维护 `song_catalog` 计数。
//! - 后台维护任务：清理 30 天前事件、按天聚合 `recommend_metrics_daily`、
//!   更新 `song_catalog.hot_score`、重建热点/新鲜候选池。
//!
//! 所有表都在现有 MySQL 中，由 `schema::ensure_schema` 自动建表。

use axum::response::Response;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{MySql, MySqlPool, QueryBuilder, Row};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::handlers::helpers::{int_of, parse_body, str_of};
use crate::handlers::recommend::{load_daily_profile, DailyProfile};
use crate::response::ReqCtx;
use xianyu_core::music::recommend::build_algorithm;

pub const MODEL_VERSION: &str = "daily-v1-rules";
const MAX_CANDIDATES: usize = 300;
const MAX_INPUT_CANDIDATES: usize = 1000;
const DEFAULT_LIMIT: usize = 30;
const MAX_LIMIT: usize = 50;
const ARTIST_CAP: usize = 3;
const MAX_EVENTS: usize = 200;
const EVENT_RETENTION_DAYS: i32 = 30;
const HOT_WINDOW_DAYS: i32 = 7;
const POOL_LIMIT: usize = 60;
const SCORE_CACHE_TTL: Duration = Duration::from_secs(300);
const SCORE_CACHE_MAX_ENTRIES: usize = 512;

#[cfg(test)]
const EVENT_TYPES: &[&str] = &[
    "expose", "click", "play", "finish", "skip", "favorite", "playlist", "dislike",
];

// ─── 文本规范化 / 统一 song_key ────────────────────────────────────

fn is_cjk(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
        || ('\u{3400}'..='\u{4dbf}').contains(&c)
        || ('\u{f900}'..='\u{faff}').contains(&c)
}

/// 规范化歌名/歌手：小写，仅保留字母、数字、CJK；忽略空格、标点，
/// 并去掉括号内的附加信息（如 `(Live)`、`（现场版）`、`【DJ版】`）。
pub fn normalize_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for ch in s.trim().chars() {
        match ch {
            '(' | '（' | '[' | '【' => {
                depth += 1;
                continue;
            }
            ')' | '）' | ']' | '】' => {
                depth = depth.saturating_sub(1);
                continue;
            }
            _ => {}
        }
        if depth > 0 {
            continue;
        }
        if ch.is_alphanumeric() || is_cjk(ch) {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

fn song_key_from_normalized(normalized_title: &str, normalized_artist: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(normalized_title.as_bytes());
    hasher.update([0x1f]);
    hasher.update(normalized_artist.as_bytes());
    hex::encode(hasher.finalize())
}

#[cfg(test)]
pub fn song_key(title: &str, artist: &str) -> String {
    song_key_from_normalized(&normalize_text(title), &normalize_text(artist))
}

fn clip_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

fn pick_str(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        let s = str_of(v, k);
        if !s.trim().is_empty() {
            return s;
        }
    }
    String::new()
}

// ─── 候选 / 打分上下文 / 打分与重排 ───────────────────────────────

#[derive(Clone, Debug)]
struct Candidate {
    title: String,
    artist: String,
    album: String,
    duration_ms: i64,
    cover_url: String,
    source: String,
    source_id: String,
    strategy_id: String,
    rank: i64,
    weight: f64,
    origin: &'static str,
    normalized_title: String,
    normalized_artist: String,
    song_key: String,
}

#[allow(clippy::too_many_arguments)]
fn candidate_from_parts(
    title: &str,
    artist: &str,
    album: &str,
    duration_ms: i64,
    cover_url: &str,
    source: &str,
    source_id: &str,
    strategy_id: &str,
    rank: i64,
    weight: f64,
    origin: &'static str,
) -> Option<Candidate> {
    let title = clip_chars(title.trim(), 200);
    if title.is_empty() {
        return None;
    }
    let normalized_title = normalize_text(&title);
    if normalized_title.is_empty() {
        return None;
    }
    let artist = clip_chars(artist.trim(), 200);
    let normalized_artist = normalize_text(&artist);
    let song_key = song_key_from_normalized(&normalized_title, &normalized_artist);
    Some(Candidate {
        title,
        artist,
        album: clip_chars(album.trim(), 200),
        duration_ms: duration_ms.clamp(0, 3_600_000),
        cover_url: clip_chars(cover_url.trim(), 512),
        source: clip_chars(source.trim(), 32),
        source_id: clip_chars(source_id.trim(), 128),
        strategy_id: clip_chars(strategy_id.trim(), 32),
        rank: rank.clamp(0, 10_000),
        weight: if weight.is_finite() { weight.clamp(0.0, 1.0) } else { 0.0 },
        origin,
        normalized_title,
        normalized_artist,
        song_key,
    })
}

fn candidate_from_value(v: &Value) -> Option<Candidate> {
    let title = pick_str(v, &["song_name", "title", "name"]);
    if title.is_empty() {
        return None;
    }
    let artist = pick_str(v, &["singer", "artist"]);
    let album = pick_str(v, &["album"]);
    let cover = pick_str(v, &["cover_url", "cover", "coverUrl"]);
    let source = pick_str(v, &["source"]);
    let source_id = pick_str(v, &["source_id", "sourceId", "id"]);
    let strategy_id = pick_str(v, &["strategy_id", "strategyId"]);
    let duration = int_of(v, "duration_ms").max(int_of(v, "duration"));
    let rank = {
        let r = int_of(v, "rank");
        if r > 0 { r } else { int_of(v, "source_rank").max(int_of(v, "search_rank")) }
    };
    let weight = v.get("weight").and_then(|x| x.as_f64()).unwrap_or(0.0);
    candidate_from_parts(
        &title,
        &artist,
        &album,
        duration,
        &cover,
        &source,
        &source_id,
        &strategy_id,
        rank,
        weight,
        "client",
    )
}

#[derive(Clone, Debug, Default)]
struct CatalogStat {
    hot_score: f64,
    expose: i64,
    click: i64,
    play: i64,
    finish: i64,
    skip: i64,
    favorite: i64,
    dislike: i64,
    age_days: i64,
}

#[derive(Clone, Debug)]
struct ScoredItem {
    candidate: Candidate,
    score: f64,
    reason: String,
}

#[derive(Default)]
struct ScoreContext {
    strategy_weight: HashMap<String, f64>,
    strategy_reason: HashMap<String, String>,
    artist_aff: HashMap<String, f64>,
    song_aff: HashMap<String, f64>,
    exclude_pair: HashSet<(String, String)>,
    exclude_title: HashSet<String>,
    catalog: HashMap<String, CatalogStat>,
    daily_seed: i64,
}

fn affinity_artists(top: &[(String, i64)]) -> HashMap<String, f64> {
    let max = top.iter().map(|(_, c)| (*c).max(0)).max().unwrap_or(0);
    let denom = (1.0 + max as f64).ln();
    let mut map: HashMap<String, f64> = HashMap::new();
    if denom <= 0.0 {
        return map;
    }
    for (name, count) in top {
        let key = normalize_text(name);
        if key.is_empty() {
            continue;
        }
        let v = ((1.0 + (*count).max(0) as f64).ln() / denom).clamp(0.0, 1.0);
        let entry = map.entry(key).or_insert(0.0);
        if v > *entry {
            *entry = v;
        }
    }
    map
}

fn affinity_songs(top: &[(String, String, i64)]) -> HashMap<String, f64> {
    let max = top.iter().map(|(_, _, c)| (*c).max(0)).max().unwrap_or(0);
    let denom = (1.0 + max as f64).ln();
    let mut map: HashMap<String, f64> = HashMap::new();
    if denom <= 0.0 {
        return map;
    }
    for (title, artist, count) in top {
        let nt = normalize_text(title);
        if nt.is_empty() {
            continue;
        }
        let key = format!("{}\x1f{}", nt, normalize_text(artist));
        let v = ((1.0 + (*count).max(0) as f64).ln() / denom).clamp(0.0, 1.0);
        let entry = map.entry(key).or_insert(0.0);
        if v > *entry {
            *entry = v;
        }
    }
    map
}

fn build_context(
    profile: &DailyProfile,
    algo: &Value,
    catalog: HashMap<String, CatalogStat>,
) -> ScoreContext {
    let mut ctx = ScoreContext {
        artist_aff: affinity_artists(&profile.top_artists),
        song_aff: affinity_songs(&profile.top_songs),
        catalog,
        ..Default::default()
    };

    if let Some(strategies) = algo.get("strategies").and_then(|v| v.as_array()) {
        let total: f64 = strategies
            .iter()
            .filter_map(|s| s.get("weight").and_then(|w| w.as_f64()))
            .filter(|w| w.is_finite() && *w > 0.0)
            .sum();
        for s in strategies {
            let id = s.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if id.is_empty() {
                continue;
            }
            let w = s.get("weight").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let norm = if total > 0.0 { (w / total).clamp(0.0, 1.0) } else { 0.0 };
            ctx.strategy_weight.insert(id.clone(), norm);
            if let Some(reason) = s.get("reason").and_then(|v| v.as_str()) {
                if !reason.trim().is_empty() {
                    ctx.strategy_reason.insert(id, reason.trim().to_string());
                }
            }
        }
    }

    if let Some(seed) = algo.get("daily_seed").and_then(|v| v.as_i64()) {
        ctx.daily_seed = seed;
    }

    for e in &profile.exclusions {
        let nt = normalize_text(&e.title);
        if nt.is_empty() {
            continue;
        }
        let na = normalize_text(&e.artist);
        if na.is_empty() {
            ctx.exclude_title.insert(nt);
        } else {
            ctx.exclude_pair.insert((nt, na));
        }
    }
    ctx
}

fn is_excluded(c: &Candidate, ctx: &ScoreContext) -> bool {
    if ctx.exclude_title.contains(&c.normalized_title) {
        return true;
    }
    ctx.exclude_pair
        .contains(&(c.normalized_title.clone(), c.normalized_artist.clone()))
}

fn strategy_fallback_weight(strategy_id: &str) -> Option<f64> {
    match strategy_id {
        "server_pool" => Some(0.35),
        "server_fresh" => Some(0.30),
        _ => None,
    }
}

fn score_one(c: &Candidate, ctx: &ScoreContext) -> Option<ScoredItem> {
    if is_excluded(c, ctx) {
        return None;
    }

    let strat = ctx
        .strategy_weight
        .get(&c.strategy_id)
        .copied()
        .or(strategy_fallback_weight(&c.strategy_id))
        .or((c.weight > 0.0).then_some(c.weight))
        .unwrap_or(0.15);

    let rank = c.rank.max(0) as f64;
    let rank_rel = 1.0 / (1.0 + rank * 0.12);
    let source_quality = 0.6 * strat + 0.4 * rank_rel;

    let artist_aff = if c.normalized_artist.is_empty() {
        0.0
    } else {
        ctx.artist_aff.get(&c.normalized_artist).copied().unwrap_or(0.0)
    };
    let song_pair = format!("{}\x1f{}", c.normalized_title, c.normalized_artist);
    let song_aff = ctx.song_aff.get(&song_pair).copied().unwrap_or(0.0);

    let (popularity, freshness, penalty) = match ctx.catalog.get(&c.song_key) {
        Some(st) => {
            let hot = (st.hot_score / 100.0).clamp(0.0, 1.0);
            let plays = st.play.max(0) as f64;
            let finish_rate = (st.finish.max(0) as f64 / st.play.max(1) as f64).clamp(0.0, 1.0);
            let favorite_rate =
                (st.favorite.max(0) as f64 / st.play.max(1) as f64).clamp(0.0, 1.0);
            let engagement = (plays / (plays + 20.0)) * 0.5 + finish_rate * 0.3 + favorite_rate * 0.2;
            let pop = 0.5 * hot + 0.5 * engagement;
            let fresh = if st.age_days <= 14 {
                1.0
            } else if st.age_days <= 30 {
                0.4
            } else {
                0.0
            };
            let exposure_base = st.expose.max(st.click + st.play).max(1) as f64;
            let skip_rate = (st.skip.max(0) as f64 / exposure_base).clamp(0.0, 1.0);
            let dislike_rate = (st.dislike.max(0) as f64 / st.play.max(1) as f64).clamp(0.0, 1.0);
            (pop, fresh, skip_rate * 0.15 + dislike_rate * 0.35)
        }
        None => (0.0, 0.2, 0.0),
    };

    let score = (0.30 * source_quality
        + 0.24 * artist_aff
        + 0.12 * song_aff
        + 0.16 * popularity
        + 0.10 * strat
        + 0.08 * freshness
        - penalty)
        .clamp(0.0, 1.0);

    let reason = ctx
        .strategy_reason
        .get(&c.strategy_id)
        .cloned()
        .unwrap_or_else(|| match (c.strategy_id.as_str(), artist_aff >= 0.6) {
            ("server_pool", _) => "近期热门推荐".to_string(),
            ("server_fresh", _) => "新鲜发现".to_string(),
            (_, true) => "根据你常听的歌手".to_string(),
            _ => "为你推荐".to_string(),
        });

    Some(ScoredItem {
        candidate: c.clone(),
        score,
        reason,
    })
}

fn tie_hash(song_key: &str, seed: i64) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325 ^ (seed as u64);
    for b in song_key.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// 去掉排除项 → 统一打分 → 按 song_key 去重（保留最高分）→ 按种子稳定排序 →
/// 同歌手限流多样性重排；不足 limit 时第二轮放宽歌手限制补足。
fn rank_candidates(
    candidates: Vec<Candidate>,
    ctx: &ScoreContext,
    limit: usize,
) -> (Vec<ScoredItem>, usize, usize) {
    let total_in = candidates.len();
    let mut scored: Vec<ScoredItem> = candidates
        .into_iter()
        .filter_map(|c| score_one(&c, ctx))
        .collect();
    let excluded = total_in - scored.len();

    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                tie_hash(&a.candidate.song_key, ctx.daily_seed)
                    .cmp(&tie_hash(&b.candidate.song_key, ctx.daily_seed))
            })
    });

    let before_dedup = scored.len();
    let mut seen: HashSet<String> = HashSet::with_capacity(scored.len());
    let mut unique: Vec<ScoredItem> = Vec::with_capacity(scored.len());
    for item in scored {
        if seen.insert(item.candidate.song_key.clone()) {
            unique.push(item);
        }
    }
    let duplicates = before_dedup - unique.len();

    let mut selected: Vec<ScoredItem> = Vec::with_capacity(limit.min(unique.len()));
    let mut used = vec![false; unique.len()];
    let mut artist_counts: HashMap<String, usize> = HashMap::new();
    for pass in 0..2 {
        for (i, item) in unique.iter().enumerate() {
            if selected.len() >= limit {
                break;
            }
            if used[i] {
                continue;
            }
            let cap = if pass == 0 { ARTIST_CAP } else { usize::MAX };
            let artist = &item.candidate.normalized_artist;
            if !artist.is_empty()
                && artist_counts.get(artist).copied().unwrap_or(0) >= cap
            {
                continue;
            }
            used[i] = true;
            if !artist.is_empty() {
                *artist_counts.entry(artist.clone()).or_insert(0) += 1;
            }
            selected.push(item.clone());
        }
        if selected.len() >= limit {
            break;
        }
    }

    (selected, excluded, duplicates)
}

// ─── 服务端内存缓存 ────────────────────────────────────────────────

struct ScoreCacheEntry {
    at: Instant,
    value: Value,
}

static SCORE_CACHE: OnceLock<Mutex<HashMap<String, ScoreCacheEntry>>> = OnceLock::new();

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

/// 用户反馈变化（喜欢/不喜欢）后清掉该用户的打分缓存。
pub fn cache_remove(ciyuanxi_id: &str) {
    if let Some(cache) = SCORE_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            let prefix = format!("{ciyuanxi_id}|");
            guard.retain(|k, _| !k.starts_with(&prefix));
        }
    }
}

fn candidates_signature(candidates: &[Candidate], include_pool: bool) -> String {
    let mut hasher = Sha256::new();
    hasher.update(if include_pool { b"1" } else { b"0" });
    for c in candidates {
        hasher.update(c.title.as_bytes());
        hasher.update([0x1f]);
        hasher.update(c.artist.as_bytes());
        hasher.update([0x1f]);
        hasher.update(c.source.as_bytes());
        hasher.update([0x1f]);
        hasher.update(c.source_id.as_bytes());
        hasher.update([0x1f]);
        hasher.update(c.strategy_id.as_bytes());
        hasher.update([0x1f]);
        hasher.update(c.rank.to_le_bytes());
        hasher.update(c.weight.to_le_bytes());
        hasher.update([0x1e]);
    }
    hex::encode(hasher.finalize())
}

// ─── 数据库读取 / 写入 ─────────────────────────────────────────────

async fn load_catalog_stats(pool: &MySqlPool, song_keys: &[String]) -> HashMap<String, CatalogStat> {
    let mut map = HashMap::new();
    let mut unique: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for k in song_keys {
        if seen.insert(k.as_str()) {
            unique.push(k.as_str());
        }
    }
    for chunk in unique.chunks(200) {
        let mut qb: QueryBuilder<MySql> = QueryBuilder::new(
            "SELECT song_key, hot_score, expose_count, click_count, play_count, finish_count, \
             skip_count, favorite_count, dislike_count, \
             TIMESTAMPDIFF(DAY, first_seen_at, NOW() + INTERVAL 8 HOUR) AS age_days \
             FROM song_catalog WHERE song_key IN (",
        );
        {
            let mut sep = qb.separated(", ");
            for k in chunk {
                sep.push_bind(*k);
            }
        }
        qb.push(")");
        let rows = qb.build().fetch_all(pool).await.unwrap_or_default();
        for r in rows {
            let key: String = r.try_get("song_key").unwrap_or_default();
            if key.is_empty() {
                continue;
            }
            map.insert(
                key,
                CatalogStat {
                    hot_score: r.try_get::<f64, _>("hot_score").unwrap_or(0.0),
                    expose: r.try_get::<i64, _>("expose_count").unwrap_or(0),
                    click: r.try_get::<i64, _>("click_count").unwrap_or(0),
                    play: r.try_get::<i64, _>("play_count").unwrap_or(0),
                    finish: r.try_get::<i64, _>("finish_count").unwrap_or(0),
                    skip: r.try_get::<i64, _>("skip_count").unwrap_or(0),
                    favorite: r.try_get::<i64, _>("favorite_count").unwrap_or(0),
                    dislike: r.try_get::<i64, _>("dislike_count").unwrap_or(0),
                    age_days: r.try_get::<i64, _>("age_days").unwrap_or(0),
                },
            );
        }
    }
    map
}

async fn load_pool_candidates(pool: &MySqlPool) -> Vec<Candidate> {
    let rows = sqlx::query(
        "SELECT bucket, title, artist, album, duration_ms, cover_url, source, source_id, base_score \
         FROM recommend_candidate_pool \
         WHERE bucket IN ('hot', 'fresh') \
           AND (expires_at IS NULL OR expires_at > NOW() + INTERVAL 8 HOUR) \
         ORDER BY base_score DESC LIMIT ?",
    )
    .bind(POOL_LIMIT as i64)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    rows.iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let bucket: String = r.try_get("bucket").unwrap_or_default();
            let strategy_id = if bucket == "fresh" { "server_fresh" } else { "server_pool" };
            let base_score: f64 = r.try_get("base_score").unwrap_or(0.0);
            candidate_from_parts(
                &r.try_get::<String, _>("title").unwrap_or_default(),
                &r.try_get::<String, _>("artist").unwrap_or_default(),
                &r.try_get::<String, _>("album").unwrap_or_default(),
                r.try_get::<i64, _>("duration_ms").unwrap_or(0),
                &r.try_get::<String, _>("cover_url").unwrap_or_default(),
                &r.try_get::<String, _>("source").unwrap_or_default(),
                &r.try_get::<String, _>("source_id").unwrap_or_default(),
                strategy_id,
                i as i64,
                (base_score / 100.0).clamp(0.0, 1.0),
                "pool",
            )
        })
        .collect()
}

async fn upsert_catalog(pool: &MySqlPool, candidates: &[Candidate]) {
    let mut seen: HashSet<&str> = HashSet::new();
    let list: Vec<&Candidate> = candidates
        .iter()
        .filter(|c| seen.insert(c.song_key.as_str()))
        .take(200)
        .collect();
    if list.is_empty() {
        return;
    }
    for chunk in list.chunks(50) {
        let mut qb: QueryBuilder<MySql> = QueryBuilder::new(
            "INSERT INTO song_catalog (song_key, title, artist, normalized_title, normalized_artist, \
             album, duration_ms, cover_url, first_source, last_source, last_source_id, first_seen_at, last_seen_at) ",
        );
        qb.push_values(chunk, |mut b, c| {
            b.push_bind(&c.song_key)
                .push_bind(&c.title)
                .push_bind(&c.artist)
                .push_bind(&c.normalized_title)
                .push_bind(&c.normalized_artist)
                .push_bind(&c.album)
                .push_bind(c.duration_ms)
                .push_bind(&c.cover_url)
                .push_bind(&c.source)
                .push_bind(&c.source)
                .push_bind(&c.source_id)
                .push("NOW() + INTERVAL 8 HOUR")
                .push("NOW() + INTERVAL 8 HOUR");
        });
        qb.push(
            " ON DUPLICATE KEY UPDATE \
             title = IF(VALUES(title) <> '', VALUES(title), title), \
             artist = IF(VALUES(artist) <> '', VALUES(artist), artist), \
             album = IF(VALUES(album) <> '', VALUES(album), album), \
             duration_ms = IF(VALUES(duration_ms) > 0, VALUES(duration_ms), duration_ms), \
             cover_url = IF(VALUES(cover_url) <> '', VALUES(cover_url), cover_url), \
             last_source = IF(VALUES(last_source) <> '', VALUES(last_source), last_source), \
             last_source_id = IF(VALUES(last_source_id) <> '', VALUES(last_source_id), last_source_id), \
             last_seen_at = NOW() + INTERVAL 8 HOUR",
        );
        let _ = qb.build().execute(pool).await;
    }
}

async fn upsert_aliases(pool: &MySqlPool, candidates: &[Candidate]) {
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let list: Vec<&Candidate> = candidates
        .iter()
        .filter(|c| !c.source.is_empty() && !c.source_id.is_empty())
        .filter(|c| seen.insert((c.source.clone(), c.source_id.clone())))
        .take(200)
        .collect();
    if list.is_empty() {
        return;
    }
    for chunk in list.chunks(50) {
        let mut qb: QueryBuilder<MySql> = QueryBuilder::new(
            "INSERT INTO song_aliases (song_key, source, source_id, raw_title, raw_artist) ",
        );
        qb.push_values(chunk, |mut b, c| {
            b.push_bind(&c.song_key)
                .push_bind(&c.source)
                .push_bind(&c.source_id)
                .push_bind(&c.title)
                .push_bind(&c.artist);
        });
        qb.push(
            " ON DUPLICATE KEY UPDATE song_key = VALUES(song_key), raw_title = VALUES(raw_title), \
             raw_artist = VALUES(raw_artist), updated_at = NOW()",
        );
        let _ = qb.build().execute(pool).await;
    }
}

// ─── HTTP handler: score_daily_recommend ──────────────────────────

pub async fn score_daily_recommend(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let ciyuanxi_id = str_of(&data, "ciyuanxi_id");
    if ciyuanxi_id.is_empty() {
        return ctx.ok("ok", json!({ "require_login": true }));
    }

    let raw_candidates = match data.get("candidates").and_then(|v| v.as_array()) {
        Some(a) => a,
        None => return ctx.err(400, "缺少候选歌曲列表"),
    };
    if raw_candidates.len() > MAX_INPUT_CANDIDATES {
        return ctx.err(400, "候选歌曲过多");
    }
    let mut candidates: Vec<Candidate> =
        raw_candidates.iter().filter_map(candidate_from_value).collect();
    candidates.truncate(MAX_CANDIDATES);

    let limit = {
        let l = int_of(&data, "limit");
        if l <= 0 { DEFAULT_LIMIT } else { (l as usize).min(MAX_LIMIT) }
    };
    let include_pool = match data.get("include_pool") {
        Some(Value::Bool(false)) => false,
        Some(Value::Number(n)) if n.as_i64() == Some(0) => false,
        _ => true,
    };

    let today: Option<String> = sqlx::query_scalar(
        "SELECT DATE_FORMAT(NOW() + INTERVAL 8 HOUR, '%Y-%m-%d')",
    )
    .fetch_one(pool)
    .await
    .ok();
    let today = match today {
        Some(d) if !d.is_empty() => d,
        _ => return ctx.err(500, "服务器错误"),
    };

    let signature = candidates_signature(&candidates, include_pool);
    let cache_key = format!("{ciyuanxi_id}|{today}|{limit}|{signature}");
    if let Some(cached) = score_cache_get(&cache_key) {
        return ctx.ok("ok", cached);
    }

    let profile = load_daily_profile(pool, &ciyuanxi_id).await;
    let algo_dsl = build_algorithm(
        &ciyuanxi_id,
        &today,
        &profile.top_artists,
        &profile.top_songs,
        profile.total_plays,
        profile.active_days,
        profile.exclusions.clone(),
    );
    let algo = serde_json::to_value(&algo_dsl).unwrap_or_else(|_| json!({}));

    if include_pool {
        let pool_candidates = load_pool_candidates(pool).await;
        candidates.extend(pool_candidates);
    }

    let song_keys: Vec<String> = candidates.iter().map(|c| c.song_key.clone()).collect();
    let catalog = load_catalog_stats(pool, &song_keys).await;
    let score_ctx = build_context(&profile, &algo, catalog);

    let (selected, excluded, duplicates) = rank_candidates(candidates.clone(), &score_ctx, limit);

    // 候选元数据逐步沉淀到统一目录与来源别名（只保留实际可复用的来源 ID）
    upsert_catalog(pool, &candidates).await;
    upsert_aliases(pool, &candidates).await;

    let items: Vec<Value> = selected
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let c = &item.candidate;
            json!({
                "position": idx + 1,
                "song_key": c.song_key,
                "song_name": c.title,
                "singer": c.artist,
                "album": c.album,
                "duration_ms": c.duration_ms,
                "cover_url": c.cover_url,
                "source": c.source,
                "source_id": c.source_id,
                "strategy_id": c.strategy_id,
                "origin": c.origin,
                "reason": item.reason,
                "score": (item.score * 10000.0).round() / 10000.0,
            })
        })
        .collect();

    let result = json!({
        "version": 1,
        "date": today,
        "model_version": MODEL_VERSION,
        "daily_seed": score_ctx.daily_seed,
        "limit": limit,
        "total_candidates": candidates.len(),
        "excluded": excluded,
        "duplicates": duplicates,
        "items": items,
    });

    score_cache_put(cache_key, result.clone());
    ctx.ok("ok", result)
}

// ─── HTTP handler: report_recommend_events ────────────────────────

fn canonical_event_type(raw: &str) -> Option<&'static str> {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "expose" | "impression" => Some("expose"),
        "click" => Some("click"),
        "play" => Some("play"),
        "finish" | "complete" | "complete_play" | "finished" => Some("finish"),
        "skip" => Some("skip"),
        "favorite" | "like" => Some("favorite"),
        "playlist" | "add_to_playlist" => Some("playlist"),
        "dislike" => Some("dislike"),
        _ => None,
    }
}

#[derive(Default)]
struct CounterDelta {
    expose: i64,
    click: i64,
    play: i64,
    finish: i64,
    skip: i64,
    favorite: i64,
    dislike: i64,
}

impl CounterDelta {
    fn bump(&mut self, event_type: &str) {
        match event_type {
            "expose" => self.expose += 1,
            "click" => self.click += 1,
            "play" => self.play += 1,
            "finish" => self.finish += 1,
            "skip" => self.skip += 1,
            "favorite" | "playlist" => self.favorite += 1,
            "dislike" => self.dislike += 1,
            _ => {}
        }
    }
}

struct PendingCatalog {
    title: String,
    artist: String,
    normalized_title: String,
    normalized_artist: String,
    source: String,
    source_id: String,
    delta: CounterDelta,
}

pub async fn report_recommend_events(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let ciyuanxi_id = str_of(&data, "ciyuanxi_id");
    if ciyuanxi_id.is_empty() {
        return ctx.ok("ok", json!({ "ok": false, "require_login": true }));
    }
    let events = match data.get("events").and_then(|v| v.as_array()) {
        Some(a) => a,
        None => return ctx.err(400, "缺少事件列表"),
    };
    if events.len() > MAX_EVENTS {
        return ctx.err(400, "事件列表超限");
    }
    if events.is_empty() {
        return ctx.ok("ok", json!({ "accepted": 0, "received": 0 }));
    }

    let mut accepted: i64 = 0;
    let mut pending: HashMap<String, PendingCatalog> = HashMap::new();

    for ev in events {
        let raw_type = str_of(ev, "event_type");
        let Some(event_type) = canonical_event_type(&raw_type) else {
            continue;
        };
        let title = clip_chars(str_of(ev, "song_name").trim(), 200);
        if title.is_empty() {
            continue;
        }
        let artist = clip_chars(str_of(ev, "singer").trim(), 200);
        let normalized_title = normalize_text(&title);
        let normalized_artist = normalize_text(&artist);
        let song_key = {
            let given = str_of(ev, "song_key");
            let g = given.trim();
            if g.len() == 64 && g.chars().all(|c| c.is_ascii_hexdigit()) {
                g.to_ascii_lowercase()
            } else {
                song_key_from_normalized(&normalized_title, &normalized_artist)
            }
        };
        if song_key.is_empty() || normalized_title.is_empty() {
            continue;
        }
        let scene = {
            let s = clip_chars(str_of(ev, "scene").trim(), 32);
            if s.is_empty() { "daily".to_string() } else { s }
        };
        let strategy_id = clip_chars(str_of(ev, "strategy_id").trim(), 32);
        let source = clip_chars(str_of(ev, "source").trim(), 32);
        let source_id = clip_chars(str_of(ev, "source_id").trim(), 128);
        let position = int_of(ev, "position").clamp(0, 10_000) as i32;
        let play_ms = int_of(ev, "play_ms").clamp(0, 3_600_000) as u32;
        let model_version = {
            let m = clip_chars(str_of(ev, "model_version").trim(), 32);
            if m.is_empty() { MODEL_VERSION.to_string() } else { m }
        };
        let event_id = {
            let id = clip_chars(str_of(ev, "event_id").trim(), 64);
            if id.is_empty() { None } else { Some(id) }
        };

        let res = sqlx::query(
            "INSERT IGNORE INTO recommend_events \
             (ciyuanxi_id, event_id, song_key, song_name, singer, event_type, scene, \
              strategy_id, source, source_id, position, play_ms, model_version, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NOW() + INTERVAL 8 HOUR)",
        )
        .bind(&ciyuanxi_id)
        .bind(&event_id)
        .bind(&song_key)
        .bind(&title)
        .bind(&artist)
        .bind(event_type)
        .bind(&scene)
        .bind(&strategy_id)
        .bind(&source)
        .bind(&source_id)
        .bind(position)
        .bind(play_ms)
        .bind(&model_version)
        .execute(pool)
        .await;

        match res {
            Ok(r) if r.rows_affected() > 0 => {
                accepted += 1;
                let entry = pending.entry(song_key).or_insert_with(|| PendingCatalog {
                    title: title.clone(),
                    artist: artist.clone(),
                    normalized_title: normalized_title.clone(),
                    normalized_artist: normalized_artist.clone(),
                    source: source.clone(),
                    source_id: source_id.clone(),
                    delta: CounterDelta::default(),
                });
                if entry.source_id.is_empty() && !source_id.is_empty() {
                    entry.source = source.clone();
                    entry.source_id = source_id.clone();
                }
                entry.delta.bump(event_type);
            }
            Ok(_) => {}
            Err(e) => {
                tracing::warn!("recommend_events insert failed: {e}");
                return ctx.err(500, "服务器错误");
            }
        }
    }

    for (key, p) in &pending {
        let d = &p.delta;
        let res = sqlx::query(
            "INSERT INTO song_catalog \
             (song_key, title, artist, normalized_title, normalized_artist, first_source, last_source, last_source_id, \
              expose_count, click_count, play_count, finish_count, skip_count, favorite_count, dislike_count, \
              first_seen_at, last_seen_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NOW() + INTERVAL 8 HOUR, NOW() + INTERVAL 8 HOUR) \
             ON DUPLICATE KEY UPDATE \
              title = IF(VALUES(title) <> '', VALUES(title), title), \
              artist = IF(VALUES(artist) <> '', VALUES(artist), artist), \
              last_source = IF(VALUES(last_source) <> '', VALUES(last_source), last_source), \
              last_source_id = IF(VALUES(last_source_id) <> '', VALUES(last_source_id), last_source_id), \
              expose_count = expose_count + VALUES(expose_count), \
              click_count = click_count + VALUES(click_count), \
              play_count = play_count + VALUES(play_count), \
              finish_count = finish_count + VALUES(finish_count), \
              skip_count = skip_count + VALUES(skip_count), \
              favorite_count = favorite_count + VALUES(favorite_count), \
              dislike_count = dislike_count + VALUES(dislike_count), \
              last_seen_at = NOW() + INTERVAL 8 HOUR",
        )
        .bind(key)
        .bind(&p.title)
        .bind(&p.artist)
        .bind(&p.normalized_title)
        .bind(&p.normalized_artist)
        .bind(&p.source)
        .bind(&p.source)
        .bind(&p.source_id)
        .bind(d.expose)
        .bind(d.click)
        .bind(d.play)
        .bind(d.finish)
        .bind(d.skip)
        .bind(d.favorite)
        .bind(d.dislike)
        .execute(pool)
        .await;
        if let Err(e) = res {
            tracing::warn!("song_catalog counter update failed: {e}");
        }
    }

    ctx.ok(
        "ok",
        json!({ "accepted": accepted, "received": events.len() as i64 }),
    )
}

// ─── 后台维护：事件清理 / 日指标 / 热度分 / 候选池 ─────────────────

async fn prune_recommend_events(pool: &MySqlPool) -> u64 {
    sqlx::query(
        "DELETE FROM recommend_events \
         WHERE created_at < (NOW() + INTERVAL 8 HOUR) - INTERVAL ? DAY LIMIT 5000",
    )
    .bind(EVENT_RETENTION_DAYS)
    .execute(pool)
    .await
    .map(|r| r.rows_affected())
    .unwrap_or(0)
}

async fn aggregate_recommend_metrics(pool: &MySqlPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO recommend_metrics_daily \
         (stat_date, scene, model_version, exposures, clicks, plays, finishes, skips, favorites, dislikes, unique_users) \
         SELECT DATE(created_at) AS stat_date, scene, model_version, \
           SUM(event_type = 'expose'), SUM(event_type = 'click'), SUM(event_type = 'play'), \
           SUM(event_type = 'finish'), SUM(event_type = 'skip'), \
           SUM(event_type IN ('favorite', 'playlist')), SUM(event_type = 'dislike'), \
           COUNT(DISTINCT ciyuanxi_id) \
         FROM recommend_events \
         WHERE created_at >= DATE_SUB(NOW() + INTERVAL 8 HOUR, INTERVAL 3 DAY) \
         GROUP BY DATE(created_at), scene, model_version \
         ON DUPLICATE KEY UPDATE \
           exposures = VALUES(exposures), clicks = VALUES(clicks), plays = VALUES(plays), \
           finishes = VALUES(finishes), skips = VALUES(skips), favorites = VALUES(favorites), \
           dislikes = VALUES(dislikes), unique_users = VALUES(unique_users)",
    )
    .execute(pool)
    .await
    .map(|_| ())
}

async fn refresh_catalog_hot_score(pool: &MySqlPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE song_catalog c \
         JOIN ( \
           SELECT song_key, \
             SUM(event_type = 'expose') AS e, \
             SUM(event_type = 'click') AS cl, \
             SUM(event_type = 'play') AS p, \
             SUM(event_type = 'finish') AS f, \
             SUM(event_type = 'skip') AS s, \
             SUM(event_type IN ('favorite', 'playlist')) AS fav, \
             SUM(event_type = 'dislike') AS d \
           FROM recommend_events \
           WHERE created_at >= DATE_SUB(NOW() + INTERVAL 8 HOUR, INTERVAL ? DAY) \
           GROUP BY song_key \
         ) t ON t.song_key = c.song_key \
         SET c.hot_score = LEAST(100, GREATEST(0, \
           ((t.cl * 1.0 + t.p * 1.2 + t.f * 1.8 + t.fav * 4.0) / (8.0 + t.e * 0.25 + t.cl + t.p)) * 20.0 \
           - t.s * 0.6 - t.d * 2.5))",
    )
    .bind(HOT_WINDOW_DAYS)
    .execute(pool)
    .await?;

    sqlx::query(
        "UPDATE song_catalog c SET c.hot_score = 0 \
         WHERE c.hot_score <> 0 AND NOT EXISTS ( \
           SELECT 1 FROM recommend_events e \
           WHERE e.song_key = c.song_key \
             AND e.created_at >= DATE_SUB(NOW() + INTERVAL 8 HOUR, INTERVAL ? DAY) \
         )",
    )
    .bind(HOT_WINDOW_DAYS)
    .execute(pool)
    .await?;
    Ok(())
}

async fn rebuild_candidate_pool(pool: &MySqlPool) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM recommend_candidate_pool WHERE bucket IN ('hot', 'fresh')")
        .execute(pool)
        .await?;

    sqlx::query(
        "INSERT INTO recommend_candidate_pool \
         (bucket, song_key, title, artist, album, duration_ms, cover_url, source, source_id, base_score, expires_at) \
         SELECT 'hot', song_key, title, artist, album, duration_ms, cover_url, last_source, last_source_id, \
           hot_score, DATE_ADD(NOW() + INTERVAL 8 HOUR, INTERVAL 7 DAY) \
         FROM song_catalog \
         WHERE hot_score > 0 AND last_source <> '' AND last_source_id <> '' AND song_key <> '' \
         ORDER BY hot_score DESC, last_seen_at DESC LIMIT 300",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO recommend_candidate_pool \
         (bucket, song_key, title, artist, album, duration_ms, cover_url, source, source_id, base_score, expires_at) \
         SELECT 'fresh', song_key, title, artist, album, duration_ms, cover_url, last_source, last_source_id, \
           20.0 + hot_score * 0.5, DATE_ADD(NOW() + INTERVAL 8 HOUR, INTERVAL 7 DAY) \
         FROM song_catalog \
         WHERE first_seen_at >= DATE_SUB(NOW() + INTERVAL 8 HOUR, INTERVAL 14 DAY) \
           AND last_source <> '' AND last_source_id <> '' AND song_key <> '' \
         ORDER BY first_seen_at DESC LIMIT 200",
    )
    .execute(pool)
    .await?;

    // 同一歌曲同时属于 hot/fresh 时 uk_bucket_song 允许（桶不同），无需额外处理
    Ok(())
}

async fn prune_candidate_pool(pool: &MySqlPool) {
    let _ = sqlx::query(
        "DELETE FROM recommend_candidate_pool \
         WHERE expires_at IS NOT NULL AND expires_at < NOW() + INTERVAL 8 HOUR",
    )
    .execute(pool)
    .await;
}

/// 单轮维护（供后台任务与测试调用）。
pub async fn run_maintenance_once(pool: &MySqlPool) {
    let pruned = prune_recommend_events(pool).await;
    prune_candidate_pool(pool).await;
    if let Err(e) = aggregate_recommend_metrics(pool).await {
        tracing::warn!("recommend metrics aggregate failed: {e}");
    }
    if let Err(e) = refresh_catalog_hot_score(pool).await {
        tracing::warn!("recommend hot score refresh failed: {e}");
    }
    if let Err(e) = rebuild_candidate_pool(pool).await {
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

// ─── 单元测试（纯函数） ───────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use xianyu_core::music::recommend::DslExclusionSong;

    fn cand(title: &str, artist: &str, source: &str, rank: i64, strategy: &str) -> Candidate {
        candidate_from_parts(
            title, artist, "", 0, "", source, "sid", strategy, rank, 0.0, "client",
        )
        .expect("valid candidate")
    }

    fn sample_profile() -> DailyProfile {
        DailyProfile {
            top_artists: vec![("周杰伦".to_string(), 30), ("林俊杰".to_string(), 10)],
            top_songs: vec![("晴天".to_string(), "周杰伦".to_string(), 12)],
            total_plays: 42,
            active_days: 6,
            exclusions: vec![DslExclusionSong {
                title: "晴天".to_string(),
                artist: "周杰伦".to_string(),
            }],
        }
    }

    fn sample_algo() -> Value {
        json!({
            "daily_seed": 123456789i64,
            "strategies": [
                {"id": "artist_explore", "type": "artist_search", "weight": 0.45, "queries": [], "reason": "根据你常听的歌手"},
                {"id": "song_recall", "type": "song_search", "weight": 0.25, "queries": [], "reason": "根据你常听的歌曲"},
                {"id": "fresh_discover", "type": "keyword_search", "weight": 0.30, "queries": [], "reason": "为你发现新歌"},
            ]
        })
    }

    #[test]
    fn normalize_ignores_case_width_and_punctuation() {
        assert_eq!(normalize_text(" 晴天 (Live) "), "晴天");
        assert_eq!(normalize_text("七里香（现场版）"), "七里香");
        assert_eq!(normalize_text("A-Lin"), "alin");
        assert_eq!(normalize_text("ＡＢＣ"), "ａｂｃ");
        assert_eq!(normalize_text("   "), "");
    }

    #[test]
    fn song_key_is_deterministic_and_normalized() {
        let a = song_key("晴天 (Live)", "周杰伦");
        let b = song_key("晴天", "周 杰伦");
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
        assert_ne!(a, song_key("晴天", "林俊杰"));
    }

    #[test]
    fn excluded_song_is_filtered_and_duplicates_merged() {
        let profile = sample_profile();
        let algo = sample_algo();
        let ctx = build_context(&profile, &algo, HashMap::new());
        let candidates = vec![
            // 排除项：晴天/周杰伦
            cand("晴天", "周杰伦", "kg", 0, "artist_explore"),
            // 同歌不同写法 + 两个来源，保留最高分，最终只出一条
            cand("七里香", "周杰伦", "kg", 0, "artist_explore"),
            cand("七里香 (Live)", "周杰伦", "wy", 1, "artist_explore"),
            cand("江南", "林俊杰", "wy", 3, "fresh_discover"),
        ];
        let (selected, excluded, duplicates) = rank_candidates(candidates, &ctx, 30);
        assert_eq!(excluded, 1);
        assert_eq!(duplicates, 1);
        assert_eq!(selected.len(), 2);
        assert!(selected.iter().all(|i| !(i.candidate.title == "晴天")));
        let qlx = selected.iter().find(|i| i.candidate.title == "七里香").unwrap();
        assert_eq!(qlx.candidate.source, "kg");
    }

    #[test]
    fn hot_catalog_stat_beats_cold_candidate() {
        let profile = sample_profile();
        let algo = sample_algo();
        let a = cand("稻香", "周杰伦", "kg", 2, "artist_explore");
        let b = cand("冷门歌", "其他歌手", "kg", 2, "artist_explore");
        let mut catalog = HashMap::new();
        catalog.insert(
            b.song_key.clone(),
            CatalogStat { hot_score: 0.0, age_days: 100, expose: 100, skip: 70, dislike: 5, ..Default::default() },
        );
        catalog.insert(
            a.song_key.clone(),
            CatalogStat { hot_score: 80.0, play: 40, finish: 32, favorite: 8, age_days: 3, expose: 50, click: 20, ..Default::default() },
        );
        let ctx = build_context(&profile, &algo, catalog);
        let (selected, _, _) = rank_candidates(vec![b.clone(), a.clone()], &ctx, 10);
        assert_eq!(selected[0].candidate.song_key, a.song_key);
        assert!(selected[0].score > selected[1].score);
    }

    #[test]
    fn artist_cap_enforced_in_first_pass() {
        let profile = DailyProfile::default();
        let algo = sample_algo();
        let ctx = build_context(&profile, &algo, HashMap::new());
        let mut candidates = Vec::new();
        for i in 0..8 {
            candidates.push(cand(&format!("周杰伦歌曲{i}"), "周杰伦", "kg", i, "artist_explore"));
        }
        candidates.push(cand("江南", "林俊杰", "wy", 0, "fresh_discover"));
        candidates.push(cand("可惜没如果", "林俊杰", "wy", 1, "fresh_discover"));
        let (selected, _, _) = rank_candidates(candidates, &ctx, 5);
        assert_eq!(selected.len(), 5);
        let zjl = selected.iter().filter(|i| i.candidate.artist == "周杰伦").count();
        assert!(zjl <= ARTIST_CAP, "周杰伦出现 {zjl} 首，超过上限");
        assert_eq!(selected.iter().filter(|i| i.candidate.artist == "林俊杰").count(), 2);
    }

    #[test]
    fn artist_cap_relaxes_when_pool_is_small() {
        let profile = DailyProfile::default();
        let algo = sample_algo();
        let ctx = build_context(&profile, &algo, HashMap::new());
        let candidates: Vec<Candidate> = (0..6)
            .map(|i| cand(&format!("歌曲{i}"), "同一歌手", "kg", i, "artist_explore"))
            .collect();
        let (selected, _, _) = rank_candidates(candidates, &ctx, 5);
        assert_eq!(selected.len(), 5);
    }

    #[test]
    fn ranking_is_deterministic_for_same_seed() {
        let profile = DailyProfile::default();
        let algo = sample_algo();
        let make = || {
            (0..10)
                .map(|i| cand(&format!("同名歌曲{i}"), "同一歌手", "kg", 1, "artist_explore"))
                .collect::<Vec<_>>()
        };
        let ctx1 = build_context(&profile, &algo, HashMap::new());
        let ctx2 = build_context(&profile, &algo, HashMap::new());
        let (s1, _, _) = rank_candidates(make(), &ctx1, 10);
        let (s2, _, _) = rank_candidates(make(), &ctx2, 10);
        let k1: Vec<&str> = s1.iter().map(|i| i.candidate.song_key.as_str()).collect();
        let k2: Vec<&str> = s2.iter().map(|i| i.candidate.song_key.as_str()).collect();
        assert_eq!(k1, k2);
    }

    #[test]
    fn event_type_aliases_are_canonical() {
        assert_eq!(canonical_event_type("impression"), Some("expose"));
        assert_eq!(canonical_event_type("EXPOSE"), Some("expose"));
        assert_eq!(canonical_event_type("complete_play"), Some("finish"));
        assert_eq!(canonical_event_type("add_to_playlist"), Some("playlist"));
        assert_eq!(canonical_event_type("unknown"), None);
        for t in EVENT_TYPES {
            assert_eq!(canonical_event_type(t), Some(*t));
        }
    }

    #[test]
    fn candidate_from_value_clips_and_ignores_bad_input() {
        assert!(candidate_from_value(&json!({"singer": "周杰伦"})).is_none());
        assert!(candidate_from_value(&json!({"song_name": "   ", "singer": "x"})).is_none());
        let c = candidate_from_value(&json!({
            "song_name": "晴天",
            "singer": "周杰伦",
            "source": "kg",
            "source_id": "abc123",
            "rank": 3,
            "strategy_id": "artist_explore"
        }))
        .unwrap();
        assert_eq!(c.source, "kg");
        assert_eq!(c.source_id, "abc123");
        assert_eq!(c.rank, 3);
        assert_eq!(c.strategy_id, "artist_explore");
    }
}
