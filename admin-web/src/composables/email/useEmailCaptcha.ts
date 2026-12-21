import { ref, computed, nextTick } from 'vue'
import { getCaptchaConfig, getBuiltinCaptcha } from '@/api/email'
import type { EmailSecurityInput } from '@/api/email'

const CAPTCHA_SCRIPT_URLS: Record<'turnstile' | 'hcaptcha', string> = {
  hcaptcha: 'https://js.hcaptcha.com/1/api.js?render=explicit',
  turnstile: 'https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit',
}

// 邮箱流程人机验证：后台启用了 Turnstile/hCaptcha 时渲染供应商组件，
// 未启用时使用服务端内置数学验证码（get_captcha，purpose=auth）。
export function useEmailCaptcha(toast: (msg: string) => void) {
  const mode = ref<'loading' | 'provider' | 'builtin'>('loading')
  const captchaEl = ref<HTMLElement | null>(null)
  const captchaProvider = ref('turnstile')
  const captchaSiteKey = ref('')
  const captchaToken = ref('')
  let captchaWidgetId: string | number | null = null

  const builtinId = ref('')
  const builtinQuestion = ref('')
  const builtinAnswer = ref('')

  const ready = computed(() => {
    if (mode.value === 'loading') return false
    if (mode.value === 'provider') return !!captchaToken.value
    return !!builtinId.value && !!builtinAnswer.value.trim()
  })

  // 提交/发码前的统一拦截提示（空串表示已就绪）
  const blockedReason = computed(() => {
    if (mode.value === 'loading') return '人机验证加载中，请稍候'
    if (!ready.value) return '请先完成人机验证'
    return ''
  })

  function captchaGlobal(): any {
    return captchaProvider.value === 'hcaptcha' ? (window as any).hcaptcha : (window as any).turnstile
  }

  function loadCaptchaScript(): Promise<void> {
    if (!captchaSiteKey.value || captchaGlobal()) return Promise.resolve()
    return new Promise((resolve, reject) => {
      const provider = captchaProvider.value === 'hcaptcha' ? 'hcaptcha' : 'turnstile'
      const existing = document.querySelector<HTMLScriptElement>(`script[data-captcha-provider="${provider}"]`)
      if (existing) {
        existing.addEventListener('load', () => resolve(), { once: true })
        existing.addEventListener('error', () => reject(new Error('captcha load failed')), { once: true })
        return
      }
      const script = document.createElement('script')
      script.src = CAPTCHA_SCRIPT_URLS[provider]
      script.async = true
      script.defer = true
      script.dataset.captchaProvider = provider
      script.onload = () => resolve()
      script.onerror = () => reject(new Error('captcha load failed'))
      document.head.appendChild(script)
    })
  }

  async function renderProvider() {
    if (!captchaSiteKey.value) return
    await nextTick()
    if (!captchaEl.value || captchaWidgetId != null) return
    try {
      await loadCaptchaScript()
      const captcha = captchaGlobal()
      captchaWidgetId = captcha.render(captchaEl.value, {
        sitekey: captchaSiteKey.value,
        callback: (token: string) => { captchaToken.value = token },
        'expired-callback': () => { captchaToken.value = '' },
        'error-callback': () => { captchaToken.value = '' },
      })
    } catch {
      toast('人机验证加载失败，请刷新页面重试')
    }
  }

  async function refreshBuiltin() {
    builtinAnswer.value = ''
    const res = await getBuiltinCaptcha()
    if (res.code === 200 && res.data) {
      builtinId.value = res.data.captcha_id
      builtinQuestion.value = res.data.question
    } else {
      builtinId.value = ''
      builtinQuestion.value = ''
      toast(res.msg || '人机验证加载失败，请刷新页面重试')
    }
  }

  async function init() {
    try {
      const res = await getCaptchaConfig()
      if (res.code === 200 && res.data?.enabled && res.data.site_key) {
        captchaProvider.value = res.data.provider || 'turnstile'
        captchaSiteKey.value = res.data.site_key
        mode.value = 'provider'
        await renderProvider()
        return
      }
    } catch {
    }
    mode.value = 'builtin'
    await refreshBuiltin()
  }

  function resetProvider() {
    const captcha = captchaGlobal()
    if (captchaWidgetId == null || !captcha) return
    captchaToken.value = ''
    captcha.reset(captchaWidgetId)
  }

  async function refresh() {
    if (mode.value === 'provider') resetProvider()
    else if (mode.value === 'builtin') await refreshBuiltin()
  }

  function guard(): EmailSecurityInput {
    if (mode.value === 'provider') return { captchaToken: captchaToken.value }
    return { captchaId: builtinId.value, captchaAnswer: builtinAnswer.value.trim() }
  }

  return { mode, captchaEl, builtinQuestion, builtinAnswer, ready, blockedReason, init, refresh, guard }
}
