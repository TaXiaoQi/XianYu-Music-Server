use axum::response::Response;
use serde_json::json;
use sqlx::MySqlPool;
use sqlx::Row;

use super::{err, log_operation, ok, AdminCtx};
use crate::handlers::helpers::{int_of, parse_body, str_of, validate_ciyuanxi_id};

pub async fn change_ciyuanxi_id(body: &str, ctx: &AdminCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let user_id = int_of(&data, "user_id");
    let new_id = str_of(&data, "new_ciyuanxi_id").trim().to_string();
    if user_id <= 0 {
        return err(400, "用户参数错误");
    }
    if new_id.is_empty() {
        return err(400, "请输入弦予号");
    }
    if let Err(msg) = validate_ciyuanxi_id(&new_id) {
        return err(400, msg);
    }
    let check = sqlx::query("SELECT id FROM app_users WHERE ciyuanxi_id = ? AND id != ? LIMIT 1")
        .bind(&new_id).bind(user_id).fetch_optional(pool).await.ok().flatten();
    if check.is_some() {
        return err(400, "该弦予号已被其他用户使用");
    }
    let pretty = sqlx::query("SELECT id, assigned_user_id FROM ciyuanxi_pretty_ids WHERE ciyuanxi_id = ? LIMIT 1")
        .bind(&new_id).fetch_optional(pool).await.ok().flatten();
    if let Some(p) = pretty {
        let assigned: Option<i64> = p.try_get("assigned_user_id").ok();
        if assigned.unwrap_or(0) != user_id {
            return err(400, "该号码为靓号，请通过靓号管理分配");
        }
    }
    let u = sqlx::query("SELECT ciyuanxi_id FROM app_users WHERE id = ? LIMIT 1").bind(user_id).fetch_optional(pool).await.ok().flatten();
    let Some(u) = u else {
        return err(404, "用户不存在");
    };
    let old_id: String = u.try_get("ciyuanxi_id").unwrap_or_default();
    if old_id == new_id {
        return ok("修改成功", json!({ "old_id": old_id, "new_id": new_id }));
    }
    // 事务内同步迁移所有以 ciyuanxi_id 关联的业务数据（歌单/收藏/插件快照、设置、听歌统计、反馈等）
    let mut tx = match pool.begin().await {
        Ok(t) => t,
        Err(_) => return err(500, "服务器错误"),
    };
    if !old_id.is_empty() {
        let _ = sqlx::query("UPDATE ciyuanxi_pretty_ids SET assigned_user_id = 0, assigned_at = NULL WHERE ciyuanxi_id = ? AND assigned_user_id = ?")
            .bind(&old_id).bind(user_id.to_string()).execute(&mut *tx).await;
    }
    // 动态发现所有含 ciyuanxi_id 列的业务表（排除用户表本身与靓号池）
    let ref_tables: Vec<(String, String)> = match sqlx::query_as(
        "SELECT TABLE_NAME, COLUMN_NAME FROM information_schema.COLUMNS \
         WHERE TABLE_SCHEMA = DATABASE() AND COLUMN_NAME = 'ciyuanxi_id' \
           AND TABLE_NAME NOT IN ('app_users', 'ciyuanxi_pretty_ids')",
    )
    .fetch_all(&mut *tx)
    .await
    {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("读取弦予号关联表失败: {e}");
            return err(500, "读取用户关联数据失败");
        }
    };
    if !old_id.is_empty() {
        for (table, col) in &ref_tables {
            // 标识符来自 information_schema，仍只放行常规表名/列名字符，杜绝动态 SQL 注入面
            let ident_ok = |s: &str| !s.is_empty() && s.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
            if !ident_ok(table) || !ident_ok(col) {
                continue;
            }
            let t = table.as_str();
            let c = col.as_str();
            let sql = format!("UPDATE `{}` SET `{}` = ? WHERE `{}` = ?", t, c, c);
            if let Err(e) = sqlx::query(&sql).bind(&new_id).bind(&old_id).execute(&mut *tx).await {
                tracing::error!("迁移弦予号关联数据失败 {}.{}: {e}", t, c);
                return err(500, "迁移用户关联数据失败，请检查是否有旧数据占用该弦予号");
            }
        }
    }
    if let Err(e) = sqlx::query("UPDATE app_users SET ciyuanxi_id = ? WHERE id = ?")
        .bind(&new_id).bind(user_id).execute(&mut *tx).await
    {
        tracing::error!("更新弦予号失败: {e}");
        return err(500, "修改失败");
    }
    if tx.commit().await.is_err() {
        return err(500, "修改失败");
    }
    log_operation(pool, ctx, "修改弦予号", &format!("user_id={} {} -> {}", user_id, old_id, new_id), &format!("同步迁移 {} 张关联表", ref_tables.len())).await;
    ok("修改成功", json!({ "old_id": old_id, "new_id": new_id }))
}