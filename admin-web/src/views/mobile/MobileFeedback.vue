<template>
  <div class="mobile-page">
    <!-- 页面头部 -->
    <section class="mobile-page-head">
      <div class="mobile-head-info">
        <div class="mobile-head-title">
          反馈与建议
          <span v-if="stats.pending > 0" class="pending-badge">{{ stats.pending }} 项待处理</span>
        </div>
        <div class="mobile-head-desc">查看用户提交的反馈与建议，将问题标记为已解决或已拒绝。</div>
      </div>
      <div class="mobile-head-actions">
        <button class="mobile-btn" @click="openLimitModal">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/><path d="M12 8v4"/><path d="M12 16h.01"/></svg>
          上限
        </button>
        <button class="mobile-btn" @click="openStats">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 20V10"/><path d="M12 20V4"/><path d="M6 20v-6"/></svg>
          统计
        </button>
        <button class="mobile-btn primary" @click="openCreate">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>
          新建
        </button>
      </div>
    </section>

    <!-- 提交限制配置 -->
    <section class="mobile-card limit-panel">
      <div class="limit-actions">
        <input v-model="searchKeyword" class="mobile-input fb-search-input" type="text" placeholder="搜索内容、昵称..." @keyup.enter="applySearch" />
        <button class="fb-search-send" @click="applySearch">搜索</button>
        <button class="mobile-btn" @click="openRecycleBin">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/><line x1="10" y1="11" x2="10" y2="17"/><line x1="14" y1="11" x2="14" y2="17"/></svg>
          回收站
        </button>
      </div>
    </section>

    <!-- 统计卡片 -->
    <section class="stats-row">
      <div class="stat-chip" :class="{ active: status === '' }" @click="setStatus('')">
        <div class="stat-icon stat-icon-total"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/></svg></div>
        <span class="stat-num">{{ stats.total }}</span><span class="stat-label">全部</span>
      </div>
      <div class="stat-chip" :class="{ active: status === 'pending' }" @click="setStatus('pending')">
        <div class="stat-icon stat-icon-pending"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/></svg></div>
        <span class="stat-num">{{ stats.pending }}</span><span class="stat-label">待处理</span>
      </div>
      <div class="stat-chip" :class="{ active: status === 'processing' }" @click="setStatus('processing')">
        <div class="stat-icon stat-icon-processing"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 2v4"/><path d="M12 18v4"/><path d="M4.93 4.93l2.83 2.83"/><path d="M16.24 16.24l2.83 2.83"/><circle cx="12" cy="12" r="4"/></svg></div>
        <span class="stat-num">{{ stats.processing }}</span><span class="stat-label">处理中</span>
      </div>
      <div class="stat-chip" :class="{ active: status === 'resolved' }" @click="setStatus('resolved')">
        <div class="stat-icon stat-icon-resolved"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M22 11.08V12a10 10 0 1 1-5.93-9.14"/><polyline points="22 4 12 14.01 9 11.01"/></svg></div>
        <span class="stat-num">{{ stats.resolved }}</span><span class="stat-label">已解决</span>
      </div>
      <div class="stat-chip" :class="{ active: status === 'rejected' }" @click="setStatus('rejected')">
        <div class="stat-icon stat-icon-rejected"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"/><line x1="15" y1="9" x2="9" y2="15"/><line x1="9" y1="9" x2="15" y2="15"/></svg></div>
        <span class="stat-num">{{ stats.rejected }}</span><span class="stat-label">已拒绝</span>
      </div>
    </section>

    <section class="toolbar">
      <div class="toolbar-group">
        <button class="tool-btn" :class="{ active: type === '' }" @click="type = ''">全部类型</button>
        <button class="tool-btn" :class="{ active: type === 'problem' }" @click="type = 'problem'">问题反馈</button>
        <button class="tool-btn" :class="{ active: type === 'suggestion' }" @click="type = 'suggestion'">功能建议</button>
        <button class="tool-btn" :class="{ active: type === 'beta' }" @click="type = 'beta'">
          <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" style="vertical-align:-2px;margin-right:2px;"><path d="M9 3h6M10 3v6.5L4.5 19a1.7 1.7 0 0 0 1.5 2.5h12a1.7 1.7 0 0 0 1.5-2.5L14 9.5V3"/><path d="M6.5 14h11"/></svg>
          内测申请
        </button>
        <button class="tool-btn" :class="{ active: type === 'appeal' }" @click="type = 'appeal'">
          <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" style="vertical-align:-2px;margin-right:2px;"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>
          封禁申诉
        </button>
      </div>
      <div class="toolbar-right">
        <button class="sort-btn" @click="openSortMenu">
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5h10"/><path d="M11 9h7"/><path d="M11 13h4"/><path d="M3 17l3 3 3-3"/><path d="M6 18V4"/></svg>
          {{ sortLabel }}
        </button>
        <div class="batch-slot">
          <Transition name="batch-slide">
            <div v-if="batchMode" key="batch" class="batch-bar batch-abs">
              <label class="batch-select-all">
                <input type="checkbox" :checked="allSelected" @change="toggleSelectAll" />
                <span>全选</span>
              </label>
              <span class="batch-count">已选 {{ selectedIds.size }} 项</span>
              <button class="mobile-btn primary" :disabled="selectedIds.size === 0" @click="confirmBatchDelete">删除所选</button>
              <button class="mobile-btn" @click="exitBatchMode">退出</button>
            </div>
            <button v-else key="enter" class="mobile-btn batch-abs" @click="enterBatchMode">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/><rect x="14" y="14" width="7" height="7" rx="1"/></svg>
              批量
            </button>
          </Transition>
        </div>
      </div>
    </section>

    <div v-if="loading" class="mobile-empty"><span class="loader"></span> 加载中...</div>
    <div v-else-if="filteredList.length === 0" class="mobile-empty">
      <p class="empty-title">{{ status === '' ? '暂无反馈记录' : '该状态下暂无反馈' }}</p>
      <p class="empty-sub">用户提交的反馈与建议将显示在这里</p>
    </div>
    <div v-else class="mobile-list">
      <div v-for="f in filteredList" :key="f.id" class="mobile-item mfb-item" :class="{ 'batch-selected': selectedIds.has(f.id) }">
        <!-- 批量选择 -->
        <div v-if="batchMode" class="card-checkbox" @click.stop="toggleSelect(f.id)">
          <input type="checkbox" :checked="selectedIds.has(f.id)" />
        </div>
        <!-- 卡片头部 -->
        <div class="mfb-head">
          <div class="mfb-user">
            <img
              v-if="f.avatar_url"
              :src="f.avatar_url"
              alt="头像"
              class="user-avatar avatar-img"
              @click.stop="openViewer([f.avatar_url], 0)"
            />
            <div v-else class="user-avatar" :class="f.category === 'appeal' ? 'avatar-appeal' : (f.feedback_type === 'beta' ? 'avatar-beta' : (f.feedback_type === 'suggestion' ? 'avatar-suggestion' : 'avatar-problem'))">
              <svg v-if="f.category === 'appeal'" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/><path d="M12 8v4"/><path d="M12 16h.01"/></svg>
              <svg v-else-if="f.feedback_type === 'beta'" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M9 3h6M10 3v6.5L4.5 19a1.7 1.7 0 0 0 1.5 2.5h12a1.7 1.7 0 0 0 1.5-2.5L14 9.5V3"/><path d="M6.5 14h11"/></svg>
              <svg v-else-if="f.feedback_type === 'suggestion'" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M12 20h9"/><path d="M16.5 3.5a2.121 2.121 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5z"/></svg>
              <svg v-else width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg>
            </div>
            <div class="user-info">
              <div class="user-name-row">
                <span class="user-name">{{ f.nickname || '匿名用户' }}</span>
                <span v-if="f.platform && platformLabel(f.platform)" class="platform-badge" :class="`platform-${f.platform}`">{{ platformLabel(f.platform) }}</span>
                <span v-if="systemTagOf(f).label" class="platform-badge system-badge" :class="`system-${systemTagOf(f).key}`">{{ systemTagOf(f).label }}</span>
                <span v-if="f.app_version" class="platform-badge version-badge">{{ f.app_version }}</span>
              </div>
              <span class="user-id">{{ f.ciyuanxi_id || '后台创建' }}</span>
            </div>
          </div>
          <div class="mfb-head-right">
            <span v-if="f.category === 'appeal'" class="type-badge type-appeal">封禁申诉</span>
            <span v-else-if="f.feedback_type === 'beta'" class="type-badge type-beta">内测申请</span>
            <span v-else-if="f.feedback_type" class="type-badge" :class="f.feedback_type === 'suggestion' ? 'type-suggestion' : 'type-problem'">
              {{ f.feedback_type === 'suggestion' ? '功能建议' : '问题反馈' }}
            </span>
            <span class="status-badge" :class="`badge-${f.status}`">
              <svg v-if="f.status === 'resolved'" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3"><polyline points="20 6 9 17 4 12"/></svg>
              <svg v-else-if="f.status === 'rejected'" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
              <svg v-else-if="f.status === 'processing'" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5"><circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/></svg>
              {{ statusLabel(f.status) }}
            </span>
          </div>
        </div>

        <!-- 主体 -->
        <div class="mfb-main">
          <div class="mfb-left">
            <p class="mfb-content mfb-content-main fb-content-click" @click.stop="openContentDetail(f)">{{ f.content || '无内容' }}</p>
            <div class="detail-more">
              <div v-if="hasErrorLogs(f) || hasAllLogs(f)" class="log-summary">
                <span v-if="hasErrorLogs(f)" class="log-chip">错误日志 {{ formatLogSize(f.error_logs_chars) }}</span>
                <span v-if="hasAllLogs(f)" class="log-chip">全量日志 {{ formatLogSize(f.all_logs_chars) }}</span>
              </div>
              <div v-if="deviceInfoText(f)" class="device-info-row">
                <svg v-if="deviceIcon(f) === 'mobile'" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="5" y="2" width="14" height="20" rx="2"/><line x1="12" y1="18" x2="12.01" y2="18"/></svg>
                <svg v-else-if="deviceIcon(f) === 'watch'" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="6"/><polyline points="12 10 12 12 13 13"/><path d="M16.13 7.66l-.81-4.05a2 2 0 0 0-2-1.61h-2.68a2 2 0 0 0-2 1.61l-.78 4.05"/><path d="M7.88 16.36l.8 4a2 2 0 0 0 2 1.61h2.69a2 2 0 0 0 2-1.61l.81-4.05"/></svg>
                <svg v-else width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="4" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
                <span class="device-info-text">{{ deviceInfoText(f) }}</span>
              </div>
              <div v-if="f.assignee" class="assignee-row">
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg>
                <span>{{ f.status === 'rejected' ? '拒绝人' : '认领人' }}：{{ f.assignee }}</span>
                <span v-if="f.collaborators && f.collaborators !== '[]'" class="collab-badge">{{ getCollabCount(f) }} 人协同</span>
              </div>
              <div v-if="f.status === 'processing' && f.completed_by && f.completed_by !== '[]'" class="collab-progress">
                <span class="progress-text">{{ getCompletedDisplay(f) }}</span>
              </div>
              <div v-if="f.status === 'resolved' && f.resolve_note" class="resolve-note">
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><polyline points="14 2 14 8 20 8"/></svg>
                <div class="resolve-text"><span class="resolve-label">完成说明</span><span>{{ f.resolve_note }}</span></div>
              </div>
              <div v-if="f.status === 'resolved' && resolveImagesOf(f).length > 0" class="resolve-imgs" @click.stop="openViewer(resolveImagesOf(f), 0)">
                <template v-for="(img, i) in resolveImagesOf(f)" :key="i">
                  <video v-if="isVideoUrl(img)" :src="img" class="resolve-thumb" muted preload="metadata" />
                  <img v-else :src="img" class="resolve-thumb" alt="完成图片" />
                </template>
                <span v-if="resolveImagesOf(f).length > 1" class="resolve-count-badge">{{ resolveImagesOf(f).length }}</span>
              </div>
              <div v-if="f.status === 'rejected' && f.reject_reason" class="resolve-note reject-note">
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"/><line x1="15" y1="9" x2="9" y2="15"/><line x1="9" y1="9" x2="15" y2="15"/></svg>
                <div class="resolve-text"><span class="resolve-label">拒绝原因</span><span>{{ f.reject_reason }}</span></div>
              </div>
            </div>
          </div>
          <!-- 附件堆叠（仅显示第一张；视频按扩展名渲染 video 首帧） -->
          <div v-if="imagesOf(f).length > 0" class="img-stack" @click="openViewer(imagesOf(f), 0)">
            <template v-for="(img, i) in imagesOf(f)" :key="i">
              <video
                v-if="isVideoUrl(img)"
                :src="img"
                class="stack-thumb"
                :style="stackThumbStyle(i, imagesOf(f).length)"
                muted
                preload="metadata"
              />
              <img
                v-else
                :src="img"
                class="stack-thumb"
                :style="stackThumbStyle(i, imagesOf(f).length)"
                alt="反馈图片"
              />
            </template>
            <span v-if="imagesOf(f).length > 1" class="stack-count">{{ imagesOf(f).length }}</span>
          </div>
        </div>

        <!-- 卡片底部 -->
        <div class="mfb-foot">
          <div class="foot-meta">
            <span>发布时间：{{ fmtTime(f.created_at) }}</span>
            <span v-if="f.claimed_at"> | 认领时间：{{ fmtTime(f.claimed_at) }}</span>
            <span v-if="f.status === 'resolved' && f.resolved_at"> | 完成时间：{{ fmtTime(f.resolved_at) }}</span>
          </div>
          <div class="foot-actions">
            <button v-if="hasErrorLogs(f) || hasAllLogs(f)" class="act-btn act-log" @click="openLogModal(f)">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><polyline points="14 2 14 8 20 8"/><line x1="8" y1="13" x2="16" y2="13"/><line x1="8" y1="17" x2="16" y2="17"/></svg>
              日志
            </button>
            <button v-if="f.status === 'processing' && !isParticipant(f) && !isBeta(f)" class="act-btn act-collab" @click="requestCollaborate(f)">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M23 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/></svg>
              协同
            </button>
            <button v-if="isBeta(f) && (f.status === 'pending' || f.status === 'processing')" class="act-btn act-resolve" @click="openBetaApprove(f)">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5"><polyline points="20 6 9 17 4 12"/></svg>
              同意
            </button>
            <button v-if="f.status === 'pending' || (isBeta(f) && f.status === 'processing')" class="act-btn act-reject" @click="openReject(f)">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
              拒绝
            </button>
            <button v-if="f.status === 'processing' && isParticipant(f) && !isBeta(f)" class="act-btn act-abandon" @click="abandon(f)">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><path d="M1 4v6h6"/><path d="M3.51 15a9 9 0 1 0 2.13-9.36L1 10"/></svg>
              放弃
            </button>
            <button v-if="f.status === 'processing' && isParticipant(f) && !isBeta(f)" class="act-btn act-resolve" :disabled="hasCompleted(f)" :title="hasCompleted(f) ? '您已确认完成，等待其他参与人' : ''" @click="openResolve(f)">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5"><polyline points="20 6 9 17 4 12"/></svg>
              {{ hasCompleted(f) ? '已确认' : '完成' }}
            </button>
            <button v-if="(f.status === 'pending' || (f.status === 'processing' && !isParticipant(f))) && !isBeta(f)" class="act-btn act-claim" :class="{ 'act-transfer': f.status === 'processing' && !isParticipant(f) }" @click="claim(f)">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg>
              {{ f.status === 'processing' && !isParticipant(f) ? '转认' : '认领' }}
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- 完成说明弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="resolveVisible" class="mobile-dialog-overlay" @click.self="closeResolve">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:400px;">
        <div class="mobile-dialog-title">完成反馈</div>
        <div class="resolve-target-info" v-if="resolveTarget">
          <strong>{{ resolveTarget.title || '无标题' }}</strong>
          <span>{{ resolveTarget.nickname || '匿名用户' }} · {{ resolveTarget.ciyuanxi_id || '-' }}</span>
        </div>
        <textarea v-model="resolveNote" class="mobile-dialog-input" rows="4" maxlength="1000" placeholder="请填写完成说明（必填）" style="min-height:90px;resize:vertical;"></textarea>
        <div class="mfb-resolve-images">
          <span class="mfb-resolve-opt">完成附件（选填）</span>
          <div class="mfb-dropzone mfb-resolve-dropzone" :class="{ dragging: resolveDragging, has: resolveImages.length > 0 }" @dragover.prevent="resolveDragging = true" @dragleave.prevent="resolveDragging = false" @drop.prevent="onResolveDrop" @click="resolveImageInput?.click()">
            <input ref="resolveImageInput" type="file" accept="image/jpeg,image/png,image/webp,image/gif,video/mp4" multiple hidden @change="onResolveFileChange" />
            <div class="mfb-dropzone-text">
              <strong>{{ resolveImages.length > 0 ? `已选择 ${resolveImages.length} 个附件` : '点击选择完成附件' }}</strong>
              <span>支持图片 / GIF / MP4，选填，将随完成说明一起展示给提交反馈的用户</span>
            </div>
          </div>
          <div v-if="resolveImages.length > 0" class="mfb-preview">
            <div v-for="(img, i) in resolveImages" :key="i" class="mfb-preview-item">
              <video v-if="isVideoUrl(img)" :src="img" class="mfb-preview-img" muted preload="metadata" @click.stop="openViewer(resolveImages, i)" />
              <img v-else :src="img" class="mfb-preview-img" @click.stop="openViewer(resolveImages, i)" />
              <button class="mfb-preview-remove" @click.stop="resolveImages.splice(i, 1)">×</button>
            </div>
          </div>
        </div>
        <div class="mobile-dialog-actions">
          <button class="mobile-dialog-btn cancel" @click="closeResolve">取消</button>
          <button class="mobile-dialog-btn confirm" :disabled="resolveSaving || resolveReading > 0 || !resolveNote.trim()" @click="confirmResolve">{{ resolveSaving ? '提交中...' : '确认完成' }}</button>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 拒绝理由弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="rejectVisible" class="mobile-dialog-overlay" @click.self="closeReject">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:400px;">
        <div class="mobile-dialog-title">拒绝反馈</div>
        <div class="resolve-target-info" v-if="rejectTarget">
          <strong>{{ rejectTarget.title || '无标题' }}</strong>
          <span>{{ rejectTarget.nickname || '匿名用户' }} · {{ rejectTarget.ciyuanxi_id || '-' }}</span>
        </div>
        <textarea v-model="rejectNote" class="mobile-dialog-input" rows="4" maxlength="1000" placeholder="请填写拒绝理由（必填）" style="min-height:90px;resize:vertical;"></textarea>
        <div class="mobile-dialog-actions">
          <button class="mobile-dialog-btn cancel" @click="closeReject">取消</button>
          <button class="mobile-dialog-btn confirm danger" :disabled="rejectSaving || !rejectNote.trim()" @click="confirmReject">{{ rejectSaving ? '提交中...' : '确认拒绝' }}</button>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 同意内测申请弹窗（回执必填，同意后设备自动加入内测名单） -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="betaApproveVisible" class="mobile-dialog-overlay" @click.self="closeBetaApprove">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:400px;">
        <div class="mobile-dialog-title">同意内测申请</div>
        <div class="resolve-target-info" v-if="betaApproveTarget">
          <strong>{{ betaApproveTarget.title || '内测申请' }}</strong>
          <span>{{ betaApproveTarget.nickname || '匿名用户' }} · {{ betaApproveTarget.ciyuanxi_id || '-' }}</span>
        </div>
        <div v-if="betaApproveTarget?.device_id" class="beta-device-info">
          <span>同意后将把设备 <code>{{ betaApproveTarget.device_id }}</code> 自动加入版本管理的内测名单</span>
        </div>
        <div v-else class="beta-device-info beta-device-missing">
          <span>该申请未携带设备ID，同意后无法自动加入内测名单，请人工在版本管理中添加</span>
        </div>
        <input v-model="betaApproveDeviceNote" class="mobile-dialog-input" type="text" maxlength="255" placeholder="设备备注（可选），便于区分设备（如：张三的小米15）" />
        <textarea v-model="betaApproveNote" class="mobile-dialog-input" rows="4" maxlength="1000" placeholder="请填写同意回执（必填）" style="min-height:90px;resize:vertical;"></textarea>
        <div class="mobile-dialog-actions">
          <button class="mobile-dialog-btn cancel" @click="closeBetaApprove">取消</button>
          <button class="mobile-dialog-btn confirm" :disabled="betaApproveSaving || !betaApproveNote.trim()" @click="confirmBetaApprove">{{ betaApproveSaving ? '提交中...' : '确认同意' }}</button>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 日志弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="logVisible" class="mobile-dialog-overlay" @click.self="closeLog">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:440px;max-height:88vh;">
        <div class="mobile-dialog-title">反馈日志</div>
        <div class="log-tabs">
          <button class="log-tab" :class="{ active: activeLogTab === 'error' }" :disabled="!logTarget?.error_logs" @click="activeLogTab = 'error'">错误日志</button>
          <button class="log-tab" :class="{ active: activeLogTab === 'all' }" :disabled="!logTarget?.all_logs" @click="activeLogTab = 'all'">全量日志</button>
        </div>
        <div class="log-body">
          <div v-if="logLoading" class="mobile-empty">加载中...</div>
          <pre v-else class="log-content">{{ currentLogText || '暂无日志内容' }}</pre>
        </div>
        <div class="mobile-dialog-actions">
          <button class="mobile-dialog-btn cancel" @click="closeLog">关闭</button>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 新建事项弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="createVisible" class="mobile-dialog-overlay" @click.self="closeCreate">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:360px;max-height:88vh;">
        <div class="mobile-dialog-title">新建事项</div>
        <div class="mfb-create-body">
          <div class="mfb-type-row">
            <span class="mfb-type-label">平台版本<em>*</em></span>
            <button class="mfb-type-btn" :class="{ active: createPlatform === 'desktop' }" @click="createPlatform = 'desktop'">桌面版</button>
            <button class="mfb-type-btn" :class="{ active: createPlatform === 'mobile' }" @click="createPlatform = 'mobile'">移动版</button>
            <button class="mfb-type-btn" :class="{ active: createPlatform === 'watch' }" @click="createPlatform = 'watch'">腕上版</button>
          </div>
          <div class="mfb-type-row" style="margin-top:8px;">
            <span class="mfb-type-label">事项类型<em>*</em></span>
            <button class="mfb-type-btn" :class="{ active: createType === 'problem' }" @click="createType = 'problem'">问题反馈</button>
            <button class="mfb-type-btn" :class="{ active: createType === 'suggestion' }" @click="createType = 'suggestion'">功能建议</button>
          </div>
          <textarea v-model="createContent" class="mobile-dialog-input" rows="4" placeholder="请输入内容描述（最多 1000 字）" maxlength="1000" style="min-height:90px;resize:vertical;"></textarea>
          <label class="mfb-create-notify">
            <input v-model="createNotify" type="checkbox" />
            <span>发送外部通知</span>
          </label>
          <div class="mfb-dropzone" :class="{ dragging: createDragging, has: createImages.length > 0 }" @dragover.prevent="createDragging = true" @dragleave.prevent="createDragging = false" @drop.prevent="onDrop" @click="fileInput?.click()">
            <input ref="fileInput" type="file" accept="image/jpeg,image/png,image/webp,image/gif,video/mp4" multiple hidden @change="onFileChange" />
            <div class="mfb-dropzone-text">
              <strong>{{ createImages.length > 0 ? `已选择 ${createImages.length} 个附件` : '点击或拖拽附件到此处' }}</strong>
              <span>支持图片 / GIF / MP4，图片不超过 8MB、视频不超过 16MB</span>
            </div>
          </div>
          <div v-if="createImages.length > 0" class="mfb-preview">
            <div v-for="(img, i) in createImages" :key="i" class="mfb-preview-item">
              <video v-if="isVideoUrl(img)" :src="img" class="mfb-preview-img" muted preload="metadata" @click.stop="openViewer(createImages, i)" />
              <img v-else :src="img" class="mfb-preview-img" @click.stop="openViewer(createImages, i)" />
              <button class="mfb-preview-remove" @click.stop="createImages.splice(i, 1)">×</button>
            </div>
          </div>
          <div class="mfb-create-gap"></div>
        </div>
        <div class="mobile-dialog-actions">
          <button class="mobile-dialog-btn cancel" @click="closeCreate">取消</button>
          <button class="mobile-dialog-btn confirm" :disabled="createSaving || createReading > 0 || !createContent.trim() || !createType || !createPlatform" @click="submitCreate">{{ createSaving ? '发布中...' : '发布' }}</button>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 统计弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="statsVisible" class="mobile-dialog-overlay" @click.self="statsVisible = false">
      <div class="mobile-dialog mfb-stats" style="display:flex;flex-direction:column;max-width:420px;max-height:88vh;">
        <div class="mobile-dialog-title">管理员处理统计</div>
        <div class="mfb-stats-body">
          <div v-if="statsLoading" class="mobile-empty">加载中...</div>
          <template v-else>
            <div class="mfb-stats-total">
              <strong>{{ statsGrand }}</strong>
              <span>累计处理反馈总量</span>
            </div>
            <div v-if="statsList.length === 0" class="mobile-empty">暂无统计数据</div>
            <div v-else class="mfb-stats-list">
              <div v-for="(row, i) in statsList" :key="i" class="mfb-stats-row">
                <div class="mfb-stats-admin"><span class="mfb-dot" :class="row.admin_name === '未认领' ? 'dot-unclaimed' : `dot-${i % 4}`"></span>{{ row.admin_name }}</div>
                <div class="mfb-stats-nums">
                  <span>总量 <b>{{ row.total }}</b></span>
                  <span><i class="dot-pending"></i>待处理 <b class="c-pending">{{ row.pending }}</b></span>
                  <span><i class="dot-processing"></i>处理中 <b class="c-processing">{{ row.processing }}</b></span>
                  <span><i class="dot-resolved"></i>已解决 <b class="c-resolved">{{ row.resolved }}</b></span>
                  <span><i class="dot-rejected"></i>已拒绝 <b class="c-rejected">{{ row.rejected }}</b></span>
                </div>
              </div>
            </div>
          </template>
        </div>
        <div class="mobile-dialog-actions">
          <button class="mobile-dialog-btn cancel" @click="statsVisible = false">关闭</button>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 回收站弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="recycleVisible" class="mobile-dialog-overlay" @click.self="closeRecycle">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:420px;max-height:88vh;">
        <div class="mobile-dialog-title">回收站</div>
        <div class="recycle-body">
          <div class="recycle-tip">已删除的记录将保留 14 天，超期自动永久清除。可点击「恢复」将记录还原。</div>
          <div v-if="recycleLoading" class="mobile-empty">加载中...</div>
          <div v-else-if="recycleList.length === 0" class="mobile-empty">回收站为空</div>
          <div v-else class="recycle-list">
            <div v-for="item in recycleList" :key="item.id" class="recycle-item">
              <div class="recycle-item-main">
                <div class="recycle-item-title">{{ item.title || '无标题' }}</div>
                <div class="recycle-item-meta">
                  <span v-if="item.category === 'appeal'" class="type-badge type-appeal small">封禁申诉</span>
                  <span v-else-if="item.feedback_type === 'beta'" class="type-badge type-beta small">内测申请</span>
                  <span v-else-if="item.feedback_type === 'suggestion'" class="type-badge type-suggestion small">功能建议</span>
                  <span v-else class="type-badge type-problem small">问题反馈</span>
                  <span class="recycle-user">{{ item.nickname || '匿名' }}</span>
                  <span>删除人：{{ item.deleted_by || '-' }}</span>
                  <span class="recycle-remaining" :class="{ urgent: item.remaining_hours < 48 }">剩余 {{ Math.floor((item.remaining_hours || 0) / 24) }} 天 {{ (item.remaining_hours || 0) % 24 }} 小时</span>
                </div>
              </div>
              <button class="mobile-btn" @click="restoreItem(item.id)">恢复</button>
            </div>
          </div>
        </div>
        <div class="mobile-dialog-actions">
          <button class="mobile-dialog-btn cancel" @click="closeRecycle">关闭</button>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 提交上限设置弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="limitVisible" class="mobile-dialog-overlay" @click.self="closeLimit">
      <div class="mobile-dialog" style="display:flex;flex-direction:column;max-width:320px;">
        <div class="mobile-dialog-title">每日反馈提交上限</div>
        <div class="mfb-limit-body">
          <p class="mfb-limit-desc">设置每个用户每天最多可提交的反馈条数，0 表示不限，修改后立即生效。</p>
          <input v-model.number="limitInput" class="mobile-input" type="number" min="0" max="10000" step="1" :disabled="limitSaving" @keyup.enter="saveLimit" />
        </div>
        <div class="mobile-dialog-actions">
          <button class="mobile-dialog-btn cancel" @click="closeLimit">取消</button>
          <button class="mobile-dialog-btn confirm" :disabled="limitSaving" @click="saveLimit">{{ limitSaving ? '保存中...' : '保存' }}</button>
        </div>
      </div>
    </div>
    </Transition>

    <!-- 图片查看器 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="viewerVisible" class="mobile-dialog-overlay mfb-viewer" @click.self="viewerVisible = false">
      <button class="mfb-viewer-close" @click="viewerVisible = false">×</button>
      <button v-if="viewerList.length > 1" class="mfb-viewer-nav prev" @click="viewerPrev">‹</button>
      <video
        v-if="viewerList[viewerIndex] && isVideoUrl(viewerList[viewerIndex])"
        :key="viewerIndex"
        :src="viewerList[viewerIndex]"
        class="mfb-viewer-img"
        controls
        muted
        autoplay
        playsinline
      />
      <img v-else-if="viewerList[viewerIndex]" :src="viewerList[viewerIndex]" class="mfb-viewer-img" />
      <button v-if="viewerList.length > 1" class="mfb-viewer-nav next" @click="viewerNext">›</button>
      <div v-if="viewerList.length > 1" class="mfb-viewer-counter">{{ viewerIndex + 1 }} / {{ viewerList.length }}</div>
    </div>
    </Transition>

    <!-- 留言详情弹窗 -->
    <Transition name="mobile-fade" @before-leave="removeBackdropBlur">
    <div v-if="contentDetailVisible" class="mobile-dialog-overlay" @click.self="closeContentDetail">
      <div class="mobile-dialog mfb-detail-dialog" style="display:flex;flex-direction:column;max-width:400px;max-height:86vh;">
        <div class="mobile-dialog-title">留言详情</div>
        <div v-if="contentDetailItem" class="mfb-detail-body">
          <div class="mfb-detail-user">
            <strong class="mfb-detail-name">{{ contentDetailItem.nickname || '匿名用户' }}</strong>
            <span v-if="contentDetailItem.platform && platformLabel(contentDetailItem.platform)" class="platform-badge" :class="`platform-${contentDetailItem.platform}`">{{ platformLabel(contentDetailItem.platform) }}</span>
            <span v-if="systemTagOf(contentDetailItem).label" class="platform-badge system-badge" :class="`system-${systemTagOf(contentDetailItem).key}`">{{ systemTagOf(contentDetailItem).label }}</span>
            <span v-if="contentDetailItem.app_version" class="platform-badge version-badge">{{ contentDetailItem.app_version }}</span>
            <span v-if="contentDetailItem.category === 'appeal'" class="type-badge type-appeal">封禁申诉</span>
            <span v-else-if="contentDetailItem.feedback_type" class="type-badge" :class="contentDetailItem.feedback_type === 'suggestion' ? 'type-suggestion' : 'type-problem'">
              {{ contentDetailItem.feedback_type === 'suggestion' ? '功能建议' : '问题反馈' }}
            </span>
            <span class="status-badge" :class="`badge-${contentDetailItem.status}`">{{ statusLabel(contentDetailItem.status) }}</span>
            <span class="mfb-detail-time">{{ fmtTime(contentDetailItem.created_at) }}</span>
          </div>
          <div v-if="deviceInfoText(contentDetailItem)" class="device-info-row">
            <svg v-if="deviceIcon(contentDetailItem) === 'mobile'" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="5" y="2" width="14" height="20" rx="2"/><line x1="12" y1="18" x2="12.01" y2="18"/></svg>
            <svg v-else-if="deviceIcon(contentDetailItem) === 'watch'" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="6"/><polyline points="12 10 12 12 13 13"/><path d="M16.13 7.66l-.81-4.05a2 2 0 0 0-2-1.61h-2.68a2 2 0 0 0-2 1.61l-.78 4.05"/><path d="M7.88 16.36l.8 4a2 2 0 0 0 2 1.61h2.69a2 2 0 0 0 2-1.61l.81-4.05"/></svg>
            <svg v-else width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="4" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>
            <span class="device-info-text">{{ deviceInfoText(contentDetailItem) }}</span>
          </div>
          <p class="mfb-detail-content">{{ contentDetailItem.content || '无内容' }}</p>
          <div v-if="imagesOf(contentDetailItem).length > 0" class="mfb-detail-imgs">
            <template v-for="(img, i) in imagesOf(contentDetailItem)" :key="i">
              <video
                v-if="isVideoUrl(img)"
                :src="img"
                class="mfb-detail-img"
                muted
                preload="metadata"
                @click.stop="openViewer(imagesOf(contentDetailItem), i)"
              />
              <img
                v-else
                :src="img"
                class="mfb-detail-img"
                alt="反馈图片"
                @click.stop="openViewer(imagesOf(contentDetailItem), i)"
              />
            </template>
          </div>
        </div>
        <div class="mobile-dialog-actions">
          <button class="mobile-dialog-btn cancel" @click="closeContentDetail">关闭</button>
        </div>
      </div>
    </div>
    </Transition>
  </div>
