use axum::response::Response;
use serde_json::Value;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::admin::wallpaper::sha256_hex;
use crate::response::ReqCtx;

const TOKEN_TTL_DAYS: i64 = 30;
const TOKEN_RENEW_THRESHOLD_DAYS: i64 = 15;
const MAX_TOKENS_PER_USER: i64 = 10;
const TOKEN_CACHE_TTL_SECONDS: i64 = 15;
const TOKEN_TOUCH_INTERVAL_SECONDS: i64 = 300;
const TOKEN_CACHE_MAX_ENTRIES: usize = 4096;

#[derive(Clone)]
struct CachedToken {
    ciyuanxi_id: String,
    device_id: String,
    expires_unix: i64,
    cached_at: i64,
}

fn token_cache() -> &'static Mutex<HashMap<String, CachedToken>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedToken>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

const USER_BOUND_ACTIONS: &[&str] = &[
    // settings
    "get_user_info",
    "get_user_settings",
    "update_profile",
    "change_password",
    "update_ciyuanxi_id",
    "bind_email",
    "get_avatar_status",
    "get_nickname_status",
    "report_listen_stats",
    "report_listen_events",
    "get_listen_stats_summary",
    "deduct_master_quota",
    "get_master_quota_usage",
    // recommend
    "get_daily_recommend",
    "get_guess_like",
    "score_daily_recommend",
    "report_recommend_events",
    "report_daily_like",
    "report_daily_dislike",
    // 行为上报：写入用户播放历史/听歌时长，必须绑定本人（防匿名冒名投毒榜单）
    "report_user_behavior",
    // social
    "submit_feedback",
    "submit_appeal",
    "get_my_feedback_notifications",
    "confirm_feedback_notification",
    "get_nickname_change_notices",
    "confirm_nickname_change_notice",
    "list_my_feedback",
    // wallpaper
    "my_wallpapers",
    "upload_wallpaper",
    // theme（主题中心）
    "my_themes",
    "upload_theme",
    // file / settings / favorites / plugin sync
    "file_sync_upload_start",
    "file_sync_upload_chunk",
    "file_sync_upload_finish",
    "file_sync_download",
    "file_sync_delete_playlist",
    "file_sync_v2_download_ops",
    "plugin_sync_upload_one",
    "plugin_sync_upload_batch",
    "plugin_sync_download",
    "plugin_sync_delete",
    "settings_sync_upload",
    "settings_sync_download",
    "favorites_sync_upload",
    "favorites_sync_download",
    "history_sync_upload",
    "history_sync_download",
    "cloud_creds_upload",
    "cloud_creds_download",
    // sync v3 记录级增量同步
    "sync_v3_manifest",
    "sync_v3_pull",
    "sync_v3_push",
    "sync_v3_delete_missing",
    // upload
    "upload_avatar",
    // account lifecycle
    "delete_account",
    "preverify_delete_account",
    // cloud provider server-side login relay (must be bound to logged-in account)
    "thunder_login",
    // 客户端权益查询
    "get_my_entitlements",
    // watch 联动：设备在线状态（需本账号 token）；命令中继走 watch_relay WebSocket
    "watch_phone_ping",
    "watch_phone_query",
];

/// 该 action 是否要求用户 token（供限流等模块判定请求可否匿名发起）
pub(crate) fn requires_user_token(action: &str) -> bool {
    USER_BOUND_ACTIONS.contains(&action)
}

pub async fn issue(pool: &MySqlPool, ciyuanxi_id: &str, device_id: &str) -> String {
    let token = crate::shared::helpers::random_hex(32);
    let _ = sqlx::query("DELETE FROM user_tokens WHERE ciyuanxi_id = ? AND device_id = ?")
        .bind(ciyuanxi_id)
        .bind(device_id)
        .execute(pool)
        .await;
    let _ = sqlx::query(
        "INSERT INTO user_tokens (token, ciyuanxi_id, device_id, expires_at) VALUES (?, ?, ?, DATE_ADD(NOW(), INTERVAL ? DAY))",
    )
    .bind(sha256_hex(token.as_bytes()))
    .bind(ciyuanxi_id)
    .bind(device_id)
    .bind(TOKEN_TTL_DAYS)
    .execute(pool)
    .await;
    prune(pool, ciyuanxi_id).await;
    token
}

pub async fn revoke_user(pool: &MySqlPool, ciyuanxi_id: &str) {
    let _ = sqlx::query("DELETE FROM user_tokens WHERE ciyuanxi_id = ?")
        .bind(ciyuanxi_id)
        .execute(pool)
        .await;
}

