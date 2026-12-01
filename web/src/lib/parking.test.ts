import { describe, expect, it } from 'vitest'
import type { ChargeSummary, DriveSummary, Place } from '@/api/types'
import { deriveStays, isHidden, localDay, parkingHeatmap, parkingSpots, prefersAppleMaps, stayDuration, stayHoursIn, walkingLinks } from './parking'

const place = (g: [number, string] | null, address: string, latitude: number, longitude: number): Place => ({
  address, geofence_id: g?.[0] ?? null, geofence_name: g?.[1] ?? null, latitude, longitude,
})
const HOME = place([1, 'Home'], 'Civic Center, San Francisco', 37.7793, -122.4193)
const WORK = place(null, 'Ferry Building, San Francisco', 37.7955, -122.3937)

function drive(id: number, start: string, end: string | null, to: Place, soc0: number, soc1: number, temp: number): DriveSummary {
  return {
    id, car_id: 1, start_date: start, end_date: end, duration_min: null, start: place(null, '', 0, 0), end: to, distance_km: 10, speed_max: null,
    power_max: null, power_min: null, start_battery_level: soc0, end_battery_level: soc1, start_range_km: null, end_range_km: null,
    energy_kwh: null, efficiency_wh_km: null, outside_temp_avg: temp, inside_temp_avg: null, ascent: null, descent: null,
  }
}
const charge = (start: string, soc0: number, soc1: number, kwh: number) =>
  ({ id: 1, car_id: 1, start_date: start, end_date: null, start_battery_level: soc0, end_battery_level: soc1, energy_added_kwh: kwh }) as ChargeSummary

// Same fixture as backend/src/parking/stays.rs
const drives = [
  drive(1, '2026-11-20T08:00:00Z', '2026-11-20T08:20:00Z', WORK, 80, 77, 10),
  drive(2, '2026-11-20T17:00:00Z', '2026-11-20T17:20:00Z', HOME, 76, 73, 14),
  drive(3, '2026-11-20T17:22:00Z', '2026-11-20T17:30:00Z', HOME, 73, 72, 14),
  drive(4, '2026-11-21T08:00:00Z', '2026-11-21T08:20:00Z', WORK, 90, 87, 8),
]
const charges = [charge('2026-11-20T22:00:00Z', 72, 91, 14.25)]
const NOW = Date.parse('2026-11-21T12:20:00Z')

describe('parking stays', () => {
  it('derives stays between drives', () => {
    const s = deriveStays(drives, charges, NOW)
    expect(s).toHaveLength(3)
    expect(s[0]).toMatchObject({ hours: 8.67, drive_id: 1, next_drive_id: 2, soc_lost: 1, charged: false, outside_temp: 12 })
    expect(s[1]).toMatchObject({ drive_id: 3, charged: true, charged_kwh: 14.25, soc_lost: 1 })
    expect(s[2]).toMatchObject({ end: null, hours: 4, soc_lost: null })
    expect(stayHoursIn(s[1], Date.parse('2026-11-21T00:00:00Z'), Infinity, NOW)).toBe(8)
  })

  it('heat map, spots and hidden geofences', () => {
    const s = deriveStays(drives, charges, NOW)
    const all = s.map((x) => [x, x.hours] as [typeof x, number])
    const h = parkingHeatmap(all, 9, 0)
    expect(h.cells).toHaveLength(2)
    expect(h.max_hours).toBe(14.5)
    expect(h.total_hours).toBeCloseTo(27.17)
    const sp = parkingSpots(all)
    expect(sp.map((x) => x.label)).toEqual(['Home', 'Ferry Building, San Francisco'])
    expect(sp[1].soc_lost_per_day).toBe(2.77)
    expect(isHidden(s[1], [{ id: 1, latitude: 0, longitude: 0, radius: 1 }])).toBe(true)
    expect(isHidden(s[0], [{ id: 9, latitude: 37.7955, longitude: -122.3937, radius: 100 }])).toBe(true)
    expect(isHidden(s[0], [{ id: 1, latitude: 0, longitude: 0, radius: 1 }])).toBe(false)
  })
})

describe('parking helpers', () => {
  it('walking links only point at the maps apps, with the car position', () => {
    const l = walkingLinks(37.7793, -122.4193)
    expect(l.apple).toBe('https://maps.apple.com/?daddr=37.779300,-122.419300&dirflg=w')
    expect(l.google).toBe('https://www.google.com/maps/dir/?api=1&destination=37.779300,-122.419300&travelmode=walking')
    expect(prefersAppleMaps('Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)')).toBe(true)
    expect(prefersAppleMaps('Mozilla/5.0 (Linux; Android 15)')).toBe(false)
  })
  it('local day bounds and durations', () => {
    const d = localDay('2026-11-14')!
    expect(Date.parse(d.to) - Date.parse(d.from)).toBeGreaterThanOrEqual(23 * 3_600_000)
    expect(localDay('14/11/2026')).toBeNull()
    expect(stayDuration(0.5)).toBe('30 min')
    expect(stayDuration(3.34)).toBe('3 h 20 min')
    expect(stayDuration(110.67)).toBe('4 d 15 h')
    expect(stayDuration(null)).toBe('—')
  })
})
