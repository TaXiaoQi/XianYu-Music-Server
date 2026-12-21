import { describe, it, expect } from 'vitest'
import {
  DESKTOP_ABOUT_DEFAULTS,
  MOBILE_ABOUT_DEFAULTS,
  WATCH_ABOUT_DEFAULTS,
  aboutDefaultsOf,
  cloneAboutConfig,
} from '../aboutConfig'

describe('关于页共享默认配置', () => {
  it('按平台返回对应默认值', () => {
    expect(aboutDefaultsOf('desktop')).toBe(DESKTOP_ABOUT_DEFAULTS)
    expect(aboutDefaultsOf('mobile')).toBe(MOBILE_ABOUT_DEFAULTS)
    expect(aboutDefaultsOf('watch')).toBe(WATCH_ABOUT_DEFAULTS)
    expect(aboutDefaultsOf('mobile').projectUrl).toContain('XianYu-Music-Mobile')
  })

  it('cloneAboutConfig 深拷贝列表，修改表单不会污染共享默认值', () => {
    const cloned = cloneAboutConfig(DESKTOP_ABOUT_DEFAULTS)
    const originalCount = DESKTOP_ABOUT_DEFAULTS.referenceProjects.length
    cloned.referenceProjects.push({ name: 'x', url: 'https://x' })
    cloned.referenceProjects[0].name = 'changed'
    expect(DESKTOP_ABOUT_DEFAULTS.referenceProjects.length).toBe(originalCount)
    expect(DESKTOP_ABOUT_DEFAULTS.referenceProjects[0].name).not.toBe('changed')
    expect(cloned.acknowledgements).not.toBe(DESKTOP_ABOUT_DEFAULTS.acknowledgements)
  })
})
