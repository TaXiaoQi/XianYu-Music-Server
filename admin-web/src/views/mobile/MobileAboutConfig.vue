<template>
  <div class="mobile-page">
    <!-- 页面头部 -->
    <section class="mobile-page-head">
      <div class="mobile-head-info">
        <div class="mobile-head-title">关于页配置</div>
        <div class="mobile-head-desc">按客户端平台分别配置关于页的官网、检查更新、项目地址等入口，保存后由对应平台客户端下发。</div>
      </div>
      <button class="mobile-btn primary" :disabled="saving" @click="save">{{ saving ? '保存中...' : '保存配置' }}</button>
    </section>

    <div class="platform-tabs">
      <button
        v-for="p in PLATFORMS"
        :key="p.key"
        class="platform-tab"
        :class="{ active: platform === p.key }"
        @click="switchPlatform(p.key)"
      >{{ p.label }}</button>
    </div>

    <div v-if="loading" class="mobile-empty">加载中...</div>

    <template v-else>
      <!-- 官网入口 -->
      <section class="mobile-card about-section">
        <h3 class="mobile-card-title">官网入口</h3>
        <div class="about-field">
          <label>官网链接</label>
          <input v-model="form.officialSiteUrl" class="mobile-input" type="text" placeholder="https://..." />
        </div>
      </section>

      <!-- 加入群组入口 -->
      <section class="mobile-card about-section">
        <h3 class="mobile-card-title">加入群组入口</h3>
        <div class="about-field">
          <label>群组链接</label>
          <input v-model="form.joinGroupUrl" class="mobile-input" type="text" placeholder="https://..." />
        </div>
      </section>

      <!-- 检查更新入口 -->
      <section class="mobile-card about-section">
        <h3 class="mobile-card-title">检查更新入口</h3>
        <label class="switch-row">
          <input v-model="form.updateEnabled" type="checkbox" />
          <span>显示检查更新按钮</span>
        </label>
      </section>

      <!-- 项目地址 -->
      <section class="mobile-card about-section">
        <h3 class="mobile-card-title">项目地址</h3>
        <div class="about-field">
          <label>项目链接</label>
          <input v-model="form.projectUrl" class="mobile-input" type="text" placeholder="https://..." />
        </div>
      </section>

      <!-- 参考项目 -->
      <section class="mobile-card about-section">
        <h3 class="mobile-card-title">参考项目</h3>
        <div v-for="(item, index) in form.referenceProjects" :key="index" class="about-list-item">
          <div class="about-field">
            <label>项目名</label>
            <input v-model="item.name" class="mobile-input" type="text" placeholder="项目名" />
          </div>
          <div class="about-field">
            <label>项目链接</label>
            <input v-model="item.url" class="mobile-input" type="text" placeholder="https://..." />
          </div>
          <button type="button" class="mobile-btn danger about-list-remove" @click="removeItem('referenceProjects', index)">删除</button>
        </div>
        <button type="button" class="mobile-btn" @click="addItem('referenceProjects')">＋ 添加参考项目</button>
      </section>

      <!-- 致谢名单 -->
      <section class="mobile-card about-section">
        <h3 class="mobile-card-title">致谢名单</h3>
        <div v-for="(item, index) in form.acknowledgements" :key="index" class="about-list-item">
          <div class="about-field">
            <label>名字</label>
            <input v-model="item.name" class="mobile-input" type="text" placeholder="名字" />
          </div>
          <div class="about-field">
            <label>主页链接</label>
            <input v-model="item.url" class="mobile-input" type="text" placeholder="https://..." />
          </div>
          <button type="button" class="mobile-btn danger about-list-remove" @click="removeItem('acknowledgements', index)">删除</button>
        </div>
        <button type="button" class="mobile-btn" @click="addItem('acknowledgements')">＋ 添加成员</button>
      </section>

      <p class="about-hint">留空名字的条目会被忽略；三个平台的配置独立存储、互不影响。参考项目点击后以弹窗展示全部条目，致谢名单展示在「参考项目」旁的「致谢名单」弹窗中。</p>
    </template>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { adminApi, showToast } from '@/api/client'
