<template>
  <div class="mobile-page">
    <div class="mobile-card mobile-toolbar">
      <div class="mobile-search-row">
        <input v-model="keyword" class="mobile-input" placeholder="搜索昵称 / 弦予号 / 邮箱" @keyup.enter="doSearch" />
        <button class="mobile-btn primary" @click="doSearch">搜索</button>
      </div>
      <div class="mobile-toolbar-row">
        <button class="mobile-btn" @click="toggleAdd">{{ openAdd ? '收起新增' : '新增用户' }}</button>
        <div class="batch-slot">
          <Transition name="batch-slide">
            <div v-if="isBatchMode" key="batch" class="mobile-batch-bar">
              <button class="mobile-btn" @click="toggleSelectAll">{{ isAllSelected ? '取消全选' : '全选' }}</button>
              <button class="mobile-btn" :disabled="selectedCount === 0" @click="batchToggleSelected(0)">封禁</button>
              <button class="mobile-btn" :disabled="selectedCount === 0" @click="batchToggleSelected(1)">启用</button>
              <button class="mobile-btn" :disabled="selectedCount === 0" @click="batchBanDevice">封禁ID</button>
              <button class="mobile-btn danger" :disabled="selectedCount === 0" @click="batchDeleteSelected">删除</button>
              <button class="mobile-btn danger" @click="deleteEmptyFavorites">清空歌单</button>
              <span class="mobile-batch-count">已选 {{ selectedCount }} 项</span>
              <button class="mobile-btn primary" @click="exitBatchMode">完成</button>
            </div>
            <button v-else key="enter" class="mobile-btn" @click="enterBatchMode">批量管理</button>
          </Transition>
        </div>
      </div>
    </div>

    <div class="mobile-grid" style="grid-template-columns: repeat(3, minmax(0, 1fr));">
      <div class="mobile-stat">
        <div class="stat-icon-row">
          <span class="stat-icon stat-icon-total">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="9" cy="10" r="2"/><path d="M3 20c1.4-2.6 3.8-4 6-4s4.6 1.4 6 4"/></svg>
          </span>
          <strong>{{ stats.total }}</strong>
        </div>
        <span class="stat-label">用户总数</span>
      </div>
      <div class="mobile-stat">
        <div class="stat-icon-row">
          <span class="stat-icon stat-icon-normal">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M22 11.08V12a10 10 0 1 1-5.93-9.14"/><polyline points="22 4 12 14.01 9 11.01"/></svg>
          </span>
          <strong>{{ stats.normal }}</strong>
        </div>
        <span class="stat-label">正常</span>
      </div>
      <div class="mobile-stat">
        <div class="stat-icon-row">
          <span class="stat-icon stat-icon-banned">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"/><line x1="4.93" y1="4.93" x2="19.07" y2="19.07"/></svg>
          </span>
          <strong>{{ stats.banned }}</strong>
        </div>
        <span class="stat-label">被封禁</span>
      </div>
    </div>

    <transition name="user-expand">
      <div v-if="openAdd" class="mobile-card mobile-form user-expand-wrap">
        <div class="user-expand-inner">
          <h3 class="mobile-card-title">新增用户</h3>
          <input v-model="addForm.ciyuanxi_id" class="mobile-input" placeholder="弦予号（必填，仅含字母或数字）" autocomplete="off" />
          <input v-model="addForm.password" class="mobile-input" placeholder="密码（必填）" type="password" autocomplete="new-password" />
          <input v-model="addForm.nickname" class="mobile-input" placeholder="昵称（选填，留空默认弦予+号）" autocomplete="off" />
          <input v-model="addForm.email" class="mobile-input" placeholder="邮箱（选填）" autocomplete="off" />
          <button class="mobile-btn primary" :disabled="saving" @click="addUser">{{ saving ? '提交中...' : '确认新增' }}</button>
        </div>
      </div>
    </transition>
    <div v-if="loading" class="mobile-empty">加载中...</div>
    <div v-else-if="list.length === 0" class="mobile-empty">暂无用户</div>
    <div v-else class="mobile-list">
      <div v-for="u in list" :key="u.id" class="mobile-item" :class="{ 'batch-selected': isBatchMode && selected.has(u.id) }">
        <div class="mobile-item-head">
          <span v-if="isBatchMode" class="mobile-select-badge" :class="{ checked: selected.has(u.id) }" @click="toggleSelectOne(u.id)">
            <svg v-if="selected.has(u.id)" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>
          </span>
          <img v-if="u.avatar_url" :src="u.avatar_url" class="mobile-avatar" alt="头像" @click="openAvatarPreview(u.avatar_url)" />
          <div v-else class="mobile-avatar mobile-avatar-ph">{{ (u.nickname || u.username || '?').charAt(0) }}</div>
          <div class="mobile-item-main">
            <div class="mobile-item-title-row">
              <span class="mobile-item-title">昵称：{{ u.nickname || u.username || '-' }}</span>
              <div class="mobile-title-right">
                <span class="mobile-badge" :class="u.status == 1 ? 'green' : 'red'">{{ u.status == 1 ? '正常' : '禁用' }}</span>
              </div>
            </div>
            <div class="mobile-item-sub">弦予号：{{ u.ciyuanxi_id || '-' }}</div>
            <div class="mobile-item-sub mobile-item-verify">
              <span class="mobile-email">邮箱：{{ u.email || '未绑定邮箱' }}</span>
              <span class="mobile-badge" :class="u.email_verified == 1 ? 'green' : ''">{{ u.email_verified == 1 ? '已验证' : '未验证' }}</span>
            </div>
          </div>
        </div>
        <div v-if="u.status == 0 && u.ban_reason" class="mobile-item-reason">封禁原因：{{ u.ban_reason }}</div>
        <div class="mobile-item-foot">
          <div class="mobile-item-foot-info">
            <span>听歌时长 {{ formatDuration(u.listen_duration) }}</span>
            <span>注册 {{ fmtDateTime(u.created_at) || '-' }}</span>
          </div>
          <button class="mobile-op-btn" @click="openActionMenu(u)">操作</button>
        </div>
      </div>
    </div>
    <div v-if="!loading && totalPages > 1" class="mobile-pager">
      <button class="mobile-btn" :disabled="page <= 1" @click="goPage(page - 1)">上一页</button>
      <span>第 {{ page }} / {{ totalPages }} 页（共 {{ total }} 人）</span>
      <button class="mobile-btn" :disabled="page >= totalPages" @click="goPage(page + 1)">下一页</button>
    </div>
    <!-- 插件查看弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="showPluginsModal" class="mobile-dialog-overlay" @click.self="closePlugins">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:440px;max-height:88vh;">
        <div class="mobile-dialog-head">
          <span class="mobile-dialog-head-title">用户插件 - {{ pluginsData.nickname || pluginsData.username || '-' }}</span>
          <button class="mobile-dialog-close" @click="closePlugins">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
          </button>
        </div>
        <div class="mobile-dialog-body popup-body">
          <div v-if="pluginsLoading" class="mobile-empty">加载中...</div>
          <template v-else>
            <div class="popup-meta">
              <span>插件数量：{{ pluginsData.plugin_count || 0 }}</span>
              <span v-if="pluginsData.uploaded_at">上传时间：{{ fmtDateTime(pluginsData.uploaded_at) }}</span>
              <span v-if="pluginsData.ciyuanxi_id">弦予号：{{ pluginsData.ciyuanxi_id }}</span>
            </div>
            <div v-if="pluginsData.plugins && pluginsData.plugins.length > 0" class="popup-table-wrap">
              <table class="popup-table">
                <thead>
                  <tr><th>名称</th><th>格式</th><th>版本</th><th>作者</th><th>状态</th><th>大小</th></tr>
                </thead>
                <tbody>
                  <tr v-for="(p, i) in pluginsData.plugins" :key="i">
                    <td>
                      {{ p.name }}
                      <div v-if="p.description" class="td-desc">{{ p.description }}</div>
                    </td>
                    <td><span class="badge badge-info">{{ p.format }}</span></td>
                    <td>{{ p.version || '-' }}</td>
                    <td>{{ p.author || '-' }}</td>
                    <td>
                      <span :class="['badge', p.enabled ? 'badge-success' : 'badge-error']">{{ p.enabled ? '启用' : '禁用' }}</span>
                    </td>
                    <td>{{ formatScriptSize(p.scriptSize) }}</td>
                  </tr>
                </tbody>
              </table>
            </div>
            <div v-else class="mobile-empty">该用户暂无插件数据</div>
          </template>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 歌单查看弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="showPlaylistsModal" class="mobile-dialog-overlay" @click.self="closePlaylists">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:460px;max-height:88vh;">
        <div class="mobile-dialog-head">
          <span class="mobile-dialog-head-title">用户歌单 - {{ playlistsData.nickname || playlistsData.username || '-' }}</span>
          <button class="mobile-dialog-close" @click="closePlaylists">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
          </button>
        </div>
        <div class="mobile-dialog-body popup-body">
          <div v-if="playlistsLoading" class="mobile-empty">加载中...</div>
          <template v-else>
            <div class="popup-meta">
              <span>歌单数量：{{ playlistsData.playlist_count || 0 }}</span>
              <span>歌曲总数：{{ playlistsData.song_total || 0 }}</span>
              <span v-if="playlistsData.uploaded_at">更新时间：{{ fmtDateTime(playlistsData.uploaded_at) }}</span>
              <span v-if="playlistsData.ciyuanxi_id">弦予号：{{ playlistsData.ciyuanxi_id }}</span>
            </div>
            <div v-if="playlistsData.playlists && playlistsData.playlists.length > 0" class="popup-table-wrap">
              <table class="popup-table">
                <thead>
                  <tr><th>歌单名</th><th>类型</th><th>歌曲数</th><th>创建时间</th></tr>
                </thead>
                <tbody>
                  <tr v-for="(p, i) in playlistsData.playlists" :key="i">
                    <td>
                      {{ p.name || '(未命名)' }}
                      <div v-if="p.songPaths && p.songPaths.length > 0" class="td-desc">歌曲路径：{{ p.songPaths.join('、') }}</div>
                    </td>
                    <td><span class="badge badge-info">{{ formatPlaylistType(p.type) }}</span></td>
                    <td>{{ p.songCount || 0 }}</td>
                    <td>{{ p.createdAt ? fmtDateTime(p.createdAt) : '-' }}</td>
                  </tr>
                </tbody>
              </table>
            </div>
            <div v-else class="mobile-empty">该用户暂无歌单数据</div>
          </template>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 收藏查看弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="showFavoritesModal" class="mobile-dialog-overlay" @click.self="closeFavorites">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:460px;max-height:88vh;">
        <div class="mobile-dialog-head">
          <span class="mobile-dialog-head-title">用户收藏 - {{ favoritesData.nickname || favoritesData.username || '-' }}</span>
          <button class="mobile-dialog-close" @click="closeFavorites">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
          </button>
        </div>
        <div class="mobile-dialog-body popup-body">
          <div v-if="favoritesLoading" class="mobile-empty">加载中...</div>
          <template v-else>
            <div class="popup-meta">
              <span>收藏数量：{{ favoritesData.favorite_count || 0 }}</span>
              <span v-if="favoritesData.uploaded_at">更新时间：{{ fmtDateTime(favoritesData.uploaded_at) }}</span>
              <span v-if="favoritesData.ciyuanxi_id">弦予号：{{ favoritesData.ciyuanxi_id }}</span>
            </div>
            <div v-if="favoritesData.favorites && favoritesData.favorites.length > 0" class="popup-table-wrap">
              <table class="popup-table">
                <thead>
                  <tr><th>歌曲</th><th>歌手</th><th>专辑</th><th>收藏时间</th></tr>
                </thead>
                <tbody>
                  <tr v-for="(f, i) in favoritesData.favorites" :key="i">
                    <td>
                      {{ f.name || '(未知)' }}
                      <div v-if="f.path" class="td-desc">{{ f.path }}</div>
                    </td>
                    <td>{{ f.artist || '-' }}</td>
                    <td>{{ f.album || '-' }}</td>
                    <td>{{ formatFavTime(f.addedAt) }}</td>
                  </tr>
                </tbody>
              </table>
            </div>
            <div v-else class="mobile-empty">该用户暂无收藏数据</div>
          </template>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 设备信息弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="showDeviceModal" class="mobile-dialog-overlay" @click.self="closeDevice">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:460px;max-height:88vh;">
        <div class="mobile-dialog-head">
          <span class="mobile-dialog-head-title">设备信息 - {{ deviceData.nickname || deviceData.username || '-' }}</span>
          <button class="mobile-dialog-close" @click="closeDevice">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
          </button>
        </div>
        <div class="mobile-dialog-body popup-body">
          <div v-if="deviceLoading" class="mobile-empty">加载中...</div>
          <template v-else>
            <div class="popup-meta">
              <span>弦予号：{{ deviceData.ciyuanxi_id || '-' }}</span>
            </div>

            <!-- 该账号的全部设备 -->
            <div v-if="userDevices.length > 0" class="popup-section">
              <h4 class="popup-sec-title">全部设备（{{ userDevices.length }}）</h4>
              <div class="user-device-list">
                <div v-for="dv in userDevices" :key="dv.device_id" class="user-device-item" :class="{ 'is-banned': dv.is_banned }">
                  <svg v-if="userDeviceIcon(dv) === 'mobile'" class="user-device-icon" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="5" y="2" width="14" height="20" rx="2"/><line x1="12" y1="18" x2="12.01" y2="18"/></svg>
                  <svg v-else-if="userDeviceIcon(dv) === 'watch'" class="user-device-icon" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="6"/><polyline points="12 10 12 12 13 13"/><path d="M16.13 7.66l-.81-4.05a2 2 0 0 0-2-1.61h-2.68a2 2 0 0 0-2 1.61l-.78 4.05"/><path d="M7.88 16.36l.8 4a2 2 0 0 0 2 1.61h2.69a2 2 0 0 0 2-1.61l.81-4.05"/></svg>
                  <svg v-else class="user-device-icon" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="4" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
                  <div class="user-device-info">
                    <div class="user-device-name-row">
                      <span class="user-device-model">{{ dv.device_model || '未知型号' }}</span>
                      <span class="platform-badge" :class="`platform-${userDeviceIcon(dv)}`">{{ userDevicePlatformLabel(dv) }}</span>
                      <span v-if="dv.is_last" class="user-device-current">当前</span>
                      <span v-if="dv.is_banned" class="user-device-banned-badge">已封禁</span>
                    </div>
                    <span class="user-device-id">{{ dv.device_id }}</span>
                    <span class="user-device-meta">{{ userDeviceMeta(dv) }}</span>
                  </div>
                  <div class="user-device-actions">
                    <button v-if="!dv.is_banned" class="mobile-btn danger btn-xs" @click="banUserDevice(dv.device_id, deviceData.nickname || deviceData.username)">封禁</button>
                    <button v-else class="mobile-btn btn-xs" @click="unbanUserDevice(dv.device_id)">解封</button>
                  </div>
                </div>
              </div>
            </div>
            <div v-if="userDevices.length === 0" class="mobile-empty">该用户暂无设备记录</div>

            <div v-if="deviceData.login_logs && deviceData.login_logs.length > 0" class="popup-section">
              <h4 class="popup-sec-title">登录记录</h4>
              <div class="popup-table-wrap">
                <table class="popup-table">
                  <thead><tr><th>设备ID</th><th>IP</th><th>时间</th></tr></thead>
                  <tbody>
                    <tr v-for="(log, i) in deviceData.login_logs" :key="'l'+i">
                      <td class="td-mono">{{ log.device_id }}</td>
                      <td>{{ log.ip }}</td>
                      <td>{{ fmtDateTime(log.created_at) }}</td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </div>

            <div v-if="deviceData.open_logs && deviceData.open_logs.length > 0" class="popup-section">
              <h4 class="popup-sec-title">启动记录</h4>
              <div class="popup-table-wrap">
                <table class="popup-table">
                  <thead><tr><th>设备ID</th><th>IP</th><th>版本</th><th>时间</th></tr></thead>
                  <tbody>
                    <tr v-for="(log, i) in deviceData.open_logs" :key="'o'+i">
                      <td class="td-mono">{{ log.device_id }}</td>
                      <td>{{ log.ip }}</td>
                      <td>{{ log.app_version }}</td>
                      <td>{{ fmtDateTime(log.created_at) }}</td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </div>
          </template>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 修改昵称弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="showNicknameModal" class="mobile-dialog-overlay" @click.self="closeNicknameModal">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:400px;max-height:88vh;">
        <div class="mobile-dialog-head">
          <span class="mobile-dialog-head-title">修改用户昵称</span>
          <button class="mobile-dialog-close" @click="closeNicknameModal">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
          </button>
        </div>
        <div class="mobile-dialog-body popup-body">
          <div class="popup-meta">
            <span>当前昵称：{{ nicknameForm.oldNickname || '-' }}</span>
            <span>弦予号：{{ nicknameForm.ciyuanxiId || '-' }}</span>
          </div>
          <div class="mobile-form">
            <label class="mobile-form-label">新昵称 <span class="required">*</span></label>
            <input v-model="nicknameForm.newNickname" class="mobile-input" placeholder="2-32 位，支持字母、数字、汉字" maxlength="32" />
            <div class="mobile-form-hint">2-32 个字符，仅支持字母、数字、汉字组合</div>
            <label class="mobile-form-label">修改原因 <span class="required">*</span></label>
            <textarea v-model="nicknameForm.reason" class="mobile-textarea" rows="3" placeholder="填写修改原因，将同步下发给客户端通知用户" maxlength="255"></textarea>
            <div class="mobile-form-hint">原因将作为回执下发给客户端，用户端会收到昵称修改通知</div>
          </div>
        </div>
        <div class="mobile-dialog-actions">
          <button class="mobile-dialog-btn cancel" @click="closeNicknameModal">取消</button>
          <button class="mobile-dialog-btn confirm" :disabled="nicknameLoading" @click="submitNicknameChange">{{ nicknameLoading ? '提交中...' : '确定修改' }}</button>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 头像预览 -->
    <transition name="expand">
      <div v-if="avatarPreview" class="mobile-avatar-preview" @click="avatarPreview = ''">
        <img :src="avatarPreview" alt="头像" />
      </div>
    </transition>
  </div>
