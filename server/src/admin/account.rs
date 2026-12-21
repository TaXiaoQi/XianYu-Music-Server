use axum::response::Response;
use serde_json::json;
use sqlx::MySqlPool;
use sqlx::Row;

use super::{err, int_of, log_operation, ok, str_of, AdminCtx};

pub async fn upload_admin_avatar(body: &str, ctx: &AdminCtx, pool: &MySqlPool) -> Response {
    let data: serde_json::Value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
    let mut target_id = int_of(&data, "admin_id");
    if target_id <= 0 {
        target_id = ctx.id;
    }
    if ctx.role != "super_admin" && target_id != ctx.id {
        return err(403, "普通管理员只能上传自己的头像");
    }
    let image_b64 = str_of(&data, "image").to_string();
    if image_b64.is_empty() {
        return err(400, "请选择头像图片");
    }
    let b64 = if let Some(idx) = image_b64.find(',') {
        if image_b64.starts_with("data:") {
            &image_b64[idx + 1..]
        } else {
            &image_b64
        }
    } else {
        &image_b64
    };
    if b64.len() > 4 * 1024 * 1024 {
        return err(400, "图片数据过大");
    }
    use base64::Engine;
    let bytes = match base64::engine::general_purpose::STANDARD.decode(b64.trim()) {
        Ok(b) => b,
        Err(_) => return err(400, "无效的图片数据"),
    };
    let valid_ext = image::guess_format(&bytes)
        .map(|f| {
            matches!(
                f,
                image::ImageFormat::Jpeg
                    | image::ImageFormat::Png
                    | image::ImageFormat::WebP
                    | image::ImageFormat::Gif
            )
        })
        .unwrap_or(false);
    if !valid_ext {
        return err(400, "只允许上传 JPG/PNG/WEBP/GIF 图片");
    }
    let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM admin_users WHERE id = ?")
        .bind(target_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    if exists.is_none() {
        return err(404, "管理员不存在");
    }
    let dir = std::path::Path::new("uploads").join("admin_avatars");
    if std::fs::create_dir_all(&dir).is_err() {
        return err(500, "无法创建上传目录");
    }
    let target = dir.join(format!("{}.png", target_id));
    if !save_admin_avatar_png(&bytes, &target) {
        return err(500, "图片保存失败，请检查目录权限");
    }
    let relative = format!("/uploads/admin_avatars/{}.png", target_id);
    let full = if !ctx.base_url.is_empty() {
        format!("{}{}", ctx.base_url.trim_end_matches('/'), relative)
    } else if !ctx.config.public_base_url.is_empty() {
        format!("{}{}", ctx.config.public_base_url.trim_end_matches('/'), relative)
    } else {
        relative.clone()
    };
    let _ = sqlx::query("UPDATE admin_users SET avatar_url = ? WHERE id = ?")
        .bind(&full)
        .bind(target_id)
        .execute(pool)
        .await;
    log_operation(pool, ctx, "上传管理员头像", &format!("管理员ID:{}", target_id), &full).await;
    ok("头像已更新", json!({ "avatar_url": full }))
}

fn save_admin_avatar_png(bytes: &[u8], target: &std::path::Path) -> bool {
    use image::GenericImageView;
    let img = match image::load_from_memory(bytes) {
        Ok(i) => i,
        Err(_) => return false,
    };
    let (w, h) = img.dimensions();
    let max = 256u32;
    let (nw, nh) = if w > max || h > max {
        let scale = (max as f64 / w.max(h) as f64).min(1.0);
        (((w as f64 * scale) as u32).max(1), ((h as f64 * scale) as u32).max(1))
    } else {
        (w, h)
    };
    let resized = img.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3);
    let file = match std::fs::File::create(target) {
        Ok(f) => f,
        Err(_) => return false,
    };
    resized
        .write_to(&mut std::io::BufWriter::new(file), image::ImageFormat::Png)
        .is_ok()
}

