//! 版本平台/系统/安装包白名单 Server 内单点。
//!
//! 此前 `admin/version.rs` 与 `handlers/system/version.rs` 各持一份
//! default_system / normalize_system / system_label，安装包格式白名单
//! normalize_pkg 仅 admin 侧使用、share_download 侧持有第三份系统枚举——
//! 三处收敛到本模块，避免新增平台/系统时三处漂移。
//!
//! 行为零变化：仅消除逐字符重复的实现副本；admin-web 前端 TypeScript 份
//! 为跨语言副本，本模块不覆盖（其注释已锚定与服务端逐字一致）。

/// 平台默认系统：mobile→android / watch→wearos / 其余（desktop）→windows。
pub(crate) fn default_system(platform: &str) -> &'static str {
    match platform {
        "mobile" => "android",
        "watch" => "wearos",
        _ => "windows",
    }
}

/// 平台合法系统枚举（与 admin-web versionMeta.ts 逐字一致）。
pub(crate) fn allowed_systems(platform: &str) -> &'static [&'static str] {
    match platform {
        "mobile" => &["android", "harmonyos", "ios"],
        "watch" => &["wearos", "ohos", "watchos"],
        _ => &["windows", "linux", "macos"],
    }
}

/// 系统白名单归一：非法值回落平台默认系统（trim，不转小写，与原实现一致）。
pub(crate) fn normalize_system(platform: &str, raw: &str) -> String {
    let r = raw.trim();
    if allowed_systems(platform).contains(&r) {
        r.to_string()
    } else {
        default_system(platform).to_string()
    }
}

/// 安装包格式白名单归一：trim + 小写后校验，非法值返回空串（「通用」槽位）。
pub(crate) fn normalize_pkg(platform: &str, raw: &str) -> String {
    let allowed: &[&str] = match platform {
        "mobile" => &["apk", "hap", "app", "ipa", "zip", "7z", "rar"],
        "watch" => &["apk", "hap", "app", "zip", "7z", "rar"],
        _ => &["exe", "msi", "deb", "rpm", "appimage", "dmg", "pkg", "zip", "7z", "rar"],
    };
    let r = raw.trim().to_lowercase();
    if allowed.contains(&r.as_str()) {
        r
    } else {
        String::new()
    }
}

/// 系统 → 展示名（与 admin-web versionMeta.ts 逐字一致）。
pub(crate) fn system_label(platform: &str, system: &str) -> &'static str {
    match (platform, system) {
        ("mobile", "harmonyos") => "鸿蒙 HarmonyOS",
        ("mobile", "ios") => "iOS",
        ("mobile", _) => "Android",
        ("watch", "wearos") => "WearOS",
        ("watch", "ohos") => "鸿蒙 HarmonyOS",
        ("watch", "watchos") => "watchOS",
        (_, "linux") => "Linux",
        (_, "macos") => "macOS",
        _ => "Windows",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_system_matches_contract() {
        assert_eq!(default_system("mobile"), "android");
        assert_eq!(default_system("watch"), "wearos");
        assert_eq!(default_system("desktop"), "windows");
        assert_eq!(default_system("anything"), "windows");
    }

    #[test]
    fn normalize_system_falls_back_to_default() {
        assert_eq!(normalize_system("mobile", "harmonyos"), "harmonyos");
        assert_eq!(normalize_system("mobile", " ios "), "ios");
        assert_eq!(normalize_system("mobile", "symbian"), "android");
        assert_eq!(normalize_system("watch", "ohos"), "ohos");
        assert_eq!(normalize_system("watch", "rtos"), "wearos");
        assert_eq!(normalize_system("desktop", "linux"), "linux");
        assert_eq!(normalize_system("desktop", "dos"), "windows");
    }

    #[test]
    fn normalize_pkg_whitelist() {
        assert_eq!(normalize_pkg("mobile", " APK "), "apk");
        assert_eq!(normalize_pkg("mobile", "exe"), "");
        assert_eq!(normalize_pkg("desktop", "AppImage"), "appimage");
        assert_eq!(normalize_pkg("watch", "ipa"), "");
        assert_eq!(normalize_pkg("desktop", ""), "");
    }

    #[test]
    fn system_label_matches_contract() {
        assert_eq!(system_label("mobile", "harmonyos"), "鸿蒙 HarmonyOS");
        assert_eq!(system_label("mobile", "android"), "Android");
        assert_eq!(system_label("watch", "wearos"), "WearOS");
        assert_eq!(system_label("desktop", "windows"), "Windows");
    }
}
