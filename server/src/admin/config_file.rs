use axum::response::Response;
use serde_json::{json, Map, Number, Value};
use sqlx::MySqlPool;

use super::{err, log_operation, ok, AdminCtx};
use crate::shared::helpers::{bool_of, int_of, parse_body, str_of};

fn config_path() -> std::path::PathBuf {
    std::path::Path::new("config.json").to_path_buf()
}

fn default_config(ctx: &AdminCtx) -> Value {
    json!({
        "db_host": ctx.config.db_host.clone(),
        "db_port": ctx.config.db_port,
        "db_name": ctx.config.db_name.clone(),
        "db_user": ctx.config.db_user.clone(),
        "db_pass": ctx.config.db_pass.clone(),
        "db_charset": ctx.config.db_charset.clone(),
        "api_secret": ctx.config.api_secret.clone(),
        "api_timestamp_tolerance": ctx.config.api_timestamp_tolerance,
        "admin_username": ctx.config.admin_username.clone(),
        "admin_password": ctx.config.admin_password.clone(),
        "listen_addr": ctx.config.listen_addr.clone(),
        "jwt_secret": ctx.config.jwt_secret.clone(),
        "email_api_primary": ctx.config.email_api_primary.clone(),
        "email_api_backup": ctx.config.email_api_backup.clone(),
        "email_sender": ctx.config.email_sender.clone(),
        "email_password": ctx.config.email_password.clone(),
        "captcha_secret": ctx.config.captcha_secret.clone(),
        "turnstile_secret": ctx.config.turnstile_secret.clone(),
        "hcaptcha_secret": ctx.config.hcaptcha_secret.clone(),
        "static_dir": "../admin-web/dist",
        "local_debug_no_db": ctx.config.local_debug_no_db,
        "public_base_url": ctx.config.public_base_url.clone(),
    })
}

fn read_config_value(ctx: &AdminCtx) -> Value {
    let defaults = default_config(ctx);
    let Ok(content) = std::fs::read_to_string(config_path()) else {
        return defaults;
    };
    let Ok(Value::Object(saved)) = serde_json::from_str::<Value>(&content) else {
        return defaults;
    };
    let mut merged = defaults.as_object().cloned().unwrap_or_default();
    for (key, value) in saved {
        merged.insert(key, value);
    }
    Value::Object(merged)
}

fn has_non_empty(map: &Map<String, Value>, key: &str) -> bool {
    map.get(key)
        .and_then(|v| v.as_str())
        .map(|s| !s.is_empty())
        .unwrap_or(false)
}

