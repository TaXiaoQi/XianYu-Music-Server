//! 每日推荐领域层：纯模型与规则，不依赖数据库、HTTP 或进程状态。

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use xianyu_core::music::recommend::DslExclusionSong;

pub const MODEL_VERSION: &str = "daily-v1-rules";
pub const MAX_CANDIDATES: usize = 300;
pub const MAX_INPUT_CANDIDATES: usize = 1000;
pub const DEFAULT_LIMIT: usize = 30;
pub const MAX_LIMIT: usize = 50;
pub const ARTIST_CAP: usize = 3;
pub const MAX_EVENTS: usize = 200;
pub const EVENT_RETENTION_DAYS: i32 = 30;
pub const HOT_WINDOW_DAYS: i32 = 7;
pub const POOL_LIMIT: usize = 60;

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

pub(crate) fn song_key_from_normalized(
    normalized_title: &str,
    normalized_artist: &str,
) -> String {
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

pub fn clip_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

fn val_str(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string()
}

fn val_int(v: &Value, key: &str) -> i64 {
    v.get(key)
        .and_then(|x| {
            x.as_i64()
                .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
        })
        .unwrap_or(0)
}

fn pick_str(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        let s = val_str(v, k);
        if !s.trim().is_empty() {
            return s;
        }
    }
    String::new()
}

// ─── 画像 / 候选 / 打分上下文 ─────────────────────────────────────

/// 每日推荐画像快照（近 90 天播放 + 收藏/歌单喜欢 + 不喜欢）。
#[derive(Clone, Debug, Default)]
pub struct DailyProfile {
    pub top_artists: Vec<(String, i64)>,
    pub top_songs: Vec<(String, String, i64)>,
    pub total_plays: i64,
    pub active_days: i64,
    pub exclusions: Vec<DslExclusionSong>,
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) album: String,
    pub(crate) duration_ms: i64,
    pub(crate) cover_url: String,
    pub(crate) source: String,
    pub(crate) source_id: String,
    pub(crate) strategy_id: String,
    pub(crate) rank: i64,
    pub(crate) weight: f64,
    /// 歌曲真实发行时间（UTC epoch 秒；0=未知）。
    pub(crate) release_at: i64,
    pub(crate) origin: &'static str,
    pub(crate) normalized_title: String,
    pub(crate) normalized_artist: String,
    pub(crate) song_key: String,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn candidate_from_parts(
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
        release_at: 0,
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
    let duration = val_int(v, "duration_ms").max(val_int(v, "duration"));
    let rank = {
        let r = val_int(v, "rank");
        if r > 0 { r } else { val_int(v, "source_rank").max(val_int(v, "search_rank")) }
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
    .map(|mut c| {
        c.release_at = extract_release_at(v);
        c
    })
}

/// 解析 `YYYY-MM-DD` 为 UTC epoch 秒（纯算法，Hinnant days-from-civil）。
fn parse_ymd_utc(s: &str) -> Option<i64> {
    let mut parts = s.trim().splitn(3, |c| c == '-' || c == '/');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d_raw = parts.next()?;
    if d_raw.len() < 2 {
        return None;
    }
    let d: i64 = d_raw[..2].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1900..=2100).contains(&y) {
        return None;
    }
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = (if y2 >= 0 { y2 } else { y2 - 399 }) / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400)
}

fn normalize_release_number(n: i64) -> i64 {
    if n > 100_000_000_000 {
        n / 1000
    } else if (1900..=2100).contains(&n) {
        parse_ymd_utc(&format!("{n}-01-01")).unwrap_or(0)
    } else if n >= 946_684_800 {
        n
    } else {
        0
    }
}

