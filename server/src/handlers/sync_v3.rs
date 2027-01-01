//! Sync V3 HTTP 适配层：参数解析、上限校验、按用户限流，业务在 `crate::sync_v3`。

use axum::response::Response;
use serde_json::Value;
use sqlx::MySqlPool;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::response::ReqCtx;
use crate::shared::helpers::{parse_body, str_of};
use crate::sync_v3;

const RATE_LIMIT_PER_MINUTE: i64 = 180;

/// 按用户粗粒度限流（每用户每分钟 180 次 manifest/pull/push），防止滥用与大包风暴。
fn allow_request(user_id: &str) -> bool {
    static LIMIT: OnceLock<Mutex<HashMap<String, (i64, i64)>>> = OnceLock::new();
    let map = LIMIT.get_or_init(|| Mutex::new(HashMap::new()));
    let now_min = crate::sync_v3::now_ms_public() / 60_000;
    let mut guard = match map.lock() {
        Ok(g) => g,
        Err(_) => return true,
    };
    if guard.len() > 20_000 {
        guard.retain(|_, (m, _)| *m == now_min);
    }
    let entry = guard.entry(user_id.to_string()).or_insert((now_min, 0));
    if entry.0 != now_min {
        *entry = (now_min, 0);
    }
    if entry.1 >= RATE_LIMIT_PER_MINUTE {
        return false;
    }
    entry.1 += 1;
    true
}

pub async fn sync_v3_manifest(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let user_id = str_of(&data, "user_id").trim().to_string();
    if user_id.is_empty() {
        return ctx.err(400, "参数错误");
    }
    if !allow_request(&user_id) {
        return ctx.err(429, "同步请求过于频繁，请稍后再试");
    }
    match sync_v3::manifest(pool, &user_id).await {
        Ok(v) => ctx.ok("ok", v),
        Err(e) => {
            tracing::error!("sync_v3_manifest failed: {e}");
            ctx.err(500, "同步清单获取失败")
        }
    }
}

pub async fn sync_v3_pull(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let user_id = str_of(&data, "user_id").trim().to_string();
    if user_id.is_empty() {
        return ctx.err(400, "参数错误");
    }
    if !allow_request(&user_id) {
        return ctx.err(429, "同步请求过于频繁，请稍后再试");
    }
    let mut cursors: HashMap<String, i64> = HashMap::new();
    if let Some(obj) = data.get("cursors").and_then(Value::as_object) {
        for (k, v) in obj {
            if let Some(n) = v.as_i64() {
                if n > 0 {
                    cursors.insert(k.clone(), n);
                }
            }
        }
    }
    let limit = data
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(198)
        .clamp(1, sync_v3::MAX_PULL_LIMIT as i64) as usize;
    match sync_v3::pull(pool, &user_id, &cursors, limit).await {
        Ok(v) => ctx.ok("ok", v),
        Err(e) => {
            tracing::error!("sync_v3_pull failed: {e}");
            ctx.err(500, "同步拉取失败")
        }
    }
}

pub async fn sync_v3_push(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let user_id = str_of(&data, "user_id").trim().to_string();
    if user_id.is_empty() {
        return ctx.err(400, "参数错误");
    }
    if !allow_request(&user_id) {
        return ctx.err(429, "同步请求过于频繁，请稍后再试");
    }
    let device_id = str_of(&data, "device_id").trim().chars().take(64).collect::<String>();
    let mutations = match data.get("mutations").and_then(Value::as_array) {
        Some(a) if !a.is_empty() => a,
        _ => return ctx.err(400, "缺少 mutations"),
    };
    if mutations.len() > sync_v3::MAX_PUSH_MUTATIONS {
        return ctx.err(400, "mutations 数量超限");
    }
    match sync_v3::push(pool, &user_id, &device_id, mutations).await {
        Ok(v) => ctx.ok("ok", v),
        Err(e) => {
            tracing::error!("sync_v3_push failed: {e}");
            ctx.err(500, "同步提交失败")
        }
    }
}

/// 手动覆盖保底：把 domain 中不在 keep_ids 的非删除记录标为 tombstone（保留原 payload），
/// 事务提交后物化到旧快照；返回 tombstone 条数。
pub async fn sync_v3_delete_missing(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let user_id = str_of(&data, "user_id").trim().to_string();
    if user_id.is_empty() {
        return ctx.err(400, "参数错误");
    }
    if !allow_request(&user_id) {
        return ctx.err(429, "同步请求过于频繁，请稍后再试");
    }
    let domain = str_of(&data, "domain").trim().to_string();
    if !sync_v3::is_valid_domain(&domain) {
        return ctx.err(400, "domain 非法");
    }
    let keep_ids: Vec<String> = match data.get("keep_ids").and_then(Value::as_array) {
        Some(arr) => {
            if arr.len() > 20_000 {
                return ctx.err(400, "keep_ids 数量超限");
            }
            let mut out = Vec::with_capacity(arr.len());
            for v in arr {
                let Some(s) = v.as_str() else {
                    return ctx.err(400, "keep_ids 参数错误");
                };
                if !sync_v3::is_valid_record_id(s) {
                    return ctx.err(400, "keep_ids 参数错误");
                }
                out.push(s.to_string());
            }
            out
        }
        None => return ctx.err(400, "缺少 keep_ids"),
    };
    match sync_v3::delete_missing(pool, &user_id, &domain, &keep_ids).await {
        Ok(n) => ctx.ok("ok", serde_json::json!({ "deleted_count": n })),
        Err(e) => {
            tracing::error!("sync_v3_delete_missing failed: {e}");
            ctx.err(500, "同步清理失败")
        }
    }
}
