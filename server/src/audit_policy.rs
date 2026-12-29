use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::MySqlPool;
use std::time::Duration;

const SETTING_KEY: &str = "audit_external_config";
const BANNED_WORDS_KEY: &str = "banned_words_config";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BannedWordsConfig {
    pub enabled: bool,
    pub words: Vec<String>,
}

impl Default for BannedWordsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            words: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditExternalConfig {
    pub enabled: bool,
    pub provider: String,
    pub endpoint: String,
    pub api_key: String,
    pub nickname_enabled: bool,
    pub avatar_enabled: bool,
    pub wallpaper_enabled: bool,
    pub timeout_ms: u64,
    pub fail_to_manual: bool,
}

impl Default for AuditExternalConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "generic".to_string(),
            endpoint: String::new(),
            api_key: String::new(),
            nickname_enabled: true,
            avatar_enabled: true,
            wallpaper_enabled: true,
            timeout_ms: 5000,
            fail_to_manual: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditDecision {
    Pass,
    Reject,
    Manual,
}

#[derive(Debug, Clone)]
pub struct AuditResult {
    pub decision: AuditDecision,
    pub reason: String,
    pub provider: String,
}

impl AuditResult {
    fn manual(reason: impl Into<String>) -> Self {
        Self {
            decision: AuditDecision::Manual,
            reason: reason.into(),
            provider: "manual".to_string(),
        }
    }

    fn pass(reason: impl Into<String>, provider: impl Into<String>) -> Self {
        Self {
            decision: AuditDecision::Pass,
            reason: reason.into(),
            provider: provider.into(),
        }
    }

    fn reject(reason: impl Into<String>, provider: impl Into<String>) -> Self {
        Self {
            decision: AuditDecision::Reject,
            reason: reason.into(),
            provider: provider.into(),
        }
    }
}

pub async fn ensure_audit_setting(pool: &MySqlPool) {
    let value = serde_json::to_string(&AuditExternalConfig::default()).unwrap_or_else(|_| "{}".to_string());
    let _ = sqlx::query(
        "INSERT IGNORE INTO server_settings (setting_key, setting_value, description) VALUES (?, ?, ?)",
    )
    .bind(SETTING_KEY)
    .bind(value)
    .bind("外部内容审核配置：支持昵称、头像、壁纸先机审，无法判断再人工审核")
    .execute(pool)
    .await;
}

pub async fn load_config(pool: &MySqlPool) -> AuditExternalConfig {
    ensure_audit_setting(pool).await;
    let raw = sqlx::query_scalar::<_, Option<String>>(
        "SELECT setting_value FROM server_settings WHERE setting_key = ? LIMIT 1",
    )
    .bind(SETTING_KEY)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .flatten();

    raw.and_then(|s| serde_json::from_str::<AuditExternalConfig>(&s).ok())
        .unwrap_or_default()
}

