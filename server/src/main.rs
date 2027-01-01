mod admin;
mod audit_policy;
mod config;
mod db;
mod debug;
mod feedback_media;
mod handlers;
mod image_compress;
mod platform_catalog;
mod rate_limit;
mod recommend;
mod response;
mod schema;
mod shared;
mod sign;
mod signer;
mod site_config_store;
mod storage;
mod sync_v3;
mod sync_v3_bridge;
mod watch_relay;

use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use config::Config;
use sqlx::MySqlPool;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tower_http::compression::CompressionLayer;
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;

// Linux 生产环境使用 jemalloc：服务端高频处理 5~16MB 级同步快照，
// glibc malloc 的堆碎片化会让 RSS 涨到数百 MB 后不再回落；
// jemalloc 的 background_thread 会把空闲脏页主动归还 OS。
#[cfg(target_os = "linux")]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

#[derive(Clone)]
pub struct AppState {
    pub pool: MySqlPool,
    pub config: Arc<Config>,
    pub db_ready: bool,
    pub rate_limiter: Arc<rate_limit::ApiRateLimiter>,
}

fn service_unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [("content-type", "application/json; charset=utf-8")],
        Body::from(r#"{"code":503,"msg":"数据库不可用，请稍后重试","data":null}"#),
    )
        .into_response()
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 子命令模式：--signer（兜底/内测签发服务）、--keygen（离线生成签名密钥）。
    // 两者均不连数据库、不依赖主服务配置；无子命令参数时行为与旧版完全一致。
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("--signer") => return signer::run_signer_service().await,
        Some("--keygen") => {
            let key_id = args
                .get(1)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && !s.starts_with("--"))
                .ok_or_else(|| {
                    anyhow::anyhow!("用法: server --keygen <keyId> [--out <目录>]（keyId 形如 2026b）")
                })?;
            let out = args
                .iter()
                .position(|a| a == "--out")
                .and_then(|i| args.get(i + 1))
                .map(|s| s.to_string());
            return signer::run_keygen(&key_id, out);
        }
        _ => {}
    }

    tracing_subscriber::fmt::init();
    let config = Arc::new(Config::load()?);
    config
        .validate_security()
        .map_err(|reason| anyhow::anyhow!("安全配置校验失败，拒绝启动：{reason}"))?;
    let pool = db::connect(&config).await?;
    let db_ready = if config.local_debug_no_db {
        false
    } else {
        match tokio::time::timeout(Duration::from_secs(3), sqlx::query("SELECT 1").execute(&pool)).await {
            Ok(Ok(_)) => true,
            Ok(Err(e)) => {
                tracing::warn!("database unavailable, fallback to local cache mode: {}", e);
                false
            }
            Err(_) => {
                tracing::warn!("database unavailable, fallback to local cache mode: connection timeout");
                false
            }
        }
    };
    let state = AppState {
        pool,
        config: config.clone(),
        db_ready,
        rate_limiter: Arc::new(rate_limit::ApiRateLimiter::default()),
    };

    // 默认不开放跨域：已知消费端均为同源（客户端走原生 HTTP 不受 CORS 约束）。
    // 如需跨域嵌入，在 config.json 的 cors_origins（或环境变量 CORS_ORIGINS）配置来源白名单
    let cors = {
        let origins: Vec<axum::http::HeaderValue> = config
            .cors_origins
            .iter()
            .filter_map(|o| axum::http::HeaderValue::from_str(o.trim()).ok())
            .collect();
        if origins.is_empty() {
            CorsLayer::new()
        } else {
            CorsLayer::new()
                .allow_origin(origins)
                .allow_methods([axum::http::Method::GET, axum::http::Method::POST])
                .allow_headers([
                    axum::http::header::CONTENT_TYPE,
                    axum::http::header::AUTHORIZATION,
                ])
        }
    };
    let pool = state.pool.clone();

    let _ = std::fs::create_dir_all("uploads/wallpapers");
    let _ = std::fs::create_dir_all("uploads/covers");
    let _ = std::fs::create_dir_all("uploads/avatars");
    let _ = std::fs::create_dir_all("uploads/themes");

    let app = Router::new()
        .route("/api", get(handle_api).post(handle_api))
        .route("/api/", get(handle_api).post(handle_api))
        // 结构化配置的原静态 URL：显式路由优先于静态回退，内容改由 site_configs 下发，
        // 客户端 URL 与行为不变
        .route("/api/about_config.json", get(serve_site_config))
        .route("/api/about_config_desktop.json", get(serve_site_config))
        .route("/api/about_config_mobile.json", get(serve_site_config))
        .route("/api/about_config_watch.json", get(serve_site_config))
        .route("/api/announcement.json", get(serve_site_config))
        .route("/api/version.json", get(serve_site_config))
        .route("/api/dl", get(handlers::netdisk::resolve_dl))
        .route("/s/:share_id", get(share_landing))
        .route("/s/:share_id/", get(share_landing))
        .route("/theme-editor", get(theme_editor_page))
        .route("/theme-editor/:filename", get(theme_editor_static))
        .route("/theme-editor/qrcode", get(theme_editor_qrcode))
        .route("/theme-editor/upload", post(theme_editor_upload))
        .route(
            "/.well-known/apple-app-site-association",
            get(serve_apple_app_site_association),
        )
        // 鸿蒙 AGC App Linking 域名校验文件（share.xianyumusic.cn 同源到达本服务）
        .route("/.well-known/applinking.json", get(serve_applinking))
        .route("/admin/api", get(handle_admin_api).post(handle_admin_api))
        .route("/admin/api/", get(handle_admin_api).post(handle_admin_api))
        // watch-relay 需要 DB pool 校验 hello 帧用户 token（V-08）
        .route("/watch-relay", get(watch_relay::watch_relay_handler))
        .route("/uploads/covers/:filename", get(serve_cover))
        .nest_service("/uploads", ServeDir::new("uploads"))
        .fallback(spa_fallback)
        // 响应 gzip：大 JSON（歌单快照/插件脚本/admin 数据）省 70%+ 带宽；
        // DefaultPredicate 自动跳过图片/视频等已压缩类型
        .layer(CompressionLayer::new())
        .layer(cors)
        .layer(axum::middleware::from_fn(security_headers_guard))
        .layer(axum::middleware::from_fn(svg_no_inline_guard))
        .with_state(state);

    let addr = config.listen_addr.clone();
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("listening on {}", addr);

    let cfg = config.clone();
    let pool2 = pool.clone();
    if !db_ready {
        tracing::warn!("database is not ready: use local cache mode and skip schema initialization");
    } else {
        tokio::spawn(async move {
            db::ping(&cfg, &pool2).await;
            schema::ensure_schema(&pool2).await;
            if std::env::var("FORCE_USER_TOKEN_RESET").ok().as_deref() == Some("1") {
                match sqlx::query("DELETE FROM user_tokens").execute(&pool2).await {
                    Ok(r) => tracing::warn!(
                        "FORCE_USER_TOKEN_RESET=1: 已强制注销全部用户登录令牌（清除 {} 行）。请轮换完密钥后移除该环境变量再重启，避免每次重启重复清空。",
                        r.rows_affected()
                    ),
                    Err(e) => tracing::error!("FORCE_USER_TOKEN_RESET 清理 user_tokens 失败: {e}"),
                }
            }
            handlers::sync::backfill_legacy_sync_files(&pool2).await;
    tokio::spawn(crate::sync_v3::maintenance_loop(pool2.clone()));
        });
        let auto_pool = pool.clone();
        tokio::spawn(async move {
            admin::db::auto_backup_loop(&auto_pool).await;
        });
        let retention_pool = pool.clone();
        tokio::spawn(async move {
            admin::db::migrate_backups_to_gzip();
            admin::db::log_retention_loop(&retention_pool).await;
        });
        let comm_pool = pool.clone();
        tokio::spawn(async move {
            admin::commtool::comm_server_loop(comm_pool).await;
        });
        let ws_pool = pool.clone();
        tokio::spawn(async move {
            admin::commtool::ws_client_loop(ws_pool).await;
        });
        let rec_pool = pool.clone();
        tokio::spawn(async move {
            recommend::service::maintenance_loop(rec_pool).await;
        });
        let rec_engine_pool = pool.clone();
        tokio::spawn(async move {
            recommend::service::precompute_loop(rec_engine_pool).await;
        });
    }

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

