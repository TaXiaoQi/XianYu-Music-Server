import { ref, computed } from 'vue'
import { showToast } from '@/api/client'
import { createFeedback } from '@/api/feedback'
import { checkFeedbackFile, readFeedbackFile } from './images'

// 新建事项弹窗（拖拽/选择附件：图片/GIF/MP4，最多 6 个）
export function useFeedbackCreateModal(options: { loadList: () => Promise<void> }) {
  const { loadList } = options

  const createModalVisible = ref(false)
  const createType = ref<'problem' | 'suggestion' | ''>('')
  const createPlatform = ref<'desktop' | 'mobile' | 'watch' | ''>('')
  const createTitle = computed(() => {
    if (createType.value === 'suggestion') return '功能建议'
    return '问题反馈'
  })
  const createContent = ref('')
  const createImages = ref<string[]>([])
  const createReading = ref(0)
  const createDragging = ref(false)
  const createSaving = ref(false)
  const createNotify = ref(false)
  const createFileInput = ref<HTMLInputElement | null>(null)
  // 每次打开/关闭弹窗递增，异步读取完成的旧回调据此丢弃，避免串入新弹窗
  let createSession = 0

  function openCreateModal() {
    createSession++
    createType.value = ''
    createPlatform.value = ''
    createContent.value = ''
    createImages.value = []
    createReading.value = 0
    createSaving.value = false
    createDragging.value = false
    createNotify.value = false
    createModalVisible.value = true
  }
  function closeCreateModal() {
    if (createSaving.value) return
    createSession++
    createReading.value = 0
    createModalVisible.value = false
  }
  function onCreateDragOver(e: DragEvent) {
    e.preventDefault()
    createDragging.value = true
  }
  function onCreateDragLeave() {
    createDragging.value = false
  }
  function onCreateDrop(e: DragEvent) {
    e.preventDefault()
    createDragging.value = false
    const files = e.dataTransfer?.files
    if (files && files.length > 0) {
      handleCreateFiles(Array.from(files))
    }
  }
  function onCreateFileChange(e: Event) {
    const input = e.target as HTMLInputElement
    if (!input.files) return
    handleCreateFiles(Array.from(input.files))
    input.value = ''
  }
  function handleCreateFiles(files: File[]) {
    // 已占用名额 = 已完成读取 + 仍在读取中，避免连续选择两批文件时突破 6 个上限
    const remaining = 6 - createImages.value.length - createReading.value
    if (remaining <= 0) {
      showToast('最多上传 6 个附件')
      return
    }
    const accepted = files.slice(0, remaining)
    const session = createSession
    for (const file of accepted) {
      const err = checkFeedbackFile(file)
      if (err) {
        showToast(err)
        continue
      }
      createReading.value++
      readFeedbackFile(file)
        .then((dataUrl) => {
          if (session !== createSession) return
          if (createImages.value.length >= 6) return
          createImages.value.push(dataUrl)
        })
        .catch(() => {
          if (session === createSession) showToast(`附件 ${file.name} 读取失败`)
        })
        .finally(() => {
          if (session === createSession) createReading.value = Math.max(0, createReading.value - 1)
        })
    }
  }
  function removeCreateImage(index: number) {
    createImages.value.splice(index, 1)
  }
  async function submitCreate() {
    if (createSaving.value) return
    if (createReading.value > 0) { showToast('附件读取中，请稍候'); return }
    if (!createType.value) { showToast('请选择事项类型'); return }
    if (!createPlatform.value) { showToast('请选择平台版本'); return }
    if (!createContent.value.trim()) {
      showToast('请填写内容')
      return
    }
    createSaving.value = true
    const res = await createFeedback({
      feedback_type: createType.value,
      platform: createPlatform.value,
      title: createTitle.value.trim(),
      content: createContent.value.trim(),
      images: createImages.value,
      notify_external: createNotify.value ? 1 : 0,
    })
    createSaving.value = false
    if (res.code === 200) {
      showToast('创建成功', 'success')
      closeCreateModal()
      await loadList()
    } else {
      showToast(res.msg || '创建失败')
    }
  }

  return {
    createModalVisible,
    createType,
    createPlatform,
    createTitle,
    createContent,
    createImages,
    createReading,
    createDragging,
    createSaving,
    createNotify,
    createFileInput,
    openCreateModal,
    closeCreateModal,
    onCreateDragOver,
    onCreateDragLeave,
    onCreateDrop,
    onCreateFileChange,
    handleCreateFiles,
    removeCreateImage,
    submitCreate,
  }
}
