use axum::body::Body;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Column;
use sqlx::MySqlPool;

pub mod account;
pub mod about;
pub mod agreement;
pub mod admins;
pub mod announcement;
pub mod audit;
pub mod auth;
pub mod config_file;
pub mod dashboard;
pub mod db;
pub mod deploy_doc;
pub mod email;
pub mod fallback;
pub mod feedback;
pub mod logs;
pub mod playlist;
pub mod prettyid;
pub mod proxy;
pub mod site_config;
pub mod source;
pub mod theme;
pub mod turnstile;
pub mod users;
pub mod version;
pub mod wallpaper;
pub mod commtool;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminClaims {
    pub sub: i64,
    pub username: String,
    pub role: String,
    pub iat: usize,
    pub exp: usize,
}

#[derive(Debug, Clone)]
pub struct AdminCtx {
    pub id: i64,
    pub username: String,
    pub role: String,
    pub ip: String,
    pub config: crate::config::Config,
    pub base_url: String,
}

pub fn sign_token(cfg: &crate::config::Config, id: i64, username: &str, role: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let claims = AdminClaims {
        sub: id,
        username: username.to_string(),
        role: role.to_string(),
        iat: now as usize,
        exp: (now + 86400) as usize,
    };
    jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(cfg.jwt_secret.as_bytes()),
    )
    .unwrap_or_default()
}

pub async fn verify_token(cfg: &crate::config::Config, header: Option<&str>, pool: Option<&MySqlPool>) -> Option<AdminClaims> {
    let bearer = header?.strip_prefix("Bearer ")?;
    let data = jsonwebtoken::decode::<AdminClaims>(
        bearer,
        &jsonwebtoken::DecodingKey::from_secret(cfg.jwt_secret.as_bytes()),
        &jsonwebtoken::Validation::default(),
    )
    .ok()?;
    let mut claims = data.claims;
    if let Some(pool) = pool {
        // 账号不存在（已删除）、被禁用（status != 1）或令牌早于失效时间一律拒绝；
        // NULL 失效标记视为 0，不可与"行不存在"混判。
        // 角色以数据库当前值为准覆盖 JWT 内的 role：降级/停用立即生效，
        // JWT 里伪造或拼错的 role 不会获得任何权限（fail-closed）。
        let row: Option<(i64, String, i64)> = sqlx::query_as(
            "SELECT COALESCE(token_invalid_before, 0), COALESCE(role, ''), COALESCE(status, 0) FROM admin_users WHERE id = ? LIMIT 1",
        )
        .bind(claims.sub)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
        let (ts, db_role, status) = row?;
        if status != 1 || (claims.iat as i64) < ts {
            return None;
        }
        claims.role = db_role;
    }
    Some(claims)
}

pub fn json(code: i32, msg: &str, data: Option<Value>) -> Response {
    let payload =
        serde_json::to_string(&json!({ "code": code, "msg": msg, "data": data })).unwrap_or_default();
    let status = if (400..600).contains(&code) {
        StatusCode::from_u16(code as u16).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
    } else {
        StatusCode::OK
    };
    (
        status,
        [("content-type", "application/json; charset=utf-8")],
        Body::from(payload),
    )
        .into_response()
}

pub fn ok(msg: &str, data: Value) -> Response {
    json(200, msg, Some(data))
}

pub fn err(code: i32, msg: &str) -> Response {
    json(code, msg, None)
}

pub fn proxy_response(payload: Option<Value>) -> Response {
    let body = serde_json::to_string(&payload.unwrap_or(Value::Null)).unwrap_or_default();
    (
        StatusCode::OK,
        [("content-type", "application/json; charset=utf-8")],
        Body::from(body),
    )
        .into_response()
}

pub async fn log_operation(pool: &MySqlPool, ctx: &AdminCtx, action: &str, target: &str, detail: &str) {
    let _ = sqlx::query(
        "INSERT INTO admin_operation_log (admin_id, admin_username, action, target, detail, ip) VALUES (?,?,?,?,?,?)",
    )
    .bind(ctx.id)
    .bind(&ctx.username)
    .bind(action)
    .bind(target)
    .bind(detail)
    .bind(&ctx.ip)
    .execute(pool)
    .await;
}

pub fn client_ip(headers: &HeaderMap, trust_proxy: bool, peer_ip: Option<&str>) -> String {
    crate::sign::get_client_ip(
        headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()),
        headers.get("x-real-ip").and_then(|v| v.to_str().ok()),
        peer_ip,
        trust_proxy,
    )
}

pub use crate::shared::helpers::is_valid_email;
pub use crate::shared::helpers::{int_of, str_of};

