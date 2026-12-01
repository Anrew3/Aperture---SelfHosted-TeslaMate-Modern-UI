import type {
  AppSettings, Bucket, Car, CarSummary, ChargeDetail, ChargeStats, ChargeSummary, DriveDetail, DriveStats,
  DeparturePlan, DeparturePlanInput, DriveSummary, Geofence, GeofenceImpact, GeofenceInput, Health, Heatmap, HeatMetric, LiveState, MapConfig, Me,
  Page, RecalcResult, Settings,
} from './types'

export const API_BASE = '/api/v1'

export class ApiError extends Error {
  readonly status: number
  readonly code: string
  constructor(status: number, code: string, message: string) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.code = code
  }
}

const MUTATING = new Set(['POST', 'PUT', 'PATCH', 'DELETE'])

type Query = Record<string, string | number | boolean | null | undefined | (string | number)[]>

export function buildQuery(q?: Query): string {
  if (!q) return ''
  const p = new URLSearchParams()
  for (const [k, v] of Object.entries(q)) {
    if (v === undefined || v === null || v === '') continue
    if (Array.isArray(v)) {
      if (v.length) p.set(k, v.join(','))
    } else p.set(k, String(v))
  }
  const s = p.toString()
  return s ? `?${s}` : ''
}

export interface RequestOptions {
  method?: string
  body?: unknown
  query?: Query
  signal?: AbortSignal
}

/** Listeners notified on any 401 so the app can route to the login page. */
const unauthorizedListeners = new Set<() => void>()
export function onUnauthorized(fn: () => void): () => void {
  unauthorizedListeners.add(fn)
  return () => unauthorizedListeners.delete(fn)
}

export async function request<T>(path: string, opts: RequestOptions = {}, fetchImpl: typeof fetch = fetch): Promise<T> {
  const method = (opts.method ?? 'GET').toUpperCase()
  const headers: Record<string, string> = { Accept: 'application/json' }
  if (MUTATING.has(method)) headers['X-Aperture'] = '1'
  let body: string | undefined
  if (opts.body !== undefined) {
    headers['Content-Type'] = 'application/json'
    body = JSON.stringify(opts.body)
  }
  let res: Response
  try {
    res = await fetchImpl(`${API_BASE}${path}${buildQuery(opts.query)}`, {
      method,
      headers,
      body,
      credentials: 'same-origin',
      signal: opts.signal,
    })
  } catch (e) {
    if (e instanceof DOMException && e.name === 'AbortError') throw e
    throw new ApiError(0, 'network', e instanceof Error ? e.message : 'Network error')
  }
  if (!res.ok) {
    let code = `http_${res.status}`
    let message = res.statusText || `Request failed (${res.status})`
    try {
      const j = (await res.json()) as { error?: { code?: string; message?: string } }
      if (j?.error) {
        code = j.error.code ?? code
        message = j.error.message ?? message
      }
    } catch {
      /* non-JSON error body */
    }
    if (res.status === 401) unauthorizedListeners.forEach((fn) => fn())
    throw new ApiError(res.status, code, message)
  }
  if (res.status === 204) return undefined as T
  const text = await res.text()
  return (text ? JSON.parse(text) : undefined) as T
}

export interface RangeQuery {
  from?: string
  to?: string
}

export const api = {
  health: () => request<Health>('/health'),
  me: () => request<Me>('/auth/me'),
  login: (password: string) => request<Me>('/auth/login', { method: 'POST', body: { password } }),
  logout: () => request<void>('/auth/logout', { method: 'POST' }),
  settings: () => request<Settings>('/settings'),
  updateSettings: (s: Partial<AppSettings>) => request<Settings>('/settings', { method: 'PUT', body: s }),
  mapConfig: () => request<MapConfig>('/map/config'),
  cars: () => request<Car[]>('/cars'),
  carState: (id: number) => request<LiveState>(`/cars/${id}/state`),
  carSummary: (id: number) => request<CarSummary>(`/cars/${id}/summary`),
  departure: (id: number) => request<DeparturePlan>(`/cars/${id}/departure`),
  updateDeparture: (id: number, plan: DeparturePlanInput) =>
    request<DeparturePlan>(`/cars/${id}/departure`, { method: 'PUT', body: plan }),
  drives: (id: number, q: RangeQuery & { limit?: number; cursor?: string | null; geofence_id?: number | null }, signal?: AbortSignal) =>
    request<Page<DriveSummary>>(`/cars/${id}/drives`, { query: { ...q }, signal }),
  driveStats: (id: number, q: RangeQuery & { bucket?: Bucket }) =>
    request<DriveStats>(`/cars/${id}/drives/stats`, { query: { ...q } }),
  drive: (id: number) => request<DriveDetail>(`/drives/${id}`),
  charges: (
    id: number,
    q: RangeQuery & { limit?: number; cursor?: string | null; geofence_id?: number | null; kind?: 'ac' | 'dc' | null },
    signal?: AbortSignal,
  ) => request<Page<ChargeSummary>>(`/cars/${id}/charges`, { query: { ...q }, signal }),
  chargeStats: (id: number, q: RangeQuery & { bucket?: Bucket }) =>
    request<ChargeStats>(`/cars/${id}/charges/stats`, { query: { ...q } }),
  charge: (id: number) => request<ChargeDetail>(`/charges/${id}`),
  updateChargeCost: (id: number, cost: number | null) =>
    request<ChargeSummary>(`/charges/${id}`, { method: 'PATCH', body: { cost } }),
  geofences: () => request<Geofence[]>('/geofences'),
  createGeofence: (g: GeofenceInput) => request<Geofence>('/geofences', { method: 'POST', body: g }),
  updateGeofence: (id: number, g: GeofenceInput) => request<Geofence>(`/geofences/${id}`, { method: 'PUT', body: g }),
  deleteGeofence: (id: number) => request<void>(`/geofences/${id}`, { method: 'DELETE' }),
  geofenceImpact: (g: GeofenceInput & { id?: number }, signal?: AbortSignal) =>
    request<GeofenceImpact>('/geofences/impact', { method: 'POST', body: g, signal }),
  recalculateCosts: (id: number, body: { dry_run: boolean; only_empty: boolean }) =>
    request<RecalcResult>(`/geofences/${id}/recalculate-costs`, { method: 'POST', body }),
  heatmap: (
    id: number,
    q: RangeQuery & { drive_ids?: number[]; resolution: number; metric: HeatMetric },
    signal?: AbortSignal,
  ) => request<Heatmap>(`/cars/${id}/heatmap`, { query: { ...q }, signal }),
}
