//! Sync V3 ↔ 旧整包快照（user_sync_files）双向桥。
//!
//! - V3 → 旧快照（物化）：V3 push / delete_missing 事务提交后，把域记录重建为旧 JSON 快照。
//! - 旧接口 → V3（导入）：旧 handler 快照写成功后调用 import_*，把快照内容 upsert 进 sync_records。
//!
//! 防循环：本模块只直接做 SQL 与 `read_snapshot/write_snapshot`，绝不调用旧 handler，
//! 也不回调 `sync_v3::push`，结构上单向无递归。
//! 并发：进程内 per-user `tokio::sync::Mutex` 串行化同账号桥接；事务内先锁 `sync_user_seq` 行，
//! 与 `sync_v3::push` 的同账号行锁互斥。

use crate::handlers::sync_merge::song_diff_key;
use crate::storage::sync_store::{now_str, now_ts, read_snapshot, write_snapshot};
use crate::sync_v3;
use serde_json::{json, Map, Value};
use sqlx::{MySql, MySqlPool, Row, Transaction};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

/// 跨端 V3 settings 只同步的 12 个公共 canonical 键。
pub const COMMON_SETTINGS_KEYS: &[&str] = &[
    "volume",
    "playMode",
    "keepScreenOn",
    "onlineQuality",
    "libraryMinDurationSeconds",
    "libraryMinFileSizeMb",
    "showLyricsTranslation",
    "lyricFontSize",
    "lyricOffsetMs",
    "streamCacheSizeMB",
    "autoResumeAfterInterruption",
    "showRealQualitySizes",
];

const LEDGER_CAP: usize = 500;
const HISTORY_LIMIT: usize = 5000;
const BRIDGE_DEVICE: &str = "legacy_bridge";

// ===== 客户端一致的 record_id 规则 =====

fn is_online_path(path: &str) -> bool {
    path.starts_with("lx://")
        || path.starts_with("plugin://")
        || path.starts_with("http://")
        || path.starts_with("https://")
        || path.starts_with("remote://")
}

/// 收藏记录 ID（与三端客户端 `favoriteV3RecordId` 一致）：
/// 在线路径 → md5(path)；本地 → md5(`${title.trim()}|${artist.trim()}|local`)；都空才 md5(path)。
pub fn favorite_record_id(item: &Value) -> String {
    let path = item.get("path").and_then(Value::as_str).unwrap_or("");
    if is_online_path(path) {
        return format!("fav_{}", sync_v3::md5_hex(path));
    }
    let title = item
        .get("title")
        .or_else(|| item.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let artist = item.get("artist").and_then(Value::as_str).unwrap_or("").trim();
    if title.is_empty() && artist.is_empty() {
        return format!("fav_{}", sync_v3::md5_hex(path));
    }
    format!("fav_{}", sync_v3::md5_hex(&format!("{title}|{artist}|local")))
}

pub fn playlist_song_record_id(cloud_id: &str, song_hash: &str) -> String {
    format!("ps:{cloud_id}:{song_hash}").chars().take(191).collect()
}

pub fn subscription_record_id(url: &str) -> String {
    format!("sub_{}", sync_v3::md5_hex(url.trim()))
}

pub fn history_record_id(item: &Value) -> String {
    let key = serde_json::to_string(item).unwrap_or_default();
    format!("hist:{}", sync_v3::md5_hex(&key)).chars().take(64).collect()
}

// ===== per-user 进程内锁 =====

fn lock_registry() -> &'static Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>> {
    static REG: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

fn user_lock(user_id: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut map = match lock_registry().lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    if map.len() > 10_000 {
        map.retain(|_, v| Arc::strong_count(v) > 1);
    }
    map.entry(user_id.to_string())
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

// ===== 账本小工具 =====

fn ledger_from_old(old: &Value, field: &str, key: &str) -> Vec<(String, i64)> {
    old.get(field)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|e| {
                    let k = e.get(key)?.as_str()?.trim().to_string();
                    if k.is_empty() {
                        return None;
                    }
                    let at = e.get("at").and_then(Value::as_i64).unwrap_or(0);
                    Some((k, at))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn ledger_upsert(entries: &mut Vec<(String, i64)>, key: &str, at: i64) {
    entries.retain(|(k, _)| k != key);
    entries.push((key.to_string(), at));
}

fn ledger_cap(mut entries: Vec<(String, i64)>) -> Vec<(String, i64)> {
    if entries.len() > LEDGER_CAP {
        entries.drain(..entries.len() - LEDGER_CAP);
    }
    entries
}

fn ledger_json(entries: &[(String, i64)], key: &str) -> Value {
    Value::Array(
        entries
            .iter()
            .map(|(k, at)| {
                let mut m = Map::new();
                m.insert(key.to_string(), Value::String(k.clone()));
                m.insert("at".to_string(), json!(at));
                Value::Object(m)
            })
            .collect(),
    )
}

fn tomb_at(r: &SyncRec) -> i64 {
    if r.updated_ms > 0 {
        r.updated_ms / 1000
    } else {
        0
    }
}

// ===== 纯映射：V3 记录 → 旧快照文档 =====

#[derive(Clone, Debug)]
pub struct SyncRec {
    pub record_id: String,
    pub deleted: bool,
    pub payload: Value,
    pub updated_ms: i64,
}

fn active_records<'a>(records: &'a [SyncRec]) -> Vec<&'a SyncRec> {
    let mut v: Vec<&SyncRec> = records.iter().filter(|r| !r.deleted).collect();
    v.sort_by(|a, b| a.record_id.cmp(&b.record_id));
    v
}

fn tomb_records<'a>(records: &'a [SyncRec]) -> Vec<&'a SyncRec> {
    let mut v: Vec<&SyncRec> = records.iter().filter(|r| r.deleted).collect();
    v.sort_by(|a, b| a.updated_ms.cmp(&b.updated_ms).then_with(|| a.record_id.cmp(&b.record_id)));
    v
}

/// favorites.json：非删记录组装 favorites + stats；旧 deleted 账本与 V3 tombstone payload.path
/// 合并去重（按 path），过滤已重新激活（active）的 path。
pub fn build_favorites_doc(old: &Value, records: &[SyncRec], now_secs: i64, uploaded_at: &str) -> Value {
    let mut favorites: Vec<Value> = Vec::new();
    let mut active_paths: HashSet<String> = HashSet::new();
    for r in active_records(records) {
        if !r.payload.is_object() {
            continue;
        }
        if let Some(p) = r.payload.get("path").and_then(Value::as_str) {
            active_paths.insert(p.to_string());
        }
        favorites.push(r.payload.clone());
    }
    let mut ledger = ledger_from_old(old, "deleted", "path");
    for r in tomb_records(records) {
        if let Some(path) = r.payload.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            ledger_upsert(&mut ledger, path, tomb_at(r));
        }
    }
    ledger.retain(|(p, _)| !active_paths.contains(p));
    let ledger = ledger_cap(ledger);
    let mut doc = json!({
        "version": 1,
        "uploaded_at": uploaded_at,
        "timestamp": now_secs,
        "stats": { "song_count": favorites.len() },
        "favorites": favorites,
    });
    if !ledger.is_empty() {
        doc["deleted"] = ledger_json(&ledger, "path");
    }
    doc
}