/// 读取时间列：兼容 DATETIME（NaiveDateTime）与字符串时间，空值返回空串
pub fn datetime_col(row: &sqlx::mysql::MySqlRow, col: &str) -> String {
    use sqlx::Row;
    if let Ok(Some(s)) = row.try_get::<Option<String>, _>(col) {
        return s;
    }
    if let Ok(Some(dt)) = row.try_get::<Option<chrono::NaiveDateTime>, _>(col) {
        return dt.format("%Y-%m-%d %H:%M:%S").to_string();
    }
    String::new()
}

pub fn row_to_value(row: &sqlx::mysql::MySqlRow) -> Value {
    use sqlx::Row;
    let mut map = serde_json::Map::new();
    for i in 0..row.columns().len() {
        let name = row.column(i).name().to_string();
        let v = match row.try_get::<Option<String>, _>(i) {
            Ok(Some(s)) => Value::String(s),
            Ok(None) => Value::Null,
            Err(_) => match row.try_get::<Option<chrono::NaiveDateTime>, _>(i) {
                Ok(Some(dt)) => Value::String(dt.format("%Y-%m-%d %H:%M:%S").to_string()),
                Ok(None) => Value::Null,
                Err(_) => match row.try_get::<i64, _>(i) {
                    Ok(n) => Value::Number(n.into()),
                    Err(_) => match row.try_get::<u32, _>(i) {
                        Ok(n) => Value::Number(n.into()),
                        Err(_) => match row.try_get::<u64, _>(i) {
                            Ok(n) => match serde_json::Number::from_u128(n as u128) {
                                Some(v) => Value::Number(v),
                                None => Value::Null,
                            },
                            Err(_) => match row.try_get::<Option<Vec<u8>>, _>(i) {
                                Ok(Some(b)) => Value::String(String::from_utf8_lossy(&b).into_owned()),
                                Ok(None) => Value::Null,
                                Err(_) => Value::Null,
                            },
                        },
                    },
                },
            },
        };
        map.insert(name, v);
    }
    Value::Object(map)
}

pub fn mask_sensitive(role: &str, rows: Vec<Value>) -> Vec<Value> {
    if role != "guest" {
        return rows;
    }
    let sensitive = [
        "email", "password", "password_hash", "auth_token", "login_token",
        "location", "ip", "ban_reason", "last_device_id", "device_id",
    ];
    rows.into_iter()
        .map(|v| {
            let Value::Object(mut m) = v else { return v };
            for k in sensitive {
                m.insert(k.to_string(), Value::String(String::new()));
            }
            // 盲测 F-3：guest 不返回可直接用于定位的完整弦予号，仅保留首尾各 2 位部分掩码
            if let Some(Value::String(raw)) = m.get("ciyuanxi_id").cloned() {
                m.insert("ciyuanxi_id".to_string(), Value::String(mask_identifier(&raw)));
            }
            Value::Object(m)
        })
        .collect()
}

pub(crate) fn mask_identifier(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() >= 6 {
        let head: String = chars[..2].iter().collect();
        let tail: String = chars[chars.len() - 2..].iter().collect();
        format!("{head}***{tail}")
    } else if chars.is_empty() {
        String::new()
    } else {
        "***".to_string()
    }
}

/// 含用户 IP、设备归属、歌单/收藏快照的隐私读取：仅一级管理员与超管可用（guest/admin2 拒绝）
pub(crate) const USER_PRIVACY_ACTIONS: &[&str] = &[
    "list_all_devices",
    "get_user_devices",
    "get_device_detail",
    "get_user_playlists",
    "get_user_favorites",
];

fn is_read_action(action: &str) -> bool {
    matches!(
        action,
        "admin_logout"
            // 个人（含账号自助：改密/上传头像，仅作用于自身）
            | "change_password"
            | "change_login"
            | "list_password_targets"
            | "upload_admin_avatar"
            // 概览 / 用户
            | "dashboard_stats"
            | "get_users"
            | "get_user_stats"
            // 设备（只读）：封禁列表基础信息可只读；全量设备/IP/归属详情归 USER_PRIVACY_ACTIONS
            | "list_banned_devices"
            | "get_user_plugins"
            // 内容（只读）
            | "get_about_config_admin"
            | "get_site_logo"
            | "get_plugin_format_rules"
            | "get_user_agreement_admin"
            | "get_deploy_doc_admin"
            | "get_desktop_version"
            | "list_beta_testers"
            | "get_beta_tester_detail"
            | "list_wallpapers"
            | "list_themes"
            | "get_wallpaper_upload_limit"
            | "list_wallpaper_account_limits"
            | "list_announcements"
            | "get_fallback_config"
            | "get_fallback_signer_status"
            // 审核 / 反馈（只读）
            | "list_audit_records"
            | "list_feedback"
            | "get_feedback_detail"
            | "get_feedback_limit"
            | "list_recycle_bin"
            | "feedback_admin_stats"
            // 日志类一律不放行（报错日志/登录日志等涉密读取，访客及低级别不可见）
            // 用户私人歌单/收藏快照（get_user_playlists / get_user_favorites）仅 admin 及以上可访问
    )
}

