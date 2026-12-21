import { describe, it, expect, beforeEach, vi } from 'vitest'
import {
  sendCode,
  emailRegister,
  emailLogin,
  emailResetPassword,
  emailGetProfile,
  getEmailToken,
  setEmailToken,
  clearEmailToken,
  sha256Hex,
  solvePow,
  sha256Bytes,
} from '../email'

const mockFetch = vi.fn()
vi.stubGlobal('fetch', mockFetch)

const localStorageMock = (() => {
  let store: Record<string, string> = {}
  return {
    getItem: (key: string) => store[key] ?? null,
    setItem: (key: string, val: string) => { store[key] = val },
    removeItem: (key: string) => { delete store[key] },
    clear: () => { store = {} },
  }
})()
vi.stubGlobal('localStorage', localStorageMock)

// 每个受保护接口先取 PoW 挑战（difficulty=0 时 nonce 恒为 0），再发业务请求
function mockPowThen(response: any) {
  mockFetch.mockResolvedValueOnce({
    json: async () => ({ code: 200, msg: 'ok', data: { challenge_id: 'cid', salt: 'salt', difficulty: 0 } }),
  })
  mockFetch.mockResolvedValueOnce({ json: async () => response })
}

beforeEach(() => {
  mockFetch.mockReset()
  localStorageMock.clear()
})