pub async fn change_user_email(body: &str, ctx: &AdminCtx, pool: &MySqlPool) -> Response {
    let data: serde_json::Value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
    let user_id = int_of(&data, "user_id");
    let new_email = str_of(&data, "new_email").trim().to_string();
    if user_id <= 0 {
        return err(400, "用户参数错误");
    }
    if !new_email.is_empty() && !crate::admin::is_valid_email(&new_email) {
        return err(400, "邮箱格式不正确");
    }
    // app_users 的用户名字段已迁移为 nickname，这里只需要 email
    let user = sqlx::query("SELECT email FROM app_users WHERE id = ? LIMIT 1")
        .bind(user_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    let Some(user) = user else {
        return err(404, "用户不存在");
    };
    let old_email: String = user.try_get::<Option<String>, _>("email").ok().flatten().unwrap_or_default();
    let email_bind: Option<&str> = if new_email.is_empty() { None } else { Some(new_email.as_str()) };
    // 邮箱变更后原验证状态失效，需用户重新验证
    let updated = sqlx::query("UPDATE app_users SET email = ?, email_verified = 0 WHERE id = ?")
        .bind(email_bind)
        .bind(user_id)
        .execute(pool)
        .await;
    if let Err(e) = updated {
        { tracing::error!("修改失败: {e}"); return err(500, "修改失败"); }
    }
    let detail = format!("user_id={} {} -> {}", user_id, old_email, new_email);
    log_operation(pool, ctx, "修改用户邮箱", &detail, "").await;
    ok("修改成功", serde_json::json!({ "role": "普通成员" }))
}

pub async fn reset_listen_duration(body: &str, ctx: &AdminCtx, pool: &MySqlPool) -> Response {
    let data: serde_json::Value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
    let mut ciyuanxi_id = str_of(&data, "ciyuanxi_id").trim().to_string();
    let uid = int_of(&data, "user_id");
    // user_id 是数字，不能当字符串弦予号用；按 id 查库回填弦予号
    let mut target_id: i64 = 0;
    if ciyuanxi_id.is_empty() {
        if uid <= 0 {
            return err(400, "用户参数错误");
        }
        let row = sqlx::query_as::<_, (String,)>("SELECT COALESCE(ciyuanxi_id, '') FROM app_users WHERE id = ? LIMIT 1")
            .bind(uid)
            .fetch_optional(pool)
            .await;
        match row {
            Ok(Some((cid,))) => {
                if cid.trim().is_empty() {
                    target_id = uid;
                } else {
                    ciyuanxi_id = cid;
                }
            }
            Ok(None) => return err(404, "用户不存在"),
            Err(_) => return err(500, "服务器错误"),
        }
    }
    let reason = str_of(&data, "reason").trim().to_string();
    if reason.is_empty() {
        return err(400, "请填写清除原因");
    }
    let reset = if !ciyuanxi_id.is_empty() {
        sqlx::query("UPDATE app_users SET listen_duration = 0, unique_songs_count = 0, listen_stats_reset_at = NOW(), listen_stats_reset_reason = ?, listen_duration_offset = 0, unique_songs_offset = 0 WHERE ciyuanxi_id = ?")
            .bind(&reason)
            .bind(&ciyuanxi_id)
            .execute(pool)
            .await
    } else {
        sqlx::query("UPDATE app_users SET listen_duration = 0, unique_songs_count = 0, listen_stats_reset_at = NOW(), listen_stats_reset_reason = ?, listen_duration_offset = 0, unique_songs_offset = 0 WHERE id = ?")
            .bind(&reason)
            .bind(target_id)
            .execute(pool)
            .await
    };
    match reset {
        Ok(r) if r.rows_affected() > 0 => {}
        Ok(_) => return err(404, "用户不存在"),
        Err(_) => return err(500, "服务器错误"),
    }
    if !ciyuanxi_id.is_empty() {
        let _ = sqlx::query("DELETE FROM listen_daily_stats WHERE ciyuanxi_id = ?")
            .bind(&ciyuanxi_id)
            .execute(pool)
            .await;
    }
    log_operation(pool, ctx, "重置听歌时长", &format!("ciyuanxi_id={}, user_id={}, reason={}", ciyuanxi_id, target_id, reason), "").await;
    ok("重置成功", serde_json::Value::Null)
}