</template>

<script setup lang="ts">
import { onMounted, onUnmounted, ref, computed, watch } from 'vue'
import { adminApi, showToast, getAdminUser } from '@/api/client'
import { mobileConfirm, mobileActionMenu, mobileInfo, removeBackdropBlur } from '@/utils/mobileDialog'
import { fmtTime } from '@/utils/time'
import {
  completedOf,
  collaboratorsOf,
  deviceIcon,
  deviceInfoText,
  formatLogSize,
  hasAllLogs,
  hasCompletedBy,
  hasErrorLogs,
  isBeta,
  platformLabel,
  statusLabel,
  systemTagOf,
} from '@/composables/feedback/shared'
import {
  isVideoUrl,
  checkFeedbackFile,
  readFeedbackFile,
  itemImages as imagesOf,
  resolveItemImages as resolveImagesOf,
  stackThumbStyle,
} from '@/composables/feedback/images'
import './MobilePage.css'

const currentAdminName = getAdminUser()?.username || ''
function isMineFeedback(f: any): boolean {
  return !!f.assignee && f.assignee === currentAdminName
}

// ===== 协同功能辅助（parseJsonArray/collaboratorsOf/completedOf 复用 composables/feedback/shared） =====
function isCollaborator(f: any): boolean {
  return collaboratorsOf(f).includes(currentAdminName)
}
function isParticipant(f: any): boolean {
  return isMineFeedback(f) || isCollaborator(f)
}
function getCollabCount(f: any): number {
  return collaboratorsOf(f).length
}
function getCompletedDisplay(f: any): string {
  const done = completedOf(f).length
  const total = 1 + collaboratorsOf(f).length
  return `完成 ${done}/${total}`
}
function hasCompleted(f: any): boolean {
  return hasCompletedBy(f, currentAdminName)
}

