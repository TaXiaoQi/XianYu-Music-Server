/**
 * 后台移动端固定设计稿宽度。
 *
 * Android「显示大小」等系统缩放会改变 CSS 视口宽度（小号显示约 480px，正常显示约 360px）。
 * 移动端后台按 480px 视口设计，这里锁定 layout viewport，让浏览器统一缩放适配物理屏幕：
 * 系统显示大小、机型宽度变化时保持同一套排版与比例，而不是把 480px 的排版压到 360px 后错位。
 */
export const MOBILE_DESIGN_WIDTH = 480

export const MOBILE_VIEWPORT_CONTENT = `width=${MOBILE_DESIGN_WIDTH}, viewport-fit=cover`
export const DESKTOP_VIEWPORT_CONTENT = 'width=device-width, initial-scale=1.0'

export function isMobileViewportPath(path: string): boolean {
  return path === '/m' || path.startsWith('/m/')
}

export function syncAdminViewport(path: string, doc: Document = document): void {
  if (typeof document === 'undefined') return
  const meta = doc.querySelector('meta[name="viewport"]') as HTMLMetaElement | null
  if (!meta) return
  const content = isMobileViewportPath(path)
    ? MOBILE_VIEWPORT_CONTENT
    : DESKTOP_VIEWPORT_CONTENT
  if (meta.getAttribute('content') !== content) {
    meta.setAttribute('content', content)
  }
}