/// playlists.json：playlists 记录（去 songs，cloudId 补齐）+ playlist_songs 按 pos 升序组装，
/// deleted 账本来自 playlists tombstone（cloudId = record_id）并保留旧账本。
pub fn build_playlists_doc(
    old: &Value,
    playlist_records: &[SyncRec],
    song_records: &[SyncRec],
    now_secs: i64,
    uploaded_at: &str,
) -> Value {
    let mut songs_by: HashMap<String, Vec<(f64, String, Value)>> = HashMap::new();
    for r in active_records(song_records) {
        let Some(obj) = r.payload.as_object() else { continue };
        let Some(pl) = obj.get("playlist").and_then(Value::as_str) else { continue };
        let pos = obj.get("pos").and_then(Value::as_f64).unwrap_or(0.0);
        let Some(song) = obj.get("song") else { continue };
        songs_by
            .entry(pl.to_string())
            .or_default()
            .push((pos, r.record_id.clone(), song.clone()));
    }
    let mut playlists: Vec<Value> = Vec::new();
    let mut active_ids: HashSet<String> = HashSet::new();
    for r in active_records(playlist_records) {
        let Some(obj) = r.payload.as_object() else { continue };
        let cid = obj
            .get("cloudId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&r.record_id)
            .to_string();
        let mut pl = r.payload.clone();
        if let Some(m) = pl.as_object_mut() {
            m.insert("cloudId".to_string(), json!(cid));
        }
        let mut list = songs_by.get(&cid).cloned().unwrap_or_default();
        list.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });
        let songs: Vec<Value> = list.into_iter().map(|(_, _, s)| s).collect();
        if let Some(m) = pl.as_object_mut() {
            m.insert("songs".to_string(), json!(songs));
        }
        active_ids.insert(cid);
        active_ids.insert(r.record_id.clone());
        playlists.push(pl);
    }
    let mut ledger = ledger_from_old(old, "deleted", "cloudId");
    for r in tomb_records(playlist_records) {
        ledger_upsert(&mut ledger, r.record_id.trim(), tomb_at(r));
    }
    ledger.retain(|(c, _)| !active_ids.contains(c));
    let ledger = ledger_cap(ledger);
    let song_total: usize = playlists
        .iter()
        .map(|pl| pl.get("songs").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0))
        .sum();
    let mut doc = json!({
        "version": 4,
        "uploaded_at": uploaded_at,
        "timestamp": now_secs,
        "stats": {
            "playlist_count": playlists.len(),
            "song_total": song_total,
        },
        "playlists": playlists,
    });
    if !ledger.is_empty() {
        doc["deleted"] = ledger_json(&ledger, "cloudId");
    }
    doc
}

/// plugins.json：plugins / subscriptions 各自非删列表；deleted 来自 plugins tombstone（record_id），
/// deleted_subscriptions 来自 subscriptions tombstone payload.url。
pub fn build_plugins_doc(
    old: &Value,
    plugin_records: &[SyncRec],
    subscription_records: &[SyncRec],
    now_secs: i64,
    uploaded_at: &str,
) -> Value {
    let mut plugins: Vec<Value> = Vec::new();
    let mut active_ids: HashSet<String> = HashSet::new();
    for r in active_records(plugin_records) {
        if !r.payload.is_object() {
            continue;
        }
        let id = r
            .payload
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| r.record_id.clone());
        active_ids.insert(id);
        plugins.push(r.payload.clone());
    }
    let mut subscriptions: Vec<Value> = Vec::new();
    let mut active_urls: HashSet<String> = HashSet::new();
    let mut active_sub_ids: HashSet<String> = HashSet::new();
    for r in active_records(subscription_records) {
        if !r.payload.is_object() {
            continue;
        }
        if let Some(url) = r.payload.get("url").and_then(Value::as_str) {
            let u = url.trim().to_string();
            if !u.is_empty() {
                active_urls.insert(u);
            }
        }
        active_sub_ids.insert(r.record_id.clone());
        subscriptions.push(r.payload.clone());
    }
    let mut pl_ledger = ledger_from_old(old, "deleted", "id");
    for r in tomb_records(plugin_records) {
        pl_ledger = {
            ledger_upsert(&mut pl_ledger, r.record_id.trim(), tomb_at(r));
            pl_ledger
        };
    }
    pl_ledger.retain(|(id, _)| !active_ids.contains(id));
    let pl_ledger = ledger_cap(pl_ledger);
    let mut sub_ledger = ledger_from_old(old, "deleted_subscriptions", "url");
    for r in tomb_records(subscription_records) {
        if let Some(url) = r.payload.get("url").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            ledger_upsert(&mut sub_ledger, url, tomb_at(r));
        }
    }
    sub_ledger.retain(|(u, _)| !active_urls.contains(u) && !active_sub_ids.contains(&subscription_record_id(u)));
    let sub_ledger = ledger_cap(sub_ledger);
    let mut doc = json!({
        "version": 1,
        "uploaded_at": uploaded_at,
        "timestamp": now_secs,
        "stats": {
            "plugin_count": plugins.len(),
            "subscription_count": subscriptions.len(),
        },
        "plugins": plugins,
        "subscriptions": subscriptions,
    });
    if !pl_ledger.is_empty() {
        doc["deleted"] = ledger_json(&pl_ledger, "id");
    }
    if !sub_ledger.is_empty() {
        doc["deleted_subscriptions"] = ledger_json(&sub_ledger, "url");
    }
    doc
}

/// settings_common.json：只把 V3 非删的 12 个公共键值覆盖进 settings，保留文件中其他键。
pub fn build_settings_common_doc(
    old: &Value,
    settings_records: &[SyncRec],
    now_secs: i64,
    uploaded_at: &str,
) -> Value {
    let mut settings: Map<String, Value> = old
        .get("settings")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for r in active_records(settings_records) {
        if COMMON_SETTINGS_KEYS.contains(&r.record_id.as_str()) {
            settings.insert(r.record_id.clone(), r.payload.clone());
        }
    }
    let mut doc = old.as_object().cloned().unwrap_or_default();
    doc.insert("version".to_string(), json!(1));
    doc.insert("uploaded_at".to_string(), json!(uploaded_at));
    doc.insert("timestamp".to_string(), json!(now_secs));
    doc.insert("settings".to_string(), Value::Object(settings));
    Value::Object(doc)
}

