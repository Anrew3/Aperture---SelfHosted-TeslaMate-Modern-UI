// Exercises the MSW handlers through the real API client (msw/node intercepts fetch).
import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import { setupServer } from 'msw/node'
import { api, ApiError } from '@/api/client'
import { insightSettings, makeInsightHandlers } from './insights'

const ORIGIN = 'http://aperture.test'
const server = setupServer(...makeInsightHandlers(`${ORIGIN}/api/v1`)) // the full set includes an SSE handler Node can't construct
const realFetch = globalThis.fetch

beforeAll(() => {
  server.listen({ onUnhandledFrame: 'error' })
  // The client uses same-origin relative URLs; give Node an origin.
  const intercepted = globalThis.fetch
  globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) =>
    intercepted(typeof input === 'string' && input.startsWith('/') ? `${ORIGIN}${input}` : input, init)) as typeof fetch
})
afterAll(() => {
  globalThis.fetch = realFetch
  server.close()
})

describe('insights mocks', () => {
  it('trips are newest first, qualify by the rules and expand into a detail', async () => {
    const { items } = await api.trips(1, {})
    expect(items.length).toBeGreaterThan(0)
    for (let i = 1; i < items.length; i++) expect(Date.parse(items[i - 1].start_date)).toBeGreaterThanOrEqual(Date.parse(items[i].start_date))
    for (const t of items) expect(t.dc_stops > 0 || t.distance_km > insightSettings.trip_min_km).toBe(true)
    const d = await api.trip(items[0].id)
    expect(d.legs.filter((l) => l.kind === 'drive')).toHaveLength(items[0].drives)
    expect(d.path.length).toBeGreaterThan(1)
    expect(d.path.length).toBeLessThanOrEqual(3000)
    await expect(api.trip(999_999)).rejects.toMatchObject({ status: 404 })
  })

  it('battery, energy, savings and recap have the contract shape', async () => {
    const b = await api.battery(1)
    expect(b.health_pct).toBeGreaterThan(90)
    expect(b.health_pct).toBeLessThanOrEqual(100)
    const e = await api.energyBreakdown(1, {})
    expect(e.charging_loss_kwh).toBeCloseTo(e.charged_kwh - e.added_kwh, 1)
    expect(e.idle_awake_kwh + e.idle_asleep_kwh).toBeCloseTo(e.idle_kwh, 1)
    const s = await api.savings(1, {})
    expect(s.saved).toBeCloseTo(s.petrol_cost - (s.ev_cost ?? 0), 1)
    const r = await api.recap(1, { year: new Date().getUTCFullYear() })
    expect(r.buckets).toHaveLength(12)
    await expect(api.recap(1, { month: '2026-13' })).rejects.toBeInstanceOf(ApiError)
  })

  it('validates insight settings', async () => {
    await expect(api.updateInsightSettings({ trip_gap_hours: 100 })).rejects.toMatchObject({ status: 400 })
    const s = await api.updateInsightSettings({ trip_gap_hours: 6 })
    expect(s.trip_gap_hours).toBe(6)
    await api.updateInsightSettings({ trip_gap_hours: 4 })
  })
})

describe('notifications mocks', () => {
  it('never return the URL or token, only host and last4', async () => {
    const before = await api.notifications()
    expect(before.target.configured).toBe(false)
    await expect(api.testNotifications()).rejects.toMatchObject({ code: 'notify_not_configured' })
    const url = 'http://ntfy/very-secret-topic-123'
    const after = await api.updateNotifications({ url, token: 'tk_xxxxxxxxxxxx' })
    const text = JSON.stringify(after)
    expect(text).not.toContain('very-secret-topic')
    expect(text).not.toContain('tk_xxxxxxxx')
    expect(after.target).toMatchObject({ configured: true, host: 'ntfy', source: 'settings' })
    expect(after.token.last4).toBe('xxxx')
    expect(after.enabled).toBe(true)
    expect((await api.testNotifications()).ok).toBe(true)
  })

  it('rejects bad URLs without echoing them', async () => {
    const err = await api.updateNotifications({ url: 'http://u:p@ntfy/leak-me' }).catch((e: ApiError) => e)
    expect(err).toBeInstanceOf(ApiError)
    expect((err as ApiError).status).toBe(400)
    expect((err as ApiError).message).not.toContain('leak-me')
  })

  it('blocks public internet targets with egress_blocked', async () => {
    const err = await api.updateNotifications({ url: 'https://ntfy.sh/leak-me' }).catch((e: ApiError) => e)
    expect(err).toMatchObject({ status: 400, code: 'egress_blocked' })
    expect((err as ApiError).message).not.toContain('leak-me')
    expect((await api.notifications()).target.host).toBe('ntfy')
  })
})
