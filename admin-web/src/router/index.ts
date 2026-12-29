import { createRouter, createWebHistory, type RouteRecordRaw } from 'vue-router'
import { getToken, getAdminUser } from '@/api/client'
import { isAdminSessionExpired, logoutByIdleTimeout, markAdminActivity } from '@/utils/adminIdleLogout'
import { isMobileBrowser, toMobilePath } from '@/utils/device'
import { syncAdminViewport } from '@/utils/mobileViewport'

const routes: RouteRecordRaw[] = [
  {
    path: '/login',
    name: 'Login',
    component: () => import('@/views/Login.vue'),
    meta: { public: true },
  },
  {
    path: '/email',
    redirect: '/email/login',
  },
  {
    path: '/email/login',
    name: 'EmailLogin',
    component: () => import('@/views/email/EmailLogin.vue'),
    meta: { public: true },
  },
  {
    path: '/email/register',
    name: 'EmailRegister',
    component: () => import('@/views/email/EmailRegister.vue'),
    meta: { public: true },
  },
  {
    path: '/email/forgot',
    name: 'EmailForgot',
    component: () => import('@/views/email/EmailForgot.vue'),
    meta: { public: true },
  },
  {
    path: '/email/home',
    name: 'EmailHome',
    component: () => import('@/views/email/EmailHome.vue'),
    meta: { public: true },
  },
  {
    path: '/m',
    component: () => import('@/layouts/MobileLayout.vue'),
    redirect: '/m/dashboard',
    meta: { mobile: true },
    children: [
      {
        path: 'dashboard',
        name: 'MobileDashboard',
        component: () => import('@/views/mobile/MobileDashboard.vue'),
        meta: { title: '移动端首页', mobile: true },
      },
      {
        path: 'users',
        name: 'MobileUsers',
        component: () => import('@/views/mobile/MobileUsers.vue'),
        meta: { title: '用户管理', mobile: true },
      },
      {
        path: 'version',
        name: 'MobileVersion',
        component: () => import('@/views/mobile/MobileVersion.vue'),
        meta: { title: '版本管理', mobile: true },
      },
      {
        path: 'feedback',
        name: 'MobileFeedback',
        component: () => import('@/views/mobile/MobileFeedback.vue'),
        meta: { title: '反馈与建议', mobile: true },
      },
      {
        path: 'more',
        name: 'MobileMore',
        component: () => import('@/views/mobile/MobileMore.vue'),
        meta: { title: '更多功能', mobile: true },
      },
      {
        path: 'announcements',
        name: 'MobileAnnouncements',
        component: () => import('@/views/mobile/MobileAnnouncements.vue'),
        meta: { title: '公告管理', mobile: true },
      },
      {
        path: 'fallback-modules',
        name: 'MobileFallbackModules',
        component: () => import('@/views/mobile/MobileFallbackModules.vue'),
        meta: { title: '兜底配置', mobile: true },
      },
      {
        path: 'about-config',
        name: 'MobileAboutConfig',
        component: () => import('@/views/mobile/MobileAboutConfig.vue'),
        meta: { title: '关于页配置', mobile: true },
      },
      {
        path: 'site-config',
        name: 'MobileSiteConfig',
        component: () => import('@/views/mobile/MobileSiteConfig.vue'),
        meta: { title: 'Logo 配置', mobile: true },
      },
      {
        path: 'wallpapers',
        name: 'MobileWallpapers',
        component: () => import('@/views/mobile/MobileWallpapers.vue'),
        meta: { title: '壁纸管理', mobile: true },
      },
      {
        path: 'themes',
        name: 'MobileThemes',
        component: () => import('@/views/mobile/MobileThemes.vue'),
        meta: { title: '主题中心', mobile: true },
      },
      {
        path: 'avatar-audit',
        name: 'MobileAvatarAudit',
        component: () => import('@/views/mobile/MobileAvatarAudit.vue'),
        meta: { title: '头像/改名审核', mobile: true },
      },
      {
        path: 'email-config',
        name: 'MobileEmailConfig',
        component: () => import('@/views/mobile/MobileEmailConfig.vue'),
        meta: { title: '邮箱机设置', mobile: true, sensitive: true },
      },
      {
        path: 'turnstile-config',
        name: 'MobileTurnstileConfig',
        component: () => import('@/views/mobile/MobileTurnstileConfig.vue'),
        meta: { title: '审核设置', mobile: true, sensitive: true },
      },
      {
        path: 'config-file',
        name: 'MobileConfigFile',
        component: () => import('@/views/mobile/MobileConfigFile.vue'),
        meta: { title: '配置文件', mobile: true, sensitive: true },
      },
      {
        path: 'user-agreement',
        name: 'MobileUserAgreement',
        component: () => import('@/views/mobile/MobileUserAgreement.vue'),
        meta: { title: '用户协议', mobile: true },
      },
      {
        path: 'deploy-doc',
        name: 'MobileDeployDoc',
        component: () => import('@/views/mobile/MobileDeployDoc.vue'),
        meta: { title: '部署文档', mobile: true },
      },
      {
        path: 'admin-account',
        name: 'MobileAdminAccount',
        component: () => import('@/views/mobile/MobileAdminAccount.vue'),
        meta: { title: '后台账号', mobile: true, sensitive: true },
      },
      {
        path: 'external-notification',
        name: 'MobileExternalNotification',
        component: () => import('@/views/mobile/MobileExternalNotification.vue'),
        meta: { title: '外部通知', mobile: true, sensitive: true },
      },
      {
        path: 'logs',
        name: 'MobileLogs',
        component: () => import('@/views/mobile/MobileLogs.vue'),
        meta: { title: '后台日志', mobile: true, sensitive: true },
      },
      {
        path: 'database',
        name: 'MobileDatabase',
        component: () => import('@/views/mobile/MobileDatabase.vue'),
        meta: { title: '数据库管理', mobile: true, sensitive: true },
      },
      // XYY-05：默认生产构建不打包 API 自测页及其接口定义表；排障时显式 VITE_ENABLE_API_TEST=true 构建
      ...(import.meta.env.VITE_ENABLE_API_TEST === 'true'
        ? [
            {
              path: 'api-test',
              name: 'MobileApiTest',
              component: () => import('@/views/mobile/MobileApiTest.vue'),
              meta: { title: '接口测试', mobile: true, sensitive: true },
            } as RouteRecordRaw,
          ]
        : []),
      {
        path: 'error-log',
        name: 'MobileErrorLog',
        component: () => import('@/views/mobile/MobileErrorLog.vue'),
        meta: { title: '报错日志', mobile: true, sensitive: true },
      },
      {
        path: 'email-log',
        name: 'MobileEmailLog',
        component: () => import('@/views/mobile/MobileEmailLog.vue'),
        meta: { title: '邮箱机日志', mobile: true, sensitive: true },
      },
      {
        path: 'app-login-log',
        name: 'MobileAppLoginLog',
        component: () => import('@/views/mobile/MobileAppLoginLog.vue'),
        meta: { title: '登录日志', mobile: true, sensitive: true },
      },
      {
        path: 'sign-reject-log',
        name: 'MobileSignRejectLog',
        component: () => import('@/views/mobile/MobileSignRejectLog.vue'),
        meta: { title: '签名拦截', mobile: true, sensitive: true },
      },
      {
        path: 'device-banned',
        name: 'MobileDeviceBanned',
        component: () => import('@/views/mobile/MobileDeviceBanned.vue'),
        meta: { title: '设备管理', mobile: true, sensitive: true },
      },
      {
        path: ':pathMatch(.*)*',
        name: 'MobileNotFound',
        component: () => import('@/views/mobile/MobileMore.vue'),
        meta: { title: '更多功能', mobile: true },
      },
    ],
  },
  {
    path: '/',
    component: () => import('@/layouts/AdminLayout.vue'),
    redirect: '/dashboard',
    children: [
      {
        path: 'dashboard',
        name: 'Dashboard',
        component: () => import('@/views/Dashboard.vue'),
        meta: { title: '仪表盘' },
      },
      {
        path: 'users',
        name: 'Users',
        component: () => import('@/views/Users.vue'),
        meta: { title: '用户管理' },
      },
      {
        path: 'device-banned',
        name: 'DeviceBanned',
        component: () => import('@/views/DeviceBanned.vue'),
        meta: { title: '设备管理', sensitive: true },
      },
      {
        path: 'error-log',
        name: 'ErrorLog',
        component: () => import('@/views/ErrorLog.vue'),
        meta: { title: '报错日志', sensitive: true },
      },
      {
        path: 'email-log',
        name: 'EmailLog',
        component: () => import('@/views/EmailLog.vue'),
        meta: { title: '邮箱机日志', sensitive: true },
      },
      {
        path: 'app-login-log',
        name: 'AppLoginLog',
        component: () => import('@/views/AppLoginLog.vue'),
        meta: { title: '登录日志', sensitive: true },
      },
      {
        path: 'sign-reject-log',
        name: 'SignRejectLog',
        component: () => import('@/views/SignRejectLog.vue'),
        meta: { title: '签名拦截', sensitive: true },
      },
      {
        path: 'version',
        name: 'Version',
        component: () => import('@/views/Version.vue'),
        meta: { title: '版本管理' },
      },
      {
        path: 'announcements',
        name: 'Announcements',
        component: () => import('@/views/Announcements.vue'),
        meta: { title: '公告管理' },
      },
      {
        path: 'about-config',
        name: 'AboutConfig',
        component: () => import('@/views/AboutConfig.vue'),
        meta: { title: '关于页配置' },
      },
      {
        path: 'site-config',
        name: 'SiteConfig',
        component: () => import('@/views/SiteConfig.vue'),
        meta: { title: 'Logo 配置' },
      },
      {
        path: 'wallpapers',
        name: 'Wallpapers',
        component: () => import('@/views/Wallpapers.vue'),
        meta: { title: '壁纸管理' },
      },
      {
        path: 'themes',
        name: 'Themes',
        component: () => import('@/views/Themes.vue'),
        meta: { title: '主题中心' },
      },
      {
        path: 'avatar-audit',
        name: 'AvatarAudit',
        component: () => import('@/views/AvatarAudit.vue'),
        meta: { title: '头像/改名审核' },
      },
      {
        path: 'email-config',
        name: 'EmailConfig',
        component: () => import('@/views/EmailConfig.vue'),
        meta: { title: '邮箱API配置', sensitive: true },
      },
      {
        path: 'turnstile-config',
        name: 'TurnstileConfig',
        component: () => import('@/views/TurnstileConfig.vue'),
        meta: { title: '审核设置', sensitive: true },
      },
      {
        path: 'config-file',
        name: 'ConfigFile',
        component: () => import('@/views/ConfigFile.vue'),
        meta: { title: '配置文件', sensitive: true },
      },
      {
        path: 'user-agreement',
        name: 'UserAgreement',
        component: () => import('@/views/UserAgreement.vue'),
        meta: { title: '用户协议' },
      },
      {
        path: 'deploy-doc',
        name: 'DeployDoc',
        component: () => import('@/views/DeployDoc.vue'),
        meta: { title: '部署文档' },
      },
      {
        path: 'feedback',
        name: 'Feedback',
        component: () => import('@/views/Feedback.vue'),
        meta: { title: '反馈与建议' },
      },
      {
        path: 'admin-account',
        name: 'AdminAccount',
        component: () => import('@/views/AdminAccount.vue'),
        meta: { title: '后台账号', sensitive: true },
      },
      {
        path: 'external-notification',
        name: 'ExternalNotification',
        component: () => import('@/views/ExternalNotification.vue'),
        meta: { title: '外部通知', sensitive: true },
      },
      {
        path: 'logs',
        name: 'Logs',
        component: () => import('@/views/Logs.vue'),
        meta: { title: '后台日志', sensitive: true },
      },
      {
        path: 'database',
        name: 'Database',
        component: () => import('@/views/Database.vue'),
        meta: { title: '数据库管理', sensitive: true },
      },
      ...(import.meta.env.VITE_ENABLE_API_TEST === 'true'
        ? [
            {
              path: 'api-test',
              name: 'ApiTest',
              component: () => import('@/views/ApiTest.vue'),
              meta: { title: '接口测试', sensitive: true },
            } as RouteRecordRaw,
          ]
        : []),
      {
        path: ':pathMatch(.*)*',
        name: 'NotFound',
        component: () => import('@/views/Placeholder.vue'),
        meta: { title: '页面' },
      },
    ],
  },
]