/// listen_history.json：非删 history payload 按 updated_ms 倒序取最多 5000 条。
pub fn build_history_doc(old: &Value, records: &[SyncRec], now_secs: i64, uploaded_at: &str) -> Value {
    let _ = old;
    let mut acts: Vec<&SyncRec> = records.iter().filter(|r| !r.deleted).collect();
    acts.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms).then_with(|| a.record_id.cmp(&b.record_id)));
    acts.truncate(HISTORY_LIMIT);
    let history: Vec<Value> = acts.into_iter().map(|r| r.payload.clone()).collect();
    json!({
        "version": 1,
        "uploaded_at": uploaded_at,
        "timestamp": now_secs,
        "history": history,
    })
}

/// cloud_creds.json：取 default 非删记录 payload.sealed；无有效 sealed 返回 None（不动旧文件）。
pub fn build_cloud_creds_doc(
    _old: &Value,
    records: &[SyncRec],
    now_secs: i64,
    uploaded_at: &str,
) -> Option<Value> {
    let rec = records.iter().find(|r| r.record_id == "default" && !r.deleted)?;
    let sealed = rec
        .payload
        .get("sealed")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?;
    Some(json!({
        "version": 1,
        "uploaded_at": uploaded_at,
        "timestamp": now_secs,
        "sealed": sealed,
    }))
}

// ===== V3 → 旧快照：物化 =====

async fn load_sync_records(pool: &MySqlPool, user_id: &str, domain: &str) -> Result<Vec<SyncRec>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT record_id, deleted, payload, updated_ms FROM sync_records \
         WHERE user_id = ? AND domain = ? ORDER BY record_id ASC",
    )
    .bind(user_id)
    .bind(domain)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| SyncRec {
            record_id: r.try_get("record_id").unwrap_or_default(),
            deleted: r.try_get::<i8, _>("deleted").unwrap_or(0) != 0,
            payload: sync_v3::payload_json(&sync_v3::payload_str(r)),
            updated_ms: r.try_get("updated_ms").unwrap_or(0),
        })
        .collect())
}

async fn read_old_doc(pool: &MySqlPool, user_id: &str, name: &str) -> Value {
    match read_snapshot(pool, user_id, name).await {
        Ok(v) => v,
        Err(_) => json!({}),
    }
}

async fn write_doc(pool: &MySqlPool, user_id: &str, name: &str, doc: &Value) {
    if !write_snapshot(pool, user_id, name, doc).await {
        tracing::error!(
            "sync v3 bridge materialize write failed: user={} file={}",
            user_id,
            name
        );
    }
}

async fn materialize_locked(pool: &MySqlPool, user_id: &str, touched: &[String]) -> Result<(), sqlx::Error> {
    let has = |d: &str| touched.iter().any(|x| x == d);
    let now_secs = now_ts();
    let uploaded_at = now_str();

    if has("favorites") {
        let old = read_old_doc(pool, user_id, "favorites.json").await;
        let records = load_sync_records(pool, user_id, "favorites").await?;
        let doc = build_favorites_doc(&old, &records, now_secs, &uploaded_at);
        write_doc(pool, user_id, "favorites.json", &doc).await;
    }
    if has("playlists") || has("playlist_songs") {
        let old = read_old_doc(pool, user_id, "playlists.json").await;
        let pls = load_sync_records(pool, user_id, "playlists").await?;
        let songs = load_sync_records(pool, user_id, "playlist_songs").await?;
        let doc = build_playlists_doc(&old, &pls, &songs, now_secs, &uploaded_at);
        write_doc(pool, user_id, "playlists.json", &doc).await;
    }
    if has("plugins") || has("subscriptions") {
        let old = read_old_doc(pool, user_id, "plugins.json").await;
        let plugins = load_sync_records(pool, user_id, "plugins").await?;
        let subs = load_sync_records(pool, user_id, "subscriptions").await?;
        let doc = build_plugins_doc(&old, &plugins, &subs, now_secs, &uploaded_at);
        write_doc(pool, user_id, "plugins.json", &doc).await;
    }
    if has("settings") {
        let old = read_old_doc(pool, user_id, "settings_common.json").await;
        let records = load_sync_records(pool, user_id, "settings").await?;
        let doc = build_settings_common_doc(&old, &records, now_secs, &uploaded_at);
        write_doc(pool, user_id, "settings_common.json", &doc).await;
    }
    if has("history") {
        let old = read_old_doc(pool, user_id, "listen_history.json").await;
        let records = load_sync_records(pool, user_id, "history").await?;
        let doc = build_history_doc(&old, &records, now_secs, &uploaded_at);
        write_doc(pool, user_id, "listen_history.json", &doc).await;
    }
    if has("cloud_creds") {
        let records = load_sync_records(pool, user_id, "cloud_creds").await?;
        let old = read_old_doc(pool, user_id, "cloud_creds.json").await;
        if let Some(doc) = build_cloud_creds_doc(&old, &records, now_secs, &uploaded_at) {
            write_doc(pool, user_id, "cloud_creds.json", &doc).await;
        }
    }
    Ok(())
}

/// V3 写入提交后调用：在 per-user 进程内锁下把 touched 域物化回旧快照。失败仅记日志。
pub async fn materialize_to_legacy(pool: &MySqlPool, user_id: &str, touched: &[String]) {
    if touched.is_empty() {
        return;
    }
    let lock = user_lock(user_id);
    let _guard = lock.lock().await;
    if let Err(e) = materialize_locked(pool, user_id, touched).await {
        tracing::error!(
            "sync v3 bridge materialize failed: user={} domains={:?} err={}",
            user_id,
            touched,
            e
        );
        tracing::error!(
            "SECURITY sync_v3_bridge materialize failed user={} domains={:?} err={}",
            user_id,
            touched,
            e
        );
    }
}

// ===== 旧快照 → V3：导入引擎 =====

#[derive(Clone)]
struct ExistingRow {
    rev: i64,
    deleted: bool,
    payload: String,
}

struct ImportItem {
    record_id: String,
    payload: Value,
    deleted: bool,
}

