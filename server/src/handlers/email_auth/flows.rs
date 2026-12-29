use super::*;

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

// 验证码/登录爆破防护阈值：复用 auth_rate_limits 表（ip 固定存 '' 作账号级计数行，跨 IP 共享）
const VERIFY_LOCK_THRESHOLD: i64 = 5;
const VERIFY_LOCK_MINUTES: i64 = 15;
const VERIFY_FAILURE_WINDOW_MINUTES: i64 = 15;
const CODE_INVALID_MSG: &str = "验证码不正确或已过期";

async fn rate_limit_locked(action: &str, email: &str, pool: &MySqlPool) -> bool {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM auth_rate_limits WHERE action = ? AND identifier = ? AND ip = '' AND locked_until IS NOT NULL AND locked_until > NOW()",
    )
    .bind(action)
    .bind(email.trim().to_lowercase())
    .fetch_one(pool)
    .await
    .unwrap_or(0)
        > 0
}

async fn record_rate_failure(action: &str, email: &str, pool: &MySqlPool) {
    let key = email.trim().to_lowercase();
    let current: i64 = sqlx::query_scalar(
        "SELECT failed_count FROM auth_rate_limits WHERE action = ? AND identifier = ? AND ip = '' AND updated_at > DATE_SUB(NOW(), INTERVAL ? MINUTE) LIMIT 1",
    )
    .bind(action)
    .bind(&key)
    .bind(VERIFY_FAILURE_WINDOW_MINUTES)
    .fetch_one(pool)
    .await
    .unwrap_or(0);
    let next = current + 1;
    let lock = if next >= VERIFY_LOCK_THRESHOLD { 1 } else { 0 };
    let _ = sqlx::query(
        "INSERT INTO auth_rate_limits (action, identifier, ip, failed_count, locked_until, last_failed_at)
         VALUES (?, ?, '', ?, IF(? = 1, DATE_ADD(NOW(), INTERVAL ? MINUTE), NULL), NOW())
         ON DUPLICATE KEY UPDATE failed_count = VALUES(failed_count), locked_until = VALUES(locked_until), last_failed_at = NOW()",
    )
    .bind(action)
    .bind(&key)
    .bind(next)
    .bind(lock)
    .bind(VERIFY_LOCK_MINUTES)
    .execute(pool)
    .await;
}

async fn clear_rate_failures(action: &str, email: &str, pool: &MySqlPool) {
    let _ = sqlx::query("DELETE FROM auth_rate_limits WHERE action = ? AND identifier = ?")
        .bind(action)
        .bind(email.trim().to_lowercase())
        .execute(pool)
        .await;
}

// V-06（渗透修复）：send_code IP 级频控（内存版，重启清零可接受——目标是给
// 轰炸行为加门槛）。每小时 ≤10 条、每天 ≤50 条，先于验证码/Turnstile 校验执行，
// 同时保护邮件服务商配额与 Turnstile 校验额度。
const EMAIL_IP_HOURLY_LIMIT: usize = 10;
const EMAIL_IP_DAILY_LIMIT: usize = 50;
// 单邮箱 24h 发送上限：防分布式换 IP 轰炸同一收件人
const EMAIL_ADDRESS_DAILY_LIMIT: i64 = 10;

fn email_ip_history() -> &'static Mutex<HashMap<String, Vec<i64>>> {
    static HISTORY: OnceLock<Mutex<HashMap<String, Vec<i64>>>> = OnceLock::new();
    HISTORY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn check_email_ip_quota(ip: &str) -> Result<(), &'static str> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut map = email_ip_history().lock().unwrap_or_else(|p| p.into_inner());
    if map.len() > 10_000 {
        // 防表膨胀：只保留近 24h 有记录的 IP
        map.retain(|_, stamps| stamps.last().is_some_and(|t| now - t < 86_400));
    }
    let stamps = map.entry(ip.to_string()).or_default();
    stamps.retain(|t| now - t < 86_400);
    if stamps.iter().filter(|&&t| now - t < 3_600).count() >= EMAIL_IP_HOURLY_LIMIT {
        return Err("发送过于频繁，请一小时后再试");
    }
    if stamps.len() >= EMAIL_IP_DAILY_LIMIT {
        return Err("今日发送次数已达上限，请明日再试");
    }
    stamps.push(now);
    Ok(())
}

