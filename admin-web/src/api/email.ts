const PUBLIC_API = '/api'

export interface EmailApiResponse<T = any> {
  code: number
  msg: string
  data: T | null
}

export interface EmailUser {
  id: number
  email: string
  nickname: string
}

export interface EmailProfile {
  id: number
  email: string
  nickname: string
  status: number
  created_at: string
  last_login: string
  logs: Array<{ action: string; detail: string; created_at: string }>
}

export interface PowChallenge {
  challenge_id: string
  salt: string
  difficulty: number
  algorithm?: string
  expire_seconds?: number
}

export interface BuiltinCaptcha {
  captcha_id: string
  question: string
  expire_seconds?: number
}

/** 邮箱流程安全参数：供应商验证码 token 或内置数学验证码（二选一，以服务端配置为准） */
export interface EmailSecurityInput {
  captchaToken?: string
  captchaId?: string
  captchaAnswer?: string
}

export function getEmailToken(): string | null {
  return localStorage.getItem('email_token')
}

export function setEmailToken(token: string): void {
  localStorage.setItem('email_token', token)
}

export function clearEmailToken(): void {
  localStorage.removeItem('email_token')
  localStorage.removeItem('email_user')
}

export function setEmailUser(user: EmailUser): void {
  localStorage.setItem('email_user', JSON.stringify(user))
}

async function emailApi<T = any>(action: string, data: Record<string, any> = {}): Promise<EmailApiResponse<T>> {
  const url = `${PUBLIC_API}?action=${encodeURIComponent(action)}`
  try {
    const res = await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(data),
    })
    let json: EmailApiResponse<T> | null = null
    try {
      json = await res.json()
    } catch {
      json = null
    }
    if (!json) {
      if (res.status === 413) {
        return { code: 413, msg: '请求内容过大，请稍后重试', data: null }
      }
      return {
        code: res.status || 500,
        msg: res.status ? `请求失败（HTTP ${res.status}）` : '网络错误，请检查服务是否启动',
        data: null,
      }
    }
    return json
  } catch {
    return { code: 500, msg: '网络错误，请检查服务是否启动', data: null }
  }
}

// ===================== PoW 工作量证明 =====================
// 服务端要求 sha256(salt ++ nonce) 前 difficulty 个二进制位为 0；用同步纯 JS 实现避免
// WebCrypto 逐次 await 的开销（16-20 bit 通常几十万次以内可完成）。

const SHA256_K = new Uint32Array([
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
])

function rotr(x: number, n: number): number {
  return (x >>> n) | (x << (32 - n))
}

export function sha256Bytes(msg: Uint8Array): Uint8Array {
  const h = new Uint32Array([
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
  ])
  const len = msg.length
  const padded = new Uint8Array(((len + 9 + 63) >> 6) << 6)
  padded.set(msg)
  padded[len] = 0x80
  const dv = new DataView(padded.buffer)
  const bitLen = len * 8
  dv.setUint32(padded.length - 8, Math.floor(bitLen / 0x100000000))
  dv.setUint32(padded.length - 4, bitLen >>> 0)
  const w = new Uint32Array(64)
  for (let off = 0; off < padded.length; off += 64) {
    for (let i = 0; i < 16; i++) w[i] = dv.getUint32(off + i * 4)
    for (let i = 16; i < 64; i++) {
      const s0 = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >>> 3)
      const s1 = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >>> 10)
      w[i] = (w[i - 16] + s0 + w[i - 7] + s1) >>> 0
    }
    let [a, b, c, d, e, f, g, hh] = h
    for (let i = 0; i < 64; i++) {
      const S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25)
      const ch = (e & f) ^ (~e & g)
      const t1 = (hh + S1 + ch + SHA256_K[i] + w[i]) >>> 0
      const S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)
      const maj = (a & b) ^ (a & c) ^ (b & c)
      const t2 = (S0 + maj) >>> 0
      hh = g
      g = f
      f = e
      e = (d + t1) >>> 0
      d = c
      c = b
      b = a
      a = (t1 + t2) >>> 0
    }
    h[0] = (h[0] + a) >>> 0
    h[1] = (h[1] + b) >>> 0
    h[2] = (h[2] + c) >>> 0
    h[3] = (h[3] + d) >>> 0
    h[4] = (h[4] + e) >>> 0
    h[5] = (h[5] + f) >>> 0
    h[6] = (h[6] + g) >>> 0
    h[7] = (h[7] + hh) >>> 0
  }
  const out = new Uint8Array(32)
  const outView = new DataView(out.buffer)
  for (let i = 0; i < 8; i++) outView.setUint32(i * 4, h[i])
  return out
}

export function sha256Hex(text: string): string {
  return Array.from(sha256Bytes(new TextEncoder().encode(text)))
    .map(b => b.toString(16).padStart(2, '0'))
    .join('')
}

function leadingZeroBits(bytes: Uint8Array): number {
  let bits = 0
  for (const b of bytes) {
    if (b === 0) bits += 8
    else {
      bits += Math.clz32(b) - 24
      break
    }
  }
  return bits
}

const POW_MAX_ITERATIONS = 12_000_000
const POW_CHUNK_SIZE = 20_000

function powMatches(saltBytes: Uint8Array, enc: TextEncoder, nonce: string, target: number): boolean {
  const nonceBytes = enc.encode(nonce)
  const buf = new Uint8Array(saltBytes.length + nonceBytes.length)
  buf.set(saltBytes)
  buf.set(nonceBytes, saltBytes.length)
  return leadingZeroBits(sha256Bytes(buf)) >= target
}

