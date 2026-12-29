<template>
  <div class="mobile-layout">
    <div class="mobile-bg" aria-hidden="true"></div>
    <header class="mobile-topbar">
      <div>
        <div class="mobile-kicker">弦予音乐</div>
      </div>
      <div class="top-actions">
        <button class="icon-btn notify-btn" :title="notifyLabel" @click="openNotify">
          <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/>
            <path d="M13.73 21a2 2 0 0 1-3.46 0"/>
          </svg>
          <span v-if="notify.pendingTotal > 0" class="notify-badge">{{ notify.pendingTotal }}</span>
        </button>
        <button class="icon-btn lang-btn" :title="t('切换语言')" @click="themeOpen = false; langOpen = true">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="9"/>
            <path d="M3 12h18M12 3c2.7 2.6 4 5.6 4 9s-1.3 6.4-4 9c-2.7-2.6-4-5.6-4-9s1.3-6.4 4-9z"/>
          </svg>
        </button>
        <button class="icon-btn theme-toggle" :title="`当前：${theme.modeLabel}`" :aria-label="`当前：${theme.modeLabel}`" @click="langOpen = false; themeOpen = true">
          <svg v-if="theme.isDark" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79Z" />
          </svg>
          <svg v-else width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="4" />
            <path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41" />
          </svg>
          <span class="theme-label">{{ theme.modeLabel }}</span>
        </button>
        <button class="logout-btn" title="退出登录" aria-label="退出登录" @click="handleLogout">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M9 21H5a2 2 0 01-2-2V5a2 2 0 012-2h4"/>
            <polyline points="16 17 21 12 16 7"/>
            <line x1="21" y1="12" x2="9" y2="12"/>
          </svg>
          <span class="logout-label">退出</span>
        </button>
      </div>
    </header>

    <main class="mobile-main">
      <router-view v-slot="{ Component, route: r }">
        <transition name="route-fade" mode="out-in">
          <component :is="sensitiveBlocked ? SensitiveNotice : Component" :key="r.path" />
        </transition>
      </router-view>
    </main>

    <footer class="mobile-icp">
      <a href="https://beian.miit.gov.cn/" target="_blank" rel="noopener">{{ siteIcp || '粤ICP备2026149270号-1' }}</a>
      <span class="icp-dot">·</span>
      <a :href="psBeianUrl" target="_blank" rel="noopener">{{ sitePs || '粤公网安备44010602017356号' }}</a>
    </footer>

    <nav class="mobile-tabbar">
      <router-link v-for="item in primaryTabs" :key="item.to" :to="item.to">
        <span class="tab-icon" v-html="item.icon"></span>
        <span class="tab-label">{{ item.label }}</span>
      </router-link>
    </nav>

    <!-- 消息通知弹窗（居中，仅内部按钮关闭） -->
    <transition name="mobile-fade">
      <div v-if="notifyOpen" class="notify-overlay">
        <div class="notify-dialog notify-dialog--msg">
          <div class="notify-head">
            <span class="notify-title">消息通知</span>
            <span class="notify-total">{{ noticeTotal }} 条待处理</span>
          </div>

          <div v-if="noticeTotal === 0" class="notify-empty">
            <p>暂无待处理事项</p>
            <span>有新反馈或待审核项时会显示在这里</span>
          </div>

          <div v-else class="notify-msg-list">
            <button
              v-for="item in noticeItems"
              :key="item.label"
              type="button"
              class="notify-msg-item"
              @click="goNotice(item.to)"
            >
              <span class="notify-msg-dot" :class="item.className"></span>
              <span class="notify-msg-text">
                <strong>{{ item.label }}</strong>
                <small>{{ item.desc }}</small>
              </span>
              <b>{{ item.count }}</b>
            </button>
          </div>

          <div class="notify-actions notify-actions--split">
            <button class="notify-settings-link" @click="goNotice('/m/external-notification?tab=settings')">通知设置</button>
            <button class="notify-close" @click="notifyOpen = false">关闭</button>
          </div>
        </div>
      </div>
    </transition>
    <!-- 语言切换弹窗 -->
    <transition name="mobile-fade">
      <div v-if="langOpen" class="notify-overlay" @click.self="langOpen = false">
        <div class="notify-dialog lang-dialog">
          <div class="notify-head">
            <span class="notify-title">{{ t('切换语言') }}</span>
          </div>
          <div class="lang-list">
            <button
              v-for="o in langOpts"
              :key="o.v"
              type="button"
              class="lang-item"
              :class="{ active: langPref === o.v }"
              @click="pickLang(o.v)"
            >
              <span>{{ optLabel(o) }}</span>
              <svg v-if="langPref === o.v" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>
            </button>
          </div>
        </div>
      </div>
    </transition>
    <!-- 主题模式弹窗 -->
    <transition name="mobile-fade">
      <div v-if="themeOpen" class="notify-overlay" @click.self="themeOpen = false">
        <div class="notify-dialog lang-dialog">
          <div class="notify-head">
            <span class="notify-title">{{ t('主题模式') }}</span>
          </div>
          <div class="lang-list">
            <button
              v-for="o in themeOpts"
              :key="o.v"
              type="button"
              class="lang-item"
              :class="{ active: theme.mode === o.v }"
              @click="pickTheme(o.v)"
            >
              <span>{{ t(o.label) }}</span>
              <svg v-if="theme.mode === o.v" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>
            </button>
          </div>
        </div>
      </div>
    </transition>
  </div>
