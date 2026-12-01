// Parking history: helpers for the UI, plus a TypeScript mirror of
// backend/src/parking/stays.rs used by the MSW mocks / Pages demo.
import { latLngToCell } from 'h3-js'
import type { ChargeSummary, DriveSummary, ParkingCell, ParkingHeatmap, ParkingSpot, ParkingStay } from '@/api/types'
import { haversineKm } from './range'

const H = 3_600_000
const round = (v: number, d = 2) => Math.round(v * 10 ** d) / 10 ** d

/**
 * Walking directions: links the user's own device opens in an external maps app.
 * Aperture never contacts these hosts (the browser only navigates when the user taps).
 */
export function walkingLinks(lat: number, lon: number): { apple: string; google: string } {
  const ll = `${lat.toFixed(6)},${lon.toFixed(6)}`
  return {
    apple: `https://maps.apple.com/?daddr=${ll}&dirflg=w`,
    google: `https://www.google.com/maps/dir/?api=1&destination=${ll}&travelmode=walking`,
  }
}

/** Apple devices get Apple Maps first. */
export function prefersAppleMaps(ua: string = typeof navigator === 'undefined' ? '' : navigator.userAgent): boolean {
  return /iPhone|iPad|iPod|Macintosh/.test(ua)
}

/** Local calendar day [from, to) as ISO strings (for "where was I parked on <date>"). */
export function localDay(dateStr: string): { from: string; to: string } | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(dateStr)
  if (!m) return null
  const a = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]))
  const b = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]) + 1)
  return { from: a.toISOString(), to: b.toISOString() }
}

/** "3 h 20 min" / "2 d 4 h" for a stay length in hours. */
export function stayDuration(hours: number | null | undefined): string {
  if (hours == null || !Number.isFinite(hours)) return '—'
  const m = Math.max(0, Math.round(hours * 60))
  if (m < 60) return `${m} min`
  if (m < 48 * 60) {
    const h = Math.floor(m / 60)
    const r = m % 60
    return r ? `${h} h ${r} min` : `${h} h`
  }
  const d = Math.floor(m / 1440)
  const h = Math.round((m % 1440) / 60)
  return h ? `${d} d ${h} h` : `${d} d`
}

// ---------------------------------------------------------------- mirror of stays.rs
export function deriveStays(drives: DriveSummary[], charges: ChargeSummary[], now: number, minMinutes = 5): ParkingStay[] {
  const ds = [...drives].sort((a, b) => Date.parse(a.start_date) - Date.parse(b.start_date) || a.id - b.id)
  const cs = [...charges].sort((a, b) => Date.parse(a.start_date) - Date.parse(b.start_date))
  const out: ParkingStay[] = []
  ds.forEach((d, i) => {
    if (!d.end_date || d.end.latitude == null || d.end.longitude == null) return
    const next = ds[i + 1]
    const s = Date.parse(d.end_date)
    const e = next ? Date.parse(next.start_date) : now
    const hours = (e - s) / H
    if (hours * 60 < minMinutes) return
    const inside = cs.filter((c) => {
      const t = Date.parse(c.start_date)
      return t >= s && t < e
    })
    let added: number | null = 0
    for (const c of inside) added = added == null || c.end_battery_level == null || c.start_battery_level == null ? null : added + c.end_battery_level - c.start_battery_level
    const endSoc = next?.start_battery_level ?? null
    const lost = d.end_battery_level != null && endSoc != null && added != null ? round(d.end_battery_level - endSoc + added, 1) : null
    const temps = [d.outside_temp_avg, next?.outside_temp_avg].filter((t): t is number => t != null)
    out.push({
      start: d.end_date,
      end: next ? next.start_date : null,
      hours: round(hours),
      drive_id: d.id,
      next_drive_id: next?.id ?? null,
      place: d.end,
      latitude: d.end.latitude,
      longitude: d.end.longitude,
      start_soc: d.end_battery_level,
      end_soc: endSoc,
      soc_lost: lost,
      charged: inside.length > 0,
      charged_kwh: inside.length ? round(inside.reduce((a, c) => a + (c.energy_added_kwh ?? 0), 0)) : null,
      outside_temp: temps.length ? round(temps.reduce((a, b) => a + b, 0) / temps.length, 1) : null,
      awake_pct: null,
      sentry_likely: null,
    })
  })
  return out
}