// 签名拦截入库去重：(action|ip) -> 最近入库时间（秒），避免 403 洪水逐条写库
static SIGN_REJECT_DEDUPE: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, i64>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

// 请求体上限按 action 分级：默认收紧到 16MB（主题 payload 8MB、反馈图、歌单同步均够用），
// 仅视频/主题等确实需要大载荷的 action 保留大上限；防止少量并发大请求打爆内存
fn user_body_limit(action: &str) -> usize {
    const BIG_MB: usize = 128 * 1024 * 1024;
    const DEFAULT_MB: usize = 16 * 1024 * 1024;
    match action {
        // 壁纸视频为 base64 data URL（约 4/3 膨胀），上限由后台 wallpaper_video_max_mb 配置
        "upload_wallpaper" | "upload_theme" => BIG_MB,
        // 反馈附件支持 GIF/视频：最多 6 个 16MB 视频，base64 后约 128MB
        "submit_feedback" => crate::feedback_media::MAX_FEEDBACK_BODY_BYTES,
        _ => DEFAULT_MB,
    }
}

fn admin_body_limit(action: &str) -> usize {
    const BIG_MB: usize = 384 * 1024 * 1024;
    const DEFAULT_MB: usize = 48 * 1024 * 1024;
    match action {
        // 壁纸视频 / 安装包（base64 内联，约 4/3 膨胀）/ 数据库导入（服务端允许 256MB SQL）走大请求体上限
        "add_wallpaper" | "upload_package" | "save_desktop_version" | "import_db" => BIG_MB,
        // 后台新建/完成反馈同样支持最多 6 个图片/GIF/MP4 附件
        "create_feedback" | "resolve_feedback" | "collaborator_complete" => {
            crate::feedback_media::MAX_FEEDBACK_BODY_BYTES
        }
        _ => DEFAULT_MB,
    }
}

