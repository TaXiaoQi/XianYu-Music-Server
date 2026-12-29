use axum::response::Response;
use serde_json::{json, Value};
use sqlx::MySqlPool;

use super::{err, proxy_response, AdminCtx};
use crate::shared::helpers::{parse_body, str_of};
use crate::sign;

fn local_api_base(ctx: &AdminCtx) -> String {
    let addr = ctx.config.listen_addr.replace("0.0.0.0", "127.0.0.1");
    format!("http://{}", addr)
}

fn nonce() -> String {
    uuid::Uuid::new_v4().simple().to_string().chars().take(16).collect()
}

fn sign_headers(timestamp: &str, nonce: &str, body: &str, secret: &str) -> Vec<(String, String)> {
    let sig = sign::hmac_sha256_hex(format!("{}{}{}", timestamp, nonce, body).as_bytes(), secret);
    vec![
        ("X-Timestamp".to_string(), timestamp.to_string()),
        ("X-Nonce".to_string(), nonce.to_string()),
        ("X-Sign".to_string(), sig),
    ]
}

// XYY-03（渗透修复）：代签测试仅允许覆盖非敏感 App 测试接口白名单，
// 排除 install/check、后台接口以及内部配额扣减等运维动作。
const PROXY_ALLOWED_ACTIONS: &[&str] = &[
    "get_source_status",
    "get_captcha",
    "get_user_agreement",
    "get_version_status",
    "get_latest_version",
    "get_announcement",
    "get_about_config",
    "get_site_logo",
    "get_leaderboard",
    "register",
    "user_login",
    "login_by_code",
    "send_verify_code",
    "reset_password",
    "verify_captcha",
    "check_ban_status",
    "delete_account",
    "get_user_info",
    "get_user_settings",
    "check_username",
    "report_listen_stats",
    "submit_feedback",
    "submit_appeal",
    "list_wallpapers",
    "error",
    "open",
    "email_get_captcha_config",
    "email_get_turnstile_config",
    "email_send_code",
    "email_register",
    "email_login",
    "email_reset_password",
    "email_get_profile",
];

fn is_valid_api_action_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub async fn proxy_api_test(body: &str, ctx: &AdminCtx, _pool: &MySqlPool) -> Response {
    if ctx.role != "super_admin" {
        return err(403, "仅超级管理员可使用接口代签测试");
    }
    if std::env::var("DISABLE_PROXY_API_TEST").ok().as_deref() == Some("1") {
        return err(404, "接口代签测试已关闭");
    }
    let data = parse_body(body);
    let api_action = str_of(&data, "api_action").trim().to_string();
    let method = str_of(&data, "method").to_uppercase();
    let req_body = str_of(&data, "body").to_string();
    let need_sign = str_of(&data, "need_sign") == "1";
    if !is_valid_api_action_name(&api_action) {
        return err(400, "接口名称不合法");
    }
    if !PROXY_ALLOWED_ACTIONS.contains(&api_action.as_str()) {
        return err(403, "目标接口不在代签测试白名单内");
    }
    let method = if method.is_empty() { "POST".to_string() } else { method };
    if method != "GET" && method != "POST" {
        return err(400, "仅支持 GET 或 POST 方法");
    }
    tracing::info!(
        "SECURITY proxy_api_test 代签调用: admin_id={} user={} ip={} target={} method={} need_sign={}",
        ctx.id,
        ctx.username,
        ctx.ip,
        api_action,
        method,
        need_sign
    );
    let url = format!("{}/api", local_api_base(ctx));
    let secret = &ctx.config.api_secret;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap_or_default();

    let result = if method == "POST" {
        let mut req = client
            .post(&url)
            .query(&[("action", api_action.as_str())])
            .body(req_body.clone())
            .header("content-type", "application/json; charset=utf-8");
        if need_sign {
            let ts = sign::now_ts().to_string();
            let n = nonce();
            for (k, v) in sign_headers(&ts, &n, &req_body, secret) {
                req = req.header(k, v);
            }
        }
        req.send().await
    } else {
        let mut req = client.get(&url).query(&[("action", api_action.as_str())]);
        if need_sign {
            let ts = sign::now_ts().to_string();
            let n = nonce();
            for (k, v) in sign_headers(&ts, &n, "", secret) {
                req = req.header(k, v);
            }
        }
        req.send().await
    };

    match result {
        Ok(resp) => {
            let http_code = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            match serde_json::from_str::<Value>(&text) {
                Ok(mut v) => {
                    if let Some(map) = v.as_object_mut() {
                        map.insert("http_code".into(), json!(http_code));
                    }
                    proxy_response(Some(v))
                }
                Err(_) => {
                    let short: String = text.chars().take(200).collect();
                    let raw: String = text.chars().take(500).collect();
                    proxy_response(Some(json!({
                        "code": 500, "msg": format!("返回非JSON: {}", short),
                        "http_code": http_code, "raw": raw,
                    })))
                }
            }
        }
        Err(e) => { tracing::error!("请求失败: {e}"); err(500, "请求失败") },
    }
}

#[cfg(test)]
mod proxy_tests {
    #[test]
    fn proxy_whitelist_excludes_install_and_admin_actions() {
        assert!(!super::PROXY_ALLOWED_ACTIONS.contains(&"install"));
        assert!(!super::PROXY_ALLOWED_ACTIONS.contains(&"check"));
        assert!(super::PROXY_ALLOWED_ACTIONS.iter().all(|a| super::is_valid_api_action_name(a)));
        assert!(super::is_valid_api_action_name("get_user_info"));
        assert!(!super::is_valid_api_action_name("../admin/api"));
        assert!(!super::is_valid_api_action_name("Get_User_Info"));
    }
}