export function stayHoursIn(s: ParkingStay, from: number, to: number, now: number): number {
  const a = Math.max(Date.parse(s.start), from)
  const b = Math.min(s.end ? Date.parse(s.end) : now, to)
  return Math.max(0, (b - a) / H)
}

export interface Fence {
  id: number
  latitude: number
  longitude: number
  radius: number
}
export const isHidden = (s: ParkingStay, fences: Fence[]) =>
  fences.some((f) => s.place.geofence_id === f.id || haversineKm(f.latitude, f.longitude, s.latitude, s.longitude) * 1000 <= f.radius)

export function parkingHeatmap(stays: [ParkingStay, number][], resolution: number, hidden: number): ParkingHeatmap {
  const cells = new Map<string, ParkingCell>()
  let bounds: [number, number, number, number] | null = null
  for (const [s, h] of stays) {
    const k = latLngToCell(s.latitude, s.longitude, resolution)
    const c = cells.get(k) ?? { h3: k, hours: 0, stays: 0 }
    c.hours += h
    c.stays++
    cells.set(k, c)
    bounds = bounds
      ? [Math.min(bounds[0], s.longitude), Math.min(bounds[1], s.latitude), Math.max(bounds[2], s.longitude), Math.max(bounds[3], s.latitude)]
      : [s.longitude, s.latitude, s.longitude, s.latitude]
  }
  const list = [...cells.values()].map((c) => ({ ...c, hours: round(c.hours) })).sort((a, b) => (a.h3 < b.h3 ? -1 : 1))
  return {
    resolution,
    cells: list,
    max_hours: list.reduce((m, c) => Math.max(m, c.hours), 0),
    total_hours: round(stays.reduce((a, x) => a + x[1], 0)),
    stays: stays.length,
    hidden_stays: hidden,
    bounds,
  }
}

export function parkingSpots(stays: [ParkingStay, number][], limit = 10): ParkingSpot[] {
  const acc = new Map<string, { label: string | null; g: number | null; addr: Map<string, number>; lat: number; lon: number; n: number; h: number; last: string; drain: number; drainH: number }>()
  for (const [s, h] of stays) {
    const key = s.place.geofence_id != null ? `g:${s.place.geofence_id}` : `h:${latLngToCell(s.latitude, s.longitude, 10)}`
    const a = acc.get(key) ?? { label: s.place.geofence_name, g: s.place.geofence_id, addr: new Map(), lat: 0, lon: 0, n: 0, h: 0, last: s.start, drain: 0, drainH: 0 }
    if (s.place.address) a.addr.set(s.place.address, (a.addr.get(s.place.address) ?? 0) + 1)
    a.lat += s.latitude
    a.lon += s.longitude
    a.n++
    a.h += h
    if (s.start > a.last) a.last = s.start
    if (s.soc_lost != null && !s.charged) {
      a.drain += s.soc_lost
      a.drainH += s.hours
    }
    acc.set(key, a)
  }
  return [...acc.entries()]
    .map(([key, a]) => ({
      key,
      label: a.label ?? [...a.addr.entries()].sort((x, y) => y[1] - x[1] || x[0].localeCompare(y[0]))[0]?.[0] ?? 'Unnamed place',
      geofence_id: a.g,
      latitude: round(a.lat / a.n, 6),
      longitude: round(a.lon / a.n, 6),
      stays: a.n,
      total_hours: round(a.h),
      avg_hours: round(a.h / a.n),
      last_parked: a.last,
      soc_lost_per_day: a.drainH >= 1 ? round((a.drain / a.drainH) * 24) : null,
    }))
    .sort((x, y) => y.total_hours - x.total_hours || x.key.localeCompare(y.key))
    .slice(0, limit)
}