fn public_config(config: Value) -> Value {
    let Some(src) = config.as_object() else {
        return json!({});
    };
    // 白名单输出：绝不把 config.json 里的 qq_app_key / fallback.signer.token / thunder_client_secret
    // 或其他未知键原样合并回显（V-01：qq_app_key 正是通过此合并旁路泄露）
    let safe_keys = [
        "db_host",
        "db_port",
        "db_name",
        "db_user",
        "db_charset",
        "api_timestamp_tolerance",
        "admin_username",
        "listen_addr",
        "email_api_primary",
        "email_api_backup",
        "email_sender",
        "static_dir",
        "local_debug_no_db",
        "public_base_url",
    ];
    let mut out = Map::new();
    for key in safe_keys {
        if let Some(v) = src.get(key) {
            out.insert(key.to_string(), v.clone());
        }
    }
    let sensitive_keys = [
        "db_pass",
        "api_secret",
        "admin_password",
        "jwt_secret",
        "email_password",
        "captcha_secret",
        "turnstile_secret",
        "hcaptcha_secret",
        "api_secret_previous",
    ];
    for key in sensitive_keys {
        let has_key = has_non_empty(src, key);
        out.insert(key.to_string(), Value::String(String::new()));
        out.insert(format!("has_{}", key), Value::Bool(has_key));
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_config_never_leaks_extra_secret_keys_from_config_json() {
        let raw = json!({
            "db_host": "127.0.0.1",
            "db_port": 3306,
            "jwt_secret": "real-jwt-secret",
            "api_secret": "real-api-secret",
            "api_secret_previous": "old-api-secret",
            "qq_app_key": "DUMMY_QQ_KEY_TEST_999",
            "thunder_client_secret": "thunder-secret",
            "fallback": { "signer": { "token": "fallback-token" } }
        });
        let out = public_config(raw);
        assert_eq!(out["jwt_secret"], "");
        assert_eq!(out["has_jwt_secret"], true);
        assert_eq!(out["api_secret"], "");
        assert_eq!(out["api_secret_previous"], "");
        assert_eq!(out["has_api_secret_previous"], true);
        assert_eq!(out["db_host"], "127.0.0.1");
        assert!(out.get("qq_app_key").is_none());
        assert!(out.get("thunder_client_secret").is_none());
        assert!(out.get("fallback").is_none());
        let text = serde_json::to_string(&out).unwrap();
        for leaked in ["DUMMY_QQ_KEY_TEST_999", "real-jwt-secret", "old-api-secret", "fallback-token", "thunder-secret"] {
            assert!(!text.contains(leaked), "配置回显泄露了敏感值: {leaked}");
        }
    }
}

fn set_string(map: &mut Map<String, Value>, data: &Value, key: &str) {
    if data.get(key).is_some() {
        map.insert(key.to_string(), Value::String(str_of(data, key).trim().to_string()));
    }
}

fn set_secret(map: &mut Map<String, Value>, data: &Value, key: &str) {
    if data.get(key).is_none() {
        return;
    }
    let value = str_of(data, key).trim().to_string();
    if !value.is_empty() {
        map.insert(key.to_string(), Value::String(value));
    }
}

fn set_i64(map: &mut Map<String, Value>, data: &Value, key: &str, min: i64, max: i64) -> Result<(), String> {
    if data.get(key).is_none() {
        return Ok(());
    }
    let value = int_of(data, key);
    if value < min || value > max {
        return Err(format!("{} 超出允许范围", key));
    }
    map.insert(key.to_string(), Value::Number(Number::from(value)));
    Ok(())
}

fn write_config(config: &Value) -> std::io::Result<()> {
    let path = config_path();
    let json = serde_json::to_string_pretty(config).unwrap_or_else(|_| "{}".to_string());
    std::fs::write(&path, json)
}

fn merge_config_from_body(body: &str, ctx: &AdminCtx) -> Result<Value, String> {
    let data = parse_body(body);
    let mut config = read_config_value(ctx);
    let Some(map) = config.as_object_mut() else {
        return Err("配置文件格式异常".to_string());
    };

    let string_keys = [
        "db_host",
        "db_name",
        "db_user",
        "db_charset",
        "listen_addr",
        "admin_username",
        "email_api_primary",
        "email_api_backup",
        "email_sender",
        "static_dir",
        "public_base_url",
    ];
    for key in string_keys {
        set_string(map, &data, key);
    }

    let secret_keys = [
        "db_pass",
        "api_secret",
        "admin_password",
        "jwt_secret",
        "email_password",
        "captcha_secret",
        "turnstile_secret",
        "hcaptcha_secret",
    ];
    for key in secret_keys {
        set_secret(map, &data, key);
    }
    // 旧 API 密钥过渡槽位支持显式传空字符串清除（写入 null -> Option None），轮换后一键关闭旧钥
    if let Some(v) = data.get("api_secret_previous") {
        let prev = v.as_str().unwrap_or("").trim().to_string();
        map.insert(
            "api_secret_previous".to_string(),
            if prev.is_empty() { Value::Null } else { Value::String(prev) },
        );
    }

    set_i64(map, &data, "db_port", 1, 65535)?;
    set_i64(map, &data, "api_timestamp_tolerance", 1, 86400)?;
    if data.get("local_debug_no_db").is_some() {
        map.insert("local_debug_no_db".to_string(), Value::Bool(bool_of(&data, "local_debug_no_db")));
    }

    let db_host = map.get("db_host").and_then(|v| v.as_str()).unwrap_or("").trim();
    let db_name = map.get("db_name").and_then(|v| v.as_str()).unwrap_or("").trim();
    let db_user = map.get("db_user").and_then(|v| v.as_str()).unwrap_or("").trim();
    let db_charset = map.get("db_charset").and_then(|v| v.as_str()).unwrap_or("").trim();
    let listen_addr = map.get("listen_addr").and_then(|v| v.as_str()).unwrap_or("").trim();
    if db_host.is_empty() || db_name.is_empty() || db_user.is_empty() || db_charset.is_empty() || listen_addr.is_empty() {
        return Err("数据库主机、数据库名、用户名、字符集和监听地址不能为空".to_string());
    }
    Ok(config)
}

pub async fn get(_body: &str, ctx: &AdminCtx, _pool: &MySqlPool) -> Response {
    if ctx.role != "super_admin" {
        return err(403, "仅超级管理员可查看服务端配置文件");
    }
    ok("ok", public_config(read_config_value(ctx)))
}

pub async fn get_no_db(_body: &str, ctx: &AdminCtx) -> Response {
    if ctx.role != "super_admin" {
        return err(403, "仅超级管理员可查看服务端配置文件");
    }
    ok("ok", public_config(read_config_value(ctx)))
}

pub async fn save(body: &str, ctx: &AdminCtx, pool: &MySqlPool) -> Response {
    if ctx.role != "super_admin" {
        return err(403, "仅超级管理员可修改服务端配置文件");
    }
    let config = match merge_config_from_body(body, ctx) {
        Ok(v) => v,
        Err(msg) => return err(400, &msg),
    };

    if write_config(&config).is_err() {
        return err(500, "写入 config.json 失败，请检查服务端目录权限");
    }

    log_operation(pool, ctx, "保存配置文件", "config.json", "更新服务端基础配置，需重启服务端后完全生效").await;
    ok("保存成功，重启服务端后生效", public_config(config))
}

pub async fn save_no_db(body: &str, ctx: &AdminCtx) -> Response {
    if ctx.role != "super_admin" {
        return err(403, "仅超级管理员可修改服务端配置文件");
    }
    let config = match merge_config_from_body(body, ctx) {
        Ok(v) => v,
        Err(msg) => return err(400, &msg),
    };
    if write_config(&config).is_err() {
        return err(500, "写入 config.json 失败，请检查服务端目录权限");
    }
    ok("保存成功，重启服务端后生效", public_config(config))
}
