// Exercises the range / parking MSW handlers through the real API client (msw/node intercepts fetch).
import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import { setupServer } from 'msw/node'
import { api } from '@/api/client'
import { makeRangeHandlers, parkingSettings } from './range'

const ORIGIN = 'http://aperture.test'
const server = setupServer(...makeRangeHandlers(`${ORIGIN}/api/v1`))
const realFetch = globalThis.fetch

beforeAll(() => {
  server.listen({ onUnhandledFrame: 'error' })
  const intercepted = globalThis.fetch
  globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) =>
    intercepted(typeof input === 'string' && input.startsWith('/') ? `${ORIGIN}${input}` : input, init)) as typeof fetch
})
afterAll(() => {
  globalThis.fetch = realFetch
  server.close()
})

describe('range mocks', () => {
  it('place search and a prediction with the contract shape', async () => {
    const top = await api.placeSearch(1, '')
    expect(top.length).toBeGreaterThan(0)
    expect(top[0].visits).toBeGreaterThan(0)
    const work = (await api.placeSearch(1, 'work'))[0]
    expect(work).toMatchObject({ kind: 'geofence', label: 'Work' })
    const p = await api.range(1, { geofence_id: work.id, start_soc: 80 })
    expect(p.route.source).toBe('past_drive')
    expect(p.arrival.p10).toBeLessThanOrEqual(p.arrival.p50)
    expect(p.arrival.p50).toBeLessThanOrEqual(p.arrival.p90)
    expect(p.verdict).toBe('yes')
    expect(p.headline).toMatch(/^Yes, with ~\d+% left$/)
    expect(p.return).toBeNull()
  })

  it('estimates unknown places and flags long trips', async () => {
    // Lake Tahoe-ish: never driven there in the demo data
    const p = await api.range(1, { lat: 39.0968, lon: -120.0324, start_soc: 40, round_trip: true })
    expect(p.route.source).toBe('estimate')
    expect(p.route.detour_factor).toBe(1.25)
    expect(p.return).not.toBeNull()
    expect(['charge_first', 'stop_needed']).toContain(p.verdict)
    expect(p.min_departure_soc).toBeGreaterThan(40)
    await expect(api.range(1, {})).rejects.toMatchObject({ status: 400 })
    await expect(api.range(1, { geofence_id: 999 })).rejects.toMatchObject({ status: 404 })
  })
})

describe('parking mocks', () => {
  it('stays, heat map, spots and the privacy setting', async () => {
    const { items } = await api.parkingStays(1, { limit: 20 })
    expect(items.length).toBeGreaterThan(5)
    for (let i = 1; i < items.length; i++) expect(Date.parse(items[i - 1].start)).toBeGreaterThan(Date.parse(items[i].start))
    const h = await api.parkingHeatmap(1, { resolution: 9 })
    expect(h.cells.length).toBeGreaterThan(1)
    expect(h.hidden_stays).toBe(0)
    const spots = await api.parkingSpots(1, {})
    expect(spots.items[0].label).toBe('Home')

    const s = await api.updateParkingSettings({ hidden_geofence_ids: [1] })
    expect(s.hidden_geofence_ids).toEqual([1])
    const hidden = await api.parkingHeatmap(1, { resolution: 9 })
    expect(hidden.hidden_stays).toBeGreaterThan(0)
    expect((await api.parkingSpots(1, {})).items.every((x) => x.label !== 'Home')).toBe(true)
    await expect(api.updateParkingSettings({ min_stay_minutes: 999 })).rejects.toMatchObject({ status: 400 })
    parkingSettings.hidden_geofence_ids = []
  })

  it('find my car', async () => {
    const c = await api.findMyCar(1)
    expect(c.car_id).toBe(1)
    expect(c.latitude).not.toBeNull()
    if (c.parked) expect(c.place).not.toBeNull()
  })
})