/** 求解 PoW（同步版，供纯函数测试与小难度场景使用）：返回满足条件的十进制 nonce，失败返回 '' */
export function solvePow(salt: string, difficulty: number, maxIterations = POW_MAX_ITERATIONS): string {
  const enc = new TextEncoder()
  const saltBytes = enc.encode(salt)
  const target = Math.max(0, Math.min(32, difficulty))
  for (let i = 0; i < maxIterations; i++) {
    const nonce = String(i)
    if (powMatches(saltBytes, enc, nonce, target)) return nonce
  }
  return ''
}

// 异步分片版：每 2 万次哈希让出一次事件循环，避免 16-20 bit 挑战阻塞页面交互
async function solvePowAsync(salt: string, difficulty: number, maxIterations = POW_MAX_ITERATIONS): Promise<string> {
  const enc = new TextEncoder()
  const saltBytes = enc.encode(salt)
  const target = Math.max(0, Math.min(32, difficulty))
  for (let start = 0; start < maxIterations; start += POW_CHUNK_SIZE) {
    const end = Math.min(maxIterations, start + POW_CHUNK_SIZE)
    for (let i = start; i < end; i++) {
      const nonce = String(i)
      if (powMatches(saltBytes, enc, nonce, target)) return nonce
    }
    await new Promise<void>((resolve) => setTimeout(resolve, 0))
  }
  return ''
}

export async function getPowChallenge(): Promise<EmailApiResponse<PowChallenge>> {
  return emailApi<PowChallenge>('get_pow_challenge', {})
}

export async function getBuiltinCaptcha(): Promise<EmailApiResponse<BuiltinCaptcha>> {
  return emailApi<BuiltinCaptcha>('get_captcha', { purpose: 'auth' })
}

export type PowBuild =
  | { ok: true; pow: { challenge_id: string; nonce: string } }
  | { ok: false; res: EmailApiResponse }

export async function buildPow(): Promise<PowBuild> {
  const ch = await getPowChallenge()
  if (ch.code !== 200 || !ch.data?.challenge_id || !ch.data.salt) {
    return { ok: false, res: ch.code === 200 ? { code: 500, msg: '人机验证挑战无效', data: null } : ch }
  }
  const nonce = await solvePowAsync(ch.data.salt, Number(ch.data.difficulty) || 0)
  if (!nonce) return { ok: false, res: { code: 500, msg: '人机验证计算失败，请重试', data: null } }
  return { ok: true, pow: { challenge_id: ch.data.challenge_id, nonce } }
}

function securityFields(input: EmailSecurityInput = {}): Record<string, any> {
  const fields: Record<string, any> = {}
  if (input.captchaToken) {
    fields.captcha_token = input.captchaToken
    fields.turnstile_token = input.captchaToken
  }
  if (input.captchaId && input.captchaAnswer) {
    fields.captcha_id = input.captchaId
    fields.captcha_answer = input.captchaAnswer
  }
  return fields
}

export async function sendCode(
  email: string,
  input: string | EmailSecurityInput = '',
): Promise<EmailApiResponse> {
  const security: EmailSecurityInput = typeof input === 'string' ? { captchaToken: input } : input
  const pow = await buildPow()
  if (!pow.ok) return pow.res
  return emailApi('email_send_code', { email, ...securityFields(security), pow: pow.pow })
}

export interface CaptchaConfig {
  enabled: boolean
  provider: 'turnstile' | 'hcaptcha' | 'off' | string
  site_key: string
}

export async function getCaptchaConfig(): Promise<EmailApiResponse<CaptchaConfig>> {
  return emailApi('email_get_captcha_config', {})
}

export async function emailRegister(
  email: string,
  code: string,
  password: string,
  password2: string,
  nickname: string,
  security: EmailSecurityInput = {},
): Promise<EmailApiResponse> {
  const pow = await buildPow()
  if (!pow.ok) return pow.res
  return emailApi('email_register', { email, code, password, password2, nickname, ...securityFields(security), pow: pow.pow })
}

export async function emailLogin(
  email: string,
  password: string,
  security: EmailSecurityInput = {},
): Promise<EmailApiResponse<{ token: string; user: EmailUser }>> {
  const pow = await buildPow()
  if (!pow.ok) return pow.res
  return emailApi('email_login', { email, password, ...securityFields(security), pow: pow.pow })
}

export async function emailResetPassword(
  email: string,
  code: string,
  password: string,
  password2: string,
  security: EmailSecurityInput = {},
): Promise<EmailApiResponse> {
  const pow = await buildPow()
  if (!pow.ok) return pow.res
  return emailApi('email_reset_password', { email, code, password, password2, ...securityFields(security), pow: pow.pow })
}

export async function emailGetProfile(): Promise<EmailApiResponse<EmailProfile>> {
  const token = getEmailToken()
  return emailApi('email_get_profile', { token })
}

export function emailToast(msg: string, type: 'success' | 'error' = 'error'): void {
  const t = document.createElement('div')
  t.className = `toast ${type}`
  t.textContent = msg
  document.body.appendChild(t)
  setTimeout(() => {
    t.style.opacity = '0'
    setTimeout(() => t.remove(), 300)
  }, 3000)
}