const router = createRouter({
  history: createWebHistory(),
  routes,
})

// 移动端用户主动点击「切换到电脑端后台」后，本次会话不再强制跳回移动路由
export const FORCE_DESKTOP_KEY = 'admin_force_desktop'

router.beforeEach((to, _from, next) => {
  const isPublic = to.meta.public === true
  const hasToken = !!getToken()
  const isMobile = isMobileBrowser()

  if (to.query.desktop === '1' && !to.path.startsWith('/m')) {
    sessionStorage.setItem(FORCE_DESKTOP_KEY, '1')
  }
  const forceDesktop = sessionStorage.getItem(FORCE_DESKTOP_KEY) === '1'

  if (!isPublic && !hasToken) {
    next('/login')
  } else if (!isPublic && hasToken && isAdminSessionExpired()) {
    logoutByIdleTimeout()
    next(false)
  } else if (isPublic && hasToken && to.path === '/login') {
    next(isMobile && !forceDesktop ? '/m/dashboard' : '/dashboard')
  } else if (!isPublic && hasToken && isMobile && !forceDesktop && !to.path.startsWith('/m')) {
    next(toMobilePath(to.path))
  } else if (
    !isPublic &&
    hasToken &&
    (to.name === 'ApiTest' ||
      to.name === 'MobileApiTest' ||
      to.name === 'Database' ||
      to.name === 'MobileDatabase') &&
    getAdminUser()?.role !== 'super_admin'
  ) {
    next(to.path.startsWith('/m') ? '/m/dashboard' : '/dashboard')
  } else {
    if (!isPublic && hasToken) {
      markAdminActivity()
    }
    next()
  }
})

router.afterEach((to) => {
  syncAdminViewport(to.path)
})

export default router
