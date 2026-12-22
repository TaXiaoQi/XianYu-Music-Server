use rand::Rng;
use serde_json::Value;
use sqlx::MySqlPool;

pub fn parse_body(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or(Value::Null)
}

pub fn str_of(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string()
}

pub fn int_of(v: &Value, key: &str) -> i64 {
    v.get(key)
        .and_then(|x| {
            x.as_i64()
                .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
        })
        .unwrap_or(0)
}

pub fn bool_of(v: &Value, key: &str) -> bool {
    match v.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => s == "1" || s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

pub fn is_valid_email(email: &str) -> bool {
    let email = email.trim();
    if email.is_empty() || !email.contains('@') || email.contains(' ') {
        return false;
    }
    let mut parts = email.split('@');
    let local = parts.next().unwrap_or("");
    let domain = parts.next().unwrap_or("");
    let rest = parts.next();
    !local.is_empty()
        && !domain.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && rest.is_none()
}

pub fn extract_id(data: &Value) -> String {
    for key in ["ciyuanxi_id", "user_id", "id", "uid"] {
        let v = str_of(data, key);
        if !v.trim().is_empty() {
            return v.trim().to_string();
        }
        if let Some(n) = data.get(key).and_then(|x| x.as_i64()) {
            return n.to_string();
        }
    }
    String::new()
}

pub fn validate_ciyuanxi_id(id: &str) -> Result<(), &'static str> {
    let len = id.chars().count();
    if len < 6 || len > 20 {
        return Err("弦予号长度为 6-20 个字符");
    }
    for c in id.chars() {
        if !c.is_ascii_alphanumeric() {
            return Err("弦予号只能包含字母或数字");
        }
    }
    Ok(())
}

fn is_cjk_char(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
        || ('\u{3400}'..='\u{4dbf}').contains(&c)
        || ('\u{f900}'..='\u{faff}').contains(&c)
}

pub fn validate_nickname(nickname: &str, min: usize, max: usize) -> Result<(), &'static str> {
    let len = nickname.chars().count();
    if len < min || len > max {
        return Err("昵称长度不符合要求");
    }
    for c in nickname.chars() {
        if !c.is_ascii_alphanumeric() && !is_cjk_char(c) {
            return Err("昵称仅支持字母、数字、汉字");
        }
    }
    Ok(())
}

pub fn default_nickname(ciyuanxi_id: &str) -> String {
    format!("弦予{}", ciyuanxi_id)
}

/// 版本号比较（复用 Core 单点 `xianyu_core::version::compare_versions`，
/// 桌面 TS 语义：任意段数、`[._+]` 分隔、数字/字母边界拆分、prerelease<stable）。
/// 对外保留 i32 签名（-1/0/1），调用方（system/version.rs、admin/version.rs、
/// plugin_service.rs）无需改动。
///
/// 与旧实现的已知行为差异（Core 语义为准，均有测试锚定）：
/// - `v`/`V` 前缀剥离：`v2.0.1` 与 `2.0.1` 相等（旧实现靠正则截取，结果恰同）；
/// - 任意段数：`1.2.3.4 > 1.2.3`（旧实现把两者都截成三段判等，属旧实现缺陷修复）；
/// - 两边都非数字形状（如 `abc` vs `abd`）：旧实现双方解析失败判等，Core 按字符串
///   字典序比较；
/// - 预发布判定改为 token 级（`1.0.0-beta < 1.0.0` 语义不变）。
pub fn compare_version_code(a: &str, b: &str) -> i32 {
    match xianyu_core::version::compare_versions(a, b) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

pub fn random_hex(len: usize) -> String {
    let mut rng = rand::thread_rng();
    (0..len).map(|_| format!("{:02x}", rng.gen::<u8>())).collect()
}

pub fn random_int(min: i64, max: i64) -> i64 {
    let mut rng = rand::thread_rng();
    rng.gen_range(min..=max)
}

pub async fn resolve_role_by_email(_pool: &MySqlPool, _email: &str) -> String {
    "member".to_string()
}

#[cfg(test)]
mod tests {
    use super::compare_version_code as cmp;

    #[test]
    fn prerelease_dot_separated_numbers_are_ordered() {
        assert_eq!(cmp("2.0.1-beta.6", "2.0.1-beta.5"), 1);
        assert_eq!(cmp("2.0.1-beta.5", "2.0.1-beta.6"), -1);
    }

    #[test]
    fn prerelease_number_separated_variants_are_ordered() {
        assert_eq!(cmp("2.0.1-beta6", "2.0.1-beta5"), 1);
        assert_eq!(cmp("2.0.1-beta-2", "2.0.1-beta-1"), 1);
    }

    #[test]
    fn stable_beats_prerelease_and_newer_patch_wins() {
        assert_eq!(cmp("2.0.1", "2.0.1-beta.9"), 1);
        assert_eq!(cmp("2.0.2", "2.0.1"), 1);
        assert_eq!(cmp("2.0.1-beta.5", "2.0.1-beta.5"), 0);
    }

    // ── 切换 Core compare_versions 后的语义差异回归锚 ──

    #[test]
    fn v_prefix_is_stripped() {
        // 旧实现靠正则截取结果恰同；Core 显式剥 v/V 前缀。
        assert_eq!(cmp("v2.0.1", "2.0.1"), 0);
        assert_eq!(cmp("V 2.0.1", "2.0.1"), 0);
        assert_eq!(cmp("v2.0.2", "2.0.1"), 1);
    }

    #[test]
    fn arbitrary_segment_count() {
        // 差异修复：旧实现把 1.2.3.4 截成三段与 1.2.3 判等；Core 任意段数缺段补 0。
        assert_eq!(cmp("1.2.3.4", "1.2.3"), 1);
        assert_eq!(cmp("1.0", "1.0.0.0"), 0);
    }

    #[test]
    fn digit_letter_boundary_split_and_multi_separator() {
        // Core：数字/字母边界拆分，`[._-+]` 任意混用。
        assert_eq!(cmp("1-2-3", "1.2.3"), 0);
        assert_eq!(cmp("1.2.3-beta_1", "1.2.3-beta.1"), 0);
        assert_eq!(cmp("1.2.3b", "1.2.3a"), 1);
    }

    #[test]
    fn both_non_numeric_shapes_compare_lexicographically() {
        // 差异：旧实现双方解析失败判等；Core 按小写字符串字典序（不崩）。
        assert_eq!(cmp("abc", "abd"), -1);
        assert_eq!(cmp("abc", "abc"), 0);
    }

    #[test]
    fn numeric_prerelease_tail_ordering() {
        // token 级预发布排序，与旧实现「-后首个数字串」在常规形态下结论一致。
        assert_eq!(cmp("1.0.0-alpha", "1.0.0-beta"), -1);
        assert_eq!(cmp("1.0.0-alpha.1", "1.0.0-alpha"), 1);
        assert_eq!(cmp("1.0.0-beta", "1.0.0"), -1);
    }
}
