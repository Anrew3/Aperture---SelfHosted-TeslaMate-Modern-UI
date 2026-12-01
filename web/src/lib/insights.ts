// Pure helpers for the Insights pack. The backend is the source of truth (docs/API.md); the trip
// grouping, battery and savings maths here mirror it for the MSW mocks and for display helpers.
import type { BatteryMonth, EnergyBreakdown, InsightSettings, TripSummary } from '@/api/types'
import { placeName } from './format'

export const DEFAULT_INSIGHT_SETTINGS: InsightSettings = {
  trip_gap_hours: 4,
  trip_min_km: 150,
  grid_co2_g_per_kwh: 400,
  vehicle_mode: 'auto',
  vehicle_class: null,
  petrol_l_per_100km: 8,
  fuel_grade: 'auto',
  fuel_price_source: 'manual',
  petrol_price_per_l: 1.8,
  eia_enabled: false,
  eia_area: 'NUS',
  ecb_enabled: false,
}

export type NumericInsightKey = 'trip_gap_hours' | 'trip_min_km' | 'grid_co2_g_per_kwh' | 'petrol_l_per_100km' | 'petrol_price_per_l'

/** Allowed values of the enum / boolean settings, same as the backend. */
export const INSIGHT_CHOICES: Record<Exclude<keyof InsightSettings, NumericInsightKey>, readonly unknown[]> = {
  vehicle_mode: ['auto', 'class', 'custom'],
  vehicle_class: ['midsize_sedan_v6', 'large_luxury_sedan_v8', 'midsize_suv_v6', 'large_suv_v8', 'fullsize_pickup_v8'],
  fuel_grade: ['auto', 'regular', 'premium'],
  fuel_price_source: ['manual', 'eia'],
  eia_enabled: [true, false],
  eia_area: ['NUS', 'R10', 'R20', 'R30', 'R40', 'R50', 'SCA'],
  ecb_enabled: [true, false],
}

/** Validation bounds, same as the backend's PUT /insights/settings. */
export const INSIGHT_BOUNDS: Record<NumericInsightKey, [number, number]> = {
  trip_gap_hours: [0.5, 48],
  trip_min_km: [10, 5000],
  grid_co2_g_per_kwh: [0, 2000],
  petrol_l_per_100km: [1, 40],
  petrol_price_per_l: [0, 20],
}

export function validateInsightSetting(key: NumericInsightKey, v: number): string | null {
  const [lo, hi] = INSIGHT_BOUNDS[key]
  if (!Number.isFinite(v)) return 'Enter a number'
  if (v < lo || v > hi) return `Must be ${lo}–${hi}`
  return null
}

const r2 = (v: number) => Math.round(v * 100) / 100

// ---------------------------------------------------------------- trips
export interface DriveLite {
  id: number
  start_date: string
  end_date: string | null
  distance_km: number | null
}
export interface ChargeLite {
  id: number
  start_date: string
  end_date: string | null
  kind: 'ac' | 'dc' | null
}
export interface TripGroup {
  driveIds: number[]
  chargeIds: number[]
  distanceKm: number
  dcStops: number
}

/**
 * Consecutive drives with gaps < `trip_gap_hours` form a chain; charges starting inside the chain window
 * belong to it. A chain is a trip when it includes a DC charge or covers more than `trip_min_km`.
 * Returned oldest first.
 */
export function groupTrips(drives: DriveLite[], charges: ChargeLite[], s: Pick<InsightSettings, 'trip_gap_hours' | 'trip_min_km'>): TripGroup[] {
  const ds = [...drives].sort((a, b) => Date.parse(a.start_date) - Date.parse(b.start_date))
  const cs = [...charges].sort((a, b) => Date.parse(a.start_date) - Date.parse(b.start_date))
  const gapMs = s.trip_gap_hours * 3_600_000
  const chains: DriveLite[][] = []
  for (const d of ds) {
    const cur = chains[chains.length - 1]
    const prev = cur?.[cur.length - 1]
    const prevEnd = prev ? Date.parse(prev.end_date ?? prev.start_date) : -Infinity
    if (cur && Date.parse(d.start_date) - prevEnd < gapMs) cur.push(d)
    else chains.push([d])
  }
  const out: TripGroup[] = []
  for (const chain of chains) {
    const t0 = Date.parse(chain[0].start_date)
    const last = chain[chain.length - 1]
    const t1 = Date.parse(last.end_date ?? last.start_date)
    const inside = cs.filter((c) => {
      const t = Date.parse(c.start_date)
      return t >= t0 && t <= t1
    })
    const distanceKm = chain.reduce((a, d) => a + (d.distance_km ?? 0), 0)
    const dcStops = inside.filter((c) => c.kind === 'dc').length
    if (dcStops > 0 || distanceKm > s.trip_min_km) {
      out.push({ driveIds: chain.map((d) => d.id), chargeIds: inside.map((c) => c.id), distanceKm: r2(distanceKm), dcStops })
    }
  }
  return out
}

// ---------------------------------------------------------------- battery
export function median(xs: number[]): number | null {
  if (!xs.length) return null
  const v = [...xs].sort((a, b) => a - b)
  const n = v.length
  return n % 2 ? v[(n - 1) / 2] : (v[n / 2 - 1] + v[n / 2]) / 2
}