const loading = ref(false)
const status = ref('')
const type = ref('')
const sortMode = ref('post_time_desc')
const list = ref<any[]>([])
const limitInput = ref(20)
const limitSaving = ref(false)
const limitVisible = ref(false)
const searchKeyword = ref('')
const appliedKeyword = ref('')

function applySearch() {
  appliedKeyword.value = searchKeyword.value.trim()
}

function openLimitModal() {
  limitVisible.value = true
}
function closeLimit() {
  if (limitSaving.value) return
  limitVisible.value = false
}

const sortOptions = [
  { key: 'post_time_desc', label: '最新提交' },
  { key: 'post_time_asc', label: '最早提交' },
  { key: 'update_desc', label: '最近更新' },
]
const sortLabel = computed(() => sortOptions.find(o => o.key === sortMode.value)?.label || '排序')

async function openSortMenu() {
  const key = await mobileActionMenu('排序方式', sortOptions.map(o => ({ key: o.key, label: o.label })))
  if (key) {
    sortMode.value = key
    loadList()
  }
}

const stats = ref({ total: 0, pending: 0, processing: 0, resolved: 0, rejected: 0 })

const filteredList = computed(() => {
  let arr = list.value
  if (status.value !== '') arr = arr.filter(f => f.status === status.value)
  if (type.value === 'appeal') arr = arr.filter(f => f.category === 'appeal')
  else if (type.value !== '') arr = arr.filter(f => f.feedback_type === type.value && f.category !== 'appeal')
  const kw = appliedKeyword.value.trim().toLowerCase()
  if (kw) {
    arr = arr.filter(f =>
      (f.content || '').toLowerCase().includes(kw) ||
      (f.nickname || '').toLowerCase().includes(kw) ||
      (f.title || '').toLowerCase().includes(kw)
    )
  }
  return arr
})

