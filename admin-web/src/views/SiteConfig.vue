<template>
  <div class="site-config-page">
    <!-- 页面头部动效 -->
    <Transition name="fade-down" appear>
      <div class="page-header">
      <div>
        <h2 class="page-title">Logo 配置</h2>
        <p class="page-desc">上传站点 Logo，用于后台登录页、侧边栏及浏览器标签页图标，保存后即时生效。</p>
      </div>
    </div>
    </Transition>

    <Transition name="fade-up" appear>
      <div v-if="loading" class="state-box">
      <span class="loader"></span>
      加载中...
    </div>
      <div v-else class="config-card">
      <div class="section-title">当前 Logo</div>

      <div class="preview-row">
        <div class="preview-box">
          <img :src="previewUrl || siteLogoUrl" alt="站点 Logo" class="preview-img" />
        </div>
        <div class="preview-info">
          <p class="preview-label">浏览器标签页</p>
          <div class="favicon-chip">
            <img :src="previewUrl || siteLogoUrl" alt="favicon" class="favicon-img" />
          </div>
          <p class="preview-hint">建议使用 512×512 以内、透明底的 PNG 图片，正方形的效果最佳。</p>
        </div>
      </div>

      <div class="upload-row">
        <input ref="fileInput" type="file" accept="image/png,image/jpeg,image/webp,image/gif" class="file-input" @change="onFileChange" />
        <button class="btn-pick" @click="fileInput?.click()">选择图片</button>
        <span class="file-name">{{ fileName || '未选择图片' }}</span>
      </div>

      <div v-if="previewUrl" class="preview-new">
        <img :src="previewUrl" alt="新 Logo 预览" class="preview-new-img" />
        <span>新 Logo 预览</span>
      </div>

      <div class="actions">
        <button class="btn-save" :disabled="saving || !hasNewImage" @click="upload">
          <span v-if="saving" class="spinner"></span>
          {{ saving ? '上传中...' : '上传并保存' }}
        </button>
        <button v-if="hasNewImage" class="btn-cancel" :disabled="saving" @click="reset">取消</button>
      </div>
    </div>
    </Transition>

    <Transition name="fade-up" appear>
      <div v-if="!loading" class="config-card beian-card">
        <div class="section-title">备案信息</div>
        <p class="beian-hint">配置后展示在后台侧边栏、登录页与移动版页脚，存入数据库，重新部署不会丢失。</p>
        <div class="beian-form">
          <label class="beian-field">
            <span>ICP 备案号</span>
            <input v-model="icpInput" type="text" maxlength="60" placeholder="例如：粤ICP备2024XXXXXXX号-1" />
          </label>
          <label class="beian-field">
            <span>公网安备号</span>
            <input v-model="psInput" type="text" maxlength="60" placeholder="例如：粤公网安备 4403XXXXXXX号" />
          </label>
          <div class="actions">
            <button class="btn-save" :disabled="savingBeian" @click="saveBeian">
              <span v-if="savingBeian" class="spinner"></span>
              {{ savingBeian ? '保存中...' : '保存备案信息' }}
            </button>
          </div>
        </div>
      </div>
    </Transition>

    <Transition name="fade-up" appear>
      <div v-if="!loading" class="config-card rules-card">
        <div class="section-title">插件格式规则</div>
        <p class="rules-hint">
          插件格式判定（lx / musicfree / anime 等）由内置规则与下方覆盖配置合并生效；
          覆盖配置写入 site_configs 的 plugin_format_rules 键，留空即为内置默认。
          保存前服务端会校验所有 pattern 正则可编译，非法正则将被拒绝。
        </p>

        <div v-if="rulesLoading" class="rules-loading">加载中...</div>
        <template v-else>
          <div class="rules-meta">
            <span>当前生效规则版本：<code>{{ mergedRules?.rulesVersion || '-' }}</code></span>
            <button class="btn-ghost" @click="toggleMergedView">
              {{ showMerged ? '收起当前规则' : '查看当前合并规则' }}
            </button>
          </div>
          <pre v-if="showMerged && mergedRules" class="rules-json readonly">{{ mergedJson }}</pre>

          <label class="rules-field">
            <span>覆盖配置（JSON，键：lxPatterns / musicfreePatterns / musicfreeExcludePatterns / animePatterns / songLevelErrorPatterns / qualityUnsupportedPatterns / platformBannedPatterns）</span>
            <textarea
              v-model="rulesText"
              rows="10"
              spellcheck="false"
              placeholder='例如：{"lxPatterns":[{"pattern":"MY_LX_MARK","desc":"自定义 lx 特征"}]}'
            ></textarea>
          </label>
          <p v-if="overrideEmpty" class="rules-note">当前未设置覆盖配置，全部使用内置默认规则。</p>

          <div class="actions">
            <button class="btn-save" :disabled="savingRules" @click="saveRules">
              <span v-if="savingRules" class="spinner"></span>
              {{ savingRules ? '保存中...' : '保存规则' }}
            </button>
            <button class="btn-cancel" :disabled="savingRules || overrideEmpty" @click="resetRules">
              恢复内置默认
            </button>
          </div>
        </template>
      </div>
    </Transition>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { adminApi, showToast } from '@/api/client'