/// token 落库一律存 SHA-256 摘要（防拖库冒用）。V-04 修复：彻底移除明文 token 直配回退，
/// 否则拖库拿到历史明文行即可直接冒充用户。
/// （sql 需含 id 列，且 token 占位符是唯一绑定参数）
async fn find_by_token(pool: &MySqlPool, sql: &str, token: &str) -> Option<MySqlRow> {
    let digest = sha256_hex(token.as_bytes());
    sqlx::query(sql)
        .bind(&digest)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

/// 仅校验 token 有效性并返回归属用户，不比对身份
/// （供请求体里没有 ciyuanxi_id/user_id 的 action 使用，如 upload_cover）
pub async fn resolve_owner(pool: &MySqlPool, token: &str) -> Option<String> {
    find_by_token(
        pool,
        "SELECT id, ciyuanxi_id FROM user_tokens WHERE token = ? AND expires_at > NOW() LIMIT 1",
        token,
    )
    .await
    .and_then(|row| row.try_get::<String, _>("ciyuanxi_id").ok())
}

async fn prune(pool: &MySqlPool, ciyuanxi_id: &str) {
    let _ = sqlx::query("DELETE FROM user_tokens WHERE expires_at < NOW()")
        .execute(pool)
        .await;
    let _ = sqlx::query(
        "DELETE FROM user_tokens WHERE ciyuanxi_id = ? AND id NOT IN (
            SELECT id FROM (
                SELECT id FROM user_tokens WHERE ciyuanxi_id = ? ORDER BY id DESC LIMIT ?
            ) recent
        )",
    )
    .bind(ciyuanxi_id)
    .bind(ciyuanxi_id)
    .bind(MAX_TOKENS_PER_USER)
    .execute(pool)
    .await;
}

enum OwnerState {
    Valid,
    Expired,
    Mismatch,
    DeviceMismatch,
    Unknown,
}

async fn verify_lookup(pool: &MySqlPool, key: &str) -> Option<MySqlRow> {
    sqlx::query(
        "SELECT id, ciyuanxi_id, device_id, UNIX_TIMESTAMP(expires_at) AS expires_unix,
                (expires_at < DATE_ADD(NOW(), INTERVAL ? DAY)) AS need_renew,
                (last_used_at IS NULL OR last_used_at < DATE_SUB(NOW(), INTERVAL ? SECOND)) AS should_touch
         FROM user_tokens WHERE token = ? AND expires_at > NOW() LIMIT 1",
    )
    .bind(TOKEN_RENEW_THRESHOLD_DAYS)
    .bind(TOKEN_TOUCH_INTERVAL_SECONDS)
    .bind(key)
    .fetch_optional(pool)
    .await
    .map_err(|e| {
        // DB 抖动被吞成 None 会把有效 token 误判为 Unknown → 误弹"登录失效"
        tracing::warn!("token 校验查询失败(DB): {e}");
        e
    })
    .ok()
    .flatten()
}

/// 已存 token 绑定了非空 device_id 时，请求若声明了 device_id 则必须一致；
/// 请求未携带 device_id（旧客户端部分 body）不强制拦截，避免误踢正常在线端。
fn device_matches(stored_device_id: &str, req_device_id: &str) -> bool {
    stored_device_id.is_empty()
        || req_device_id.is_empty()
        || stored_device_id == req_device_id
}