function setStatus(s: string) {
  status.value = s
  loadList()
}

// 附件解析/堆叠样式复用 composables/feedback/images（桌面端与移动端共用同一实现）

// ===== 日志 =====
const logVisible = ref(false)
const logTarget = ref<any>(null)
const logLoading = ref(false)
const activeLogTab = ref<'error' | 'all'>('error')
const currentLogText = computed(() => (logTarget.value ? (activeLogTab.value === 'error' ? (logTarget.value.error_logs || '') : (logTarget.value.all_logs || '')) : ''))
async function openLogModal(item: any) {
  logVisible.value = true
  logTarget.value = item
  activeLogTab.value = hasErrorLogs(item) ? 'error' : 'all'
  logLoading.value = true
  const res = await adminApi<any>('get_feedback_detail', { id: item.id })
  logLoading.value = false
  if (res.code === 200 && res.data) {
    logTarget.value = res.data
    activeLogTab.value = res.data.error_logs ? 'error' : 'all'
  } else { showToast(res.msg || '日志加载失败') }
}
function closeLog() { if (!logLoading.value) { logVisible.value = false; logTarget.value = null } }

let listSeq = 0
async function loadList(silent = false) {
  const seq = ++listSeq
  if (!silent) loading.value = true
  const res = await adminApi<any>('list_feedback', { status_filter: status.value === '' ? '' : status.value, sort: sortMode.value })
  if (seq !== listSeq) return
  if (res.code === 200 && res.data) {
    list.value = res.data.list || []
    if (res.data.stats) stats.value = res.data.stats
  } else if (!silent) {
    list.value = []
    showToast(res.msg || '反馈列表加载失败')
  }
  loading.value = false
}

// ===== 限制 =====
async function loadLimit() {
  const res = await adminApi<any>('get_feedback_limit')
  if (res.code === 200 && res.data) limitInput.value = Number(res.data.feedback_daily_limit ?? 20)
}
async function saveLimit() {
  // 清空输入框时 v-model.number 为 ''，不能按 Number('') === 0（不限）处理
  const raw = String(limitInput.value ?? '').trim()
  const v = Number(raw)
  if (!/^\d+$/.test(raw) || v < 0 || v > 10000) return showToast('上限需为 0 到 10000 的整数')
  limitSaving.value = true
  const res = await adminApi('update_feedback_limit', { feedback_daily_limit: v })
  limitSaving.value = false
  if (res.code === 200) {
    limitVisible.value = false
    showToast('限制已保存', 'success')
  } else showToast(res.msg || '保存失败')
}

// ===== 认领 =====
async function claim(f: any) {
  const isTransfer = f.status === 'processing'
  const ok = await mobileConfirm(isTransfer ? '确认将该反馈转认领到自己名下？认领后问题将转移到您的名下。' : '确认认领该反馈？认领后将自动划入您的名下并移入处理中。', { title: '认领反馈', confirmText: '认领' })
  if (!ok) return
  const res = await adminApi('claim_feedback', { id: f.id })
  if (res.code === 200) {
    showToast(isTransfer ? '已转认领到自己名下' : '认领成功，已置为处理中', 'success')
    await loadList()
  } else { showToast(res.msg || '认领失败') }
}

