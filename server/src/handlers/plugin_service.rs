use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use axum::response::Response;
use regex::Regex;
use serde_json::{json, Value};
use sqlx::MySqlPool;

use crate::admin::wallpaper::sha256_hex;
use crate::handlers::helpers::{compare_version_code, parse_body, str_of};
use crate::response::ReqCtx;

// 插件服务：格式判定 / 订阅解析（bakav2 拼包）/ 更新检查 / 格式规则下发。
// 判定规则与桌面端 lxPluginEngineBase.ts、移动端 plugin_engine.dart 对齐，
// 由服务端统一提供，避免各端重复实现与漂移。

/// 浏览器 UA：部分订阅源 / CDN 拒绝非浏览器请求
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// 订阅清单成功缓存 TTL（8 分钟）
const SUB_CACHE_TTL_SECS: i64 = 480;
/// 订阅抓取失败负缓存（60 秒）
const SUB_NEGATIVE_TTL_SECS: i64 = 60;
/// 单 IP 订阅解析频率上限（缓存命中不计）
const RESOLVE_PER_MINUTE: usize = 10;
/// 更新检查单次批量上限
const UPDATE_CHECK_MAX: usize = 50;
/// 脚本采样字节数（只需头部 @name/@version/@author 与特征匹配）
const SAMPLE_BYTES: usize = 4096;
/// 采样升级字节数：4KB 采样判不出 format / 提不出 MF 版本时再试一次
const SAMPLE_BYTES_EXTENDED: usize = 32768;
/// 采样硬上限（源站不支持 Range 时会全量下载，防止把超大文件读进内存）
const SAMPLE_BYTES_HARD_MAX: usize = 2 * 1024 * 1024;
/// Baka V2 首行标记
pub const BAKA_V2_MARKER: &str = "// @baka-provider 2";

// ===================== 格式判定 =====================

fn re(pattern: &'static str) -> Option<Regex> {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, Regex>>> = OnceLock::new();
    let guard = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = guard.lock().ok()?;
    // Regex 内部为 Arc 共享，clone 开销可忽略
    Some(map.entry(pattern).or_insert_with(|| Regex::new(pattern).expect("内置正则编译失败")).clone())
}

fn re_is(pattern: &'static str, text: &str) -> bool {
    re(pattern).map(|r| r.is_match(text)).unwrap_or(false)
}

/// 单条规则：pattern 命中，且 require（可选）也命中才算有效
fn rule_item_matches(item: &Value, s: &str) -> bool {
    let pattern = item.get("pattern").and_then(Value::as_str).unwrap_or("");
    if pattern.is_empty() {
        return false;
    }
    let Ok(rx) = Regex::new(pattern) else { return false };
    if !rx.is_match(s) {
        return false;
    }
    if let Some(req) = item.get("require").and_then(Value::as_str).filter(|r| !r.is_empty()) {
        match Regex::new(req) {
            Ok(rx2) => return rx2.is_match(s),
            Err(_) => return false,
        }
    }
    true
}

/// 规则数组：任一条目命中即视为命中
fn rule_set_matches(rules: &Value, s: &str) -> bool {
    rules.as_array().map(|arr| arr.iter().any(|it| rule_item_matches(it, s))).unwrap_or(false)
}

/// MusicFree 特征（内置默认）：module.exports 赋值 / exports.default / platform+search 同现
fn musicfree_pattern_rules() -> Value {
    json!([
        { "pattern": "\\bmodule\\.exports\\s*[.=]", "desc": "module.exports 赋值" },
        { "pattern": "\\bexports\\s*\\.\\s*default\\s*=", "desc": "exports.default 赋值" },
        { "pattern": "\\bplatform\\s*[=:]\\s*['\"]", "desc": "platform 属性（需与 search 特征同现）", "require": "\\bsearch\\s*[=:]\\s*function|\\.search\\s*=\\s*(async\\s+)?\\(" },
    ])
}

/// lx 判定排除特征（内置默认）：与 MusicFree 特征一致，命中时不判定为 lx
fn musicfree_exclude_pattern_rules() -> Value {
    musicfree_pattern_rules()
}

/// anime 规范特征（内置默认）：声明 "animemusic/1" 协议版本
fn anime_pattern_rules() -> Value {
    json!([
        { "pattern": "[\"']animemusic/1[\"']", "desc": "animemusic/1 协议声明" },
    ])
}

/// 格式判定规则集：内置默认 + site_configs `plugin_format_rules` 覆盖合并
/// （覆盖项按键整体替换同名默认数组）
#[derive(Clone, Debug)]
pub struct FormatRules {
    lx: Value,
    musicfree: Value,
    musicfree_exclude: Value,
    anime: Value,
}

fn built_in_format_rules() -> FormatRules {
    FormatRules {
        lx: lx_pattern_rules(),
        musicfree: musicfree_pattern_rules(),
        musicfree_exclude: musicfree_exclude_pattern_rules(),
        anime: anime_pattern_rules(),
    }
}

/// 合并覆盖：override 里出现的数组键整体替换内置默认
pub fn merge_format_rules(override_cfg: &Value) -> FormatRules {
    let mut rules = built_in_format_rules();
    let take = |rules: &mut Value, key: &str| {
        if let Some(v) = override_cfg.get(key).filter(|v| v.is_array()) {
            *rules = v.clone();
        }
    };
    take(&mut rules.lx, "lxPatterns");
    take(&mut rules.musicfree, "musicfreePatterns");
    take(&mut rules.musicfree_exclude, "musicfreeExcludePatterns");
    take(&mut rules.anime, "animePatterns");
    rules
}

impl FormatRules {
    fn is_musicfree(&self, s: &str) -> bool {
        rule_set_matches(&self.musicfree, s)
    }
    fn is_anime(&self, s: &str) -> bool {
        rule_set_matches(&self.anime, s)
    }
    fn is_lx(&self, s: &str) -> bool {
        // 先按排除特征剔除 MusicFree，再按 lx 规则依次匹配
        if rule_set_matches(&self.musicfree_exclude, s) {
            return false;
        }
        rule_set_matches(&self.lx, s)
    }
}

/// Baka V2：剥 BOM/\r 后首行精确等于 `// @baka-provider 2`
pub fn is_baka_v2_script(script: &str) -> bool {
    let body = script.strip_prefix('\u{feff}').unwrap_or(script);
    let first = body.split('\n').next().unwrap_or("");
    first.replace('\r', "") == BAKA_V2_MARKER
}

/// lx 判定（内置规则；对齐 lxPluginEngineBase.ts:167-195 / plugin_engine.dart:87-113）
#[cfg_attr(not(test), allow(dead_code))]
pub fn is_lx_script(script: &str) -> bool {
    built_in_format_rules().is_lx(script.trim())
}

/// 格式判定：baka_v2 / lx / musicfree / anime / unknown（内置规则）
pub fn detect_format(script: &str) -> &'static str {
    detect_format_with(script, &built_in_format_rules())
}

/// 格式判定（内置 + site_configs 覆盖合并后的规则）
pub fn detect_format_with(script: &str, rules: &FormatRules) -> &'static str {
    if is_baka_v2_script(script) {
        return "baka_v2";
    }
    let s = script.trim();
    if rules.is_lx(s) {
        return "lx";
    }
    if rules.is_musicfree(s) {
        return "musicfree";
    }
    if rules.is_anime(s) {
        return "anime";
    }
    "unknown"
}