import { loadSiteLogo, setSiteLogo, setSiteBeian, siteLogoUrl, siteIcp, sitePs } from '@/utils/siteLogo'

const loading = ref(true)
const saving = ref(false)
const fileInput = ref<HTMLInputElement | null>(null)
const fileName = ref('')
const selectedImage = ref<string>('')

const previewUrl = computed(() => selectedImage.value)
const hasNewImage = computed(() => !!selectedImage.value)

function onFileChange(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  if (!/^image\/(png|jpeg|webp|gif)$/.test(file.type)) {
    showToast('只支持 PNG/JPG/WEBP/GIF 图片')
    return
  }
  fileName.value = file.name
  const reader = new FileReader()
  reader.onload = () => {
    selectedImage.value = String(reader.result || '')
  }
  reader.readAsDataURL(file)
}

function reset() {
  fileName.value = ''
  selectedImage.value = ''
  if (fileInput.value) fileInput.value.value = ''
}

async function upload() {
  if (!hasNewImage.value) return
  saving.value = true
  const res = await adminApi<{ logo_url: string }>('upload_site_logo', { image: selectedImage.value })
  saving.value = false
  if (res.code === 200 && res.data?.logo_url) {
    setSiteLogo(res.data.logo_url)
    showToast('站点 Logo 已更新', 'success')
    reset()
  } else {
    showToast(res.msg || '上传失败')
  }
}

onMounted(async () => {
  await loadSiteLogo()
  icpInput.value = siteIcp.value
  psInput.value = sitePs.value
  loading.value = false
  loadRules()
})

// ===== 备案信息 =====
const savingBeian = ref(false)
const icpInput = ref('')
const psInput = ref('')

async function saveBeian() {
  savingBeian.value = true
  const res = await adminApi<{ icp: string; ps: string }>('update_site_beian', {
    icp: icpInput.value.trim(),
    ps: psInput.value.trim(),
  })
  savingBeian.value = false
  if (res.code === 200) {
    setSiteBeian(icpInput.value.trim(), psInput.value.trim())
    showToast('备案信息已更新', 'success')
  } else {
    showToast(res.msg || '保存失败')
  }
}

// ===== 插件格式规则 =====
const rulesLoading = ref(false)
const savingRules = ref(false)
const showMerged = ref(false)
const mergedRules = ref<{
  rulesVersion: string
  lxPatterns: unknown[]
  musicfreePatterns: unknown[]
  musicfreeExcludePatterns: unknown[]
  animePatterns: unknown[]
  songLevelErrorPatterns: unknown[]
  qualityUnsupportedPatterns: unknown[]
  platformBannedPatterns: unknown[]
} | null>(null)
const overrideEmpty = ref(true)
const rulesText = ref('')

const mergedJson = computed(() => {
  if (!mergedRules.value) return ''
  return JSON.stringify(mergedRules.value, null, 2)
})

function toggleMergedView() {
  showMerged.value = !showMerged.value
}

async function loadRules() {
  rulesLoading.value = true
  const res = await adminApi<{
    merged: NonNullable<typeof mergedRules.value>
    override: Record<string, unknown> | null
  }>('get_plugin_format_rules')
  rulesLoading.value = false
  if (res.code === 200 && res.data) {
    mergedRules.value = res.data.merged
    const override = res.data.override
    const hasOverride = override && typeof override === 'object' && Object.keys(override).length > 0
    overrideEmpty.value = !hasOverride
    rulesText.value = hasOverride ? JSON.stringify(override, null, 2) : ''
  } else {
    showToast(res.msg || '插件格式规则加载失败')
  }
}

