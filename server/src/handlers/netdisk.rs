use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use rand::RngCore;
use std::net::SocketAddr;

use crate::AppState;

// 网盘分享外链直链代理解析：后台卡片填网盘分享链接（可选访问密码），
// 下发侧改写为 /api/dl?u=...&p=...，本模块代理解析出真实直链后 302 重定向，
// 客户端/官网无需感知网盘验证，体验与本服安装包一致。
// 当前支持：蓝奏云（lanzou 系域名）、中国移动云盘（yun.139.com 分享）。

/// 浏览器 UA：蓝奏云对 UA 敏感，带密码页与直链解析均要求普通浏览器特征
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// 成功解析缓存：直链 sign 有时效，超期会导致 302 后下载失败，TTL 取保守值
const CACHE_TTL_SECS: i64 = 480;
/// 失败负缓存：避免网盘改版/断网时每次点击都打一轮请求
const NEGATIVE_TTL_SECS: i64 = 60;
/// 单 IP 解析频率上限（缓存命中不计）
const RESOLVE_PER_MINUTE: usize = 10;

fn host_of(url: &str) -> String {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or("");
    rest.split(['/', '?', '#']).next().unwrap_or("").to_lowercase()
}

/// 蓝奏云系 / 移动云盘分享域名族判定单点：直接取 Core
/// `xianyu_core::cloud::parser`（11 盘域名族 + lanosu 漂移域 +
/// 139 `/share/{id}` 兜底均已下沉到 Core，含单测）。
pub use xianyu_core::cloud::parser::{is_lanzou_url, is_yun139_share_url};

fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{:02X}", b));
        }
    }
    out
}

/// 下发侧改写：蓝奏云/移动云盘分享链接一律走代理解析端点，
/// 其余链接走原有 absolutize 逻辑原样下发。
/// V-12：访问密码不再拼进 `/api/dl` URL（避免随公开元数据/响应泄露），
/// `resolve_dl` 在服务端按 `u` 反查后台版本配置里的 `downloadPwd`。
pub fn rewrite_download_url(base_url: &str, public_base: &str, raw_url: &str, _pwd: &str) -> String {
    let raw = raw_url.trim();
    if raw.is_empty() || !(is_lanzou_url(raw) || is_yun139_share_url(raw)) {
        return crate::handlers::upload::absolutize_media_url_with(base_url, public_base, raw);
    }
    let path = format!("/api/dl?u={}", pct_encode(raw));
    crate::handlers::upload::absolutize_media_url_with(base_url, public_base, &path)
}

/// 按分享链接反查后台「版本下发」配置中的访问密码；密码只停留在服务端，不下发到任何公开响应。
async fn configured_download_pwd(pool: &sqlx::MySqlPool, target: &str) -> String {
    let Some(value) = crate::site_config_store::get_json(
        pool,
        "desktop_versions",
        Some(std::path::Path::new("api/version.json")),
    )
    .await
    else {
        return String::new();
    };
    let Some(arr) = value.as_array() else {
        return String::new();
    };
    for item in arr {
        if item.get("downloadUrl").and_then(|v| v.as_str()).map(str::trim) == Some(target) {
            return item
                .get("downloadPwd")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
        }
    }
    String::new()
}

// ===================== 解析结果缓存 =====================

/// 解析产物：直链 + 文件大小（字节）。
/// 大小取自蓝奏云分享页 meta「文件大小：x.x M」——直链 CDN 拒绝 HEAD/Range 探测，
/// 无法从下载侧取得体积，只能解析时顺手提取；139 暂无来源，保持 None。
type ResolvedFile = (String, Option<u64>);

type CacheMap = HashMap<String, (i64, Option<ResolvedFile>)>;

static CACHE: Mutex<Option<CacheMap>> = Mutex::new(None);