async fn handle_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(params): Query<HashMap<String, String>>,
    req: Request<Body>,
) -> Response {
    if has_duplicate_action_param(req.uri().query()) {
        return (
            StatusCode::BAD_REQUEST,
            [(axum::http::header::CONTENT_TYPE, "application/json; charset=utf-8")],
            Body::from(r#"{"code":400,"msg":"参数 action 重复","data":null}"#),
        )
            .into_response();
    }
    let action = params.get("action").cloned().unwrap_or_default();
    if action.is_empty() {
        return (
            StatusCode::NOT_FOUND,
            [(axum::http::header::CONTENT_TYPE, "application/json; charset=utf-8")],
            Body::from(r#"{"code":404,"msg":"未知操作","data":null}"#),
        )
            .into_response();
    }

    let peer_ip = peer.ip().to_string();
    let body_bytes = match axum::body::to_bytes(req.into_body(), user_body_limit(&action)).await {
        Ok(b) => b.to_vec(),
        Err(_) => Vec::new(),
    };
    let raw_body = String::from_utf8_lossy(&body_bytes).into_owned();

    let ctx = response::ReqCtx::new((*state.config).clone(), &headers, Some(&peer_ip));

    // 客户端渠道闸门：官方服务器可配置只接受 official 构建，隔离社区自编译客户端。
    // 少数被官网 / TV 编辑器 / 后台页面直接调用的公共 action 不做渠道限制。
    const CHANNEL_EXEMPT_ACTIONS: [&str; 5] = [
        "share_download",
        "get_deploy_doc",
        "generate_tv_login_code",
        "poll_tv_login_status",
        "get_site_logo",
    ];
    if !CHANNEL_EXEMPT_ACTIONS.contains(&action.as_str()) {
        let client_channel = config::normalize_client_channel(
            headers.get("x-xy-channel").and_then(|v| v.to_str().ok()),
        );
        if !state.config.allows_client_channel(&client_channel) {
            tracing::warn!(
                "client channel rejected: action={} channel={} ip={}",
                action,
                client_channel,
                ctx.client_ip
            );
            return ctx.json(
                403,
                "客户端渠道不受支持：请使用官方客户端，或连接自部署服务器",
                Some(serde_json::json!({
                    "error": "client_channel_rejected",
                    "channel": client_channel,
                })),
            );
        }
    }

    // XYY-01 / XYY-04：install 与 check 不再免签名（且各自 handler 另有访问收敛），防匿名探测
    let no_sign: &[&str] = &[
        "upload_avatar",
        "deduct_master_quota", "get_master_quota_usage",
        "get_captcha", "verify_captcha", "email_send_code", "email_get_captcha_config", "email_get_turnstile_config", "email_register", "email_login", "email_reset_password", "email_get_profile",
        "open", "get_user_agreement", "get_site_logo", "share_download",
        // TV 扫码授权：网页编辑器等无签名能力的端复用（rate_limit 已有 auth/poll 专项配置）
        "generate_tv_login_code", "poll_tv_login_status",
        // 版本检查：公开元数据且旧客户端密钥失配时会收不到更新提示（死锁），必须免签
        "get_latest_version",
        // V-05 加固：PoW 挑战下发（挑战本身 128bit 随机 + IP 频控，免签以覆盖
        // 旧签名密钥客户端与网页端；业务动作侧强制校验）
        "get_pow_challenge",
    ];
    if !state.config.local_debug_no_db && !no_sign.contains(&action.as_str()) {
        let timestamp = headers
            .get("x-timestamp")
            .map(|v| v.to_str().unwrap_or("").to_string())
            .unwrap_or_default();
        let nonce = headers
            .get("x-nonce")
            .map(|v| v.to_str().unwrap_or("").to_string())
            .unwrap_or_default();
        let signature = headers
            .get("x-sign")
            .map(|v| v.to_str().unwrap_or("").to_string())
            .unwrap_or_default();
        let secret = &state.config.api_secret;
        let tolerance = state.config.api_timestamp_tolerance;
        // 双钥过渡（V-01）：防重放每请求只登记一次，再逐密钥纯签名比对。
        // 不可把重放检查放进逐密钥 verify——第一次（当前密钥）调用会登记 nonce，
        // 第二次（旧密钥）调用恒判重放，旧客户端将永远 403。
        let sign_ok = !timestamp.is_empty()
            && !nonce.is_empty()
            && !signature.is_empty()
            && !sign::nonce_replayed(&nonce, sign::now_ts(), tolerance)
            && (sign::verify_signature(&timestamp, &nonce, &signature, &raw_body, secret, tolerance)
                || state
                    .config
                    .active_api_secret_previous()
                    .is_some_and(|prev| {
                        sign::verify_signature(&timestamp, &nonce, &signature, &raw_body, prev, tolerance)
                    }));
        if !sign_ok {
            let ua = headers
                .get("user-agent")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("-");
            let client_ip = admin::client_ip(&headers, state.config.trust_proxy, Some(&peer_ip));
            let skew = if timestamp.is_empty() {
                0
            } else {
                sign::now_ts() - timestamp.parse::<i64>().unwrap_or(0)
            };
            tracing::warn!(
                "sign verify failed: action={} ip={} ua={} ts={:?} skew_s={} body_len={} has_iv={}",
                action,
                client_ip,
                ua,
                timestamp,
                skew,
                raw_body.len(),
                headers.contains_key("x-encrypted-iv")
            );
            // 签名拦截入库（后台「签名拦截」页可见）：同 (action, ip) 10 秒内只记一条，
            // 防止旧客户端密集重试或恶意洪水把 403 放大成 DB 写入
            let key = format!("{}|{}", action, client_ip);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let should_log = {
                let mut map = SIGN_REJECT_DEDUPE.lock().unwrap();
                if map.len() > 2048 {
                    map.retain(|_, v| now - *v < 300);
                }
                match map.get(&key) {
                    Some(last) if now - *last < 10 => false,
                    _ => {
                        map.insert(key, now);
                        true
                    }
                }
            };
            if should_log {
                let pool2 = state.pool.clone();
                let action_db = action.chars().take(64).collect::<String>();
                let ip_db = client_ip.chars().take(45).collect::<String>();
                let ua_db = ua.chars().take(255).collect::<String>();
                let skew_db = skew;
                let has_iv = headers.contains_key("x-encrypted-iv");
                let body_len = raw_body.len() as i64;
                tokio::spawn(async move {
                    let _ = sqlx::query(
                        "INSERT INTO sign_reject_log (action, ip, user_agent, body_len, has_iv, skew_s) VALUES (?,?,?,?,?,?)",
                    )
                    .bind(action_db)
                    .bind(ip_db)
                    .bind(ua_db)
                    .bind(body_len)
                    .bind(has_iv)
                    .bind(skew_db)
                    .execute(&pool2)
                    .await;
                });
            }
            return ctx.err(403, "签名验证失败");
        }
    }

    let body = if let Some(iv) = headers
        .get("x-encrypted-iv")
        .map(|v| v.to_str().unwrap_or("").to_string())
    {
        // 双钥过渡（V-01）：当前密钥解密失败时回退旧密钥（旧客户端 AES 密文兼容）
        sign::aes_decrypt(&raw_body, &iv, &state.config.api_secret)
            .or_else(|| {
                state
                    .config
                    .active_api_secret_previous()
                    .and_then(|prev| sign::aes_decrypt(&raw_body, &iv, prev))
            })
            .unwrap_or_default()
    } else {
        raw_body
    };

    if !state.db_ready {
        if !state.config.local_debug_no_db {
            return service_unavailable();
        }
        if let Some(resp) = rate_limit::check_api_rate_limit(
            &state.rate_limiter,
            None,
            &action,
            &body,
            &ctx,
        )
        .await
        {
            return resp;
        }
        return debug::handle_api(&action, &body, ctx);
    }

    if let Some(resp) = rate_limit::check_api_rate_limit(
        &state.rate_limiter,
        Some(&state.pool),
        &action,
        &body,
        &ctx,
    )
    .await
    {
        return resp;
    }

    handlers::dispatch(&action, &body, ctx, &state.pool).await
}

// XYY-06（HPP 加固）：原始 query 中出现多个同名 action（含 %61ction 等编码变形）时拒绝处理，
// 避免前置 WAF 取第一个 action、本服务 HashMap 取最后一个 action 造成解释不一致。
fn query_pair_key_is_action(pair: &str) -> bool {
    let raw_key = pair.split('=').next().unwrap_or("");
    if raw_key == "action" {
        return true;
    }
    if !raw_key.contains('%') && !raw_key.contains('+') {
        return false;
    }
    let bytes = raw_key.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            decoded.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            match u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16) {
                Ok(v) => {
                    decoded.push(v);
                    i += 3;
                }
                Err(_) => {
                    decoded.push(bytes[i]);
                    i += 1;
                }
            }
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    decoded == b"action"
}

fn has_duplicate_action_param(raw_query: Option<&str>) -> bool {
    match raw_query {
        Some(q) => q.split('&').filter(|p| query_pair_key_is_action(p)).count() > 1,
        None => false,
    }
}

fn build_base_url(headers: &HeaderMap, config: &Config) -> String {
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(axum::http::header::HOST))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    if host.is_empty() {
        return config.public_base_url.clone();
    }
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').next().unwrap_or(v).trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "http".to_string());
    format!("{}://{}", scheme, host)
}

