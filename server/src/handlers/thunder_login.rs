//! 迅雷云盘账密登录服务端中转（Watch 端不再内置 client_secret）。
//!
//! 流程与旧 Watch 直连一致，但 `client_secret` 只从服务端配置
//! （`thunder_client_secret` / 环境变量 `THUNDER_CLIENT_SECRET`）读取：
//! 1) POST /v1/shield/captcha/init 预取 captcha_token；
//! 2) POST /v1/auth/signin 换 access_token / refresh_token。
//!
//! 该 action 位于 USER_BOUND_ACTIONS（必须携带已登录的弦予账号 token），
//! 避免被匿名当作开放代理滥用。

use std::time::Duration;

use axum::response::Response;
use serde_json::{json, Value};
use sqlx::MySqlPool;

use crate::handlers::helpers::{parse_body, str_of};
use crate::response::ReqCtx;

const CLIENT_ID: &str = "Xqp0kJBXWhwaTpB6";
const CLIENT_VERSION: &str = "1.93.10";
const XL_USER_BASE: &str = "https://xluser-ssl.xunlei.com/v1";
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

fn md5_hex(input: &str) -> String {
    format!("{:x}", md5::compute(input.as_bytes()))
}

fn upstream_error(data: &Value, status: u16) -> (String, String) {
    let code = data
        .get("error_code")
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .unwrap_or_else(|| v.to_string())
        })
        .unwrap_or_default();
    let desc = data
        .get("error_description")
        .or_else(|| data.get("error"))
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .unwrap_or_else(|| v.to_string())
        })
        .unwrap_or_default();
    if desc.contains("result:\"review\"") {
        return (
            code,
            "触发迅雷安全验证，请稍后再试（可尝试切换网络）".to_string(),
        );
    }
    if code == "4022" || desc.contains("invalid_account_or_password") {
        return (code, "账号或密码错误".to_string());
    }
    if !desc.is_empty() {
        let truncated: String = desc.chars().take(120).collect();
        let msg = if code.is_empty() {
            truncated
        } else {
            format!("{truncated}({code})")
        };
        return (code, msg);
    }
    (code, format!("服务异常({status})"))
}

pub async fn thunder_login(body: &str, ctx: ReqCtx, _pool: &MySqlPool) -> Response {
    let v = parse_body(body);
    let username = str_of(&v, "username").trim().to_string();
    let password = str_of(&v, "password");
    if username.is_empty() || password.is_empty() {
        return ctx.err(400, "请填写账号和密码");
    }
    if username.chars().count() > 128 || password.chars().count() > 256 {
        return ctx.err(400, "账号或密码过长");
    }
    let secret = ctx.config.thunder_client_secret.trim().to_string();
    if secret.is_empty() {
        return ctx.err(503, "服务端未配置迅雷云盘登录");
    }
    let device_id = md5_hex(&format!("{username}{password}"));
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("[thunder_login] 创建 HTTP 客户端失败: {e}");
            return ctx.err(500, "服务异常，请稍后再试");
        }
    };

    let init = match client
        .post(format!("{XL_USER_BASE}/shield/captcha/init"))
        .header("User-Agent", BROWSER_UA)
        .header("Accept", "application/json;charset=UTF-8")
        .header("x-device-id", &device_id)
        .header("x-client-id", CLIENT_ID)
        .header("x-client-version", CLIENT_VERSION)
        .json(&json!({
            "action": "POST:/v1/auth/signin",
            "captcha_token": "",
            "client_id": CLIENT_ID,
            "device_id": device_id,
            "meta": { "username": username },
        }))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("[thunder_login] captcha/init 网络失败: {e}");
            return ctx.err(502, "登录失败，请稍后再试");
        }
    };
    let init_status = init.status();
    let init_json: Value = init.json().await.unwrap_or(Value::Null);
    if !init_status.is_success() {
        let (_, msg) = upstream_error(&init_json, init_status.as_u16());
        return ctx.err(400, &format!("人机验证获取失败: {msg}"));
    }
    let captcha_token = init_json
        .get("captcha_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if captcha_token.is_empty() {
        return ctx.err(400, "需要人机验证，请稍后再试");
    }

    let resp = match client
        .post(format!("{XL_USER_BASE}/auth/signin"))
        .header("User-Agent", BROWSER_UA)
        .header("Accept", "application/json;charset=UTF-8")
        .header("x-device-id", &device_id)
        .header("x-client-id", CLIENT_ID)
        .header("x-client-version", CLIENT_VERSION)
        .json(&json!({
            "captcha_token": captcha_token,
            "client_id": CLIENT_ID,
            "client_secret": secret,
            "username": username,
            "password": password,
        }))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("[thunder_login] auth/signin 网络失败: {e}");
            return ctx.err(502, "登录失败，请稍后再试");
        }
    };
    let resp_status = resp.status();
    let resp_json: Value = resp.json().await.unwrap_or(Value::Null);
    if !resp_status.is_success() {
        let (_, msg) = upstream_error(&resp_json, resp_status.as_u16());
        return ctx.err(400, &msg);
    }
    let access_token = resp_json
        .get("access_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if access_token.is_empty() {
        let (_, msg) = upstream_error(&resp_json, resp_status.as_u16());
        return ctx.err(400, &msg);
    }
    let refresh_token = resp_json
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let user_id = resp_json
        .get("sub")
        .or_else(|| resp_json.get("user_id"))
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .unwrap_or_else(|| v.to_string())
        })
        .unwrap_or_default();

    ctx.json(
        200,
        "ok",
        Some(json!({
            "access_token": access_token,
            "refresh_token": refresh_token,
            "user_id": user_id,
            "device_id": device_id,
        })),
    )
}