/// 从候选 JSON 的可选发行时间字段解析 UTC epoch 秒（支持秒/毫秒/日期字符串/年份）。
/// 旧客户端不带该字段时返回 0（未知，不影响兼容）。
pub(crate) fn extract_release_at(v: &Value) -> i64 {
    const KEYS: &[&str] = &[
        "release_ts",
        "release_at",
        "releaseDate",
        "release_date",
        "releaseTime",
        "release_time",
        "publishTime",
        "publish_time",
        "date",
        "year",
    ];
    for key in KEYS {
        let Some(x) = v.get(*key) else { continue };
        let parsed = if let Some(n) = x.as_i64() {
            normalize_release_number(n)
        } else if let Some(n) = x.as_f64() {
            if n.is_finite() && n > 0.0 {
                normalize_release_number(n as i64)
            } else {
                0
            }
        } else if let Some(s) = x.as_str() {
            let s = s.trim();
            if s.is_empty() {
                0
            } else if let Ok(n) = s.parse::<i64>() {
                normalize_release_number(n)
            } else {
                parse_ymd_utc(s).unwrap_or(0)
            }
        } else {
            0
        };
        if parsed > 0 {
            return parsed;
        }
    }
    0
}

#[derive(Clone, Debug, Default)]
pub struct CatalogStat {
    pub(crate) hot_score: f64,
    pub(crate) expose: i64,
    pub(crate) click: i64,
    pub(crate) play: i64,
    pub(crate) finish: i64,
    pub(crate) skip: i64,
    pub(crate) favorite: i64,
    pub(crate) dislike: i64,
    pub(crate) age_days: i64,
    /// 真实发行时间（UTC epoch 秒；0=未知）。
    pub(crate) release_at: i64,
}

#[derive(Clone, Debug)]
pub struct ScoredItem {
    pub(crate) candidate: Candidate,
    pub(crate) score: f64,
    pub(crate) reason: String,
}

impl ScoredItem {
    pub(crate) fn to_item_json(&self, position: usize) -> Value {
        let c = &self.candidate;
        json!({
            "position": position,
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
            "reason": self.reason,
            "score": (self.score * 10000.0).round() / 10000.0,
        })
    }
}