import {
  ABOUT_PLATFORMS,
  aboutDefaultsOf,
  cloneAboutConfig,
} from '@/utils/aboutConfig'
import type { AboutConfig, AboutPlatformKey } from '@/utils/aboutConfig'
import './MobilePage.css'

const loading = ref(true)
const saving = ref(false)
const platform = ref<AboutPlatformKey>('desktop')
const defaultConfig = computed(() => aboutDefaultsOf(platform.value))
const form = ref<AboutConfig>(cloneAboutConfig(aboutDefaultsOf('desktop')))
const PLATFORMS = ABOUT_PLATFORMS

function switchPlatform(key: AboutPlatformKey) {
  if (platform.value === key || loading.value || saving.value) return
  platform.value = key
  loadConfig()
}

async function loadConfig() {
  loading.value = true
  const res = await adminApi<Partial<AboutConfig>>('get_about_config_admin', { platform: platform.value })
  if (res.code === 200 && res.data) {
    const defaults = cloneAboutConfig(defaultConfig.value)
    form.value = {
      ...defaults,
      ...res.data,
      referenceProjects: Array.isArray(res.data.referenceProjects)
        ? res.data.referenceProjects.map(i => ({ name: i?.name || '', url: i?.url || '' }))
        : defaults.referenceProjects,
      acknowledgements: Array.isArray(res.data.acknowledgements)
        ? res.data.acknowledgements.map(i => ({ name: i?.name || '', url: i?.url || '' }))
        : defaults.acknowledgements,
    }
  } else {
    showToast(res.msg || '加载配置失败')
  }
  loading.value = false
}

function addItem(list: 'referenceProjects' | 'acknowledgements') {
  form.value[list].push({ name: '', url: '' })
}

function removeItem(list: 'referenceProjects' | 'acknowledgements', index: number) {
  form.value[list].splice(index, 1)
}

async function save() {
  saving.value = true
  const res = await adminApi('save_about_config', {
    platform: platform.value,
    ...form.value,
    updateEnabled: form.value.updateEnabled ? 1 : 0,
  })
  saving.value = false
  if (res.code === 200) {
    showToast('保存成功', 'success')
  } else {
    showToast(res.msg || '保存失败')
  }
}

onMounted(loadConfig)
</script>

<style scoped>
.mobile-page-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}
.mobile-head-title {
  font-size: 18px;
  font-weight: 850;
  color: var(--text);
}
.mobile-head-desc {
  margin-top: 4px;
  font-size: 12px;
  color: var(--text-muted);
  line-height: 1.5;
}
.mobile-page-head .mobile-btn {
  flex: 0 0 auto;
  white-space: nowrap;
}

.platform-tabs {
  display: inline-flex;
  gap: 4px;
  padding: 4px;
  margin-bottom: 14px;
  background: var(--control-bg, var(--card-solid));
  border: 1px solid var(--border);
  border-radius: 12px;
}
.platform-tab {
  border: none;
  background: transparent;
  color: var(--text-light);
  padding: 8px 14px;
  border-radius: 9px;
  font-size: 13px;
  font-weight: 700;
  cursor: pointer;
}
.platform-tab.active {
  background: var(--accent-soft);
  color: var(--accent);
}

.about-section {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.about-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.about-field label {
  font-size: 13px;
  font-weight: 700;
  color: var(--text-light);
}
.switch-row {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 13px;
  font-weight: 700;
  color: var(--text-light);
}
.switch-row input {
  width: 20px;
  height: 20px;
  accent-color: var(--accent);
}
.about-list-item {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px;
  border: 1px solid var(--border);
  border-radius: 14px;
  background: var(--control-bg, var(--card-solid));
}
.about-list-remove {
  align-self: flex-end;
}
.about-hint {
  margin: 0;
  font-size: 12px;
  line-height: 1.6;
  color: var(--text-muted);
}
</style>