</template>
<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { adminApi, showToast } from '@/api/client'
import { mobileConfirm, mobilePrompt, mobileActionMenu, mobileInfo, removeBackdropBlur } from '@/utils/mobileDialog'
import { fmtDateTime } from '@/utils/time'
import { useAuthStore } from '@/stores/auth'
import { formatDuration } from '@/composables/users/useUserList'
import { formatPlaylistType } from '@/composables/users/usePlaylistsModal'
import { formatFavTime } from '@/composables/users/useFavoritesModal'
import { userDeviceIcon, userDevicePlatformLabel, userDeviceMeta } from '@/composables/users/useUserDevices'
import './MobilePage.css'
const keyword = ref('')
const loading = ref(false)
const auth = useAuthStore()
const saving = ref(false)
const openAdd = ref(false)
const list = ref<any[]>([])
const addForm = ref({ ciyuanxi_id: '', nickname: '', password: '', email: '' })
const stats = ref({ total: 0, normal: 0, banned: 0 })

function toggleAdd() {
  openAdd.value = !openAdd.value
  if (openAdd.value) {
    addForm.value = { ciyuanxi_id: '', nickname: '', password: '', email: '' }
  }
}
const showPluginsModal = ref(false)
const pluginsLoading = ref(false)
const pluginsData = ref<any>({})
const showDeviceModal = ref(false)
const deviceLoading = ref(false)
const deviceData = ref<any>({})
const userDevices = ref<any[]>([])
const avatarPreview = ref('')