/// 命中返回 Some((直链, 大小))；负缓存返回 Some(None)；无缓存返回 None
fn cache_lookup(key: &str) -> Option<Option<ResolvedFile>> {
    let now = chrono::Utc::now().timestamp();
    let mut guard = CACHE.lock().ok()?;
    let map = guard.get_or_insert_with(HashMap::new);
    map.get(key).and_then(|(at, val)| {
        let ttl = if val.is_some() { CACHE_TTL_SECS } else { NEGATIVE_TTL_SECS };
        if now - *at < ttl {
            Some(val.clone())
        } else {
            None
        }
    })
}

fn cache_store(key: &str, val: Option<ResolvedFile>) {
    let now = chrono::Utc::now().timestamp();
    if let Ok(mut guard) = CACHE.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        // 顺手清理过期项，防长期运行下键堆积
        map.retain(|_, (at, v)| {
            let ttl = if v.is_some() { CACHE_TTL_SECS } else { NEGATIVE_TTL_SECS };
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

// ===================== 蓝奏云解析 =====================

/// 从页面 JS 中抠 `var NAME = 'VALUE';`：同名变量可能重复赋值（先空串后真值），取第一个非空值
fn js_var(html: &str, name: &str) -> Option<String> {
    let marker = format!("{} = '", name);
    let mut found = None;
    let mut rest = html;
    while let Some(idx) = rest.find(&marker) {
        let after = &rest[idx + marker.len()..];
        match after.find('\'') {
            Some(end) => {
                if end > 0 && found.is_none() {
                    found = Some(after[..end].to_string());
                }
                rest = &after[end..];
            }
            None => break,
        }
    }
    found
}

/// 解析直链 JSON 响应（{zt:'1', dom, url}）→ dom + "/file/" + url
fn parse_lanzou_json(text: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let zt_ok = v.get("zt").map(|z| {
        z.as_i64() == Some(1) || z.as_str().map(|s| s == "1").unwrap_or(false)
    }).unwrap_or(false);
    if !zt_ok {
        return None;
    }
    let dom = v.get("dom").and_then(|d| d.as_str()).unwrap_or("");
    let file = v.get("url").and_then(|u| u.as_str()).unwrap_or("");
    if dom.is_empty() || file.is_empty() {
        return None;
    }
    Some(format!("{}/file/{}", dom.trim_end_matches('/'), file.trim_start_matches('/')))
}

/// 从分享页 HTML 提取文件大小（meta「文件大小：18.3 M」），返回字节数。
/// 解析内核复用 Core `xianyu_core::cloud::lanzou::parse_meta_page_size`
/// （与桌面/移动端单点对齐），这里只做 i64 → u64 的正值收口。
fn lanzou_page_size(html: &str) -> Option<u64> {
    match xianyu_core::cloud::lanzou::parse_meta_page_size(html) {
        Some(bytes) if bytes > 0 => Some(bytes as u64),
        _ => None,
    }
}

/// Core 分享解析结果（share_parse_json）→ 直链提取（纯函数，可单测锁定）：
/// 取首个 token 为 Core 直链形态（`dom + /file/ + url`）的文件。Core 的
/// parse_share 在页面解析失败时不报错、而是把 token 回填为分享页/子页
/// 地址，两者都不含 `/file/` 路径段，据此区分并视为未解析。
fn core_lanzou_direct(result: &serde_json::Value) -> Option<String> {
    let files = result.get("files")?.as_array()?;
    files.iter().find_map(|f| {
        let token = f.get("token").and_then(|t| t.as_str()).unwrap_or("");
        (token.starts_with("http") && token.contains("/file/")).then(|| token.to_string())
    })
}

/// 蓝奏云分享解析入口：主路径切 Core `cloud::lanzou::dispatch(parse_share)`
/// 全流程（2026-10 改版页面形态：iframe 子页 / isngis 签名 + apifile
/// ajaxfile.php，网络由 Core 自带 reqwest 完成，含多文件页遍历）；
/// Core 未覆盖或未解析出直链（含 lanosu 漂移域被 Core parser 拒绝、/fn?
/// 中转页旧形态）时回落 Server 既有编排，行为保持。
async fn lanzou_resolve(url: &str, pwd: &str) -> Result<(String, Option<u64>), String> {
    let req = xianyu_core::cloud::types::CloudReq {
        provider: "lanzou".to_string(),
        op: "parse_share".to_string(),
        cred: serde_json::json!({}),
        params: serde_json::json!({ "url": url, "pwd": pwd }),
    };
    match xianyu_core::cloud::lanzou::dispatch(&req).await {
        Ok(out) => {
            if let Some(direct) = core_lanzou_direct(&out.result) {
                // Core parse_share 不提取分享页 meta 文件大小，此处 None，
                // 由 /api/dl 的 HEAD 直链探测兜底（probe_direct_size）。
                return Ok((direct, None));
            }
            tracing::debug!("Core 蓝奏解析未得到直链，回落 Server 编排: {url}");
        }
        Err((_, e)) => {
            tracing::debug!("Core 蓝奏解析失败，回落 Server 编排: {url}: {e}");
        }
    }
    legacy_lanzou_resolve(url, pwd).await
}

/// Server 既有混合式解析（兜底路径），两种页面形态：
/// A 带密码页：页面 JS 直接内嵌 isngis 签名 + ajaxfile.php 地址，POST {sign, kd, p:密码}
/// B 无密码页：/fn? 中转页 → 抠 wp_sign/ajaxdata/domain1/domain2 → POST 换直链
async fn legacy_lanzou_resolve(url: &str, pwd: &str) -> Result<(String, Option<u64>), String> {
    let cookie_jar = Arc::new(reqwest::cookie::Jar::default());
    let client = reqwest::Client::builder()
        .user_agent(BROWSER_UA)
        .cookie_provider(cookie_jar.clone())
        .timeout(std::time::Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|e| e.to_string())?;

    // 1) 文件页（跟随分享域名的 302）
    let page_url = client
        .get(url)
        .header(reqwest::header::REFERER, "https://lanzou.com/")
        .send()
        .await
        .map_err(|e| format!("文件页请求失败: {e}"))?
        .url()
        .clone();
    let html = client
        .get(page_url.clone())
        .send()
        .await
        .map_err(|e| format!("文件页请求失败: {e}"))?
        .text()
        .await
        .map_err(|e| e.to_string())?;

    // 分支 A：带密码页（JS 内嵌 isngis + ajaxfile.php）
    if let Some(sign) = js_var(&html, "isngis").filter(|s| !s.is_empty()) {
        let pwd = pwd.trim();
        if pwd.is_empty() {
            return Err("该链接需要访问密码".to_string());
        }
        let api = html
            .split(|c| c == '"' || c == '\'')
            .find(|seg| seg.contains("ajaxfile.php?file=") && seg.len() < 512)
            .ok_or("密码页缺少 ajaxfile 地址")?
            .to_string();
        let resp = client
            .post(&api)
            .header(reqwest::header::REFERER, page_url.as_str())
            .form(&[
                ("action", "downprocess"),
                ("sign", sign.as_str()),
                ("kd", "1"),
                ("p", pwd),
            ])
            .send()
            .await
            .map_err(|e| format!("密码提交失败: {e}"))?;
        let text = resp.text().await.map_err(|e| e.to_string())?;
        return parse_lanzou_json(&text)
            .map(|direct| (direct, lanzou_page_size(&html)))
            .ok_or_else(|| "访问密码校验未通过".to_string());
    }

    // 分支 B：无密码页（/fn? 中转）
    let fn_path = html
        .split(|c| c == '"' || c == '\'')
        .find(|seg| seg.contains("/fn?") && seg.len() < 512)
        .ok_or_else(|| "未找到解析接口（可能已改版）".to_string())?
        .to_string();
    let fn_url = if fn_path.starts_with("http://") || fn_path.starts_with("https://") {
        fn_path
    } else {
        format!("{}://{}{}", page_url.scheme(), host_of(page_url.as_str()), fn_path)
    };
    let fn_html = client
        .get(&fn_url)
        .header(reqwest::header::REFERER, page_url.as_str())
        .send()
        .await
        .map_err(|e| format!("中转页请求失败: {e}"))?
        .text()
        .await
        .map_err(|e| e.to_string())?;

    // 中转页 JS 变量：wp_sign 签名、ajaxdata webkey、ajaxfile 两个候选域
    let sign = js_var(&fn_html, "wp_sign").ok_or("中转页缺少 wp_sign")?;
    let webkey = js_var(&fn_html, "ajaxdata").ok_or("中转页缺少 ajaxdata")?;
    let domain1 = js_var(&fn_html, "domain1");
    let domain2 = js_var(&fn_html, "domain2");
    // 浏览器里 killdns/killdnsweb 脚本加载成功 → kd=1 + domain1；加载失败 → kd=0 + domain2
    let mut candidates: Vec<(String, i32)> = Vec::new();
    if let Some(d) = domain1.filter(|d| d.starts_with("http")) {
        candidates.push((d, 1));
    }
    if let Some(d) = domain2.filter(|d| d.starts_with("http")) {
        candidates.push((d, 0));
    }
    if candidates.is_empty() {
        return Err("中转页缺少 ajaxfile 域".to_string());
    }

    for (api, kd) in candidates {
        let resp = client
            .post(&api)
            .header(reqwest::header::REFERER, fn_url.as_str())
            .form(&[
                ("action", "downprocess"),
                ("websignkey", webkey.as_str()),
                ("signs", webkey.as_str()),
                ("sign", sign.as_str()),
                ("websign", ""),
                ("kd", if kd == 1 { "1" } else { "0" }),
                ("ves", "1"),
            ])
            .send()
            .await;
        let text = match resp {
            Ok(r) => r.text().await.unwrap_or_default(),
            Err(_) => continue,
        };
        if let Some(direct) = parse_lanzou_json(&text) {
            return Ok((direct, lanzou_page_size(&html)));
        }
    }
    Err("解析接口拒绝或全部候选域失败".to_string())
}

// ===================== 中国移动云盘（139）解析 =====================
//
// Core 边界说明（mobile139 v2 改版后无法收敛到 Core 入口）：Core
// cloud::mobile139 已下线旧 AES 加密通道（encryptMsg/PVGDwmcvfs1uV3d1
// 密钥族整体移除），分享直链 share_direct_link 改为 dlFromOutLinkV3 且
// 强制要求登录态 cred（匿名一律 200000401 IP 鉴权失败）。/api/dl 是
// 匿名代理解析（无任何 139 凭据），只能走旧的匿名 getContentInfoFromOutLink
// → presentURL 流程——该流程在 Core 已无对应实现，故 139 的加密通道、
// linkID 提取与解析编排保留在 Server，属 Server 独有而非重复。

/// 分享接口 AES-128-CBC 密钥（web 端硬编码，与 OpenList 驱动一致）
const YUN139_AES_KEY: &[u8; 16] = b"PVGDwmcvfs1uV3d1";
const YUN139_API_BASE: &str = "https://share-kd-njs.yun.139.com/yun-share";

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;
type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

/// 请求体加密：base64(随机IV16 + AES-128-CBC-PKCS7(JSON))
fn yun139_encrypt(payload: &str) -> String {
    let mut iv = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut iv);
    let enc = Aes128CbcEnc::new(YUN139_AES_KEY.into(), (&iv).into());
    let ct = enc.encrypt_padded_vec_mut::<Pkcs7>(payload.as_bytes());
    let mut buf = Vec::with_capacity(16 + ct.len());
    buf.extend_from_slice(&iv);
    buf.extend_from_slice(&ct);
    base64::engine::general_purpose::STANDARD.encode(buf)
}

/// 响应解密：base64(IV16 + 密文)；服务端偶尔直接返回明文 JSON
fn yun139_decrypt_body(text: &str) -> Result<Vec<u8>, String> {
    if text.trim_start().starts_with('{') {
        return Ok(text.as_bytes().to_vec());
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .map_err(|e| format!("响应 base64 解码失败: {e}"))?;
    if decoded.len() < 16 {
        return Err("响应过短无法解密".to_string());
    }
    let (iv, ct) = decoded.split_at(16);
    let dec = Aes128CbcDec::new(YUN139_AES_KEY.into(), iv.into());
    dec.decrypt_padded_vec_mut::<Pkcs7>(ct)
        .map_err(|e| format!("响应 AES 解密失败: {e}"))
}

/// 加密通道 POST，返回解密后的 JSON
async fn yun139_post(
    client: &reqwest::Client,
    pathname: &str,
    body: serde_json::Value,
) -> Result<serde_json::Value, String> {
    // serde_json 默认 BTreeMap 输出即键排序，满足 139 网关对签名体的排序要求
    let payload = serde_json::to_string(&body).map_err(|e| e.to_string())?;
    let resp = client
        .post(format!("{YUN139_API_BASE}{pathname}"))
        .header(reqwest::header::USER_AGENT, "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0")
        .header(reqwest::header::ACCEPT, "application/json, text/plain, */*")
        .header(reqwest::header::CONTENT_TYPE, "application/json;charset=UTF-8")
        .header("X-Deviceinfo", "||9|12.27.0|firefox|140.0|||linux unknown|1920X526|zh-CN|||")
        .header("hcy-cool-flag", "1")
        .header("CMS-DEVICE", "default")
        .header("x-m4c-caller", "PC")
        .header("X-Yun-Api-Version", "v1")
        .header(reqwest::header::ORIGIN, "https://yun.139.com")
        .header(reqwest::header::REFERER, "https://yun.139.com/")
        .body(yun139_encrypt(&payload))
        .send()
        .await
        .map_err(|e| format!("139 接口请求失败: {e}"))?;
    let text = resp.text().await.map_err(|e| e.to_string())?;
    let decrypted = yun139_decrypt_body(&text)?;
    serde_json::from_slice(&decrypted).map_err(|e| format!("139 响应解析失败: {e}"))
}

/// 从分享链接提取 linkID：shareweb/#/w/i/{id} 或 .../share/{id}[#密码]
fn yun139_link_id(url: &str) -> Option<String> {
    if let Some(idx) = url.find("/w/i/") {
        let rest = &url[idx + 5..];
        let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if !id.is_empty() {
            return Some(id);
        }
    }
    let rest = url.split("/share/").nth(1)?;
    let seg = rest.split(['?', '#']).next()?;
    let id = seg.trim().to_string();
    if id.is_empty() { None } else { Some(id) }
}

/// 139 分享解析（无需登录）：列出分享根目录 → 取第一个文件 → 换直链
async fn yun139_resolve(url: &str, pwd: &str) -> Result<ResolvedFile, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())?;
    let link_id = yun139_link_id(url).ok_or("无法识别分享链接ID")?;
    let passwd = pwd.trim().to_string();

    // 1) 列分享根目录内容
    let list = yun139_post(
        &client,
        "/richlifeApp/devapp/IOutLink/getOutLinkInfoV6",
        serde_json::json!({
            "getOutLinkInfoReq": {
                "account": "",
                "linkID": link_id,
                "passwd": passwd,
                "pCaID": "root",
            }
        }),
    ).await?;
    let co_id = list
        .pointer("/data/coLst/0/coID")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if co_id.is_empty() {
        let has_folder = list.pointer("/data/caLst/0/caID").is_some();
        return Err(if has_folder {
            "分享根目录是文件夹，请分享单个文件".to_string()
        } else {
            "分享为空或已失效".to_string()
        });
    }

    // 2) 换直链（未登录场景返回 presentURL）
    let info = yun139_post(
        &client,
        "/richlifeApp/devapp/IOutLink/getContentInfoFromOutLink",
        serde_json::json!({
            "getContentInfoFromOutLinkReq": {
                "contentId": co_id,
                "linkID": link_id,
                "passwd": passwd,
                "account": "",
            }
        }),
    ).await?;
    let direct = info
        .pointer("/data/contentInfo/presentURL")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if direct.is_empty() {
        return Err("未获取到直链（分享可能要求登录）".to_string());
    }
    Ok((direct.to_string(), None))
}

// ===================== 统一端点 =====================

async fn resolve_any(target: &str, pwd: &str) -> Result<ResolvedFile, String> {
    if is_yun139_share_url(target) {
        yun139_resolve(target, pwd).await
    } else {
        lanzou_resolve(target, pwd).await
    }
}

/// GET /api/dl?u=<网盘分享链接>&p=<访问密码> → 302 直链；解析失败 302 兜底回分享页
/// HEAD /api/dl?... → 200 + Content-Length（解析直链并探测真实文件大小），供官网 probeSize 展示包体积
pub async fn resolve_dl(
    State(state): State<AppState>,
    method: axum::http::Method,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let target = params.get("u").map(|u| u.trim().to_string()).unwrap_or_default();
    let mut pwd = params.get("p").map(|p| p.trim().to_string()).unwrap_or_default();
    if pwd.is_empty() && state.db_ready {
        pwd = configured_download_pwd(&state.pool, &target).await;
    }
    if target.is_empty() || !(is_lanzou_url(&target) || is_yun139_share_url(&target)) || !target.starts_with("http") {
        return (StatusCode::BAD_REQUEST, "invalid link").into_response();
    }
    let ip = crate::sign::get_client_ip(
        headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()),
        headers.get("x-real-ip").and_then(|v| v.to_str().ok()),
        Some(peer.ip().to_string().as_str()),
        state.config.trust_proxy,
    );
    let cache_key = format!("{}|{}", target, pwd);
    let resolved = if rate_allow(&ip) {
        match cache_lookup(&cache_key) {
            Some(hit) => hit,
            None => {
                let result = resolve_any(&target, &pwd).await;
                let out = match &result {
                    Ok((direct, size)) => {
                        cache_store(&cache_key, Some((direct.clone(), *size)));
                        Some((direct.clone(), *size))
                    }
                    Err(e) => {
                        tracing::warn!("网盘直链解析失败 {}: {e}", host_of(&target));
                        cache_store(&cache_key, None);
                        None
                    }
                };
                out
            }
        }
    } else {
        None
    };
    // 命中直链 → 302 直链；限流/解析失败 → 302 回分享页（用户手动点一次，服务不中断）
    let fallback = (StatusCode::FOUND, [("location", target.as_str())]).into_response();
    match resolved {
        Some((direct, size)) => {
            // HEAD 探测：返回真实文件大小，官网据此显示「约 xx MB」。
            // 优先用解析时从分享页提取的大小；CDN 不拦 HEAD 时再回退直链探测
            if method == axum::http::Method::HEAD {
                let len = match size {
                    Some(len) if len > 0 => Some(len),
                    _ => probe_direct_size(&direct).await,
                };
                if let Some(len) = len {
                    return axum::response::Response::builder()
                        .status(StatusCode::OK)
                        .header(axum::http::header::CONTENT_LENGTH, len.to_string())
                        .body(axum::body::Body::empty())
                        .unwrap();
                }
            }
            (StatusCode::FOUND, [("location", direct.as_str())]).into_response()
        }
        None => fallback,
    }
}

