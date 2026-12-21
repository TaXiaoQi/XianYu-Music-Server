use serde_json::{json, Value};
use sqlx::MySqlPool;

use super::AdminCtx;
use crate::feedback_media::{feedback_stem, save_feedback_attachment, MAX_FEEDBACK_ATTACHMENTS};

const DEFAULT_FEEDBACK_DAILY_LIMIT: i64 = 20;
pub(crate) const MAX_ADMIN_FEEDBACK_ATTACHMENTS: usize = MAX_FEEDBACK_ATTACHMENTS;

pub(crate) fn parse_collaborators(v: Option<&str>) -> Vec<String> {
    let s = v.unwrap_or("").trim();
    if s.is_empty() || s == "[]" {
        return Vec::new();
    }
    serde_json::from_str::<Vec<String>>(s).unwrap_or_default()
}

pub(crate) fn parse_completed_by(v: Option<&str>) -> Vec<Value> {
    let s = v.unwrap_or("").trim();
    if s.is_empty() || s == "[]" {
        return Vec::new();
    }
    serde_json::from_str::<Vec<Value>>(s).unwrap_or_default()
}

pub(crate) fn participants(assignee: &str, collaborators: &[String]) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    if !assignee.is_empty() {
        list.push(assignee.to_string());
    }
    for c in collaborators {
        if c != assignee && !list.contains(c) {
            list.push(c.clone());
        }
    }
    list
}

pub(crate) async fn push_admin_notification(pool: &MySqlPool, feedback_id: i64, to_admin: &str, from_admin: &str, ntype: &str, content: &str) {
    let _ = sqlx::query(
        "INSERT INTO feedback_admin_notifications (feedback_id, to_admin, from_admin, type, content) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(feedback_id)
    .bind(to_admin)
    .bind(from_admin)
    .bind(ntype)
    .bind(content)
    .execute(pool)
    .await;
}

pub(crate) fn admin_feedback_img_url(ctx: &AdminCtx, url: String) -> String {
    if url.starts_with("http://") || url.starts_with("https://") || url.is_empty() {
        return url;
    }
    let base = if !ctx.base_url.is_empty() {
        &ctx.base_url
    } else if !ctx.config.public_base_url.is_empty() {
        &ctx.config.public_base_url
    } else {
        return url;
    };
    format!("{}{}", base.trim_end_matches('/'), url)
}

pub(crate) fn save_admin_resolve_attachments(data: &Value, ctx: &AdminCtx) -> String {
    let arr = data.get("images").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    if arr.is_empty() {
        return json!(Vec::<String>::new()).to_string();
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut urls: Vec<String> = Vec::new();
    for (i, img_val) in arr.iter().enumerate() {
        if urls.len() >= MAX_ADMIN_FEEDBACK_ATTACHMENTS {
            break;
        }
        let data_url = img_val.as_str().unwrap_or("");
        if data_url.is_empty() {
            continue;
        }
        if data_url.starts_with("http://") || data_url.starts_with("https://") || data_url.starts_with('/') {
            urls.push(data_url.to_string());
            continue;
        }
        // 与客户端 submit_feedback 同口径：图片压 JPG，GIF/MP4 原样落盘（保留动画与视频封装）
        if let Some(url) = save_feedback_attachment(data_url, &feedback_stem("resolve", ts, i)) {
            urls.push(admin_feedback_img_url(ctx, url));
        }
    }
    json!(urls).to_string()
}

pub(crate) async fn read_feedback_daily_limit(pool: &MySqlPool) -> i64 {
    sqlx::query_scalar::<_, Option<String>>(
        "SELECT setting_value FROM server_settings WHERE setting_key = 'feedback_daily_limit' LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .flatten()
    .and_then(|v| v.trim().parse::<i64>().ok())
    .filter(|v| *v >= 0)
    .unwrap_or(DEFAULT_FEEDBACK_DAILY_LIMIT)
}