/** Monthly medians, baseline (best of the first 3 months) and current (last 3 months) from per-charge capacity points. */
export function batteryFromPoints(points: [number, number][], kmPerKwh: number) {
  const byMonth = new Map<string, number[]>()
  for (const [t, kwh] of points) {
    const d = new Date(t)
    const key = new Date(Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), 1)).toISOString()
    const arr = byMonth.get(key) ?? []
    arr.push(kwh)
    byMonth.set(key, arr)
  }
  const months: BatteryMonth[] = [...byMonth.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([month, xs]) => {
      const m = median(xs)!
      return { month: month.replace('.000Z', 'Z'), capacity_kwh: r2(m), range_at_100_km: Math.round(m * kmPerKwh * 10) / 10, samples: xs.length }
    })
  const first = months.slice(0, 3)
  const baseline = first.length ? Math.max(...first.map((m) => m.capacity_kwh)) : null
  const lastKeys = new Set(months.slice(-3).map((m) => m.month.slice(0, 7)))
  const recent = points.filter(([t]) => lastKeys.has(new Date(t).toISOString().slice(0, 7))).map(([, k]) => k)
  const current = median(recent)
  const health = baseline && current != null ? Math.min(100, Math.round((current / baseline) * 1000) / 10) : null
  return {
    months,
    baseline_capacity_kwh: baseline,
    current_capacity_kwh: current != null ? r2(current) : null,
    health_pct: health,
    degradation_pct: health != null ? Math.round((100 - health) * 10) / 10 : null,
  }
}

// ---------------------------------------------------------------- energy breakdown
export type BreakdownKey = 'driving' | 'charging_loss' | 'idle_asleep' | 'idle_awake' | 'other'
export interface BreakdownSegment {
  key: BreakdownKey
  label: string
  kwh: number
  /** 0..1 of the positive total */
  share: number
}

export const BREAKDOWN_LABELS: Record<BreakdownKey, string> = {
  driving: 'Driving',
  charging_loss: 'Charging losses',
  idle_asleep: 'Idle, asleep',
  idle_awake: 'Idle, awake (sentry, climate)',
  other: 'Other',
}

/** Energy breakdown: positive segments that add up to the wall energy (charged_kwh, when consistent). */
export function breakdownSegments(b: EnergyBreakdown): BreakdownSegment[] {
  const raw: [BreakdownKey, number][] = [
    ['driving', b.driving_kwh],
    ['charging_loss', b.charging_loss_kwh],
    ['idle_asleep', b.idle_asleep_kwh],
    ['idle_awake', b.idle_awake_kwh],
    ['other', b.other_kwh],
  ]
  const pos = raw.filter(([, v]) => v > 0)
  const total = pos.reduce((a, [, v]) => a + v, 0)
  return pos.map(([key, kwh]) => ({ key, label: BREAKDOWN_LABELS[key], kwh: r2(kwh), share: total > 0 ? kwh / total : 0 }))
}

// ---------------------------------------------------------------- savings (maths: lib/fuel.ts)
/** "1.2 t" above 1000 kg, else "840 kg". */
export function co2Label(kg: number | null | undefined): { value: number; unit: string } | null {
  if (kg == null || !Number.isFinite(kg)) return null
  return Math.abs(kg) >= 1000 ? { value: kg / 1000, unit: 't' } : { value: kg, unit: 'kg' }
}

// ---------------------------------------------------------------- recap periods (UTC)
export function monthKey(d: Date): string {
  return `${d.getUTCFullYear()}-${String(d.getUTCMonth() + 1).padStart(2, '0')}`
}
export function parseMonth(key: string): { y: number; m: number } | null {
  const mm = /^(\d{4})-(0[1-9]|1[0-2])$/.exec(key)
  return mm ? { y: Number(mm[1]), m: Number(mm[2]) - 1 } : null
}
export function shiftMonth(key: string, delta: number): string {
  const p = parseMonth(key)
  if (!p) return key
  return monthKey(new Date(Date.UTC(p.y, p.m + delta, 1)))
}
export function monthRange(key: string): { from: string; to: string } | null {
  const p = parseMonth(key)
  if (!p) return null
  return { from: new Date(Date.UTC(p.y, p.m, 1)).toISOString(), to: new Date(Date.UTC(p.y, p.m + 1, 1)).toISOString() }
}
export function yearRange(y: number): { from: string; to: string } {
  return { from: new Date(Date.UTC(y, 0, 1)).toISOString(), to: new Date(Date.UTC(y + 1, 0, 1)).toISOString() }
}
export function monthTitle(key: string, locale?: string): string {
  const p = parseMonth(key)
  if (!p) return key
  return new Date(Date.UTC(p.y, p.m, 1)).toLocaleDateString(locale, { month: 'long', year: 'numeric', timeZone: 'UTC' })
}

/** Splits a combined trip path into one line per drive (a time gap > `gapMs` starts a new segment). */
export function splitPath<P extends readonly [number, number, number, ...unknown[]]>(path: P[], gapMs = 5 * 60_000): P[][] {
  const out: P[][] = []
  for (let i = 0; i < path.length; i++) {
    if (i === 0 || path[i][2] - path[i - 1][2] > gapMs) out.push([])
    out[out.length - 1].push(path[i])
  }
  return out.filter((s) => s.length > 1)
}

/** "Home → Palo Alto" (start → farthest point), or just the place for a loop that never left. */
export function tripTitle(t: Pick<TripSummary, 'start' | 'farthest'>): string {
  const from = placeName(t.start)
  const to = placeName(t.farthest)
  return from === to ? from : `${from} → ${to}`
}

/** Watts → "35 W" / "1.2 kW". */
export function watts(w: number | null | undefined): string {
  if (w == null || !Number.isFinite(w)) return '—'
  return Math.abs(w) >= 1000 ? `${(w / 1000).toFixed(1)} kW` : `${Math.round(w)} W`
}