async fn load_existing(
    tx: &mut Transaction<'_, MySql>,
    user_id: &str,
    domain: &str,
) -> Result<HashMap<String, ExistingRow>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT record_id, rev, deleted, payload FROM sync_records WHERE user_id = ? AND domain = ?",
    )
    .bind(user_id)
    .bind(domain)
    .fetch_all(&mut **tx)
    .await?;
    let mut map = HashMap::new();
    for r in rows {
        map.insert(
            r.try_get::<String, _>("record_id").unwrap_or_default(),
            ExistingRow {
                rev: r.try_get::<i32, _>("rev").unwrap_or(0) as i64,
                deleted: r.try_get::<i8, _>("deleted").unwrap_or(0) != 0,
                payload: sync_v3::payload_str(&r),
            },
        );
    }
    Ok(map)
}

fn parse_payload(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok()
}

fn payload_path(text: &str) -> Option<String> {
    parse_payload(text)?.get("path").and_then(Value::as_str).map(|s| s.to_string())
}

/// 单域导入：与现有记录比较 canonical payload JSON；相同且 deleted 状态一致 → 跳过（不 bump seq）。
/// 不存在 → rev=1；存在但 deleted 状态或内容不同 → rev+1；tombstone 保留当前 payload（缺失用 `{}`）。
/// full_replace=true 时把本域未出现在 active 导入集中的现有 active 记录 tombstone。
async fn apply_items(
    tx: &mut Transaction<'_, MySql>,
    user_id: &str,
    domain: &str,
    existing: &mut HashMap<String, ExistingRow>,
    items: Vec<ImportItem>,
    full_replace: bool,
) -> Result<(), sqlx::Error> {
    // 去重：同 id 时 active 优先于 tombstone（后到的 active 覆盖 tombstone；后到的 tombstone 不覆盖 active）。
    let mut dedup: HashMap<String, ImportItem> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for it in items {
        if it.record_id.is_empty() || it.record_id.len() > 191 || it.record_id.contains('\u{0}') {
            continue;
        }
        match dedup.get(&it.record_id) {
            Some(prev) if !prev.deleted && it.deleted => continue,
            _ => {
                if !dedup.contains_key(&it.record_id) {
                    order.push(it.record_id.clone());
                }
                dedup.insert(it.record_id.clone(), it);
            }
        }
    }
    let keep: HashSet<String> = dedup
        .values()
        .filter(|it| !it.deleted)
        .map(|it| it.record_id.clone())
        .collect();

    for rid in order {
        let Some(it) = dedup.remove(&rid) else { continue };
        let new_deleted = it.deleted;
        let new_text: String = if new_deleted {
            let incoming_text = serde_json::to_string(&it.payload).unwrap_or_else(|_| "{}".to_string());
            let incoming_empty = it.payload.is_null()
                || it.payload.as_object().map(|o| o.is_empty()).unwrap_or(false);
            let cur_text = existing.get(&rid).map(|r| r.payload.as_str()).unwrap_or("");
            let cur_has = !cur_text.is_empty() && cur_text != "{}";
            if cur_has {
                cur_text.to_string()
            } else if !incoming_empty {
                incoming_text
            } else {
                "{}".to_string()
            }
        } else {
            if it.payload.is_null() {
                continue;
            }
            let text = serde_json::to_string(&it.payload).unwrap_or_default();
            if text.is_empty() || text.len() > sync_v3::MAX_RECORD_BYTES {
                continue;
            }
            text
        };
        match existing.get(&rid).cloned() {
            Some(cur) => {
                if cur.deleted == new_deleted && cur.payload == new_text {
                    continue;
                }
                let seq = sync_v3::next_seq(tx, user_id).await?;
                let rev = cur.rev + 1;
                sync_v3::upsert_record(tx, user_id, domain, &rid, &new_text, new_deleted, rev, seq, BRIDGE_DEVICE)
                    .await?;
                existing.insert(
                    rid,
                    ExistingRow {
                        rev,
                        deleted: new_deleted,
                        payload: new_text,
                    },
                );
            }
            None => {
                let seq = sync_v3::next_seq(tx, user_id).await?;
                sync_v3::upsert_record(tx, user_id, domain, &rid, &new_text, new_deleted, 1, seq, BRIDGE_DEVICE)
                    .await?;
                existing.insert(
                    rid,
                    ExistingRow {
                        rev: 1,
                        deleted: new_deleted,
                        payload: new_text,
                    },
                );
            }
        }
    }

    if full_replace {
        let mut victims: Vec<(String, ExistingRow)> = existing
            .iter()
            .filter(|(id, r)| !r.deleted && !keep.contains(id.as_str()))
            .map(|(k, r)| (k.clone(), r.clone()))
            .collect();
        victims.sort_by(|a, b| a.0.cmp(&b.0));
        for (rid, cur) in victims {
            let seq = sync_v3::next_seq(tx, user_id).await?;
            let text = if cur.payload.is_empty() || cur.payload == "null" {
                "{}".to_string()
            } else {
                cur.payload.clone()
            };
            sync_v3::upsert_record(tx, user_id, domain, &rid, &text, true, cur.rev + 1, seq, BRIDGE_DEVICE).await?;
            existing.insert(
                rid,
                ExistingRow {
                    rev: cur.rev + 1,
                    deleted: true,
                    payload: text,
                },
            );
        }
    }
    Ok(())
}

fn report_import_error(user_id: &str, domain: &str, err: &sqlx::Error) {
    tracing::error!(
        "sync v3 bridge import failed: user={} domain={} err={}",
        user_id,
        domain,
        err
    );
    tracing::error!(
        "SECURITY sync_v3_bridge import failed user={} domain={} err={}",
        user_id,
        domain,
        err
    );
}

async fn read_doc_or_err(pool: &MySqlPool, user_id: &str, name: &str) -> Result<Value, sqlx::Error> {
    read_snapshot(pool, user_id, name)
        .await
        .map_err(|_| sqlx::Error::Protocol(format!("snapshot {} missing or unreadable", name)))
}

fn add_unique(out: &mut Vec<String>, value: &str) {
    let t = value.trim();
    if !t.is_empty() && !out.iter().any(|x| x == t) {
        out.push(t.to_string());
    }
}