async function saveRules() {
  let rules: Record<string, unknown>
  const text = rulesText.value.trim()
  if (text === '') {
    rules = {}
  } else {
    try {
      const parsed = JSON.parse(text)
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
        showToast('覆盖配置必须是 JSON 对象')
        return
      }
      rules = parsed
    } catch (e) {
      showToast('JSON 解析失败：' + (e instanceof Error ? e.message : String(e)))
      return
    }
  }
  savingRules.value = true
  const res = await adminApi<{ rulesVersion: string }>('set_plugin_format_rules', { rules })
  savingRules.value = false
  if (res.code === 200 && res.data) {
    mergedRules.value = { ...mergedRules.value, ...(res.data as any) }
    overrideEmpty.value = Object.keys(rules).length === 0
    showToast('插件格式规则已更新', 'success')
  } else {
    showToast(res.msg || '保存失败')
  }
}

async function resetRules() {
  if (!window.confirm('确认恢复内置默认规则？将清除当前的覆盖配置。')) return
  savingRules.value = true
  const res = await adminApi<{ rulesVersion: string }>('set_plugin_format_rules', { reset: true })
  savingRules.value = false
  if (res.code === 200 && res.data) {
    mergedRules.value = { ...mergedRules.value, ...(res.data as any) }
    overrideEmpty.value = true
    rulesText.value = ''
    showToast('已恢复内置默认规则', 'success')
  } else {
    showToast(res.msg || '恢复失败')
  }
}
</script>

<style scoped>
.site-config-page {
  max-width: 760px;
  margin: 0 auto;
}

