// 关于页配置的共享类型与各平台默认值（桌面端 / 移动端管理页共用，避免两处默认值漂移）

export interface AcknowledgementsItem {
  name: string
  url: string
}

export interface AboutConfig {
  officialSiteUrl: string
  updateEnabled: boolean
  projectUrl: string
  joinGroupUrl: string
  referenceProjects: AcknowledgementsItem[]
  acknowledgements: AcknowledgementsItem[]
}

export type AboutPlatformKey = 'desktop' | 'mobile' | 'watch'

export const ABOUT_PLATFORMS: { key: AboutPlatformKey; label: string }[] = [
  { key: 'desktop', label: '桌面端' },
  { key: 'mobile', label: '移动端' },
  { key: 'watch', label: '腕上端' },
]

export const DESKTOP_ABOUT_DEFAULTS: AboutConfig = {
  officialSiteUrl: 'https://xianyumusic.cn',
  updateEnabled: true,
  projectUrl: 'https://github.com/TaXiaoQi/XianYu-Music-Desktop',
  joinGroupUrl: 'https://qm.qq.com/q/kvteWSD8yY',
  referenceProjects: [
    { name: 'Lycia Player', url: 'https://github.com/Billy636/LyciaMusic' },
    { name: 'BakaMusic', url: 'https://github.com/Zencok/BakaMusic' },
  ],
  acknowledgements: [
    { name: '@Billy636', url: 'https://github.com/Billy636' },
    { name: '@Zencok', url: 'https://github.com/Zencok' },
    { name: '@kiomosu', url: 'https://github.com/kiomosu' },
  ],
}

export const MOBILE_ABOUT_DEFAULTS: AboutConfig = {
  ...DESKTOP_ABOUT_DEFAULTS,
  projectUrl: 'https://github.com/TaXiaoQi/XianYu-Music-Mobile',
  referenceProjects: [
    { name: '弦予音乐桌面端', url: 'https://github.com/TaXiaoQi/XianYu-Music-Desktop' },
    { name: 'BakaMusic', url: 'https://github.com/Zencok/BakaMusic' },
    { name: 'BiliPai', url: 'https://github.com/jay3-yy/BiliPai/releases' },
    { name: 'RawS', url: 'https://github.com/QFDY-GZC/RawS-Music' },
  ],
  acknowledgements: [
    { name: '@Zencok', url: 'https://github.com/Zencok' },
    { name: '@jay3-yy', url: 'https://github.com/jay3-yy' },
    { name: '@QFDY-GZC', url: 'https://github.com/QFDY-GZC' },
  ],
}

export const WATCH_ABOUT_DEFAULTS: AboutConfig = {
  ...DESKTOP_ABOUT_DEFAULTS,
  referenceProjects: [
    { name: '弦予音乐移动端', url: 'https://github.com/TaXiaoQi/XianYu-Music-Mobile' },
  ],
}

export function aboutDefaultsOf(platform: AboutPlatformKey): AboutConfig {
  if (platform === 'mobile') return MOBILE_ABOUT_DEFAULTS
  if (platform === 'watch') return WATCH_ABOUT_DEFAULTS
  return DESKTOP_ABOUT_DEFAULTS
}

/** 深拷贝默认值，避免表单直接修改共享常量里的数组/对象 */
export function cloneAboutConfig(cfg: AboutConfig): AboutConfig {
  return {
    ...cfg,
    referenceProjects: cfg.referenceProjects.map(i => ({ ...i })),
    acknowledgements: cfg.acknowledgements.map(i => ({ ...i })),
  }
}