/// 探测直链文件大小（HEAD Content-Length），失败返回 None（回退 302 行为）
async fn probe_direct_size(direct: &str) -> Option<u64> {
    let client = reqwest::Client::builder()
        .user_agent(BROWSER_UA)
        .timeout(std::time::Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .ok()?;
    let resp = client.head(direct).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let len = resp.content_length().unwrap_or(0);
    if len > 0 { Some(len) } else { None }
}

#[cfg(test)]
mod tests {
    use super::{is_lanzou_url, is_yun139_share_url, lanzou_page_size};

    // ── 域名判定（Core parse_share_url provider_id 判定 + 漂移域兜底） ──

    #[test]
    fn lanzou_domain_family_via_core_parser() {
        // Core 11 盘域名族单点：lanzou[a-z]?.com + lanz(n|vf|pv|ou?i|ou?u|ou?x|ou?e).
        for host in ["lanzoui", "lanzn", "lanzvf", "lanzpv", "lanzou", "lanzouu", "lanzoux"] {
            assert!(
                is_lanzou_url(&format!("https://{host}.com/s/abc123")),
                "host={host}"
            );
        }
        assert!(is_lanzou_url("https://lanzn.org/#/s/xyz789"));
        // 非分享路径形态不误判为蓝奏（Core 解析需要 /s/ 或 #/s/）
        assert!(!is_lanzou_url("https://lanzoui.com/other"));
        // 漂移域 lanosu 系：Core 域名族外，Server 宽松判定兜底
        assert!(is_lanzou_url("https://lanosu.com/s/abc123"));
        assert!(!is_lanzou_url("https://pan.baidu.com/s/1abc"));
        assert!(!is_lanzou_url(""));
    }

    #[test]
    fn parse_share_url_representative_providers() {
        use xianyu_core::cloud::parser::parse_share_url;
        // 各盘代表性用例（从 Core parser 测试精选，锚定 Server 侧依赖的 API 形态）
        let baidu = parse_share_url("https://pan.baidu.com/s/1AbC_d-9?pwd=xy12").unwrap();
        assert_eq!(baidu.provider_id, "baidu");
        assert_eq!(baidu.share_id, "AbC_d-9");
        assert_eq!(baidu.passcode.as_deref(), Some("xy12"));

        let quark = parse_share_url("https://pan.quark.cn/s/abc123#访问码:xy99").unwrap();
        assert_eq!(quark.provider_id, "quark");
        assert_eq!(quark.passcode.as_deref(), Some("xy99"));

        let e189 = parse_share_url("https://cloud.189.cn/t/AbCdEf?accessCode=8899").unwrap();
        assert_eq!(e189.provider_id, "ecloud189");
        assert_eq!(e189.passcode.as_deref(), Some("8899"));

        let p139 = parse_share_url("https://yun.139.com/shareweb/#/w/i/abcDEF123").unwrap();
        assert_eq!(p139.provider_id, "mobile139");
        assert_eq!(p139.share_id, "abcDEF123");

        let lz = parse_share_url("https://lanzoui.com/s/abc123?pwd=lz99").unwrap();
        assert_eq!(lz.provider_id, "lanzou");
        assert_eq!(lz.passcode.as_deref(), Some("lz99"));

        assert!(parse_share_url("https://example.com/s/xxx").is_none());
    }


    #[test]
    fn yun139_share_forms() {
        assert!(is_yun139_share_url("https://yun.139.com/shareweb/#/w/i/abcDEF123"));
        assert!(is_yun139_share_url("https://yun.139.com/shareweb/#/w/i/ShArE99?pwd=1"));
        // /share/{id} 形态：Core 域名族未覆盖，保留既有判定
        assert!(is_yun139_share_url("https://yun.139.com/share/abc123"));
        assert!(!is_yun139_share_url("https://yun.139.com/other"));
        assert!(!is_yun139_share_url("https://pan.baidu.com/share/abc"));
    }

    // ── Core resolve 路径：share_parse_json 直链提取（纯函数） ──

    #[test]
    fn core_lanzou_direct_extraction() {
        use serde_json::json;
        // 单文件页：Core parse_share 解析成功，token 即直链。
        let ok = json!({
            "providerId": "lanzou",
            "files": [{ "id": "u", "name": "a.flac", "isDir": false, "size": 0,
                        "token": "https://dev.lanrar.com/file/abc" }],
            "directPlayable": true,
        });
        assert_eq!(
            super::core_lanzou_direct(&ok),
            Some("https://dev.lanrar.com/file/abc".to_string())
        );
        // 页面解析失败：Core 回填 token=分享页地址（不含 /file/）→ 视为未解析（回落 Server 编排）。
        let fallback = json!({
            "providerId": "lanzou",
            "files": [{ "id": "u", "name": "a.flac", "isDir": false, "size": 0,
                        "token": "https://lanzoui.com/s/abc" }],
            "directPlayable": true,
        });
        assert_eq!(super::core_lanzou_direct(&fallback), None);
        // 多文件页：子页地址（解析失败回填）被跳过，取首个直链。
        let multi = json!({
            "providerId": "lanzou",
            "files": [
                { "id": "a", "name": "x.flac", "token": "https://sub.lanzouw.com/file123.html" },
                { "id": "b", "name": "y.mp3", "token": "https://dev.lanrar.com/file/def" },
            ],
            "directPlayable": true,
        });
        assert_eq!(
            super::core_lanzou_direct(&multi),
            Some("https://dev.lanrar.com/file/def".to_string())
        );
        // 缺 files / 空数组 / 缺 token → None。
        assert_eq!(super::core_lanzou_direct(&json!({})), None);
        assert_eq!(super::core_lanzou_direct(&json!({ "files": [] })), None);
        assert_eq!(
            super::core_lanzou_direct(&json!({ "files": [{ "id": "a" }] })),
            None
        );
    }

    // ── 分享页 meta 大小解析（Core parse_meta_page_size 内核） ──

    #[test]
    fn meta_page_size_extraction() {
        let html = r#"<meta name="description" content="文件大小：18.3 M" />"#;
        assert_eq!(lanzou_page_size(html), Some(19_188_940));
        assert_eq!(lanzou_page_size("文件大小:2.5 G"), Some(2_684_354_560));
        assert_eq!(lanzou_page_size("文件大小：800 K"), Some(819_200));
        // 「B」等未列单位按 M 处理（Core 与旧实现逐行同语义）
        assert_eq!(lanzou_page_size("文件大小：512 B"), Some(536_870_912));
        assert_eq!(lanzou_page_size("文件大小：0 M"), None);
        assert_eq!(lanzou_page_size("没有大小标注"), None);
    }

    /// 真实链路验证：NETDISK_TEST_URL / NETDISK_TEST_PWD 环境变量提供分享链接与密码。
    /// 蓝奏云应解析出直链；139 分享下载强制登录（匿名 presentURL 多为空），
    /// 解析失败时由 /api/dl 兜底 302 回分享页，本测试对 139 允许失败但打印原因。
    #[tokio::test]
    #[ignore]
    async fn real_netdisk_resolution() {
        let url = std::env::var("NETDISK_TEST_URL").unwrap_or_default();
        if url.is_empty() {
            return;
        }
        let pwd = std::env::var("NETDISK_TEST_PWD").unwrap_or_default();
        let is_139 = super::is_yun139_share_url(&url);
        match super::resolve_any(&url, &pwd).await {
            Ok((direct, size)) => {
                println!("direct={direct} size={size:?}");
                assert!(direct.starts_with("http"), "unexpected direct url: {direct}");
            }
            Err(e) => {
                assert!(is_139, "非 139 链接解析失败: {e}");
                println!("139 匿名解析失败（预期行为，由 /api/dl 兜底）: {e}");
            }
        }
    }
}