function openAvatarPreview(url: string) {
  avatarPreview.value = url
}

const isBatchMode = ref(false)
const selected = ref<Set<number>>(new Set())
const selectedCount = computed(() => selected.value.size)
const isAllSelected = computed(() => list.value.length > 0 && list.value.every(u => selected.value.has(u.id)))

// 翻页/搜索后剔除已不在当前页的选中项，避免批量操作误伤隐藏用户
watch(list, (rows: any[]) => {
  if (selected.value.size === 0) return
  const visible = new Set(rows.map((u: any) => u.id))
  let changed = false
  for (const id of Array.from(selected.value)) {
    if (!visible.has(id)) { selected.value.delete(id); changed = true }
  }
  if (changed) selected.value = new Set(selected.value)
})
function visibleSelectedIds(): number[] {
  const visible = new Set(list.value.map(u => u.id))
  return Array.from(selected.value).filter(id => visible.has(id))
}

function enterBatchMode() {
  isBatchMode.value = true
  selected.value.clear()
}
function exitBatchMode() {
  isBatchMode.value = false
  selected.value.clear()
}
function toggleSelectOne(id: number) {
  if (selected.value.has(id)) {
    selected.value.delete(id)
  } else {
    selected.value.add(id)
  }
}
function toggleSelectAll() {
  if (isAllSelected.value) {
    selected.value.clear()
  } else {
    list.value.forEach(u => selected.value.add(u.id))
  }
}
async function batchToggleSelected(status: number) {
  const ids = visibleSelectedIds()
  if (ids.length === 0) {
    showToast('请先选择要操作的用户', 'error')
    return
  }
  const label = status === 1 ? '启用' : '禁用'
  let reason = ''
  if (status !== 1) {
    const input = await mobilePrompt(`请输入对选中的 ${ids.length} 个用户执行禁用的原因`, '')
    if (input === null) return
    reason = input.trim()
    if (!reason) return showToast('封禁原因不能为空')
  }
  if (!(await mobileConfirm(`确定${label}选中的 ${ids.length} 个用户吗？`))) return
  let successCount = 0
  let errorCount = 0
  for (const userId of ids) {
    const res = await adminApi('toggle_user_status', { id: userId, status, reason })
    if (res.code === 200) {
      const user = list.value.find(u => u.id === userId)
      if (user) user.status = status
      successCount++
    } else {
      errorCount++
    }
  }
  showToast(`批量操作完成：成功 ${successCount}，失败 ${errorCount}`, successCount > 0 ? 'success' : 'error')
  selected.value.clear()
  isBatchMode.value = false
  loadList()
}
async function batchBanDevice() {
  if (selected.value.size === 0) return
  const targets = list.value.filter(u => selected.value.has(u.id) && (u.last_device_id || '').trim())
  if (targets.length === 0) {
    showToast('选中的用户均无设备ID，无需封禁', 'error')
    return
  }
  const input = await mobilePrompt(`将封禁选中的 ${targets.length} 个用户最近登录的设备，请输入封禁原因`, '')
  if (input === null) return
  const reason = input.trim()
  if (!reason) return showToast('封禁原因不能为空')
  if (!(await mobileConfirm(`确定封禁 ${targets.length} 个用户的设备ID吗？封禁后这些设备将无法登录。`))) return
  let successCount = 0
  let errorCount = 0
  for (const u of targets) {
    const res = await adminApi('ban_device', { device_id: (u.last_device_id || '').trim(), reason })
    if (res.code === 200) successCount++
    else errorCount++
  }
  showToast(`批量封禁设备完成：成功 ${successCount}，失败 ${errorCount}`, successCount > 0 ? 'success' : 'error')
  selected.value.clear()
  isBatchMode.value = false
}
async function batchDeleteSelected() {
  const ids = visibleSelectedIds()
  if (ids.length === 0) {
    showToast('请先选择要删除的用户', 'error')
    return
  }
  if (!(await mobileConfirm(`确认删除选中的 ${ids.length} 个用户？此操作不可撤销`))) return
  let successCount = 0
  let errorCount = 0
  for (const userId of ids) {
    const res = await adminApi('delete_user', { id: userId })
    if (res.code === 200) {
      successCount++
    } else {
      errorCount++
    }
  }
  showToast(`批量删除完成：成功 ${successCount}，失败 ${errorCount}`, successCount > 0 ? 'success' : 'error')
  selected.value.clear()
  isBatchMode.value = false
  page.value = 1
  loadList()
}