</template>

<script setup lang="ts">
import { ref, watch, onMounted, onUnmounted, computed } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import { useThemeStore } from '@/stores/theme'
import type { ThemeMode } from '@/stores/theme'
import { useNotificationStore } from '@/stores/notification'
import { showToast } from '@/api/client'
import { loadSiteLogo, siteIcp, sitePs } from '@/utils/siteLogo'
import SensitiveNotice from '@/views/SensitiveNotice.vue'
import { setLang, langPref, langOpts, optLabel, t } from '@/i18n'
import type { LangPref } from '@/i18n'

const router = useRouter()
const route = useRoute()

const sensitiveBlocked = computed(() => {
  if (route.meta.sensitive !== true) return false
  if (
    (route.name === 'Database' ||
      route.name === 'MobileDatabase' ||
      route.name === 'ApiTest' ||
      route.name === 'MobileApiTest') &&
    auth.user?.role !== 'super_admin'
  ) return true
  if (auth.isGuest) return true
  if (auth.user?.role === 'admin2') return !route.path.endsWith('/turnstile-config')
  return false
})

watch(
  () => route.fullPath,
  () => {
    window.scrollTo({ top: 0, left: 0, behavior: 'auto' })
  }
)
const auth = useAuthStore()
const theme = useThemeStore()
const notify = useNotificationStore()

// 公网安备跳转链接：从备案号中提取数字作为 code 参数
const psBeianUrl = computed(() => {
  const digits = (sitePs.value || '').replace(/\D/g, '')
  if (!digits) return 'https://beian.mps.gov.cn/#/query/webSearch?code=44010602017356'
  return `https://beian.mps.gov.cn/#/query/webSearch?code=${digits}`
})

const notifyOpen = ref(false)
const notifyLabel = computed(() => (notify.canNotify ? '通知已开启' : '通知未开启'))
const langOpen = ref(false)
const themeOpen = ref(false)

const themeOpts: { v: ThemeMode; label: string }[] = [
  { v: 'system', label: '跟随浏览器' },
  { v: 'light', label: '浅色' },
  { v: 'dark', label: '深色' },
]

function pickTheme(v: ThemeMode) {
  theme.setMode(v)
  themeOpen.value = false
}

function openNotify() {
  notifyOpen.value = true
  notify.refresh()
}

