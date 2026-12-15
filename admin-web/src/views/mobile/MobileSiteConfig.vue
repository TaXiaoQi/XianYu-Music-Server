<template>
  <div class="mobile-page">
    <div v-if="loading" class="mobile-card mobile-empty">加载中...</div>

    <template v-else>
      <!-- 当前 Logo 预览 -->
      <div class="mobile-card">
        <h3 class="mobile-card-title">当前 Logo</h3>
        <div class="logo-preview-row">
          <div class="logo-preview-box">
            <img :src="previewUrl || siteLogoUrl" alt="站点 Logo" class="logo-preview-img" />
          </div>
          <div class="logo-preview-info">
            <span class="mobile-badge">浏览器标签页</span>
            <div class="favicon-chip">
              <img :src="previewUrl || siteLogoUrl" alt="favicon" class="favicon-img" />
            </div>
            <p class="mobile-muted lock-hint">建议使用 512×512 以内、透明底的 PNG 图片，正方形效果最佳。</p>
          </div>
        </div>
      </div>

      <!-- 上传新 Logo -->
      <div class="mobile-card mobile-form">
        <h3 class="mobile-card-title">上传新 Logo</h3>
        <input ref="fileInput" type="file" accept="image/png,image/jpeg,image/webp,image/gif" style="display:none" @change="onFileChange" />
        <button class="mobile-btn" @click="fileInput?.click()">选择图片</button>
        <p class="mobile-muted file-name">{{ fileName || '未选择图片' }}</p>

        <div v-if="previewUrl" class="new-preview">
          <img :src="previewUrl" alt="新 Logo 预览" class="new-preview-img" />
          <span>新 Logo 预览</span>
        </div>

        <div class="mobile-actions">
          <button class="mobile-btn primary" :disabled="saving || !hasNewImage" @click="upload">
            {{ saving ? '上传中...' : '上传并保存' }}
          </button>
          <button v-if="hasNewImage" class="mobile-btn" :disabled="saving" @click="reset">取消</button>
        </div>
      </div>
      <!-- 备案信息 -->
      <div class="mobile-card mobile-form">
        <h3 class="mobile-card-title">备案信息</h3>
        <p class="mobile-muted">配置后展示在页脚，存入数据库，重新部署不会丢失。</p>
        <label class="mobile-field">
          <span>ICP 备案号</span>
          <input v-model="icpInput" type="text" maxlength="60" placeholder="例如：粤ICP备2024XXXXXXX号-1" />
        </label>
        <label class="mobile-field">
          <span>公网安备号</span>
          <input v-model="psInput" type="text" maxlength="60" placeholder="例如：粤公网安备 4403XXXXXXX号" />
        </label>
        <div class="mobile-actions">
          <button class="mobile-btn primary" :disabled="savingBeian" @click="saveBeian">
            {{ savingBeian ? '保存中...' : '保存备案信息' }}
          </button>
        </div>
      </div>
      <!-- 插件格式规则 -->
      <div class="mobile-card">
        <h3 class="mobile-card-title">插件格式规则</h3>
        <p class="mobile-muted">
          插件格式判定（lx / musicfree / anime 等）由内置规则与覆盖配置合并生效；覆盖配置写入
          plugin_format_rules 键，留空即为内置默认。保存前服务端会校验所有 pattern 正则可编译。
        </p>

        <div v-if="rulesLoading" class="mobile-muted">加载中...</div>
        <template v-else>
          <div class="rules-meta">
            <span>规则版本：<code>{{ mergedRules?.rulesVersion || '-' }}</code></span>
            <button class="mobile-btn" @click="showMerged = !showMerged">
              {{ showMerged ? '收起当前规则' : '查看当前合并规则' }}
            </button>
          </div>
          <pre v-if="showMerged && mergedRules" class="rules-json">{{ mergedJson }}</pre>

          <label class="mobile-field">
            <span>覆盖配置（JSON，键：lxPatterns / musicfreePatterns / musicfreeExcludePatterns / animePatterns / songLevelErrorPatterns / qualityUnsupportedPatterns / platformBannedPatterns）</span>
            <textarea
              v-model="rulesText"
              rows="8"
              spellcheck="false"
              class="rules-textarea"
              placeholder='例如：{"lxPatterns":[{"pattern":"MY_LX_MARK","desc":"自定义 lx 特征"}]}'
            ></textarea>
          </label>
          <p v-if="overrideEmpty" class="mobile-muted">当前未设置覆盖配置，全部使用内置默认规则。</p>

          <div class="mobile-actions">
            <button class="mobile-btn primary" :disabled="savingRules" @click="saveRules">
              {{ savingRules ? '保存中...' : '保存规则' }}
            </button>
            <button class="mobile-btn danger" :disabled="savingRules || overrideEmpty" @click="resetRules">
              恢复内置默认
            </button>
          </div>
        </template>
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { adminApi, showToast } from '@/api/client'
import { loadSiteLogo, setSiteLogo, setSiteBeian, siteLogoUrl, siteIcp, sitePs } from '@/utils/siteLogo'
import { mobileConfirm } from '@/utils/mobileDialog'
import './MobilePage.css'