const page = ref(1)
const totalPages = ref(1)
const total = ref(0)
function doSearch() {
  page.value = 1
  loadList()
}
function goPage(p: number) {
  if (p < 1 || p > totalPages.value || p === page.value) return
  page.value = p
  loadList()
}
async function loadList() {
  loading.value = true
  const res = await adminApi<any>('get_users', { page: page.value, page_size: 30, keyword: keyword.value })
  if (res.code === 200 && res.data) {
    list.value = res.data.list || []
    total.value = Number(res.data.total) || 0
    totalPages.value = Math.max(1, Number(res.data.total_pages) || 1)
    // 删除/筛选后当前页超出总页数时回退到最后一页
    if (page.value > totalPages.value && totalPages.value >= 1) {
      page.value = totalPages.value
      loading.value = false
      return loadList()
    }
  } else {
    list.value = []
    showToast(res.msg || '加载用户失败')
  }
  loading.value = false
  loadUserStats()
}
async function loadUserStats() {
  const res = await adminApi<any>('get_user_stats')
  if (res.code === 200 && res.data) {
    stats.value = {
      total: Number(res.data.total) || 0,
      normal: Number(res.data.normal) || 0,
      banned: Number(res.data.banned) || 0,
    }
  }
}
async function addUser() {
  const ciyuanxi = addForm.value.ciyuanxi_id.trim()
  if (!ciyuanxi) return showToast('请填写弦予号')
  if (!/^[a-zA-Z0-9]{6,20}$/.test(ciyuanxi)) return showToast('弦予号需 6-20 位，仅含字母或数字')
  if (!addForm.value.password) return showToast('请填写密码')
  saving.value = true
  const res = await adminApi('add_user', { username: ciyuanxi, nickname: addForm.value.nickname.trim(), password: addForm.value.password, email: addForm.value.email.trim() })
  saving.value = false
  if (res.code === 200) { showToast('新增成功', 'success'); openAdd.value = false; addForm.value = { ciyuanxi_id: '', nickname: '', password: '', email: '' }; loadList() } else showToast(res.msg || '新增失败')
}
async function openActionMenu(u: any) {
  if (auth.isGuest) {
    await mobileInfo('访客账号仅可查看，无法查看或操作详情。', { title: '权限不足', confirmText: '知道了' })
    return
  }
  const action = await mobileActionMenu(`用户操作 · ${u.nickname || u.username}`, [
    { key: 'toggle', label: u.status == 1 ? '禁用用户' : '启用用户', danger: u.status == 1, success: u.status != 1 },
    { key: 'nickname', label: '修改昵称' },
    { key: 'ciyuanxi', label: '修改弦予号' },
    { key: 'email', label: '修改邮箱' },
    { key: 'password', label: '重置密码' },
    { key: 'reset', label: '重置听歌时长' },
    { key: 'plugins', label: '查看插件' },
    { key: 'playlists', label: '查看歌单' },
    { key: 'favorites', label: '查看收藏' },
    { key: 'device', label: '设备信息' },
    { key: 'avatar', label: '删除头像', danger: true, show: !!u.avatar_url },
    { key: 'delete', label: '删除用户', danger: true },
  ])
  if (!action) return
  switch (action) {
    case 'toggle': await toggleUser(u); break
    case 'nickname': openNicknameModal(u); break
    case 'ciyuanxi': await changeCiyuanxi(u); break
    case 'email': await changeEmail(u); break
    case 'password': await resetPassword(u); break
    case 'reset': await resetDuration(u); break
    case 'plugins': await loadPlugins(u); break
    case 'playlists': await loadPlaylists(u); break
    case 'favorites': await loadFavorites(u); break
    case 'device': await openDeviceInfo(u); break
    case 'avatar': await deleteAvatar(u); break
    case 'delete': await deleteUser(u); break
  }
}
async function toggleUser(u: any) {
  const status = u.status == 1 ? 0 : 1
  let reason = ''
  if (status === 0) {
    const input = await mobilePrompt(`请输入封禁用户 ${u.nickname || u.username} 的原因`, '')
    if (input === null) return
    reason = input.trim()
    if (!reason) return showToast('封禁原因不能为空')
  }
  const res = await adminApi('toggle_user_status', { id: u.id, status, reason })
  if (res.code === 200) { u.status = status; u.ban_reason = status ? '' : reason; showToast(status ? '已启用' : '已禁用', 'success'); loadUserStats() } else showToast(res.msg || '操作失败')
}
async function changeCiyuanxi(u: any) {
  const input = await mobilePrompt(`请输入 ${u.nickname || u.username} 的新弦予号`, u.ciyuanxi_id || '')
  if (input === null) return
  const newId = input.trim()
  if (!newId) return showToast('请输入弦予号', 'error')
  if (!/^[a-zA-Z0-9]{6,20}$/.test(newId)) return showToast('弦予号需 6-20 位，仅含字母或数字', 'error')
  if (!(await mobileConfirm(`确认将 ${u.nickname || u.username} 的弦予号修改为 ${newId} 吗？`))) return
  const res = await adminApi('change_ciyuanxi_id', { user_id: u.id, new_ciyuanxi_id: newId })
  if (res.code === 200) {
    showToast('弦予号已修改', 'success')
    u.ciyuanxi_id = newId
  } else {
    showToast(res.msg || '修改失败', 'error')
  }
}
async function resetDuration(u: any) {
  const reason = await mobilePrompt(`请输入清除 ${u.nickname || u.username} 听歌时长的原因（必填，将下发给用户）`, '')
  if (reason === null) return
  if (!reason.trim()) { showToast('请填写清除原因'); return }
  if (!(await mobileConfirm(`确认重置 ${u.nickname || u.username} 的听歌时长？`))) return
  const res = await adminApi('reset_listen_duration', { user_id: u.id, ciyuanxi_id: u.ciyuanxi_id || '', reason: reason.trim() })
  if (res.code === 200) showToast('已重置', 'success'); else showToast(res.msg || '重置失败')
}
async function changeEmail(u: any) {
  const email = await mobilePrompt(`请输入 ${u.nickname || u.username} 的新邮箱，留空可解除绑定`, u.email || '')
  if (email === null) return
  const res = await adminApi('change_user_email', { user_id: u.id, new_email: email.trim() })
  if (res.code === 200) { u.email = email.trim(); u.email_verified = 0; showToast('邮箱已更新', 'success') } else showToast(res.msg || '更新失败')
}
async function resetPassword(u: any) {
  const input = await mobilePrompt(`请输入 ${u.nickname || u.username} 的新密码（至少 6 位）`, '')
  if (input === null) return
  const pwd = input.trim()
  if (pwd.length < 6) return showToast('密码至少 6 位', 'error')
  if (!(await mobileConfirm(`确认重置 ${u.nickname || u.username} 的密码？该用户所有登录态将被注销，需用新密码重新登录。`))) return
  const res = await adminApi('set_user_password', { user_id: u.id, password: pwd })
  if (res.code === 200) showToast('密码已重置', 'success'); else showToast(res.msg || '重置失败', 'error')
}

