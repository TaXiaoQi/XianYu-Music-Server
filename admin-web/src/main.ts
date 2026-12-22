import { createApp } from 'vue'
import { createPinia } from 'pinia'
import App from './App.vue'
import router from './router'
import './styles/main.css'
import { useThemeStore } from '@/stores/theme'
import { initAdminIdleLogout } from '@/utils/adminIdleLogout'
import { syncAdminViewport } from '@/utils/mobileViewport'
import { initI18n } from './i18n'

initI18n()
// 首屏解析前先按路由切换 viewport，避免先按 device-width 渲染再跳动
syncAdminViewport(window.location.pathname)

const app = createApp(App)
const pinia = createPinia()
app.use(pinia)
useThemeStore(pinia).init()
app.use(router)
initAdminIdleLogout(router)
app.mount('#app')