async fn verify_owner(
    pool: &MySqlPool,
    token: &str,
    identity: Option<&str>,
    req_device_id: &str,
) -> OwnerState {
    let now = now_unix();
    if let Some(cached) = token_cache().lock().unwrap().get(token).cloned() {
        if now - cached.cached_at < TOKEN_CACHE_TTL_SECONDS {
            if cached.expires_unix <= now {
                return OwnerState::Expired;
            }
            if !device_matches(&cached.device_id, req_device_id) {
                return OwnerState::DeviceMismatch;
            }
            if identity.is_some_and(|idn| idn != cached.ciyuanxi_id) {
                return OwnerState::Mismatch;
            }
            return OwnerState::Valid;
        }
    }

    let digest = sha256_hex(token.as_bytes());
    // V-04：只按 SHA-256 摘要查询，不再回退明文 token 比对
    let row = verify_lookup(pool, &digest).await;
    if let Some(row) = row {
        let id: i64 = row.try_get("id").unwrap_or(0);
        let owner: String = row.get("ciyuanxi_id");
        if identity.is_some_and(|idn| idn != owner.as_str()) {
            return OwnerState::Mismatch;
        }
        let stored_device_id: String = row.try_get("device_id").unwrap_or_default();
        if !device_matches(&stored_device_id, req_device_id) {
            return OwnerState::DeviceMismatch;
        }
        let expires_unix: i64 = row.try_get("expires_unix").unwrap_or(0);
        let need_renew: i64 = row.try_get("need_renew").unwrap_or(0);
        let should_touch: i64 = row.try_get("should_touch").unwrap_or(1);
        if need_renew == 1 {
            let _ = sqlx::query(
                "UPDATE user_tokens SET last_used_at = NOW(), expires_at = DATE_ADD(NOW(), INTERVAL ? DAY) WHERE id = ?",
            )
            .bind(TOKEN_TTL_DAYS)
            .bind(id)
            .execute(pool)
            .await;
        } else if should_touch == 1 {
            let _ = sqlx::query("UPDATE user_tokens SET last_used_at = NOW() WHERE id = ?")
                .bind(id)
                .execute(pool)
                .await;
        }
        let mut cache = token_cache().lock().unwrap();
        if cache.len() > TOKEN_CACHE_MAX_ENTRIES {
            cache.retain(|_, v| v.expires_unix > now);
        }
        cache.insert(
            token.to_string(),
            CachedToken {
                ciyuanxi_id: owner,
                device_id: stored_device_id,
                expires_unix,
                cached_at: now,
            },
        );
        return OwnerState::Valid;
    }
    let exists = find_by_token(pool, "SELECT id FROM user_tokens WHERE token = ? LIMIT 1", token)
        .await
        .is_some();
    if exists {
        OwnerState::Expired
    } else {
        OwnerState::Unknown
    }
}

pub async fn check_dispatch_auth(
    action: &str,
    body: &str,
    ctx: &ReqCtx,
    pool: &MySqlPool,
) -> Option<Response> {
    if !USER_BOUND_ACTIONS.contains(&action) {
        return None;
    }
    let data: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    // 身份键必须与 helpers::extract_id 完全一致：handler 兜底接受 "id"/"uid"，
    // 这里若只认 ciyuanxi_id/user_id，攻击者可用 {"id":"他人","token":"自己的有效token"}
    // 让身份提取为 None 而跳过 token 归属校验（第 5 轮渗透实证的 IDOR），故四处全列
    let identity = ["ciyuanxi_id", "user_id", "id", "uid"]
        .iter()
        .map(|k| match data.get(*k) {
            Some(Value::String(s)) => s.trim().to_string(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        })
        .find(|v| !v.is_empty());
    let token = data
        .get("token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if token.is_empty() {
        if ctx.config.require_user_token {
            return Some(ctx.err(401, "登录状态已失效，请更新客户端后重新登录"));
        }
        return None;
    }
    let req_device_id = ["device_id", "deviceId"]
        .iter()
        .map(|k| data.get(*k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string())
        .find(|v| !v.is_empty())
        .unwrap_or_else(|| ctx.device_id.clone());
    // 即使请求体未带身份字段（仅 {token}）也必须验证 token 有效性，不能提前跳过鉴权
    match verify_owner(pool, &token, identity.as_deref(), &req_device_id).await {
        OwnerState::Valid => None,
        OwnerState::DeviceMismatch => {
            tracing::warn!(
                "token设备不匹配: action={} body身份={} ip={}",
                action,
                identity.as_deref().unwrap_or("-"),
                ctx.client_ip
            );
            Some(ctx.err(401, "登录凭证与当前设备不匹配，请重新登录"))
        }
        OwnerState::Mismatch => {
            // 诊断日志：定位"登录后立马弹失效"（疑似换号后本地残留旧 ciyuanxi_id）
            let owner_now = sqlx::query_scalar::<_, String>(
                "SELECT ciyuanxi_id FROM user_tokens WHERE token = ? LIMIT 1",
            )
            .bind(sha256_hex(token.as_bytes()))
            .fetch_optional(pool)
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
            tracing::warn!(
                "token归属不匹配: action={} body身份={} token归属={} ip={}",
                action,
                identity.as_deref().unwrap_or("-"),
                owner_now,
                ctx.client_ip
            );
            Some(ctx.err(401, "登录状态与账号不匹配，请重新登录"))
        }
        OwnerState::Expired => {
            tracing::info!(
                "token已过期: action={} identity={}",
                action,
                identity.as_deref().unwrap_or("-")
            );
            Some(ctx.err(401, "登录已过期，请重新登录"))
        }
        OwnerState::Unknown => {
            if ctx.config.require_user_token {
                tracing::warn!(
                    "token不存在(unknown): action={} body身份={} ip={}",
                    action,
                    identity.as_deref().unwrap_or("-"),
                    ctx.client_ip
                );
                Some(ctx.err(401, "登录状态已失效，请重新登录"))
            } else {
                None
            }
        }
    }
}
