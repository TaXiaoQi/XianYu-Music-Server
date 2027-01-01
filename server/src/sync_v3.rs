//! Sync V3：记录级增量同步（records + per-user monotonic seq + idempotent mutations）。
//! 设计目标：替代整域 JSON 快照整包上传/下载；空闲拉取零记录；每账号写入经
//! `sync_user_seq` 行锁串行化，冲突返回 409 让客户端合并重试。

use serde_json::{json, Value};
use sqlx::{MySql, MySqlPool, Row, Transaction};
use std::collections::{HashMap, HashSet};

pub const MAX_PULL_LIMIT: usize = 500;
pub const MAX_PUSH_MUTATIONS: usize = 100;
pub const MAX_RECORD_BYTES: usize = 4 * 1024 * 1024;
pub const TOMBSTONE_RETENTION_MS: i64 = 30 * 86_400 * 1000;

/// 允许的同步域（与客户端协议枚举一致）。
pub const DOMAINS: &[&str] = &[
    "favorites",
    "playlists",
    "playlist_songs",
    "plugins",
    "subscriptions",
    "settings",
    "history",
    "cloud_creds",
];

pub fn is_valid_domain(domain: &str) -> bool {
    DOMAINS.contains(&domain)
}

pub fn is_valid_record_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 191 && !id.contains('\u{0}')
}

pub fn now_ms_public() -> i64 {
    now_ms()
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn md5_hex(input: &str) -> String {
    format!("{:x}", md5::compute(input.as_bytes()))
}

pub async fn ensure_schema(pool: &MySqlPool) {
    let stmts = [
        "CREATE TABLE IF NOT EXISTS `sync_records` (\
         `user_id` varchar(64) NOT NULL, `domain` varchar(32) NOT NULL,\
         `record_id` varchar(191) NOT NULL, `seq` bigint(20) NOT NULL DEFAULT 0,\
         `rev` int(11) NOT NULL DEFAULT 0, `deleted` tinyint(1) NOT NULL DEFAULT 0,\
         `payload` longblob NOT NULL, `updated_ms` bigint(20) NOT NULL DEFAULT 0,\
         `writer_device` varchar(64) NOT NULL DEFAULT '',\
         PRIMARY KEY (`user_id`,`domain`,`record_id`),\
         KEY `idx_sync_pull` (`user_id`,`domain`,`seq`)\
         ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4",
        "CREATE TABLE IF NOT EXISTS `sync_user_seq` (\
         `user_id` varchar(64) NOT NULL, `seq` bigint(20) NOT NULL DEFAULT 0,\
         `updated_ms` bigint(20) NOT NULL DEFAULT 0,\
         PRIMARY KEY (`user_id`)\
         ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4",
        "CREATE TABLE IF NOT EXISTS `sync_mutations` (\
         `user_id` varchar(64) NOT NULL, `device_id` varchar(64) NOT NULL,\
         `mutation_id` varchar(64) NOT NULL, `result` mediumtext NOT NULL,\
         `created_ms` bigint(20) NOT NULL DEFAULT 0,\
         PRIMARY KEY (`user_id`,`device_id`,`mutation_id`),\
         KEY `idx_sync_mutations_created` (`created_ms`)\
         ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4",
    ];
    for s in stmts {
        if let Err(e) = sqlx::query(s).execute(pool).await {
            tracing::warn!("sync_v3 schema init failed: {}", e);
        }
    }
}

/// 在事务内锁定该账号的 seq 行（INSERT IGNORE + SELECT ... FOR UPDATE），
/// 与同账号其他写入事务串行化。
pub(crate) async fn lock_user_seq(
    tx: &mut Transaction<'_, MySql>,
    user_id: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query("INSERT IGNORE INTO sync_user_seq (user_id, seq, updated_ms) VALUES (?, 0, ?)")
        .bind(user_id)
        .bind(now_ms())
        .execute(&mut **tx)
        .await?;
    sqlx::query_scalar("SELECT seq FROM sync_user_seq WHERE user_id = ? FOR UPDATE")
        .bind(user_id)
        .fetch_one(&mut **tx)
        .await
}

/// 预分配一段连续 seq（count 条），返回第一条 seq。
pub(crate) async fn reserve_seq(
    tx: &mut Transaction<'_, MySql>,
    user_id: &str,
    count: i64,
) -> Result<i64, sqlx::Error> {
    let cur = lock_user_seq(tx, user_id).await?;
    let next = cur + count.max(0);
    if next != cur {
        sqlx::query("UPDATE sync_user_seq SET seq = ?, updated_ms = ? WHERE user_id = ?")
            .bind(next)
            .bind(now_ms())
            .bind(user_id)
            .execute(&mut **tx)
            .await?;
    }
    Ok(cur + 1)
}

/// 取用户下一个单调 seq（在事务内锁定该账号的 seq 行，串行化同账号写入）。
pub(crate) async fn next_seq(
    tx: &mut Transaction<'_, MySql>,
    user_id: &str,
) -> Result<i64, sqlx::Error> {
    reserve_seq(tx, user_id, 1).await
}

pub(crate) async fn upsert_record(
    tx: &mut Transaction<'_, MySql>,
    user_id: &str,
    domain: &str,
    record_id: &str,
    payload: &str,
    deleted: bool,
    rev: i64,
    seq: i64,
    device_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO sync_records (user_id, domain, record_id, seq, rev, deleted, payload, updated_ms, writer_device) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) \
         ON DUPLICATE KEY UPDATE seq = VALUES(seq), rev = VALUES(rev), deleted = VALUES(deleted), \
         payload = VALUES(payload), updated_ms = VALUES(updated_ms), writer_device = VALUES(writer_device)",
    )
    .bind(user_id)
    .bind(domain)
    .bind(record_id)
    .bind(seq)
    .bind(rev)
    .bind(if deleted { 1i8 } else { 0i8 })
    .bind(payload.as_bytes())
    .bind(now_ms())
    .bind(device_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) fn payload_str(row: &sqlx::mysql::MySqlRow) -> String {
    match row.try_get::<Vec<u8>, _>("payload") {
        Ok(bytes) => String::from_utf8_lossy(&bytes).to_string(),
        Err(_) => String::new(),
    }
}