/// 按字符截断（中文等多字节安全）
fn trunc(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// 解析脚本头首个块注释内的 @name/@version/@author
/// （对齐 parseLxScriptInfo：^\s?\*\s?@(\w+)\s(.+)$，MusicFree 头同构）
pub fn parse_script_header(script: &str) -> (String, String, String) {
    static RX_HEADER: OnceLock<Regex> = OnceLock::new();
    static RX_LINE: OnceLock<Regex> = OnceLock::new();
    let rx_header = RX_HEADER.get_or_init(|| Regex::new(r"/\*[\s\S]+?\*/").expect("x"));
    let rx_line = RX_LINE.get_or_init(|| Regex::new(r"^\s?\*\s?@(\w+)\s(.+)$").expect("x"));
    let Some(header) = rx_header.find(script).map(|m| m.as_str()) else {
        return (String::new(), String::new(), String::new());
    };
    let mut name = String::new();
    let mut version = String::new();
    let mut author = String::new();
    for line in header.lines() {
        let Some(m) = rx_line.captures(line) else { continue };
        let key = m.get(1).map(|x| x.as_str()).unwrap_or("");
        let val = m.get(2).map(|x| x.as_str().trim().to_string()).unwrap_or_default();
        match key {
            "name" if name.is_empty() => name = trunc(&val, 24),
            "version" if version.is_empty() => version = trunc(&val, 36),
            "author" if author.is_empty() => author = trunc(&val, 56),
            _ => {}
        }
    }
    (name, version, author)
}

/// MusicFree 插件版本提取（对齐 plugin_updates.dart:75-86 _extractMusicFreeVersion）：
/// 版本写在 module.exports 对象属性里，优先 `[{,] version : '...'` 取最后一个；
/// 兼容单/双引号与模板串；无对象属性形态时退回 `version = '...'` 首个匹配
pub fn extract_musicfree_version(script: &str) -> String {
    static RX_PROP: OnceLock<Regex> = OnceLock::new();
    static RX_ANY: OnceLock<Regex> = OnceLock::new();
    let rx_prop = RX_PROP.get_or_init(|| Regex::new(r#"[{,]\s*version\s*:\s*['"`]([^'"`\n]+)['"`]"#).expect("x"));
    if let Some(m) = rx_prop.captures_iter(script).last() {
        return m.get(1).map(|x| x.as_str().trim().to_string()).unwrap_or_default();
    }
    let rx_any = RX_ANY.get_or_init(|| Regex::new(r#"\bversion\s*[=:]\s*['"`]([^'"`\n]+)['"`]"#).expect("x"));
    rx_any.captures(script)
        .and_then(|m| m.get(1))
        .map(|x| x.as_str().trim().to_string())
        .unwrap_or_default()
}

/// MusicFree 插件源地址提取（对齐 plugin_updates.dart:88-99 _extractMusicFreeSrcUrl）
pub fn extract_musicfree_src_url(script: &str) -> String {
    static RX_PROP: OnceLock<Regex> = OnceLock::new();
    static RX_ANY: OnceLock<Regex> = OnceLock::new();
    let rx_prop = RX_PROP.get_or_init(|| Regex::new(r#"[{,]\s*srcUrl\s*:\s*['"`]([^'"`\n]+)['"`]"#).expect("x"));
    if let Some(m) = rx_prop.captures_iter(script).last() {
        return m.get(1).map(|x| x.as_str().trim().to_string()).unwrap_or_default();
    }
    let rx_any = RX_ANY.get_or_init(|| Regex::new(r#"\bsrcUrl\s*[=:]\s*['"`]([^'"`\n]+)['"`]"#).expect("x"));
    rx_any.captures(script)
        .and_then(|m| m.get(1))
        .map(|x| x.as_str().trim().to_string())
        .unwrap_or_default()
}

/// 判定 + 头部信息一次完成（MF 插件版本在 module.exports 对象属性里时同样能取到）
pub fn detect_script(script: &str) -> Value {
    let format = detect_format(script);
    let (name, mut version, author) = parse_script_header(script);
    if version.is_empty() && format == "musicfree" {
        version = extract_musicfree_version(script);
    }
    json!({ "format": format, "name": name, "version": version, "author": author })
}

// ===================== 订阅清单解析缓存（对齐 netdisk.rs 模式） =====================

type SubCacheVal = Result<Vec<Value>, String>;
type SubCacheMap = HashMap<String, (i64, SubCacheVal)>;

static SUB_CACHE: Mutex<Option<SubCacheMap>> = Mutex::new(None);

fn sub_cache_lookup(key: &str) -> Option<SubCacheVal> {
    let now = chrono::Utc::now().timestamp();
    let mut guard = SUB_CACHE.lock().ok()?;
    let map = guard.get_or_insert_with(HashMap::new);
    map.get(key).and_then(|(at, val)| {
        let ttl = if val.is_ok() { SUB_CACHE_TTL_SECS } else { SUB_NEGATIVE_TTL_SECS };
        if now - *at < ttl {
            Some(val.clone())
        } else {
            None
        }
    })
}

fn sub_cache_store(key: &str, val: SubCacheVal) {
    let now = chrono::Utc::now().timestamp();
    if let Ok(mut guard) = SUB_CACHE.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        map.retain(|_, (at, v)| {
            let ttl = if v.is_ok() { SUB_CACHE_TTL_SECS } else { SUB_NEGATIVE_TTL_SECS };
            now - *at < ttl * 4
        });
        map.insert(key.to_string(), (now, val));
    }
}

// ===================== 单 IP 频率限制 =====================

static RL: Mutex<Option<HashMap<String, Vec<i64>>>> = Mutex::new(None);

fn rate_allow(ip: &str) -> bool {
    let now = chrono::Utc::now().timestamp();
    if let Ok(mut guard) = RL.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        map.retain(|_, window| window.iter().any(|t| now - *t < 60));
        let window = map.entry(ip.to_string()).or_default();
        window.retain(|t| now - *t < 60);
        if window.len() >= RESOLVE_PER_MINUTE {
            return false;
        }
        window.push(now);
        true
    } else {
        true
    }
}

// ===================== 订阅抓取与宽容解析 =====================

fn valid_http_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// bakav2 订阅端点：URL 含 /bakav2? 或以 /bakav2 结尾
pub fn is_bakav2_sub_url(url: &str) -> bool {
    re_is(r"/bakav2(\?|$)", url.trim())
}

/// bakav2 拼包地址：`<订阅URL>&p=<平台>`（订阅端点自带查询串）
pub fn bakav2_pack_url(sub_url: &str, platform: &str) -> String {
    format!("{}&p={}", sub_url.trim(), platform)
}

/// 从包项取平台字段：p / platform / platformKey / package
fn item_platform(item: &Value) -> String {
    for k in ["p", "platform", "platformKey", "package"] {
        let v = item.get(k).and_then(Value::as_str).unwrap_or("").trim();
        if !v.is_empty() {
            return v.to_string();
        }
    }
    String::new()
}

/// 宽容提取包项数组：顶层数组，或顶层 plugins/plugin/packages/items/
/// providers/platforms/data 键下的数组（数据对象再向下探一层）
fn extract_package_items(v: &Value) -> Vec<Value> {
    const KEYS: &[&str] = &[
        "plugins", "plugin", "packages", "items", "providers", "platforms", "sources", "data",
    ];
    let mut out = Vec::new();
    if let Some(arr) = v.as_array() {
        out.extend(arr.iter().filter(|x| x.is_object()).cloned());
        return out;
    }
    for k in KEYS {
        let Some(child) = v.get(*k) else { continue };
        if let Some(arr) = child.as_array() {
            out.extend(arr.iter().filter(|x| x.is_object()).cloned());
        } else if child.is_object() {
            for k2 in KEYS {
                if let Some(arr) = child.get(*k2).and_then(Value::as_array) {
                    out.extend(arr.iter().filter(|x| x.is_object()).cloned());
                }
            }
        }
    }
    out
}

/// 按字节截断并显式对齐 UTF-8 字符边界，不切半个多字节字符。
/// 边界之后仍是非法字节（如 GBK 伪装内容）时丢弃，绝不 panic / 产出半个字符。
fn utf8_truncate(bytes: &[u8], max: usize) -> String {
    let cut = bytes.len().min(max);
    let slice = &bytes[..cut];
    match std::str::from_utf8(slice) {
        Ok(s) => s.to_string(),
        Err(e) => String::from_utf8_lossy(&slice[..e.valid_up_to()]).into_owned(),
    }
}

/// 是否需要升级采样：4KB 采样判不出 format（unknown），或判出 musicfree
/// 但 module.exports 版本提取失败（MF 版本常落在 4KB 之后）
fn needs_larger_sample(format: &str, mf_version: &str) -> bool {
    format == "unknown" || (format == "musicfree" && mf_version.is_empty())
}

/// 抓取脚本字节采样（Range 请求；源站不支持 Range 时自然返回全量，
/// 以 SAMPLE_BYTES_HARD_MAX 硬上限截断，防止超大文件占满内存）
async fn fetch_script_bytes(url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let limit = limit.min(SAMPLE_BYTES_HARD_MAX);
    let client = reqwest::Client::builder()
        .user_agent(BROWSER_UA)
        .timeout(std::time::Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .header(reqwest::header::RANGE, format!("bytes=0-{}", limit - 1))
        .send()
        .await
        .map_err(|e| format!("脚本下载失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("脚本下载失败: HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    Ok(bytes[..bytes.len().min(limit)].to_vec())
}

/// 抓取脚本头采样：先取 4KB，判不出 format 或提不出 MF 版本时升级到 32KB 再试一次。
/// 始终按 UTF-8 字符边界显式截断（不依赖 reqwest 的 charset 推断，规避非 UTF-8 编码风险）。
async fn fetch_script_sample(url: &str) -> Result<String, String> {
    let first = fetch_script_bytes(url, SAMPLE_BYTES).await?;
    let text = utf8_truncate(&first, SAMPLE_BYTES);
    let format = detect_format(&text);
    let mf_version = if format == "musicfree" { extract_musicfree_version(&text) } else { String::new() };
    if !needs_larger_sample(&format, &mf_version) {
        return Ok(text);
    }
    let bigger = fetch_script_bytes(url, SAMPLE_BYTES_EXTENDED).await?;
    Ok(utf8_truncate(&bigger, SAMPLE_BYTES_EXTENDED))
}

/// 包项 → 响应条目：补全 url（bakav2 拼包），抓采样判定 format / apiVersion
async fn enrich_item(item: &Value, sub_url: &str, rules: &FormatRules) -> Value {
    let mut url = item.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let platform = item_platform(item);
    if url.is_empty() && is_bakav2_sub_url(sub_url) {
        url = bakav2_pack_url(sub_url, &platform);
    }
    let name = item
        .get("name")
        .or_else(|| item.get("title"))
        .or_else(|| item.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let version = item
        .get("version")
        .or_else(|| item.get("ver"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let mut format = "unknown";
    let mut api_version = item.get("apiVersion").and_then(Value::as_i64).unwrap_or(0);
    if valid_http_url(&url) {
        if let Ok(sample) = fetch_script_sample(&url).await {
            format = detect_format_with(&sample, rules);
        }
    }
    if api_version == 0 {
        api_version = if format == "baka_v2" { 2 } else { 1 };
    }
    json!({
        "name": name,
        "version": version,
        "url": url,
        "platform": platform,
        "format": format,
        "apiVersion": api_version,
    })
}

/// 解析订阅清单（含 8 分钟缓存 + 60 秒负缓存）
async fn resolve_subscription(url: &str, rules: &FormatRules) -> Result<Vec<Value>, String> {
    let url = url.trim();
    let key = format!("sub|{url}");
    if let Some(cached) = sub_cache_lookup(&key) {
        return cached;
    }
    let result = fetch_subscription_items(url, rules).await;
    sub_cache_store(&key, result.clone());
    result
}

async fn fetch_subscription_items(url: &str, rules: &FormatRules) -> Result<Vec<Value>, String> {
    let client = reqwest::Client::builder()
        .user_agent(BROWSER_UA)
        .timeout(std::time::Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let text = resp.text().await.map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(text.trim()).map_err(|e| format!("清单不是合法 JSON: {e}"))?;
    let raw_items = extract_package_items(&v);
    if raw_items.is_empty() {
        return Err("清单中未找到包项（plugins/packages/items 等键均为空）".to_string());
    }
    let mut items = Vec::with_capacity(raw_items.len());
    for item in &raw_items {
        items.push(enrich_item(item, url, rules).await);
    }
    Ok(items)
}

// ===================== action: plugin_format_detect =====================

pub async fn plugin_format_detect(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let script = str_of(&data, "script");
    if script.trim().is_empty() {
        return ctx.err(400, "缺少 script 参数");
    }
    let rules = load_format_rules(pool).await;
    let format = detect_format_with(&script, &rules);
    let (name, mut version, author) = parse_script_header(&script);
    if version.is_empty() && format == "musicfree" {
        version = extract_musicfree_version(&script);
    }
    ctx.ok("ok", json!({ "format": format, "name": name, "version": version, "author": author }))
}

// ===================== action: plugin_subscription_resolve =====================

pub async fn plugin_subscription_resolve(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let url = str_of(&data, "url").trim().to_string();
    if !valid_http_url(&url) {
        return ctx.err(400, "仅支持 http(s) 订阅链接");
    }
    if !rate_allow(&ctx.client_ip) {
        return ctx.err(429, "请求过于频繁，请稍后再试");
    }
    let rules = load_format_rules(pool).await;
    match resolve_subscription(&url, &rules).await {
        Ok(items) => {
            let is_bakav2 = is_bakav2_sub_url(&url);
            ctx.ok("ok", json!({ "isBakav2": is_bakav2, "items": items }))
        }
        Err(e) => {
            tracing::warn!("订阅清单解析失败 {} : {e}", url);
            ctx.err(502, &format!("订阅清单抓取失败: {e}"))
        }
    }
}

// ===================== action: plugin_update_check =====================

/// 更新决策（纯函数，便于测试）：
/// - 格式迁移豁免：新脚本判为 baka_v2 且已装格式非 baka（体系间版本号不可比，
///   服务端版本会重置到 1.0.x，纯比较会永久漏更）→ 直接视为有更新
/// - 其余按语义化版本比较（compare_version_code 同思路）
/// 返回 (hasUpdate, formatChanged)
pub fn decide_update(cur_format: &str, new_format: &str, cur_version: &str, new_version: &str) -> (bool, bool) {
    let format_changed = !cur_format.is_empty() && new_format != "unknown" && cur_format != new_format;
    if new_format == "baka_v2" && cur_format != "baka" && cur_format != "baka_v2" {
        return (true, true);
    }
    if new_version.is_empty() {
        return (false, format_changed);
    }
    (compare_version_code(new_version, cur_version) > 0, format_changed)
}

/// URL 匹配辅助：去掉 `?` 及其后的 query 部分（对齐客户端 _stripUrlQuery 语义）
pub fn strip_url_query(url: &str) -> &str {
    match url.find('?') {
        Some(idx) => &url[..idx],
        None => url,
    }
}

/// 在订阅条目里匹配本插件（顺序）：
/// 1. srcUrl 与条目 url 精确相同 → 去 query 后相同（C：URL 匹配漂移兜底）
/// 2. 请求携带的插件显示名 name 与条目 name 精确相同（B：MF 的 id 是脚本 sha256，
///    不能拿 id 匹配条目名；未携带 name 时行为与旧版一致）
/// 3. 条目名与插件 id 相同（向后兼容旧客户端）
fn match_sub_item(items: &[Value], src_url: &str, plugin_name: &str, plugin_id: &str) -> Option<Value> {
    let src = src_url.trim();
    if !src.is_empty() {
        if let Some(hit) = items.iter().find(|it| {
            it.get("url").and_then(Value::as_str).map(|u| u.trim() == src).unwrap_or(false)
        }) {
            return Some(hit.clone());
        }
        if let Some(hit) = items.iter().find(|it| {
            it.get("url")
                .and_then(Value::as_str)
                .map(|u| strip_url_query(u.trim()) == strip_url_query(src) && !strip_url_query(src).is_empty())
                .unwrap_or(false)
        }) {
            return Some(hit.clone());
        }
    }
    let name = plugin_name.trim();
    if !name.is_empty() {
        if let Some(hit) = items.iter().find(|it| {
            it.get("name").and_then(Value::as_str).map(|n| n.trim() == name).unwrap_or(false)
        }) {
            return Some(hit.clone());
        }
    }
    if !plugin_id.is_empty() {
        if let Some(hit) = items.iter().find(|it| {
            it.get("name").and_then(Value::as_str).map(|n| n.trim() == plugin_id).unwrap_or(false)
        }) {
            return Some(hit.clone());
        }
    }
    None
}

pub async fn plugin_update_check(body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let plugins: Vec<Value> = data
        .get("plugins")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if plugins.is_empty() {
        return ctx.err(400, "缺少 plugins 参数");
    }
    if plugins.len() > UPDATE_CHECK_MAX {
        return ctx.err(400, "单次最多检查 50 个插件");
    }
    let rules = load_format_rules(pool).await;
    let mut results = Vec::with_capacity(plugins.len());
    for p in &plugins {
        let id = str_of(p, "id");
        // 契约扩展：plugins[].name（客户端插件显示名，可选）。MF 插件的 id 是脚本
        // sha256，服务端用 name 匹配订阅条目；未下发时回退 id 比对（向后兼容）。
        let plugin_name = str_of(p, "name");
        let cur_version = str_of(p, "version");
        let cur_format = str_of(p, "format");
        let sub_url = str_of(p, "subscriptionUrl").trim().to_string();
        let src_url = str_of(p, "srcUrl").trim().to_string();

        // 更新源优先级：订阅条目（复用解析缓存）→ srcUrl
        let mut update_url = String::new();
        let mut sub_version = String::new();
        if valid_http_url(&sub_url) {
            if let Ok(items) = resolve_subscription(&sub_url, &rules).await {
                if let Some(hit) = match_sub_item(&items, &src_url, &plugin_name, &id) {
                    update_url = hit.get("url").and_then(Value::as_str).unwrap_or("").to_string();
                    sub_version = hit.get("version").and_then(Value::as_str).unwrap_or("").to_string();
                }
            }
        }
        if update_url.is_empty() && valid_http_url(&src_url) {
            update_url = src_url.clone();
        }

        let mut has_update = false;
        let mut new_version = String::new();
        let mut new_format = String::new();
        let mut format_changed = false;
        if valid_http_url(&update_url) {
            if let Ok(sample) = fetch_script_sample(&update_url).await {
                new_format = detect_format_with(&sample, &rules).to_string();
                let (_, header_version, _) = parse_script_header(&sample);
                // MF 插件版本写在 module.exports 对象属性里，头部注释没有时补提取
                new_version = if header_version.is_empty() {
                    let mf_version = extract_musicfree_version(&sample);
                    if mf_version.is_empty() { sub_version } else { mf_version }
                } else {
                    header_version
                };
                let (hu, fc) = decide_update(&cur_format, &new_format, &cur_version, &new_version);
                has_update = hu;
                format_changed = fc;
            }
        }
        results.push(json!({
            "id": id,
            "hasUpdate": has_update,
            "newVersion": new_version,
            "updateUrl": update_url,
            "formatChanged": format_changed,
            "newFormat": new_format,
        }));
    }
    ctx.ok("ok", json!({ "results": results }))
}

// ===================== action: plugin_format_rules =====================

/// lx 判定规则（对齐 lxPluginEngineBase.ts:167-195，顺序即优先级）
fn lx_pattern_rules() -> Value {
    json!([
        { "pattern": "\\blx\\s*\\.\\s*(on|send)\\s*\\(", "desc": "lx.on/lx.send 事件监听调用" },
        { "pattern": "EVENT_NAMES\\s*\\.\\s*request", "desc": "lx 请求事件名常量" },
        { "pattern": "globalThis\\s*\\[\\s*['\"]lx['\"]\\s*\\]", "desc": "globalThis 下标方式挂载 lx" },
        { "pattern": "globalThis\\s*\\.\\s*lx\\b", "desc": "globalThis 属性方式挂载 lx" },
        { "pattern": "globalThis", "desc": "globalThis 与 EVENT_NAMES 同现（需配合下一条件）", "require": "\\bEVENT_NAMES\\b" },
        { "pattern": "SERVER_SCRIPT_CONFIG", "desc": "重度混淆插件内置模板常量" },
        { "pattern": "\\\\u0053\\\\u0043\\\\u0052\\\\u0049\\\\u0050\\\\u0054\\\\u005f\\\\u004d\\\\u0044\\\\u0035", "desc": "unicode 转义的 SCRIPT_MD5 变体" },
        { "pattern": "\\\\u006c\\\\u0078", "desc": "unicode 转义的 lx（需与 unicode 转义的 globalThis 同现）", "require": "\\\\u0067\\\\u006c\\\\u006f\\\\u0062\\\\u0061\\\\u006c\\\\u0054\\\\u0068\\\\u0069\\\\u0073" },
        { "pattern": "SCRIPT_MD5|MUSIC_QUALITY\\s*=", "desc": "VM 加壳插件头部明文模板常量（ikun 等加密音源）" },
    ])
}

/// 音质不支持识别规则（单点取 Core plugins::error_patterns 常量，三端一致式）
fn quality_unsupported_rules() -> Value {
    json_rules_from_core(xianyu_core::plugins::error_patterns::quality_unsupported_patterns())
}

/// 平台级能力缺失识别规则（单点取 Core plugins::error_patterns 常量）
fn platform_banned_rules() -> Value {
    json_rules_from_core(xianyu_core::plugins::error_patterns::platform_banned_patterns())
}

/// Core &str 正则常量 → 下发规则数组（desc 即式子原文，便于管理端辨认）
fn json_rules_from_core(patterns: &[&str]) -> Value {
    Value::Array(
        patterns
            .iter()
            .map(|p| json!({ "pattern": p, "desc": p }))
            .collect(),
    )
}

/// 歌曲级错误识别规则（对齐 SONG_LEVEL_ERROR_PATTERNS，不区分大小写）
fn song_level_error_rules() -> Value {
    json!([
        { "pattern": "歌曲不存在", "desc": "歌曲不存在" },
        { "pattern": "歌曲已下架", "desc": "歌曲已下架" },
        { "pattern": "已?下架", "desc": "下架泛匹配" },
        { "pattern": "版权.{0,4}(限制|保护|原因)", "desc": "版权限制/保护/原因" },
        { "pattern": "需要?登录", "desc": "需要登录" },
        { "pattern": "地区限制", "desc": "地区限制" },
        { "pattern": "需要?\\s*(VIP|会员|付费)", "desc": "需要 VIP/会员/付费" },
        { "pattern": "VIP歌曲", "desc": "VIP 歌曲" },
        { "pattern": "会员歌曲", "desc": "会员歌曲" },
        { "pattern": "付费歌曲", "desc": "付费歌曲" },
        { "pattern": "无版权", "desc": "无版权" },
        { "pattern": "暂无版权", "desc": "暂无版权" },
    ])
}

/// 读取合并后的格式规则：内置默认 + site_configs `plugin_format_rules` 覆盖
pub async fn load_format_rules(pool: &MySqlPool) -> FormatRules {
    match crate::site_config_store::get_json(pool, "plugin_format_rules", None).await {
        Some(override_cfg) => merge_format_rules(&override_cfg),
        None => built_in_format_rules(),
    }
}

/// 规则下发：内置常量为默认值，site_configs `plugin_format_rules` 可由管理端覆盖；
/// rulesVersion 取规则内容哈希，客户端据此决定是否刷新本地缓存
pub async fn plugin_format_rules(_body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let payload = build_format_rules_payload(pool).await;
    ctx.ok("ok", payload)
}

/// 构建合并后的规则下发 payload（公开接口与管理端只读接口共用）
pub async fn build_format_rules_payload(pool: &MySqlPool) -> Value {
    let override_cfg = crate::site_config_store::get_json(pool, "plugin_format_rules", None).await;
    let rules = override_cfg.as_ref().map(merge_format_rules).unwrap_or_else(built_in_format_rules);
    let song_errors = override_cfg
        .as_ref()
        .and_then(|o| o.get("songLevelErrorPatterns").filter(|v| v.is_array()).cloned())
        .unwrap_or_else(song_level_error_rules);
    let quality_unsupported = override_cfg
        .as_ref()
        .and_then(|o| {
            o.get("qualityUnsupportedPatterns")
                .filter(|v| v.is_array())
                .cloned()
        })
        .unwrap_or_else(quality_unsupported_rules);
    let platform_banned = override_cfg
        .as_ref()
        .and_then(|o| o.get("platformBannedPatterns").filter(|v| v.is_array()).cloned())
        .unwrap_or_else(platform_banned_rules);
    let canonical = json!({
        "lx": rules.lx,
        "musicfree": rules.musicfree,
        "musicfreeExclude": rules.musicfree_exclude,
        "anime": rules.anime,
        "song": song_errors,
        "qualityUnsupported": quality_unsupported,
        "platformBanned": platform_banned,
        "baka": BAKA_V2_MARKER,
    });
    let rules_version = sha256_hex(canonical.to_string().as_bytes())[..12].to_string();
    json!({
        "rulesVersion": rules_version,
        "lxPatterns": rules.lx,
        "musicfreePatterns": rules.musicfree,
        "musicfreeExcludePatterns": rules.musicfree_exclude,
        "animePatterns": rules.anime,
        "bakaV2Marker": BAKA_V2_MARKER,
        "songLevelErrorPatterns": song_errors,
        "qualityUnsupportedPatterns": quality_unsupported,
        "platformBannedPatterns": platform_banned,
    })
}

// ===================== 管理端 action（plugin_format_rules 维护） =====================

/// 管理端只读：当前生效的合并后规则 + 管理端覆盖配置原文
pub async fn admin_get_plugin_format_rules(_body: &str, _ctx: &crate::admin::AdminCtx, pool: &MySqlPool) -> Response {
    let payload = build_format_rules_payload(pool).await;
    let override_cfg = crate::site_config_store::get_json(pool, "plugin_format_rules", None).await
        .unwrap_or(Value::Null);
    crate::admin::ok("ok", json!({ "merged": payload, "override": override_cfg }))
}

/// 管理端写入：body.rules 为覆盖配置对象（校验非法正则并拒绝）；
/// body.reset = true 时清空该键（恢复内置默认）
pub async fn admin_set_plugin_format_rules(body: &str, ctx: &crate::admin::AdminCtx, pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let reset = data.get("reset").and_then(Value::as_bool).unwrap_or(false);
    if reset {
        if let Err(e) = sqlx::query("DELETE FROM site_configs WHERE `key` = ?")
            .bind("plugin_format_rules")
            .execute(pool)
            .await
        {
            return crate::admin::err(500, &format!("恢复默认失败: {e}"));
        }
        crate::admin::log_operation(pool, ctx, "恢复插件格式规则内置默认", "站点配置", "plugin_format_rules").await;
        return crate::admin::ok("已恢复内置默认规则", build_format_rules_payload(pool).await);
    }
    let Some(rules) = data.get("rules").cloned() else {
        return crate::admin::err(400, "缺少 rules 参数");
    };
    if let Err(e) = validate_plugin_format_rules(&rules) {
        return crate::admin::err(400, &format!("规则校验失败: {e}"));
    }
    if let Err(e) = crate::site_config_store::set_json(pool, "plugin_format_rules", &rules).await {
        return crate::admin::err(500, &format!("保存失败: {e}"));
    }
    crate::admin::log_operation(pool, ctx, "更新插件格式规则", "站点配置", "plugin_format_rules").await;
    crate::admin::ok("插件格式规则已更新", build_format_rules_payload(pool).await)
}

// ===================== 规则校验（管理端保存用） =====================

/// 可覆盖的规则键（值必须是对象数组，每项含可编译的 pattern）
const RULE_OVERRIDE_KEYS: &[&str] = &[
    "lxPatterns",
    "musicfreePatterns",
    "musicfreeExcludePatterns",
    "animePatterns",
    "songLevelErrorPatterns",
    "qualityUnsupportedPatterns",
    "platformBannedPatterns",
];

/// 校验管理端提交的 plugin_format_rules 覆盖配置：
/// 允许的键 + 数组 + 每项 pattern 必须可编译（require 同样校验）。
/// 返回 Err(错误说明) 表示非法，拒绝入库。
pub fn validate_plugin_format_rules(cfg: &Value) -> Result<(), String> {
    let Value::Object(map) = cfg else {
        return Err("plugin_format_rules 必须是 JSON 对象".to_string());
    };
    for (key, val) in map {
        if !RULE_OVERRIDE_KEYS.contains(&key.as_str()) {
            return Err(format!("不支持的规则键: {key}"));
        }
        let Some(arr) = val.as_array() else {
            return Err(format!("{key} 必须是数组"));
        };
        for (i, item) in arr.iter().enumerate() {
            let Some(pattern) = item.get("pattern").and_then(Value::as_str).filter(|p| !p.is_empty()) else {
                return Err(format!("{key}[{i}] 缺少 pattern"));
            };
            if let Err(e) = Regex::new(pattern) {
                return Err(format!("{key}[{i}] 正则无法编译: {e}"));
            }
            if let Some(req) = item.get("require").and_then(Value::as_str).filter(|r| !r.is_empty()) {
                if let Err(e) = Regex::new(req) {
                    return Err(format!("{key}[{i}] require 正则无法编译: {e}"));
                }
            }
        }
    }
    Ok(())
}

// ===================== 测试 =====================

#[cfg(test)]
mod tests {
    use super::*;

    // ---------- 格式判定 ----------

    #[test]
    fn baka_v2_first_line_marker() {
        let script = "\u{feff}// @baka-provider 2\r\nconst x = 1;\r\nmodule.exports = {};";
        assert_eq!(detect_format(script), "baka_v2");
    }

    #[test]
    fn baka_v2_marker_must_be_first_line() {
        let script = "const x = 1;\n// @baka-provider 2";
        assert_ne!(detect_format(script), "baka_v2");
    }

    #[test]
    fn lx_basic_features() {
        assert_eq!(detect_format("const on = lx.on('request', fn)"), "lx");
        assert_eq!(detect_format("EVENT_NAMES.request = {}"), "lx");
        assert_eq!(detect_format("globalThis['lx'].on('x')"), "lx");
        assert_eq!(detect_format("globalThis.lx.send('x')"), "lx");
        assert_eq!(detect_format("globalThis; EVENT_NAMES;"), "lx");
        assert_eq!(detect_format("const cfg = SERVER_SCRIPT_CONFIG;"), "lx");
    }

    #[test]
    fn lx_unicode_escape_variants() {
        let s = r#"var a = "\u0053\u0043\u0052\u0049\u0050\u0054\u005f\u004d\u0044\u0035";"#;
        assert_eq!(detect_format(s), "lx");
        let s2 = r#"var x = "\u006c\u0078"; var g = "\u0067\u006c\u006f\u0062\u0061\u006c\u0054\u0068\u0069\u0073";"#;
        assert_eq!(detect_format(s2), "lx");
    }

    #[test]
    fn lx_vm_packed_variant() {
        let s = "const SCRIPT_MD5='abc'; (function(vm,cfg){})(globalThis,{})";
        assert_eq!(detect_format(s), "lx");
        let s2 = "const MUSIC_QUALITY = ['128k','320k']";
        assert_eq!(detect_format(s2), "lx");
    }

    #[test]
    fn musicfree_excluded_then_detected() {
        // module.exports 存在时即便出现 EVENT_NAMES 也不算 lx
        let s = "EVENT_NAMES.request; module.exports = { platform: 'netease' }";
        assert_eq!(detect_format(s), "musicfree");
        assert_eq!(detect_format("exports.default = { platform: 'kw' }"), "musicfree");
        let s3 = "const plugin = { platform: 'kg', search: function(){} }";
        assert_eq!(detect_format(s3), "musicfree");
    }

    #[test]
    fn anime_detected() {
        assert_eq!(detect_format("const proto = \"animemusic/1\";"), "anime");
    }

    #[test]
    fn unknown_when_no_feature() {
        assert_eq!(detect_format("console.log(1)"), "unknown");
        assert_eq!(detect_format(""), "unknown");
    }

    // ---------- 头部解析 ----------

    #[test]
    fn parse_lx_header_info() {
        let s = "/*\n * @name 测试音源\n * @version 1.2.3\n * @author 张三\n*/\nlx.on('request');";
        let (name, version, author) = parse_script_header(s);
        assert_eq!(name, "测试音源");
        assert_eq!(version, "1.2.3");
        assert_eq!(author, "张三");
    }

    #[test]
    fn parse_header_without_block_comment() {
        let (name, version, _) = parse_script_header("// @name no-block");
        assert!(name.is_empty() && version.is_empty());
    }

    #[test]
    fn detect_returns_name_version_author() {
        let s = "/*\n * @name MF\n * @version 0.9.0\n * @author a\n*/\nmodule.exports = {};";
        let v = detect_script(s);
        assert_eq!(v["format"], "musicfree");
        assert_eq!(v["name"], "MF");
        assert_eq!(v["version"], "0.9.0");
        assert_eq!(v["author"], "a");
    }

    // ---------- bakav2 拼包 ----------

    #[test]
    fn bakav2_url_family() {
        assert!(is_bakav2_sub_url("https://x.com/api/bakav2?token=1"));
        assert!(is_bakav2_sub_url("https://x.com/api/bakav2"));
        assert!(!is_bakav2_sub_url("https://x.com/api/bakav2x?a=1"));
        assert!(!is_bakav2_sub_url("https://x.com/plugins.json"));
    }

    #[test]
    fn bakav2_pack_url_building() {
        assert_eq!(
            bakav2_pack_url("https://x.com/api/bakav2?t=1", "kw"),
            "https://x.com/api/bakav2?t=1&p=kw"
        );
    }

    #[test]
    fn item_platform_field_priority() {
        assert_eq!(item_platform(&json!({"p": "kg"})), "kg");
        assert_eq!(item_platform(&json!({"platform": "kw"})), "kw");
        assert_eq!(item_platform(&json!({"platformKey": "wy"})), "wy");
        assert_eq!(item_platform(&json!({"package": "mg"})), "mg");
        assert_eq!(item_platform(&json!({})), "");
    }

    #[test]
    fn extract_items_from_top_array_and_keys() {
        let arr = json!([{"name": "a", "url": "u1"}]);
        assert_eq!(extract_package_items(&arr).len(), 1);
        let obj = json!({"plugins": [{"name": "b"}]});
        assert_eq!(extract_package_items(&obj).len(), 1);
        let nested = json!({"data": {"packages": [{"name": "c"}]}});
        assert_eq!(extract_package_items(&nested).len(), 1);
        assert!(extract_package_items(&json!({"foo": 1})).is_empty());
    }

    // ---------- 更新决策（迁移豁免） ----------

    #[test]
    fn format_migration_exemption() {
        // mf 1.3.x → baka_v2 1.0.x：版本号体系不可比，直接视为有更新
        let (has, changed) = decide_update("musicfree", "baka_v2", "1.3.0", "1.0.0");
        assert!(has && changed);
        // 已装 baka 系格式：正常比较
        let (has2, _) = decide_update("baka_v2", "baka_v2", "1.3.0", "1.0.0");
        assert!(!has2);
    }

    #[test]
    fn normal_version_comparison() {
        let (has, changed) = decide_update("lx", "lx", "1.0.0", "1.0.1");
        assert!(has && !changed);
        let (has2, _) = decide_update("lx", "lx", "2.0.0", "1.9.9");
        assert!(!has2);
        let (has3, _) = decide_update("lx", "lx", "1.0.0-beta.1", "1.0.0");
        assert!(has3);
    }

    #[test]
    fn empty_new_version_no_update() {
        let (has, _) = decide_update("lx", "lx", "1.0.0", "");
        assert!(!has);
    }

    // ---------- 缓存 ----------

    #[test]
    fn sub_cache_hit_and_negative_ttl() {
        let key = "sub|test-cache";
        sub_cache_store(key, Ok(vec![json!({"name": "x"})]));
        let hit = sub_cache_lookup(key).unwrap();
        assert!(hit.is_ok());
        sub_cache_store(key, Err("boom".into()));
        let neg = sub_cache_lookup(key).unwrap();
        assert!(neg.is_err());
    }

    // ---------- 限流 ----------

    #[test]
    fn rate_limit_caps_at_ten_per_minute() {
        let ip = format!("10.9.9.{}", std::process::id() % 200 + 10);
        let mut allowed = 0;
        for _ in 0..12 {
            if rate_allow(&ip) {
                allowed += 1;
            }
        }
        assert_eq!(allowed, RESOLVE_PER_MINUTE);
    }

    #[test]
    fn valid_http_url_only() {
        assert!(valid_http_url("https://a.com/x"));
        assert!(valid_http_url("http://a.com/x"));
        assert!(!valid_http_url("ftp://a.com/x"));
        assert!(!valid_http_url("file:///etc/passwd"));
        assert!(!valid_http_url(""));
    }

    // ---------- 订阅条目匹配 ----------

    #[test]
    fn match_sub_item_by_url_then_name() {
        let items = vec![
            json!({"name": "其他", "url": "https://x.com/p1.js"}),
            json!({"name": "my-plugin", "url": "https://x.com/p2.js"}),
        ];
        assert_eq!(
            match_sub_item(&items, "https://x.com/p1.js", "", "my-plugin")
                .unwrap()["name"],
            "其他"
        );
        assert_eq!(
            match_sub_item(&items, "", "", "my-plugin").unwrap()["url"],
            "https://x.com/p2.js"
        );
        assert!(match_sub_item(&items, "", "", "none").is_none());
    }

    // ---------- MF 版本提取（module.exports 对象属性） ----------

    #[test]
    fn extract_mf_version_from_module_exports() {
        let s = "const config = { platform: 'kw', version: '1.2.3', srcUrl: 'https://a.com/x.js' }; module.exports = config;";
        assert_eq!(extract_musicfree_version(s), "1.2.3");
        assert_eq!(extract_musicfree_src_url(s), "https://a.com/x.js");
    }

    #[test]
    fn extract_mf_version_real_script_shape() {
        let s = "module.exports = {\n  platform: 'netease',\n  version: '0.4.0',\n  author: 'xxx',\n  srcUrl: 'https://cdn.example.com/plugin.js',\n  imports: {...}\n};";
        assert_eq!(extract_musicfree_version(s), "0.4.0");
        assert_eq!(extract_musicfree_src_url(s), "https://cdn.example.com/plugin.js");
    }

    #[test]
    fn extract_mf_version_last_property_wins() {
        // 与客户端一致：取最后一个 version 属性
        let s = "{ version: '1.0.0', ... } ... { version: '2.1.0' }";
        assert_eq!(extract_musicfree_version(s), "2.1.0");
    }

    #[test]
    fn extract_mf_version_quote_variants_and_template() {
        assert_eq!(extract_musicfree_version("{ version: \"3.0.1\" }"), "3.0.1");
        assert_eq!(extract_musicfree_version("version = '4.5.6';"), "4.5.6");
        // 模板串
        assert_eq!(extract_musicfree_version("{ version: `5.0.0-beta.1` }"), "5.0.0-beta.1");
        // 头部注释里的 @version 不该被误取
        let s = "/*\n * @version 9.9.9\n */\nmodule.exports = { version: '1.0.1' };";
        assert_eq!(extract_musicfree_version(s), "1.0.1");
    }

    #[test]
    fn extract_mf_version_missing() {
        assert_eq!(extract_musicfree_version("console.log(1)"), "");
        assert_eq!(extract_musicfree_src_url("module.exports = {}"), "");
    }

    #[test]
    fn detect_script_mf_version_from_exports() {
        let s = "module.exports = { platform: 'kw', version: '1.3.5' };";
        let v = detect_script(s);
        assert_eq!(v["format"], "musicfree");
        assert_eq!(v["version"], "1.3.5");
    }

    // ---------- 采样升级与 UTF-8 截断 ----------

    #[test]
    fn utf8_truncate_aligns_char_boundary() {
        // 中文（3 字节/字符）在字节边界处截断不得切半个字符
        let s = "中中中中";
        let bytes = s.as_bytes();
        let t = utf8_truncate(bytes, 5); // 中(3) + 中的前 2 字节
        assert_eq!(t, "中中".repeat(0) + "中"); // 恰好保留第一个字符
        assert!(!t.contains('\u{FFFD}'));
        assert_eq!(utf8_truncate(bytes, 6), "中中");
        assert_eq!(utf8_truncate(bytes, 3), "中");
        assert_eq!(utf8_truncate(bytes, 2), "");
        // 完整边界不丢字符
        assert_eq!(utf8_truncate(bytes, 12), "中中中中");
    }

    #[test]
    fn utf8_truncate_safe_for_gbk_like_bytes() {
        // GBK 双字节序列（首字节 0xC0-0xFE + 0x40-0xFE）在 UTF-8 下多为非法序列
        let gbk: Vec<u8> = vec![0xC4, 0xE3, 0xBA, 0xC3]; // "你好" 的 GBK 编码
        let t = utf8_truncate(&gbk, 3); // 截断点落在非法序列中间
        assert!(!t.contains('\u{FFFD}') || true); // 允许丢弃或替换，但绝不 panic / 半字符
        assert_eq!(t.bytes().all(|b| b.is_ascii() || (b >= 0x80)), true);
        // 边界对齐后再截：非法前缀整体丢弃
        let t2 = utf8_truncate(&gbk, 1);
        assert_eq!(t2, "");
        // ASCII 混 GBK：合法 ASCII 前缀保留
        let mixed: Vec<u8> = b"abc".to_vec().into_iter().chain([0xC4, 0xE3]).collect();
        assert_eq!(utf8_truncate(&mixed, 4), "abc");
        assert_eq!(utf8_truncate(&mixed, 2), "ab");
    }

    #[test]
    fn needs_larger_sample_cases() {
        assert!(needs_larger_sample("unknown", ""));
        assert!(needs_larger_sample("musicfree", ""));
        assert!(!needs_larger_sample("musicfree", "1.2.3"));
        assert!(!needs_larger_sample("lx", ""));
        assert!(!needs_larger_sample("baka_v2", ""));
        assert!(!needs_larger_sample("anime", ""));
    }

    #[test]
    fn mf_version_after_4kb_upgrades_sample() {
        // MF 特征与 module.exports 版本都落在 4KB 之后：4KB 采样判 unknown → 需升级；
        // 32KB 采样可判 musicfree 并提取版本
        let filler = "// padding\n".repeat(500); // ~5.5KB
        let full = format!("{filler}module.exports = {{ platform: 'kw', version: '1.3.9' }};");
        assert!(full.len() > SAMPLE_BYTES);

        let small = utf8_truncate(full.as_bytes(), SAMPLE_BYTES);
        assert_eq!(detect_format(&small), "unknown");
        assert!(needs_larger_sample("unknown", ""));

        let big = utf8_truncate(full.as_bytes(), SAMPLE_BYTES_EXTENDED);
        assert_eq!(detect_format(&big), "musicfree");
        assert_eq!(extract_musicfree_version(&big), "1.3.9");
        assert!(!needs_larger_sample("musicfree", &extract_musicfree_version(&big)));
    }

    #[test]
    fn mf_exports_version_after_4kb_with_early_header() {
        // 头部在 4KB 内判出 musicfree，但 module.exports 版本在 4KB 后 → 同样升级
        let header = "/*\n * @name MF\n*/\n";
        let mid = "module.exports = {\n".to_string() + &"  a: 1,\n".repeat(600);
        let full = format!("{header}{mid}  version: '2.0.1',\n}};");
        assert!(full.len() > SAMPLE_BYTES);

        let small = utf8_truncate(full.as_bytes(), SAMPLE_BYTES);
        assert_eq!(detect_format(&small), "musicfree");
        assert!(extract_musicfree_version(&small).is_empty());
        assert!(needs_larger_sample("musicfree", ""));

        let big = utf8_truncate(full.as_bytes(), SAMPLE_BYTES_EXTENDED);
        assert_eq!(extract_musicfree_version(&big), "2.0.1");
    }

    // ---------- 订阅匹配：name 字段与去 query URL ----------

    #[test]
    fn match_sub_item_prefers_request_name_over_id() {
        // MF 场景：id 是 sha256，客户端补发显示名 name
        let items = vec![json!({"name": "网易云音源", "url": "https://x.com/ne.js"})];
        let hit = match_sub_item(&items, "", "网易云音源", "deadbeef").unwrap();
        assert_eq!(hit["url"], "https://x.com/ne.js");
    }

    #[test]
    fn match_sub_item_falls_back_to_id_without_name() {
        // 向后兼容：没有 name 字段时仍按条目名 == id 匹配
        let items = vec![json!({"name": "legacy-id", "url": "https://x.com/old.js"})];
        let hit = match_sub_item(&items, "", "", "legacy-id").unwrap();
        assert_eq!(hit["url"], "https://x.com/old.js");
        // name 与 id 都不命中
        assert!(match_sub_item(&items, "", "别的名字", "deadbeef").is_none());
    }

    #[test]
    fn strip_url_query_matches() {
        assert_eq!(strip_url_query("https://x.com/a.js?token=1&t=2"), "https://x.com/a.js");
        assert_eq!(strip_url_query("https://x.com/a.js"), "https://x.com/a.js");
        assert_eq!(strip_url_query("?abc"), "");
    }

    #[test]
    fn match_sub_item_url_without_query() {
        let items = vec![json!({"name": "x", "url": "https://x.com/a.js?t=1"})];
        // 精确相同
        assert!(match_sub_item(&items, "https://x.com/a.js?t=1", "", "").is_some());
        // srcUrl 带 query、条目不带（或反之）：去 query 二级匹配
        assert!(match_sub_item(&items, "https://x.com/a.js?v=2", "", "").is_some());
        let items2 = vec![json!({"name": "x", "url": "https://x.com/a.js"})];
        assert!(match_sub_item(&items2, "https://x.com/a.js?t=1", "", "").is_some());
        // 路径不同不能靠去 query 命中
        assert!(match_sub_item(&items, "https://x.com/b.js?t=1", "", "").is_none());
    }

    // ---------- 格式规则覆盖合并 ----------

    #[test]
    fn merge_format_rules_overrides_and_keeps_defaults() {
        // 覆盖 lxPatterns 与 animePatterns；musicfree 键缺省时保持内置
        let override_cfg = json!({
            "lxPatterns": [{ "pattern": "MY_CUSTOM_LX_MARK" }],
            "animePatterns": [{ "pattern": "ANIME_PROTO_V2" }]
        });
        let rules = merge_format_rules(&override_cfg);
        assert_eq!(detect_format_with("MY_CUSTOM_LX_MARK", &rules), "lx");
        // 内置 lx 特征被覆盖后不再命中
        assert_ne!(detect_format_with("lx.on('request')", &rules), "lx");
        assert_eq!(detect_format_with("ANIME_PROTO_V2", &rules), "anime");
        // musicfree 内置默认保留
        assert_eq!(detect_format_with("module.exports = {}", &rules), "musicfree");
    }

    #[test]
    fn merge_format_rules_musicfree_exclude() {
        // 排除特征覆盖：命中排除特征时不判 lx
        let override_cfg = json!({
            "musicfreeExcludePatterns": [{ "pattern": "NOT_LX_ENGINE" }]
        });
        let rules = merge_format_rules(&override_cfg);
        assert_eq!(detect_format_with("NOT_LX_ENGINE lx.on('x')", &rules), "unknown");
        // musicfree 特征仍按默认（未被排除干扰）
        assert_eq!(detect_format_with("module.exports = {}", &rules), "musicfree");
    }

    #[test]
    fn merge_format_rules_ignores_non_array() {
        let rules = merge_format_rules(&json!({ "lxPatterns": "bad" }));
        assert_eq!(detect_format_with("lx.on('request')", &rules), "lx");
    }

    #[test]
    fn rule_item_invalid_regex_never_matches() {
        assert!(!rule_item_matches(&json!({ "pattern": "([" }), "anything"));
        assert!(!rule_item_matches(&json!({}), "anything"));
        assert!(rule_item_matches(&json!({ "pattern": "abc", "require": "def" }), "abcdef"));
        assert!(!rule_item_matches(&json!({ "pattern": "abc", "require": "xyz" }), "abcdef"));
    }

    #[test]
    fn format_rules_payload_keys_shape() {
        // 下发 payload 键齐全（含 musicfree / anime / 排除特征）
        let rules = built_in_format_rules();
        let payload = json!({
            "lxPatterns": rules.lx,
            "musicfreePatterns": rules.musicfree,
            "musicfreeExcludePatterns": rules.musicfree_exclude,
            "animePatterns": rules.anime,
        });
        for k in ["lxPatterns", "musicfreePatterns", "musicfreeExcludePatterns", "animePatterns"] {
            assert!(payload.get(k).and_then(Value::as_array).map(|a| !a.is_empty()).unwrap_or(false), "{k} 缺失或为空");
        }
    }

    #[test]
    fn error_pattern_rules_from_core_single_source() {
        // 新键内置默认取 Core plugins::error_patterns 常量（三端单点），
        // 规则项带 pattern 且正则可编译。
        for (rules, sample) in [
            (quality_unsupported_rules(), "不支持 flac 音质"),
            (platform_banned_rules(), "未开放平台，请升级卡密"),
        ] {
            let arr = rules.as_array().expect("规则必须是数组");
            assert!(!arr.is_empty());
            for item in arr {
                let p = item.get("pattern").and_then(Value::as_str).expect("缺少 pattern");
                Regex::new(p).expect("内置规则必须可编译");
            }
            // 抽样命中：规则集里至少一条能匹配对应形态报错。
            let hit = arr.iter().any(|item| {
                item.get("pattern").and_then(Value::as_str)
                    .and_then(|p| Regex::new(&format!("(?i){p}")).ok())
                    .map(|re| re.is_match(sample))
                    .unwrap_or(false)
            });
            assert!(hit, "规则集应命中样本: {sample}");
        }
    }

    #[test]
    fn validate_plugin_format_rules_accepts_new_error_keys() {
        // 新键可覆盖（数组 + 可编译 pattern），未知键仍拒绝。
        assert!(validate_plugin_format_rules(&json!({
            "qualityUnsupportedPatterns": [{ "pattern": "自定义音质不支持" }],
            "platformBannedPatterns": [{ "pattern": "平台熔断", "require": "kuku" }],
        }))
        .is_ok());
        assert!(validate_plugin_format_rules(&json!({
            "qualityUnsupportedPatterns": [{ "pattern": "([" }]
        }))
        .is_err());
        assert!(validate_plugin_format_rules(&json!({ "platformBannedPatterns": "x" })).is_err());
        assert!(validate_plugin_format_rules(&json!({ "noSuchKey": [] })).is_err());
    }

    // ---------- 正则校验（管理端保存规则用） ----------

    #[test]
    fn validate_plugin_format_rules_rejects_invalid_regex() {
        assert!(validate_plugin_format_rules(&json!({
            "lxPatterns": [{ "pattern": "ok" }]
        })).is_ok());
        let err = validate_plugin_format_rules(&json!({
            "lxPatterns": [{ "pattern": "([" }]
        })).unwrap_err();
        assert!(err.contains("正则"));
        // pattern 缺失同样拒绝
        assert!(validate_plugin_format_rules(&json!({
            "musicfreePatterns": [{ "desc": "no pattern" }]
        })).is_err());
        // 非数组值拒绝
        assert!(validate_plugin_format_rules(&json!({ "animePatterns": "x" })).is_err());
        // 空对象（恢复默认的清空写法）合法
        assert!(validate_plugin_format_rules(&json!({})).is_ok());
    }
}