describe('邮箱 API 客户端', () => {
  describe('PoW 工具', () => {
    it('sha256Hex 应符合标准测试向量', () => {
      expect(sha256Hex('abc')).toBe('ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad')
      expect(sha256Hex('')).toBe('e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855')
    })

    it('solvePow 结果应满足前 difficulty 位为 0', () => {
      const nonce = solvePow('abc', 8)
      expect(nonce).not.toBe('')
      const digest = sha256Bytes(new TextEncoder().encode('abc' + nonce))
      expect(digest[0]).toBe(0)
    })
  })

  describe('token 管理', () => {
    it('setEmailToken / getEmailToken 应正确存取', () => {
      expect(getEmailToken()).toBeNull()
      setEmailToken('my-token-123')
      expect(getEmailToken()).toBe('my-token-123')
    })

    it('clearEmailToken 应清除 token 和 user', () => {
      setEmailToken('tok')
      clearEmailToken()
      expect(getEmailToken()).toBeNull()
    })
  })

  describe('sendCode', () => {
    it('应先取 PoW 挑战，再向 /api?action=email_send_code 发送 POST 请求', async () => {
      mockPowThen({ code: 200, msg: '验证码已发送', data: null })

      const res = await sendCode('user@test.com', { captchaId: 'cap1', captchaAnswer: '7' })

      expect(mockFetch).toHaveBeenNthCalledWith(1, '/api?action=get_pow_challenge', expect.objectContaining({ method: 'POST' }))
      expect(mockFetch).toHaveBeenNthCalledWith(
        2,
        '/api?action=email_send_code',
        expect.objectContaining({
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            email: 'user@test.com',
            captcha_id: 'cap1',
            captcha_answer: '7',
            pow: { challenge_id: 'cid', nonce: '0' },
          }),
        }),
      )
      expect(res.code).toBe(200)
      expect(res.msg).toBe('验证码已发送')
    })

    it('兼容字符串验证码 token 入参', async () => {
      mockPowThen({ code: 200, msg: 'ok', data: null })
      await sendCode('user@test.com', 'turnstile-token')
      const body = JSON.parse(mockFetch.mock.calls[1][1].body)
      expect(body.captcha_token).toBe('turnstile-token')
      expect(body.turnstile_token).toBe('turnstile-token')
    })

    it('网络错误应返回 code=500', async () => {
      mockFetch.mockRejectedValueOnce(new Error('network'))

      const res = await sendCode('user@test.com')

      expect(res.code).toBe(500)
      expect(res.msg).toContain('网络错误')
    })

    it('PoW 挑战获取失败时不应发业务请求', async () => {
      mockFetch.mockResolvedValueOnce({ json: async () => ({ code: 429, msg: '请求过于频繁', data: null }) })

      const res = await sendCode('user@test.com')

      expect(res.code).toBe(429)
      expect(mockFetch).toHaveBeenCalledTimes(1)
    })
  })

  describe('emailRegister', () => {
    it('应发送正确的注册参数', async () => {
      mockPowThen({ code: 200, msg: '注册成功', data: null })

      const res = await emailRegister('a@b.com', '123456', 'pass123', 'pass123', 'Nick')

      expect(JSON.parse(mockFetch.mock.calls[1][1].body)).toEqual({
        email: 'a@b.com',
        code: '123456',
        password: 'pass123',
        password2: 'pass123',
        nickname: 'Nick',
        pow: { challenge_id: 'cid', nonce: '0' },
      })
      expect(res.code).toBe(200)
    })

    it('注册失败应透传错误码和消息', async () => {
      mockPowThen({ code: 400, msg: '该邮箱已注册', data: null })

      const res = await emailRegister('a@b.com', '123456', 'pass123', 'pass123', '')

      expect(res.code).toBe(400)
      expect(res.msg).toBe('该邮箱已注册')
    })
  })

  describe('emailLogin', () => {
    it('登录成功应返回 token 和 user', async () => {
      const mockData = {
        code: 200,
        msg: '登录成功',
        data: {
          token: 'jwt-token-abc',
          user: { id: 1, email: 'user@test.com', nickname: 'User' },
        },
      }
      mockPowThen(mockData)

      const res = await emailLogin('user@test.com', 'password')

      expect(res.code).toBe(200)
      expect(res.data?.token).toBe('jwt-token-abc')
      expect(res.data?.user.id).toBe(1)
    })

    it('密码错误应返回 400', async () => {
      mockPowThen({ code: 400, msg: '邮箱或密码不正确', data: null })

      const res = await emailLogin('user@test.com', 'wrongpass')

      expect(res.code).toBe(400)
    })
  })

  describe('emailResetPassword', () => {
    it('应发送重置密码参数', async () => {
      mockPowThen({ code: 200, msg: '密码已重置成功', data: null })

      const res = await emailResetPassword('a@b.com', '123456', 'newpass', 'newpass')

      const body = JSON.parse(mockFetch.mock.calls[1][1].body)
      expect(body.email).toBe('a@b.com')
      expect(body.code).toBe('123456')
      expect(body.password).toBe('newpass')
      expect(body.password2).toBe('newpass')
      expect(body.pow).toEqual({ challenge_id: 'cid', nonce: '0' })
      expect(res.code).toBe(200)
    })
  })

  describe('响应异常处理', () => {
    it('非 JSON 响应返回明确的 HTTP 错误提示', async () => {
      mockFetch.mockResolvedValueOnce({
        status: 502,
        json: async () => {
          throw new SyntaxError('Unexpected token')
        },
      })
      const { getCaptchaConfig } = await import('../email')
      const res = await getCaptchaConfig()
      expect(res.code).toBe(502)
      expect(res.msg).toContain('HTTP 502')
    })

    it('413 响应提示请求内容过大', async () => {
      mockFetch.mockResolvedValueOnce({
        status: 413,
        json: async () => {
          throw new SyntaxError('Unexpected token')
        },
      })
      const { getCaptchaConfig } = await import('../email')
      const res = await getCaptchaConfig()
      expect(res.code).toBe(413)
      expect(res.msg).toContain('请求内容过大')
    })
  })

  describe('emailGetProfile', () => {
    it('应携带 token 请求用户信息', async () => {
      setEmailToken('profile-token')
      mockFetch.mockResolvedValueOnce({
        json: async () => ({
          code: 200,
          msg: '',
          data: {
            id: 1,
            email: 'user@test.com',
            nickname: 'User',
            status: 1,
            created_at: '2026-01-01 00:00:00',
            last_login: '2026-08-07 12:00:00',
            logs: [],
          },
        }),
      })

      const res = await emailGetProfile()

      const body = JSON.parse(mockFetch.mock.calls[0][1].body)
      expect(body.token).toBe('profile-token')
      expect(res.code).toBe(200)
      expect(res.data?.email).toBe('user@test.com')
    })

    it('token 过期应返回 401', async () => {
      setEmailToken('expired-token')
      mockFetch.mockResolvedValueOnce({
        json: async () => ({ code: 401, msg: '未登录或登录已过期', data: null }),
      })

      const res = await emailGetProfile()

      expect(res.code).toBe(401)
    })
  })
})