pub async fn send_code(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let email = str_of(&data, "email").trim().to_string();
    if let Err(reason) = check_email_ip_quota(&ctx.client_ip) {
        return ctx.json(429, reason, Option::<serde_json::Value>::None);
    }

    // V-05 加固：PoW 工作量证明先行校验（email_* 端点从未随客户端发布，强制无兼容影响）
    if let Some(resp) = crate::handlers::auth::require_pow(&data, &ctx, pool).await {
        return resp;
    }

    // V-05：人机验证统一走 require_captcha——供应商验证码（Turnstile）启用时校验
    // 其 token，未启用时强制内置数学验证码（IP 绑定 + 一次性消费）。
    // 本组 email_* 端点从未随客户端发布，加守卫无兼容影响。
    if let Some(resp) = crate::handlers::auth::require_captcha(&data, &ctx, pool, "auth").await {
        return resp;
    }

    if email.is_empty() || !is_valid_email(&email) {
        return ctx.err(400, "邮箱地址格式不正确");
    }

    let recent = sqlx::query(
        "SELECT id FROM email_test_codes WHERE email = ? AND created_at > DATE_SUB(NOW(), INTERVAL 60 SECOND) ORDER BY id DESC LIMIT 1",
    )
    .bind(&email)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    if recent.is_some() {
        return ctx.err(400, "发送过于频繁，请 60 秒后再试");
    }

    let daily_cnt: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM email_test_codes WHERE email = ? AND created_at > DATE_SUB(NOW(), INTERVAL 24 HOUR)",
    )
    .bind(&email)
    .fetch_one(pool)
    .await
    .unwrap_or(0);
    if daily_cnt >= EMAIL_ADDRESS_DAILY_LIMIT {
        return ctx.err(429, "该邮箱今日验证码发送次数已达上限");
    }

    let code = format!("{:06}", random_int(0, 999999));
    let code_digest = crate::handlers::auth::email_code_digest(&ctx.config.jwt_secret, &code);

    // 新码下发即作废同邮箱全部旧码：任一时刻只有一个有效码，缩小爆破窗口
    let _ = sqlx::query("UPDATE email_test_codes SET used = 1 WHERE email = ? AND used = 0")
        .bind(&email)
        .execute(pool)
        .await;

    let _ = sqlx::query(
        "INSERT INTO email_test_codes (email, code, type, expired_at) VALUES (?, ?, 'register', DATE_ADD(NOW(), INTERVAL 5 MINUTE))",
    )
    .bind(&email)
    .bind(&code_digest)
    .execute(pool)
    .await;

    let title = "【弦予】您的邮箱验证码";
    let context = format!(
        "您正在进行弦予测试系统的注册/登录操作。\n\n您的验证码是：{}\n\n验证码 5 分钟内有效，请勿泄露给他人。\n\n—— 弦予邮箱注册登录测试系统",
        code
    );

    match call_email_api(&ctx.config, pool, title, &context, &email).await {
        Ok(()) => ctx.ok("验证码已发送，请查收邮件", Value::Null),
        Err(e) => {
            eprintln!("[email_auth] send_code 发送失败: {}", e);
            ctx.err(500, "邮件发送失败，请稍后重试")
        }
    }
}

pub async fn register(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let email = str_of(&data, "email").trim().to_string();
    let code = str_of(&data, "code").trim().to_string();
    let password = str_of(&data, "password");
    let password2 = str_of(&data, "password2");
    let nickname = str_of(&data, "nickname").trim().to_string();

    // V-05 加固：PoW 先行（email_* 端点强制，见 send_code 注释）
    if let Some(resp) = crate::handlers::auth::require_pow(&data, &ctx, pool).await {
        return resp;
    }

    // V-05：与 send_code 同一守卫（见 send_code 注释）
    if let Some(resp) = crate::handlers::auth::require_captcha(&data, &ctx, pool, "auth").await {
        return resp;
    }

    if email.is_empty() || !is_valid_email(&email) {
        return ctx.err(400, "请输入合法的邮箱地址");
    }
    if code.is_empty() {
        return ctx.err(400, "请输入邮箱验证码");
    }
    if password.len() < 6 || password.len() > 32 {
        return ctx.err(400, "密码长度需为 6-32 位");
    }
    if password != password2 {
        return ctx.err(400, "两次输入的密码不一致");
    }

    if rate_limit_locked("email_code_verify", &email, pool).await {
        return ctx.err(429, "验证码错误次数过多，请 15 分钟后再试");
    }

    let code_digest = crate::handlers::auth::email_code_digest(&ctx.config.jwt_secret, &code);
    let code_row = sqlx::query(
        "SELECT id FROM email_test_codes WHERE email = ? AND code = ? AND used = 0 AND expired_at > NOW() ORDER BY id DESC LIMIT 1",
    )
    .bind(&email)
    .bind(&code_digest)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    let Some(code_row) = code_row else {
        record_rate_failure("email_code_verify", &email, pool).await;
        return ctx.err(400, "验证码不正确或已过期");
    };
    let code_id: i64 = code_row.try_get("id").unwrap_or(0);

    // 原子消费验证码：并发请求只有一个能把 used 从 0 改为 1
    let consumed = sqlx::query("UPDATE email_test_codes SET used = 1 WHERE id = ? AND used = 0")
        .bind(code_id)
        .execute(pool)
        .await;
    if !matches!(consumed, Ok(r) if r.rows_affected() == 1) {
        return ctx.err(400, "验证码不正确或已过期");
    }

    let existing = sqlx::query("SELECT id FROM email_test_users WHERE email = ?")
        .bind(&email)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    if existing.is_some() {
        // V-07（渗透修复）：不再区分「邮箱已注册」与「验证码无效」，统一模糊话术
        // 防邮箱枚举；真实原因仅记录服务端日志
        eprintln!("[email_auth] register 拒绝（防枚举，响应已统一）：邮箱已注册 len={}", email.len());
        return ctx.err(400, "注册失败，请检查验证码与填写信息后重试");
    }

    let hash = match bcrypt::hash(&password, 10) {
        Ok(h) => h,
        Err(_) => return ctx.err(500, "密码加密失败"),
    };

    let ins = sqlx::query("INSERT INTO email_test_users (email, password, nickname) VALUES (?, ?, ?)")
        .bind(&email)
        .bind(&hash)
        .bind(&nickname)
        .execute(pool)
        .await;

    match ins {
        Ok(result) => {
            let uid = result.last_insert_id() as i64;
            clear_rate_failures("email_code_verify", &email, pool).await;
            log_action(pool, uid, &email, "register", &ctx.client_ip).await;

            ctx.ok("注册成功", Value::Null)
        }
        Err(_) => ctx.err(500, "注册失败，请稍后重试"),
    }
}