/* ===== 备案信息 ===== */
.beian-card {
  margin-top: 16px;
}
.beian-hint {
  font-size: 12.5px;
  color: var(--text-secondary, #8a8f99);
  margin: 0 0 14px;
}
.beian-form {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.beian-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 13px;
  font-weight: 600;
}
.beian-field input {
  font-weight: 500;
  padding: 10px 12px;
  border-radius: 10px;
  border: 1px solid var(--border-color, #e5e7eb);
  background: var(--bg-input, #f7f8fa);
  color: var(--text-primary, #1f2329);
  outline: none;
  transition: border-color 0.15s;
}
.beian-field input:focus {
  border-color: var(--primary-color, #ef4444);
}
.page-header {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 16px;
  margin-bottom: 20px;
}
.page-title {
  font-size: 22px;
  font-weight: 800;
  margin: 0 0 6px;
}
.page-desc {
  font-size: 13px;
  color: var(--text-muted);
  margin: 0;
  line-height: 1.6;
}
.btn-save {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  border: none;
  border-radius: 10px;
  background: var(--accent);
  color: var(--white);
  padding: 10px 20px;
  font-size: 14px;
  font-weight: 600;
  cursor: pointer;
  transition: all 0.2s;
}
.btn-save:hover:not(:disabled) {
  transform: translateY(-1px);
  box-shadow: 0 4px 14px rgba(0, 0, 0, 0.14);
}
.btn-save:disabled {
  opacity: 0.65;
  cursor: not-allowed;
}
.btn-cancel {
  border: 1px solid var(--border);
  background: transparent;
  color: var(--text-light);
  border-radius: 10px;
  padding: 10px 20px;
  font-size: 14px;
  font-weight: 600;
  cursor: pointer;
  transition: all 0.2s;
}
.btn-cancel:hover:not(:disabled) {
  border-color: var(--text-light);
  color: var(--text);
}
.spinner,
.loader {
  width: 14px;
  height: 14px;
  border: 2px solid rgba(255, 255, 255, 0.35);
  border-top-color: var(--white);
  border-radius: 50%;
  animation: spin 0.7s linear infinite;
}
.loader {
  width: 24px;
  height: 24px;
  border-color: var(--border);
  border-top-color: var(--accent);
}
.state-box {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 10px;
  min-height: 220px;
  color: var(--text-muted);
}
.config-card {
  background: var(--card-solid);
  border: 1px solid var(--border);
  border-radius: 16px;
  padding: 24px;
  box-shadow: 0 10px 30px rgba(0, 0, 0, 0.04);
}
.section-title {
  font-size: 15px;
  font-weight: 800;
  color: var(--text);
  margin: 0 0 16px;
}
.preview-row {
  display: flex;
  align-items: center;
  gap: 20px;
  margin-bottom: 20px;
}
.preview-box {
  width: 120px;
  height: 120px;
  border-radius: 16px;
  border: 1px solid var(--border);
  background: var(--control-bg);
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
  flex-shrink: 0;
}
.preview-img {
  width: 100%;
  height: 100%;
  object-fit: contain;
}
.preview-info {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.preview-label {
  font-size: 13px;
  font-weight: 600;
  color: var(--text-light);
  margin: 0;
}
.favicon-chip {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 40px;
  height: 40px;
  border-radius: 9px;
  border: 1px solid var(--border);
  background: var(--control-bg);
}
.favicon-img {
  width: 24px;
  height: 24px;
  object-fit: contain;
}
.preview-hint {
  font-size: 12px;
  color: var(--text-muted);
  margin: 0;
  max-width: 300px;
  line-height: 1.6;
}
.upload-row {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 16px;
}
.file-input {
  display: none;
}
.btn-pick {
  border: 1.5px solid var(--border);
  background: var(--control-bg);
  color: var(--text);
  border-radius: 10px;
  padding: 9px 18px;
  font-size: 14px;
  font-weight: 600;
  cursor: pointer;
  transition: all 0.2s;
}
.btn-pick:hover {
  border-color: var(--accent);
  color: var(--accent);
  background: var(--card-solid);
}
.file-name {
  font-size: 13px;
  color: var(--text-muted);
}
.preview-new {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 20px;
  padding: 12px;
  border: 1px dashed var(--border);
  border-radius: 12px;
  background: var(--control-bg);
}
.preview-new-img {
  width: 48px;
  height: 48px;
  border-radius: 10px;
  object-fit: contain;
  background: #fff;
}
.preview-new span {
  font-size: 13px;
  color: var(--text-light);
  font-weight: 600;
}
.actions {
  display: flex;
  gap: 12px;
}
@keyframes spin {
  to { transform: rotate(360deg); }
}
@media (max-width: 600px) {
  .preview-row {
    flex-direction: column;
    align-items: flex-start;
  }
}

/* ===== 插件格式规则 ===== */
.rules-card {
  margin-top: 16px;
}
.rules-hint {
  font-size: 12.5px;
  color: var(--text-secondary, #8a8f99);
  margin: 0 0 14px;
  line-height: 1.6;
}
.rules-loading {
  color: var(--text-muted);
  font-size: 13px;
  padding: 8px 0;
}
.rules-meta {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  font-size: 13px;
  color: var(--text-light);
  margin-bottom: 12px;
}
.rules-meta code {
  background: var(--control-bg);
  padding: 2px 6px;
  border-radius: 6px;
  font-size: 12px;
}
.btn-ghost {
  border: 1px solid var(--border);
  background: transparent;
  color: var(--text);
  border-radius: 8px;
  padding: 6px 12px;
  font-size: 12.5px;
  font-weight: 600;
  cursor: pointer;
  transition: all 0.2s;
}
.btn-ghost:hover {
  border-color: var(--accent);
  color: var(--accent);
}
.rules-json {
  margin: 0 0 14px;
  padding: 12px;
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--control-bg);
  font-size: 12px;
  line-height: 1.5;
  max-height: 320px;
  overflow: auto;
  white-space: pre;
}
.rules-json.readonly {
  color: var(--text-secondary, #6b7280);
}
.rules-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 13px;
  font-weight: 600;
  margin-bottom: 12px;
}
.rules-field textarea {
  font-weight: 500;
  font-family: Consolas, Monaco, monospace;
  font-size: 12.5px;
  padding: 10px 12px;
  border-radius: 10px;
  border: 1px solid var(--border-color, #e5e7eb);
  background: var(--bg-input, #f7f8fa);
  color: var(--text-primary, #1f2329);
  outline: none;
  resize: vertical;
  transition: border-color 0.15s;
}
.rules-field textarea:focus {
  border-color: var(--primary-color, #ef4444);
}
.rules-note {
  font-size: 12px;
  color: var(--text-muted);
  margin: 0 0 12px;
}

/* ===== 过渡动画 ===== */
.fade-down-enter-active, .fade-down-leave-active { transition: all 0.4s cubic-bezier(0.16, 1, 0.3, 1); }
.fade-down-enter-from { opacity: 0; transform: translateY(-12px); }
.fade-up-enter-active, .fade-up-leave-active { transition: all 0.4s cubic-bezier(0.16, 1, 0.3, 1); }
.fade-up-enter-from { opacity: 0; transform: translateY(12px); }
.config-card { animation: cardIn 0.4s cubic-bezier(0.16, 1, 0.3, 1) both; }
@keyframes cardIn { from { opacity: 0; transform: translateY(8px); } to { opacity: 1; transform: translateY(0); } }
</style>