pub async fn save_config(pool: &MySqlPool, cfg: &AuditExternalConfig) -> Result<(), sqlx::Error> {
    ensure_audit_setting(pool).await;
    let value = serde_json::to_string(cfg).unwrap_or_else(|_| "{}".to_string());
    sqlx::query(
        "UPDATE server_settings SET setting_value = ? WHERE setting_key = ?",
    )
    .bind(value)
    .bind(SETTING_KEY)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn ensure_banned_words_setting(pool: &MySqlPool) {
    let value = serde_json::to_string(&BannedWordsConfig::default()).unwrap_or_else(|_| "{}".to_string());
    let _ = sqlx::query(
        "INSERT IGNORE INTO server_settings (setting_key, setting_value, description) VALUES (?, ?, ?)",
    )
    .bind(BANNED_WORDS_KEY)
    .bind(value)
    .bind("内置违禁词库配置：命中违禁词的文本直接拒绝")
    .execute(pool)
    .await;
}

pub async fn load_banned_words(pool: &MySqlPool) -> BannedWordsConfig {
    ensure_banned_words_setting(pool).await;
    let raw = sqlx::query_scalar::<_, Option<String>>(
        "SELECT setting_value FROM server_settings WHERE setting_key = ? LIMIT 1",
    )
    .bind(BANNED_WORDS_KEY)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .flatten();

    raw.and_then(|s| serde_json::from_str::<BannedWordsConfig>(&s).ok())
        .unwrap_or_default()
}

pub async fn save_banned_words(pool: &MySqlPool, cfg: &BannedWordsConfig) -> Result<(), sqlx::Error> {
    ensure_banned_words_setting(pool).await;
    let value = serde_json::to_string(cfg).unwrap_or_else(|_| "{}".to_string());
    sqlx::query(
        "UPDATE server_settings SET setting_value = ? WHERE setting_key = ?",
    )
    .bind(value)
    .bind(BANNED_WORDS_KEY)
    .execute(pool)
    .await?;
    Ok(())
}

fn check_banned_words(cfg: &BannedWordsConfig, text: &str) -> Option<AuditResult> {
    if !cfg.enabled {
        return None;
    }
    for w in &cfg.words {
        let word = w.trim();
        if word.is_empty() {
            continue;
        }
        if text.contains(word) {
            return Some(AuditResult::reject(format!("内容包含违禁词「{}」", word), "banned_words"));
        }
    }
    None
}

fn module_enabled(cfg: &AuditExternalConfig, scene: &str) -> bool {
    match scene {
        "nickname" => cfg.nickname_enabled,
        "avatar" => cfg.avatar_enabled,
        "wallpaper" => cfg.wallpaper_enabled,
        _ => false,
    }
}

// 机审地址仅允许指向公网 http(s) 服务，防止借审核请求探测内网（SSRF）。
// 解析一次并返回校验通过的 (host, 目标端口 SocketAddr 列表)：后续请求用这组
// 解析结果构造固定 DNS 的 reqwest 客户端，消除「校验时解析公网、请求时二次
// 解析到内网」的 TOCTOU / DNS rebinding 窗口。
pub async fn resolve_validated_addrs(
    url: &str,
) -> Result<(String, Vec<std::net::SocketAddr>), String> {
    let parsed = reqwest::Url::parse(url).map_err(|_| "地址格式无效".to_string())?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err("仅支持 http/https 地址".to_string());
    }
    let raw_host = parsed
        .host_str()
        .ok_or_else(|| "主机名为空".to_string())?;
    let host = raw_host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_lowercase();
    if host.is_empty() {
        return Err("主机名为空".to_string());
    }
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return Err("不允许指向内网主机名".to_string());
    }
    let port = parsed
        .port_or_known_default()
        .unwrap_or(if scheme == "https" { 443 } else { 80 });
    let addrs: Vec<std::net::IpAddr> = match host.parse::<std::net::IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => match tokio::net::lookup_host((host.as_str(), port)).await {
            Ok(iter) => iter.map(|s| s.ip()).collect(),
            Err(_) => return Err("主机解析失败".to_string()),
        },
    };
    if addrs.is_empty() {
        return Err("主机解析失败".to_string());
    }
    let mut sock_addrs: Vec<std::net::SocketAddr> = Vec::with_capacity(addrs.len());
    for ip in addrs {
        if is_private_ip(ip) {
            return Err("不允许指向内网地址".to_string());
        }
        sock_addrs.push(std::net::SocketAddr::new(ip, port));
    }
    Ok((host, sock_addrs))
}

/// 兼容旧调用：仅校验地址是否为公网 http(s)。
pub async fn validate_external_endpoint(url: &str) -> Result<(), String> {
    resolve_validated_addrs(url).await.map(|_| ())
}

/// 构造防 SSRF 的外呼客户端：
/// 1) 禁用自动重定向（防 302 跳到元数据地址/内网）；
/// 2) 将校验时解析出的公网 IP 固定给本次客户端（防 DNS rebinding / TOCTOU）。
pub async fn build_ssrf_safe_client(
    url: &str,
    timeout: std::time::Duration,
) -> Result<reqwest::Client, String> {
    let (host, addrs) = resolve_validated_addrs(url).await?;
    let mut builder = reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none());
    // 域名才需要固定解析结果；IP 字面量不经过 DNS，且已在上方完成公网校验
    if host.parse::<std::net::IpAddr>().is_err() && !addrs.is_empty() {
        builder = builder.resolve_to_addrs(&host, &addrs);
    }
    builder.build().map_err(|e| format!("客户端创建失败: {}", e))
}

