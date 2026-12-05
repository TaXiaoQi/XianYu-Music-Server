use axum::response::Response;
use serde_json::{json, Value};
use sqlx::MySqlPool;
use sqlx::Row;

use crate::handlers::helpers::{int_of, parse_body, str_of};
use crate::response::ReqCtx;

pub async fn watch_phone_ping(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let ciyuanxi_id = str_of(&data, "ciyuanxi_id").trim().to_string();
    let device_id = str_of(&data, "device_id").trim().to_string();
    if ciyuanxi_id.is_empty() || device_id.is_empty() {
        return ctx.err(400, "参数不完整");
    }
    let device_model = str_of(&data, "device_model").trim().to_string();
    let app_version = str_of(&data, "app_version").trim().to_string();
    let playing_title = str_of(&data, "playing_title");
    let playing_artist = str_of(&data, "playing_artist");
    let playing_album = str_of(&data, "playing_album");
    let playing_cover = str_of(&data, "playing_cover");
    let is_playing = int_of(&data, "is_playing");
    let is_favorite = int_of(&data, "is_favorite");
    let _ = sqlx::query(
        "INSERT INTO device_presence
            (ciyuanxi_id, device_id, device_type, device_model, app_version,
             playing_title, playing_artist, playing_album, playing_cover, is_playing, is_favorite, updated_at)
         VALUES (?,?,'mobile',?,?,?,?,?,?,?,?,NOW())
         ON DUPLICATE KEY UPDATE
            updated_at = NOW(),
            playing_title = VALUES(playing_title),
            playing_artist = VALUES(playing_artist),
            playing_album = VALUES(playing_album),
            playing_cover = VALUES(playing_cover),
            is_playing = VALUES(is_playing),
            is_favorite = VALUES(is_favorite)",
    )
    .bind(&ciyuanxi_id)
    .bind(&device_id)
    .bind(&device_model)
    .bind(&app_version)
    .bind(&playing_title)
    .bind(&playing_artist)
    .bind(&playing_album)
    .bind(&playing_cover)
    .bind(is_playing)
    .bind(is_favorite)
    .execute(pool)
    .await;
    let _ = sqlx::query(
        "DELETE FROM device_presence WHERE ciyuanxi_id = ? AND device_type = 'mobile' AND updated_at < DATE_SUB(NOW(), INTERVAL 15 MINUTE)",
    )
    .bind(&ciyuanxi_id)
    .execute(pool)
    .await;
    ctx.ok("ok", json!({ "online": true }))
}

pub async fn watch_phone_query(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let ciyuanxi_id = str_of(&data, "ciyuanxi_id").trim().to_string();
    if ciyuanxi_id.is_empty() {
        return ctx.err(400, "参数不完整");
    }
    let rows = sqlx::query(
        "SELECT device_id, device_model, app_version, playing_title, playing_artist, playing_album,
                playing_cover, is_playing, is_favorite,
                (updated_at >= DATE_SUB(NOW(), INTERVAL 60 SECOND)) AS online
         FROM device_presence WHERE ciyuanxi_id = ? AND device_type = 'mobile'
         ORDER BY updated_at DESC",
    )
    .bind(&ciyuanxi_id)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let mut phones: Vec<Value> = Vec::new();
    for row in &rows {
        let device_id: String = row.try_get("device_id").unwrap_or_default();
        let device_model: String = row.try_get("device_model").unwrap_or_default();
        let app_version: String = row.try_get("app_version").unwrap_or_default();
        let playing_title: String = row.try_get("playing_title").unwrap_or_default();
        let playing_artist: String = row.try_get("playing_artist").unwrap_or_default();
        let playing_album: String = row.try_get("playing_album").unwrap_or_default();
        let playing_cover: String = row.try_get("playing_cover").unwrap_or_default();
        let is_playing: i64 = row.try_get("is_playing").unwrap_or(0);
        let is_favorite: i64 = row.try_get("is_favorite").unwrap_or(0);
        let online: i64 = row.try_get("online").unwrap_or(0);
        phones.push(json!({
            "device_id": device_id,
            "device_model": device_model,
            "app_version": app_version,
            "playing": {
                "title": playing_title,
                "artist": playing_artist,
                "album": playing_album,
                "cover": playing_cover,
                "is_playing": is_playing == 1,
                "is_favorite": is_favorite == 1,
            },
            "online": online == 1,
        }));
    }
    ctx.ok("ok", json!({ "phones": phones }))
}