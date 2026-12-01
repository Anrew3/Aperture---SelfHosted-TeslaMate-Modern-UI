// "Can I make it?": UI helpers and a TypeScript mirror of the backend model
// (backend/src/range/model.rs + route.rs) for the MSW mocks / Pages demo.
// The real app always asks the backend; see docs/API.md for the formulas.
import type { PastCharger, RangeVerdict, SocBand } from '@/api/types'

export const DEFAULT_DETOUR = 1.25
export const DEFAULT_SPREAD: [number, number] = [0.9, 1.15]
export const DEFAULT_WH_KM = 160
export const DEFAULT_CAPACITY_KWH = 75
export const DEFAULT_REGEN = 0.6
export const LONG_TRIP_KM = 150
const G = 9.81
const DRIVETRAIN_EFF = 0.9
const MIN_BAND_KM = 10

const round = (v: number, d = 1) => Math.round(v * 10 ** d) / 10 ** d

export function haversineKm(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const R = 6371.0088
  const toR = Math.PI / 180
  const dLat = (lat2 - lat1) * toR
  const dLon = (lon2 - lon1) * toR
  const a = Math.sin(dLat / 2) ** 2 + Math.cos(lat1 * toR) * Math.cos(lat2 * toR) * Math.sin(dLon / 2) ** 2
  return 2 * R * Math.asin(Math.min(1, Math.sqrt(a)))
}

/** Climate power while driving (kW) at outside temperature t (°C). */
export function climateKw(t: number | null | undefined): number {
  if (t == null || !Number.isFinite(t)) return 0
  return Math.min(4, 0.12 * Math.max(0, 18 - t) + 0.08 * Math.max(0, t - 24))
}

export function massKg(model: string | null | undefined): number {
  const kerb: Record<string, number> = { '3': 1850, Y: 2050, S: 2200, X: 2450, C: 3100 }
  return (kerb[(model ?? '').trim().toUpperCase()] ?? 2000) + 80
}

export const potentialKwh = (mass: number, m: number) => (mass * G * Math.max(0, m)) / 3.6e6
export const elevationKwh = (mass: number, ascent: number, descent: number, regen: number) =>
  potentialKwh(mass, ascent) / DRIVETRAIN_EFF - regen * potentialKwh(mass, descent)

export interface DriveSample {
  km: number
  kwh: number
  minutes: number
  temp: number | null
  ascent: number | null
  descent: number | null
}
export interface Leg {
  km: number
  speed: number
  temp: number | null
  ascent: number
  descent: number
}
export interface Model {
  overall: number
  speed: Map<number, number>
  temp: Map<number, number>
  regen: number
  regenLearned: boolean
  spread: [number, number]
  samples: number
  mass: number
  source: 'history' | 'car_efficiency' | 'default'
}

const band = (v: number, step: number) => Math.floor(v / step) * step
function nearest(m: Map<number, number>, key: number): [number, number] | null {
  let best: [number, number] | null = null
  for (const [k, v] of m) if (!best || Math.abs(k - key) < Math.abs(best[0] - key) || (Math.abs(k - key) === Math.abs(best[0] - key) && k < best[0])) best = [k, v]
  return best
}

export function weightedQuantile(v: [number, number][], q: number): number | null {
  const s = v.filter(([x, w]) => Number.isFinite(x) && w > 0).sort((a, b) => a[0] - b[0])
  if (!s.length) return null
  const total = s.reduce((a, x) => a + x[1], 0)
  let cum = 0
  for (const [x, w] of s) {
    cum += w
    if (cum >= q * total) return x
  }
  return s[s.length - 1][0]
}

export function baseWhKm(m: Model, speed: number, temp: number | null): { wh: number; speedBand: number | null; tempBand: number | null } {
  const sb = nearest(m.speed, band(speed, 10))
  const tb = temp == null ? null : nearest(m.temp, band(temp, 5))
  const factor = tb ? Math.min(1.6, Math.max(0.7, tb[1] / m.overall)) : 1
  return { wh: (sb ? sb[1] : m.overall) * factor, speedBand: sb?.[0] ?? null, tempBand: tb?.[0] ?? null }
}

export function legEnergy(m: Model, l: Leg, climate = true): { base: number; climate: number; elevation: number; total: number } {
  const { wh } = baseWhKm(m, l.speed, l.temp)
  const hours = l.speed > 0 ? l.km / l.speed : 0
  const base = (wh * l.km) / 1000
  const c = climate ? climateKw(l.temp) * hours : 0
  const e = elevationKwh(m.mass, l.ascent, l.descent, m.regen)
  return { base, climate: c, elevation: e, total: base + c + e }
}