pub async fn login(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let email = str_of(&data, "email").trim().to_string();
    let password = str_of(&data, "password");

    // V-05 加固：PoW 先行（email_* 端点强制，见 send_code 注释）
    if let Some(resp) = crate::handlers::auth::require_pow(&data, &ctx, pool).await {
        return resp;
    }

    // V-05：与 send_code 同一守卫（见 send_code 注释）
    if let Some(resp) = crate::handlers::auth::require_captcha(&data, &ctx, pool, "auth").await {
        return resp;
    }

    if email.is_empty() || password.is_empty() {
        return ctx.err(400, "请输入邮箱和密码");
    }

    if rate_limit_locked("email_login", &email, pool).await {
        return ctx.err(429, "登录失败次数过多，请 15 分钟后再试");
    }

    let row = sqlx::query("SELECT id, email, password, nickname, status FROM email_test_users WHERE email = ?")
        .bind(&email)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();

    let Some(row) = row else {
        record_rate_failure("email_login", &email, pool).await;
        return ctx.err(400, "邮箱或密码不正确");
    };

    let hash: String = row.try_get("password").unwrap_or_default();
    if !bcrypt::verify(&password, &hash).unwrap_or(false) {
        record_rate_failure("email_login", &email, pool).await;
        return ctx.err(400, "邮箱或密码不正确");
    }

    let status: i64 = row.try_get("status").unwrap_or(1);
    if status == 0 {
        return ctx.err(403, "账号已被禁用，请联系管理员");
    }

    let login_device_id = str_of(&data, "device_id").trim().to_string();
    if !login_device_id.is_empty() {
        let banned = sqlx::query("SELECT reason FROM banned_devices WHERE device_id = ? LIMIT 1")
            .bind(&login_device_id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
        if let Some(row) = banned {
            let reason: String = row.try_get::<String, _>("reason").unwrap_or_default();
            let reason = reason.trim();
            if reason.is_empty() {
                return ctx.err(403, "该设备已被封禁，请联系管理员");
            }
            return ctx.err(403, &format!("该设备已被封禁，原因：{}。如有疑问请联系管理员", reason));
        }
    }

    let uid: i64 = row.try_get("id").unwrap_or(0);
    let user_email: String = row.try_get("email").unwrap_or_default();
    let nickname: String = row.try_get("nickname").unwrap_or_default();

    let _ = sqlx::query("UPDATE email_test_users SET last_login = NOW() WHERE id = ?")
        .bind(uid)
        .execute(pool)
        .await;

    clear_rate_failures("email_login", &email, pool).await;
    log_action(pool, uid, &user_email, "login", &ctx.client_ip).await;

    let token = sign_email_token(&ctx.config, uid, &user_email);

    ctx.ok(
        "登录成功",
        json!({
            "token": token,
            "user": {
                "id": uid,
                "email": user_email,
                "nickname": nickname,
            }
        }),
    )
}

pub async fn reset_password(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let email = str_of(&data, "email").trim().to_string();
    let code = str_of(&data, "code").trim().to_string();
    let password = str_of(&data, "password");
    let password2 = str_of(&data, "password2");

    // V-05 加固：PoW 先行（email_* 端点强制，见 send_code 注释）
    if let Some(resp) = crate::handlers::auth::require_pow(&data, &ctx, pool).await {
        return resp;
    }

    // V-05：与 send_code 同一守卫（见 send_code 注释）
    if let Some(resp) = crate::handlers::auth::require_captcha(&data, &ctx, pool, "auth").await {
        return resp;
    }

    if email.is_empty() || !is_valid_email(&email) {
        return ctx.err(400, "请输入合法的邮箱地址");
    }
    if code.is_empty() {
        return ctx.err(400, "请输入邮箱验证码");
    }
    if password.len() < 6 || password.len() > 32 {
        return ctx.err(400, "密码长度需为 6-32 位");
    }
    if password != password2 {
        return ctx.err(400, "两次输入的密码不一致");
    }

    if rate_limit_locked("email_code_verify", &email, pool).await {
        return ctx.err(429, "验证码错误次数过多，请 15 分钟后再试");
    }

    let code_digest = crate::handlers::auth::email_code_digest(&ctx.config.jwt_secret, &code);
    let code_row = sqlx::query(
        "SELECT id FROM email_test_codes WHERE email = ? AND code = ? AND used = 0 AND expired_at > NOW() ORDER BY id DESC LIMIT 1",
    )
    .bind(&email)
    .bind(&code_digest)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    let Some(code_row) = code_row else {
        record_rate_failure("email_code_verify", &email, pool).await;
        return ctx.err(400, CODE_INVALID_MSG);
    };
    let code_id: i64 = code_row.try_get("id").unwrap_or(0);

    // 原子消费验证码后再重置密码，杜绝同一验证码并发重置两次
    let consumed = sqlx::query("UPDATE email_test_codes SET used = 1 WHERE id = ? AND used = 0")
        .bind(code_id)
        .execute(pool)
        .await;
    if !matches!(consumed, Ok(r) if r.rows_affected() == 1) {
        return ctx.err(400, "验证码不正确或已过期");
    }

    let user_row = sqlx::query("SELECT id FROM email_test_users WHERE email = ?")
        .bind(&email)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    let Some(user_row) = user_row else {
        // 盲测 F-4：即便走到已消费码后的极端边界（如期间账号被删），也统一回验证码错误话术，不暴露注册状态
        eprintln!("[email_auth] reset_password 有效码对应的邮箱用户不存在（已统一响应）");
        return ctx.err(400, CODE_INVALID_MSG);
    };
    let user_id: i64 = user_row.try_get("id").unwrap_or(0);

    let hash = match bcrypt::hash(&password, 10) {
        Ok(h) => h,
        Err(_) => return ctx.err(500, "密码加密失败"),
    };
    let _ = sqlx::query("UPDATE email_test_users SET password = ? WHERE id = ?")
        .bind(&hash)
        .bind(user_id)
        .execute(pool)
        .await;

    clear_rate_failures("email_code_verify", &email, pool).await;
    log_action(pool, user_id, &email, "reset_password", &ctx.client_ip).await;

    ctx.ok("密码已重置成功", Value::Null)
}

pub async fn get_profile(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let token = str_of(&data, "token");

    let claims = match verify_email_token(&ctx.config, &token) {
        Some(c) => c,
        None => return ctx.err(401, "未登录或登录已过期"),
    };

    let row = sqlx::query(
        "SELECT id, email, nickname, status, created_at, last_login FROM email_test_users WHERE id = ?",
    )
    .bind(claims.sub)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    let Some(row) = row else {
        return ctx.err(404, "用户不存在");
    };

    let status: i64 = row.try_get("status").unwrap_or(1);
    if status == 0 {
        return ctx.err(403, "账号已被禁用");
    }

    let logs = sqlx::query(
        "SELECT action, detail, created_at FROM email_test_logs WHERE user_id = ? ORDER BY id DESC LIMIT 8",
    )
    .bind(claims.sub)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let logs_arr: Vec<Value> = logs
        .iter()
        .map(|r| {
            json!({
                "action": r.try_get::<String, _>("action").unwrap_or_default(),
                "detail": r.try_get::<String, _>("detail").unwrap_or_default(),
                "created_at": r.try_get::<String, _>("created_at").unwrap_or_default(),
            })
        })
        .collect();

    ctx.ok(
        "",
        json!({
            "id": row.try_get::<i64, _>("id").unwrap_or(0),
            "email": row.try_get::<String, _>("email").unwrap_or_default(),
            "nickname": row.try_get::<String, _>("nickname").unwrap_or_default(),
            "status": status,
            "created_at": row.try_get::<String, _>("created_at").unwrap_or_default(),
            "last_login": row.try_get::<Option<String>, _>("last_login").ok().flatten().unwrap_or_default(),
            "logs": logs_arr,
        }),
    )
}

// ============================================================
//  单元测试
// ============================================================
