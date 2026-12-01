import { describe, expect, it } from 'vitest'
import type { EnergyBreakdown } from '@/api/types'
import {
  DEFAULT_INSIGHT_SETTINGS, batteryFromPoints, breakdownSegments, co2Label, computeSavings, groupTrips, median, monthRange, shiftMonth, splitPath,
  tripTitle, validateInsightSetting, watts, yearRange,
} from './insights'

const iso = (h: number) => new Date(Date.UTC(2026, 9, 1) + h * 3_600_000).toISOString()
const drive = (id: number, startH: number, endH: number, km: number) => ({ id, start_date: iso(startH), end_date: iso(endH), distance_km: km })

describe('groupTrips', () => {
  const s = { trip_gap_hours: 4, trip_min_km: 150 }

  it('chains drives closer than the gap and requires > min km', () => {
    const ds = [drive(1, 0, 1, 90), drive(2, 3, 4, 80), drive(3, 20, 21, 10), drive(4, 30, 31, 149)]
    const g = groupTrips(ds, [], s)
    expect(g).toHaveLength(1)
    expect(g[0].driveIds).toEqual([1, 2])
    expect(g[0].distanceKm).toBe(170)
  })

  it('a DC charge makes a short chain a trip and belongs to it; AC alone does not', () => {
    const ds = [drive(1, 0, 1, 40), drive(2, 2, 3, 40), drive(5, 50, 51, 30), drive(6, 52, 53, 30)]
    const cs = [
      { id: 9, start_date: iso(1.2), end_date: iso(1.8), kind: 'dc' as const },
      { id: 10, start_date: iso(51.2), end_date: iso(51.8), kind: 'ac' as const },
    ]
    const g = groupTrips(ds, cs, s)
    expect(g).toHaveLength(1)
    expect(g[0]).toMatchObject({ driveIds: [1, 2], chargeIds: [9], dcStops: 1 })
  })

  it('gap boundary is exclusive and input order does not matter', () => {
    const ds = [drive(2, 5, 6, 100), drive(1, 0, 1, 100)]
    expect(groupTrips(ds, [], s)).toHaveLength(0) // exactly 4 h apart → two chains of 100 km
    expect(groupTrips(ds, [], { ...s, trip_gap_hours: 4.5 })[0].driveIds).toEqual([1, 2])
  })
})

describe('battery', () => {
  it('median', () => {
    expect(median([])).toBeNull()
    expect(median([3, 1, 2])).toBe(2)
    expect(median([4, 1, 2, 3])).toBe(2.5)
  })

  it('monthly medians, baseline from the first 3 months, health from the last 3', () => {
    const t = (m: number, d: number) => Date.UTC(2026, m, d)
    const pts: [number, number][] = [
      [t(0, 5), 75], [t(0, 20), 74], [t(1, 3), 75.5], [t(2, 9), 74.8],
      [t(5, 1), 73], [t(6, 1), 72.5], [t(7, 1), 72], [t(7, 15), 73],
    ]
    const b = batteryFromPoints(pts, 1 / 0.15)
    expect(b.months).toHaveLength(6)
    expect(b.months[0]).toMatchObject({ capacity_kwh: 74.5, samples: 2, range_at_100_km: 496.7 })
    expect(b.baseline_capacity_kwh).toBe(75.5)
    expect(b.current_capacity_kwh).toBe(72.75)
    expect(b.health_pct).toBe(96.4)
    expect(b.degradation_pct).toBe(3.6)
  })

  it('empty input', () => {
    expect(batteryFromPoints([], 6)).toMatchObject({ months: [], baseline_capacity_kwh: null, health_pct: null })
  })
})

describe('breakdown', () => {
  const b: EnergyBreakdown = {
    car_id: 1, from: null, to: null, charged_kwh: 110, added_kwh: 100, charging_loss_kwh: 10, driving_kwh: 80, idle_kwh: 15,
    idle_awake_kwh: 5, idle_asleep_kwh: 10, other_kwh: -2,
  }
  it('drops non-positive segments and shares add to 1', () => {
    const segs = breakdownSegments(b)
    expect(segs.map((s) => s.key)).toEqual(['driving', 'charging_loss', 'idle_asleep', 'idle_awake'])
    expect(segs.reduce((a, s) => a + s.share, 0)).toBeCloseTo(1, 9)
    expect(segs[0].share).toBeCloseTo(80 / 105, 9)
  })
})

describe('savings', () => {
  it('petrol vs EV cost and CO₂', () => {
    const s = computeSavings({ distance_km: 10_000, ev_kwh: 1800, ev_cost: 400 }, DEFAULT_INSIGHT_SETTINGS)
    expect(s.petrol_litres).toBe(800)
    expect(s.petrol_cost).toBe(1440)
    expect(s.saved).toBe(1040)
    expect(s.ev_co2_kg).toBe(720)
    expect(s.petrol_co2_kg).toBe(1848)
    expect(s.co2_saved_kg).toBe(1128)
    expect(computeSavings({ distance_km: 1, ev_kwh: 1, ev_cost: null }, DEFAULT_INSIGHT_SETTINGS).saved).toBeNull()
  })
  it('co2Label switches to tonnes', () => {
    expect(co2Label(840)).toEqual({ value: 840, unit: 'kg' })
    expect(co2Label(1250)).toEqual({ value: 1.25, unit: 't' })
    expect(co2Label(null)).toBeNull()
  })
})

describe('periods and helpers', () => {
  it('month/year ranges are UTC and half-open', () => {
    expect(monthRange('2026-12')).toEqual({ from: '2026-12-01T00:00:00.000Z', to: '2027-01-01T00:00:00.000Z' })
    expect(monthRange('2026-13')).toBeNull()
    expect(shiftMonth('2026-01', -1)).toBe('2025-12')
    expect(yearRange(2026).to).toBe('2027-01-01T00:00:00.000Z')
  })
  it('settings validation', () => {
    expect(validateInsightSetting('trip_gap_hours', 4)).toBeNull()
    expect(validateInsightSetting('trip_gap_hours', 0.2)).toMatch(/0.5/)
    expect(validateInsightSetting('petrol_price_per_l', Number.NaN)).toBe('Enter a number')
  })
  it('splitPath breaks at time gaps', () => {
    const p = (t: number) => [37.7, -122.4, t] as const
    expect(splitPath([p(0), p(1000), p(400_000), p(401_000), p(900_000)]).map((s) => s.length)).toEqual([2, 2])
  })
  it('tripTitle and watts', () => {
    const pl = (n: string) => ({ address: null, geofence_id: null, geofence_name: n, latitude: null, longitude: null })
    expect(tripTitle({ start: pl('Home'), farthest: pl('Palo Alto') })).toBe('Home → Palo Alto')
    expect(tripTitle({ start: pl('Home'), farthest: pl('Home') })).toBe('Home')
    expect(watts(32.4)).toBe('32 W')
    expect(watts(1250)).toBe('1.3 kW')
  })
})