const loading = ref(true)
const saving = ref(false)
const fileInput = ref<HTMLInputElement | null>(null)
const fileName = ref('')
const selectedImage = ref('')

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

// ===== 插件格式规则（与桌面版 SiteConfig.vue 同接口） =====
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
  if (!(await mobileConfirm('确认恢复内置默认规则？将清除当前的覆盖配置。', { danger: true }))) return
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
.mobile-field > span {
  color: var(--text-light);
  font-size: 12px;
  font-weight: 800;
}
.mobile-field input {
  padding: 10px 12px;
  border-radius: 12px;
  border: 1px solid var(--border);
  background: var(--control-bg);
  color: var(--text);
  font-size: 14px;
  outline: none;
}
.logo-preview-row {
  display: flex;
  align-items: center;
  gap: 16px;
}
.logo-preview-box {
  width: 96px;
  height: 96px;
  flex-shrink: 0;
  border: 1px solid var(--border);
  border-radius: 18px;
  background: var(--control-bg);
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
}
.logo-preview-img {
  width: 100%;
  height: 100%;
  object-fit: contain;
}
.logo-preview-info {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}
.favicon-chip {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 36px;
  height: 36px;
  border: 1px solid var(--border);
  border-radius: 9px;
  background: var(--control-bg);
}
.favicon-img {
  width: 22px;
  height: 22px;
  object-fit: contain;
}
.lock-hint {
  line-height: 1.5;
}
.file-name {
  word-break: break-all;
}
.new-preview {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 12px;
  border: 1px dashed var(--border);
  border-radius: 14px;
  background: var(--control-bg);
}
.new-preview-img {
  width: 48px;
  height: 48px;
  border-radius: 10px;
  object-fit: contain;
  background: var(--card);
  flex-shrink: 0;
}
.new-preview span {
  font-size: 13px;
  font-weight: 800;
  color: var(--text-light);
}
/* ===== 插件格式规则 ===== */
.rules-meta {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  font-size: 12px;
  color: var(--text-light);
  margin: 8px 0 10px;
}
.rules-meta code {
  background: var(--control-bg);
  padding: 2px 6px;
  border-radius: 6px;
  font-size: 11px;
}
.rules-json {
  margin: 0 0 10px;
  padding: 10px 12px;
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--control-bg);
  font-size: 11px;
  line-height: 1.5;
  max-height: 260px;
  overflow: auto;
  white-space: pre;
  color: var(--text-muted);
}
.rules-textarea {
  font-family: Consolas, Monaco, monospace;
  font-size: 12px;
  min-height: 140px;
  resize: vertical;
  line-height: 1.5;
}
</style>