// ===== 修改昵称 =====
const showNicknameModal = ref(false)
const nicknameLoading = ref(false)
const nicknameForm = ref({ userId: 0, oldNickname: '', ciyuanxiId: '', newNickname: '', reason: '' })

function openNicknameModal(u: any) {
  nicknameForm.value = {
    userId: u.id,
    oldNickname: u.nickname || u.username || '',
    ciyuanxiId: u.ciyuanxi_id || '',
    newNickname: '',
    reason: '',
  }
  showNicknameModal.value = true
}
function closeNicknameModal() {
  if (!nicknameLoading.value) showNicknameModal.value = false
}
async function submitNicknameChange() {
  const newNickname = nicknameForm.value.newNickname.trim()
  const reason = nicknameForm.value.reason.trim()
  if (newNickname.length < 2 || newNickname.length > 32) return showToast('昵称需 2-32 个字符', 'error')
  if (!/^[a-zA-Z0-9\u4e00-\u9fa5]+$/.test(newNickname)) return showToast('昵称仅支持字母、数字、汉字', 'error')
  if (newNickname === nicknameForm.value.oldNickname) return showToast('新昵称与当前昵称相同', 'error')
  if (!reason) return showToast('修改原因不能为空', 'error')
  nicknameLoading.value = true
  const res = await adminApi('change_user_nickname', { id: nicknameForm.value.userId, new_nickname: newNickname, reason })
  nicknameLoading.value = false
  if (res.code === 200) {
    showToast('昵称已修改，已下发客户端通知', 'success')
    showNicknameModal.value = false
    loadList()
  } else {
    showToast(res.msg || '修改失败', 'error')
  }
}