async fn import_favorites_inner(
    pool: &MySqlPool,
    user_id: &str,
    full_replace: bool,
    explicit_delete_paths: &[String],
) -> Result<(), sqlx::Error> {
    let lock = user_lock(user_id);
    let _guard = lock.lock().await;
    sync_v3::migrate_legacy_if_needed(pool, user_id).await?;
    let doc = read_doc_or_err(pool, user_id, "favorites.json").await?;
    let mut tx = pool.begin().await?;
    sync_v3::lock_user_seq(&mut tx, user_id).await?;
    let mut existing = load_existing(&mut tx, user_id, "favorites").await?;

    let mut items: Vec<ImportItem> = Vec::new();
    let mut active_ids: HashSet<String> = HashSet::new();
    let mut active_paths: HashSet<String> = HashSet::new();
    if let Some(arr) = doc.get("favorites").and_then(Value::as_array) {
        for it in arr {
            if !it.is_object() {
                continue;
            }
            let rid = favorite_record_id(it);
            if !sync_v3::is_valid_record_id(&rid) {
                continue;
            }
            if let Some(p) = it.get("path").and_then(Value::as_str) {
                active_paths.insert(p.to_string());
            }
            active_ids.insert(rid.clone());
            items.push(ImportItem {
                record_id: rid,
                payload: it.clone(),
                deleted: false,
            });
        }
    }
    let mut ledger_paths: Vec<String> = Vec::new();
    if let Some(arr) = doc.get("deleted").and_then(Value::as_array) {
        for e in arr {
            if let Some(p) = e.get("path").and_then(Value::as_str) {
                add_unique(&mut ledger_paths, p);
            }
        }
    }
    for p in explicit_delete_paths {
        add_unique(&mut ledger_paths, p);
    }
    for path in ledger_paths {
        if active_paths.contains(&path) {
            continue;
        }
        let mut matched: Vec<String> = existing
            .iter()
            .filter(|(_, r)| r.payload != "{}" && payload_path(&r.payload).as_deref() == Some(path.as_str()))
            .map(|(k, _)| k.clone())
            .collect();
        matched.sort();
        for rid in matched {
            if active_ids.contains(&rid) {
                continue;
            }
            items.push(ImportItem {
                record_id: rid,
                payload: json!({}),
                deleted: true,
            });
        }
        // 无现成记录时的兜底 ID（在线路径能精确对齐客户端；本地路径退化为 md5(path)）
        let fb_payload = json!({ "path": path });
        let fb_id = favorite_record_id(&fb_payload);
        if !active_ids.contains(&fb_id) && sync_v3::is_valid_record_id(&fb_id) {
            items.push(ImportItem {
                record_id: fb_id,
                payload: fb_payload,
                deleted: true,
            });
        }
    }
    apply_items(&mut tx, user_id, "favorites", &mut existing, items, full_replace).await?;
    tx.commit().await?;
    Ok(())
}

/// 收藏旧快照 → V3（full_replace=!merge）。
pub async fn import_favorites_from_legacy(
    pool: &MySqlPool,
    user_id: &str,
    full_replace: bool,
    explicit_delete_paths: &[String],
) {
    if let Err(e) = import_favorites_inner(pool, user_id, full_replace, explicit_delete_paths).await {
        report_import_error(user_id, "favorites", &e);
    }
}

