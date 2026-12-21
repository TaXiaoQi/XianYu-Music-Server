import { ref } from 'vue'

// 外链图片改写为同源路径，避免混合内容/防盗链问题
export function normalizeFeedbackImgUrl(u: string): string {
  if (u.startsWith('http://') || u.startsWith('https://')) {
    try {
      const parsed = new URL(u, window.location.origin)
      if (parsed.origin !== window.location.origin) {
        return window.location.origin + parsed.pathname + parsed.search
      }
      return u
    } catch {
      return u
    }
  }
  return u
}

// 视频附件按扩展名分流（服务端 GIF 原样存 .gif、视频存 .mp4，图片仍是 .jpg）；
// 本地预览是 data URL（data:video/mp4;base64,...），同样按 video 渲染
export function isVideoUrl(u: string): boolean {
  return u.startsWith('data:video/') || u.split('?')[0].toLowerCase().endsWith('.mp4')
}

// 附件大小上限（与后端 feedback_media 分档同口径：图片/GIF ≤8MB，MP4 ≤16MB）
export const FEEDBACK_MAX_IMAGE_BYTES = 8 * 1024 * 1024
export const FEEDBACK_MAX_VIDEO_BYTES = 16 * 1024 * 1024

// 仅放行服务端能落盘的栅格图格式（SVG/HEIC 等会被服务端静默丢弃，前端提前拦截）
const FEEDBACK_IMAGE_TYPES = ['image/jpeg', 'image/png', 'image/webp', 'image/gif']
const FEEDBACK_IMAGE_EXTS = ['jpg', 'jpeg', 'png', 'webp', 'gif']

function fileExt(name: string): string {
  const i = name.lastIndexOf('.')
  return i >= 0 ? name.slice(i + 1).toLowerCase() : ''
}

export function isMp4File(file: File): boolean {
  return file.type === 'video/mp4' || fileExt(file.name) === 'mp4'
}

export function isGifFile(file: File): boolean {
  return file.type === 'image/gif' || fileExt(file.name) === 'gif'
}

// 管理端上传校验：GIF/MP4 原样透传（重编码会杀动画/破坏封装，服务端再做 magic 校验）；
// 返回错误提示，null 表示通过
export function checkFeedbackFile(file: File): string | null {
  if (isMp4File(file)) {
    return file.size > FEEDBACK_MAX_VIDEO_BYTES ? `视频 ${file.name} 超过 16MB，已跳过` : null
  }
  const looksLikeImage =
    FEEDBACK_IMAGE_TYPES.includes(file.type) || FEEDBACK_IMAGE_EXTS.includes(fileExt(file.name)) || isGifFile(file)
  if (!looksLikeImage) {
    return '仅支持 JPG / PNG / WebP / GIF / MP4 视频'
  }
  return file.size > FEEDBACK_MAX_IMAGE_BYTES ? `图片 ${file.name} 超过 8MB，已跳过` : null
}

// 读取附件为 data URL；失败时 reject 带文件名的 Error
export function readFeedbackFile(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result || ''))
    reader.onerror = () => reject(new Error(file.name))
    reader.readAsDataURL(file)
  })
}

// 解析反馈附件 JSON 数组（桌面端/移动端共用）：只保留 http(s) 或站内路径并归一化为同源地址
export function parseFeedbackImages(raw?: string | null): string[] {
  if (!raw) return []
  try {
    const arr = JSON.parse(raw)
    return Array.isArray(arr)
      ? arr
          .filter((u): u is string => typeof u === 'string' && (u.startsWith('http') || u.startsWith('/')))
          .map(normalizeFeedbackImgUrl)
      : []
  } catch {
    return []
  }
}

export function itemImages(item: { images?: string | null }): string[] {
  return parseFeedbackImages(item.images)
}

export function resolveItemImages(item: { resolve_images?: string | null }): string[] {
  return parseFeedbackImages(item.resolve_images)
}

// 缩略图堆叠偏移（仅显示第一张，后几张错位叠放并显示数量角标）
export function stackThumbStyle(i: number, total: number): Record<string, string> {
  if (total <= 1) return {}
  const offset = Math.min(i, 3) * 5
  return {
    left: `${offset}px`,
    top: `${offset}px`,
    zIndex: String(total - i),
  }
}

// 反馈图片缩略图 + 全屏图片查看器
export function useFeedbackImageViewer() {
  const imageViewerVisible = ref(false)
  const imageViewerList = ref<string[]>([])
  const imageViewerIndex = ref(0)
  const imageViewerReady = ref(false)

  function openImageViewer(imgs: string[], index: number) {
    imageViewerList.value = imgs
    imageViewerIndex.value = index
    imageViewerReady.value = false
    imageViewerVisible.value = true
  }
  function closeImageViewer() {
    imageViewerVisible.value = false
    imageViewerList.value = []
  }
  function nextImage() {
    if (imageViewerList.value.length === 0) return
    imageViewerIndex.value = (imageViewerIndex.value + 1) % imageViewerList.value.length
    imageViewerReady.value = false
  }
  function prevImage() {
    if (imageViewerList.value.length === 0) return
    imageViewerIndex.value = (imageViewerIndex.value - 1 + imageViewerList.value.length) % imageViewerList.value.length
    imageViewerReady.value = false
  }
  function onViewerKeydown(e: KeyboardEvent) {
    if (!imageViewerVisible.value) return
    if (e.key === 'Escape') {
      closeImageViewer()
      return
    }
    if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
      // 视频获得焦点时方向键留给播放器快进/快退，不切换附件
      const target = e.target as HTMLElement | null
      if (target?.tagName === 'VIDEO' || document.activeElement?.tagName === 'VIDEO') return
      if (e.key === 'ArrowRight') nextImage()
      else prevImage()
    }
  }

  return {
    imageViewerVisible,
    imageViewerList,
    imageViewerIndex,
    imageViewerReady,
    openImageViewer,
    closeImageViewer,
    nextImage,
    prevImage,
    onViewerKeydown,
    itemImages,
    resolveItemImages,
    stackThumbStyle,
  }
}
