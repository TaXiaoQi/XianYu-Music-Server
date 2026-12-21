use axum::response::Response;
use serde_json::{json, Value};
use sqlx::{MySqlPool, Row};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::handlers::helpers::{parse_body, str_of};
use crate::response::ReqCtx;
use xianyu_core::music::recommend::{
    build_algorithm, merge_artist_scores, merge_song_scores, DslExclusionSong,
};

const ALGO_CACHE_TTL: Duration = Duration::from_secs(600);
const ALGO_CACHE_MAX_ENTRIES: usize = 1024;
const PROFILE_WINDOW_DAYS: i32 = 90;
const EXCLUDE_WINDOW_DAYS: i32 = 14;

struct AlgoCacheEntry {
    date: String,
    algo: Value,
    at: Instant,
}

static ALGO_CACHE: OnceLock<Mutex<HashMap<String, AlgoCacheEntry>>> = OnceLock::new();

fn cache_get(ciyuanxi_id: &str, date: &str) -> Option<Value> {
    let cache = ALGO_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock().ok()?;
    let expired = |e: &AlgoCacheEntry| e.date != date || e.at.elapsed() > ALGO_CACHE_TTL;
    match guard.get(ciyuanxi_id) {
        Some(entry) if !expired(entry) => Some(entry.algo.clone()),
        Some(_) => {
            guard.remove(ciyuanxi_id);
            None
        }
        None => None,
    }
}

fn cache_put(ciyuanxi_id: String, date: String, algo: Value) {
    let cache = ALGO_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= ALGO_CACHE_MAX_ENTRIES {
            guard.clear();
        }
        guard.insert(ciyuanxi_id, AlgoCacheEntry { date, algo, at: Instant::now() });
    }
}

fn cache_remove(ciyuanxi_id: &str) {
    if let Some(cache) = ALGO_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            guard.remove(ciyuanxi_id);
        }
    }
}

/// 每日推荐画像快照（近 90 天播放 + 收藏/歌单喜欢 + 不喜欢），
/// `get_daily_recommend` 与 `score_daily_recommend` 共用同一套取数口径。
#[derive(Clone, Debug, Default)]
pub struct DailyProfile {
    pub top_artists: Vec<(String, i64)>,
    pub top_songs: Vec<(String, String, i64)>,
    pub total_plays: i64,
    pub active_days: i64,
    pub exclusions: Vec<DslExclusionSong>,
}