/// V-13：后台 API 仅允许后台域名（默认 `back.xianyumusic.cn`）、本机回环或显式
/// 配置的 `admin_base_url` 主机访问；官网 / 分享页 / 主题编辑器 / api. 等其它 vhost
/// 即使反代到同一后端也读不到后台接口（Nginx 已统一 `proxy_set_header Host $host`）。
fn admin_host_allowed(headers: &HeaderMap, admin_base_url: &str) -> bool {
    let raw = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    if raw.is_empty() {
        return false;
    }
    let host = if let Some(rest) = raw.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").to_ascii_lowercase()
    } else {
        raw.split(':').next().unwrap_or("").trim().to_ascii_lowercase()
    };
    if host == "back.xianyumusic.cn" || host == "localhost" || host == "127.0.0.1" || host == "::1" {
        return true;
    }
    if let Some(custom) = admin_base_url_host(admin_base_url) {
        if host == custom {
            return true;
        }
    }
    false
}

fn admin_base_url_host(admin_base_url: &str) -> Option<String> {
    let trimmed = admin_base_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let after_scheme = trimmed.split("://").nth(1).unwrap_or(trimmed);
    let hostport = after_scheme.split('/').next().unwrap_or("");
    let host = hostport.split(':').next().unwrap_or("").trim().to_ascii_lowercase();
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

async fn handle_admin_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(params): Query<HashMap<String, String>>,
    req: Request<Body>,
) -> Response {
    if !admin_host_allowed(&headers, &state.config.admin_base_url) {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    if has_duplicate_action_param(req.uri().query()) {
        return admin::err(400, "参数 action 重复");
    }
    let action = params.get("action").cloned().unwrap_or_default();
    if action.is_empty() {
        return admin::err(404, "未知操作");
    }

    let peer_ip = peer.ip().to_string();
    let body_bytes = match axum::body::to_bytes(req.into_body(), admin_body_limit(&action)).await {
        Ok(b) => b.to_vec(),
        Err(_) => Vec::new(),
    };
    let raw_body = String::from_utf8_lossy(&body_bytes).into_owned();
    let ip = admin::client_ip(&headers, state.config.trust_proxy, Some(&peer_ip));

    if action == "admin_login" {
        let req_ctx = response::ReqCtx::new((*state.config).clone(), &headers, Some(&peer_ip));
        let pool = if state.db_ready { Some(&state.pool) } else { None };
        if let Some(resp) =
            rate_limit::check_admin_login_rate_limit(&state.rate_limiter, pool, &raw_body, &req_ctx).await
        {
            return resp;
        }
        if !state.db_ready {
            if state.config.local_debug_no_db {
                return debug::handle_admin_login(&raw_body, &state.config);
            }
            return service_unavailable();
        }
        // 盲测 R3 F-4：管理端登录同样必须完成 PoW；未通过人机验证的请求不进入口令
        // 校验与失败计数，脚本无法零成本刷管理登录或借失败计数锁定管理员账号。
        let login_data: serde_json::Value =
            serde_json::from_str(&raw_body).unwrap_or(serde_json::Value::Null);
        if let Some(resp) =
            crate::handlers::auth::pow::require_pow(&login_data, &req_ctx, &state.pool).await
        {
            return resp;
        }
        return admin::auth::admin_login(&raw_body, &state.config, &state.pool, &ip).await;
    }

    let auth_header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_string());
    let claims = match admin::verify_token(
        &state.config,
        auth_header.as_deref(),
        if state.db_ready { Some(&state.pool) } else { None },
    )
    .await
    {
        Some(c) => c,
        None => return admin::err(401, "未登录或登录已过期"),
    };
    if !state.db_ready {
        if state.config.local_debug_no_db {
            let base_url = build_base_url(&headers, &state.config);
            let config_ctx = admin::AdminCtx {
                id: claims.sub,
                username: claims.username,
                role: claims.role,
                ip: ip.clone(),
                config: (*state.config).clone(),
                base_url,
            };
            return match action.as_str() {
                "get_server_config_file" => admin::config_file::get_no_db(&raw_body, &config_ctx).await,
                "save_server_config_file" => admin::config_file::save_no_db(&raw_body, &config_ctx).await,
                _ => debug::handle_admin_api(&action),
            };
        }
        return service_unavailable();
    }
    let base_url = build_base_url(&headers, &state.config);
    let ctx = admin::AdminCtx {
        id: claims.sub,
        username: claims.username,
        role: claims.role,
        ip,
        config: (*state.config).clone(),
        base_url,
    };
    if state.config.local_debug_no_db {
        return debug::handle_admin_api(&action);
    }
    admin::dispatch(&action, &raw_body, ctx, &state.pool).await
}