fn is_feedback_action(action: &str) -> bool {
    matches!(
        action,
        "update_feedback_status"
            | "claim_feedback"
            | "abandon_feedback"
            | "resolve_feedback"
            | "resolve_beta_application"
            | "add_collaborator"
            | "poll_collab_requests"
            | "respond_collab_request"
            | "poll_admin_notifications"
            | "mark_notifications_read"
            | "collaborator_complete"
            | "create_feedback"
            | "update_feedback_limit"
            | "batch_delete_feedback"
            | "restore_feedback"
    )
}

fn is_audit_action(action: &str) -> bool {
    matches!(
        action,
        "approve_avatar"
            | "reject_avatar"
            | "approve_nickname"
            | "reject_nickname"
            | "get_audit_external_config"
            | "save_audit_external_config"
            | "test_audit_external_config"
            | "get_banned_words_config"
            | "save_banned_words_config"
            | "test_banned_words"
            | "get_captcha_config"
    )
}

/// V-10（第二轮渗透）：仅超级管理员可执行的高危动作。
/// 一级管理员（admin）被钓鱼/撞库后不得借此推送恶意安装包、重置用户密码/邮箱、
/// 覆盖服务器/邮件/验证码密钥配置或切换签名密钥；数据库与管理员账号管理在
/// handler 内原有超管校验基础上统一上提到 role_allowed。
pub(crate) const SUPER_ADMIN_ONLY_ACTIONS: &[&str] = &[
    // 版本发布与安装包下发（供应链投毒面）
    "upload_package",
    "save_desktop_version",
    "delete_desktop_version",
    // 数据库与备份（与 db.rs handler 守卫保持一致）
    "repair_database",
    "view_table",
    "backup_db",
    "view_backup",
    "download_backup",
    "restore_backup",
    "delete_backup",
    "list_tables",
    "list_backups",
    "list_data_groups",
    "data_group_detail",
    "clear_data_group",
    "import_db",
    "get_auto_backup_config",
    "save_auto_backup_config",
    // 服务器配置与签名密钥 / 代理自测
    "get_server_config_file",
    "save_server_config_file",
    "switch_fallback_signer_key",
    "proxy_api_test",
    // 管理员账号体系（与 admins.rs handler 守卫一致）
    "add_admin",
    "delete_admin",
    "toggle_admin_status",
    "change_admin_role",
    // 用户登录凭据变更（可直接接管任意用户账号）
    "set_user_password",
    "change_user_email",
    // 全局邮件 SMTP / 人机验证密钥 / 客户端插件解析规则写入
    "update_email_config",
    "save_captcha_config",
    "set_plugin_format_rules",
];

fn role_allowed(role: &str, action: &str) -> bool {
    if SUPER_ADMIN_ONLY_ACTIONS.contains(&action) {
        return role == "super_admin";
    }
    if USER_PRIVACY_ACTIONS.contains(&action) {
        return role == "admin" || role == "super_admin";
    }
    // fail-closed：仅显式列出的合法角色放行，未知/空/拼错的角色一律拒绝
    match role {
        "super_admin" | "admin" => true,
        "guest" => is_read_action(action),
        "admin2" => is_read_action(action) || is_feedback_action(action) || is_audit_action(action),
        _ => false,
    }
}