async fn import_playlists_inner(
    pool: &MySqlPool,
    user_id: &str,
    full_replace: bool,
    explicit_delete_cloud_ids: &[String],
) -> Result<(), sqlx::Error> {
    let lock = user_lock(user_id);
    let _guard = lock.lock().await;
    sync_v3::migrate_legacy_if_needed(pool, user_id).await?;
    let doc = read_doc_or_err(pool, user_id, "playlists.json").await?;
    let mut tx = pool.begin().await?;
    sync_v3::lock_user_seq(&mut tx, user_id).await?;
    let mut pl_existing = load_existing(&mut tx, user_id, "playlists").await?;
    let mut ps_existing = load_existing(&mut tx, user_id, "playlist_songs").await?;

    let mut pl_items: Vec<ImportItem> = Vec::new();
    let mut ps_items: Vec<ImportItem> = Vec::new();
    let mut active_pl: HashSet<String> = HashSet::new();
    let mut active_ps: HashSet<String> = HashSet::new();
    let mut deleted_song_paths: HashMap<String, HashSet<String>> = HashMap::new();
    if let Some(arr) = doc.get("playlists").and_then(Value::as_array) {
        for (pi, pl) in arr.iter().enumerate() {
            if !pl.is_object() {
                continue;
            }
            let cid = pl
                .get("cloudId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    format!(
                        "c_legacy_{}_{}",
                        sync_v3::md5_hex(&format!("{}|{}", user_id, pi)),
                        pi
                    )
                });
            if !sync_v3::is_valid_record_id(&cid) {
                continue;
            }
            let mut meta = pl.clone();
            if let Some(o) = meta.as_object_mut() {
                o.remove("songs");
                o.insert("cloudId".to_string(), json!(cid));
            }
            active_pl.insert(cid.clone());
            pl_items.push(ImportItem {
                record_id: cid.clone(),
                payload: meta,
                deleted: false,
            });
            if let Some(songs) = pl.get("songs").and_then(Value::as_array) {
                for (si, song) in songs.iter().enumerate() {
                    let key = song_diff_key(song);
                    let rid = playlist_song_record_id(&cid, &key);
                    if !sync_v3::is_valid_record_id(&rid) {
                        continue;
                    }
                    active_ps.insert(rid.clone());
                    ps_items.push(ImportItem {
                        record_id: rid,
                        payload: json!({ "playlist": cid, "pos": si as f64, "song": song }),
                        deleted: false,
                    });
                }
            }
            if let Some(dsp) = pl.get("deletedSongPaths").and_then(Value::as_array) {
                let set: HashSet<String> = dsp.iter().filter_map(Value::as_str).map(String::from).collect();
                if !set.is_empty() {
                    deleted_song_paths.insert(cid, set);
                }
            }
        }
    }
    let mut deleted_clouds: Vec<String> = Vec::new();
    if let Some(arr) = doc.get("deleted").and_then(Value::as_array) {
        for e in arr {
            if let Some(c) = e.get("cloudId").and_then(Value::as_str) {
                add_unique(&mut deleted_clouds, c);
            }
        }
    }
    for c in explicit_delete_cloud_ids {
        add_unique(&mut deleted_clouds, c);
    }
    let mut deleted_set: HashSet<String> = HashSet::new();
    for c in &deleted_clouds {
        if active_pl.contains(c) {
            continue;
        }
        deleted_set.insert(c.clone());
        pl_items.push(ImportItem {
            record_id: c.clone(),
            payload: json!({}),
            deleted: true,
        });
    }
    // 级联：被删除歌单的 playlist_songs 一并 tombstone；merge 快照里的 deletedSongPaths 也 tombstone。
    let mut ps_tomb: Vec<String> = Vec::new();
    for (rid, row) in ps_existing.iter() {
        if row.deleted || active_ps.contains(rid) {
            continue;
        }
        let Some(v) = parse_payload(&row.payload) else { continue };
        let Some(pl) = v.get("playlist").and_then(Value::as_str) else { continue };
        let song_path = v
            .get("song")
            .and_then(|s| s.get("path"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let cascade = deleted_set.contains(pl)
            || deleted_song_paths
                .get(pl)
                .map(|set| set.contains(song_path))
                .unwrap_or(false);
        if cascade {
            ps_tomb.push(rid.clone());
        }
    }
    ps_tomb.sort();
    for rid in ps_tomb {
        ps_items.push(ImportItem {
            record_id: rid,
            payload: json!({}),
            deleted: true,
        });
    }
    apply_items(&mut tx, user_id, "playlists", &mut pl_existing, pl_items, full_replace).await?;
    apply_items(&mut tx, user_id, "playlist_songs", &mut ps_existing, ps_items, full_replace).await?;
    tx.commit().await?;
    Ok(())
}

/// 歌单旧快照 → V3（full_replace=!merge；显式删除 cloudIds 产生 playlists tombstone 并级联歌曲）。
pub async fn import_playlists_from_legacy(
    pool: &MySqlPool,
    user_id: &str,
    full_replace: bool,
    explicit_delete_cloud_ids: &[String],
) {
    if let Err(e) = import_playlists_inner(pool, user_id, full_replace, explicit_delete_cloud_ids).await {
        report_import_error(user_id, "playlists", &e);
    }
}

async fn import_plugins_inner(
    pool: &MySqlPool,
    user_id: &str,
    replace_plugins: bool,
    replace_subscriptions: bool,
    explicit_plugin_ids: &[String],
    explicit_sub_urls: &[String],
) -> Result<(), sqlx::Error> {
    let lock = user_lock(user_id);
    let _guard = lock.lock().await;
    sync_v3::migrate_legacy_if_needed(pool, user_id).await?;
    let doc = read_doc_or_err(pool, user_id, "plugins.json").await?;
    let mut tx = pool.begin().await?;
    sync_v3::lock_user_seq(&mut tx, user_id).await?;
    let mut pl_existing = load_existing(&mut tx, user_id, "plugins").await?;
    let mut sub_existing = load_existing(&mut tx, user_id, "subscriptions").await?;

    let mut pl_items: Vec<ImportItem> = Vec::new();
    let mut sub_items: Vec<ImportItem> = Vec::new();
    let mut active_pl_ids: HashSet<String> = HashSet::new();
    let mut active_urls: HashSet<String> = HashSet::new();
    if let Some(arr) = doc.get("plugins").and_then(Value::as_array) {
        for pl in arr {
            if !pl.is_object() {
                continue;
            }
            let Some(id) = pl.get("id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            if !sync_v3::is_valid_record_id(id) {
                continue;
            }
            active_pl_ids.insert(id.to_string());
            pl_items.push(ImportItem {
                record_id: id.to_string(),
                payload: pl.clone(),
                deleted: false,
            });
        }
    }
    if let Some(arr) = doc.get("subscriptions").and_then(Value::as_array) {
        for sub in arr {
            if !sub.is_object() {
                continue;
            }
            let Some(url) = sub.get("url").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let rid = subscription_record_id(url);
            if !sync_v3::is_valid_record_id(&rid) {
                continue;
            }
            active_urls.insert(url.to_string());
            sub_items.push(ImportItem {
                record_id: rid,
                payload: sub.clone(),
                deleted: false,
            });
        }
    }
    let mut ledger_plugin_ids: Vec<String> = Vec::new();
    if let Some(arr) = doc.get("deleted").and_then(Value::as_array) {
        for e in arr {
            if let Some(id) = e.get("id").and_then(Value::as_str) {
                add_unique(&mut ledger_plugin_ids, id);
            }
        }
    }
    for id in explicit_plugin_ids {
        add_unique(&mut ledger_plugin_ids, id);
    }
    for id in ledger_plugin_ids {
        if active_pl_ids.contains(&id) || !sync_v3::is_valid_record_id(&id) {
            continue;
        }
        pl_items.push(ImportItem {
            record_id: id,
            payload: json!({}),
            deleted: true,
        });
    }
    let mut ledger_sub_urls: Vec<String> = Vec::new();
    if let Some(arr) = doc.get("deleted_subscriptions").and_then(Value::as_array) {
        for e in arr {
            if let Some(u) = e.get("url").and_then(Value::as_str) {
                add_unique(&mut ledger_sub_urls, u);
            }
        }
    }
    for u in explicit_sub_urls {
        add_unique(&mut ledger_sub_urls, u);
    }
    for url in ledger_sub_urls {
        if active_urls.contains(&url) {
            continue;
        }
        let rid = subscription_record_id(&url);
        if !sync_v3::is_valid_record_id(&rid) {
            continue;
        }
        sub_items.push(ImportItem {
            record_id: rid,
            payload: json!({ "url": url }),
            deleted: true,
        });
    }
    apply_items(&mut tx, user_id, "plugins", &mut pl_existing, pl_items, replace_plugins).await?;
    apply_items(&mut tx, user_id, "subscriptions", &mut sub_existing, sub_items, replace_subscriptions).await?;
    tx.commit().await?;
    Ok(())
}

/// 插件/订阅旧快照 → V3。
pub async fn import_plugins_from_legacy(
    pool: &MySqlPool,
    user_id: &str,
    replace_plugins: bool,
    replace_subscriptions: bool,
    explicit_plugin_ids: &[String],
    explicit_sub_urls: &[String],
) {
    if let Err(e) = import_plugins_inner(
        pool,
        user_id,
        replace_plugins,
        replace_subscriptions,
        explicit_plugin_ids,
        explicit_sub_urls,
    )
    .await
    {
        report_import_error(user_id, "plugins", &e);
    }
}

async fn import_settings_inner(pool: &MySqlPool, user_id: &str, settings: &Value) -> Result<(), sqlx::Error> {
    let lock = user_lock(user_id);
    let _guard = lock.lock().await;
    sync_v3::migrate_legacy_if_needed(pool, user_id).await?;
    let mut tx = pool.begin().await?;
    sync_v3::lock_user_seq(&mut tx, user_id).await?;
    let mut existing = load_existing(&mut tx, user_id, "settings").await?;
    let mut items: Vec<ImportItem> = Vec::new();
    if let Some(obj) = settings.as_object() {
        for key in COMMON_SETTINGS_KEYS {
            if let Some(v) = obj.get(*key) {
                if !v.is_null() {
                    items.push(ImportItem {
                        record_id: (*key).to_string(),
                        payload: v.clone(),
                        deleted: false,
                    });
                }
            }
        }
    }
    apply_items(&mut tx, user_id, "settings", &mut existing, items, false).await?;
    tx.commit().await?;
    Ok(())
}

/// settings 上传 body 的 settings 对象 → 只提取 12 公共键 upsert 到 V3 settings。
pub async fn import_settings_from_legacy(pool: &MySqlPool, user_id: &str, settings: &Value) {
    if let Err(e) = import_settings_inner(pool, user_id, settings).await {
        report_import_error(user_id, "settings", &e);
    }
}

async fn import_history_inner(pool: &MySqlPool, user_id: &str, history: &[Value]) -> Result<(), sqlx::Error> {
    let lock = user_lock(user_id);
    let _guard = lock.lock().await;
    sync_v3::migrate_legacy_if_needed(pool, user_id).await?;
    let mut tx = pool.begin().await?;
    sync_v3::lock_user_seq(&mut tx, user_id).await?;
    let mut existing = load_existing(&mut tx, user_id, "history").await?;
    let mut items: Vec<ImportItem> = Vec::new();
    for item in history {
        let rid = history_record_id(item);
        if !sync_v3::is_valid_record_id(&rid) {
            continue;
        }
        items.push(ImportItem {
            record_id: rid,
            payload: item.clone(),
            deleted: false,
        });
    }
    apply_items(&mut tx, user_id, "history", &mut existing, items, false).await?;
    tx.commit().await?;
    Ok(())
}

/// 旧 history 上传数组 → V3 history（纯 upsert；同内容跳过）。
pub async fn import_history_from_legacy(pool: &MySqlPool, user_id: &str, history: &[Value]) {
    if let Err(e) = import_history_inner(pool, user_id, history).await {
        report_import_error(user_id, "history", &e);
    }
}

async fn import_cloud_creds_inner(pool: &MySqlPool, user_id: &str, sealed: &str) -> Result<(), sqlx::Error> {
    let lock = user_lock(user_id);
    let _guard = lock.lock().await;
    sync_v3::migrate_legacy_if_needed(pool, user_id).await?;
    let mut tx = pool.begin().await?;
    sync_v3::lock_user_seq(&mut tx, user_id).await?;
    let mut existing = load_existing(&mut tx, user_id, "cloud_creds").await?;
    let items = vec![ImportItem {
        record_id: "default".to_string(),
        payload: json!({ "sealed": sealed }),
        deleted: false,
    }];
    apply_items(&mut tx, user_id, "cloud_creds", &mut existing, items, false).await?;
    tx.commit().await?;
    Ok(())
}

/// 旧网盘凭据上传 → V3 cloud_creds default。
pub async fn import_cloud_creds_from_legacy(pool: &MySqlPool, user_id: &str, sealed: &str) {
    if let Err(e) = import_cloud_creds_inner(pool, user_id, sealed).await {
        report_import_error(user_id, "cloud_creds", &e);
    }
}

/// 统一入口：按 trigger_domain 读取对应旧快照并导入（带显式删除参数的场景用上面的专用函数）。
pub async fn import_from_legacy(pool: &MySqlPool, user_id: &str, trigger_domain: &str, full_replace: bool) {
    match trigger_domain {
        "playlists" | "playlist_songs" => {
            import_playlists_from_legacy(pool, user_id, full_replace, &[]).await;
        }
        "favorites" => {
            import_favorites_from_legacy(pool, user_id, full_replace, &[]).await;
        }
        "plugins" | "subscriptions" => {
            import_plugins_from_legacy(pool, user_id, full_replace, full_replace, &[], &[]).await;
        }
        "settings" => match read_snapshot(pool, user_id, "settings_common.json").await {
            Ok(doc) => {
                if let Some(s) = doc.get("settings") {
                    import_settings_from_legacy(pool, user_id, s).await;
                }
            }
            Err(_) => tracing::warn!("sync v3 bridge import skipped: settings_common.json missing user={}", user_id),
        },
        "history" => match read_snapshot(pool, user_id, "listen_history.json").await {
            Ok(doc) => {
                if let Some(arr) = doc.get("history").and_then(Value::as_array) {
                    import_history_from_legacy(pool, user_id, arr).await;
                }
            }
            Err(_) => tracing::warn!("sync v3 bridge import skipped: listen_history.json missing user={}", user_id),
        },
        "cloud_creds" => match read_snapshot(pool, user_id, "cloud_creds.json").await {
            Ok(doc) => {
                if let Some(sealed) = doc.get("sealed").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    import_cloud_creds_from_legacy(pool, user_id, sealed).await;
                }
            }
            Err(_) => tracing::warn!("sync v3 bridge import skipped: cloud_creds.json missing user={}", user_id),
        },
        other => tracing::warn!("sync v3 bridge import ignored unknown trigger={}", other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, payload: Value, deleted: bool, updated_ms: i64) -> SyncRec {
        SyncRec {
            record_id: id.to_string(),
            deleted,
            payload,
            updated_ms,
        }
    }

    #[test]
    fn favorite_record_id_matches_client_rules() {
        let online = json!({"path": "https://example.com/a.mp3", "title": "x", "artist": "y"});
        assert_eq!(
            favorite_record_id(&online),
            format!("fav_{}", sync_v3::md5_hex("https://example.com/a.mp3"))
        );
        let lx = json!({"path": "lx://wy/1"});
        assert_eq!(favorite_record_id(&lx), format!("fav_{}", sync_v3::md5_hex("lx://wy/1")));
        let local = json!({"path": "/music/晴天.flac", "title": " 晴天 ", "artist": " 周杰伦 "});
        assert_eq!(
            favorite_record_id(&local),
            format!("fav_{}", sync_v3::md5_hex("晴天|周杰伦|local"))
        );
        // title/artist 都空才退化为 md5(path)
        let bare = json!({"path": "/music/a.flac", "title": "  ", "artist": ""});
        assert_eq!(favorite_record_id(&bare), format!("fav_{}", sync_v3::md5_hex("/music/a.flac")));
        // 带 song_hash 也不使用它
        let with_hash = json!({"path": "lx://wy/2", "song_hash": "0123456789abcdef0123456789abcdef"});
        assert_eq!(
            favorite_record_id(&with_hash),
            format!("fav_{}", sync_v3::md5_hex("lx://wy/2"))
        );
    }

    #[test]
    fn playlist_song_and_subscription_history_ids() {
        assert_eq!(playlist_song_record_id("pl_1", "abcd"), "ps:pl_1:abcd");
        let long = "k".repeat(300);
        assert_eq!(playlist_song_record_id("pl_1", &long).chars().count(), 191);
        assert_eq!(
            subscription_record_id(" https://sub.example/a "),
            format!("sub_{}", sync_v3::md5_hex("https://sub.example/a"))
        );
        let item = json!({"title": "t", "artist": "a", "playedAt": 123});
        let hid = history_record_id(&item);
        assert!(hid.starts_with("hist:"));
        assert!(hid.chars().count() <= 64);
    }

    #[test]
    fn materialize_favorites_unions_ledgers_and_stats() {
        let old = json!({"deleted": [{"path": "old://a", "at": 5}, {"path": "https://keep/x", "at": 6}]});
        let records = vec![
            rec("r1", json!({"path": "lx://new/1", "title": "n"}), false, 1000),
            rec("r2", json!({"path": "https://keep/x", "title": "k"}), false, 1000),
            rec("r3", json!({"path": "lx://dead/1", "title": "d"}), true, 9_000),
            rec("r4", json!({"path": "lx://old-active/1"}), true, 8_000),
        ];
        let doc = build_favorites_doc(&old, &records, 100, "now");
        assert_eq!(doc["stats"]["song_count"], 2);
        assert_eq!(doc["favorites"].as_array().unwrap().len(), 2);
        let deleted = doc["deleted"].as_array().unwrap();
        let paths: Vec<&str> = deleted.iter().filter_map(|e| e["path"].as_str()).collect();
        assert!(paths.contains(&"old://a"));
        assert!(paths.contains(&"lx://dead/1"));
        assert!(paths.contains(&"lx://old-active/1"));
        // active 的 path 从旧账本移除
        assert!(!paths.contains(&"https://keep/x"));
        // tombstone at 来自 updated_ms/1000
        let dead = deleted.iter().find(|e| e["path"] == "lx://dead/1").unwrap();
        assert_eq!(dead["at"], 9);
    }

    #[test]
    fn materialize_playlists_merges_songs_by_pos_and_tombstones() {
        let old = json!({"deleted": [{"cloudId": "legacy_dead", "at": 1}]});
        let pls = vec![
            rec("c1", json!({"cloudId": "c1", "id": "local1", "name": "P1", "songs": [{"path": "should-drop"}]}), false, 1000),
            rec("c2", json!({"cloudId": "c2", "name": "dead"}), true, 12_000),
        ];
        let songs = vec![
            rec("ps:c1:b", json!({"playlist": "c1", "pos": 2.0, "song": {"path": "b"}}), false, 1000),
            rec("ps:c1:a", json!({"playlist": "c1", "pos": 1.0, "song": {"path": "a"}}), false, 1000),
            rec("ps:c2:a", json!({"playlist": "c2", "pos": 1.0, "song": {"path": "dead"}}), true, 1000),
        ];
        let doc = build_playlists_doc(&old, &pls, &songs, 100, "now");
        let playlists = doc["playlists"].as_array().unwrap();
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0]["cloudId"], "c1");
        let song_paths: Vec<&str> = playlists[0]["songs"].as_array().unwrap().iter().map(|s| s["path"].as_str().unwrap()).collect();
        assert_eq!(song_paths, vec!["a", "b"]);
        assert_eq!(doc["stats"]["playlist_count"], 1);
        assert_eq!(doc["stats"]["song_total"], 2);
        let deleted = doc["deleted"].as_array().unwrap();
        let ids: Vec<&str> = deleted.iter().filter_map(|e| e["cloudId"].as_str()).collect();
        assert!(ids.contains(&"c2"));
        assert!(ids.contains(&"legacy_dead"));
        let c2 = deleted.iter().find(|e| e["cloudId"] == "c2").unwrap();
        assert_eq!(c2["at"], 12);
    }

    #[test]
    fn materialize_plugins_and_subscription_ledgers() {
        let old = json!({"deleted_subscriptions": [{"url": "https://old/sub", "at": 2}]});
        let plugins = vec![
            rec("p1", json!({"id": "p1", "name": "one"}), false, 1000),
            rec("p2", json!({"id": "p2", "name": "two"}), true, 7_000),
        ];
        let subs = vec![
            rec(&subscription_record_id("https://new/sub"), json!({"url": "https://new/sub"}), false, 1000),
            rec(&subscription_record_id("https://dead/sub"), json!({"url": "https://dead/sub"}), true, 11_000),
        ];
        let doc = build_plugins_doc(&old, &plugins, &subs, 100, "now");
        assert_eq!(doc["plugins"].as_array().unwrap().len(), 1);
        assert_eq!(doc["plugins"][0]["id"], "p1");
        assert_eq!(doc["subscriptions"].as_array().unwrap().len(), 1);
        assert_eq!(doc["subscriptions"][0]["url"], "https://new/sub");
        let dels: Vec<&str> = doc["deleted"].as_array().unwrap().iter().filter_map(|e| e["id"].as_str()).collect();
        assert_eq!(dels, vec!["p2"]);
        let sub_dels: Vec<&str> = doc["deleted_subscriptions"].as_array().unwrap().iter().filter_map(|e| e["url"].as_str()).collect();
        assert!(sub_dels.contains(&"https://dead/sub"));
        assert!(sub_dels.contains(&"https://old/sub"));
    }

    #[test]
    fn materialize_settings_only_overwrites_common_keys() {
        let old = json!({"settings": {"volume": 0.1, "platformOnly": "keep", "theme": "dark"}});
        let records = vec![
            rec("volume", json!(0.8), false, 1000),
            rec("playMode", json!("loop"), false, 1000),
            rec("platformOnly", json!("should-not-overwrite"), false, 1000),
        ];
        let doc = build_settings_common_doc(&old, &records, 100, "now");
        assert_eq!(doc["settings"]["volume"], 0.8);
        assert_eq!(doc["settings"]["playMode"], "loop");
        assert_eq!(doc["settings"]["platformOnly"], "keep");
        assert_eq!(doc["settings"]["theme"], "dark");
    }

    #[test]
    fn materialize_history_limits_and_orders_and_cloud_creds_skips_when_empty() {
        let records: Vec<SyncRec> = (0..5100)
            .map(|i| rec(&format!("hist:{i:04}"), json!({"i": i}), false, i as i64))
            .collect();
        let doc = build_history_doc(&json!({}), &records, 100, "now");
        let hist = doc["history"].as_array().unwrap();
        assert_eq!(hist.len(), 5000);
        assert_eq!(hist[0]["i"], 5099);
        assert_eq!(hist[4999]["i"], 100);

        let none = vec![rec("other", json!({"sealed": "x"}), false, 1)];
        assert!(build_cloud_creds_doc(&json!({}), &none, 100, "now").is_none());
        let dead = vec![rec("default", json!({"sealed": "x"}), true, 1)];
        assert!(build_cloud_creds_doc(&json!({}), &dead, 100, "now").is_none());
        let live = vec![rec("default", json!({"sealed": "xy1:abc"}), false, 1)];
        let doc = build_cloud_creds_doc(&json!({}), &live, 100, "now").unwrap();
        assert_eq!(doc["sealed"], "xy1:abc");
    }
}