// ===== 发起协同 =====
async function requestCollaborate(f: any) {
  const ok = await mobileConfirm(`确认申请协同处理该反馈？需认领人 ${f.assignee} 弹窗同意后方可加入。`, { title: '申请协同', confirmText: '申请' })
  if (!ok) return
  const res = await adminApi('add_collaborator', { id: f.id })
  if (res.code === 200) {
    showToast('协同请求已发送，等待认领人确认', 'success')
  } else { showToast(res.msg || '操作失败') }
}

// ===== 处理协同请求（认领人同意/拒绝） =====
async function respondCollabRequest(request: any, approve: boolean) {
  const res = await adminApi('respond_collab_request', { request_id: request.id, approve: approve ? 1 : 0 })
  if (res.code === 200) {
    showToast(approve ? `已同意 ${request.requester} 协同处理` : `已拒绝 ${request.requester} 的协同请求`, 'success')
    await loadList()
  } else { showToast(res.msg || '操作失败') }
}

// ===== 轮询协同请求与通知（转认告知 / 协同结果 / 协同完成） =====
let alertPollTimer: ReturnType<typeof setInterval> | null = null
let alertProcessing = false
async function pollFeedbackAlerts() {
  if (alertProcessing) return
  alertProcessing = true
  try {
    const reqRes = await adminApi<any>('poll_collab_requests')
    if (reqRes.code === 200 && reqRes.data?.list?.length) {
      for (const req of reqRes.data.list) {
        const approve = await mobileConfirm(`${req.requester} 请求协同处理反馈「${req.feedback_title || '无标题'}」，是否同意？`, {
          title: '协同请求',
          confirmText: '同意',
          cancelText: '拒绝',
        })
        await respondCollabRequest(req, approve)
      }
    }
    const notifRes = await adminApi<any>('poll_admin_notifications')
    if (notifRes.code === 200 && notifRes.data?.list?.length) {
      const list = notifRes.data.list
      for (const n of list) {
        await mobileInfo(n.content, { title: '反馈通知' })
      }
      await adminApi('mark_notifications_read', { ids: list.map((n: any) => n.id) })
      await loadList(true)
    }
  } catch {
  } finally {
    alertProcessing = false
  }
}

// ===== 放弃认领 =====
async function abandon(f: any) {
  const ok = await mobileConfirm('确认放弃认领该反馈？仅放弃自己的账号，其他参与人不受影响。', { title: '放弃认领', confirmText: '放弃', danger: true })
  if (!ok) return
  const res = await adminApi('abandon_feedback', { id: f.id })
  if (res.code === 200) {
    showToast(res.msg || '已放弃', 'success')
    await loadList()
  } else { showToast(res.msg || '操作失败') }
}

// ===== 完成弹窗 =====
const resolveVisible = ref(false)
const resolveTarget = ref<any>(null)
const resolveNote = ref('')
const resolveSaving = ref(false)
const resolveImages = ref<string[]>([])
const resolveReading = ref(0)
const resolveDragging = ref(false)
const resolveImageInput = ref<HTMLInputElement | null>(null)
let resolveSession = 0
function openResolve(f: any) {
  resolveSession++
  resolveTarget.value = f
  resolveNote.value = ''
  resolveImages.value = []
  resolveReading.value = 0
  resolveDragging.value = false
  resolveSaving.value = false
  resolveVisible.value = true
}
function closeResolve() {
  if (resolveSaving.value) return
  resolveSession++
  resolveReading.value = 0
  resolveVisible.value = false
  resolveTarget.value = null
}
function onResolveFileChange(e: Event) {
  const input = e.target as HTMLInputElement
  if (input.files) handleResolveFiles(Array.from(input.files))
  input.value = ''
}
function onResolveDrop(e: DragEvent) {
  e.preventDefault(); resolveDragging.value = false
  const files = e.dataTransfer?.files
  if (files) handleResolveFiles(Array.from(files))
}
function handleResolveFiles(files: File[]) {
  const remaining = 6 - resolveImages.value.length - resolveReading.value
  if (remaining <= 0) return showToast('最多上传 6 个附件')
  const session = resolveSession
  for (const file of files.slice(0, remaining)) {
    const err = checkFeedbackFile(file)
    if (err) { showToast(err); continue }
    resolveReading.value++
    readFeedbackFile(file)
      .then((dataUrl) => {
        if (session !== resolveSession) return
        if (resolveImages.value.length >= 6) return
        resolveImages.value.push(dataUrl)
      })
      .catch(() => { if (session === resolveSession) showToast(`附件 ${file.name} 读取失败`) })
      .finally(() => { if (session === resolveSession) resolveReading.value = Math.max(0, resolveReading.value - 1) })
  }
}
async function confirmResolve() {
  if (resolveSaving.value) return
  if (resolveReading.value > 0) return showToast('附件读取中，请稍候')
  if (!resolveTarget.value || !resolveNote.value.trim()) return
  resolveSaving.value = true
  const f = resolveTarget.value
  const hasCollab = collaboratorsOf(f).length > 0
  const res = await adminApi(hasCollab ? 'collaborator_complete' : 'resolve_feedback', {
    id: f.id,
    note: resolveNote.value.trim(),
    images: resolveImages.value,
  })
  resolveSaving.value = false
  if (res.code === 200) {
    if (hasCollab) {
      if (res.data?.resolved) {
        showToast('协同反馈已全部完成', 'success')
      } else {
        showToast(`已确认完成（${res.data?.completed ?? 0}/${res.data?.total ?? 0}），等待其他参与人`, 'success')
      }
    } else {
      showToast('反馈已完成', 'success')
    }
    closeResolve()
    await loadList()
  } else { showToast(res.msg || '操作失败') }
}

// ===== 拒绝弹窗 =====
const rejectVisible = ref(false)
const rejectTarget = ref<any>(null)
const rejectNote = ref('')
const rejectSaving = ref(false)
function openReject(f: any) { rejectTarget.value = f; rejectNote.value = ''; rejectSaving.value = false; rejectVisible.value = true }
function closeReject() { if (!rejectSaving.value) { rejectVisible.value = false; rejectTarget.value = null } }
async function confirmReject() {
  if (rejectSaving.value) return
  if (!rejectTarget.value || !rejectNote.value.trim()) return
  rejectSaving.value = true
  const res = await adminApi('update_feedback_status', { id: rejectTarget.value.id, status: 'rejected', reason: rejectNote.value.trim() })
  rejectSaving.value = false
  if (res.code === 200) {
    closeReject()
    showToast('已拒绝该反馈', 'success')
    await loadList()
  } else { showToast(res.msg || '操作失败') }
}

// ===== 内测申请（feedback_type='beta'）：仅有同意/拒绝两种处理（isBeta 复用 shared） =====
const betaApproveVisible = ref(false)
const betaApproveTarget = ref<any>(null)
const betaApproveNote = ref('')
const betaApproveDeviceNote = ref('')
const betaApproveSaving = ref(false)
function openBetaApprove(f: any) { betaApproveTarget.value = f; betaApproveNote.value = ''; betaApproveDeviceNote.value = ''; betaApproveSaving.value = false; betaApproveVisible.value = true }
function closeBetaApprove() { if (!betaApproveSaving.value) { betaApproveVisible.value = false; betaApproveTarget.value = null; betaApproveNote.value = ''; betaApproveDeviceNote.value = '' } }
async function confirmBetaApprove() {
  if (betaApproveSaving.value) return
  if (!betaApproveTarget.value || !betaApproveNote.value.trim()) return
  betaApproveSaving.value = true
  const res = await adminApi('resolve_beta_application', { id: betaApproveTarget.value.id, note: betaApproveNote.value.trim(), device_note: betaApproveDeviceNote.value.trim() })
  betaApproveSaving.value = false
  if (res.code === 200) {
    closeBetaApprove()
    showToast(res.data?.device_added ? '已同意，设备已自动加入内测名单' : '已同意该内测申请', 'success')
    await loadList()
  } else { showToast(res.msg || '操作失败') }
}

// ===== 批量管理 =====
const batchMode = ref(false)
const selectedIds = ref<Set<number>>(new Set())
const allSelected = computed(() => filteredList.value.length > 0 && filteredList.value.every(f => selectedIds.value.has(f.id)))
function enterBatchMode() { batchMode.value = true; selectedIds.value.clear() }
function exitBatchMode() { batchMode.value = false; selectedIds.value.clear() }
function toggleSelect(id: number) {
  if (selectedIds.value.has(id)) selectedIds.value.delete(id)
  else selectedIds.value.add(id)
  selectedIds.value = new Set(selectedIds.value)
}
function toggleSelectAll() {
  filteredList.value.forEach(f => {
    if (allSelected.value) selectedIds.value.delete(f.id)
    else selectedIds.value.add(f.id)
  })
  selectedIds.value = new Set(selectedIds.value)
}
watch(filteredList, (list) => {
  if (selectedIds.value.size === 0) return
  const visible = new Set(list.map(f => f.id))
  let changed = false
  for (const id of Array.from(selectedIds.value)) {
    if (!visible.has(id)) { selectedIds.value.delete(id); changed = true }
  }
  if (changed) selectedIds.value = new Set(selectedIds.value)
})

async function confirmBatchDelete() {
  const visibleIds = new Set(filteredList.value.map(f => f.id))
  const ids = Array.from(selectedIds.value).filter(id => visibleIds.has(id))
  if (ids.length === 0) return
  const ok = await mobileConfirm(`确认将选中的 ${ids.length} 条记录移入回收站？14 天内可恢复。`, { title: '批量删除', confirmText: '删除', danger: true })
  if (!ok) return
  const res = await adminApi('batch_delete_feedback', { ids })
  if (res.code === 200) {
    showToast(`已删除 ${res.data?.deleted ?? ids.length} 条记录`, 'success')
    exitBatchMode()
    await loadList()
  } else { showToast(res.msg || '删除失败') }
}

// ===== 回收站 =====
const recycleVisible = ref(false)
const recycleLoading = ref(false)
const recycleList = ref<any[]>([])
async function openRecycleBin() {
  recycleVisible.value = true
  await loadRecycleBin()
}
function closeRecycle() { if (!recycleLoading.value) recycleVisible.value = false }
async function loadRecycleBin() {
  recycleLoading.value = true
  const res = await adminApi<any>('list_recycle_bin')
  recycleLoading.value = false
  if (res.code === 200 && res.data) recycleList.value = res.data.list || []
  else { recycleList.value = []; showToast(res.msg || '回收站加载失败') }
}
async function restoreItem(id: number) {
  const res = await adminApi('restore_feedback', { id })
  if (res.code === 200) {
    showToast('恢复成功', 'success')
    recycleList.value = recycleList.value.filter(r => r.id !== id)
    await loadList()
  } else { showToast(res.msg || '恢复失败') }
}