fn site_config_route_map(path: &str) -> Option<(&'static str, &'static str)> {
    match path {
        "/api/about_config.json" => Some(("about_config", "api/about_config.json")),
        "/api/about_config_desktop.json" => Some(("about_config_desktop", "api/about_config_desktop.json")),
        "/api/about_config_mobile.json" => Some(("about_config_mobile", "api/about_config_mobile.json")),
        "/api/about_config_watch.json" => Some(("about_config_watch", "api/about_config_watch.json")),
        "/api/announcement.json" => Some(("announcements", "api/announcement.json")),
        "/api/version.json" => Some(("desktop_versions", "api/version.json")),
        _ => None,
    }
}

async fn serve_site_config(State(state): State<AppState>, req: Request<Body>) -> Response {
    let not_found = || (StatusCode::NOT_FOUND, "not found").into_response();
    let Some((key, legacy)) = site_config_route_map(req.uri().path()) else {
        return not_found();
    };
    let legacy_path = std::path::Path::new(legacy);
    let value = if state.db_ready {
        crate::site_config_store::get_json(&state.pool, key, Some(legacy_path)).await
    } else {
        // 数据库不可用（含本地调试）：直接读旧文件，保持离线可访问
        tokio::fs::read_to_string(legacy_path)
            .await
            .ok()
            .and_then(|c| serde_json::from_str(&c).ok())
    };
    let Some(value) = value else {
        return not_found();
    };
    let value = if key == "desktop_versions" {
        let base_url = build_base_url(req.headers(), &state.config);
        sanitize_public_version_config(&value, &base_url, &state.config.public_base_url)
    } else {
        value
    };
    let body = serde_json::to_string(&value).unwrap_or_else(|_| "null".to_string());
    (
        StatusCode::OK,
        [
            (axum::http::header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (axum::http::header::CACHE_CONTROL, "no-cache"),
        ],
        Body::from(body),
    )
        .into_response()
}

/// V-12：公开 `/api/version.json` 脱敏。存储字段同时供后台编辑读取（含原始蓝奏链接与
/// `downloadPwd`），公开下发时与 `get_latest_version` 同口径：删除 `downloadPwd`
/// 字段并把网盘链接改写为 `/api/dl?u=...`（密码由 `/api/dl` 服务端反查，URL 也不含 `p=`）。
pub(crate) fn sanitize_public_version_config(
    value: &serde_json::Value,
    base_url: &str,
    public_base: &str,
) -> serde_json::Value {
    let Some(arr) = value.as_array() else {
        return value.clone();
    };
    let items: Vec<serde_json::Value> = arr
        .iter()
        .map(|item| {
            let Some(obj) = item.as_object() else {
                return item.clone();
            };
            let mut out = obj.clone();
            let pwd = out
                .remove("downloadPwd")
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default();
            if let Some(url) = out
                .get("downloadUrl")
                .and_then(|v| v.as_str())
                .map(str::to_string)
            {
                let rewritten = crate::handlers::netdisk::rewrite_download_url(
                    base_url,
                    public_base,
                    &url,
                    &pwd,
                );
                out.insert("downloadUrl".to_string(), serde_json::Value::String(rewritten));
            }
            serde_json::Value::Object(out)
        })
        .collect();
    serde_json::Value::Array(items)
}

async fn serve_apple_app_site_association() -> Response {
    static AASA: &str = include_str!("apple-app-site-association.json");
    (
        StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        AASA,
    )
        .into_response()
}

async fn serve_applinking() -> Response {
    static APPLINKING: &str = include_str!("applinking.json");
    (
        StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        APPLINKING,
    )
        .into_response()
}

/// 统一安全响应头：HSTS / nosniff / Referrer-Policy / 防点击劫持。
/// topic 独立站会被后台跨域 iframe 做主题预览（Themes.vue 审核弹层），
/// 因此 topic 域不下发 X-Frame-Options，仅用 CSP frame-ancestors 放行 back 域。
async fn security_headers_guard(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let host = req
        .headers()
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_topic = host.starts_with("topic.");
    let mut resp = next.run(req).await;
    let hm = resp.headers_mut();
    hm.insert(
        axum::http::header::STRICT_TRANSPORT_SECURITY,
        axum::http::HeaderValue::from_static("max-age=31536000"),
    );
    hm.insert(
        axum::http::header::X_CONTENT_TYPE_OPTIONS,
        axum::http::HeaderValue::from_static("nosniff"),
    );
    hm.insert(
        axum::http::header::REFERRER_POLICY,
        axum::http::HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    if is_topic {
        hm.insert(
            axum::http::header::CONTENT_SECURITY_POLICY,
            axum::http::HeaderValue::from_static(
                "frame-ancestors 'self' https://back.xianyumusic.cn",
            ),
        );
    } else {
        hm.insert(
            axum::http::header::X_FRAME_OPTIONS,
            axum::http::HeaderValue::from_static("SAMEORIGIN"),
        );
    }
    resp
}

/// uploads 下的 SVG 一律以 attachment 下发：直接导航不再内联执行（SVG 存储型 XSS
/// 的兜底防线；客户端 <img> 引用不受 Content-Disposition 影响）
async fn svg_no_inline_guard(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let is_svg = {
        let path = req.uri().path().to_ascii_lowercase();
        path.starts_with("/uploads/") && path.ends_with(".svg")
    };
    let mut resp = next.run(req).await;
    if is_svg {
        resp.headers_mut().insert(
            axum::http::header::CONTENT_DISPOSITION,
            axum::http::HeaderValue::from_static("attachment"),
        );
    }
    resp
}

async fn spa_fallback(State(state): State<AppState>, req: Request<Body>) -> Response {
    let static_dir = state.config.static_dir.clone();
    let index_file = format!(
        "{}/index.html",
        static_dir.trim_end_matches(|c| c == '/' || c == '\\')
    );

    let path = req.uri().path().trim_start_matches('/');
    let file_path = if path.contains('.') {
        let mut base = static_dir.trim_end_matches(|c| c == '/' || c == '\\').to_string();
        for seg in path.split('/') {
            if seg.is_empty() || seg == "." {
                continue;
            }
            if seg == ".." || seg.contains('\\') {
                return (
                    StatusCode::BAD_REQUEST,
                    [(axum::http::header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                    "bad request",
                )
                    .into_response();
            }
            base.push('/');
            base.push_str(seg);
        }
        base
    } else {
        index_file.clone()
    };

    match tokio::fs::read(&file_path).await {
        Ok(bytes) => {
            let ctype = mime_of(&file_path);
            let is_html = ctype.starts_with("text/html");
            let mut hm = axum::http::HeaderMap::new();
            hm.insert(
                axum::http::header::CONTENT_TYPE,
                axum::http::HeaderValue::from_str(ctype).expect("valid content-type"),
            );
            hm.insert(
                axum::http::header::CACHE_CONTROL,
                axum::http::HeaderValue::from_static(if is_html {
                    "no-cache"
                } else {
                    "public, max-age=31536000, immutable"
                }),
            );
            (StatusCode::OK, hm, bytes).into_response()
        }
        Err(_) => {
            match tokio::fs::read(&index_file).await {
                Ok(bytes) => (
                    StatusCode::OK,
                    [
                        (axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8"),
                        (axum::http::header::CACHE_CONTROL, "no-cache"),
                    ],
                    bytes,
                )
                    .into_response(),
                Err(_) => (
                    StatusCode::NOT_FOUND,
                    [(axum::http::header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                    "not found",
                )
                    .into_response(),
            }
        }
    }
}

fn mime_of(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "webp" => "image/webp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "eot" => "application/vnd.ms-fontobject",
        "txt" => "text/plain; charset=utf-8",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

async fn serve_cover(
    Path(filename): Path<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if filename.contains("..") || filename.contains('/') || filename.contains('\\') {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    let w = params
        .get("w")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    // 阻塞 IO（读盘）+ CPU（缩放编码）移入阻塞线程池，避免占死 reactor worker
    tokio::task::spawn_blocking(move || serve_cover_blocking(&filename, w))
        .await
        .unwrap_or_else(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error").into_response())
}

fn serve_cover_blocking(filename: &str, w: u32) -> Response {
    let file_path = std::path::Path::new("uploads/covers").join(filename);
    let Ok(bytes) = std::fs::read(&file_path) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    if (1..=2000).contains(&w) {
        if let Ok(img) = image::load_from_memory(&bytes) {
            let (ow, oh) = (img.width(), img.height());
            if ow > 0 && w < ow {
                let h = ((oh as f32 * w as f32 / ow as f32).round().max(1.0)) as u32;
                let resized = img.resize(w, h, image::imageops::FilterType::Triangle);
                let rgb = resized.to_rgb8();
                let mut out = std::io::Cursor::new(Vec::new());
                let mut enc =
                    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
                let _ = enc.encode(
                    &rgb,
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                );
                return (
                    StatusCode::OK,
                    [
                        (axum::http::header::CONTENT_TYPE, "image/jpeg"),
                        (axum::http::header::CACHE_CONTROL, "public, max-age=86400"),
                    ],
                    out.into_inner(),
                )
                    .into_response();
            }
        }
    }
    let ext = filename.rsplit('.').next().unwrap_or("png");
    let mime = mime_of(ext);
    (StatusCode::OK, [(axum::http::header::CONTENT_TYPE, mime)], bytes).into_response()
}

async fn share_landing(
    State(state): State<AppState>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(share_id): Path<String>,
) -> Response {
    if !state.db_ready {
        return share_404();
    }
    let row = sqlx::query("SELECT * FROM share_log WHERE share_id = ? AND expired_at > NOW()")
        .bind(&share_id)
        .fetch_optional(&state.pool)
        .await
        .ok()
        .flatten();
    let Some(row) = row else {
        return share_404();
    };

    let _ = sqlx::query("UPDATE share_log SET view_count = view_count + 1 WHERE share_id = ?")
        .bind(&share_id)
        .execute(&state.pool)
        .await;

    let _ = sqlx::query("INSERT INTO share_views (share_id) VALUES (?)")
        .bind(&share_id)
        .execute(&state.pool)
        .await;

    let row_val = crate::admin::row_to_value(&row);
    let params_str = row_val
        .get("request_params")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let params_val = serde_json::from_str(params_str).unwrap_or(serde_json::Value::Null);

    let base = response::ReqCtx::new(
        (*state.config).clone(),
        &headers,
        Some(peer.ip().to_string().as_str()),
    )
    .base_url
    .trim_end_matches('/')
    .to_string();
    let download_api = format!("{}/api?action=share_download", base);
    let html = handlers::share::render_landing_page(&row_val, &params_val, &download_api);
    (
        StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8"), (axum::http::header::CACHE_CONTROL, "no-cache")],
        Body::from(html),
    )
        .into_response()
}

fn share_404() -> Response {
    (
        StatusCode::NOT_FOUND,
        [
            (axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (axum::http::header::CACHE_CONTROL, "no-store"),
        ],
        Body::from("分享不存在或已过期"),
    )
        .into_response()
}

async fn theme_editor_page(State(state): State<AppState>) -> Response {
    handlers::theme_editor::serve_page(&state.config.static_dir).await
}

async fn theme_editor_static(
    State(state): State<AppState>,
    Path(filename): Path<String>,
) -> Response {
    handlers::theme_editor::serve_asset(&state.config.static_dir, &filename).await
}

async fn theme_editor_qrcode(
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let data = params.get("data").cloned().unwrap_or_default();
    if data.is_empty() || data.len() > 512 {
        return (StatusCode::BAD_REQUEST, "bad request").into_response();
    }
    match handlers::theme_editor::qrcode_svg(&data) {
        Some(svg) => (
            StatusCode::OK,
            [
                (axum::http::header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"),
                (axum::http::header::CACHE_CONTROL, "no-store"),
            ],
            Body::from(svg),
        )
            .into_response(),
        None => (StatusCode::BAD_REQUEST, "bad request").into_response(),
    }
}

async fn theme_editor_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request<Body>,
) -> Response {
    let ctx = response::ReqCtx::new(
        (*state.config).clone(),
        &headers,
        Some(peer.ip().to_string().as_str()),
    );
    if !state.db_ready {
        return ctx.err(503, "数据库不可用，请稍后重试");
    }
    let body_bytes = match axum::body::to_bytes(req.into_body(), 24 * 1024 * 1024).await {
        Ok(b) => b.to_vec(),
        Err(_) => return ctx.err(400, "请求体过大或无效"),
    };
    let body = String::from_utf8_lossy(&body_bytes).into_owned();
    handlers::theme_editor::upload(&body, ctx, &state.pool).await
}

#[cfg(test)]
mod hpp_security_tests {
    #[test]
    fn rejects_duplicate_or_encoded_duplicate_action() {
        assert!(super::has_duplicate_action_param(Some("action=get_users&action=admin_login")));
        assert!(super::has_duplicate_action_param(Some("%61ction=a&action=b")));
        assert!(!super::has_duplicate_action_param(Some("action=check")));
        assert!(!super::has_duplicate_action_param(Some("xaction=a&action=b")));
        assert!(!super::has_duplicate_action_param(None));
    }
}

#[cfg(test)]
mod v11_v13_security_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn admin_host_restricts_non_admin_vhosts() {
        let mut admin_base = String::new();
        for allowed in ["back.xianyumusic.cn", "back.xianyumusic.cn:443", "127.0.0.1:8081", "localhost"] {
            let mut h = HeaderMap::new();
            h.insert(axum::http::header::HOST, allowed.parse().unwrap());
            assert!(admin_host_allowed(&h, &admin_base), "{allowed} 应允许访问后台 API");
        }
        for blocked in ["share.xianyumusic.cn", "topic.xianyumusic.cn", "xianyumusic.cn", "www.xianyumusic.cn", "api.xianyumusic.cn"] {
            let mut h = HeaderMap::new();
            h.insert(axum::http::header::HOST, blocked.parse().unwrap());
            assert!(!admin_host_allowed(&h, &admin_base), "{blocked} 不应暴露后台 API");
        }
        admin_base = "https://ops.example.com/console".into();
        let mut h = HeaderMap::new();
        h.insert(axum::http::header::HOST, "ops.example.com".parse().unwrap());
        assert!(admin_host_allowed(&h, &admin_base));
    }

    #[test]
    fn public_version_config_drops_password_everywhere() {
        let raw = json!([{
            "version": "2.0.6",
            "platform": "desktop",
            "downloadUrl": "https://wwbcd.lanzout.com/s/abc123",
            "downloadPwd": "4m8z"
        }]);
        let clean = sanitize_public_version_config(&raw, "https://back.xianyumusic.cn", "https://back.xianyumusic.cn");
        let s = serde_json::to_string(&clean).unwrap();
        assert!(!s.contains("4m8z"), "密码值仍出现在公开 JSON 中: {s}");
        assert!(clean[0].get("downloadPwd").is_none());
        let dl = clean[0].get("downloadUrl").and_then(|v| v.as_str()).unwrap_or("");
        assert!(dl.contains("/api/dl?u="), "下载链接应走服务端代理: {dl}");
        assert!(!dl.contains("&p="), "URL 中不应带密码参数: {dl}");
        assert_eq!(clean[0].get("version").and_then(|v| v.as_str()), Some("2.0.6"));
    }
}