function pickLang(v: LangPref) {
  setLang(v)
  langOpen.value = false
}

const noticeItems = computed(() => [
  { label: '新壁纸审核', desc: '用户上传壁纸待审核', count: notify.totals.wallpaper || 0, to: '/m/wallpapers', className: 'wallpaper' },
  { label: '新主题审核', desc: '主题包待审核', count: notify.totals.theme || 0, to: '/m/themes', className: 'theme' },
  { label: '新头像审核', desc: '用户头像变更待审核', count: notify.totals.avatar || 0, to: '/m/avatar-audit', className: 'avatar' },
  { label: '新名称审核', desc: '用户改名申请待审核', count: notify.totals.nickname || 0, to: '/m/avatar-audit', className: 'nickname' },
  { label: '新问题反馈', desc: '用户反馈待处理', count: notify.totals.feedback || 0, to: '/m/feedback', className: 'feedback' },
].filter((i) => i.count > 0))
const noticeTotal = computed(() => noticeItems.value.reduce((sum, i) => sum + Number(i.count || 0), 0))

function goNotice(to: string) {
  notifyOpen.value = false
  router.push(to)
}

onMounted(() => {
  loadSiteLogo()
  notify.startPolling()
})
onUnmounted(() => {
  notify.stopPolling()
})

const primaryTabs = [
  {
    to: '/m/dashboard',
    label: '首页',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 10.5 12 3l9 7.5"/><path d="M5 9.5V21h14V9.5"/><path d="M9 21v-6h6v6"/></svg>',
  },
  {
    to: '/m/feedback',
    label: '反馈',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15a4 4 0 0 1-4 4H8l-5 3V7a4 4 0 0 1 4-4h10a4 4 0 0 1 4 4z"/><path d="M8 9h8"/><path d="M8 13h5"/></svg>',
  },
  {
    to: '/m/users',
    label: '用户',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M22 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/></svg>',
  },
  {
    to: '/m/device-banned',
    label: '设备',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="2" width="14" height="20" rx="2"/><path d="M12 18h.01"/></svg>',
  },
  {
    to: '/m/more',
    label: '更多',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="1.6"/><circle cx="19" cy="12" r="1.6"/><circle cx="5" cy="12" r="1.6"/></svg>',
  },
]

async function handleLogout() {
  await auth.logout()
  showToast('已退出登录', 'success')
  router.push('/login')
}
</script>