pub async fn load_daily_profile(pool: &MySqlPool, ciyuanxi_id: &str) -> DailyProfile {
    let artist_rows = sqlx::query(
        "SELECT singer, COUNT(*) AS c FROM play_history \
         WHERE ciyuanxi_id = ? AND singer <> '' \
         AND played_at >= (NOW() + INTERVAL 8 HOUR) - INTERVAL ? DAY \
         GROUP BY singer ORDER BY c DESC LIMIT 15",
    )
    .bind(ciyuanxi_id)
    .bind(PROFILE_WINDOW_DAYS)
    .fetch_all(pool)
    .await;

    let top_artists: Vec<(String, i64)> = artist_rows
        .unwrap_or_default()
        .iter()
        .filter_map(|r| {
            let singer: String = r.try_get("singer").unwrap_or_default();
            let c: i64 = r.try_get("c").unwrap_or(0);
            if singer.is_empty() { None } else { Some((singer, c)) }
        })
        .collect();

    let song_rows = sqlx::query(
        "SELECT song_name, singer, COUNT(*) AS c FROM play_history \
         WHERE ciyuanxi_id = ? AND song_name <> '' \
         AND played_at >= (NOW() + INTERVAL 8 HOUR) - INTERVAL ? DAY \
         GROUP BY song_name, singer ORDER BY c DESC LIMIT 15",
    )
    .bind(ciyuanxi_id)
    .bind(PROFILE_WINDOW_DAYS)
    .fetch_all(pool)
    .await;

    let top_songs: Vec<(String, String, i64)> = song_rows
        .unwrap_or_default()
        .iter()
        .filter_map(|r| {
            let name: String = r.try_get("song_name").unwrap_or_default();
            let singer: String = r.try_get("singer").unwrap_or_default();
            let c: i64 = r.try_get("c").unwrap_or(0);
            if name.is_empty() { None } else { Some((name, singer, c)) }
        })
        .collect();

    let like_artist_rows = sqlx::query(
        "SELECT singer, COUNT(*) AS c FROM daily_like \
         WHERE ciyuanxi_id = ? AND singer <> '' \
         AND created_at >= (NOW() + INTERVAL 8 HOUR) - INTERVAL ? DAY \
         GROUP BY singer",
    )
    .bind(ciyuanxi_id)
    .bind(PROFILE_WINDOW_DAYS)
    .fetch_all(pool)
    .await;
    let like_artists: Vec<(String, i64)> = like_artist_rows
        .unwrap_or_default()
        .iter()
        .filter_map(|r| {
            let singer: String = r.try_get("singer").unwrap_or_default();
            let c: i64 = r.try_get("c").unwrap_or(0);
            if singer.is_empty() { None } else { Some((singer, c)) }
        })
        .collect();
    let top_artists = merge_artist_scores(&top_artists, &like_artists);

    let like_song_rows = sqlx::query(
        "SELECT song_name, singer, COUNT(*) AS c FROM daily_like \
         WHERE ciyuanxi_id = ? AND song_name <> '' \
         AND created_at >= (NOW() + INTERVAL 8 HOUR) - INTERVAL ? DAY \
         GROUP BY song_name, singer",
    )
    .bind(ciyuanxi_id)
    .bind(PROFILE_WINDOW_DAYS)
    .fetch_all(pool)
    .await;
    let like_songs: Vec<(String, String, i64)> = like_song_rows
        .unwrap_or_default()
        .iter()
        .filter_map(|r| {
            let name: String = r.try_get("song_name").unwrap_or_default();
            let singer: String = r.try_get("singer").unwrap_or_default();
            let c: i64 = r.try_get("c").unwrap_or(0);
            if name.is_empty() { None } else { Some((name, singer, c)) }
        })
        .collect();
    let top_songs = merge_song_scores(&top_songs, &like_songs);

    let overview = sqlx::query(
        "SELECT COUNT(*) AS total, COUNT(DISTINCT DATE(played_at)) AS days FROM play_history \
         WHERE ciyuanxi_id = ? \
         AND played_at >= (NOW() + INTERVAL 8 HOUR) - INTERVAL ? DAY",
    )
    .bind(ciyuanxi_id)
    .bind(PROFILE_WINDOW_DAYS)
    .fetch_optional(pool)
    .await;
    let (total_plays, active_days) = match overview {
        Ok(Some(r)) => (
            r.try_get::<i64, _>("total").unwrap_or(0),
            r.try_get::<i64, _>("days").unwrap_or(0),
        ),
        _ => (0, 0),
    };

    let exclude_rows = sqlx::query(
        "SELECT song_name, singer FROM play_history \
         WHERE ciyuanxi_id = ? AND song_name <> '' \
         AND played_at >= (NOW() + INTERVAL 8 HOUR) - INTERVAL ? DAY \
         ORDER BY played_at DESC LIMIT 300",
    )
    .bind(ciyuanxi_id)
    .bind(EXCLUDE_WINDOW_DAYS)
    .fetch_all(pool)
    .await;
    let mut exclusions: Vec<DslExclusionSong> = exclude_rows
        .unwrap_or_default()
        .iter()
        .map(|r| DslExclusionSong {
            title: r.try_get::<String, _>("song_name").unwrap_or_default(),
            artist: r.try_get::<String, _>("singer").unwrap_or_default(),
        })
        .collect();

    let dislike_rows = sqlx::query(
        "SELECT song_name, singer FROM daily_dislike \
         WHERE ciyuanxi_id = ? AND song_name <> '' \
         AND created_at >= (NOW() + INTERVAL 8 HOUR) - INTERVAL ? DAY",
    )
    .bind(ciyuanxi_id)
    .bind(PROFILE_WINDOW_DAYS)
    .fetch_all(pool)
    .await;
    for r in dislike_rows.unwrap_or_default() {
        let name: String = r.try_get("song_name").unwrap_or_default();
        let singer: String = r.try_get("singer").unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        exclusions.push(DslExclusionSong { title: name, artist: singer });
    }

    DailyProfile {
        top_artists,
        top_songs,
        total_plays,
        active_days,
        exclusions,
    }
}

pub async fn get_daily_recommend(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let ciyuanxi_id = str_of(&data, "ciyuanxi_id");
    if ciyuanxi_id.is_empty() {
        // 旧版客户端把任何 401 都当"登录失效"清登录态；登录竞态期(身份字段未就绪)
        // 的并发调用会踩中，表现为"登录成功秒被踢"。改为业务层空响应。
        return ctx.ok("ok", json!({ "require_login": true }));
    }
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

    if let Some(algo) = cache_get(&ciyuanxi_id, &today) {
        return ctx.ok("ok", algo);
    }

    let profile = load_daily_profile(pool, &ciyuanxi_id).await;
    let algo_dsl = build_algorithm(
        &ciyuanxi_id,
        &today,
        &profile.top_artists,
        &profile.top_songs,
        profile.total_plays,
        profile.active_days,
        profile.exclusions,
    );
    let algo = serde_json::to_value(&algo_dsl).expect("serialize daily recommend algo");

    cache_put(ciyuanxi_id.clone(), today, algo.clone());
    ctx.ok("ok", algo)
}

