import { describe, it, expect } from 'vitest'
import {
  isVideoUrl,
  checkFeedbackFile,
  useFeedbackImageViewer,
  parseFeedbackImages,
  itemImages,
  resolveItemImages,
  stackThumbStyle,
  FEEDBACK_MAX_IMAGE_BYTES,
  FEEDBACK_MAX_VIDEO_BYTES,
} from '../images'

function fakeFile(name: string, type: string, size: number): File {
  const file = new File(['x'], name, { type })
  Object.defineProperty(file, 'size', { value: size })
  return file
}

describe('反馈附件工具', () => {
  describe('isVideoUrl', () => {
    it('识别本站/外链 mp4（含查询串、大小写）与 data:video', () => {
      expect(isVideoUrl('/uploads/feedback/a.mp4')).toBe(true)
      expect(isVideoUrl('https://cdn.example.com/a.MP4?token=1')).toBe(true)
      expect(isVideoUrl('data:video/mp4;base64,AAAA')).toBe(true)
    })

    it('图片与 GIF 不误判为视频', () => {
      expect(isVideoUrl('/uploads/feedback/a.jpg')).toBe(false)
      expect(isVideoUrl('/uploads/feedback/a.gif')).toBe(false)
      expect(isVideoUrl('data:image/gif;base64,AAAA')).toBe(false)
    })
  })

  describe('checkFeedbackFile', () => {
    it('MP4 按 16MB 上限校验', () => {
      expect(checkFeedbackFile(fakeFile('a.mp4', 'video/mp4', FEEDBACK_MAX_VIDEO_BYTES))).toBeNull()
      expect(checkFeedbackFile(fakeFile('a.mp4', 'video/mp4', FEEDBACK_MAX_VIDEO_BYTES + 1))).toContain('16MB')
    })

    it('图片/GIF 按 8MB 上限校验', () => {
      expect(checkFeedbackFile(fakeFile('a.png', 'image/png', FEEDBACK_MAX_IMAGE_BYTES))).toBeNull()
      expect(checkFeedbackFile(fakeFile('a.gif', 'image/gif', FEEDBACK_MAX_IMAGE_BYTES + 1))).toContain('8MB')
      // 浏览器未给 type 时按扩展名兜底
      expect(checkFeedbackFile(fakeFile('a.JPG', '', 1024))).toBeNull()
    })

    it('拒绝服务端无法处理的格式（SVG/HEIC/可执行文件）', () => {
      expect(checkFeedbackFile(fakeFile('a.svg', 'image/svg+xml', 1024))).toContain('仅支持')
      expect(checkFeedbackFile(fakeFile('a.heic', 'image/heic', 1024))).toContain('仅支持')
      expect(checkFeedbackFile(fakeFile('a.exe', 'application/octet-stream', 1024))).toContain('仅支持')
    })
  })

  describe('附件列表解析', () => {
    it('parseFeedbackImages 过滤非法项并解析损坏 JSON', () => {
      expect(parseFeedbackImages('')).toEqual([])
      expect(parseFeedbackImages('not-json')).toEqual([])
      // 外链会归一化为当前站点同源路径，避免混合内容/防盗链
      expect(parseFeedbackImages(JSON.stringify(['/a.jpg', 'javascript:alert(1)', 123, 'https://cdn.example.com/b.mp4?x=1'])))
        .toEqual(['/a.jpg', `${window.location.origin}/b.mp4?x=1`])
    })

    it('itemImages / resolveItemImages 分别读取对应字段', () => {
      expect(itemImages({ images: JSON.stringify(['/a.png']) })).toEqual(['/a.png'])
      expect(resolveItemImages({ resolve_images: JSON.stringify(['/b.gif']) })).toEqual(['/b.gif'])
      expect(itemImages({})).toEqual([])
    })

    it('stackThumbStyle 单张无偏移，多张按索引错位', () => {
      expect(stackThumbStyle(0, 1)).toEqual({})
      expect(stackThumbStyle(1, 3)).toEqual({ left: '5px', top: '5px', zIndex: '2' })
    })
  })

  describe('useFeedbackImageViewer 键盘切换', () => {
    it('视频获得焦点时方向键不切换附件，Escape 仍可关闭', () => {
      const viewer = useFeedbackImageViewer()
      viewer.openImageViewer(['/a.jpg', '/b.mp4'], 0)
      const video = document.createElement('video')
      document.body.appendChild(video)
      window.addEventListener('keydown', viewer.onViewerKeydown)

      // 真实场景里 keydown 从获得焦点的 video 冒泡到 window，e.target 即 video
      video.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }))
      expect(viewer.imageViewerIndex.value).toBe(0)

      viewer.onViewerKeydown(new KeyboardEvent('keydown', { key: 'Escape' }))
      expect(viewer.imageViewerVisible.value).toBe(false)
      window.removeEventListener('keydown', viewer.onViewerKeydown)
      video.remove()
    })

    it('非视频焦点时方向键正常切换并循环', () => {
      const viewer = useFeedbackImageViewer()
      viewer.openImageViewer(['/a.jpg', '/b.jpg'], 0)
      viewer.onViewerKeydown(new KeyboardEvent('keydown', { key: 'ArrowRight' }))
      expect(viewer.imageViewerIndex.value).toBe(1)
      viewer.onViewerKeydown(new KeyboardEvent('keydown', { key: 'ArrowRight' }))
      expect(viewer.imageViewerIndex.value).toBe(0)
      viewer.onViewerKeydown(new KeyboardEvent('keydown', { key: 'ArrowLeft' }))
      expect(viewer.imageViewerIndex.value).toBe(1)
    })
  })
})