<style scoped>
.mobile-bg {
  position: fixed;
  inset: 0;
  z-index: -1;
  pointer-events: none;
  background:
    radial-gradient(circle at 20% 0%, rgba(236, 65, 65, 0.10), transparent 32%),
    var(--page-bg);
}
.mobile-layout {
  width: 100%;
  min-width: 0;
  min-height: 100vh;
  overflow-x: clip;
  color: var(--text);
  padding-bottom: calc(74px + env(safe-area-inset-bottom));
}
.mobile-topbar {
  position: sticky;
  top: 0;
  z-index: 20;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  min-width: 0;
  padding: calc(14px + env(safe-area-inset-top)) 16px 12px;
  background: color-mix(in srgb, var(--page-bg) 82%, transparent);
  border-bottom: 1px solid var(--border);
  backdrop-filter: blur(18px);
}
.mobile-kicker {
  flex-shrink: 0;
  font-size: 20px;
  line-height: 1.2;
  color: var(--text);
  font-weight: 900;
  letter-spacing: -0.03em;
  white-space: nowrap;
}
.top-actions {
  display: flex;
  align-items: center;
  flex-shrink: 0;
  gap: 8px;
}
.icon-btn {
  width: 38px;
  height: 38px;
  border: 1px solid var(--border);
  border-radius: 14px;
  background: var(--card);
  color: var(--text);
  font-size: 13px;
  font-weight: 800;
}
.icon-btn.danger {
  color: #EC4141;
  background: rgba(236, 65, 65, 0.08);
}
.theme-toggle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  width: auto;
  height: 38px;
  padding: 0 12px;
  border-radius: 999px;
  border: 1px solid var(--border);
  background: var(--control-bg);
  color: var(--text-light);
  cursor: pointer;
  font-size: 12px;
  font-weight: 700;
  white-space: nowrap;
  transition: transform 0.16s var(--motion, cubic-bezier(0.16, 1, 0.3, 1)),
              color 0.16s, background 0.16s, border-color 0.16s;
}
.theme-toggle:active {
  transform: scale(0.94);
  color: var(--accent);
  background: var(--accent-soft);
  border-color: var(--accent);
}
.theme-toggle svg {
  flex-shrink: 0;
}
.logout-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 38px;
  padding: 0 14px;
  border-radius: 12px;
  border: 1px solid rgba(236, 65, 65, 0.16);
  background: rgba(236, 65, 65, 0.08);
  color: var(--accent);
  cursor: pointer;
  font-size: 13px;
  font-weight: 500;
  white-space: nowrap;
  transition: transform 0.16s var(--motion, cubic-bezier(0.16, 1, 0.3, 1)),
              color 0.16s, background 0.16s, border-color 0.16s, box-shadow 0.16s;
}
.logout-btn:active {
  transform: scale(0.94);
  background: rgba(236, 65, 65, 0.12);
}
.logout-btn svg {
  flex-shrink: 0;
}
.mobile-main {
  width: 100%;
  min-width: 0;
  padding: 14px;
  padding-bottom: calc(92px + env(safe-area-inset-bottom));
  min-height: 100dvh;
  scrollbar-gutter: stable;
  color-scheme: light;
}
html[data-theme='dark'] .mobile-main {
  color-scheme: dark;
}
.mobile-main :deep(.card),
.mobile-main :deep(.section-card),
.mobile-main :deep(.panel) {
  border-radius: 18px;
}
.mobile-main :deep(.page-header),
.mobile-main :deep(.card-header) {
  flex-direction: column;
  align-items: stretch;
  gap: 12px;
}
.mobile-icp {
  display: flex;
  align-items: center;
  justify-content: center;
  flex-wrap: wrap;
  gap: 6px;
  margin: 2px 16px 0;
  font-size: 11px;
}
.mobile-icp a {
  color: var(--text-muted);
  text-decoration: none;
  opacity: 0.75;
}
.mobile-icp a:active {
  color: var(--accent);
  opacity: 1;
}
.icp-dot {
  color: var(--text-muted);
  opacity: 0.6;
}
.mobile-main :deep(.table-wrapper) {
  overflow-x: auto;
  -webkit-overflow-scrolling: touch;
}
.mobile-main :deep(table) {
  min-width: 720px;
}
.mobile-main :deep(.form-grid),
.mobile-main :deep(.stats-grid),
.mobile-main :deep(.admin-grid),
.mobile-main :deep(.wallpaper-grid) {
  grid-template-columns: 1fr !important;
}
.mobile-main :deep(.modal),
.mobile-main :deep(.modal-dialog) {
  width: calc(100vw - 28px) !important;
  max-width: calc(100vw - 28px) !important;
}
.mobile-tabbar {
  position: fixed;
  left: 12px;
  right: 12px;
  bottom: max(10px, env(safe-area-inset-bottom));
  z-index: 30;
  display: grid;
  grid-template-columns: repeat(5, 1fr);
  gap: 4px;
  padding: 8px;
  border: 1px solid var(--border);
  border-radius: 24px;
  background: color-mix(in srgb, var(--card) 92%, transparent);
  box-shadow: var(--shadow-card);
  backdrop-filter: blur(22px);
  will-change: backdrop-filter;
}
.mobile-tabbar a {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-width: 0;
  padding: 6px 2px 7px;
  border-radius: 16px;
  color: var(--text-muted);
  text-decoration: none;
  font-size: 11px;
  font-weight: 700;
}
.mobile-tabbar a.router-link-active {
  color: #EC4141;
  background: rgba(236, 65, 65, 0.09);
}
.tab-icon {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  color: currentColor;
}
.tab-icon :deep(svg) {
  width: 21px;
  height: 21px;
}
.tab-label {
  display: block;
  max-width: 100%;
  overflow: hidden;
  line-height: 1.1;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.route-fade-enter-active,
.route-fade-leave-active {
  transition: opacity 0.1s ease;
}
.route-fade-enter-from {
  opacity: 0;
}
.route-fade-leave-to {
  opacity: 0;
}

/* ===== 浏览器通知铃铛 ===== */
.notify-btn {
  position: relative;
}
.notify-badge {
  position: absolute;
  top: -4px;
  right: -4px;
  min-width: 16px;
  height: 16px;
  padding: 0 4px;
  border-radius: 999px;
  background: #EC4141;
  color: #fff;
  font-size: 10px;
  font-weight: 800;
  line-height: 16px;
  text-align: center;
  box-shadow: 0 0 0 2px var(--card-solid, var(--white));
}

/* ===== 消息通知弹窗（居中，仅内部按钮关闭） ===== */
.notify-overlay {
  position: fixed;
  inset: 0;
  z-index: 99999;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 32px 24px;
  background: rgba(15, 23, 42, 0.38);
  backdrop-filter: blur(8px);
  -webkit-backdrop-filter: blur(8px);
}
.notify-dialog {
  width: 100%;
  max-width: 340px;
  max-height: calc(100vh - 64px);
  overflow-y: auto;
  border-radius: 22px;
  background: var(--card-solid, var(--card));
  box-shadow: 0 24px 60px rgba(15, 23, 42, 0.22);
  padding: 18px 20px 0;
}
.notify-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 14px;
}
.notify-title {
  font-size: 16px;
  font-weight: 850;
  color: var(--text);
}
.notify-total {
  padding: 2px 9px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 700;
}
.notify-empty {
  padding: 26px 10px;
  text-align: center;
}
.notify-empty p {
  font-size: 14px;
  font-weight: 700;
  color: var(--text);
  margin-bottom: 6px;
}
.notify-empty span {
  font-size: 12px;
  color: var(--text-muted);
}
.notify-msg-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.notify-msg-item {
  display: grid;
  grid-template-columns: 10px minmax(0, 1fr) auto;
  gap: 10px;
  align-items: center;
  width: 100%;
  padding: 11px 12px;
  border: 1px solid var(--border);
  border-radius: 12px;
  background: var(--control-bg, #fafafa);
  color: var(--text);
  text-align: left;
  cursor: pointer;
  transition: transform 0.16s var(--motion, cubic-bezier(0.16, 1, 0.3, 1)),
              border-color 0.16s, background 0.16s;
}
.notify-msg-item:active {
  transform: scale(0.97);
  border-color: var(--accent);
  background: var(--accent-soft);
}
.notify-msg-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: var(--accent);
}
.notify-msg-dot.wallpaper { background: #3b82f6; }
.notify-msg-dot.theme { background: #ec4899; }
.notify-msg-dot.avatar { background: #22c55e; }
.notify-msg-dot.nickname { background: #f97316; }
.notify-msg-dot.feedback { background: #8b5cf6; }
.notify-msg-text {
  min-width: 0;
}
.notify-msg-text strong,
.notify-msg-text small {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.notify-msg-text strong {
  font-size: 13px;
}
.notify-msg-text small {
  margin-top: 3px;
  color: var(--text-muted);
  font-size: 11px;
}
.notify-msg-item b {
  color: var(--accent);
  font-size: 18px;
}
.notify-actions {
  display: flex;
  margin: 14px -20px 0;
  border-top: 1px solid var(--border);
}
.notify-actions--split {
  position: sticky;
  bottom: 0;
  background: var(--card-solid, var(--card));
}
.notify-settings-link {
  flex: 1;
  border: none;
  padding: 15px 0;
  background: transparent;
  font-size: 14px;
  font-weight: 700;
  color: var(--accent);
  cursor: pointer;
  transition: background 0.18s;
}
.notify-settings-link:active {
  background: var(--control-bg);
}
.notify-close {
  flex: 1;
  border: none;
  padding: 15px 0;
  background: transparent;
  font-size: 15px;
  font-weight: 800;
  color: var(--text-muted);
  cursor: pointer;
  transition: background 0.18s;
}
.notify-close:active {
  background: var(--control-bg);
}

.mobile-fade-enter-active,
.mobile-fade-leave-active {
  transition: opacity 0.24s cubic-bezier(0.16, 1, 0.3, 1);
}
.mobile-fade-enter-from,
.mobile-fade-leave-to {
  opacity: 0;
}
.mobile-fade-enter-active .notify-dialog,
.mobile-fade-leave-active .notify-dialog {
  transition: transform 0.24s cubic-bezier(0.16, 1, 0.3, 1), opacity 0.24s;
}
.mobile-fade-enter-from .notify-dialog,
.mobile-fade-leave-to .notify-dialog {
  opacity: 0;
  transform: scale(0.94);
}
html[data-theme='dark'] .notify-dialog {
  background: var(--card-solid) !important;
}
html[data-theme='dark'] .notify-overlay {
  background: rgba(0, 0, 0, 0.56) !important;
}
/* ===== 语言切换弹窗 ===== */
.lang-dialog {
  width: min(320px, 86vw);
}
.lang-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 4px 0 8px;
}
.lang-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  border: 1px solid var(--border);
  padding: 12px 14px;
  border-radius: 12px;
  background: var(--control-bg, #fafafa);
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
  text-align: left;
  cursor: pointer;
  transition: border-color 0.16s, background 0.16s;
}
.lang-item:hover {
  border-color: var(--accent);
  background: var(--accent-soft);
}
.lang-item.active {
  color: var(--accent);
  border-color: var(--accent);
  background: var(--accent-soft);
}

/* 窄视口兜底（正常移动端已用 480px 固定设计视口，不会触发这里） */
@media (max-width: 440px) {
  .mobile-topbar {
    gap: 8px;
    padding-left: 12px;
    padding-right: 12px;
  }
  .mobile-kicker {
    font-size: 18px;
    letter-spacing: -0.02em;
  }
  .top-actions {
    gap: 6px;
  }
  .icon-btn {
    width: 34px;
    height: 34px;
    border-radius: 12px;
  }
  .theme-toggle,
  .logout-btn {
    width: auto;
    height: 34px;
    gap: 4px;
    padding: 0 9px;
    font-size: 12px;
  }
  .mobile-main {
    padding: 12px;
    padding-bottom: calc(92px + env(safe-area-inset-bottom));
  }
  .mobile-tabbar {
    left: 8px;
    right: 8px;
    bottom: max(8px, env(safe-area-inset-bottom));
    gap: 2px;
    padding: 6px;
    border-radius: 22px;
  }
  .mobile-tabbar a {
    gap: 3px;
    padding: 5px 2px 6px;
    border-radius: 14px;
    font-size: 10px;
  }
  .tab-icon {
    width: 22px;
    height: 22px;
  }
  .tab-icon :deep(svg) {
    width: 19px;
    height: 19px;
  }
  .notify-overlay {
    padding: 20px 12px;
  }
  .notify-dialog {
    max-width: calc(100vw - 24px);
  }
  .notify-actions {
    margin-left: -20px;
    margin-right: -20px;
  }
}
@media (max-width: 400px) {
  .icon-btn.theme-toggle {
    width: 34px;
    padding: 0;
  }
  .theme-label {
    display: none;
  }
}
</style>