async function loadPlugins(u: any) {
  showPluginsModal.value = true
  pluginsLoading.value = true
  pluginsData.value = { nickname: u.nickname || u.username, username: u.username }
  const res = await adminApi<any>('get_user_plugins', { user_id: u.id })
  pluginsLoading.value = false
  if (res.code === 200 && res.data) {
    pluginsData.value = res.data
  } else {
    showToast(res.msg || '加载插件失败')
  }
}
function closePlugins() {
  if (!pluginsLoading.value) showPluginsModal.value = false
}
// 插件脚本大小格式化：移动端与桌面端（usePluginsModal.formatScriptSize）展示规则不同，保留各自实现
function formatScriptSize(size: number | string | undefined): string {
  const n = Number(size) || 0
  if (n <= 0) return '-'
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`
  return `${(n / (1024 * 1024)).toFixed(2)} MB`
}

// ===== 歌单查看 =====
const showPlaylistsModal = ref(false)
const playlistsLoading = ref(false)
const playlistsData = ref<any>({})

async function loadPlaylists(u: any) {
  showPlaylistsModal.value = true
  playlistsLoading.value = true
  playlistsData.value = { nickname: u.nickname || u.username, username: u.username }
  const res = await adminApi<any>('get_user_playlists', { user_id: u.id })
  playlistsLoading.value = false
  if (res.code === 200 && res.data) {
    playlistsData.value = res.data
  } else {
    showToast(res.msg || '加载歌单失败')
  }
}
function closePlaylists() {
  if (!playlistsLoading.value) showPlaylistsModal.value = false
}

// ===== 收藏查看 =====
const showFavoritesModal = ref(false)
const favoritesLoading = ref(false)
const favoritesData = ref<any>({})

async function loadFavorites(u: any) {
  showFavoritesModal.value = true
  favoritesLoading.value = true
  favoritesData.value = { nickname: u.nickname || u.username, username: u.username }
  const res = await adminApi<any>('get_user_favorites', { user_id: u.id })
  favoritesLoading.value = false
  if (res.code === 200 && res.data) {
    favoritesData.value = res.data
  } else {
    showToast(res.msg || '加载收藏失败')
  }
}
function closeFavorites() {
  if (!favoritesLoading.value) showFavoritesModal.value = false
}
async function openDeviceInfo(u: any) {
  showDeviceModal.value = true
  await refreshDeviceInfo(u)
}
function closeDevice() {
  if (!deviceLoading.value) showDeviceModal.value = false
}
async function refreshDeviceInfo(u: any) {
  deviceLoading.value = true
  deviceData.value = { nickname: u.nickname || u.username, username: u.username }
  userDevices.value = []
  const res = await adminApi<any>('get_user_devices', { user_id: u.id })
  if (res.code === 200 && res.data) {
    deviceData.value = res.data
    userDevices.value = res.data.devices || []
  } else {
    showToast(res.msg || '加载设备信息失败')
  }
  deviceLoading.value = false
}

async function banUserDevice(deviceId: string, username: string) {
  if (!deviceId) return showToast('未读取到设备 ID')
  const reason = await mobilePrompt(`请输入封禁用户 ${username} 的设备原因`, '')
  if (reason === null) return
  if (!reason.trim()) return showToast('封禁原因不能为空')
  if (!(await mobileConfirm(`确定封禁设备 ${deviceId.slice(0, 16)}... 吗？封禁后该设备将无法登录。`))) return
  const res = await adminApi('ban_device', { device_id: deviceId, reason: reason.trim() })
  if (res.code === 200) {
    showToast('设备已封禁', 'success')
    const it = userDevices.value.find((x: any) => x.device_id === deviceId)
    if (it) it.is_banned = true
    if (deviceId === deviceData.value.last_device_id) deviceData.value.is_banned = true
  } else {
    showToast(res.msg || '操作失败')
  }
}
async function unbanUserDevice(deviceId: string) {
  if (!deviceId) return showToast('未读取到设备 ID')
  const res = await adminApi('unban_device', { device_id: deviceId })
  if (res.code === 200) {
    showToast('设备已解封', 'success')
    const it = userDevices.value.find((x: any) => x.device_id === deviceId)
    if (it) it.is_banned = false
    if (deviceId === deviceData.value.last_device_id) deviceData.value.is_banned = false
  } else {
    showToast(res.msg || '操作失败')
  }
}
async function deleteAvatar(u: any) {
  if (!(await mobileConfirm(`确认删除 ${u.nickname || u.username} 的头像？`))) return
  const res = await adminApi('delete_user_avatar', { user_id: u.id })
  if (res.code === 200) { u.avatar_url = ''; showToast('头像已删除', 'success') } else showToast(res.msg || '删除失败')
}
async function deleteEmptyFavorites() {
  if (!(await mobileConfirm('确认清理所有空收藏歌单？'))) return
  const res = await adminApi('delete_empty_favorite_playlists')
  if (res.code === 200) showToast('清理完成', 'success'); else showToast(res.msg || '清理失败')
}
async function deleteUser(u: any) {
  if (!(await mobileConfirm(`确认删除用户 ${u.nickname || u.username}？`))) return
  const res = await adminApi('delete_user', { id: u.id })
  if (res.code === 200) { showToast('已删除', 'success'); loadList() } else showToast(res.msg || '删除失败')
}
onMounted(loadList)
</script>
<style scoped>
.mobile-pager {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 12px;
  margin-top: 14px;
  font-size: 12px;
  color: var(--text-muted);
}
.user-expand-wrap.mobile-card { padding: 0; }
.user-expand-inner {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 15px;
  overflow: hidden;
  min-height: 0;
}
.user-expand-enter-active,
.user-expand-leave-active {
  display: grid;
  grid-template-rows: 1fr;
  overflow: hidden;
  transition: grid-template-rows 0.3s cubic-bezier(0.16, 1, 0.3, 1),
              opacity 0.3s cubic-bezier(0.16, 1, 0.3, 1);
}
.user-expand-enter-from,
.user-expand-leave-to {
  grid-template-rows: 0fr;
  opacity: 0;
}

.mobile-dialog-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 16px 18px 0;
}
.mobile-dialog-head-title {
  font-size: 15px;
  font-weight: 850;
  color: var(--text);
  word-break: break-all;
}
.mobile-dialog-close {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 32px;
  height: 32px;
  flex-shrink: 0;
  border: none;
  border-radius: 10px;
  background: transparent;
  color: var(--text-muted);
  cursor: pointer;
  transition: all 0.2s;
}
.mobile-dialog-close:hover {
  background: var(--control-bg);
  color: #EC4141;
}

.popup-body {
  padding: 12px 0 0;
  overflow-y: auto;
  max-height: calc(88vh - 60px);
}
.popup-body .mobile-empty {
  padding: 24px 0;
}
.popup-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 14px;
  padding: 0 18px 12px;
  font-size: 12px;
  color: var(--text-light);
}
.meta-banned {
  color: #EC4141;
  font-weight: 800;
}
.popup-actions {
  display: flex;
  gap: 8px;
  padding: 0 18px 12px;
}
.popup-section {
  padding: 0 18px 14px;
}
.popup-sec-title {
  margin: 0 0 8px;
  font-size: 13px;
  font-weight: 850;
  color: var(--text);
}
.popup-table-wrap {
  overflow-x: auto;
  border: 1px solid var(--border);
  border-radius: 12px;
}
.popup-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12px;
  min-width: 420px;
}
.popup-table th,
.popup-table td {
  padding: 9px 10px;
  text-align: left;
  border-bottom: 1px solid var(--border);
  white-space: nowrap;
}
.popup-table thead th {
  background: var(--control-bg);
  color: var(--text-light);
  font-weight: 800;
  font-size: 11px;
}
.popup-table tbody tr:last-child td {
  border-bottom: 0;
}
.td-desc {
  font-size: 11px;
  color: var(--text-muted);
  white-space: normal;
}
.td-mono {
  font-family: ui-monospace, SFMono-Regular, monospace;
  font-size: 11px;
}
.badge {
  display: inline-block;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 800;
}
.badge-info { background: rgba(59, 130, 246, 0.10); color: #3b82f6; }
.badge-success { background: rgba(34, 197, 94, 0.12); color: #16a34a; }
.badge-error { background: rgba(236, 65, 65, 0.10); color: #EC4141; }

.mobile-toolbar {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.mobile-search-row {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 36px;
  overflow: hidden;
}
.mobile-search-row .mobile-input {
  flex: 1;
  min-width: 0;
}
.mobile-search-row .mobile-btn {
  flex: 0 0 auto;
  white-space: nowrap;
}

.mobile-toolbar-row {
  position: relative;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 36px;
}
.batch-slot {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  justify-content: flex-end;
}

.mobile-batch-bar {
  position: absolute;
  top: 2px;
  left: 0;
  right: 0;
  z-index: 10;
  display: flex;
  align-items: center;
  gap: 6px;
  height: 32px;
  padding: 0 8px;
  border-radius: 9px;
  background: var(--card-solid, var(--card));
  border: 1px solid var(--border);
  overflow-x: auto;
  scrollbar-width: thin;
  box-shadow: var(--shadow-soft);
}
.mobile-batch-bar .mobile-btn {
  flex: none;
  flex-shrink: 0;
  white-space: nowrap;
  height: 24px;
  padding: 0 10px;
  font-size: 12px;
  border-radius: 6px;
}
.mobile-batch-bar .mobile-batch-count {
  flex: none;
}

.batch-slide-enter-active,
.batch-slide-leave-active {
  transition: opacity 0.22s cubic-bezier(0.16, 1, 0.3, 1),
              transform 0.22s cubic-bezier(0.16, 1, 0.3, 1);
}
.batch-slide-enter-from,
.batch-slide-leave-to {
  opacity: 0;
  transform: translateX(30px);
}
.mobile-batch-count {
  margin-left: auto;
  font-size: 12px;
  color: var(--accent);
  white-space: nowrap;
}
.mobile-select-badge {
  width: 22px;
  height: 22px;
  flex: none;
  border-radius: 6px;
  border: 1.5px solid var(--border);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: #fff;
  margin-right: 4px;
  cursor: pointer;
  transition: all 0.15s ease;
}
.mobile-select-badge.checked {
  background: var(--accent);
  border-color: var(--accent);
}
.mobile-item.batch-selected {
  border-color: var(--accent);
  background: color-mix(in srgb, var(--accent) 6%, transparent);
}
.mobile-item-head .mobile-select-badge {
  align-self: center;
  margin-top: 0;
}

.mobile-avatar {
  width: 48px;
  height: 48px;
  border-radius: 50%;
  object-fit: cover;
  flex: none;
  cursor: pointer;
  align-self: center;
}
.mobile-avatar-ph {
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 18px;
  font-weight: 800;
}
.mobile-item-main {
  flex: 1;
  min-width: 0;
}
.mobile-item-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.mobile-title-right {
  display: flex;
  align-items: center;
  gap: 6px;
  flex: 0 0 auto;
}
.mobile-item-verify {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.mobile-email {
  word-break: break-all;
}
.mobile-item-reason {
  margin-top: 8px;
  padding: 8px 10px;
  border-radius: 10px;
  background: rgba(236, 65, 65, 0.08);
  color: #EC4141;
  font-size: 12px;
  line-height: 1.5;
  word-break: break-all;
}
.mobile-item-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin-top: 10px;
  color: var(--text-muted);
  font-size: 12px;
}
.mobile-item-foot-info {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 12px;
  min-width: 0;
}
.mobile-op-btn {
  flex: 0 0 auto;
  border: none;
  border-radius: 999px;
  padding: 8px 18px;
  background: #EC4141;
  color: #fff;
  font-size: 13px;
  font-weight: 800;
  cursor: pointer;
  box-shadow: 0 4px 12px rgba(236, 65, 65, 0.28);
  transition: transform 0.16s var(--motion, cubic-bezier(0.16, 1, 0.3, 1)),
              opacity 0.16s, box-shadow 0.16s;
}
.mobile-op-btn:active {
  transform: scale(0.94);
  opacity: 0.85;
}

.mobile-avatar-preview {
  position: fixed;
  inset: 0;
  z-index: 10001;
  display: flex;
  align-items: center;
  justify-content: center;
  background: rgba(0, 0, 0, 0.6);
  padding: 40px;
}
.mobile-avatar-preview img {
  width: 240px;
  height: 240px;
  border-radius: 50%;
  object-fit: cover;
  box-shadow: 0 20px 50px rgba(0, 0, 0, 0.4);
}

.mobile-form {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 0 18px 14px;
}
.mobile-form-label {
  font-size: 12px;
  font-weight: 800;
  color: var(--text);
  margin-top: 4px;
}
.mobile-form-label .required {
  color: #EC4141;
}
.mobile-form-label:first-child {
  margin-top: 0;
}
.mobile-form-hint {
  font-size: 11px;
  color: var(--text-muted);
  margin: -2px 0 4px;
  line-height: 1.4;
}
.mobile-textarea {
  width: 100%;
  box-sizing: border-box;
  padding: 10px 12px;
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--card);
  color: var(--text);
  font-size: 13px;
  font-family: inherit;
  line-height: 1.5;
  outline: none;
  resize: vertical;
  transition: border-color 0.18s, box-shadow 0.18s;
}
.mobile-textarea:focus {
  border-color: var(--accent);
  box-shadow: 0 0 0 3px var(--accent-soft);
}

.user-device-list { display: flex; flex-direction: column; gap: 8px; }
.user-device-item {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 10px 12px;
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--card-solid);
}
.user-device-item.is-banned { opacity: 0.72; }
.user-device-icon { flex-shrink: 0; color: var(--text-light); }
.user-device-info {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.user-device-name-row { display: flex; align-items: center; flex-wrap: wrap; gap: 5px; }
.user-device-model { font-size: 12px; font-weight: 700; color: var(--text); }
.platform-badge { font-size: 9px; font-weight: 700; padding: 2px 7px; border-radius: 999px; }
.platform-desktop { background: rgba(245, 158, 11, 0.14); color: #d97706; }
.platform-mobile { background: rgba(59, 130, 246, 0.14); color: #2563eb; }
.platform-watch { background: rgba(20, 184, 166, 0.14); color: #14b8a6; }
.user-device-current {
  font-size: 9px; font-weight: 700; padding: 2px 7px; border-radius: 999px;
  background: var(--accent-soft); color: var(--accent);
}
.user-device-banned-badge {
  font-size: 9px; font-weight: 700; padding: 2px 7px; border-radius: 999px;
  background: rgba(231, 76, 60, 0.16); color: #e74c3c;
}
.user-device-id { font-size: 10px; color: var(--text-muted); word-break: break-all; }
.user-device-meta { font-size: 10px; color: var(--text-light); }
.user-device-actions { flex-shrink: 0; }
.mobile-btn.btn-xs { padding: 5px 10px; font-size: 11px; border-radius: 8px; }
</style>