// ===== 新建事项 =====
const createVisible = ref(false)
const createType = ref<'problem' | 'suggestion' | ''>('')
const createPlatform = ref<'desktop' | 'mobile' | 'watch' | ''>('')
const createContent = ref('')
const createImages = ref<string[]>([])
const createReading = ref(0)
const createDragging = ref(false)
const createSaving = ref(false)
const createNotify = ref(false)
const fileInput = ref<HTMLInputElement | null>(null)
let createSession = 0

function openCreate() {
  createSession++
  createType.value = ''; createPlatform.value = ''
  createContent.value = ''
  createImages.value = []; createReading.value = 0; createDragging.value = false; createSaving.value = false
  createNotify.value = false
  createVisible.value = true
}
function closeCreate() {
  if (createSaving.value) return
  createSession++
  createReading.value = 0
  createVisible.value = false
}
function onFileChange(e: Event) {
  const input = e.target as HTMLInputElement
  if (input.files) handleFiles(Array.from(input.files))
  input.value = ''
}
function onDrop(e: DragEvent) {
  e.preventDefault(); createDragging.value = false
  const files = e.dataTransfer?.files
  if (files) handleFiles(Array.from(files))
}
function handleFiles(files: File[]) {
  const remaining = 6 - createImages.value.length - createReading.value
  if (remaining <= 0) return showToast('最多上传 6 个附件')
  const session = createSession
  for (const file of files.slice(0, remaining)) {
    const err = checkFeedbackFile(file)
    if (err) { showToast(err); continue }
    createReading.value++
    readFeedbackFile(file)
      .then((dataUrl) => {
        if (session !== createSession) return
        if (createImages.value.length >= 6) return
        createImages.value.push(dataUrl)
      })
      .catch(() => { if (session === createSession) showToast(`附件 ${file.name} 读取失败`) })
      .finally(() => { if (session === createSession) createReading.value = Math.max(0, createReading.value - 1) })
  }
}
async function submitCreate() {
  if (createSaving.value) return
  if (createReading.value > 0) return showToast('附件读取中，请稍候')
  if (!createType.value) return showToast('请选择事项类型')
  if (!createPlatform.value) return showToast('请选择平台版本')
  if (!createContent.value.trim()) return showToast('请填写内容')
  createSaving.value = true
  const res = await adminApi('create_feedback', {
    feedback_type: createType.value,
    platform: createPlatform.value,
    title: createType.value === 'suggestion' ? '功能建议' : '问题反馈',
    content: createContent.value.trim(),
    images: createImages.value,
    notify_external: createNotify.value ? 1 : 0,
  })
  createSaving.value = false
  if (res.code === 200) { showToast('创建成功', 'success'); closeCreate(); loadList() } else { showToast(res.msg || '创建失败') }
}

// ===== 统计 =====
const statsVisible = ref(false)
const statsLoading = ref(false)
const statsList = ref<any[]>([])
const statsGrand = ref(0)
async function openStats() {
  statsVisible.value = true
  statsLoading.value = true
  const res = await adminApi<any>('feedback_admin_stats')
  statsLoading.value = false
  if (res.code === 200 && res.data) {
    statsList.value = res.data.list || []
    statsGrand.value = Number(res.data.grand_total ?? 0)
  } else { statsList.value = []; statsGrand.value = 0 }
}

// ===== 图片查看器 =====
const viewerVisible = ref(false)
const viewerList = ref<string[]>([])
const viewerIndex = ref(0)
function openViewer(imgs: string[], i: number) { viewerList.value = imgs; viewerIndex.value = i; viewerVisible.value = true }
function viewerPrev() { viewerIndex.value = (viewerIndex.value - 1 + viewerList.value.length) % viewerList.value.length }
function viewerNext() { viewerIndex.value = (viewerIndex.value + 1) % viewerList.value.length }

// ===== 留言详情弹窗 =====
const contentDetailVisible = ref(false)
const contentDetailItem = ref<any>(null)
function openContentDetail(f: any) { contentDetailItem.value = f; contentDetailVisible.value = true }
function closeContentDetail() { contentDetailVisible.value = false; contentDetailItem.value = null }

onMounted(() => { loadLimit(); loadList(); alertPollTimer = setInterval(pollFeedbackAlerts, 8000) })
onUnmounted(() => { if (alertPollTimer) { clearInterval(alertPollTimer); alertPollTimer = null } })
</script>

