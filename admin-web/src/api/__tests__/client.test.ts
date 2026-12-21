import { describe, it, expect, beforeEach, vi } from 'vitest'
import { adminApi } from '../client'

const mockFetch = vi.fn()
vi.stubGlobal('fetch', mockFetch)

beforeEach(() => {
  mockFetch.mockReset()
})

describe('adminApi 响应处理', () => {
  it('413 非 JSON 响应给出明确的上传过大提示', async () => {
    mockFetch.mockResolvedValueOnce({
      status: 413,
      json: async () => {
        throw new SyntaxError('Unexpected token')
      },
    })
    const res = await adminApi('create_feedback', { images: [] })
    expect(res.code).toBe(413)
    expect(res.msg).toContain('上传内容过大')
  })

  it('其他非 JSON 响应不误报为网络错误', async () => {
    mockFetch.mockResolvedValueOnce({
      status: 502,
      json: async () => {
        throw new SyntaxError('Unexpected token')
      },
    })
    const res = await adminApi('dashboard_stats')
    expect(res.code).toBe(502)
    expect(res.msg).toContain('HTTP 502')
  })

  it('正常 JSON 响应原样返回', async () => {
    mockFetch.mockResolvedValueOnce({
      status: 200,
      json: async () => ({ code: 200, msg: 'ok', data: { a: 1 } }),
    })
    const res = await adminApi('dashboard_stats')
    expect(res).toEqual({ code: 200, msg: 'ok', data: { a: 1 } })
  })
})