pub async fn report_daily_dislike(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let ciyuanxi_id = str_of(&data, "ciyuanxi_id");
    if ciyuanxi_id.is_empty() {
        // 同 get_daily_recommend：401 会被旧客户端误判为登录失效
        return ctx.ok("ok", json!({ "ok": false, "require_login": true }));
    }
    let song_name = clip(str_of(&data, "song_name").trim(), 200);
    let singer = clip(str_of(&data, "singer").trim(), 200);
    if song_name.is_empty() {
        return ctx.err(400, "缺少歌曲信息");
    }
    let _ = sqlx::query(
        "INSERT IGNORE INTO daily_dislike (ciyuanxi_id, song_name, singer) VALUES (?, ?, ?)",
    )
    .bind(&ciyuanxi_id)
    .bind(&song_name)
    .bind(&singer)
    .execute(pool)
    .await;
    cache_remove(&ciyuanxi_id);
    crate::handlers::recommend_rank::cache_remove(&ciyuanxi_id);
    ctx.ok("ok", json!({}))
}

pub async fn report_daily_like(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let ciyuanxi_id = str_of(&data, "ciyuanxi_id");
    if ciyuanxi_id.is_empty() {
        // 同 get_daily_recommend：401 会被旧客户端误判为登录失效
        return ctx.ok("ok", json!({ "ok": false, "require_login": true }));
    }
    let songs = match data.get("songs").and_then(|v| v.as_array()) {
        Some(a) => a.clone(),
        None => return ctx.err(400, "缺少歌曲列表"),
    };
    if songs.is_empty() || songs.len() > 200 {
        return ctx.err(400, "歌曲列表为空或超限");
    }
    let signal_type = str_of(&data, "signal_type");
    let mut saved = 0i64;
    for s in &songs {
        let song_name = s.get("song_name").and_then(|v| v.as_str()).unwrap_or("");
        let singer = s.get("singer").and_then(|v| v.as_str()).unwrap_or("");
        let song_name = clip(song_name.trim(), 200);
        let singer = clip(singer.trim(), 200);
        if song_name.is_empty() {
            continue;
        }
        let res = sqlx::query(
            "INSERT IGNORE INTO daily_like (ciyuanxi_id, song_name, singer, signal_type) \
             VALUES (?, ?, ?, ?)",
        )
        .bind(&ciyuanxi_id)
        .bind(&song_name)
        .bind(&singer)
        .bind(&signal_type)
        .execute(pool)
        .await;
        if res.is_ok() {
            saved += 1;
        }
    }
    cache_remove(&ciyuanxi_id);
    crate::handlers::recommend_rank::cache_remove(&ciyuanxi_id);
    ctx.ok("ok", json!({ "saved": saved }))
}

fn clip(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use xianyu_core::music::recommend::{
        clean_artist_query, clean_song_query, daily_seed, rotate_pick, select_weights,
    };

    const FRESH_KEYWORD_POOL_OLD: &[&str] = &[
        "华语流行", "热门歌曲", "经典老歌", "轻音乐", "伤感", "治愈", "粤语经典",
        "民谣精选", "电子舞曲", "抖音热歌", "影视金曲", "摇滚经典",
    ];

    /// 逐行复刻切换前的 289-376 行组装逻辑（json! 版），供对照测试使用。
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
        // 顶层键结构与值逐项一致（键序不敏感，serde_json Map 为排序 Map）
        let old_map = old.as_object().expect("old is object");
        let new_map = new.as_object().expect("new is object");
        assert_eq!(old_map.len(), new_map.len(), "顶层键数量不一致");
        for (k, ov) in old_map {
            let nv = new_map.get(k).unwrap_or_else(|| panic!("缺少键 {k}"));
            match (k.as_str(), ov, nv) {
                ("strategies", serde_json::Value::Array(oa), serde_json::Value::Array(na)) => {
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

    /// 固定输入：有听歌历史的活跃用户（artist/song/fresh 三策略齐全）。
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
        // 权重断言：total_plays >= 40 → artist 0.45 / song 0.25 / fresh 0.30
        for (id, w) in [("artist_explore", 0.45), ("song_recall", 0.25), ("fresh_discover", 0.30)] {
            let s = new["strategies"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["id"] == id)
                .unwrap_or_else(|| panic!("缺少策略 {id}"));
            assert!((s["weight"].as_f64().unwrap() - w).abs() < 1e-9, "{id} 权重不符");
        }
        // 种子公式不变
        assert_eq!(new["daily_seed"].as_i64().unwrap(), daily_seed("user-1", "2026-03-15"));
    }

    /// 固定输入：新用户（无历史）→ fresh 独占全部权重。
    #[test]
    fn switch_parity_empty_profile() {
        let old = old_assembly_json("u2", "2026-01-01", &[], &[], 0, 0, vec![]);
        let new = serde_json::to_value(build_algorithm("u2", "2026-01-01", &[], &[], 0, 0, vec![])).unwrap();
        assert_equivalent(&old, &new);
        assert_eq!(new["strategies"].as_array().unwrap().len(), 1);
        assert_eq!(new["strategies"][0]["id"], "fresh_discover");
        assert!((new["strategies"][0]["weight"].as_f64().unwrap() - 1.0).abs() < 1e-9);
    }

    /// 固定输入：歌手池为空、歌曲池非空 → artist 权重并入 fresh。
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
        // 0.35(10<=plays<40 的 artist 权重) + 0.40 = 0.75
        assert!((fresh["weight"].as_f64().unwrap() - 0.75).abs() < 1e-9);
    }
}
