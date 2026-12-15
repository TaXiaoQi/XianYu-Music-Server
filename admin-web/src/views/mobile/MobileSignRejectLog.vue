<template>
  <div class="mobile-page">
    <div class="mobile-grid stats-grid">
      <div class="mobile-stat">
        <span class="stat-label">累计拦截</span><strong>{{ formatNum(stats.total) }}</strong>
      </div>
      <div class="mobile-stat">
        <span class="stat-label">今日拦截</span><strong class="info">{{ formatNum(stats.today) }}</strong>
      </div>
      <div class="mobile-stat">
        <span class="stat-label">涉及 IP</span><strong class="ok">{{ formatNum(stats.distinct_ips) }}</strong>
      </div>
    </div>

    <div class="mobile-card mobile-form filters">
      <div class="search-row">
        <input v-model="keyword" class="mobile-input" placeholder="搜索动作 / IP / UA" @keyup.enter="handleSearch" />
        <button class="mobile-btn primary" @click="handleSearch">搜索</button>
        <button v-if="keyword" class="mobile-btn" @click="clearFilter">重置</button>
      </div>
      <div class="mobile-actions">
        <button class="mobile-btn" :disabled="loading" @click="loadList">
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" :class="{ spinning: loading }">
            <polyline points="23 4 23 10 17 10"/><polyline points="1 20 1 14 7 14"/><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"/>
          </svg>
          刷新
        </button>
        <span class="mobile-muted count">共 {{ formatNum(filteredTotal) }} 条</span>
      </div>
    </div>

    <div v-if="loading" class="mobile-empty">加载中...</div>
    <div v-else-if="logList.length === 0" class="mobile-empty">
      <p class="empty-title">{{ keyword ? '未找到匹配条件的记录' : '暂无签名拦截记录' }}</p>
      <p class="empty-sub">同一 IP + 动作 10 秒内只记录一条</p>
    </div>
    <div v-else class="mobile-list">
      <div v-for="row in logList" :key="row.id" class="mobile-item">
        <div class="mobile-item-head">
          <span class="sr-action">{{ row.action || '-' }}</span>
          <span class="sr-badge" :class="row.has_iv == 1 ? 'iv-yes' : 'iv-no'">{{ row.has_iv == 1 ? 'AES' : '明文' }}</span>
        </div>
        <div class="mobile-item-sub">IP：<span class="sr-mono">{{ row.ip || '-' }}</span> · 时差 {{ row.skew_s ?? 0 }}s · {{ formatBytes(row.body_len) }}</div>
        <div class="mobile-item-sub sr-ua">{{ truncate(row.user_agent, 80) }}</div>
        <div class="mobile-item-sub">{{ fmtDateTime(row.created_at) }}</div>
      </div>
    </div>

    <div v-if="!loading && filteredTotal > 0" class="pager">
      <button class="mobile-btn" :disabled="page <= 1" @click="goPage(page - 1)">上一页</button>
      <span class="mobile-muted">{{ page }} / {{ totalPages }}</span>
      <button class="mobile-btn" :disabled="page >= totalPages" @click="goPage(page + 1)">下一页</button>
    </div>
  </div>
</template>

<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { adminApi } from '@/api/client'
import { fmtDateTime } from '@/utils/time'
import './MobilePage.css'

interface SignRejectLog {
  id: number
  action: string
  ip: string
  user_agent: string
  body_len: number
  has_iv: number
  skew_s: number
  created_at: string
  [key: string]: any
}

interface RejectStats {
  total: number
  today: number
  distinct_ips: number
}

const loading = ref(true)
const logList = ref<SignRejectLog[]>([])
const page = ref(1)
const pageSize = 20
const filteredTotal = ref(0)
const totalPages = ref(1)
const stats = ref<RejectStats>({ total: 0, today: 0, distinct_ips: 0 })
const keyword = ref('')

async function loadList() {
  loading.value = true
  const res = await adminApi<{
    total: number
    filtered_total: number
    total_pages: number
    list: SignRejectLog[]
    stats: RejectStats
  }>('list_sign_reject_logs', {
    page: page.value,
    page_size: pageSize,
    keyword: keyword.value,
  })
  if (res.code === 200 && res.data) {
    logList.value = res.data.list || []
    filteredTotal.value = res.data.filtered_total || 0
    totalPages.value = res.data.total_pages || 1
    if (res.data.stats) stats.value = res.data.stats
  } else {
    logList.value = []
    filteredTotal.value = 0
  }
  loading.value = false
}

function handleSearch() {
  page.value = 1
  loadList()
}

function clearFilter() {
  keyword.value = ''
  page.value = 1
  loadList()
}

function goPage(p: number) {
  if (p < 1 || p > totalPages.value || p === page.value) return
  page.value = p
  loadList()
}

function formatNum(n: number): string {
  return (n || 0).toLocaleString()
}

function formatBytes(n: number): string {
  if (!n) return '0 B'
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`
  return `${(n / 1024 / 1024).toFixed(2)} MB`
}

function truncate(s: string, max: number): string {
  if (!s) return '-'
  return s.length > max ? s.substring(0, max) + '...' : s
}

onMounted(loadList)
</script>

<style scoped>
.stats-grid { grid-template-columns: repeat(3, 1fr); margin-bottom: 12px; }
.info { color: #2563eb; }
.ok { color: #16a34a; }
.filters { margin-bottom: 12px; }
.search-row { display: flex; gap: 8px; }
.search-row .mobile-input { flex: 1; min-width: 0; }
.count { margin-left: auto; align-self: center; }
.spinning { animation: spin 0.8s linear infinite; }
@keyframes spin { from { transform: rotate(0deg); } to { transform: rotate(360deg); } }
.empty-title { font-size: 14px; font-weight: 700; color: var(--text-light); margin: 0 0 4px; }
.empty-sub { font-size: 12px; color: var(--text-muted); margin: 0; }
.sr-action {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12px;
  background: var(--control-bg);
  padding: 2px 8px;
  border-radius: 6px;
  word-break: break-all;
}
.sr-badge {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: 12px;
  font-size: 11px;
  font-weight: 600;
  flex-shrink: 0;
}
.iv-yes { background: rgba(34, 197, 94, 0.14); color: #16a34a; }
.iv-no { background: rgba(245, 158, 11, 0.15); color: #d97706; }
.sr-mono { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
.sr-ua { word-break: break-all; }
.pager { display: flex; align-items: center; justify-content: center; gap: 12px; margin-top: 14px; }
</style>