<style scoped>
.mobile-page-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 10px;
}
.mobile-head-info {
  flex: 1 1 180px;
  min-width: 0;
}
.mobile-head-title {
  font-size: 18px;
  font-weight: 850;
  color: var(--text);
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.pending-badge {
  font-size: 11px;
  font-weight: 850;
  padding: 2px 9px;
  border-radius: 999px;
  background: rgba(236, 65, 65, 0.10);
  color: #EC4141;
}
.mobile-head-desc { margin-top: 4px; font-size: 12px; color: var(--text-muted); line-height: 1.5; }
.mobile-head-actions { display: flex; flex-wrap: wrap; gap: 8px; flex: 0 0 auto; }

.limit-panel { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-width: 0; }
.limit-info { display: flex; align-items: center; gap: 12px; min-width: 0; flex: 1; }
.limit-icon {
  width: 40px; height: 40px; flex-shrink: 0;
  border-radius: 12px;
  display: flex; align-items: center; justify-content: center;
  background: rgba(236, 65, 65, 0.08); color: #EC4141;
}
.limit-text h3 { margin: 0; font-size: 14px; font-weight: 850; }
.limit-text p { margin: 3px 0 0; font-size: 12px; color: var(--text-muted); line-height: 1.5; }
.limit-actions { display: flex; gap: 8px; align-items: center; flex: 1; min-width: 0; }
.fb-search-input { flex: 1 1 0; width: 0; min-width: 0; }
.fb-search-send {
  flex-shrink: 0;
  height: 34px;
  padding: 0 14px;
  border: none;
  border-radius: 8px;
  background: linear-gradient(135deg, #f43f5e 0%, #e11d48 100%);
  color: #fff;
  font-size: 13px;
  font-weight: 700;
  cursor: pointer;
  white-space: nowrap;
  box-shadow: 0 3px 10px rgba(225, 29, 72, 0.22);
  transition: all 0.2s;
}
.fb-search-send:hover { opacity: 0.92; }
.fb-search-send:active { transform: scale(0.96); }
.mfb-limit-body { padding: 4px 20px 14px; }
.mfb-limit-desc {
  font-size: 12px;
  color: var(--text-muted);
  line-height: 1.6;
  margin: 0 0 12px 0;
}

.stats-row {
  display: grid;
  grid-template-columns: repeat(5, minmax(0, 1fr));
  gap: 8px;
}
.stat-chip {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 3px;
  min-width: 0;
  padding: 10px 4px;
  border: 1px solid var(--border);
  border-radius: 16px;
  background: var(--card);
  cursor: pointer;
  transition: border-color 0.16s, transform 0.16s, box-shadow 0.16s;
}
.stat-chip:active { transform: scale(0.95); }
.stat-chip.active { border-color: #EC4141; box-shadow: 0 0 0 3px rgba(236, 65, 65, 0.10); }
.stat-icon {
  width: 28px; height: 28px;
  border-radius: 9px;
  display: flex; align-items: center; justify-content: center;
}
.stat-icon-total { background: var(--track); color: var(--text-light); }
.stat-icon-pending { background: rgba(245, 158, 11, 0.12); color: #f59e0b; }
.stat-icon-processing { background: rgba(59, 130, 246, 0.12); color: #3b82f6; }
.stat-icon-resolved { background: rgba(34, 197, 94, 0.12); color: #16a34a; }
.stat-icon-rejected { background: rgba(236, 65, 65, 0.10); color: #EC4141; }
.stat-num { font-size: 16px; font-weight: 850; line-height: 1; }
.stat-label { font-size: 10px; color: var(--text-muted); }

.toolbar { display: flex; flex-direction: column; gap: 8px; min-width: 0; }
.toolbar-group { display: flex; flex-wrap: wrap; gap: 6px; justify-content: center; min-width: 0; }
.tool-btn {
  flex: 0 0 auto;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  white-space: nowrap;
  border: 1px solid var(--border);
  border-radius: 999px;
  padding: 6px 11px;
  background: var(--control-bg);
  color: var(--text-light);
  font-size: 12px;
  font-weight: 800;
  transition: background 0.16s, color 0.16s, border-color 0.16s;
}
.tool-btn.active { border-color: #EC4141; background: #EC4141; color: #fff; }
.toolbar-right { display: flex; align-items: center; justify-content: space-between; gap: 8px; position: relative; }
.sort-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 7px 12px;
  height: 38px;
  border: 1px solid var(--border);
  border-radius: 12px;
  background: var(--control-bg);
  color: var(--text-light);
  cursor: pointer;
  font-size: 12px;
  font-weight: 700;
  white-space: nowrap;
  flex-shrink: 0;
  transition: transform 0.16s var(--motion), color 0.16s, background 0.16s, border-color 0.16s;
}
.sort-btn:active {
  transform: scale(0.94);
  color: var(--accent);
  background: var(--accent-soft);
  border-color: var(--accent);
}
.sort-btn svg { flex-shrink: 0; }
.batch-slot {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  min-width: 0;
  position: relative;
}
.batch-abs {
  position: absolute;
  right: 0;
  top: 50%;
  transform: translateY(-50%);
  display: flex;
  align-items: center;
}
.batch-bar {
  position: absolute;
  right: 0;
  top: 50%;
  transform: translateY(-50%);
  display: flex;
  align-items: center;
  gap: 6px;
  justify-content: flex-end;
  white-space: nowrap;
  z-index: 5;
}
.batch-bar .mobile-btn {
  flex: 0 0 auto;
  padding: 5px 10px;
  font-size: 12px;
  border-radius: 999px;
  height: 30px;
  line-height: 1;
}
.batch-slide-enter-active,
.batch-slide-leave-active {
  transition: opacity 0.2s cubic-bezier(0.16, 1, 0.3, 1);
}
.batch-slide-enter-from {
  opacity: 0;
}
.batch-slide-leave-to {
  opacity: 0;
}
.batch-select-all { display: flex; align-items: center; gap: 4px; font-size: 12px; color: var(--text-light); flex-shrink: 0; padding: 0 4px; }
.batch-count { font-size: 11px; color: var(--text-muted); flex-shrink: 0; }

.mfb-item { position: relative; padding: 14px; }
.mfb-item.batch-selected { border-color: #EC4141; }
.card-checkbox {
  position: absolute;
  top: 12px;
  right: 12px;
  z-index: 3;
  width: 24px;
  height: 24px;
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  border-radius: 7px;
  background: var(--card-solid, var(--card));
  border: 1px solid var(--border);
  box-shadow: var(--shadow-soft);
}
.card-checkbox input { width: 16px; height: 16px; accent-color: #EC4141; cursor: pointer; }
.mfb-head { display: flex; align-items: flex-start; justify-content: space-between; flex-wrap: wrap; gap: 6px 8px; min-width: 0; }
.mfb-user { display: flex; align-items: center; gap: 8px; flex: 1 1 180px; min-width: 0; max-width: 100%; }
.user-avatar {
  width: 34px; height: 34px; flex-shrink: 0;
  border-radius: 11px;
  display: flex; align-items: center; justify-content: center;
}
.user-avatar.avatar-img { object-fit: cover; cursor: zoom-in; }
.avatar-problem { background: rgba(236, 65, 65, 0.10); color: #EC4141; }
.avatar-suggestion { background: rgba(79, 70, 229, 0.10); color: #4f46e5; }
.avatar-appeal { background: rgba(245, 158, 11, 0.12); color: #f59e0b; }
.user-info { display: flex; flex-direction: column; min-width: 0; }
.user-name { max-width: 100%; font-size: 13px; font-weight: 850; color: var(--text); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.user-id { font-size: 11px; color: var(--text-muted); }
.user-name-row { display: flex; align-items: center; flex-wrap: wrap; gap: 4px 6px; min-width: 0; }
.platform-badge {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  padding: 1px 8px;
  border-radius: 20px;
  font-size: 10px;
  font-weight: 600;
  line-height: 1.6;
}
.platform-desktop { background: rgba(59, 130, 246, 0.12); color: #3b82f6; }
.platform-mobile { background: rgba(139, 92, 246, 0.12); color: #8b5cf6; }
.platform-watch { background: rgba(20, 184, 166, 0.12); color: #14b8a6; }
.version-badge { background: rgba(107, 114, 128, 0.14); color: #6b7280; }
/* 系统标签（安卓/鸿蒙/苹果/Win/Linux/Mac），与桌面版同款配色 */
.system-android { background: rgba(34, 197, 94, 0.12); color: #16a34a; }
.system-harmony { background: rgba(0, 102, 255, 0.1); color: #0a6cd4; }
.system-ios { background: rgba(100, 116, 139, 0.14); color: #475569; }
.system-windows { background: rgba(0, 120, 212, 0.1); color: #0078d4; }
.system-mac { background: rgba(120, 120, 120, 0.14); color: #555555; }
.system-linux { background: rgba(234, 136, 0, 0.12); color: #b96b00; }
.mfb-head-right { display: flex; align-items: center; flex-wrap: wrap; gap: 5px; margin-left: auto; flex: 0 0 auto; }
.type-badge {
  font-size: 10px; font-weight: 850;
  padding: 2px 7px; border-radius: 999px;
  white-space: nowrap;
}
.type-problem { background: rgba(236, 65, 65, 0.12); color: #dc2626; }
.type-suggestion { background: rgba(79, 70, 229, 0.12); color: #4f46e5; }
.type-appeal { background: rgba(245, 158, 11, 0.14); color: #d97706; }

/* ===== 内测申请类型样式 ===== */
.avatar-beta { background: rgba(16, 185, 129, 0.14); color: #059669; }
.type-beta { background: rgba(16, 185, 129, 0.14); color: #059669; }
.beta-device-info {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 8px 10px;
  border-radius: 8px;
  background: rgba(16, 185, 129, 0.1);
  border: 1px solid rgba(16, 185, 129, 0.25);
  color: #059669;
  font-size: 12px;
  line-height: 1.5;
  margin-bottom: 8px;
}
.beta-device-info code {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 11px;
  word-break: break-all;
}
.beta-device-info.beta-device-missing {
  background: rgba(245, 158, 11, 0.1);
  border-color: rgba(245, 158, 11, 0.3);
  color: #d97706;
}
.status-badge {
  display: inline-flex; align-items: center; gap: 3px;
  font-size: 10px; font-weight: 850;
  padding: 2px 7px; border-radius: 999px;
  white-space: nowrap;
}
.badge-pending { background: rgba(245, 158, 11, 0.12); color: #f59e0b; }
.badge-processing { background: rgba(59, 130, 246, 0.10); color: #3b82f6; }
.badge-resolved { background: rgba(34, 197, 94, 0.12); color: #16a34a; }
.badge-rejected { background: rgba(236, 65, 65, 0.10); color: #EC4141; }

.mfb-main { display: flex; gap: 10px; align-items: flex-start; margin-top: 10px; }
.mfb-left { flex: 1; min-width: 0; }
.mfb-content {
  margin: 0;
  font-size: 11px; color: var(--text-muted);
  line-height: 1.6; word-break: break-word;
  display: -webkit-box; -webkit-line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden;
}
.mfb-content-main {
  font-size: 14px;
  font-weight: 850;
  color: var(--text);
  margin: 0 0 6px 0;
}
.detail-more { margin-top: 6px; display: flex; flex-wrap: wrap; gap: 4px 10px; }
.log-summary { display: flex; gap: 6px; flex-wrap: wrap; }
.log-chip {
  font-size: 10px; font-weight: 800;
  padding: 2px 8px; border-radius: 999px;
  background: var(--control-bg); color: var(--text-light);
  border: 1px solid var(--border);
}
.assignee-row { display: flex; align-items: center; gap: 4px; font-size: 11px; color: var(--text-muted); }
.collab-badge {
  font-size: 10px; font-weight: 800;
  padding: 1px 7px; border-radius: 999px;
  background: rgba(59, 130, 246, 0.10); color: #3b82f6;
  border: 1px solid rgba(59, 130, 246, 0.25);
}
.collab-progress {
  display: flex; align-items: center; gap: 4px;
  font-size: 11px; font-weight: 800;
  color: #3b82f6; margin-top: 2px;
}
.progress-text {
  padding: 1px 8px; border-radius: 999px;
  background: rgba(59, 130, 246, 0.08);
  border: 1px solid rgba(59, 130, 246, 0.25);
}
.resolve-note { display: flex; align-items: flex-start; gap: 4px; font-size: 11px; color: #16a34a; width: 100%; }
.reject-note { color: #ef4444; }
.resolve-text { display: flex; flex-direction: column; gap: 1px; min-width: 0; }
.resolve-label { font-weight: 800; }
.resolve-text span { word-break: break-word; }

.img-stack {
  position: relative;
  width: 76px; height: 76px;
  flex-shrink: 0;
  cursor: zoom-in;
}
.stack-thumb {
  position: absolute; width: 76px; height: 76px;
  object-fit: cover; border-radius: 12px;
  border: 1px solid var(--border);
  background: var(--control-bg);
}
.stack-count {
  position: absolute; top: 5px; right: 5px;
  min-width: 20px; height: 20px; padding: 0 5px;
  border-radius: 999px;
  background: rgba(15, 23, 42, 0.6); color: #fff;
  font-size: 11px; font-weight: 850;
  display: flex; align-items: center; justify-content: center;
  z-index: 20;
}

.mfb-foot { margin-top: 10px; padding-top: 10px; border-top: 1px dashed var(--border); }
.foot-meta { font-size: 11px; color: var(--text-muted); line-height: 1.6; }
.foot-actions { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 6px; margin-top: 8px; }
.act-btn {
  border: 1px solid var(--border);
  border-radius: 999px;
  padding: 5px 11px;
  background: var(--control-bg);
  color: var(--text-light);
  font-size: 11px; font-weight: 800;
  display: inline-flex; align-items: center; gap: 4px;
}
.act-btn:active { transform: scale(0.95); }
.act-claim { color: #3b82f6; border-color: rgba(59, 130, 246, 0.3); }
.act-collab { color: #2563eb; border-color: rgba(37, 99, 235, 0.35); background: rgba(37, 99, 235, 0.08); }
.act-transfer { color: #8b5cf6; border-color: rgba(139, 92, 246, 0.35); background: rgba(139, 92, 246, 0.08); }
.act-abandon { color: #d97706; border-color: rgba(217, 119, 6, 0.3); }
.act-resolve { color: #16a34a; border-color: rgba(34, 197, 94, 0.3); }
.act-reject { color: #EC4141; border-color: rgba(236, 65, 65, 0.3); }

.resolve-target-info {
  display: flex; flex-direction: column; gap: 2px;
  margin: 10px 20px 0; padding: 8px 12px;
  border-radius: 12px; background: var(--control-bg);
  font-size: 12px;
}
.resolve-target-info strong { color: var(--text); }
.resolve-target-info span { color: var(--text-muted); font-size: 11px; }
.log-tabs { display: flex; gap: 6px; padding: 12px 20px 0; }
.log-tab {
  border: 1px solid var(--border); border-radius: 999px;
  padding: 5px 12px; background: var(--control-bg);
  color: var(--text-light); font-size: 12px; font-weight: 800;
}
.log-tab.active { border-color: #EC4141; background: #EC4141; color: #fff; }
.log-tab:disabled { opacity: 0.4; }
.log-body { padding: 10px 20px 14px; overflow-y: auto; }
.log-content {
  margin: 0; padding: 12px; border-radius: 12px;
  background: var(--control-bg); color: var(--text-light);
  font-size: 11px; line-height: 1.6; white-space: pre;
  max-height: 50vh; overflow: auto;
}
.recycle-body { padding: 10px 20px 14px; overflow-y: auto; display: flex; flex-direction: column; gap: 10px; }
.recycle-tip {
  padding: 10px 12px; border-radius: 12px;
  background: rgba(245, 158, 11, 0.08); color: #d97706;
  font-size: 12px; line-height: 1.5;
}
.recycle-list { display: flex; flex-direction: column; gap: 8px; }
.recycle-item {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  padding: 10px 12px; border: 1px solid var(--border); border-radius: 12px;
}
.recycle-item-main { min-width: 0; }
.recycle-item-title { font-size: 13px; font-weight: 850; color: var(--text); word-break: break-word; }
.recycle-item-meta { display: flex; flex-wrap: wrap; gap: 4px 10px; font-size: 11px; color: var(--text-muted); margin-top: 4px; align-items: center; }
.recycle-remaining { color: #d97706; }
.recycle-remaining.urgent { color: #EC4141; font-weight: 800; }
.type-badge.small { font-size: 9px; padding: 1px 6px; }

.mfb-create-body { padding: 10px 20px 12px; overflow-y: auto; display: flex; flex-direction: column; gap: 10px; }
.mfb-create-body .mobile-dialog-input {
  width: 100%;
  margin: 0;
  box-sizing: border-box;
}
.mfb-type-row { display: flex; gap: 8px; align-items: center; }
.mfb-type-label {
  flex-shrink: 0;
  font-size: 12px;
  font-weight: 700;
  color: var(--text-muted);
}
.mfb-type-label em { color: #EC4141; font-style: normal; margin-left: 1px; }
.mfb-create-gap { height: 4px; }
.mfb-create-notify {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 10px;
  padding: 9px 12px;
  border: 1px solid var(--border);
  border-radius: 10px;
  font-size: 14px;
  cursor: pointer;
}
.mfb-create-notify input { width: 16px; height: 16px; accent-color: #EC4141; cursor: pointer; }
.mfb-type-btn {
  flex: 1;
  border: 1px solid var(--border);
  border-radius: 999px;
  padding: 8px 0;
  background: var(--control-bg);
  color: var(--text-light);
  font-size: 12px; font-weight: 800;
}
.mfb-type-btn.active { border-color: #EC4141; background: #EC4141; color: #fff; }
.mfb-dropzone {
  display: flex; align-items: center; justify-content: center;
  padding: 16px; border: 1.5px dashed var(--border);
  border-radius: 14px; text-align: center; cursor: pointer;
  transition: border-color 0.2s, background 0.2s;
}
.mfb-dropzone.dragging, .mfb-dropzone.has { border-color: #EC4141; background: rgba(236, 65, 65, 0.05); }
.mfb-dropzone-text { display: flex; flex-direction: column; gap: 2px; }
.mfb-dropzone-text strong { font-size: 13px; color: var(--text); }
.mfb-dropzone-text span { font-size: 11px; color: var(--text-muted); }
.mfb-preview { display: flex; flex-wrap: wrap; gap: 8px; }
.mfb-preview-item { position: relative; }
.mfb-preview-img { width: 72px; height: 72px; object-fit: cover; border-radius: 10px; border: 1px solid var(--border); }
.mfb-preview-remove {
  position: absolute; top: -6px; right: -6px;
  width: 20px; height: 20px; border: none; border-radius: 50%;
  background: #dc2626; color: #fff; font-size: 14px; line-height: 1;
  display: flex; align-items: center; justify-content: center; cursor: pointer;
}

.mfb-resolve-images {
  display: flex; flex-direction: column; gap: 8px;
  margin: 0 20px 14px;
}
.mfb-resolve-opt { font-size: 12px; font-weight: 700; color: var(--text-muted); }
.mfb-resolve-dropzone { padding: 14px; }

.mfb-stats-body { padding: 10px 20px 12px; overflow-y: auto; display: flex; flex-direction: column; gap: 10px; }
.mfb-stats-total { display: flex; flex-direction: column; align-items: center; gap: 3px; padding: 14px; border-radius: 14px; background: var(--control-bg); }
.mfb-stats-total strong { font-size: 30px; line-height: 1; }
.mfb-stats-total span { font-size: 12px; color: var(--text-muted); }
.mfb-stats-list { display: flex; flex-direction: column; gap: 8px; }
.mfb-stats-row { display: flex; flex-direction: column; gap: 6px; padding: 10px 12px; border: 1px solid var(--border); border-radius: 12px; }
.mfb-stats-admin { display: flex; align-items: center; gap: 8px; font-size: 13px; font-weight: 850; }
.mfb-dot { width: 10px; height: 10px; border-radius: 50%; }
.dot-unclaimed { background: #a1a1aa; }
.dot-0 { background: #3b82f6; }
.dot-1 { background: #16a34a; }
.dot-2 { background: #f59e0b; }
.dot-3 { background: #8b5cf6; }
.mfb-stats-nums { display: flex; flex-wrap: wrap; gap: 6px 12px; }
.mfb-stats-nums span { display: inline-flex; align-items: center; gap: 4px; font-size: 12px; color: var(--text-muted); }
.mfb-stats-nums b { font-size: 13px; }
.mfb-stats-nums i { width: 8px; height: 8px; border-radius: 50%; display: inline-block; }
.dot-pending { background: #f59e0b; }
.dot-processing { background: #3b82f6; }
.dot-resolved { background: #16a34a; }
.dot-rejected { background: #dc2626; }
.c-processing { color: #3b82f6; }
.c-resolved { color: #16a34a; }
.c-rejected { color: #dc2626; }
.c-pending { color: #f59e0b; }

.mfb-viewer { z-index: 11800; background: rgba(0, 0, 0, 0.9) !important; padding: 0; }
.mfb-viewer-img { max-width: 92vw; max-height: 88vh; object-fit: contain; border-radius: 8px; }
.mfb-viewer-close {
  position: absolute; top: 18px; right: 18px;
  width: 40px; height: 40px; border: none; border-radius: 50%;
  background: rgba(255, 255, 255, 0.15); color: #fff;
  font-size: 22px; line-height: 1;
  display: flex; align-items: center; justify-content: center; cursor: pointer;
}
.mfb-viewer-nav {
  position: absolute; top: 50%; transform: translateY(-50%);
  width: 42px; height: 42px; border: none; border-radius: 50%;
  background: rgba(255, 255, 255, 0.15); color: #fff;
  font-size: 26px; line-height: 1;
  display: flex; align-items: center; justify-content: center; cursor: pointer;
}
.mfb-viewer-nav.prev { left: 14px; }
.mfb-viewer-nav.next { right: 14px; }
.mfb-viewer-counter {
  position: absolute; bottom: 20px; left: 50%; transform: translateX(-50%);
  padding: 5px 14px; border-radius: 999px;
  background: rgba(255, 255, 255, 0.16); color: #fff; font-size: 13px; font-weight: 800;
}

.fb-content-click { cursor: pointer; }
.fb-content-click:hover { opacity: 0.85; }
.device-info-row { display: inline-flex; align-items: flex-start; gap: 4px; max-width: 100%; font-size: 11px; color: var(--text-muted); }
.device-info-text { min-width: 0; word-break: break-word; }
.resolve-imgs {
  position: relative; display: inline-flex; margin-top: 2px;
  cursor: zoom-in;
}
.resolve-thumb {
  width: 76px; height: 76px; object-fit: cover;
  border-radius: 10px; border: 1px solid var(--border);
  background: var(--control-bg);
}
.resolve-count-badge {
  position: absolute; top: 5px; right: 5px;
  min-width: 20px; height: 20px; padding: 0 5px;
  border-radius: 999px;
  background: rgba(15, 23, 42, 0.6); color: #fff;
  font-size: 11px; font-weight: 850;
  display: flex; align-items: center; justify-content: center;
  z-index: 20;
}
.mfb-detail-dialog { overflow: hidden; }
.mfb-detail-body {
  padding: 10px 20px 14px; overflow-y: auto;
  display: flex; flex-direction: column; gap: 8px;
}
.mfb-detail-user { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; }
.mfb-detail-name {
  font-size: 14px; font-weight: 850; color: var(--text);
  margin-right: 2px;
}
.mfb-detail-time { font-size: 10px; color: var(--text-light); margin-left: auto; }
.mfb-detail-content {
  margin: 0; font-size: 13px; line-height: 1.7;
  color: var(--text); word-break: break-word; white-space: pre-wrap;
}
.mfb-detail-imgs { display: flex; flex-wrap: wrap; gap: 8px; }
.mfb-detail-img {
  width: 84px; height: 84px; object-fit: cover;
  border-radius: 10px; border: 1px solid var(--border);
  cursor: zoom-in; background: var(--control-bg);
}

/* 窄视口兜底（正常移动端已用 480px 固定设计视口，不会触发这里） */
@media (max-width: 440px) {
  .mobile-page-head {
    flex-direction: column;
    align-items: stretch;
  }
  .toolbar-group {
    justify-content: flex-start;
  }
  .mobile-head-actions {
    width: 100%;
  }
  .mobile-head-actions .mobile-btn {
    flex: 1 1 0;
    padding: 8px 6px;
  }
  .limit-panel {
    padding: 10px;
  }
  .limit-actions {
    gap: 6px;
  }
  .fb-search-input {
    padding: 9px 10px;
    font-size: 13px;
  }
  .fb-search-send {
    height: 34px;
    padding: 0 11px;
    font-size: 12px;
  }
  .limit-actions .mobile-btn {
    padding: 7px 9px;
    font-size: 11px;
  }
  .stats-row {
    gap: 6px;
  }
  .stat-chip {
    padding: 9px 2px;
    border-radius: 14px;
  }
  .stat-icon {
    width: 26px;
    height: 26px;
    border-radius: 8px;
  }
  .stat-icon svg {
    width: 14px;
    height: 14px;
  }
  .stat-num {
    font-size: 15px;
  }
  .stat-label {
    font-size: 9px;
  }
  .toolbar-group {
    gap: 5px;
  }
  .tool-btn {
    padding: 6px 9px;
    font-size: 11px;
  }
  .mfb-item {
    padding: 12px;
  }
  .mfb-head-right {
    gap: 4px;
  }
  .img-stack,
  .stack-thumb {
    width: 66px;
    height: 66px;
  }
}
@media (max-width: 360px) {
  .stat-num {
    font-size: 14px;
  }
  .stat-chip {
    gap: 2px;
  }
  .mfb-main {
    gap: 8px;
  }
}
</style>