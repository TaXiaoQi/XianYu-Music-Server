//! 每日推荐仓储层：只负责 MySQL 读写，不依赖 HTTP 上下文。

use sqlx::{MySql, MySqlPool, QueryBuilder, Row};
use std::collections::{HashMap, HashSet};
use xianyu_core::music::recommend::{
    merge_artist_scores, merge_song_scores, DslExclusionSong,
};

use crate::recommend::domain::{
    self, candidate_from_parts, Candidate, CatalogStat, DailyProfile, ParsedRecommendEvent,
    PendingCatalog, POOL_LIMIT,
};

const PROFILE_WINDOW_DAYS: i32 = 90;
const EXCLUDE_WINDOW_DAYS: i32 = 14;

pub async fn current_cn_date(pool: &MySqlPool) -> Result<String, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DATE_FORMAT(NOW() + INTERVAL 8 HOUR, '%Y-%m-%d')",
    )
    .fetch_one(pool)
    .await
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
    let mut top_artists = merge_artist_scores(&top_artists, &like_artists);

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
    let mut top_songs = merge_song_scores(&top_songs, &like_songs);

    // 收藏快照（favorites.json，user_sync_files）：与播放/日推喜欢合并进口味画像。
    // 收藏歌手权重：每歌手每首收藏 +2（单歌手上限 +8），收藏歌曲 +2。
    if let Ok(snap) = crate::storage::sync_store::read_snapshot(pool, ciyuanxi_id, "favorites.json").await {
        if let Some(arr) = snap.get("favorites").and_then(|v| v.as_array()) {
            let mut fav_artists: HashMap<String, i64> = HashMap::new();
            let mut fav_songs: Vec<(String, String, i64)> = Vec::new();
            let mut seen_songs: HashSet<(String, String)> = HashSet::new();
            for f in arr {
                let title = f
                    .get("name")
                    .or_else(|| f.get("title"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let artist = f
                    .get("artist")
                    .or_else(|| f.get("singer"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if title.is_empty() {
                    continue;
                }
                if !artist.is_empty() {
                    *fav_artists.entry(artist.clone()).or_insert(0) += 1;
                }
                let key = (title.to_lowercase(), artist.to_lowercase());
                if seen_songs.insert(key) {
                    fav_songs.push((title, artist, 2));
                }
            }
            if !fav_artists.is_empty() {
                let fav_artist_scores: Vec<(String, i64)> = fav_artists
                    .into_iter()
                    .map(|(a, c)| (a, (c.min(4)) * 2))
                    .collect();
                top_artists = merge_artist_scores(&top_artists, &fav_artist_scores);
                top_artists.truncate(20);
            }
            if !fav_songs.is_empty() {
                top_songs = merge_song_scores(&top_songs, &fav_songs);
                top_songs.truncate(20);
            }
        }
    }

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

pub async fn insert_daily_like(
    pool: &MySqlPool,
    ciyuanxi_id: &str,
    song_name: &str,
    singer: &str,
    signal_type: &str,
) -> bool {
    sqlx::query(
        "INSERT IGNORE INTO daily_like (ciyuanxi_id, song_name, singer, signal_type) \
         VALUES (?, ?, ?, ?)",
    )
    .bind(ciyuanxi_id)
    .bind(song_name)
    .bind(singer)
    .bind(signal_type)
    .execute(pool)
    .await
    .is_ok()
}

pub async fn insert_daily_dislike(
    pool: &MySqlPool,
    ciyuanxi_id: &str,
    song_name: &str,
    singer: &str,
) -> bool {
    sqlx::query(
        "INSERT IGNORE INTO daily_dislike (ciyuanxi_id, song_name, singer) VALUES (?, ?, ?)",
    )
    .bind(ciyuanxi_id)
    .bind(song_name)
    .bind(singer)
    .execute(pool)
    .await
    .is_ok()
}

pub async fn load_catalog_stats(pool: &MySqlPool, song_keys: &[String]) -> HashMap<String, CatalogStat> {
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
             skip_count, favorite_count, dislike_count, release_at, \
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
                    release_at: r.try_get::<i64, _>("release_at").unwrap_or(0),
                },
            );
        }
    }
    map
}

