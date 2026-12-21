const ADMIN_API = '/admin/api'

// 会改变待办数量的操作（审核/反馈处理）；成功后通知铃铛立即刷新未读数
const PENDING_CHANGED_ACTIONS = new Set([
  'approve_avatar',
  'reject_avatar',
  'approve_nickname',
  'reject_nickname',
  'change_wallpaper_status',
  'delete_wallpaper',
  'change_theme_status',
  'delete_theme',
  'update_feedback_status',
  'resolve_feedback',
  'collaborator_complete',
  'resolve_beta_application',
  'batch_delete_feedback',
])

export const PENDING_CHANGED_EVENT = 'admin:pending-changed'

export interface ApiResponse<T = any> {
  code: number
  msg: string
  data: T | null
}

export function getToken(): string | null {
  return localStorage.getItem('admin_token')
}

export function setToken(token: string): void {
  localStorage.setItem('admin_token', token)
}

export function clearToken(): void {
  localStorage.removeItem('admin_token')
  localStorage.removeItem('admin_user')
}

export function getAdminUser(): { id: number; username: string; role: string; avatar_url?: string } | null {
  const raw = localStorage.getItem('admin_user')
  if (!raw) return null
  try {
    return JSON.parse(raw)
  } catch {
    return null
  }
}

export function setAdminUser(user: { id: number; username: string; role: string; avatar_url?: string }): void {
  localStorage.setItem('admin_user', JSON.stringify(user))
}

export async function adminApi<T = any>(action: string, data: Record<string, any> = {}): Promise<ApiResponse<T>> {
  const token = getToken()
  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
  }
  if (token) {
    headers['Authorization'] = `Bearer ${token}`
  }

  const url = `${ADMIN_API}?action=${encodeURIComponent(action)}`
  try {
    const res = await fetch(url, {
      method: 'POST',
      headers,
      body: JSON.stringify(data),
    })
    let json: ApiResponse<T> | null = null
    try {
      json = await res.json()
    } catch {
      json = null
    }
    if (!json) {
      if (res.status === 413) {
        return { code: 413, msg: '上传内容过大，请减少附件数量或压缩后重试', data: null }
      }
      return {
        code: res.status || 500,
        msg: res.status ? `请求失败（HTTP ${res.status}）` : '网络错误，请检查服务是否启动',
        data: null,
      }
    }

    if (json.code === 401) {
      clearToken()
      if (window.location.pathname !== '/login') {
        window.location.href = '/login'
      }
    }

    if (json.code === 200 && PENDING_CHANGED_ACTIONS.has(action)) {
      window.dispatchEvent(new Event(PENDING_CHANGED_EVENT))
    }

    return json
  } catch (err) {
    return { code: 500, msg: '网络错误，请检查服务是否启动', data: null }
  }
}

export function showToast(msg: string, type: 'success' | 'error' = 'error'): void {
  const t = document.createElement('div')
  t.className = `toast ${type}`
  t.textContent = msg
  document.body.appendChild(t)
  setTimeout(() => {
    t.style.opacity = '0'
    setTimeout(() => t.remove(), 300)
  }, 3000)
}

// fetch 拿不到上传进度，大文件上传改用 XHR；返回 promise + abort 以支持后台取消
export interface UploadHandle {
  promise: Promise<ApiResponse>
  abort: () => void
}

export function adminApiUpload(
  action: string,
  data: Record<string, any>,
  onProgress?: (percent: number) => void,
): UploadHandle {
  const xhr = new XMLHttpRequest()
  const promise = new Promise<ApiResponse>((resolve) => {
    const token = getToken()
    xhr.open('POST', `${ADMIN_API}?action=${encodeURIComponent(action)}`)
    xhr.setRequestHeader('Content-Type', 'application/json')
    if (token) {
      xhr.setRequestHeader('Authorization', `Bearer ${token}`)
    }
    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable && onProgress) {
        onProgress(Math.round((e.loaded / e.total) * 100))
      }
    }
    xhr.onload = () => {
      let json: ApiResponse | null = null
      try {
        json = JSON.parse(xhr.responseText)
      } catch {
        json = null
      }
      if (!json) {
        if (xhr.status === 413) {
          resolve({ code: 413, msg: '上传内容过大，请减少附件数量或压缩后重试', data: null })
        } else {
          resolve({
            code: xhr.status || 500,
            msg: xhr.status ? `请求失败（HTTP ${xhr.status}）` : '网络错误，请检查服务是否启动',
            data: null,
          })
        }
        return
      }
      if (json.code === 401) {
        clearToken()
        if (window.location.pathname !== '/login') {
          window.location.href = '/login'
        }
      }
      resolve(json)
    }
    xhr.onerror = () => resolve({ code: 500, msg: '网络错误，请检查服务是否启动', data: null })
    xhr.onabort = () => resolve({ code: 499, msg: '上传已取消', data: null })
    xhr.send(JSON.stringify(data))
  })
  return { promise, abort: () => xhr.abort() }
}