function fitBands(m: Model, samples: DriveSample[]): boolean {
  let km = 0
  let kwh = 0
  const sp = new Map<number, [number, number]>()
  const tp = new Map<number, [number, number]>()
  let n = 0
  for (const s of samples) {
    const h = s.minutes / 60
    const adj = s.kwh - climateKw(s.temp) * h - elevationKwh(m.mass, s.ascent ?? 0, s.descent ?? 0, m.regen)
    if ((adj * 1000) / s.km < 50) continue
    n++
    km += s.km
    kwh += adj
    const add = (map: Map<number, [number, number]>, k: number) => {
      const e = map.get(k) ?? [0, 0]
      map.set(k, [e[0] + s.km, e[1] + adj])
    }
    add(sp, band(s.km / h, 10))
    if (s.temp != null) add(tp, band(s.temp, 5))
  }
  if (km < MIN_BAND_KM || kwh <= 0) return false
  const bands = (map: Map<number, [number, number]>) => new Map([...map].filter(([, [k, e]]) => k >= MIN_BAND_KM && e > 0).map(([b, [k, e]]) => [b, (e * 1000) / k]))
  m.overall = (kwh * 1000) / km
  m.speed = bands(sp)
  m.temp = bands(tp)
  m.samples = n
  m.source = 'history'
  return true
}

function fitRegen(m: Model, samples: DriveSample[]): number | null {
  let num = 0
  let den = 0
  let n = 0
  for (const s of samples) {
    const d = s.descent ?? 0
    if (d < 30) continue
    const h = s.minutes / 60
    const without = (baseWhKm(m, s.km / h, s.temp).wh * s.km) / 1000 + climateKw(s.temp) * h + potentialKwh(m.mass, s.ascent ?? 0) / DRIVETRAIN_EFF
    const pe = potentialKwh(m.mass, d)
    num += -(s.kwh - without) * pe
    den += pe * pe
    n++
  }
  return n >= 5 && den > 0 ? Math.min(0.9, Math.max(0, num / den)) : null
}

/** Learns the model from past drives (see docs/API.md). */
export function learnModel(raw: DriveSample[], mass: number, fallbackWhKm: number | null): Model {
  const samples = raw.filter((s) => s.km >= 1 && s.kwh > 0 && s.minutes > 0)
  const m: Model = {
    overall: fallbackWhKm && fallbackWhKm > 50 ? fallbackWhKm : DEFAULT_WH_KM,
    speed: new Map(),
    temp: new Map(),
    regen: DEFAULT_REGEN,
    regenLearned: false,
    spread: DEFAULT_SPREAD,
    samples: 0,
    mass,
    source: fallbackWhKm && fallbackWhKm > 50 ? 'car_efficiency' : 'default',
  }
  for (let i = 0; i < 4; i++) {
    if (!fitBands(m, samples)) return m
    const r = fitRegen(m, samples)
    if (r == null) break
    m.regen = r
    m.regenLearned = true
  }
  m.regen = round(m.regen, 3)
  if (m.regenLearned) fitBands(m, samples)
  const ratios: [number, number][] = []
  for (const s of samples) {
    if (s.km < 5) continue
    const p = legEnergy(m, { km: s.km, speed: s.km / (s.minutes / 60), temp: s.temp, ascent: s.ascent ?? 0, descent: s.descent ?? 0 }).total
    if (p > 0) ratios.push([s.kwh / p, s.km])
  }
  if (ratios.length >= 8) {
    const lo = weightedQuantile(ratios, 0.1)
    const hi = weightedQuantile(ratios, 0.9)
    if (lo != null && hi != null) m.spread = [round(Math.min(1, Math.max(0.6, lo)), 3), round(Math.min(1.6, Math.max(1, hi)), 3)]
  }
  return m
}

/** Energy band [P10, P50, P90] (P90 = most energy). */
export function energyBand(m: Model, p50: number): [number, number, number] {
  const a = p50 * m.spread[0]
  const b = p50 * m.spread[1]
  return [Math.min(a, b), p50, Math.max(a, b)]
}

export function socBand(start: number, e: [number, number, number], capacity: number): SocBand {
  const after = (k: number) => round(start - (k / capacity) * 100)
  return { p10: after(e[2]), p50: after(e[1]), p90: after(e[0]) }
}

export function verdict(final: SocBand, p90Kwh: number, capacity: number, reserve: number): { verdict: RangeVerdict; headline: string; min: number } {
  const min = Math.ceil(reserve + (Math.max(0, p90Kwh) / capacity) * 100)
  const left = Math.max(0, Math.round(final.p50))
  if (final.p10 >= reserve) return { verdict: 'yes', headline: `Yes, with ~${left}% left`, min }
  if (final.p50 >= reserve) return { verdict: 'tight', headline: `Probably, with ~${left}% left`, min }
  if (min <= 100) return { verdict: 'charge_first', headline: `Charge to ${Math.min(100, Math.ceil(min / 5) * 5)}% first`, min }
  return { verdict: 'stop_needed', headline: 'Needs a charging stop', min }
}

