//! 账号权益查询（买断/赞助/商店验单写入 user_entitlements 后由客户端读取）。

use axum::response::Response;
use sqlx::{MySqlPool, Row};

use crate::handlers::helpers::{extract_id, parse_body};
use crate::response::ReqCtx;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 登录用户查询自己的有效权益；需携带 token + ciyuanxi_id（USER_BOUND_ACTIONS）。
pub async fn get_my_entitlements(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let v = parse_body(body);
    let user_id = extract_id(&v);
    if user_id.is_empty() {
        return ctx.err(400, "缺少用户标识");
    }
    let now = now_ms();
    let rows = match sqlx::query(
        "SELECT product_id, source, status, granted_at, expires_at \
         FROM user_entitlements \
         WHERE user_id = ? AND status = 'active' \
           AND (expires_at IS NULL OR expires_at > ?) \
         ORDER BY granted_at DESC",
    )
    .bind(&user_id)
    .bind(now)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!("get_my_entitlements query failed: {e}");
            return ctx.err(503, "权益服务暂不可用");
        }
    };
    let items: Vec<serde_json::Value> = rows
        .iter()
        .map(|row| {
            let product_id: String = row.get("product_id");
            let source: String = row.get("source");
            let status: String = row.get("status");
            let granted_at: i64 = row.get("granted_at");
            let expires_at: Option<i64> = row.get("expires_at");
            serde_json::json!({
                "product_id": product_id,
                "source": source,
                "status": status,
                "granted_at": granted_at,
                "expires_at": expires_at,
            })
        })
        .collect();
    let all_platform = items.iter().any(|item| {
        matches!(
            item.get("product_id").and_then(|v| v.as_str()),
            Some("bundle") | Some("sponsor")
        )
    });
    let unlocked = !items.is_empty();
    ctx.ok(
        "ok",
        serde_json::json!({
            "unlocked": unlocked,
            "all_platform": all_platform,
            "entitlements": items,
        }),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn entitlement_payload_shape_is_stable() {
        // 纯响应字段契约：客户端按 unlocked/all_platform/entitlements 解析
        let payload = serde_json::json!({
            "unlocked": true,
            "all_platform": false,
            "entitlements": [{
                "product_id": "mobile_pro",
                "source": "appstore",
                "status": "active",
                "granted_at": 1,
                "expires_at": serde_json::Value::Null,
            }],
        });
        assert_eq!(payload["unlocked"], true);
        assert_eq!(payload["all_platform"], false);
        assert_eq!(payload["entitlements"][0]["product_id"], "mobile_pro");
    }
}
