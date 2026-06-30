const TOKEN_KEY = "admin_token"

export function getToken(): string | null {
  return localStorage.getItem(TOKEN_KEY)
}

export function setToken(token: string) {
  localStorage.setItem(TOKEN_KEY, token)
}

export function clearToken() {
  localStorage.removeItem(TOKEN_KEY)
}

export interface AdminUser {
  id: string
  name: string | null
  phone: string | null
  password: string | null
  orders_total: number
  orders_cancelled: number
  orders_committed: number
  created_at: string
  updated_at: string
}

export interface RoutePoint {
  geopoint: [number, number]
  fullname?: string
  short_text?: string
}

export interface AdminOrder {
  id: string
  user_id: string
  user_name: string | null
  user_phone: string | null
  order_ref: string | null
  status: string
  class: string | null
  payment_type: string | null
  offer: string | null
  route: RoutePoint[]
  created_at: string
  updated_at: string
}

class ApiError extends Error {
  status: number
  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

async function request<T>(path: string, options: RequestInit = {}): Promise<T> {
  const token = getToken()
  const headers: Record<string, string> = {
    "Content-Type": "application/json",
    ...(options.headers as Record<string, string>),
  }
  if (token) headers.Authorization = `Bearer ${token}`

  const res = await fetch(path, { ...options, headers })

  if (res.status === 204) return undefined as T

  const text = await res.text()
  const data = text ? JSON.parse(text) : null

  if (!res.ok) {
    throw new ApiError(res.status, data?.error || res.statusText)
  }
  return data as T
}

export async function adminLogin(username: string, password: string): Promise<string> {
  const data = await request<{ token: string }>("/api/admin/login", {
    method: "POST",
    body: JSON.stringify({ username, password }),
  })
  setToken(data.token)
  return data.token
}

export function fetchUsers(): Promise<AdminUser[]> {
  return request<AdminUser[]>("/api/admin/users")
}

export function deleteUser(id: string): Promise<void> {
  return request<void>(`/api/admin/users/${id}`, { method: "DELETE" })
}

export function fetchOrders(): Promise<AdminOrder[]> {
  return request<AdminOrder[]>("/api/admin/orders")
}

export interface Integration {
  id: string
  name: string
  logo_url: string | null
  provider_code: string | null
  enabled: boolean
  created_at: string
  updated_at: string
}

export function fetchIntegrations(): Promise<Integration[]> {
  return request<Integration[]>("/api/admin/integrations")
}

export function createIntegration(input: {
  name: string
  logo_url?: string | null
  provider_code?: string | null
}): Promise<Integration> {
  return request<Integration>("/api/admin/integrations", {
    method: "POST",
    body: JSON.stringify(input),
  })
}

export function updateIntegration(
  id: string,
  patch: {
    name?: string
    logo_url?: string | null
    provider_code?: string | null
    enabled?: boolean
  }
): Promise<Integration> {
  return request<Integration>(`/api/admin/integrations/${id}`, {
    method: "PATCH",
    body: JSON.stringify(patch),
  })
}

export function deleteIntegration(id: string): Promise<void> {
  return request<void>(`/api/admin/integrations/${id}`, { method: "DELETE" })
}

export interface IntegrationHealth {
  integration_id: string
  provider_code: string | null
  /** ok | token_expired | no_adapter | disabled | error */
  status: string
  detail: string | null
}

export function fetchIntegrationsHealth(): Promise<IntegrationHealth[]> {
  return request<IntegrationHealth[]>("/api/admin/health")
}

export { ApiError }