pub async fn load_pool_candidates(pool: &MySqlPool) -> Vec<Candidate> {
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

pub async fn upsert_catalog(pool: &MySqlPool, candidates: &[Candidate]) {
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
             album, duration_ms, cover_url, first_source, last_source, last_source_id, release_at, first_seen_at, last_seen_at) ",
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
                .push_bind(c.release_at)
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
             release_at = IF(VALUES(release_at) > 0, VALUES(release_at), release_at), \
             last_seen_at = NOW() + INTERVAL 8 HOUR",
        );
        let _ = qb.build().execute(pool).await;
    }
}

pub async fn upsert_aliases(pool: &MySqlPool, candidates: &[Candidate]) {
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

pub async fn insert_recommend_event(
    pool: &MySqlPool,
    ciyuanxi_id: &str,
    ev: &ParsedRecommendEvent,
) -> Result<bool, sqlx::Error> {
    let res = sqlx::query(
        "INSERT IGNORE INTO recommend_events \
         (ciyuanxi_id, event_id, song_key, song_name, singer, event_type, scene, \
          strategy_id, source, source_id, position, play_ms, model_version, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NOW() + INTERVAL 8 HOUR)",
    )
    .bind(ciyuanxi_id)
    .bind(&ev.event_id)
    .bind(&ev.song_key)
    .bind(&ev.song_name)
    .bind(&ev.singer)
    .bind(ev.event_type)
    .bind(&ev.scene)
    .bind(&ev.strategy_id)
    .bind(&ev.source)
    .bind(&ev.source_id)
    .bind(ev.position)
    .bind(ev.play_ms)
    .bind(&ev.model_version)
    .execute(pool)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn apply_catalog_event_counts(
    pool: &MySqlPool,
    key: &str,
    p: &PendingCatalog,
) -> Result<(), sqlx::Error> {
    let d = &p.delta;
    sqlx::query(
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
    .await?;
    Ok(())
}

// ─── 后台维护 SQL ─────────────────────────────────────────────────

pub async fn prune_recommend_events(pool: &MySqlPool) -> u64 {
    sqlx::query(
        "DELETE FROM recommend_events \
         WHERE created_at < (NOW() + INTERVAL 8 HOUR) - INTERVAL ? DAY LIMIT 5000",
    )
    .bind(domain::EVENT_RETENTION_DAYS)
    .execute(pool)
    .await
    .map(|r| r.rows_affected())
    .unwrap_or(0)
}

pub async fn aggregate_recommend_metrics(pool: &MySqlPool) -> Result<(), sqlx::Error> {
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

pub async fn refresh_catalog_hot_score(pool: &MySqlPool) -> Result<(), sqlx::Error> {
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
    .bind(domain::HOT_WINDOW_DAYS)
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
    .bind(domain::HOT_WINDOW_DAYS)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn rebuild_candidate_pool(pool: &MySqlPool) -> Result<(), sqlx::Error> {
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

    Ok(())
}

pub async fn prune_candidate_pool(pool: &MySqlPool) {
    let _ = sqlx::query(
        "DELETE FROM recommend_candidate_pool \
         WHERE expires_at IS NOT NULL AND expires_at < NOW() + INTERVAL 8 HOUR",
    )
    .execute(pool)
    .await;
}

// ─── 工业级日推引擎：离线训练与预计算的原始输入加载 / 结果落库 ──────────────

pub async fn load_engine_raw(pool: &MySqlPool) -> crate::recommend::engine::RawEngineInput {
    use crate::recommend::engine::{RawEngineInput, RawEventRow, RawPlayRow, RawUserSongRow};

    let now_ts: i64 = sqlx::query_scalar("SELECT CAST(UNIX_TIMESTAMP() AS SIGNED)")
        .fetch_one(pool)
        .await
        .unwrap_or(0);

    let play_rows = sqlx::query(
        "SELECT ciyuanxi_id, song_name, singer, CAST(UNIX_TIMESTAMP(played_at) AS SIGNED) AS ts \
         FROM play_history \
         WHERE played_at >= (NOW() + INTERVAL 8 HOUR) - INTERVAL 90 DAY",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let plays: Vec<RawPlayRow> = play_rows
        .into_iter()
        .filter_map(|r| {
            let user: String = r.try_get("ciyuanxi_id").unwrap_or_default();
            let title: String = r.try_get("song_name").unwrap_or_default();
            let artist: String = r.try_get("singer").unwrap_or_default();
            let played_ts: i64 = r.try_get("ts").unwrap_or(0);
            if user.is_empty() || title.trim().is_empty() || played_ts <= 0 {
                None
            } else {
                Some(RawPlayRow { user, title, artist, played_ts })
            }
        })
        .collect();

    let like_rows = sqlx::query("SELECT ciyuanxi_id, song_name, singer FROM daily_like")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let likes: Vec<RawUserSongRow> = like_rows
        .into_iter()
        .map(|r| RawUserSongRow {
            user: r.try_get("ciyuanxi_id").unwrap_or_default(),
            title: r.try_get("song_name").unwrap_or_default(),
            artist: r.try_get("singer").unwrap_or_default(),
        })
        .filter(|r| !r.user.is_empty() && !r.title.trim().is_empty())
        .collect();

    let dislike_rows = sqlx::query("SELECT ciyuanxi_id, song_name, singer FROM daily_dislike")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let dislikes: Vec<RawUserSongRow> = dislike_rows
        .into_iter()
        .map(|r| RawUserSongRow {
            user: r.try_get("ciyuanxi_id").unwrap_or_default(),
            title: r.try_get("song_name").unwrap_or_default(),
            artist: r.try_get("singer").unwrap_or_default(),
        })
        .filter(|r| !r.user.is_empty() && !r.title.trim().is_empty())
        .collect();

    let ev_rows = sqlx::query(
        "SELECT ciyuanxi_id, song_key, event_type, \
         CAST(UNIX_TIMESTAMP(created_at) AS SIGNED) AS ts \
         FROM recommend_events \
         WHERE created_at >= DATE_SUB(NOW() + INTERVAL 8 HOUR, INTERVAL 30 DAY) \
         LIMIT 200000",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let events: Vec<RawEventRow> = ev_rows
        .into_iter()
        .filter_map(|r| {
            let user: String = r.try_get("ciyuanxi_id").unwrap_or_default();
            let song_key: String = r.try_get("song_key").unwrap_or_default();
            let event_type: String = r.try_get("event_type").unwrap_or_default();
            let created_ts: i64 = r.try_get("ts").unwrap_or(0);
            if user.is_empty() || song_key.is_empty() || created_ts <= 0 {
                None
            } else {
                Some(RawEventRow { user, song_key, event_type, created_ts })
            }
        })
        .collect();

    // 收藏快照：按启用用户逐个经 sync_store 读取 favorites.json（含旧文件懒迁移语义）
    let fav_users = sqlx::query_scalar::<_, String>(
        "SELECT ciyuanxi_id FROM app_users WHERE status = 1 AND ciyuanxi_id <> ''",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let mut favorites: Vec<RawUserSongRow> = Vec::new();
    for uid in fav_users {
        if let Ok(snap) =
            crate::storage::sync_store::read_snapshot(pool, &uid, "favorites.json").await
        {
            if let Some(arr) = snap.get("favorites").and_then(|v| v.as_array()) {
                for f in arr {
                    let title = f
                        .get("name")
                        .or_else(|| f.get("title"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let artist = f
                        .get("artist")
                        .or_else(|| f.get("singer"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if !title.is_empty() {
                        favorites.push(RawUserSongRow {
                            user: uid.clone(),
                            title,
                            artist,
                        });
                    }
                }
            }
        }
    }

    // 歌曲目录（含未播放过的新歌，供 artist_release 新歌召回与真实发行时间新鲜度）
    let cat_rows = sqlx::query(
        "SELECT song_key, title, artist, release_at, \
         CAST(UNIX_TIMESTAMP(first_seen_at) AS SIGNED) AS first_seen_ts, hot_score \
         FROM song_catalog",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let catalog: Vec<crate::recommend::engine::RawCatalogItem> = cat_rows
        .into_iter()
        .filter_map(|r| {
            let song_key: String = r.try_get("song_key").unwrap_or_default();
            let title: String = r.try_get("title").unwrap_or_default();
            if song_key.is_empty() || title.trim().is_empty() {
                None
            } else {
                Some(crate::recommend::engine::RawCatalogItem {
                    song_key,
                    title,
                    artist: r.try_get("artist").unwrap_or_default(),
                    release_at: r.try_get("release_at").unwrap_or(0),
                    first_seen_ts: r.try_get("first_seen_ts").unwrap_or(0),
                    hot_score: r.try_get("hot_score").unwrap_or(0.0),
                })
            }
        })
        .collect();

    RawEngineInput {
        plays,
        events,
        likes,
        dislikes,
        favorites,
        catalog,
        now_ts,
    }
}

pub async fn save_precomputed_tables(
    pool: &MySqlPool,
    snap: &crate::recommend::engine::EngineSnapshot,
) -> Result<(), sqlx::Error> {
    let mut rows: Vec<(String, String, String, String, String, f64, String)> = Vec::new();
    for (user, u) in &snap.users {
        for p in &u.pool {
            rows.push((
                user.clone(),
                p.song_key.clone(),
                p.title.clone(),
                p.artist.clone(),
                p.recall.clone(),
                p.score as f64,
                p.reason.clone(),
            ));
        }
    }
    // 排序保证事务内分批写入顺序稳定，便于调试与重建对比
    rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.5.partial_cmp(&a.5).unwrap_or(std::cmp::Ordering::Equal)));

    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM rec_precomputed_pool").execute(&mut *tx).await?;
    for chunk in rows.chunks(150) {
        let mut qb: QueryBuilder<MySql> = QueryBuilder::new(
            "INSERT INTO rec_precomputed_pool \
             (ciyuanxi_id, song_key, title, artist, recall_type, score, reason) ",
        );
        qb.push_values(chunk, |mut b, row| {
            b.push_bind(&row.0)
                .push_bind(&row.1)
                .push_bind(&row.2)
                .push_bind(&row.3)
                .push_bind(&row.4)
                .push_bind(row.5)
                .push_bind(&row.6);
        });
        qb.build().execute(&mut *tx).await?;
    }
    tx.commit().await?;

    if snap.model.trained_at > 0 {
        let weights = serde_json::to_string(&snap.model.weights).unwrap_or_default();
        sqlx::query(
            "INSERT INTO rec_models (model_version, alpha, auc, samples, weights, trained_at) \
             VALUES (?, ?, ?, ?, ?, NOW())",
        )
        .bind(crate::recommend::engine::MODEL_LR_CF)
        .bind(snap.model.alpha)
        .bind(snap.model.auc)
        .bind(snap.model.samples as i64)
        .bind(weights)
        .execute(pool)
        .await?;
        // 只保留最近 60 个模型版本，限制磁盘占用
        let _ = sqlx::query(
            "DELETE FROM rec_models WHERE id NOT IN (SELECT id FROM (SELECT id FROM rec_models ORDER BY id DESC LIMIT 60) t)",
        )
        .execute(pool)
        .await;
    }
    Ok(())
}