pub(crate) fn payload_json(payload: &str) -> Value {
    if payload.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(payload).unwrap_or(Value::Null)
    }
}

/// manifest：各域最新 seq 与记录数，客户端用它发现“是否需要拉取”。
pub async fn manifest(pool: &MySqlPool, user_id: &str) -> Result<Value, sqlx::Error> {
    migrate_legacy_if_needed(pool, user_id).await?;
    let rows = sqlx::query(
        "SELECT domain, MAX(seq) AS max_seq, COUNT(*) AS cnt FROM sync_records \
         WHERE user_id = ? GROUP BY domain",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let mut domains = serde_json::Map::new();
    for r in rows {
        let domain: String = r.try_get("domain").unwrap_or_default();
        let max_seq: i64 = r.try_get("max_seq").unwrap_or(0);
        let cnt: i64 = r.try_get("cnt").unwrap_or(0);
        domains.insert(domain, json!({ "seq": max_seq, "count": cnt }));
    }
    for d in DOMAINS {
        domains
            .entry(d.to_string())
            .or_insert_with(|| json!({ "seq": 0, "count": 0 }));
    }
    Ok(json!({ "domains": Value::Object(domains), "server_time_ms": now_ms() }))
}

/// pull：按每域 cursor 返回 `seq > cursor` 的变更记录（含 tombstone），单域每页最多 limit 条。
pub async fn pull(
    pool: &MySqlPool,
    user_id: &str,
    cursors: &HashMap<String, i64>,
    limit: usize,
) -> Result<Value, sqlx::Error> {
    migrate_legacy_if_needed(pool, user_id).await?;
    let limit = limit.clamp(1, MAX_PULL_LIMIT) as i64;
    let mut records: Vec<Value> = Vec::new();
    let mut next_cursors = serde_json::Map::new();
    let mut has_more = false;
    for d in DOMAINS {
        let cursor = cursors.get(*d).copied().unwrap_or(0).max(0);
        let rows = sqlx::query(
            "SELECT record_id, seq, rev, deleted, payload FROM sync_records \
             WHERE user_id = ? AND domain = ? AND seq > ? ORDER BY seq ASC LIMIT ?",
        )
        .bind(user_id)
        .bind(*d)
        .bind(cursor)
        .bind(limit)
        .fetch_all(pool)
        .await?;
        let mut max_seq = cursor;
        for r in &rows {
            let seq: i64 = r.try_get("seq").unwrap_or(0);
            if seq > max_seq {
                max_seq = seq;
            }
            let deleted: i8 = r.try_get("deleted").unwrap_or(0);
            let payload_txt = payload_str(r);
            let entry = json!({
                "domain": d,
                "record_id": r.try_get::<String, _>("record_id").unwrap_or_default(),
                "seq": seq,
                "rev": r.try_get::<i32, _>("rev").unwrap_or(0),
                "deleted": deleted != 0,
                "payload": if deleted != 0 { Value::Null } else { payload_json(&payload_txt) },
            });
            records.push(entry);
        }
        if rows.len() as i64 >= limit {
            has_more = true;
        }
        next_cursors.insert(d.to_string(), json!(max_seq));
    }
    Ok(json!({
        "records": records,
        "next_cursors": Value::Object(next_cursors),
        "has_more": has_more,
        "server_time_ms": now_ms(),
    }))
}

/// push：批量提交变更。每条 mutation 通过 base_rev 乐观并发；同账号事务串行。
pub async fn push(
    pool: &MySqlPool,
    user_id: &str,
    device_id: &str,
    mutations: &[Value],
) -> Result<Value, sqlx::Error> {
    migrate_legacy_if_needed(pool, user_id).await?;
    let mut tx = pool.begin().await?;
    let mut results: Vec<Value> = Vec::with_capacity(mutations.len());
    let mut touched: HashSet<String> = HashSet::new();
    for m in mutations {
        let mutation_id = m.get("mutation_id").and_then(Value::as_str).unwrap_or("").trim();
        let domain = m.get("domain").and_then(Value::as_str).unwrap_or("").trim();
        let record_id = m.get("id").and_then(Value::as_str).unwrap_or("").trim();
        let op = m.get("op").and_then(Value::as_str).unwrap_or("").trim();
        let base_rev = m.get("base_rev").and_then(Value::as_i64).unwrap_or(0);
        if mutation_id.is_empty() || !is_valid_domain(domain) || !is_valid_record_id(record_id)
            || !matches!(op, "upsert" | "delete") || base_rev < 0
        {
            results.push(json!({ "mutation_id": mutation_id, "status": "invalid" }));
            continue;
        }
        let device = if device_id.is_empty() { "unknown" } else { device_id };
        if let Some(existing) = sqlx::query_scalar::<_, String>(
            "SELECT result FROM sync_mutations WHERE user_id = ? AND device_id = ? AND mutation_id = ?",
        )
        .bind(user_id)
        .bind(device)
        .bind(mutation_id)
        .fetch_optional(&mut *tx)
        .await?
        {
            let mut cached: Value = serde_json::from_str(&existing).unwrap_or_else(|_| {
                json!({ "mutation_id": mutation_id, "status": "duplicate" })
            });
            if let Some(o) = cached.as_object_mut() {
                o.insert("idempotent_replay".into(), json!(true));
            }
            results.push(cached);
            continue;
        }
        let cur = sqlx::query(
            "SELECT rev, deleted, payload FROM sync_records \
             WHERE user_id = ? AND domain = ? AND record_id = ? FOR UPDATE",
        )
        .bind(user_id)
        .bind(domain)
        .bind(record_id)
        .fetch_optional(&mut *tx)
        .await?;
        let payload_text = if op == "upsert" {
            let payload = m.get("payload").cloned().unwrap_or(Value::Null);
            if payload.is_null() {
                results.push(json!({ "mutation_id": mutation_id, "status": "invalid", "reason": "payload required" }));
                continue;
            }
            let text = serde_json::to_string(&payload).unwrap_or_default();
            if text.len() > MAX_RECORD_BYTES {
                results.push(json!({ "mutation_id": mutation_id, "status": "invalid", "reason": "payload too large" }));
                continue;
            }
            text
        } else {
            // delete 时保留当前记录原有 payload（供旧快照桥接生成删除账本）；不存在则存 {}
            match &cur {
                Some(r) => {
                    let cur_text = payload_str(r);
                    if cur_text.is_empty() { "{}".to_string() } else { cur_text }
                }
                None => String::new(),
            }
        };
        let current_rev = cur.as_ref().map(|r| r.try_get::<i32, _>("rev").unwrap_or(0) as i64).unwrap_or(0);
        if base_rev != current_rev {
            let (cur_deleted, cur_payload) = match &cur {
                Some(r) => (
                    r.try_get::<i8, _>("deleted").unwrap_or(0) != 0,
                    if r.try_get::<i8, _>("deleted").unwrap_or(0) != 0 {
                        Value::Null
                    } else {
                        payload_json(&payload_str(r))
                    },
                ),
                None => (true, Value::Null),
            };
            let conflict = json!({
                "mutation_id": mutation_id,
                "status": "conflict",
                "current": {
                    "rev": current_rev,
                    "deleted": cur_deleted,
                    "payload": cur_payload,
                }
            });
            results.push(conflict);
            continue;
        }
        let seq = next_seq(&mut tx, user_id).await?;
        let new_rev = current_rev + 1;
        let deleted = op == "delete";
        if op == "delete" && cur.is_none() {
            results.push(json!({ "mutation_id": mutation_id, "status": "applied", "rev": 0, "seq": seq, "noop": true }));
            let txt = serde_json::to_string(results.last().unwrap()).unwrap_or_default();
            sqlx::query(
                "INSERT INTO sync_mutations (user_id, device_id, mutation_id, result, created_ms) \
                 VALUES (?, ?, ?, ?, ?) ON DUPLICATE KEY UPDATE result = VALUES(result)",
            )
            .bind(user_id).bind(device).bind(mutation_id).bind(&txt).bind(now_ms())
            .execute(&mut *tx).await?;
            continue;
        }
        upsert_record(&mut tx, user_id, domain, record_id, &payload_text, deleted, new_rev, seq, device).await?;
        touched.insert(domain.to_string());
        let applied = json!({
            "mutation_id": mutation_id,
            "status": "applied",
            "rev": new_rev,
            "seq": seq,
        });
        let txt = serde_json::to_string(&applied).unwrap_or_default();
        sqlx::query(
            "INSERT INTO sync_mutations (user_id, device_id, mutation_id, result, created_ms) \
             VALUES (?, ?, ?, ?, ?) ON DUPLICATE KEY UPDATE result = VALUES(result)",
        )
        .bind(user_id).bind(device).bind(mutation_id).bind(&txt).bind(now_ms())
        .execute(&mut *tx).await?;
        results.push(applied);
    }
    tx.commit().await?;
    if !touched.is_empty() {
        let domains: Vec<String> = touched.into_iter().collect();
        crate::sync_v3_bridge::materialize_to_legacy(pool, user_id, &domains).await;
    }
    Ok(json!({ "results": results }))
}

/// 手动覆盖保底：把该 user/domain 中未出现在 keep_ids 的非删除记录批量标为 tombstone
/// （保留原 payload、rev+1、seq 单调递增），事务提交后物化到旧快照。返回 tombstone 条数。
pub async fn delete_missing(
    pool: &MySqlPool,
    user_id: &str,
    domain: &str,
    keep_ids: &[String],
) -> Result<u64, sqlx::Error> {
    if !is_valid_domain(domain) {
        return Err(sqlx::Error::Protocol("invalid domain".into()));
    }
    migrate_legacy_if_needed(pool, user_id).await?;
    let keep: HashSet<&str> = keep_ids.iter().map(|s| s.as_str()).collect();
    let mut tx = pool.begin().await?;
    lock_user_seq(&mut tx, user_id).await?;
    let rows = sqlx::query(
        "SELECT record_id FROM sync_records WHERE user_id = ? AND domain = ? AND deleted = 0",
    )
    .bind(user_id)
    .bind(domain)
    .fetch_all(&mut *tx)
    .await?;
    let mut missing: Vec<String> = Vec::new();
    for r in rows {
        let id: String = r.try_get("record_id").unwrap_or_default();
        if !keep.contains(id.as_str()) {
            missing.push(id);
        }
    }
    let total = missing.len() as i64;
    if total == 0 {
        tx.commit().await?;
        return Ok(0);
    }
    missing.sort();
    let base = reserve_seq(&mut tx, user_id, total).await?;
    let now = now_ms();
    let mut deleted: u64 = 0;
    let mut offset: i64 = 0;
    for chunk in missing.chunks(500) {
        let mut qb: sqlx::QueryBuilder<MySql> =
            sqlx::QueryBuilder::new("UPDATE sync_records SET deleted = 1, rev = rev + 1, seq = CASE record_id");
        for (i, rid) in chunk.iter().enumerate() {
            qb.push(" WHEN ").push_bind(rid).push(" THEN ").push_bind(base + offset + i as i64);
        }
        qb.push(" ELSE seq END, updated_ms = ").push_bind(now);
        qb.push(" WHERE user_id = ").push_bind(user_id);
        qb.push(" AND domain = ").push_bind(domain);
        qb.push(" AND deleted = 0 AND record_id IN (");
        {
            let mut sep = qb.separated(", ");
            for rid in chunk {
                sep.push_bind(rid);
            }
        }
        qb.push(")");
        let res = qb.build().execute(&mut *tx).await?;
        deleted += res.rows_affected();
        offset += chunk.len() as i64;
    }
    tx.commit().await?;
    let touched = vec![domain.to_string()];
    crate::sync_v3_bridge::materialize_to_legacy(pool, user_id, &touched).await;
    Ok(deleted)
}

/// 首次使用 v3 时把旧版整包快照（user_sync_files）导入 records；只运行一次。
pub(crate) async fn migrate_legacy_if_needed(pool: &MySqlPool, user_id: &str) -> Result<(), sqlx::Error> {
    let exists: Option<i64> = sqlx::query_scalar("SELECT seq FROM sync_user_seq WHERE user_id = ? LIMIT 1")
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
    if exists.is_some() {
        return Ok(());
    }
    let legacy_rows = sqlx::query("SELECT file_name, content FROM user_sync_files WHERE ciyuanxi_id = ?")
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    if legacy_rows.is_empty() {
        return Ok(());
    }
    let mut migrated: Vec<(String, String, String, bool)> = Vec::new(); // (domain, id, payload, deleted)
    for row in legacy_rows {
        let name: String = row.try_get("file_name").unwrap_or_default();
        let content: String = row.try_get("content").unwrap_or_default();
        let Some(doc) = crate::storage::sync_store::decode_content(&content) else { continue };
        // 用宏避免闭包同时可变借用 migrated
        macro_rules! push {
            ($domain:expr, $id:expr, $payload:expr) => {{
                let id: String = $id;
                let payload: &Value = $payload;
                if is_valid_record_id(&id) {
                    let text = serde_json::to_string(payload).unwrap_or_default();
                    if !text.is_empty() && text.len() <= MAX_RECORD_BYTES {
                        migrated.push(($domain.to_string(), id, text, false));
                    }
                }
            }};
        }
        macro_rules! push_tomb {
            ($domain:expr, $id:expr, $payload:expr) => {{
                let id: String = $id;
                let payload: &Value = $payload;
                if is_valid_record_id(&id) {
                    let text = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string());
                    migrated.push(($domain.to_string(), id, text, true));
                }
            }};
        }
        match name.as_str() {
            "favorites.json" => {
                if let Some(arr) = doc.get("favorites").and_then(Value::as_array) {
                    for it in arr {
                        push!("favorites", crate::sync_v3_bridge::favorite_record_id(it), it);
                    }
                }
                if let Some(arr) = doc.get("deleted").and_then(Value::as_array) {
                    for e in arr {
                        if let Some(path) = e.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                            let payload = json!({ "path": path });
                            push_tomb!("favorites", crate::sync_v3_bridge::favorite_record_id(&payload), &payload);
                        }
                    }
                }
            }
            "plugins.json" => {
                if let Some(arr) = doc.get("plugins").and_then(Value::as_array) {
                    for pl in arr {
                        if let Some(id) = pl.get("id").and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty()) {
                            push!("plugins", id.to_string(), pl);
                        }
                    }
                }
                if let Some(arr) = doc.get("subscriptions").and_then(Value::as_array) {
                    for sub in arr {
                        if let Some(url) = sub.get("url").and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty()) {
                            push!("subscriptions", crate::sync_v3_bridge::subscription_record_id(url), sub);
                        }
                    }
                }
                if let Some(arr) = doc.get("deleted").and_then(Value::as_array) {
                    for e in arr {
                        if let Some(id) = e.get("id").and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty()) {
                            push_tomb!("plugins", id.to_string(), &json!({}));
                        }
                    }
                }
                if let Some(arr) = doc.get("deleted_subscriptions").and_then(Value::as_array) {
                    for e in arr {
                        if let Some(url) = e.get("url").and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty()) {
                            push_tomb!("subscriptions", crate::sync_v3_bridge::subscription_record_id(url), &json!({ "url": url }));
                        }
                    }
                }
            }
            // 跨端 V3 只同步 12 个公共 canonical 键，record_id 为键名本身，payload 为该键值；
            // 平台专属 settings_<platform>.json 保留在旧通道，不混入公共 settings 域。
            "settings.json" | "settings_common.json" => {
                let settings = doc.get("settings").unwrap_or(&doc);
                if let Some(obj) = settings.as_object() {
                    for (k, v) in obj {
                        if crate::sync_v3_bridge::COMMON_SETTINGS_KEYS.contains(&k.as_str()) && !v.is_null() {
                            push!("settings", k.clone(), v);
                        }
                    }
                }
            }
            "listen_history.json" => {
                if let Some(arr) = doc.get("history").and_then(Value::as_array) {
                    for it in arr {
                        push!("history", crate::sync_v3_bridge::history_record_id(it), it);
                    }
                }
            }
            "cloud_creds.json" => {
                if let Some(sealed) = doc.get("sealed").and_then(Value::as_str).filter(|x| !x.is_empty()) {
                    push!("cloud_creds", "default".to_string(), &json!({ "sealed": sealed }));
                }
            }
            "playlists.json" => {
                if let Some(arr) = doc.get("playlists").and_then(Value::as_array) {
                    for (pi, pl) in arr.iter().enumerate() {
                        let cid = pl.get("cloudId").and_then(Value::as_str).filter(|x| !x.is_empty()).map(|s| s.to_string())
                            .unwrap_or_else(|| format!("c_legacy_{}_{}", md5_hex(&format!("{}|{}", user_id, pi)), pi));
                        let mut meta = pl.clone();
                        if let Some(o) = meta.as_object_mut() { o.remove("songs"); }
                        if let Some(o) = meta.as_object_mut() { o.insert("cloudId".into(), json!(cid)); }
                        push!("playlists", cid.clone(), &meta);
                        if let Some(songs) = pl.get("songs").and_then(Value::as_array) {
                            for (si, song) in songs.iter().enumerate() {
                                let key = crate::handlers::sync_merge::song_diff_key(song);
                                let rid = crate::sync_v3_bridge::playlist_song_record_id(&cid, &key);
                                push!("playlist_songs", rid, &json!({ "playlist": cid, "pos": si as f64, "song": song }));
                            }
                        }
                    }
                }
                if let Some(arr) = doc.get("deleted").and_then(Value::as_array) {
                    for e in arr {
                        if let Some(cid) = e.get("cloudId").and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty()) {
                            push_tomb!("playlists", cid.to_string(), &json!({}));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let active_ids: HashSet<(String, String)> = migrated
        .iter()
        .filter(|(_, _, _, deleted)| !*deleted)
        .map(|(d, id, _, _)| (d.clone(), id.clone()))
        .collect();
    let mut tx = pool.begin().await?;
    let mut seq = 0i64;
    for (domain, id, payload, deleted) in migrated {
        if deleted && active_ids.contains(&(domain.clone(), id.clone())) {
            continue;
        }
        seq += 1;
        upsert_record(&mut tx, user_id, &domain, &id, &payload, deleted, 1, seq, "legacy_migration").await?;
    }
    sqlx::query("INSERT INTO sync_user_seq (user_id, seq, updated_ms) VALUES (?, ?, ?) \
                 ON DUPLICATE KEY UPDATE seq = GREATEST(seq, VALUES(seq)), updated_ms = VALUES(updated_ms)")
        .bind(user_id).bind(seq).bind(now_ms()).execute(&mut *tx).await?;
    tx.commit().await?;
    tracing::info!("sync_v3 migrated legacy snapshots: user={} records={}", user_id, seq);
    Ok(())
}

/// 维护任务：清理过期 tombstone 与过期幂等记录（每 6 小时）。
#[allow(dead_code)]
pub async fn maintenance_loop(pool: MySqlPool) {
    loop {
        let cutoff = now_ms() - TOMBSTONE_RETENTION_MS;
        if let Err(e) = sqlx::query("DELETE FROM sync_records WHERE deleted = 1 AND updated_ms < ?")
            .bind(cutoff)
            .execute(&pool)
            .await
        {
            tracing::warn!("sync_v3 tombstone cleanup failed: {e}");
        }
        let mut_cutoff = now_ms() - 7 * 86_400 * 1000;
        if let Err(e) = sqlx::query("DELETE FROM sync_mutations WHERE created_ms < ?")
            .bind(mut_cutoff)
            .execute(&pool)
            .await
        {
            tracing::warn!("sync_v3 mutation cleanup failed: {e}");
        }
        tokio::time::sleep(std::time::Duration::from_secs(6 * 3600)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_and_record_id_validation() {
        assert!(is_valid_domain("plugins"));
        assert!(!is_valid_domain("legacy"));
        assert!(is_valid_record_id("pl_1"));
        assert!(!is_valid_record_id(""));
        assert!(!is_valid_record_id(&"a".repeat(192)));
    }

    #[test]
    fn md5_hex_is_32_lowercase_hex() {
        let h = md5_hex("abc");
        assert_eq!(h.len(), 32);
        assert!(h.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }
}
