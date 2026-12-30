//! 每日推荐 HTTP 适配层：只做请求 JSON 解析与响应映射，业务编排在 `crate::recommend`。

use axum::response::Response;
use serde_json::json;
use sqlx::MySqlPool;
use std::collections::HashSet;

use crate::shared::helpers::{parse_body, str_of};
use crate::recommend::domain::{self, ParsedRecommendEvent};
use crate::recommend::service;
use crate::response::ReqCtx;

pub async fn get_daily_recommend(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let ciyuanxi_id = str_of(&data, "ciyuanxi_id");
    if ciyuanxi_id.is_empty() {
        // 旧版客户端把任何 401 都当"登录失效"清登录态；登录竞态期(身份字段未就绪)
        // 的并发调用会踩中，表现为"登录成功秒被踢"。改为业务层空响应。
        return ctx.ok("ok", json!({ "require_login": true }));
    }
    match service::get_daily_algorithm(pool, &ciyuanxi_id).await {
        Ok(algo) => ctx.ok("ok", algo),
        Err(e) => {
            tracing::error!("get_daily_recommend failed: {e}");
            ctx.err(500, "服务器错误")
        }
    }
}

pub async fn score_daily_recommend(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let ciyuanxi_id = str_of(&data, "ciyuanxi_id");
    if ciyuanxi_id.is_empty() {
        return ctx.ok("ok", json!({ "require_login": true }));
    }
    let command = match domain::parse_score_command(&data) {
        Ok(cmd) => cmd,
        Err(msg) => return ctx.err(400, msg),
    };
    match service::score_daily_recommend(pool, &ciyuanxi_id, command).await {
        Ok(result) => ctx.ok("ok", result),
        Err(e) => {
            tracing::error!("score_daily_recommend failed: {e}");
            ctx.err(500, "服务器错误")
        }
    }
}

/// 猜你喜欢独立板块：独立于每日推荐 30 首的个性歌单流，按 batch 换一批、exclude 去重。
pub async fn get_guess_like(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let ciyuanxi_id = str_of(&data, "ciyuanxi_id");
    if ciyuanxi_id.is_empty() {
        return ctx.ok("ok", json!({ "items": [], "require_login": true }));
    }
    let limit = data
        .get("limit")
        .and_then(|v| v.as_i64())
        .unwrap_or(15)
        .clamp(1, 30) as usize;
    let batch = data
        .get("batch")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(1_000_000) as u32;
    let exclude: HashSet<String> = data
        .get("exclude")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str())
                .map(|s| domain::clip_chars(s.trim(), 64))
                .filter(|s| !s.is_empty())
                .take(300)
                .collect()
        })
        .unwrap_or_default();
    match service::get_guess_like(pool, &ciyuanxi_id, limit, batch, &exclude).await {
        Ok(result) => ctx.ok("ok", result),
        Err(e) => {
            tracing::error!("get_guess_like failed: {e}");
            ctx.err(500, "服务器错误")
        }
    }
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
    if events.len() > domain::MAX_EVENTS {
        return ctx.err(400, "事件列表超限");
    }
    if events.is_empty() {
        return ctx.ok("ok", json!({ "accepted": 0, "received": 0 }));
    }
    let parsed: Vec<ParsedRecommendEvent> = events
        .iter()
        .filter_map(domain::parse_recommend_event)
        .collect();
    match service::report_recommend_events(pool, &ciyuanxi_id, &parsed, events.len()).await {
        Ok(outcome) => ctx.ok(
            "ok",
            json!({ "accepted": outcome.accepted, "received": outcome.received }),
        ),
        Err(e) => {
            tracing::error!("report_recommend_events failed: {e}");
            ctx.err(500, "服务器错误")
        }
    }
}

pub async fn report_daily_dislike(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let ciyuanxi_id = str_of(&data, "ciyuanxi_id");
    if ciyuanxi_id.is_empty() {
        // 同 get_daily_recommend：401 会被旧客户端误判为登录失效
        return ctx.ok("ok", json!({ "ok": false, "require_login": true }));
    }
    let song_name = domain::clip_chars(str_of(&data, "song_name").trim(), 200);
    let singer = domain::clip_chars(str_of(&data, "singer").trim(), 200);
    if song_name.is_empty() {
        return ctx.err(400, "缺少歌曲信息");
    }
    service::report_daily_dislike(pool, &ciyuanxi_id, &song_name, &singer).await;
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
        Some(a) => a,
        None => return ctx.err(400, "缺少歌曲列表"),
    };
    if songs.is_empty() || songs.len() > 200 {
        return ctx.err(400, "歌曲列表为空或超限");
    }
    let signal_type = str_of(&data, "signal_type");
    let pairs: Vec<(String, String)> = songs
        .iter()
        .filter_map(|s| {
            let song_name = s.get("song_name").and_then(|v| v.as_str()).unwrap_or("");
            let singer = s.get("singer").and_then(|v| v.as_str()).unwrap_or("");
            let name = domain::clip_chars(song_name.trim(), 200);
            if name.is_empty() {
                None
            } else {
                Some((name, domain::clip_chars(singer.trim(), 200)))
            }
        })
        .collect();
    let saved = service::report_daily_like(pool, &ciyuanxi_id, &pairs, &signal_type).await;
    ctx.ok("ok", json!({ "saved": saved }))
}
