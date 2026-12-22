//! 30 天全功能试用状态服务端记录。
//!
//! 客户端上报 `device_hash = sha256(匿名 device_id)`，服务端记录首次见到该设备的
//! 时间作为 `trial_start_ms`（权威起点），并维护 `max_seen_ms` 防时钟回拨。
//! 客户端把本地状态与服务端返回合并（开始取最早、最大时间取最大），用于防止
//! 卸载重装/清数据无限重置试用。

use axum::response::Response;
use sqlx::{MySqlPool, Row};

use crate::handlers::helpers::{parse_body, str_of};
use crate::response::ReqCtx;

const TRIAL_DURATION_MS: i64 = 30 * 24 * 60 * 60 * 1000;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn valid_device_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub async fn trial_status(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let v = parse_body(body);
    let device_hash = str_of(&v, "device_hash").trim().to_ascii_lowercase();
    if !valid_device_hash(&device_hash) {
        return ctx.err(400, "device_hash 必须为 64 位十六进制 SHA-256");
    }
    let now = now_ms();
    let existing = match sqlx::query(
        "SELECT trial_start_ms, max_seen_ms FROM trial_records WHERE device_hash = ?",
    )
    .bind(&device_hash)
    .fetch_optional(pool)
    .await
    {
        Ok(row) => row,
        Err(e) => {
            tracing::warn!("trial_status query failed: {e}");
            return ctx.err(503, "试用状态服务暂不可用");
        }
    };
    let (trial_start_ms, max_seen_ms) = match existing {
        Some(row) => {
            let start: i64 = row.get("trial_start_ms");
            let max_seen: i64 = row.get("max_seen_ms");
            let new_max = max_seen.max(now);
            let _ = sqlx::query(
                "UPDATE trial_records SET max_seen_ms = ?, updated_at = ? WHERE device_hash = ?",
            )
            .bind(new_max)
            .bind(now)
            .bind(&device_hash)
            .execute(pool)
            .await;
            (start, new_max)
        }
        None => {
            let _ = sqlx::query(
                "INSERT IGNORE INTO trial_records \
                 (device_hash, trial_start_ms, max_seen_ms, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(&device_hash)
            .bind(now)
            .bind(now)
            .bind(now)
            .bind(now)
            .execute(pool)
            .await;
            match sqlx::query(
                "SELECT trial_start_ms, max_seen_ms FROM trial_records WHERE device_hash = ?",
            )
            .bind(&device_hash)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten()
            {
                Some(row) => {
                    let start: i64 = row.get("trial_start_ms");
                    let max_seen: i64 = row.get("max_seen_ms");
                    (start, max_seen.max(now))
                }
                None => (now, now),
            }
        }
    };
    let expires_at_ms = trial_start_ms.saturating_add(TRIAL_DURATION_MS);
    let expired = now.max(max_seen_ms) >= expires_at_ms;
    ctx.ok(
        "ok",
        serde_json::json!({
            "trial_start_ms": trial_start_ms,
            "max_seen_ms": max_seen_ms,
            "server_time_ms": now,
            "trial_expire_ms": expires_at_ms,
            "expired": expired,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_hash_requires_sha256_hex() {
        assert!(valid_device_hash(&"a".repeat(64)));
        assert!(valid_device_hash(&"0123456789abcdef".repeat(4)));
        assert!(!valid_device_hash("abc"));
        assert!(!valid_device_hash(&"g".repeat(64)));
        assert!(!valid_device_hash(&"A".repeat(64).to_lowercase().repeat(2)));
    }
}