// ---------------------------------------------------------------- route
export interface LatLon {
  lat: number
  lon: number
}
export interface Endpoints {
  driveId: number
  startMs: number
  start: LatLon
  end: LatLon
  km: number
  minutes: number | null
  ascent: number | null
  descent: number | null
}
export const matchRadiusKm = (straight: number) => Math.min(3, Math.max(0.5, straight * 0.05))
export const defaultSpeedKmh = (km: number) => (km < 10 ? 35 : km < 40 ? 55 : 90)
const dist = (a: LatLon, b: LatLon) => haversineKm(a.lat, a.lon, b.lat, b.lon)
const median = (v: number[]) => {
  const s = v.filter(Number.isFinite).sort((a, b) => a - b)
  if (!s.length) return null
  const n = s.length
  return n % 2 ? s[(n - 1) / 2] : (s[n / 2 - 1] + s[n / 2]) / 2
}

export function matchRoute(origin: LatLon, dest: LatLon, drives: Endpoints[]) {
  const r = matchRadiusKm(dist(origin, dest))
  const hits: { off: number; rev: boolean; d: Endpoints }[] = []
  for (const d of drives) {
    if (d.km < 1) continue
    const f = [dist(d.start, origin), dist(d.end, dest)]
    const b = [dist(d.start, dest), dist(d.end, origin)]
    if (f[0] <= r && f[1] <= r) hits.push({ off: f[0] + f[1], rev: false, d })
    else if (b[0] <= r && b[1] <= r) hits.push({ off: b[0] + b[1], rev: true, d })
  }
  if (!hits.length) return null
  hits.sort((a, b) => a.off - b.off || b.d.startMs - a.d.startMs)
  const elev = hits.find((h) => h.d.ascent != null && h.d.descent != null)
  return {
    driveId: hits[0].d.driveId,
    reversed: hits[0].rev,
    matched: hits.length,
    distanceKm: median(hits.map((h) => h.d.km))!,
    ascent: elev ? (elev.rev ? elev.d.descent : elev.d.ascent) : null,
    descent: elev ? (elev.rev ? elev.d.ascent : elev.d.descent) : null,
    speed: median(hits.filter((h) => (h.d.minutes ?? 0) > 0).map((h) => h.d.km / (h.d.minutes! / 60))),
  }
}

/** Along-track / cross-track km of p relative to the straight line a → b. */
export function corridor(a: LatLon, b: LatLon, p: LatLon): [number, number] {
  const lat0 = (((a.lat + b.lat) / 2) * Math.PI) / 180
  const k = 111.195
  const xy = (q: LatLon) => [(q.lon - a.lon) * k * Math.cos(lat0), (q.lat - a.lat) * k]
  const [bx, by] = xy(b)
  const [px, py] = xy(p)
  const len2 = bx * bx + by * by
  if (len2 <= Number.EPSILON) return [0, Math.hypot(px, py)]
  const t = (px * bx + py * by) / len2
  const tc = Math.min(1, Math.max(0, t))
  return [t * Math.sqrt(len2), Math.hypot(px - tc * bx, py - tc * by)]
}

export interface DcSession {
  name: string
  geofenceId: number | null
  at: LatLon
  startIso: string
  powerKw: number | null
}
export function chargersNear(a: LatLon, b: LatLon, sessions: DcSession[], limit = 5): PastCharger[] {
  const straight = dist(a, b)
  const maxOff = Math.min(80, Math.max(20, straight * 0.35))
  const groups = new Map<string, PastCharger>()
  for (const s of sessions) {
    const key = s.geofenceId != null ? `g${s.geofenceId}` : `p${Math.round(s.at.lat / 0.005)}:${Math.round(s.at.lon / 0.005)}`
    const g = groups.get(key) ?? { name: s.name, geofence_id: s.geofenceId, latitude: s.at.lat, longitude: s.at.lon, sessions: 0, last_used: s.startIso, max_power_kw: null, along_km: 0, off_route_km: 0 }
    g.sessions++
    if (s.startIso > g.last_used) g.last_used = s.startIso
    if (s.powerKw != null) g.max_power_kw = Math.max(g.max_power_kw ?? 0, s.powerKw)
    groups.set(key, g)
  }
  return [...groups.values()]
    .map((c) => {
      const [along, off] = corridor(a, b, { lat: c.latitude, lon: c.longitude })
      return { ...c, along_km: round(along), off_route_km: round(off) }
    })
    .filter((c) => c.off_route_km <= maxOff && c.along_km >= -10 && c.along_km <= straight + 10)
    .sort((x, y) => x.along_km - y.along_km || x.name.localeCompare(y.name))
    .slice(0, limit)
}

// ---------------------------------------------------------------- UI helpers
export type Tone = 'ok' | 'warn' | 'danger'
export const verdictTone = (v: RangeVerdict): Tone => (v === 'yes' ? 'ok' : v === 'tight' ? 'warn' : 'danger')

/** Gauge geometry: the share of a 270° arc for a SoC (clamped 0..100). */
export const gaugeFraction = (soc: number) => Math.max(0, Math.min(100, soc)) / 100
