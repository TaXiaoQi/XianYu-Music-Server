use anyhow::Result;
use sha2::{Digest, Sha256};
use serde::Deserialize;
use std::env;
use std::fs;

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub db_host: String,
    pub db_port: u16,
    pub db_name: String,
    pub db_user: String,
    pub db_pass: String,
    pub db_charset: String,
    pub api_secret: String,
    pub api_timestamp_tolerance: i64,
    // 允许接入的客户端构建渠道（逗号分隔或 JSON 数组）：
    // - official：官方打包客户端（CI 注入 XY_BUILD_CHANNEL=official）
    // - community：社区自编译客户端（源码默认构建）
    // - legacy：未携带 X-XY-Channel 头的旧客户端
    // 源码默认全部允许，保证自部署开箱即用；官方部署建议逐步收紧为 ["official"]。
    #[serde(default = "default_allowed_client_channels")]
    pub allowed_client_channels: Vec<String>,
    // 过渡期旧密钥（轮换后仍接受其签名/密文，待客户端全量更新后删除该配置）。
    // 历史轮换：旧默认密钥因客户端源码泄露（渗透报告 V-01）转入此槽位（明文已清理）。
    #[serde(default)]
    pub api_secret_previous: Option<String>,
    /// 旧 API 密钥过渡截止时间（unix 秒）。配置 api_secret_previous 而未显式指定时，
    /// 启动默认给 24 小时过渡窗口（最长封顶 7 天）；到期后旧密钥自动失效，无需重启。
    #[serde(default)]
    pub api_secret_previous_expires_at: Option<i64>,
    pub admin_username: String,
    pub admin_password: String,
    pub listen_addr: String,
    pub jwt_secret: String,
    pub email_api_primary: String,
    pub email_api_backup: String,
    pub email_sender: String,
    pub email_password: String,
    #[serde(default)]
    pub captcha_secret: String,
    #[serde(default)]
    pub turnstile_secret: String,
    #[serde(default)]
    pub hcaptcha_secret: String,
    // V-05 加固：PoW 工作量证明。email_* 流程始终强制（从未随客户端发布，无兼容
    // 影响）；username 流程（register/user_login/send_verify_code/reset_password）
    // 在本开关开启后才强制——旧版客户端不带 PoW 会被拒，待新版全量后再置 true。
    #[serde(default)]
    pub pow_required: bool,
    // PoW 难度（sha256 前导零 bit 数）：20 ≈ 平均 2^20 次哈希，移动端约 0.1-0.5s，
    // 服务端验证毫秒级。合法范围 12-28，越界自动收敛。
    #[serde(default = "default_pow_difficulty")]
    pub pow_difficulty: u32,
    #[serde(default)]
    pub local_debug_no_db: bool,
    #[serde(default = "default_static_dir")]
    pub static_dir: String,
    #[serde(default)]
    pub public_base_url: String,
    #[serde(default)]
    pub share_base_url: String,
    // 后台管理页外部基地址：审核通知邮件 / webhook 的「前往审核」跳转用。
    // 为空时回退 https://back.xianyumusic.cn
    #[serde(default)]
    pub admin_base_url: String,
    // 鸿蒙 QQ 开放平台分享签名密钥（QQ 互联 AppKey，严禁进客户端）。
    // 为空时 qq_share_sign 接口返回错误，即关闭鸿蒙端 QQ 分享签名能力。
    #[serde(default)]
    pub qq_app_key: String,
    // 迅雷云盘网页版 client_secret（仅服务端持有；为空 = 关闭 Watch 端迅雷账密登录中转）
    #[serde(default)]
    pub thunder_client_secret: String,
    #[serde(default = "default_true")]
    pub require_user_token: bool,
    // 仅当服务端处于受信反向代理（nginx）之后时才置 true：直连部署下
    // X-Forwarded-For / X-Real-IP 可被客户端任意伪造，会绕过限流与登录锁定
    #[serde(default = "default_true")]
    pub trust_proxy: bool,
    // 允许跨域访问 API 的来源（逗号分隔，含协议）。默认空 = 不下发 CORS 头：
    // 已知消费端（客户端原生 HTTP、admin-web 生产/开发代理、官网静态页）均为同源
    #[serde(default)]
    pub cors_origins: Vec<String>,
    // 兜底/内测签名档位：默认关闭 = A 档本机密钥（FALLBACK_SIGN_PRIVATE_KEY 或
    // api/fallback_sign_key.txt，无 keyId）；开启 = B 档托管（同二进制 --signer
    // 子进程持有私钥，主服务仅经 localhost 回环调用签发，自身不落私钥）。
    #[serde(default)]
    pub fallback: FallbackSection,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct FallbackSection {
    pub signer: SignerSection,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct SignerSection {
    pub enabled: bool,
    /// 签发服务地址（仅回环地址，如 http://127.0.0.1:8791）
    pub url: String,
    /// 与 --signer 进程一致的共享令牌（env FALLBACK_SIGNER_TOKEN 优先）
    pub token: String,
}

impl SignerSection {
    pub fn effective_url(&self) -> String {
        let url = std::env::var("FALLBACK_SIGNER_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.url.trim().to_string());
        if url.is_empty() {
            "http://127.0.0.1:8791".to_string()
        } else {
            url
        }
    }

    pub fn effective_token(&self) -> String {
        std::env::var("FALLBACK_SIGNER_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.token.trim().to_string())
    }
}

fn default_static_dir() -> String {
    "../admin-web/dist".into()
}

fn default_true() -> bool {
    true
}

fn default_pow_difficulty() -> u32 {
    20
}

pub(crate) fn default_allowed_client_channels() -> Vec<String> {
    vec![
        CLIENT_CHANNEL_OFFICIAL.to_string(),
        CLIENT_CHANNEL_COMMUNITY.to_string(),
        CLIENT_CHANNEL_LEGACY.to_string(),
    ]
}

pub const CLIENT_CHANNEL_OFFICIAL: &str = "official";
pub const CLIENT_CHANNEL_COMMUNITY: &str = "community";
pub const CLIENT_CHANNEL_LEGACY: &str = "legacy";

/// 规范化客户端上报的渠道：缺失/空白视为 legacy，其余转小写。
pub fn normalize_client_channel(raw: Option<&str>) -> String {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(value) => value.to_ascii_lowercase(),
        None => CLIENT_CHANNEL_LEGACY.to_string(),
    }
}

/// 解析逗号分隔的渠道列表（去空白、转小写、丢弃空项）。
pub fn parse_client_channels(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn channel_is_allowed(channels: &[String], channel: &str) -> bool {
    channels
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(channel))
}

const KNOWN_DEFAULT_SECRET_SHA256: &str = "2db12c24bec67671dc7db28762ffdb9aaf6a3b542076e70cd18482b28b082413";

/// 校验配置值是否为已知泄露的旧默认密钥（只存 SHA-256 摘要，源码不再保留明文）。
fn known_default_secret_matches(value: &str) -> bool {
    hex::encode(Sha256::digest(value.as_bytes())) == KNOWN_DEFAULT_SECRET_SHA256
}
const DEFAULT_PREVIOUS_SECRET_TTL_SECS: i64 = 24 * 60 * 60;
const MAX_PREVIOUS_SECRET_TTL_SECS: i64 = 7 * 24 * 60 * 60;

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn previous_secret_active(prev: Option<&str>, exp: Option<i64>, now: i64) -> bool {
    prev.map(|p| !p.trim().is_empty()).unwrap_or(false) && exp.map(|e| now < e).unwrap_or(true)
}

fn normalize_previous_secret_window(cfg: &mut Config) {
    if cfg.api_secret_previous.as_deref().map(str::trim).filter(|s| !s.is_empty()).is_none() {
        cfg.api_secret_previous = None;
        cfg.api_secret_previous_expires_at = None;
        return;
    }
    let now = unix_now();
    let hard_cap = now + MAX_PREVIOUS_SECRET_TTL_SECS;
    let exp = cfg
        .api_secret_previous_expires_at
        .unwrap_or(now + DEFAULT_PREVIOUS_SECRET_TTL_SECS)
        .min(hard_cap);
    cfg.api_secret_previous_expires_at = Some(exp);
}

impl Config {
    pub fn load() -> Result<Config> {
        let mut cfg = if let Ok(content) = fs::read_to_string("config.json") {
            serde_json::from_str::<Config>(&content)?
        } else {
            Config::from_env()
        };
        cfg.listen_addr = env::var("LISTEN_ADDR").unwrap_or(cfg.listen_addr);
        // 敏感密钥允许环境变量覆盖 config.json（与 CAPTCHA_SECRET 等保持一致），
        // 便于生产通过 Secret Manager / systemd EnvironmentFile 注入而不改磁盘配置文件。
        if let Ok(v) = env::var("API_SECRET") {
            if !v.trim().is_empty() { cfg.api_secret = v; }
        }
        if let Ok(v) = env::var("JWT_SECRET") {
            if !v.trim().is_empty() { cfg.jwt_secret = v; }
        }
        if let Ok(v) = env::var("ADMIN_PASSWORD") {
            if !v.trim().is_empty() { cfg.admin_password = v; }
        }
        cfg.api_secret_previous = match env::var("API_SECRET_PREVIOUS") {
            Ok(v) => {
                let v = v.trim().to_string();
                if v.is_empty() { None } else { Some(v) }
            }
            Err(_) => cfg.api_secret_previous.clone(),
        };
        if let Ok(v) = env::var("API_SECRET_PREVIOUS_EXPIRES_AT") {
            cfg.api_secret_previous_expires_at = v.trim().parse::<i64>().ok().filter(|ts| *ts > 0);
        }
        normalize_previous_secret_window(&mut cfg);
        cfg.captcha_secret = env::var("CAPTCHA_SECRET").unwrap_or(cfg.captcha_secret);
        cfg.turnstile_secret = env::var("TURNSTILE_SECRET").unwrap_or(cfg.turnstile_secret);
        cfg.hcaptcha_secret = env::var("HCAPTCHA_SECRET").unwrap_or(cfg.hcaptcha_secret);
        cfg.static_dir = env::var("STATIC_DIR").unwrap_or(cfg.static_dir);
        cfg.public_base_url = env::var("PUBLIC_BASE_URL").unwrap_or(cfg.public_base_url);
        cfg.share_base_url = env::var("SHARE_BASE_URL").unwrap_or(cfg.share_base_url);
        cfg.admin_base_url = env::var("ADMIN_BASE_URL").unwrap_or(cfg.admin_base_url);
        cfg.qq_app_key = env::var("QQ_APP_KEY").unwrap_or(cfg.qq_app_key);
        cfg.require_user_token = env::var("REQUIRE_USER_TOKEN")
            .ok()
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
            .unwrap_or(cfg.require_user_token);
        cfg.local_debug_no_db = env::var("LOCAL_DEBUG_NO_DB")
            .ok()
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
            .unwrap_or(cfg.local_debug_no_db);
        cfg.trust_proxy = env::var("TRUST_PROXY")
            .ok()
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
            .unwrap_or(cfg.trust_proxy);
        if let Ok(v) = env::var("CORS_ORIGINS") {
            cfg.cors_origins = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Ok(v) = env::var("ALLOWED_CLIENT_CHANNELS") {
            cfg.allowed_client_channels = parse_client_channels(&v);
        }
        cfg.allowed_client_channels = cfg
            .allowed_client_channels
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        Ok(cfg)
    }

    /// 当前配置是否允许该客户端渠道接入。
    pub fn allows_client_channel(&self, channel: &str) -> bool {
        channel_is_allowed(&self.allowed_client_channels, channel)
    }

    /// 返回当前仍在过渡期内的旧签名密钥；已到期或已清空时返回 None（V-05）。
    pub fn active_api_secret_previous(&self) -> Option<&str> {
        let prev = self.api_secret_previous.as_deref().map(str::trim).filter(|s| !s.is_empty())?;
        if previous_secret_active(Some(prev), self.api_secret_previous_expires_at, unix_now()) {
            Some(prev)
        } else {
            None
        }
    }

    pub fn validate_security(&self) -> Result<(), String> {
        if self.local_debug_no_db {
            return Ok(());
        }
        for (name, value) in [("jwt_secret", &self.jwt_secret), ("api_secret", &self.api_secret)] {
            if value.trim().is_empty() {
                return Err(format!("配置项 {name} 为空：请在 config.json 或环境变量（JWT_SECRET / API_SECRET）中设置强随机密钥"));
            }
            if known_default_secret_matches(value) {
                return Err(format!("配置项 {name} 仍为已公开的旧默认密钥（已随公开源码泄露，任何人可伪造请求签名/令牌）：必须更换为全新的强随机值（如 openssl rand -hex 32 生成）后重启"));
            }
            if value.len() < 32 {
                return Err(format!("配置项 {name} 长度不足 32 位：请使用强随机密钥（如 openssl rand -hex 32 生成）"));
            }
        }
        if self.jwt_secret == self.api_secret {
            return Err("jwt_secret 与 api_secret 不能相同：管理员令牌签名密钥与客户端 API 密钥必须各自独立，避免一处泄露全线失守".to_string());
        }
        if self.allowed_client_channels.is_empty() {
            return Err(
                "allowed_client_channels 不能为空：可选 official / community / legacy（逗号分隔）"
                    .to_string(),
            );
        }
        for channel in &self.allowed_client_channels {
            if !matches!(
                channel.as_str(),
                CLIENT_CHANNEL_OFFICIAL | CLIENT_CHANNEL_COMMUNITY | CLIENT_CHANNEL_LEGACY
            ) {
                return Err(format!(
                    "allowed_client_channels 含未知渠道「{channel}」：仅支持 official / community / legacy"
                ));
            }
        }
        if !self.allows_client_channel(CLIENT_CHANNEL_LEGACY) {
            tracing::info!(
                "客户端渠道策略：仅允许 {:?} 接入（缺失 X-XY-Channel 的旧客户端将被拒绝）",
                self.allowed_client_channels
            );
        }
        if self.api_secret_previous.is_some() {
            if self.api_secret_previous.as_deref().is_some_and(|p| p.trim().is_empty()) {
                return Err("api_secret_previous 为空字符串：要么删除该配置，要么填入过渡期旧密钥".to_string());
            }
            if self.api_secret_previous.as_deref() == Some(self.api_secret.as_str()) {
                return Err("api_secret_previous 与 api_secret 相同：过渡密钥必须与当前密钥不同".to_string());
            }
            if self.active_api_secret_previous().is_some() {
                let remaining_min = self
                    .api_secret_previous_expires_at
                    .map(|e| ((e - unix_now()).max(0)) / 60)
                    .unwrap_or(0);
                tracing::info!(
                    "api_secret 双钥过渡生效（剩余 {} 分钟自动到期）：客户端全量更新后请立即删除 api_secret_previous",
                    remaining_min
                );
            } else {
                tracing::info!("api_secret_previous 已过过渡期，旧密钥签名已停止接受，请清理该配置项");
            }
        }
        if self.admin_password.trim().is_empty()
            || (self.admin_username == "admin" && self.admin_password == "adminadmin")
        {
            return Err(
                "后台管理员密码为空或仍为默认弱口令 admin/adminadmin：请在 config.json 或环境变量 \
                 ADMIN_PASSWORD 中设置强随机密码后重启"
                    .to_string(),
            );
        }
        if self.fallback.signer.enabled {
            if self.fallback.signer.effective_token().is_empty() {
                return Err("fallback.signer.enabled 已开启但未配置共享令牌：请在 config.json 的 \
                    fallback.signer.token 或环境变量 FALLBACK_SIGNER_TOKEN 设置（与 --signer 进程一致，如 openssl rand -hex 32 生成）"
                    .to_string());
            }
            let url = self.fallback.signer.effective_url();
            let host = url
                .split("://")
                .nth(1)
                .and_then(|rest| rest.split(['/', ':']).next())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !host.is_empty() && host != "127.0.0.1" && host != "localhost" && host != "[::1]" {
                tracing::warn!(
                    "安全警告：fallback.signer.url 非回环地址（{host}）——签发服务仅应监听 \
                     localhost/Unix socket，经公网转发会把签发能力暴露给外部"
                );
            }
        }
        Ok(())
    }

    fn from_env() -> Config {
        let mut cfg = Config {
            db_host: env::var("DB_HOST").unwrap_or_else(|_| "127.0.0.1".into()),
            db_port: env::var("DB_PORT").ok().and_then(|s| s.parse().ok()).unwrap_or(3306),
            db_name: env::var("DB_NAME").unwrap_or_else(|_| "chexian".into()),
            db_user: env::var("DB_USER").unwrap_or_else(|_| "chexian".into()),
            db_pass: env::var("DB_PASS").unwrap_or_default(),
            db_charset: env::var("DB_CHARSET").unwrap_or_else(|_| "utf8mb4".into()),
            api_secret: env::var("API_SECRET").unwrap_or_default(),
            api_secret_previous: env::var("API_SECRET_PREVIOUS")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            api_secret_previous_expires_at: env::var("API_SECRET_PREVIOUS_EXPIRES_AT")
                .ok()
                .and_then(|s| s.trim().parse::<i64>().ok())
                .filter(|ts| *ts > 0),
            allowed_client_channels: env::var("ALLOWED_CLIENT_CHANNELS")
                .map(|v| parse_client_channels(&v))
                .unwrap_or_else(|_| default_allowed_client_channels()),
            api_timestamp_tolerance: env::var("API_TIMESTAMP_TOLERANCE").ok().and_then(|s| s.parse().ok()).unwrap_or(900),
            admin_username: env::var("ADMIN_USERNAME").unwrap_or_else(|_| "admin".into()),
            admin_base_url: env::var("ADMIN_BASE_URL").unwrap_or_default(),
            admin_password: env::var("ADMIN_PASSWORD").unwrap_or_default(),
            listen_addr: env::var("LISTEN_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into()),
            jwt_secret: env::var("JWT_SECRET").unwrap_or_default(),
            email_api_primary: env::var("EMAIL_API_PRIMARY").unwrap_or_default(),
            email_api_backup: env::var("EMAIL_API_BACKUP").unwrap_or_default(),
            email_sender: env::var("EMAIL_SENDER").unwrap_or_else(|_| "no-reply@example.com".into()),
            email_password: env::var("EMAIL_PASSWORD").unwrap_or_default(),
            captcha_secret: env::var("CAPTCHA_SECRET").unwrap_or_default(),
            turnstile_secret: env::var("TURNSTILE_SECRET").unwrap_or_default(),
            pow_required: env::var("POW_REQUIRED").ok().map(|s| s == "1" || s.eq_ignore_ascii_case("true")).unwrap_or(false),
            pow_difficulty: env::var("POW_DIFFICULTY").ok().and_then(|s| s.parse().ok()).unwrap_or_else(default_pow_difficulty),
            hcaptcha_secret: env::var("HCAPTCHA_SECRET").unwrap_or_default(),
            static_dir: env::var("STATIC_DIR").unwrap_or_else(|_| default_static_dir()),
            local_debug_no_db: env::var("LOCAL_DEBUG_NO_DB")
                .ok()
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
                .unwrap_or(false),
            public_base_url: env::var("PUBLIC_BASE_URL").unwrap_or_default(),
            share_base_url: env::var("SHARE_BASE_URL").unwrap_or_default(),
            qq_app_key: env::var("QQ_APP_KEY").unwrap_or_default(),
            thunder_client_secret: env::var("THUNDER_CLIENT_SECRET").unwrap_or_default(),
            require_user_token: env::var("REQUIRE_USER_TOKEN")
                .ok()
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
                .unwrap_or(true),
            trust_proxy: env::var("TRUST_PROXY")
                .ok()
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
                .unwrap_or(true),
            cors_origins: env::var("CORS_ORIGINS")
                .unwrap_or_default()
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            fallback: FallbackSection::default(),
        };
        normalize_previous_secret_window(&mut cfg);
        cfg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_missing_or_blank_channel_as_legacy() {
        assert_eq!(normalize_client_channel(None), CLIENT_CHANNEL_LEGACY);
        assert_eq!(normalize_client_channel(Some("")), CLIENT_CHANNEL_LEGACY);
        assert_eq!(normalize_client_channel(Some("  ")), CLIENT_CHANNEL_LEGACY);
        assert_eq!(normalize_client_channel(Some(" Official ")), CLIENT_CHANNEL_OFFICIAL);
        assert_eq!(normalize_client_channel(Some("community")), CLIENT_CHANNEL_COMMUNITY);
    }

    #[test]
    fn previous_secret_transition_expires_strictly() {
        assert!(previous_secret_active(Some("old"), Some(2000), 1000));
        assert!(!previous_secret_active(Some("old"), Some(1000), 1000));
        assert!(!previous_secret_active(Some("old"), Some(500), 1000));
        assert!(!previous_secret_active(Some("   "), None, 1000));
        assert!(!previous_secret_active(None, None, 1000));
    }

    #[test]
    fn parse_channel_list_trims_and_lowercases() {
        assert_eq!(
            parse_client_channels(" Official , community ,, "),
            vec![CLIENT_CHANNEL_OFFICIAL.to_string(), CLIENT_CHANNEL_COMMUNITY.to_string()]
        );
        assert!(parse_client_channels(" , ").is_empty());
    }

    #[test]
    fn security_validation_rejects_public_default_and_weak_admin() {
        let mut cfg = Config::from_env();
        cfg.local_debug_no_db = false;
        cfg.allowed_client_channels = default_allowed_client_channels();
        cfg.fallback.signer.enabled = false;
        cfg.api_secret = "a".repeat(64);
        cfg.jwt_secret = "b".repeat(64);
        cfg.admin_username = "admin".into();
        cfg.admin_password = "c".repeat(32);
        assert!(cfg.validate_security().is_ok(), "baseline config should pass");

        // 已知泄露旧默认密钥通过 SHA-256 黑名单拒绝；源码不再保留明文，
        // 此处改用短密钥场景验证同条校验链路的拒绝路径。
        cfg.api_secret = "a".repeat(16);
        assert!(cfg.validate_security().is_err(), "short api_secret must be rejected");
        cfg.api_secret = "a".repeat(64);
        cfg.jwt_secret = "b".repeat(16);
        assert!(cfg.validate_security().is_err(), "short jwt_secret must be rejected");
        cfg.jwt_secret = "b".repeat(64);

        cfg.admin_password = "adminadmin".into();
        assert!(cfg.validate_security().is_err(), "default admin password must be rejected");
    }

    #[test]
    fn channel_policy_matches_allowed_only() {
        let official_only = vec![CLIENT_CHANNEL_OFFICIAL.to_string()];
        assert!(channel_is_allowed(&official_only, "official"));
        assert!(!channel_is_allowed(&official_only, "community"));
        assert!(!channel_is_allowed(&official_only, "legacy"));

        let all = default_allowed_client_channels();
        assert!(channel_is_allowed(&all, "official"));
        assert!(channel_is_allowed(&all, "community"));
        assert!(channel_is_allowed(&all, "legacy"));
        assert!(!channel_is_allowed(&all, "unknown"));
    }
}
