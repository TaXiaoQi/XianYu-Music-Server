// 安装包文件名识别：从文件名推断 平台 / 系统 / 架构，识别结果仍可手动修正。
// 命名示例：
//   XianYu-Music_1.2.0_x64-setup.exe          → 桌面端 · Windows · x86_64
//   XianYu-Music_1.2.0_aarch64-setup.exe      → 桌面端 · Windows · ARM64
//   腕上端子v1.0.0-Watch-arm64.apk            → 腕上端 · WearOS · ARM64
//   app-armeabi-v7a-release.apk               → 移动端 · Android · ARM32(归一为平台支持项)
//   XianYu-Music_1.2.0_aarch64.dmg            → 桌面端 · macOS · ARM64

export type PlatformKey = 'desktop' | 'mobile' | 'watch'

export const PLATFORM_OPTIONS: { key: PlatformKey; label: string }[] = [
  { key: 'desktop', label: '桌面端' },
  { key: 'mobile', label: '移动端' },
  { key: 'watch', label: '腕上端' },
]

export const SYSTEM_OPTIONS: Record<PlatformKey, { key: string; label: string }[]> = {
  desktop: [
    { key: 'windows', label: 'Windows' },
    { key: 'linux', label: 'Linux' },
    { key: 'macos', label: 'macOS' },
  ],
  mobile: [
    { key: 'android', label: 'Android' },
    { key: 'harmonyos', label: '鸿蒙' },
    { key: 'ios', label: 'iOS' },
  ],
  watch: [
    { key: 'wearos', label: 'WearOS' },
    { key: 'ohos', label: '鸿蒙' },
    { key: 'watchos', label: 'watchOS' },
  ],
}

export const ARCH_OPTIONS: Record<PlatformKey, { key: string; label: string }[]> = {
  desktop: [
    { key: 'x86', label: 'x86_64' },
    { key: 'arm64', label: 'ARM64' },
  ],
  mobile: [{ key: 'arm64', label: 'ARM64' }],
  watch: [
    { key: 'arm32', label: 'ARM32' },
    { key: 'arm64', label: 'ARM64' },
  ],
}

export function platformLabelOf(platform: PlatformKey | ''): string {
  return PLATFORM_OPTIONS.find(p => p.key === platform)?.label || ''
}

export function systemLabelOf(platform: PlatformKey | '', system: string): string {
  if (!platform) return system
  return SYSTEM_OPTIONS[platform]?.find(s => s.key === system)?.label || system
}

export function archLabelOf(platform: PlatformKey | '', arch: string): string {
  if (!platform) return arch
  const hit = ARCH_OPTIONS[platform].find(a => a.key === arch)
  return hit ? hit.label : arch
}

export function defaultSystemOf(platform: PlatformKey): string {
  if (platform === 'mobile') return 'android'
  if (platform === 'watch') return 'wearos'
  return 'windows'
}

export function defaultArchOf(platform: PlatformKey): string {
  if (platform === 'desktop') return 'x86'
  return 'arm64'
}

export interface PackageMeta {
  platform: PlatformKey
  system: string
  arch: string
  pkg: string   // 安装包格式（扩展名），同一系统下不同格式各自独立槽位；无法归入时为 ''
}

// 各平台 / 系统支持的安装包格式选项（与服务端 normalize_pkg 的平台级白名单对齐）
export const PKG_META: Record<PlatformKey, Record<string, { key: string; label: string }[]>> = {
  desktop: {
    windows: [
      { key: 'exe', label: 'EXE' },
      { key: 'msi', label: 'MSI' },
      { key: 'zip', label: 'ZIP' },
      { key: '7z', label: '7Z' },
      { key: 'rar', label: 'RAR' },
    ],
    linux: [
      { key: 'deb', label: 'DEB' },
      { key: 'rpm', label: 'RPM' },
      { key: 'appimage', label: 'AppImage' },
      { key: 'zip', label: 'ZIP' },
      { key: '7z', label: '7Z' },
      { key: 'rar', label: 'RAR' },
    ],
    macos: [
      { key: 'dmg', label: 'DMG' },
      { key: 'pkg', label: 'PKG' },
      { key: 'zip', label: 'ZIP' },
      { key: '7z', label: '7Z' },
      { key: 'rar', label: 'RAR' },
    ],
  },
  mobile: {
    android: [{ key: 'apk', label: 'APK' }, { key: 'zip', label: 'ZIP' }, { key: '7z', label: '7Z' }, { key: 'rar', label: 'RAR' }],
    harmonyos: [{ key: 'hap', label: 'HAP' }, { key: 'app', label: 'APP' }, { key: 'zip', label: 'ZIP' }, { key: '7z', label: '7Z' }, { key: 'rar', label: 'RAR' }],
    ios: [{ key: 'ipa', label: 'IPA' }, { key: 'zip', label: 'ZIP' }, { key: '7z', label: '7Z' }, { key: 'rar', label: 'RAR' }],
  },
  watch: {
    wearos: [{ key: 'apk', label: 'APK' }, { key: 'zip', label: 'ZIP' }, { key: '7z', label: '7Z' }, { key: 'rar', label: 'RAR' }],
    ohos: [{ key: 'hap', label: 'HAP' }, { key: 'app', label: 'APP' }, { key: 'zip', label: 'ZIP' }, { key: '7z', label: '7Z' }, { key: 'rar', label: 'RAR' }],
    watchos: [{ key: 'zip', label: 'ZIP' }, { key: '7z', label: '7Z' }, { key: 'rar', label: 'RAR' }],
  },
}

