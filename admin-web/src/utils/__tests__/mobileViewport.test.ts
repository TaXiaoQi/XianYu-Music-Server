import { beforeEach, describe, expect, it } from 'vitest'
import {
  DESKTOP_VIEWPORT_CONTENT,
  MOBILE_VIEWPORT_CONTENT,
  isMobileViewportPath,
  syncAdminViewport,
} from '@/utils/mobileViewport'

describe('mobileViewport', () => {
  beforeEach(() => {
    document.head.innerHTML = '<meta name="viewport" content="width=device-width, initial-scale=1.0">'
  })

  it('matches mobile admin routes only', () => {
    expect(isMobileViewportPath('/m')).toBe(true)
    expect(isMobileViewportPath('/m/feedback')).toBe(true)
    expect(isMobileViewportPath('/dashboard')).toBe(false)
    expect(isMobileViewportPath('/mobile-ish')).toBe(false)
  })

  it('locks mobile routes to the 480px design viewport', () => {
    syncAdminViewport('/m/feedback')
    const meta = document.querySelector('meta[name="viewport"]')
    expect(meta?.getAttribute('content')).toBe(MOBILE_VIEWPORT_CONTENT)
    expect(MOBILE_VIEWPORT_CONTENT).toContain('width=480')
  })

  it('restores device-width viewport when leaving mobile routes', () => {
    syncAdminViewport('/m/users')
    syncAdminViewport('/dashboard')
    const meta = document.querySelector('meta[name="viewport"]')
    expect(meta?.getAttribute('content')).toBe(DESKTOP_VIEWPORT_CONTENT)
  })
})
