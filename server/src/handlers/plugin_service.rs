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

/// MusicFree 特征：module.exports 赋值 / exports.default / platform+search 同现
fn has_musicfree_feature(s: &str) -> bool {
    if re_is(r"\bmodule\.exports\s*[.=]", s) {
        return true;
    }
    if re_is(r"\bexports\s*\.\s*default\s*=", s) {
        return true;
    }
    re_is(r#"\bplatform\s*[=:]\s*['"]"#, s)
        && (re_is(r#"\bsearch\s*[=:]\s*function"#, s) || re_is(r#"\.search\s*=\s*(async\s+)?\("#, s))
}

/// anime 规范特征：声明 "animemusic/1" 协议版本
fn has_anime_feature(s: &str) -> bool {
    re_is(r#"["']animemusic/1["']"#, s)
}

/// Baka V2：剥 BOM/\r 后首行精确等于 `// @baka-provider 2`
pub fn is_baka_v2_script(script: &str) -> bool {
    let body = script.strip_prefix('\u{feff}').unwrap_or(script);
    let first = body.split('\n').next().unwrap_or("");
    first.replace('\r', "") == BAKA_V2_MARKER
}

/// lx 判定（对齐 lxPluginEngineBase.ts:167-195 / plugin_engine.dart:87-113）：
/// 先排除 MusicFree 特征，再按 lx.on / EVENT_NAMES / globalThis.lx /
/// unicode 转义变体 / VM 加壳头部常量（ikun 等加密音源）依次匹配
pub fn is_lx_script(script: &str) -> bool {
    let s = script.trim();
    if has_musicfree_feature(s) {
        return false;
    }
    if re_is(r"\blx\s*\.\s*(on|send)\s*\(", s) {
        return true;
    }
    if re_is(r"EVENT_NAMES\s*\.\s*request", s) {
        return true;
    }
    if re_is(r#"globalThis\s*\[\s*['"]lx['"]\s*\]"#, s) {
        return true;
    }
    if re_is(r"globalThis\s*\.\s*lx\b", s) {
        return true;
    }
    if s.contains("globalThis") && re_is(r"\bEVENT_NAMES\b", s) {
        return true;
    }
    // 重度混淆增强
    if s.contains("SERVER_SCRIPT_CONFIG") {
        return true;
    }
    if re_is(r"\\u0053\\u0043\\u0052\\u0049\\u0050\\u0054\\u005f\\u004d\\u0044\\u0035", s) {
        return true;
    }
    if re_is(r"\\u006c\\u0078", s) && re_is(r"\\u0067\\u006c\\u006f\\u0062\\u0061\\u006c\\u0054\\u0068\\u0069\\u0073", s) {
        return true;
    }
    // 新一代 VM 加壳混淆（ikun 等）：脚本体被字节码隐藏，头部保留明文模板常量
    if s.contains("SCRIPT_MD5") || re_is(r"MUSIC_QUALITY\s*=", s) {
        return true;
    }
    false
}

/// 格式判定：baka_v2 / lx / musicfree / anime / unknown
pub fn detect_format(script: &str) -> &'static str {
    if is_baka_v2_script(script) {
        return "baka_v2";
    }
    if is_lx_script(script) {
        return "lx";
    }
    let s = script.trim();
    if has_musicfree_feature(s) {
        return "musicfree";
    }
    if has_anime_feature(s) {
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

/// 判定 + 头部信息一次完成
pub fn detect_script(script: &str) -> Value {
    let format = detect_format(script);
    let (name, version, author) = parse_script_header(script);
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
        "plugins", "plugin", "packages", "items", "providers", "platforms", "data",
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

/// 抓取脚本头 4KB 采样
async fn fetch_script_sample(url: &str) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .user_agent(BROWSER_UA)
        .timeout(std::time::Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .header(reqwest::header::RANGE, format!("bytes=0-{}", SAMPLE_BYTES - 1))
        .send()
        .await
        .map_err(|e| format!("脚本下载失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("脚本下载失败: HTTP {}", resp.status()));
    }
    let text = resp.text().await.map_err(|e| e.to_string())?;
    let bytes = text.as_bytes();
    let cut = bytes.len().min(SAMPLE_BYTES);
    Ok(String::from_utf8_lossy(&bytes[..cut]).into_owned())
}

/// 包项 → 响应条目：补全 url（bakav2 拼包），抓采样判定 format / apiVersion
async fn enrich_item(item: &Value, sub_url: &str) -> Value {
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
            format = detect_format(&sample);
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
async fn resolve_subscription(url: &str) -> Result<Vec<Value>, String> {
    let url = url.trim();
    let key = format!("sub|{url}");
    if let Some(cached) = sub_cache_lookup(&key) {
        return cached;
    }
    let result = fetch_subscription_items(url).await;
    sub_cache_store(&key, result.clone());
    result
}

async fn fetch_subscription_items(url: &str) -> Result<Vec<Value>, String> {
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
        items.push(enrich_item(item, url).await);
    }
    Ok(items)
}

// ===================== action: plugin_format_detect =====================

pub async fn plugin_format_detect(body: &str, ctx: ReqCtx, _pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let script = str_of(&data, "script");
    if script.trim().is_empty() {
        return ctx.err(400, "缺少 script 参数");
    }
    ctx.ok("ok", detect_script(&script))
}

// ===================== action: plugin_subscription_resolve =====================

pub async fn plugin_subscription_resolve(body: &str, ctx: ReqCtx, _pool: &MySqlPool) -> Response {
    let data = parse_body(body);
    let url = str_of(&data, "url").trim().to_string();
    if !valid_http_url(&url) {
        return ctx.err(400, "仅支持 http(s) 订阅链接");
    }
    if !rate_allow(&ctx.client_ip) {
        return ctx.err(429, "请求过于频繁，请稍后再试");
    }
    match resolve_subscription(&url).await {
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

/// 在订阅条目里匹配本插件：url 与 srcUrl 相同，或条目名与插件 id 相名
fn match_sub_item(items: &[Value], src_url: &str, plugin_id: &str) -> Option<Value> {
    let src = src_url.trim();
    if !src.is_empty() {
        if let Some(hit) = items.iter().find(|it| {
            it.get("url").and_then(Value::as_str).map(|u| u.trim() == src).unwrap_or(false)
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

pub async fn plugin_update_check(body: &str, ctx: ReqCtx, _pool: &MySqlPool) -> Response {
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
    let mut results = Vec::with_capacity(plugins.len());
    for p in &plugins {
        let id = str_of(p, "id");
        let cur_version = str_of(p, "version");
        let cur_format = str_of(p, "format");
        let sub_url = str_of(p, "subscriptionUrl").trim().to_string();
        let src_url = str_of(p, "srcUrl").trim().to_string();

        // 更新源优先级：订阅条目（复用解析缓存）→ srcUrl
        let mut update_url = String::new();
        let mut sub_version = String::new();
        if valid_http_url(&sub_url) {
            if let Ok(items) = resolve_subscription(&sub_url).await {
                if let Some(hit) = match_sub_item(&items, &src_url, &id) {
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
                new_format = detect_format(&sample).to_string();
                let (_, header_version, _) = parse_script_header(&sample);
                new_version = if header_version.is_empty() { sub_version } else { header_version };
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

/// 规则下发：内置常量为默认值，site_configs `plugin_format_rules` 可由管理端覆盖；
/// rulesVersion 取规则内容哈希，客户端据此决定是否刷新本地缓存
pub async fn plugin_format_rules(_body: &str, ctx: ReqCtx, pool: &MySqlPool) -> Response {
    let mut lx = lx_pattern_rules();
    let mut song_errors = song_level_error_rules();
    if let Some(override_cfg) = crate::site_config_store::get_json(pool, "plugin_format_rules", None).await {
        if let Some(v) = override_cfg.get("lxPatterns").filter(|v| v.is_array()) {
            lx = v.clone();
        }
        if let Some(v) = override_cfg.get("songLevelErrorPatterns").filter(|v| v.is_array()) {
            song_errors = v.clone();
        }
    }
    let canonical = json!({ "lx": lx, "song": song_errors, "baka": BAKA_V2_MARKER });
    let rules_version = sha256_hex(canonical.to_string().as_bytes())[..12].to_string();
    ctx.ok(
        "ok",
        json!({
            "rulesVersion": rules_version,
            "lxPatterns": lx,
            "bakaV2Marker": BAKA_V2_MARKER,
            "songLevelErrorPatterns": song_errors,
        }),
    )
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
            match_sub_item(&items, "https://x.com/p1.js", "my-plugin")
                .unwrap()["name"],
            "其他"
        );
        assert_eq!(
            match_sub_item(&items, "", "my-plugin").unwrap()["url"],
            "https://x.com/p2.js"
        );
        assert!(match_sub_item(&items, "", "none").is_none());
    }
}