export function pkgOptionsOf(platform: PlatformKey | '', system: string): { key: string; label: string }[] {
  if (!platform) return []
  return PKG_META[platform]?.[system] || []
}

export function pkgLabelOf(_platform: PlatformKey | '', pkg: string): string {
  if (!pkg) return ''
  for (const systems of Object.values(PKG_META)) {
    for (const options of Object.values(systems)) {
      const hit = options.find(o => o.key === pkg)
      if (hit) return hit.label
    }
  }
  return pkg.toUpperCase()
}

// 支持的安装包扩展名（含压缩包壳与常见移动端格式）
export const PACKAGE_ALLOWED_EXT = ['exe', 'msi', 'zip', '7z', 'rar', 'dmg', 'pkg', 'apk', 'hap', 'app', 'ipa', 'deb', 'rpm', 'appimage']

export function packageMetaLabel(meta: PackageMeta): string {
  const base = `${platformLabelOf(meta.platform)} · ${systemLabelOf(meta.platform, meta.system)} · ${archLabelOf(meta.platform, meta.arch)}`
  const pkg = pkgLabelOf(meta.platform, meta.pkg)
  return pkg ? `${base} · ${pkg}` : base
}

export interface PackageVersionInfo {
  main: string      // 主版本号，如 1.0.3
  betaNum: number   // beta 号，0 表示正式版
  version: string   // 完整版本号（beta 归一为表单的 -beta-N 格式）
}

// 从文件名提取版本号与渠道（正式版 / 测试版）：
//   XianYu-Music_1.0.3-beta3.apk     → 1.0.3 + beta 3
//   XianYu-Music_1.0.3-beta-3.apk    → 1.0.3 + beta 3
//   XianYu-Music_1.2.0_x64-setup.exe → 1.2.0 正式版
export function detectPackageVersion(fileName: string): PackageVersionInfo | null {
  const m = fileName.match(/(\d+)\.(\d+)\.(\d+)(?:[-._]beta[-._]?(\d+))?/i)
  if (!m) return null
  const main = `${m[1]}.${m[2]}.${m[3]}`
  const betaNum = m[4] ? parseInt(m[4], 10) : 0
  return { main, betaNum, version: betaNum > 0 ? `${main}-beta-${betaNum}` : main }
}

// 从文件名识别平台/系统/架构；无法识别平台时返回 null（由调用方提示手动选择）
export function detectPackageMeta(fileName: string): PackageMeta | null {
  const name = fileName.toLowerCase()
  const dot = name.lastIndexOf('.')
  const ext = dot >= 0 ? name.slice(dot + 1) : ''
  const has = (...kws: string[]) => kws.some(k => name.includes(k))

  // 架构关键词（先长后短，避免 x86 抢先命中 x86_64）
  let arch = ''
  if (has('aarch64', 'arm64', 'arm64-v8a', 'armv8')) arch = 'arm64'
  else if (has('x86_64', 'x64', 'win64', 'amd64')) arch = 'x86'
  else if (has('arm32', 'armv7', 'armeabi')) arch = 'arm32'
  else if (/(^|[^a-z0-9])x86([^a-z0-9]|$)/.test(name) || has('win32', 'ia32')) arch = 'x86'

  // 平台 + 系统
  let platform: PlatformKey | '' = ''
  let system = ''
  if (ext === 'dmg' || ext === 'pkg' || has('macos', 'darwin')) {
    platform = 'desktop'
    system = 'macos'
  } else if (ext === 'msi' || ext === 'exe' || has('windows')) {
    platform = 'desktop'
    system = 'windows'
  } else if (ext === 'deb' || ext === 'rpm' || ext === 'appimage' || has('linux')) {
    platform = 'desktop'
    system = 'linux'
  } else if (ext === 'apk' || ext === 'hap' || ext === 'app' || has('android', 'wearos')) {
    if (ext === 'hap' || ext === 'app' || has('ohos', 'harmony')) {
      // .hap/.app 始终是鸿蒙安装包格式（.app 为多 HAP 上架包），文件名里的
      // watch/wear 只决定归属腕上端还是移动端，不会被误归入 WearOS/Android 槽位
      platform = has('watch', 'wear') ? 'watch' : 'mobile'
      // 移动端系统枚举是 harmonyos，腕上端是 ohos（与服务端 normalize_system 对齐）
      system = platform === 'watch' ? 'ohos' : 'harmonyos'
    } else if (has('watch', 'wear')) {
      platform = 'watch'
      system = 'wearos'
    } else {
      platform = 'mobile'
      system = 'android'
    }
  } else if (ext === 'ipa' || has('ios', 'iphone', 'ipad')) {
    platform = 'mobile'
    system = 'ios'
  } else if (has('watch', 'wear')) {
    platform = 'watch'
    system = 'wearos'
  } else if (has('setup', 'installer', 'install')) {
    platform = 'desktop'
    system = 'windows'
  } else {
    return null
  }

  // 归一化到各平台支持的架构
  if (platform === 'mobile') arch = 'arm64'
  else if (platform === 'watch') {
    if (arch === 'x86') arch = 'arm64'
  } else if (platform === 'desktop') {
    if (arch === 'arm32') arch = 'x86'
  }
  if (!arch) arch = defaultArchOf(platform)

  // 安装包格式：取扩展名并归一到该平台 / 系统支持的格式列表
  const pkg = pkgOptionsOf(platform, system).some(o => o.key === ext) ? ext : ''
  return { platform, system, arch, pkg }
}