pub async fn dispatch(action: &str, body: &str, ctx: AdminCtx, pool: &MySqlPool) -> Response {
    if !role_allowed(&ctx.role, action) {
        let msg = match ctx.role.as_str() {
            r if r != "super_admin" && SUPER_ADMIN_ONLY_ACTIONS.contains(&action) => "该操作仅超级管理员可执行",
            _ if USER_PRIVACY_ACTIONS.contains(&action) => {
                "用户歌单/设备/IP 等隐私数据仅一级管理员及以上可查看"
            }
            "guest" => "访客账号仅可查看，不能操作",
            "admin2" => "二级管理仅可操作反馈与审核",
            _ => "当前账号无权限执行该操作",
        };
        return err(403, msg);
    }
    match action {
        // dashboard
        "dashboard_stats" => dashboard::dashboard_stats(body, &ctx, pool).await,
        // 服务器负载（V-04：自用户 API 迁入管理端，泄露 CPU/内存/注册用户数）
        "get_server_load" => {
            let (cpu, memory, user_count) =
                crate::handlers::system::server_load_data(pool).await;
            ok("ok", json!({ "cpu": cpu, "memory": memory, "user_count": user_count }))
        }
        // users
        "get_users" => users::get_users(body, &ctx, pool).await,
        "get_user_stats" => users::get_user_stats(body, &ctx, pool).await,
        // auth / account / admins
        "admin_logout" => auth::admin_logout(&ctx, pool).await,
        "change_password" => auth::change_password(body, &ctx, pool).await,
        "change_login" => auth::change_login(body, &ctx, pool).await,
        "list_password_targets" => auth::list_password_targets(body, &ctx, pool).await,
        "upload_admin_avatar" => account::upload_admin_avatar(body, &ctx, pool).await,
        "get_about_config_admin" => about::get(body, &ctx, pool).await,
        "save_about_config" => about::save(body, &ctx, pool).await,
        "get_site_logo" => site_config::get_site_logo(body, &ctx, pool).await,
        "update_site_beian" => site_config::update_site_beian(body, &ctx, pool).await,
        "upload_site_logo" => site_config::upload_site_logo(body, &ctx, pool).await,
        // 插件格式规则（站点配置页维护；只读接口复用公开下发 payload）
        "get_plugin_format_rules" => crate::handlers::plugin_service::admin_get_plugin_format_rules(body, &ctx, pool).await,
        "set_plugin_format_rules" => crate::handlers::plugin_service::admin_set_plugin_format_rules(body, &ctx, pool).await,
        "get_server_config_file" => config_file::get(body, &ctx, pool).await,
        "save_server_config_file" => config_file::save(body, &ctx, pool).await,
        "get_user_agreement_admin" => agreement::get(body, &ctx, pool).await,
        "save_user_agreement" => agreement::save(body, &ctx, pool).await,
        "get_deploy_doc_admin" => deploy_doc::get(body, &ctx, pool).await,
        "save_deploy_doc" => deploy_doc::save(body, &ctx, pool).await,
        "add_admin" => admins::add_admin(body, &ctx, pool).await,
        "delete_admin" => admins::delete_admin(body, &ctx, pool).await,
        "list_admins" => admins::list_admins(body, &ctx, pool).await,
        "toggle_admin_status" => admins::toggle_admin_status(body, &ctx, pool).await,
        "change_admin_role" => admins::change_admin_role(body, &ctx, pool).await,
        // users
        "toggle_user_status" => users::toggle_user_status(body, &ctx, pool).await,
        "delete_user" => users::delete_user(body, &ctx, pool).await,
        "add_user" => users::add_user(body, &ctx, pool).await,
        "delete_user_avatar" => users::delete_user_avatar(body, &ctx, pool).await,
        "change_user_nickname" => users::change_user_nickname(body, &ctx, pool).await,
        "set_user_password" => users::set_user_password(body, &ctx, pool).await,
        "get_user_plugins" => users::get_user_plugins(body, &ctx, pool).await,
        "get_user_playlists" => users::get_user_playlists(body, &ctx, pool).await,
        "delete_user_sync_playlist" => users::delete_user_sync_playlist(body, &ctx, pool).await,
        "get_user_favorites" => users::get_user_favorites(body, &ctx, pool).await,
        "replace_user_id_to_ciyuanxi" => users::replace_user_id_to_ciyuanxi(body, &ctx, pool).await,
        "change_user_email" => account::change_user_email(body, &ctx, pool).await,
        "reset_listen_duration" => account::reset_listen_duration(body, &ctx, pool).await,
        "change_ciyuanxi_id" => prettyid::change_ciyuanxi_id(body, &ctx, pool).await,
        "list_banned_devices" => users::list_banned_devices(body, &ctx, pool).await,
        "list_all_devices" => users::list_all_devices(body, &ctx, pool).await,
        "ban_device" => users::ban_device(body, &ctx, pool).await,
        "unban_device" => users::unban_device(body, &ctx, pool).await,
        "get_user_devices" => users::get_user_devices(body, &ctx, pool).await,
        "get_device_detail" => users::get_device_detail(body, &ctx, pool).await,
        "reset_device_listen_stats" => users::reset_device_listen_stats(body, &ctx, pool).await,
        "delete_device_record" => users::delete_device_record(body, &ctx, pool).await,
        "batch_delete_devices" => users::batch_delete_devices(body, &ctx, pool).await,
        "batch_ban_devices" => users::batch_ban_devices(body, &ctx, pool).await,
        "get_device_plugins" => users::get_device_plugins(body, &ctx, pool).await,
        // db
        "repair_database" => db::repair_database(body, &ctx, pool).await,
        "view_table" => db::view_table(body, &ctx, pool).await,
        "backup_db" => db::backup_db(body, &ctx, pool).await,
        "view_backup" => db::view_backup(body, &ctx, pool).await,
        "download_backup" => db::download_backup(body, &ctx, pool).await,
        "restore_backup" => db::restore_backup(body, &ctx, pool).await,
        "delete_backup" => db::delete_backup(body, &ctx, pool).await,
        "list_tables" => db::list_tables(body, &ctx, pool).await,
        "list_backups" => db::list_backups(body, &ctx, pool).await,
        "list_data_groups" => db::list_data_groups(body, &ctx, pool).await,
        "data_group_detail" => db::data_group_detail(body, &ctx, pool).await,
        "clear_data_group" => db::clear_data_group(body, &ctx, pool).await,
        "import_db" => db::import_db(body, &ctx, pool).await,
        "get_auto_backup_config" => db::get_auto_backup_config(body, &ctx, pool).await,
        "save_auto_backup_config" => db::save_auto_backup_config(body, &ctx, pool).await,
        // logs / feedback / share
        "list_error_logs" => logs::list_error_logs(body, &ctx, pool).await,
        "list_email_send_logs" => logs::list_email_send_logs(body, &ctx, pool).await,
        "get_error_stats" => logs::get_error_stats(body, &ctx, pool).await,
        "get_error_detail" => logs::get_error_detail(body, &ctx, pool).await,
        "delete_error" => logs::delete_error(body, &ctx, pool).await,
        "clear_all_errors" => logs::clear_all_errors(body, &ctx, pool).await,
        "list_app_login_log" => logs::list_app_login_log(body, &ctx, pool).await,
        "list_operation_logs" => logs::list_operation_logs(body, &ctx, pool).await,
        "list_admin_login_logs" => logs::list_admin_login_logs(body, &ctx, pool).await,
        "list_sign_reject_logs" => logs::list_sign_reject_logs(body, &ctx, pool).await,
        "list_feedback" => feedback::list_feedback(body, &ctx, pool).await,
        "get_feedback_detail" => feedback::get_feedback_detail(body, &ctx, pool).await,
        "update_feedback_status" => feedback::update_feedback_status(body, &ctx, pool).await,
        "claim_feedback" => feedback::claim_feedback(body, &ctx, pool).await,
        "abandon_feedback" => feedback::abandon_feedback(body, &ctx, pool).await,
        "resolve_feedback" => feedback::resolve_feedback(body, &ctx, pool).await,
        "resolve_beta_application" => feedback::resolve_beta_application(body, &ctx, pool).await,
        "add_collaborator" => feedback::add_collaborator(body, &ctx, pool).await,
        "poll_collab_requests" => feedback::poll_collab_requests(body, &ctx, pool).await,
        "respond_collab_request" => feedback::respond_collab_request(body, &ctx, pool).await,
        "poll_admin_notifications" => feedback::poll_admin_notifications(body, &ctx, pool).await,
        "mark_notifications_read" => feedback::mark_notifications_read(body, &ctx, pool).await,
        "collaborator_complete" => feedback::collaborator_complete(body, &ctx, pool).await,
        "create_feedback" => feedback::create_feedback(body, &ctx, pool).await,
        "feedback_admin_stats" => feedback::feedback_admin_stats(body, &ctx, pool).await,
        "get_feedback_limit" => feedback::get_feedback_limit(body, &ctx, pool).await,
        "update_feedback_limit" => feedback::update_feedback_limit(body, &ctx, pool).await,
        "batch_delete_feedback" => feedback::batch_delete_feedback(body, &ctx, pool).await,
        "list_recycle_bin" => feedback::list_recycle_bin(body, &ctx, pool).await,
        "restore_feedback" => feedback::restore_feedback(body, &ctx, pool).await,
        // source / prettyid
        "get_source_config" => source::get_source(body, &ctx, pool).await,
        "toggle_source" => source::toggle_source(body, &ctx, pool).await,
        // version / wallpaper / announcement
        // 注：旧版本表 app_versions 管理路径（list/add/update/change_status/delete_version）
        // 已删除；get_desktop_version 等桌面端路径与用户端读取路径保留。
        "get_desktop_version" => version::get_desktop_version(body, &ctx, pool).await,
        "save_desktop_version" => version::save_desktop_version(body, &ctx, pool).await,
        "upload_package" => version::upload_package(body, &ctx, pool).await,
        "delete_desktop_version" => version::delete_desktop_version(body, &ctx, pool).await,
        "list_beta_testers" => version::list_beta_testers(body, &ctx, pool).await,
        "set_beta_lock_enabled" => version::set_beta_lock_enabled(body, &ctx, pool).await,
        "get_beta_tester_detail" => version::get_beta_tester_detail(body, &ctx, pool).await,
        "add_beta_tester" => version::add_beta_tester(body, &ctx, pool).await,
        "delete_beta_tester" => version::delete_beta_tester(body, &ctx, pool).await,
        "update_beta_tester_note" => version::update_beta_tester_note(body, &ctx, pool).await,
        "add_wallpaper" => wallpaper::add_wallpaper(body, &ctx, pool).await,
        "list_wallpapers" => wallpaper::list_wallpapers(body, &ctx, pool).await,
        "delete_wallpaper" => wallpaper::delete_wallpaper(body, &ctx, pool).await,
        "change_wallpaper_status" => wallpaper::change_wallpaper_status(body, &ctx, pool).await,
        "get_wallpaper_upload_limit" => wallpaper::get_wallpaper_upload_limit(body, &ctx, pool).await,
        "update_wallpaper_upload_limit" => wallpaper::update_wallpaper_upload_limit(body, &ctx, pool).await,
        "list_wallpaper_account_limits" => wallpaper::list_wallpaper_account_limits(body, &ctx, pool).await,
        "save_wallpaper_account_limit" => wallpaper::save_wallpaper_account_limit(body, &ctx, pool).await,
        "delete_wallpaper_account_limit" => wallpaper::delete_wallpaper_account_limit(body, &ctx, pool).await,
        // theme（主题中心审核）
        "list_themes" => theme::list_themes(body, &ctx, pool).await,
        "change_theme_status" => theme::change_theme_status(body, &ctx, pool).await,
        "delete_theme" => theme::delete_theme(body, &ctx, pool).await,
        "add_announcement" => announcement::add(body, &ctx, pool).await,
        "update_announcement" => announcement::update(body, &ctx, pool).await,
        "delete_announcement" => announcement::delete(body, &ctx, pool).await,
        "toggle_announcement" => announcement::toggle(body, &ctx, pool).await,
        "list_announcements" => announcement::list(body, &ctx, pool).await,
        // fallback config（兜底行为配置：签名配置下发，无可执行代码）
        "get_fallback_config" => fallback::list(body, &ctx, pool).await,
        "save_fallback_module" => fallback::save(body, &ctx, pool).await,
        "delete_fallback_module" => fallback::delete(body, &ctx, pool).await,
        "toggle_fallback_config" => fallback::toggle(body, &ctx, pool).await,
        "get_fallback_signer_status" => fallback::signer_status(body, &ctx, pool).await,
        "switch_fallback_signer_key" => fallback::signer_switch(body, &ctx, pool).await,
        // audit (avatar / nickname / notification email)
        "list_audit_records" => audit::list_audit_records(body, &ctx, pool).await,
        "approve_avatar" => audit::approve_avatar(body, &ctx, pool).await,
        "reject_avatar" => audit::reject_avatar(body, &ctx, pool).await,
        "approve_nickname" => audit::approve_nickname(body, &ctx, pool).await,
        "reject_nickname" => audit::reject_nickname(body, &ctx, pool).await,
        "get_audit_external_config" => audit::get_audit_external_config(body, &ctx, pool).await,
        "save_audit_external_config" => audit::save_audit_external_config(body, &ctx, pool).await,
        "test_audit_external_config" => audit::test_audit_external_config(body, &ctx, pool).await,
        "get_banned_words_config" => audit::get_banned_words_config(body, &ctx, pool).await,
        "save_banned_words_config" => audit::save_banned_words_config(body, &ctx, pool).await,
        "test_banned_words" => audit::test_banned_words(body, &ctx, pool).await,
        "list_notification_emails" => email::list_notification_emails(body, &ctx, pool).await,
        "add_notification_email" => email::add_notification_email(body, &ctx, pool).await,
        "update_notification_email" => email::update_notification_email(body, &ctx, pool).await,
        "delete_notification_email" => email::delete_notification_email(body, &ctx, pool).await,
        "toggle_notification_email" => email::toggle_notification_email(body, &ctx, pool).await,
        "test_notification_email" => email::test_notification_email(body, &ctx, pool).await,
        "import_admin_emails" => email::import_admin_emails(body, &ctx, pool).await,
        "get_notification_modules" => email::get_notification_modules(body, &ctx, pool).await,
        "update_notification_modules" => email::update_notification_modules(body, &ctx, pool).await,
        // email API config
        // 注：邮箱测试用户管理（email_users_*，email_test_users/email_test_logs/email_test_codes 表）
        // 已删除；email_test_* 表保留（只标注，无写入方属可接受状态）。
        "get_email_config" => email::get_email_config(body, &ctx, pool).await,
        "update_email_config" => email::update_email_config(body, &ctx, pool).await,
        "test_email_config" => email::test_email_config(body, &ctx, pool).await,
        // comm tool (HTTP / SSE / WebSocket)
        "comm_get_status" => commtool::comm_get_status(body, &ctx, pool).await,
        "comm_service_config" => commtool::comm_service_config(body, &ctx, pool).await,
        "comm_http_logs" => commtool::comm_http_logs(body, &ctx, pool).await,
        "comm_http_clear" => commtool::comm_http_clear(body, &ctx, pool).await,
        "comm_http_client" => commtool::comm_http_client(body, &ctx, pool).await,
        "comm_sse_push" => commtool::comm_sse_push(body, &ctx, pool).await,
        "comm_ws_server_list" => commtool::comm_ws_server_list(body, &ctx, pool).await,
        "comm_ws_server_send" => commtool::comm_ws_server_send(body, &ctx, pool).await,
        "comm_ws_server_broadcast" => commtool::comm_ws_server_broadcast(body, &ctx, pool).await,
        "comm_ws_client_connect" => commtool::comm_ws_client_connect(body, &ctx, pool).await,
        "comm_ws_client_send" => commtool::comm_ws_client_send(body, &ctx, pool).await,
        "comm_ws_client_disconnect" => commtool::comm_ws_client_disconnect(body, &ctx, pool).await,
        "comm_ws_client_logs" => commtool::comm_ws_client_logs(body, &ctx, pool).await,
        "comm_ws_clear" => commtool::comm_ws_clear(body, &ctx, pool).await,
        // ws client 自动重连配置 + 连接鉴权
        "comm_ws_client_config" => commtool::comm_ws_client_config(body, &ctx, pool).await,
        "comm_ws_client_save_config" => commtool::comm_ws_client_save_config(body, &ctx, pool).await,
        "comm_auth_config" => commtool::comm_auth_config(body, &ctx, pool).await,
        "comm_auth_save_config" => commtool::comm_auth_save_config(body, &ctx, pool).await,
        // 外部客户端管理
        "comm_client_list" => commtool::comm_client_list(body, &ctx, pool).await,
        "comm_client_add" => commtool::comm_client_add(body, &ctx, pool).await,
        "comm_client_delete" => commtool::comm_client_delete(body, &ctx, pool).await,
        "comm_client_toggle" => commtool::comm_client_toggle(body, &ctx, pool).await,
        // webhook notification
        "get_webhook_config" => commtool::get_webhook_config(body, &ctx, pool).await,
        "save_webhook_config" => commtool::save_webhook_config(body, &ctx, pool).await,
        "test_webhook" => commtool::test_webhook(body, &ctx, pool).await,
        // captcha config（get/save_turnstile_config 为旧名，已删除）
        "get_captcha_config" => turnstile::get_captcha_config(body, &ctx, pool).await,
        "save_captcha_config" => turnstile::save_captcha_config(body, &ctx, pool).await,
        // playlist
        "delete_user_playlist" => playlist::delete_user_playlist(body, &ctx, pool).await,
        "delete_empty_favorite_playlists" => playlist::delete_empty_favorite_playlists(body, &ctx, pool).await,
        // proxy
        "proxy_api_test" => proxy::proxy_api_test(body, &ctx, pool).await,
        _ => err(404, "未知操作"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> crate::config::Config {
        crate::config::Config {
            db_host: "127.0.0.1".into(),
            db_port: 3306,
            db_name: "test".into(),
            db_user: "root".into(),
            db_pass: "".into(),
            db_charset: "utf8mb4".into(),
            api_secret: "test_secret".into(),
            api_secret_previous: None,
            api_secret_previous_expires_at: None,
            api_timestamp_tolerance: 300,
            allowed_client_channels: crate::config::default_allowed_client_channels(),
            admin_username: "admin".into(),
            admin_password: "admin".into(),
            listen_addr: "0.0.0.0:0".into(),
            jwt_secret: "test_jwt_secret_key".into(),
            email_api_primary: "http://localhost/a".into(),
            email_api_backup: "http://localhost/b".into(),
            email_sender: "test@localhost".into(),
            email_password: "pass".into(),
            captcha_secret: "".into(),
            turnstile_secret: "".into(),
            hcaptcha_secret: "".into(),
            local_debug_no_db: false,
            static_dir: "../admin-web/dist".into(),
            public_base_url: "".into(),
            admin_base_url: "".into(),
            share_base_url: "".into(),
            pow_required: false,
            pow_difficulty: 20,
            require_user_token: false,
            trust_proxy: true,
            cors_origins: Vec::new(),
            qq_app_key: String::new(),
            thunder_client_secret: String::new(),
            fallback: crate::config::FallbackSection::default(),
        }
    }

    #[test]
    fn admin_jwt_round_trip_uses_crypto_provider() {
        let cfg = test_config();
        let token = sign_token(&cfg, 7, "tester", "super_admin");
        assert!(!token.is_empty(), "sign_token 不应返回空串");
        let rt = tokio::runtime::Runtime::new().unwrap();
        let header = format!("Bearer {}", token);
        let claims = rt
            .block_on(verify_token(&cfg, Some(&header), None))
            .expect("admin JWT 应可正常验签");
        assert_eq!(claims.sub, 7);
        assert_eq!(claims.username, "tester");
        assert_eq!(claims.role, "super_admin");
    }

    #[test]
    fn super_admin_only_actions_blocked_for_lower_roles() {
        for action in SUPER_ADMIN_ONLY_ACTIONS {
            assert!(role_allowed("super_admin", action), "super_admin 应可执行 {action}");
            for role in ["admin", "admin2", "guest"] {
                assert!(!role_allowed(role, action), "{role} 不应可执行 {action}");
            }
        }
        // 原 handler 内已有超管校验的关键动作必须全部收录，杜绝分级口径不一致
        for must in [
            "upload_package", "save_desktop_version", "restore_backup", "import_db",
            "save_server_config_file", "switch_fallback_signer_key", "set_user_password",
            "change_user_email", "add_admin", "delete_admin", "proxy_api_test",
        ] {
            assert!(SUPER_ADMIN_ONLY_ACTIONS.contains(&must), "缺少动作 {must}");
        }
    }

    #[test]
    fn admin_retains_user_content_feedback_management() {
        for action in [
            "get_users", "toggle_user_status", "add_user", "change_user_nickname",
            "add_wallpaper", "change_theme_status", "add_announcement",
            "update_feedback_status", "resolve_feedback", "approve_avatar",
        ] {
            assert!(role_allowed("admin", action), "admin 应保留日常管理动作 {action}");
        }
        // 二级管理不得写人机验证密钥
        assert!(!role_allowed("admin2", "save_captcha_config"));
        assert!(role_allowed("admin2", "update_feedback_status"));
    }

    #[test]
    fn blind_f1_f3_privacy_actions_and_guest_masking() {
        for action in USER_PRIVACY_ACTIONS {
            assert!(role_allowed("admin", action), "admin 应可看 {action}");
            assert!(role_allowed("super_admin", action));
            assert!(!role_allowed("admin2", action), "admin2 不应看隐私 {action}");
            assert!(!role_allowed("guest", action), "guest 不应看隐私 {action}");
            assert!(!is_read_action(action));
        }
        assert!(role_allowed("guest", "list_banned_devices"));
        assert!(role_allowed("guest", "get_users"));

        let masked = mask_sensitive(
            "guest",
            vec![json!({
                "id": 42, "ciyuanxi_id": "abcd123456", "ip": "1.2.3.4",
                "email": "a@b.com", "last_device_id": "dev-secret-123"
            })],
        );
        let row = &masked[0];
        assert_eq!(row["id"], 42);
        assert_eq!(row["ciyuanxi_id"], "ab***56");
        assert_eq!(row["ip"], "");
        assert_eq!(row["email"], "");
        assert_eq!(row["last_device_id"], "");
        // 非 guest 不脱敏
        let admin_rows = mask_sensitive("admin", vec![json!({"ciyuanxi_id": "abcd123456"})]);
        assert_eq!(admin_rows[0]["ciyuanxi_id"], "abcd123456");
        assert_eq!(mask_identifier("abc"), "***");
        assert_eq!(mask_identifier(""), "");
    }

    #[test]
    fn role_allowed_fail_closed_for_unknown_roles() {
        // 盲测 R3 F-1：不再是「非 guest/admin2 一律 true」的 fail-open
        for bad_role in ["", "unknown", "content_editor", "ADMIN", "superadmin", "root", "guest2"] {
            assert!(!role_allowed(bad_role, "dashboard_stats"), "未知角色 {bad_role:?} 不应获得只读权限");
            assert!(!role_allowed(bad_role, "get_users"));
            assert!(!role_allowed(bad_role, "add_admin"));
            assert!(!role_allowed(bad_role, "restore_backup"));
            assert!(!role_allowed(bad_role, "get_server_config_file"));
        }
        // 合法角色仍按白名单工作
        assert!(role_allowed("super_admin", "restore_backup"));
        assert!(role_allowed("admin", "get_users"));
        assert!(!role_allowed("admin", "restore_backup"));
        assert!(role_allowed("guest", "dashboard_stats"));
        assert!(role_allowed("admin2", "approve_avatar"));
    }
}