fn is_private_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.octets()[0] == 0
                // CGNAT 100.64.0.0/10（覆盖阿里云 ECS 元数据 100.100.100.200）
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xC0) == 64)
        }
        std::net::IpAddr::V6(v6) => {
            // IPv4-mapped IPv6（::ffff:127.0.0.1、::ffff:169.254.169.254 等）与
            // 已废弃的 IPv4-compatible（::a.b.c.d）统一归一化为 IPv4 再判定
            if let Some(v4) = v6.to_ipv4() {
                return is_private_ip(std::net::IpAddr::V4(v4));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

async fn call_external(cfg: &AuditExternalConfig, payload: Value) -> AuditResult {
    if cfg.endpoint.trim().is_empty() {
        return AuditResult::manual("外部审核地址为空");
    }
    let timeout = Duration::from_millis(cfg.timeout_ms.clamp(1000, 30000));
    let client = match build_ssrf_safe_client(cfg.endpoint.trim(), timeout).await {
        Ok(c) => c,
        Err(e) => return AuditResult::manual(format!("外部审核地址不可用: {}", e)),
    };

    let mut req = client
        .post(cfg.endpoint.trim())
        .header("Content-Type", "application/json")
        .header("X-Audit-Provider", cfg.provider.trim())
        .json(&payload);

    if !cfg.api_key.trim().is_empty() {
        req = req.bearer_auth(cfg.api_key.trim());
    }

    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => return AuditResult::manual(format!("外部审核请求失败: {}", e)),
    };
    if !resp.status().is_success() {
        return AuditResult::manual(format!("外部审核 HTTP {}", resp.status()));
    }

    let body: Value = match resp.json().await {
        Ok(v) => v,
        Err(e) => return AuditResult::manual(format!("外部审核响应解析失败: {}", e)),
    };

    let decision = body
        .get("decision")
        .or_else(|| body.get("suggestion"))
        .or_else(|| body.get("result"))
        .and_then(|v| v.as_str())
        .unwrap_or("review")
        .to_ascii_lowercase();
    let reason = body
        .get("reason")
        .or_else(|| body.get("message"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let provider = body
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or(cfg.provider.as_str())
        .to_string();

    match decision.as_str() {
        "pass" | "approve" | "approved" | "normal" | "ok" => AuditResult::pass(reason, provider),
        "reject" | "rejected" | "block" | "blocked" | "deny" => AuditResult::reject(reason, provider),
        _ => AuditResult::manual(if reason.is_empty() { "外部审核建议人工复核".to_string() } else { reason }),
    }
}

pub async fn audit_text(pool: &MySqlPool, scene: &str, text: &str, meta: Value) -> AuditResult {
    let bw = load_banned_words(pool).await;
    if let Some(r) = check_banned_words(&bw, text) {
        return r;
    }
    let cfg = load_config(pool).await;
    if !cfg.enabled || !module_enabled(&cfg, scene) {
        return AuditResult::manual("外部审核未启用");
    }
    call_external(&cfg, json!({
        "scene": scene,
        "content_type": "text",
        "text": text,
        "meta": meta,
    }))
    .await
}

pub async fn audit_image(pool: &MySqlPool, scene: &str, image_data: &str, meta: Value) -> AuditResult {
    let cfg = load_config(pool).await;
    if !cfg.enabled || !module_enabled(&cfg, scene) {
        return AuditResult::manual("外部审核未启用");
    }
    call_external(&cfg, json!({
        "scene": scene,
        "content_type": "image",
        "image": image_data,
        "meta": meta,
    }))
    .await
}

#[cfg(test)]
mod ssrf_guard_tests {
    use super::*;

    #[test]
    fn private_ip_blocks_ipv4_mapped_ipv6_and_metadata() {
        for raw in [
            "127.0.0.1",
            "169.254.169.254",
            "100.100.100.200",
            "10.0.0.1",
            "192.168.1.1",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:100.100.100.200",
            "::127.0.0.1",
            "fc00::1",
            "fe80::1",
            "0.0.0.0",
            "::",
        ] {
            let ip: std::net::IpAddr = raw.parse().unwrap();
            assert!(is_private_ip(ip), "应拦截内网/元数据地址 {raw}");
        }
        for raw in ["8.8.8.8", "1.1.1.1", "2001:4860:4860::8888", "2606:4700:4700::1111"] {
            let ip: std::net::IpAddr = raw.parse().unwrap();
            assert!(!is_private_ip(ip), "不应误伤公网地址 {raw}");
        }
    }

    #[tokio::test]
    async fn ssrf_guard_rejects_ipv4_mapped_loopback_and_metadata_literals() {
        for url in [
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:169.254.169.254]/latest/meta-data/",
            "http://[::ffff:100.100.100.200]/latest/meta-data/",
            "http://127.0.0.1:8081/admin/api",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.100.100.200/latest/meta-data/",
            "http://localhost/",
            "file:///etc/passwd",
        ] {
            assert!(
                build_ssrf_safe_client(url, Duration::from_secs(3)).await.is_err(),
                "应拒绝 {url}"
            );
        }
    }

    #[tokio::test]
    async fn ssrf_safe_client_builds_for_public_literal_ip() {
        assert!(build_ssrf_safe_client("https://1.1.1.1/", Duration::from_secs(3)).await.is_ok());
        // IPv6 字面量（带括号）应正常解析并放行公网地址
        assert!(build_ssrf_safe_client("https://[2606:4700:4700::1111]/", Duration::from_secs(3)).await.is_ok());
        // IPv4-mapped IPv6 字面量应被归一化为内网并拒绝（而不是解析失败）
        let err = build_ssrf_safe_client("http://[::ffff:169.254.169.254]/", Duration::from_secs(3))
            .await
            .err()
            .unwrap_or_default();
        assert!(err.contains("不允许指向内网地址"), "实际错误: {err}");
    }
}