#[derive(Default)]
pub struct ScoreContext {
    strategy_weight: HashMap<String, f64>,
    strategy_reason: HashMap<String, String>,
    artist_aff: HashMap<String, f64>,
    song_aff: HashMap<String, f64>,
    exclude_pair: HashSet<(String, String)>,
    exclude_title: HashSet<String>,
    catalog: HashMap<String, CatalogStat>,
    pub(crate) daily_seed: i64,
    pub(crate) now_ts: i64,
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

pub(crate) fn build_context(
    profile: &DailyProfile,
    algo: &Value,
    catalog: HashMap<String, CatalogStat>,
    now_ts: i64,
) -> ScoreContext {
    let mut ctx = ScoreContext {
        artist_aff: affinity_artists(&profile.top_artists),
        song_aff: affinity_songs(&profile.top_songs),
        catalog,
        now_ts,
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

/// 单个候选的原始特征（规则 v1 与 v2 模型/学习排序共用；不含 CF/疲劳等扩展特征）。
#[derive(Clone, Debug)]
pub(crate) struct BaseParts {
    pub candidate: Candidate,
    pub reason: String,
    pub strategy_weight: f64,
    pub source_quality: f64,
    pub artist_aff: f64,
    pub song_aff: f64,
    pub popularity: f64,
    pub freshness: f64,
    /// v2 规则/LR 使用的新鲜度：优先真实发行时间，缺失时回退首次入库时间。
    pub freshness_v2: f64,
    /// 新歌亲和度 = 发行新鲜强度 × 歌手亲密度（0..1）。
    pub new_release_aff: f64,
    pub skip_rate: f64,
    pub dislike_rate: f64,
}

/// 纯函数：返回 (freshness_v2, new_release_strength)。
/// 优先真实发行时间；缺失时只有已入 `song_catalog` 的歌曲才用首次入库年龄兜底，
/// 绝不把“最近有人播放某首老歌”当作新歌。
pub(crate) fn release_freshness(
    c: &Candidate,
    st: Option<&CatalogStat>,
    now_ts: i64,
) -> (f64, f64) {
    let rel_raw = if c.release_at > 0 {
        c.release_at
    } else {
        st.map(|s| s.release_at).unwrap_or(0)
    };
    // 发行时间合法性：不早于 20 年前、不超过未来 7 天
    let sane = rel_raw > 0
        && rel_raw >= now_ts - 20 * 365 * 86_400
        && rel_raw <= now_ts + 7 * 86_400;
    if sane {
        let age = (now_ts - rel_raw).max(0) as f64 / 86_400.0;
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
    if let Some(st) = st {
        let age = st.age_days.max(0) as f64;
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
}

impl ScoreContext {
    pub(crate) fn base_parts(&self, c: &Candidate) -> Option<BaseParts> {
        if is_excluded(c, self) {
            return None;
        }

        let strat = self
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
            self.artist_aff.get(&c.normalized_artist).copied().unwrap_or(0.0)
        };
        let song_pair = format!("{}\x1f{}", c.normalized_title, c.normalized_artist);
        let song_aff = self.song_aff.get(&song_pair).copied().unwrap_or(0.0);

        let st = self.catalog.get(&c.song_key);
        let (popularity, freshness, skip_rate, dislike_rate) = match st {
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
                (pop, fresh, skip_rate, dislike_rate)
            }
            None => (0.0, 0.2, 0.0, 0.0),
        };

        let (freshness_v2, new_strength) = release_freshness(c, st, self.now_ts);
        let new_release_aff = (new_strength * artist_aff).clamp(0.0, 1.0);

        let base_reason = self
            .strategy_reason
            .get(&c.strategy_id)
            .cloned()
            .unwrap_or_else(|| match (c.strategy_id.as_str(), artist_aff >= 0.6) {
                ("server_pool", _) => "近期热门推荐".to_string(),
                ("server_fresh", _) => "新鲜发现".to_string(),
                (_, true) => "根据你常听的歌手".to_string(),
                _ => "为你推荐".to_string(),
            });
        let reason = if new_release_aff >= 0.28 && !c.artist.is_empty() {
            format!("你喜欢的歌手 {} 有新歌", clip_chars(c.artist.trim(), 30))
        } else {
            base_reason
        };

        Some(BaseParts {
            candidate: c.clone(),
            reason,
            strategy_weight: strat,
            source_quality,
            artist_aff,
            song_aff,
            popularity,
            freshness,
            freshness_v2,
            new_release_aff,
            skip_rate,
            dislike_rate,
        })
    }
}

/// 原规则 v1 打分（保持历史权重完全不变，作为 A/B 对照组基线）。
pub(crate) fn legacy_score_from_parts(p: &BaseParts) -> f64 {
    let penalty = p.skip_rate * 0.15 + p.dislike_rate * 0.35;
    (0.30 * p.source_quality
        + 0.24 * p.artist_aff
        + 0.12 * p.song_aff
        + 0.16 * p.popularity
        + 0.10 * p.strategy_weight
        + 0.08 * p.freshness
        - penalty)
        .clamp(0.0, 1.0)
}

fn score_one(c: &Candidate, ctx: &ScoreContext) -> Option<ScoredItem> {
    let p = ctx.base_parts(c)?;
    let score = legacy_score_from_parts(&p);
    Some(ScoredItem {
        candidate: p.candidate,
        score,
        reason: p.reason,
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
pub(crate) fn rank_candidates(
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

pub(crate) fn candidates_signature(candidates: &[Candidate], include_pool: bool) -> String {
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

// ─── 输入命令（JSON -> 领域对象） ─────────────────────────────────

pub struct ScoreCommand {
    pub candidates: Vec<Candidate>,
    pub limit: usize,
    pub include_pool: bool,
}

pub fn parse_score_command(data: &Value) -> Result<ScoreCommand, &'static str> {
    let raw_candidates = data
        .get("candidates")
        .and_then(|v| v.as_array())
        .ok_or("缺少候选歌曲列表")?;
    if raw_candidates.len() > MAX_INPUT_CANDIDATES {
        return Err("候选歌曲过多");
    }
    let mut candidates: Vec<Candidate> =
        raw_candidates.iter().filter_map(candidate_from_value).collect();
    candidates.truncate(MAX_CANDIDATES);

    let limit = {
        let l = val_int(data, "limit");
        if l <= 0 { DEFAULT_LIMIT } else { (l as usize).min(MAX_LIMIT) }
    };
    let include_pool = match data.get("include_pool") {
        Some(Value::Bool(false)) => false,
        Some(Value::Number(n)) if n.as_i64() == Some(0) => false,
        _ => true,
    };
    Ok(ScoreCommand { candidates, limit, include_pool })
}

// ─── 行为事件解析 / 计数增量 ─────────────────────────────────────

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

#[derive(Clone, Debug)]
pub struct ParsedRecommendEvent {
    pub event_type: &'static str,
    pub event_id: Option<String>,
    pub song_key: String,
    pub song_name: String,
    pub singer: String,
    pub normalized_title: String,
    pub normalized_artist: String,
    pub scene: String,
    pub strategy_id: String,
    pub source: String,
    pub source_id: String,
    pub position: i32,
    pub play_ms: u32,
    pub model_version: String,
}

/// 解析并校验单条行为事件；非法类型/空歌名/空规范化歌名返回 None（忽略）。
pub fn parse_recommend_event(ev: &Value) -> Option<ParsedRecommendEvent> {
    let raw_type = val_str(ev, "event_type");
    let event_type = canonical_event_type(&raw_type)?;
    let title = clip_chars(val_str(ev, "song_name").trim(), 200);
    if title.is_empty() {
        return None;
    }
    let artist = clip_chars(val_str(ev, "singer").trim(), 200);
    let normalized_title = normalize_text(&title);
    let normalized_artist = normalize_text(&artist);
    let song_key = {
        let given = val_str(ev, "song_key");
        let g = given.trim();
        if g.len() == 64 && g.chars().all(|c| c.is_ascii_hexdigit()) {
            g.to_ascii_lowercase()
        } else {
            song_key_from_normalized(&normalized_title, &normalized_artist)
        }
    };
    if song_key.is_empty() || normalized_title.is_empty() {
        return None;
    }
    let scene = {
        let s = clip_chars(val_str(ev, "scene").trim(), 32);
        if s.is_empty() { "daily".to_string() } else { s }
    };
    let strategy_id = clip_chars(val_str(ev, "strategy_id").trim(), 32);
    let source = clip_chars(val_str(ev, "source").trim(), 32);
    let source_id = clip_chars(val_str(ev, "source_id").trim(), 128);
    let position = val_int(ev, "position").clamp(0, 10_000) as i32;
    let play_ms = val_int(ev, "play_ms").clamp(0, 3_600_000) as u32;
    let model_version = {
        let m = clip_chars(val_str(ev, "model_version").trim(), 32);
        if m.is_empty() { MODEL_VERSION.to_string() } else { m }
    };
    let event_id = {
        let id = clip_chars(val_str(ev, "event_id").trim(), 64);
        if id.is_empty() { None } else { Some(id) }
    };

    Some(ParsedRecommendEvent {
        event_type,
        event_id,
        song_key,
        song_name: title,
        singer: artist,
        normalized_title,
        normalized_artist,
        scene,
        strategy_id,
        source,
        source_id,
        position,
        play_ms,
        model_version,
    })
}

#[derive(Default)]
pub struct CounterDelta {
    pub(crate) expose: i64,
    pub(crate) click: i64,
    pub(crate) play: i64,
    pub(crate) finish: i64,
    pub(crate) skip: i64,
    pub(crate) favorite: i64,
    pub(crate) dislike: i64,
}

impl CounterDelta {
    pub fn bump(&mut self, event_type: &str) {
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

pub struct PendingCatalog {
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) normalized_title: String,
    pub(crate) normalized_artist: String,
    pub(crate) source: String,
    pub(crate) source_id: String,
    pub(crate) delta: CounterDelta,
}

impl PendingCatalog {
    pub fn new(ev: &ParsedRecommendEvent) -> Self {
        Self {
            title: ev.song_name.clone(),
            artist: ev.singer.clone(),
            normalized_title: ev.normalized_title.clone(),
            normalized_artist: ev.normalized_artist.clone(),
            source: ev.source.clone(),
            source_id: ev.source_id.clone(),
            delta: CounterDelta::default(),
        }
    }

    pub fn merge_event(&mut self, ev: &ParsedRecommendEvent) {
        if self.source_id.is_empty() && !ev.source_id.is_empty() {
            self.source = ev.source.clone();
            self.source_id = ev.source_id.clone();
        }
        self.delta.bump(ev.event_type);
    }
}

// ─── 单元测试（纯函数） ────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use xianyu_core::music::recommend::{
        build_algorithm, clean_artist_query, clean_song_query, daily_seed, rotate_pick,
        select_weights,
    };

    const FRESH_KEYWORD_POOL_OLD: &[&str] = &[
        "华语流行", "热门歌曲", "经典老歌", "轻音乐", "伤感", "治愈", "粤语经典",
        "民谣精选", "电子舞曲", "抖音热歌", "影视金曲", "摇滚经典",
    ];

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
        let ctx = build_context(&profile, &algo, HashMap::new(), 1_700_000_000);
        let candidates = vec![
            cand("晴天", "周杰伦", "kg", 0, "artist_explore"),
            cand("七里香", "周杰伦", "kg", 0, "artist_explore"),
            cand("七里香 (Live)", "周杰伦", "wy", 1, "artist_explore"),
            cand("江南", "林俊杰", "wy", 3, "fresh_discover"),
        ];
        let (selected, excluded, duplicates) = rank_candidates(candidates, &ctx, 30);
        assert_eq!(excluded, 1);
        assert_eq!(duplicates, 1);
        assert_eq!(selected.len(), 2);
        assert!(selected.iter().all(|i| i.candidate.title != "晴天"));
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
        let ctx = build_context(&profile, &algo, catalog, 1_700_000_000);
        let (selected, _, _) = rank_candidates(vec![b.clone(), a.clone()], &ctx, 10);
        assert_eq!(selected[0].candidate.song_key, a.song_key);
        assert!(selected[0].score > selected[1].score);
    }

    #[test]
    fn artist_cap_enforced_in_first_pass() {
        let profile = DailyProfile::default();
        let algo = sample_algo();
        let ctx = build_context(&profile, &algo, HashMap::new(), 1_700_000_000);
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
        let ctx = build_context(&profile, &algo, HashMap::new(), 1_700_000_000);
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
        let ctx1 = build_context(&profile, &algo, HashMap::new(), 1_700_000_000);
        let ctx2 = build_context(&profile, &algo, HashMap::new(), 1_700_000_000);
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

    #[test]
    fn parse_score_command_validates_and_defaults() {
        assert_eq!(parse_score_command(&json!({})).err(), Some("缺少候选歌曲列表"));
        let cmd = parse_score_command(&json!({
            "candidates": [
                {"song_name": "晴天", "singer": "周杰伦"},
                {"singer": "缺歌名"}
            ]
        }))
        .unwrap();
        assert_eq!(cmd.candidates.len(), 1);
        assert_eq!(cmd.limit, DEFAULT_LIMIT);
        assert!(cmd.include_pool);
    }

    #[test]
    fn parse_recommend_event_normalizes_and_ignores_invalid() {
        assert!(parse_recommend_event(&json!({"event_type": "unknown", "song_name": "晴天"})).is_none());
        assert!(parse_recommend_event(&json!({"event_type": "play", "song_name": "  "})).is_none());
        let ev = parse_recommend_event(&json!({
            "event_type": "impression",
            "event_id": "e1",
            "song_name": "晴天",
            "singer": "周杰伦",
            "position": 99_999,
            "play_ms": -5
        }))
        .unwrap();
        assert_eq!(ev.event_type, "expose");
        assert_eq!(ev.scene, "daily");
        assert_eq!(ev.position, 10_000);
        assert_eq!(ev.play_ms, 0);
        assert_eq!(ev.model_version, MODEL_VERSION);
        assert_eq!(ev.event_id.as_deref(), Some("e1"));
    }

    // ── 与 Core build_algorithm 切换前逻辑的逐项对照 ────────────────

    fn old_assembly_json(
        ciyuanxi_id: &str,
        today: &str,
        top_artists: &[(String, i64)],
        top_songs: &[(String, String, i64)],
        total_plays: i64,
        active_days: i64,
        exclusions: Vec<DslExclusionSong>,
    ) -> Value {
        let fnv1a = |s: &str| -> u64 {
            let mut hash: u64 = 0xcbf29ce484222325;
            for b in s.as_bytes() {
                hash ^= *b as u64;
                hash = hash.wrapping_mul(0x100000001b3);
            }
            hash
        };
        let seed = (fnv1a(&format!("{}-{}", ciyuanxi_id, today)) % 900_000_000 + 100_000_000) as i64;
        let rotate = (seed % 97) as usize;

        let artist_pool: Vec<String> = top_artists
            .iter()
            .map(|(s, _)| clean_artist_query(s))
            .filter(|s| !s.is_empty())
            .collect();
        let song_pool: Vec<String> = top_songs
            .iter()
            .map(|(n, _, _)| clean_song_query(n))
            .filter(|s| !s.is_empty())
            .collect();

        let artist_queries = rotate_pick(&artist_pool, rotate, 4);
        let song_queries = rotate_pick(&song_pool, rotate.wrapping_add(3), 4);
        let fresh_pool: Vec<&str> = FRESH_KEYWORD_POOL_OLD.to_vec();
        let fresh_queries: Vec<String> = rotate_pick(&fresh_pool, rotate.wrapping_add(7), 3)
            .into_iter()
            .map(|s| s.to_string())
            .collect();

        let (mut artist_w, mut song_w, mut fresh_w) = select_weights(total_plays);
        if artist_queries.is_empty() {
            fresh_w += artist_w;
            artist_w = 0.0;
        }
        if song_queries.is_empty() {
            fresh_w += song_w;
            song_w = 0.0;
        }

        let mut strategies: Vec<Value> = vec![];
        if artist_w > 0.0 {
            strategies.push(json!({
                "id": "artist_explore",
                "type": "artist_search",
                "weight": (artist_w * 1000.0).round() / 1000.0,
                "queries": artist_queries,
                "reason": "根据你常听的歌手",
            }));
        }
        if song_w > 0.0 {
            strategies.push(json!({
                "id": "song_recall",
                "type": "song_search",
                "weight": (song_w * 1000.0).round() / 1000.0,
                "queries": song_queries,
                "reason": "根据你常听的歌曲",
            }));
        }
        if fresh_w > 0.0 {
            strategies.push(json!({
                "id": "fresh_discover",
                "type": "keyword_search",
                "weight": (fresh_w * 1000.0).round() / 1000.0,
                "queries": fresh_queries,
                "reason": if total_plays >= 10 { "为你发现新歌" } else { "为你准备的热门歌单" },
            }));
        }

        json!({
            "version": 1,
            "date": today,
            "daily_seed": seed,
            "target_count": 30,
            "profile": {
                "top_artists": top_artists.iter().map(|(s, c)| json!({"name": s, "play_count": c})).collect::<Vec<_>>(),
                "top_songs": top_songs.iter().map(|(n, s, c)| json!({"name": n, "singer": s, "play_count": c})).collect::<Vec<_>>(),
                "total_plays": total_plays,
                "active_days": active_days,
            },
            "strategies": strategies,
            "exclusions": {
                "match_mode": "title_artist",
                "songs": exclusions.iter().map(|e| json!({"title": e.title, "artist": e.artist})).collect::<Vec<_>>(),
            },
            "shuffle": {
                "algorithm": "seeded",
                "seed": seed,
            },
        })
    }

    fn assert_equivalent(old: &Value, new: &Value) {
        let old_map = old.as_object().expect("old is object");
        let new_map = new.as_object().expect("new is object");
        assert_eq!(old_map.len(), new_map.len(), "顶层键数量不一致");
        for (k, ov) in old_map {
            let nv = new_map.get(k).unwrap_or_else(|| panic!("缺少键 {k}"));
            match (k.as_str(), ov, nv) {
                ("strategies", Value::Array(oa), Value::Array(na)) => {
                    assert_eq!(oa.len(), na.len(), "策略数量不一致");
                    for (os, ns) in oa.iter().zip(na.iter()) {
                        let om = os.as_object().unwrap();
                        let nm = ns.as_object().unwrap();
                        assert_eq!(om.len(), nm.len());
                        for (sk, sv) in om {
                            assert_eq!(nm.get(sk).unwrap(), sv, "策略键 {sk} 不一致");
                        }
                    }
                }
                _ => assert_eq!(ov, nv, "键 {k} 值不一致"),
            }
        }
    }

    #[test]
    fn switch_parity_full_profile() {
        let artists = vec![
            ("周杰伦".to_string(), 30i64),
            ("林俊杰".to_string(), 12),
            ("五月天".to_string(), 8),
        ];
        let songs = vec![
            ("晴天 (Live)".to_string(), "周杰伦".to_string(), 9),
            ("江南（现场版）".to_string(), "林俊杰".to_string(), 5),
            ("倔强".to_string(), "五月天".to_string(), 2),
        ];
        let exclusions = vec![DslExclusionSong {
            title: "晴天".into(),
            artist: "周杰伦".into(),
        }];
        let old = old_assembly_json("user-1", "2026-03-15", &artists, &songs, 42, 6, exclusions.clone());
        let new = serde_json::to_value(build_algorithm(
            "user-1", "2026-03-15", &artists, &songs, 42, 6, exclusions,
        ))
        .unwrap();
        assert_equivalent(&old, &new);
        for (id, w) in [("artist_explore", 0.45), ("song_recall", 0.25), ("fresh_discover", 0.30)] {
            let s = new["strategies"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["id"] == id)
                .unwrap_or_else(|| panic!("缺少策略 {id}"));
            assert!((s["weight"].as_f64().unwrap() - w).abs() < 1e-9, "{id} 权重不符");
        }
        assert_eq!(new["daily_seed"].as_i64().unwrap(), daily_seed("user-1", "2026-03-15"));
    }

    #[test]
    fn switch_parity_empty_profile() {
        let old = old_assembly_json("u2", "2026-01-01", &[], &[], 0, 0, vec![]);
        let new = serde_json::to_value(build_algorithm("u2", "2026-01-01", &[], &[], 0, 0, vec![])).unwrap();
        assert_equivalent(&old, &new);
        assert_eq!(new["strategies"].as_array().unwrap().len(), 1);
        assert_eq!(new["strategies"][0]["id"], "fresh_discover");
        assert!((new["strategies"][0]["weight"].as_f64().unwrap() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn switch_parity_empty_artist_pool() {
        let songs = vec![("晴天".to_string(), "周杰伦".to_string(), 8)];
        let old = old_assembly_json("u3", "2026-02-02", &[], &songs, 15, 2, vec![]);
        let new = serde_json::to_value(build_algorithm("u3", "2026-02-02", &[], &songs, 15, 2, vec![])).unwrap();
        assert_equivalent(&old, &new);
        let ids: Vec<&str> = new["strategies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert!(!ids.contains(&"artist_explore"));
        let fresh = new["strategies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "fresh_discover")
            .unwrap();
        assert!((fresh["weight"].as_f64().unwrap() - 0.75).abs() < 1e-9);
    }
}
