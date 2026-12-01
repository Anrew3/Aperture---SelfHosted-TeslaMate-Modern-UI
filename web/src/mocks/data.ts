// Deterministic, clearly-fake demo data for VITE_MOCK=1.
// Fictional car "Demo" (zeroed VIN) driving around the San Francisco Bay Area.
import type {
  Car, ChargeDetail, ChargePoint, ChargeSummary, DcfcSettings, DeparturePlan, DriveDetail, DriveSummary, Geofence, LiveState,
  PathPoint, Place, PriceSuggestion, Settings, CommandLogEntry,
} from '@/api/types'
import { buildPreset } from '@/lib/tariff'
import { localWeekMinute, priceSession } from './tariff'

// ---------------------------------------------------------------- PRNG utils
export function mulberry32(seed: number): () => number {
  let a = seed >>> 0
  return () => {
    a = (a + 0x6d2b79f5) >>> 0
    let t = a
    t = Math.imul(t ^ (t >>> 15), t | 1)
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
}
const rand = mulberry32(0xa9e7)
const between = (r: () => number, lo: number, hi: number) => lo + r() * (hi - lo)
const pick = <T,>(r: () => number, xs: readonly T[]): T => xs[Math.floor(r() * xs.length)]
const round = (v: number, d = 2) => Math.round(v * 10 ** d) / 10 ** d

export function haversineKm(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const R = 6371.0088
  const toRad = Math.PI / 180
  const dLat = (lat2 - lat1) * toRad
  const dLon = (lon2 - lon1) * toRad
  const a = Math.sin(dLat / 2) ** 2 + Math.cos(lat1 * toRad) * Math.cos(lat2 * toRad) * Math.sin(dLon / 2) ** 2
  return 2 * R * Math.asin(Math.min(1, Math.sqrt(a)))
}

/** Smooth fake terrain (metres) so every drive over the same spot agrees. */
export function elevationAt(lat: number, lon: number): number {
  const e = 45 + 55 * Math.sin(lat * 95) * Math.cos(lon * 72) + 28 * Math.sin(lon * 131 + lat * 41) + 12 * Math.cos(lat * 260 - lon * 190)
  return Math.max(2, e)
}

// ---------------------------------------------------------------- constants
export const NOW = Date.now()
const DAY = 86_400_000
export const CAPACITY_KWH = 75
const RANGE_PER_PCT = 4.9 // rated km per % SoC  (=> 0.75 kWh per % at 0.153 kWh/km)
const CAR_EFF = 0.153

export const car: Car = {
  id: 1,
  name: 'Demo',
  model: '3',
  trim_badging: 'LR AWD',
  // The API only ever returns the masked VIN (fake demo car).
  vin: '***********000000',
  efficiency: CAR_EFF,
  exterior_color: 'MidnightSilver',
  wheel_type: 'Aero18',
  free_supercharging: true,
  battery_capacity_kwh: CAPACITY_KWH,
}

export const settings: Settings = {
  teslamate: { unit_of_length: 'km', unit_of_temperature: 'C', preferred_range: 'rated', language: 'en' },
  app: { currency: 'USD', heatmap_default_resolution: 9, theme: 'light' },
  // Overridden per request by the mock car-control switch (?mockControl=on|off|notcompiled).
  car_control: 'disabled',
  car_control_reason: 'disabled by environment',
  car_commands: [],
}

// ---------------------------------------------------------------- geofences
const isoAgo = (days: number) => new Date(NOW - days * DAY).toISOString()
export const geofences: Geofence[] = [
  // Home: free from Friday 21:00 to Sunday 21:00 (time-of-use schedule), 0.31/kWh otherwise.
  { id: 1, name: 'Home', latitude: 37.7712, longitude: -122.4335, radius: 60, billing_type: 'per_kwh', cost_per_unit: null, session_fee: null, inserted_at: isoAgo(400), updated_at: isoAgo(120), stats: { charges: 0, drives_start: 0, drives_end: 0 },
    tariff: { geofence_id: 1, enabled: true, schedule: buildPreset('free_weekends', { timezone: 'America/Los_Angeles', price: 0.31 }), updated_at: isoAgo(30), enabled_at: isoAgo(30), saved_flat: { billing_type: 'per_kwh', cost_per_unit: 0.31, session_fee: null } } },
  { id: 2, name: 'Work', latitude: 37.7895, longitude: -122.401, radius: 80, billing_type: 'per_kwh', cost_per_unit: 0, session_fee: null, inserted_at: isoAgo(380), updated_at: isoAgo(380), stats: { charges: 0, drives_start: 0, drives_end: 0 }, tariff: null },
  { id: 3, name: 'Supercharger SoMa', latitude: 37.7765, longitude: -122.405, radius: 50, billing_type: 'per_kwh', cost_per_unit: 0.45, session_fee: null, inserted_at: isoAgo(360), updated_at: isoAgo(200), stats: { charges: 0, drives_start: 0, drives_end: 0 }, tariff: null },
  { id: 4, name: 'Supercharger Palo Alto', latitude: 37.444, longitude: -122.163, radius: 60, billing_type: 'per_kwh', cost_per_unit: 0.42, session_fee: null, inserted_at: isoAgo(350), updated_at: isoAgo(350), stats: { charges: 0, drives_start: 0, drives_end: 0 }, tariff: null },
  { id: 5, name: 'FastCharge Daly City', latitude: 37.6879, longitude: -122.4702, radius: 50, billing_type: 'per_kwh', cost_per_unit: 0.52, session_fee: 1, inserted_at: isoAgo(300), updated_at: isoAgo(90), stats: { charges: 0, drives_start: 0, drives_end: 0 }, tariff: null },
]
let nextGeofenceId = 6
export const allocGeofenceId = () => nextGeofenceId++

// ---------------------------------------------------------------- places
interface Loc {
  key: string
  lat: number
  lon: number
  address: string
  /** waypoints from the SF side to this place (for out-of-town trips) */
  via?: [number, number][]
  away?: boolean
}
const LOCS: Record<string, Loc> = {
  home: { key: 'home', lat: 37.7712, lon: -122.4335, address: '100 Example St, San Francisco, CA' },
  work: { key: 'work', lat: 37.7895, lon: -122.401, address: '200 Sample Ave, San Francisco, CA' },
  gym: { key: 'gym', lat: 37.76, lon: -122.414, address: '42 Placeholder Rd, San Francisco, CA' },
  grocery: { key: 'grocery', lat: 37.7835, lon: -122.459, address: '9 Demo Market Pl, San Francisco, CA' },
  park: { key: 'park', lat: 37.7694, lon: -122.4862, address: 'Fictional Park Dr, San Francisco, CA' },
  soma: { key: 'soma', lat: 37.7765, lon: -122.405, address: '1 Charger Ln, San Francisco, CA' },
  paloalto: {
    key: 'paloalto', lat: 37.444, lon: -122.163, address: '5 Mockingbird Way, Palo Alto, CA', away: true,
    via: [[37.745, -122.405], [37.7, -122.398], [37.63, -122.392], [37.58, -122.33], [37.52, -122.27], [37.47, -122.2]],
  },
  sanmateo: {
    key: 'sanmateo', lat: 37.563, lon: -122.3255, address: '77 Imaginary Blvd, San Mateo, CA', away: true,
    via: [[37.745, -122.405], [37.7, -122.398], [37.63, -122.392], [37.59, -122.345]],
  },
  berkeley: {
    key: 'berkeley', lat: 37.87, lon: -122.268, address: '12 Notreal St, Berkeley, CA', away: true,
    via: [[37.7855, -122.3935], [37.7983, -122.3778], [37.8155, -122.3165], [37.826, -122.292], [37.85, -122.285]],
  },
  oakland: {
    key: 'oakland', lat: 37.8044, lon: -122.2712, address: '3 Pretend Ave, Oakland, CA', away: true,
    via: [[37.7855, -122.3935], [37.7983, -122.3778], [37.8155, -122.3165], [37.823, -122.297]],
  },
  sausalito: {
    key: 'sausalito', lat: 37.859, lon: -122.485, address: '8 Harbor Test Rd, Sausalito, CA', away: true,
    via: [[37.795, -122.447], [37.802, -122.466], [37.808, -122.4755], [37.8324, -122.4795], [37.85, -122.482]],
  },
  hmb: {
    key: 'hmb', lat: 37.4636, lon: -122.4286, address: '21 Coastal Example Hwy, Half Moon Bay, CA', away: true,
    via: [[37.735, -122.475], [37.66, -122.49], [37.6, -122.495], [37.54, -122.51], [37.5, -122.47]],
  },
  dalycity: {
    key: 'dalycity', lat: 37.6879, lon: -122.4702, address: '50 Fastcharge Ct, Daly City, CA', away: true,
    via: [[37.735, -122.46], [37.71, -122.468]],
  },
}

// Road-trip stops (public city centres, made-up addresses) and their highway waypoints from Home.
const ROAD: Record<string, Loc> = {
  gilroy: { key: 'gilroy', lat: 37.0058, lon: -121.5683, address: '10 Outlet Example Way, Gilroy, CA', away: true },
  monterey: { key: 'monterey', lat: 36.6002, lon: -121.8947, address: '4 Cannery Sample Row, Monterey, CA', away: true },
  vacaville: { key: 'vacaville', lat: 38.3566, lon: -121.9877, address: '6 Supercharge Pl, Vacaville, CA', away: true },
  sacramento: { key: 'sacramento', lat: 38.5816, lon: -121.4944, address: '15 Capitol Demo Mall, Sacramento, CA', away: true },
}
const ROAD_WPS: Record<string, [number, number][]> = {
  'home-gilroy': [[37.7712, -122.4335], [37.745, -122.405], [37.6, -122.38], [37.45, -122.15], [37.33, -121.89], [37.2, -121.73], [37.0058, -121.5683]],
  'gilroy-monterey': [[37.0058, -121.5683], [36.9, -121.6], [36.76, -121.75], [36.6002, -121.8947]],
  'home-vacaville': [[37.7712, -122.4335], [37.7855, -122.3935], [37.8155, -122.3165], [37.9, -122.3], [38.05, -122.2], [38.25, -122.05], [38.3566, -121.9877]],
  'vacaville-sacramento': [[38.3566, -121.9877], [38.45, -121.8], [38.55, -121.6], [38.5816, -121.4944]],
}
const rev = (w: [number, number][]) => [...w].reverse()

function placeFor(loc: Loc): Place {
  const g = geofences.find((f) => haversineKm(f.latitude, f.longitude, loc.lat, loc.lon) * 1000 <= f.radius)
  const r = mulberry32(Math.round(loc.lat * 1e5) ^ Math.round(loc.lon * 1e5))
  return {
    address: loc.address,
    geofence_id: g?.id ?? null,
    geofence_name: g?.name ?? null,
    latitude: round(loc.lat + between(r, -0.0002, 0.0002), 6),
    longitude: round(loc.lon + between(r, -0.0002, 0.0002), 6),
  }
}

// ---------------------------------------------------------------- routes
/** Waypoints for a trip from a to b (straight-ish city routes get a grid corner). */
function routeWaypoints(a: Loc, b: Loc, r: () => number): [number, number][] {
  const pts: [number, number][] = [[a.lat, a.lon]]
  if (a.away && !b.away) pts.push(...[...(a.via ?? [])].reverse())
  else if (b.away && !a.away) pts.push(...(b.via ?? []))
  else if (a.away && b.away) {
    pts.push(...[...(a.via ?? [])].reverse(), [37.745, -122.405], ...(b.via ?? []))
  } else {
    // SF street grid: go along one axis first, then the other, with a jog.
    const mid: [number, number] = r() < 0.5 ? [a.lat, b.lon] : [b.lat, a.lon]
    const jog: [number, number] = [(a.lat + mid[0]) / 2 + between(r, -0.002, 0.002), (a.lon + mid[1]) / 2 + between(r, -0.002, 0.002)]
    pts.push(jog, mid)
  }
  pts.push([b.lat, b.lon])
  return pts
}

function polylineKm(pts: [number, number][]): number {
  let d = 0
  for (let i = 1; i < pts.length; i++) d += haversineKm(pts[i - 1][0], pts[i - 1][1], pts[i][0], pts[i][1])
  return d
}

// ---------------------------------------------------------------- timeline
interface DriveRec {
  summary: DriveSummary
  waypoints: [number, number][]
  highway: boolean
}
interface ChargeRec {
  summary: ChargeSummary
  powerKw: number
}

export const drives: DriveRec[] = []
export const charges: ChargeRec[] = []
let odometer = 12_480

function outsideTempAt(t: number, r: () => number): number {
  const d = new Date(t)
  const doy = (t - Date.UTC(d.getUTCFullYear(), 0, 1)) / DAY
  const season = 13.5 - 4.5 * Math.cos(((doy - 15) / 365) * 2 * Math.PI) // SF: mild
  const hour = d.getUTCHours() - 8
  const diurnal = 3.5 * Math.sin(((hour - 9) / 24) * 2 * Math.PI)
  return round(season + diurnal + between(r, -2.5, 2.5), 1)
}

function chargeCost(c: ChargeSummary): number | null {
  if (c.fast_charger_brand === 'Tesla' && car.free_supercharging) return 0
  const g = geofences.find((f) => f.id === c.place.geofence_id)
  if (g?.tariff?.enabled) return priceSession(g.tariff.schedule, c, car.free_supercharging).total
  return computeCost(c, g)
}

export function computeCost(c: Pick<ChargeSummary, 'energy_used_kwh' | 'energy_added_kwh' | 'duration_min' | 'fast_charger_brand'>, g: Geofence | undefined): number | null {
  if (c.fast_charger_brand === 'Tesla' && car.free_supercharging) return 0
  if (!g || g.cost_per_unit == null) return null
  const fee = g.session_fee ?? 0
  if (g.billing_type === 'per_kwh') return round(fee + g.cost_per_unit * Math.max(c.energy_used_kwh ?? 0, c.energy_added_kwh ?? 0), 2)
  return round(fee + g.cost_per_unit * (c.duration_min ?? 0), 2)
}

function addDrive(from: Loc, to: Loc, start: number, soc: number, r: () => number, wps?: [number, number][]): { end: number; soc: number } {
  const id = drives.length + 1
  const waypoints = wps ?? routeWaypoints(from, to, r)
  const highway = !!(from.away || to.away)
  const dist = round(polylineKm(waypoints) * between(r, 1.12, 1.3), 2)
  const avgSpeed = highway ? between(r, 55, 78) : between(r, 18, 32)
  const duration = Math.max(3, Math.round((dist / avgSpeed) * 60))
  const temp = outsideTempAt(start, r)
  const eff = round((highway ? between(r, 145, 185) : between(r, 125, 175)) + Math.max(0, 12 - temp) * 2.2, 1)
  const energy = (dist * eff) / 1000
  const endSoc = Math.max(5, soc - energy / (CAPACITY_KWH / 100))
  const endTime = start + duration * 60_000
  // rough ascent/descent along waypoints
  let ascent = 0
  let descent = 0
  let prev = elevationAt(waypoints[0][0], waypoints[0][1])
  for (let i = 1; i < waypoints.length; i++) {
    const [a, b] = [waypoints[i - 1], waypoints[i]]
    for (let k = 1; k <= 20; k++) {
      const e = elevationAt(a[0] + ((b[0] - a[0]) * k) / 20, a[1] + ((b[1] - a[1]) * k) / 20)
      if (e > prev) ascent += e - prev
      else descent += prev - e
      prev = e
    }
  }
  odometer += dist
  const startRange = round(soc * RANGE_PER_PCT, 1)
  const endRange = round(endSoc * RANGE_PER_PCT, 1)
  drives.push({
    waypoints,
    highway,
    summary: {
      id,
      car_id: 1,
      start_date: new Date(start).toISOString(),
      end_date: new Date(endTime).toISOString(),
      duration_min: duration,
      start: placeFor(from),
      end: placeFor(to),
      distance_km: dist,
      speed_max: Math.round(highway ? between(r, 105, 128) : between(r, 55, 75)),
      power_max: Math.round(highway ? between(r, 120, 210) : between(r, 60, 140)),
      power_min: -Math.round(between(r, 35, 70)),
      start_battery_level: Math.round(soc),
      end_battery_level: Math.round(endSoc),
      start_range_km: startRange,
      end_range_km: endRange,
      energy_kwh: round((startRange - endRange) * CAR_EFF, 2),
      efficiency_wh_km: dist > 0 ? round((((startRange - endRange) * CAR_EFF) / dist) * 1000, 1) : null,
      outside_temp_avg: temp,
      inside_temp_avg: round(between(r, 19.5, 22.5), 1),
      ascent: Math.round(ascent),
      descent: Math.round(descent),
    },
  })
  return { end: endTime, soc: endSoc }
}

function addCharge(at: Loc, start: number, soc: number, kind: 'ac' | 'dc', brand: string | null, target: number, r: () => number): { end: number; soc: number } {
  const id = charges.length + 1
  const endSoc = Math.min(target, 100)
  const added = round(((endSoc - soc) / 100) * CAPACITY_KWH, 2)
  let powerKw: number
  let durationMin: number
  let eff: number
  if (kind === 'ac') {
    powerKw = round(at.key === 'work' ? between(r, 6.6, 7.7) : between(r, 9.5, 11.4), 1)
    durationMin = Math.round((added / (powerKw * 0.95)) * 60)
    eff = between(r, 0.86, 0.92)
  } else {
    powerKw = Math.round(brand === 'Tesla' ? between(r, 170, 250) : between(r, 120, 180))
    const avg = powerKw * between(r, 0.42, 0.55)
    durationMin = Math.max(8, Math.round((added / avg) * 60))
    eff = between(r, 0.95, 0.985)
  }
  const used = round(added / eff, 2)
  const temp = outsideTempAt(start, r)
  const summary: ChargeSummary = {
    id,
    car_id: 1,
    start_date: new Date(start).toISOString(),
    end_date: new Date(start + durationMin * 60_000).toISOString(),
    duration_min: durationMin,
    place: placeFor(at),
    kind,
    fast_charger_brand: brand,
    energy_added_kwh: added,
    energy_used_kwh: used,
    charger_efficiency: round(added / used, 3),
    start_battery_level: Math.round(soc),
    end_battery_level: Math.round(endSoc),
    start_range_km: round(soc * RANGE_PER_PCT, 1),
    end_range_km: round(endSoc * RANGE_PER_PCT, 1),
    power_max_kw: powerKw,
    outside_temp_avg: temp,
    cost: null,
    cost_per_kwh: null,
    cost_source: null,
    price_suggestion: null,
    tesla_bill: null,
  }
  summary.cost = chargeCost(summary)
  const scheduled = geofences.find((f) => f.id === summary.place.geofence_id)?.tariff?.enabled
  summary.cost_source = summary.cost == null ? null : brand === 'Tesla' && car.free_supercharging ? 'teslamate' : scheduled ? 'schedule' : 'geofence'
  // A few unknown-cost sessions at places without a tariff
  summary.cost_per_kwh = summary.cost != null && added > 0 ? round(summary.cost / added, 3) : null
  charges.push({ summary, powerKw })
  return { end: start + durationMin * 60_000, soc: endSoc }
}

/** days-ago → road trip */
const ROAD_TRIP_DAYS: Record<number, 'monterey' | 'sacramento'> = { 230: 'monterey', 150: 'sacramento', 62: 'monterey', 16: 'sacramento' }

function buildTimeline() {
  const r = rand
  const DAYS = 300
  let soc = 72
  let loc: Loc = LOCS.home
  const cityDest = [LOCS.gym, LOCS.grocery, LOCS.park, LOCS.work]
  const trips = [LOCS.paloalto, LOCS.sanmateo, LOCS.berkeley, LOCS.oakland, LOCS.sausalito, LOCS.hmb, LOCS.dalycity]
  let busyUntil = 0
  for (let d = DAYS; d >= 1; d--) {
    const dayStart = new Date(NOW - d * DAY)
    dayStart.setUTCHours(15, 0, 0, 0) // ~07:00/08:00 Pacific
    const base = dayStart.getTime()
    const wd = new Date(base - 8 * 3600_000).getUTCDay()
    const weekday = wd >= 1 && wd <= 5
    let t = base + between(r, 0, 90) * 60_000
    const plan: Loc[] = []
    if (weekday && r() < 0.22) {
      plan.push(LOCS.work, LOCS.home)
      if (r() < 0.15) plan.splice(1, 0, pick(r, [LOCS.gym, LOCS.grocery]))
    } else if (!weekday && r() < 0.55) {
      if (r() < 0.5) plan.push(pick(r, trips), LOCS.home)
      else plan.push(pick(r, cityDest), LOCS.home)
    }
    if (base < busyUntil) plan.length = 0
    // A few weekend road trips with DC stops on the way (own RNG).
    const road = ROAD_TRIP_DAYS[d]
    if (road && loc.key === 'home') {
      const rr = mulberry32(d * 7919)
      plan.length = 0
      const [stop, dest] = road === 'monterey' ? [ROAD.gilroy, ROAD.monterey] : [ROAD.vacaville, ROAD.sacramento]
      const k1 = `home-${stop.key}`
      const k2 = `${stop.key}-${dest.key}`
      // out: Home → DC stop → destination
      let res = addDrive(LOCS.home, stop, t, Math.max(soc, 78), rr, ROAD_WPS[k1])
      let c = addCharge(stop, res.end + 4 * 60_000, res.soc, 'dc', 'Tesla', 80, rr)
      res = addDrive(stop, dest, c.end + 6 * 60_000, c.soc, rr, ROAD_WPS[k2])
      // back the next day: destination → DC stop → Home
      const back = res.end + 20 * 3_600_000
      c = addCharge(dest, res.end + 2 * 3_600_000, res.soc, 'ac', null, 90, rr)
      res = addDrive(dest, stop, back, c.soc, rr, rev(ROAD_WPS[k2]))
      c = addCharge(stop, res.end + 3 * 60_000, res.soc, 'dc', 'Tesla', 75, rr)
      res = addDrive(stop, LOCS.home, c.end + 5 * 60_000, c.soc, rr, rev(ROAD_WPS[k1]))
      busyUntil = res.end
      soc = res.soc
      loc = LOCS.home
    }
    for (const dest of plan) {
      if (dest.key === loc.key) continue
      // Before a long trip on low battery, top up at the SoMa Supercharger
      if (loc.key === 'home' && (soc < 45 || r() < 0.1)) {
        const res0 = addDrive(loc, LOCS.soma, t, soc, r)
        const res1 = addCharge(LOCS.soma, res0.end + 2 * 60_000, res0.soc, 'dc', 'Tesla', Math.round(between(r, 75, 85)), r)
        soc = res1.soc
        loc = LOCS.soma
        t = res1.end + 3 * 60_000
      }
      const res = addDrive(loc, dest, t, soc, r)
      soc = res.soc
      loc = dest
      t = res.end + between(r, 40, 420) * 60_000
      // DC top-up while away
      if (dest.key === 'paloalto' && soc < 75 && r() < 0.7) {
        const c = addCharge(dest, res.end + 5 * 60_000, soc, 'dc', 'Tesla', Math.round(between(r, 75, 90)), r)
        soc = c.soc
        t = Math.max(t, c.end + 10 * 60_000)
      } else if (dest.key === 'dalycity' && soc < 80) {
        const c = addCharge(dest, res.end + 3 * 60_000, soc, 'dc', 'FastCharge Co', Math.round(between(r, 70, 85)), r)
        soc = c.soc
        t = Math.max(t, c.end + 10 * 60_000)
      } else if ((dest.key === 'berkeley' || dest.key === 'oakland') && soc < 78) {
        // Third-party DC fast charger without a geofence: no cost → DCFC Tracker suggestion
        const c = addCharge(dest, res.end + 4 * 60_000, soc, 'dc', 'Electrify America', Math.round(between(r, 88, 95)), r)
        soc = c.soc
        t = Math.max(t, c.end + 10 * 60_000)
      } else if (dest.key === 'work' && soc < 78 && r() < 0.6) {
        const c = addCharge(dest, res.end + 5 * 60_000, soc, 'ac', null, 80, r)
        soc = c.soc
        t = Math.max(t, c.end + 10 * 60_000)
      }
    }
    // Overnight home charging
    if (loc.key === 'home' && soc < 77 && base + 9 * 3600_000 > busyUntil) {
      let night = base + 9 * 3600_000 + between(r, 0, 120) * 60_000 // ~23:00 local
      // Sundays: plug in at 20:00 local, across the end of the free weekend (time-of-use demo).
      if (wd === 0) night = base + (20 - localWeekMinute(base, 'America/Los_Angeles').hour) * 3600_000
      const c = addCharge(LOCS.home, night, soc, 'ac', null, 80, r)
      soc = c.soc
    }
  }
  return { soc, loc }
}

const final = buildTimeline()

// ---------------------------------------------------------------- DCFC Tracker (mock)
export const dcfcSettings: DcfcSettings = {
  enabled: true,
  mode: 'suggest',
  effective_mode: 'suggest',
  use_member_rate: false,
  currency: 'USD',
  auto_available: true,
  fx_enabled: false,
  key: { configured: true, source: 'settings', last4: 'xxxx', writable: true, state_dir: '/data/state' },
}
export const priceSuggestions = new Map<number, PriceSuggestion>()

/** Fake suggestions for uncosted DC sessions: newest pending, then one auto-applied and one accepted. */
function buildSuggestions() {
  const open = charges.filter((c) => c.summary.kind === 'dc' && c.summary.cost == null).reverse()
  open.forEach((c, i) => {
    const s = c.summary
    const city = s.place.address?.includes('Berkeley') ? 'Berkeley' : 'Oakland'
    const rate = i % 3 === 2 ? 0.52 : 0.56
    const fee = 1
    const cost = round(fee + rate * Math.max(s.energy_used_kwh ?? 0, s.energy_added_kwh ?? 0), 2)
    const status = i === 1 ? 'auto' : i === 2 ? 'accepted' : 'pending'
    const captured = new Date(Date.parse(s.start_date) - (9 + (i % 5)) * DAY).toISOString()
    priceSuggestions.set(s.id, {
      charge_id: s.id,
      station_id: String(4100 + i),
      station_name: `Demo Fast Plaza ${city}`,
      network: 'Electrify America',
      station_url: null,
      distance_m: round(18 + ((i * 17) % 40), 1),
      unit: 'kWh',
      rate,
      session_fee: fee,
      cost,
      currency: 'USD',
      member_rate: false,
      price_basis: 'history',
      price_captured_at: captured,
      applied_cost: status === 'pending' ? null : cost,
      converted: null,
      status,
      created_at: s.end_date ?? s.start_date,
      updated_at: s.end_date ?? s.start_date,
    })
    if (status !== 'pending') {
      s.cost = cost
      s.cost_source = 'dcfc'
      s.cost_per_kwh = s.energy_added_kwh ? round(cost / s.energy_added_kwh, 3) : null
    }
    s.price_suggestion = { cost, rate, unit: 'kWh', station_name: `Demo Fast Plaza ${city}`, network: 'Electrify America', status, converted: null }
  })
}
buildSuggestions()
export const finalSoc = final.soc
export const odometerKm = () => round(odometer, 1)

/** Recompute geofence.stats from current membership. */
export function refreshGeofenceStats() {
  for (const g of geofences) {
    g.stats = {
      charges: charges.filter((c) => c.summary.place.geofence_id === g.id).length,
      drives_start: drives.filter((d) => d.summary.start.geofence_id === g.id).length,
      drives_end: drives.filter((d) => d.summary.end.geofence_id === g.id).length,
    }
  }
}
refreshGeofenceStats()

// ---------------------------------------------------------------- drive paths
const pathCache = new Map<number, PathPoint[]>()

function densify(wps: [number, number][], r: () => number): { pts: [number, number][]; cum: number[] } {
  const pts: [number, number][] = []
  for (let i = 1; i < wps.length; i++) {
    const [a, b] = [wps[i - 1], wps[i]]
    const segKm = haversineKm(a[0], a[1], b[0], b[1])
    const n = Math.max(4, Math.ceil(segKm / 0.03))
    // perpendicular wobble, zero at the ends
    const amp = Math.min(0.0012, segKm * 0.00012) * between(r, -1, 1)
    const freq = between(r, 1, 3)
    const dx = b[1] - a[1]
    const dy = b[0] - a[0]
    const len = Math.hypot(dx, dy) || 1
    for (let k = i === 1 ? 0 : 1; k <= n; k++) {
      const f = k / n
      const w = Math.sin(Math.PI * f) * Math.sin(Math.PI * f * freq) * amp
      pts.push([a[0] + dy * f + (dx / len) * w, a[1] + dx * f - (dy / len) * w])
    }
  }
  const cum = [0]
  for (let i = 1; i < pts.length; i++) cum.push(cum[i - 1] + haversineKm(pts[i - 1][0], pts[i - 1][1], pts[i][0], pts[i][1]))
  return { pts, cum }
}

export function drivePath(id: number): PathPoint[] {
  const cached = pathCache.get(id)
  if (cached) return cached
  const rec = drives[id - 1]
  if (!rec) return []
  const s = rec.summary
  const r = mulberry32(id * 7919)
  const { pts, cum } = densify(rec.waypoints, r)
  const totalKm = cum[cum.length - 1]
  const durS = (s.duration_min ?? 10) * 60
  const n = Math.min(2000, Math.max(40, Math.round(durS / 4)))
  const dt = durS / (n - 1)
  // speed profile (arbitrary units) with ramps and city stops
  const raw: number[] = []
  const cruise = rec.highway ? 1 : 0.6
  let stop = 0
  for (let i = 0; i < n; i++) {
    const f = i / (n - 1)
    const ramp = Math.min(1, f * 12, (1 - f) * 12)
    let v = cruise * (0.82 + 0.18 * Math.sin(i * 0.05 + id) * Math.cos(i * 0.013))
    if (rec.highway) {
      const cityEnds = Math.min(1, f * 6, (1 - f) * 6)
      v *= 0.4 + 0.6 * cityEnds
    } else {
      if (stop <= 0 && r() < 0.012) stop = Math.round(between(r, 4, 12))
      if (stop > 0) {
        v *= 0.05
        stop--
      }
    }
    raw.push(Math.max(0, v * ramp))
  }
  const rawSum = raw.reduce((a, b) => a + b, 0) * dt
  const k = rawSum > 0 ? (totalKm * 3600) / rawSum : 0 // km/h per unit
  const speeds = raw.map((v) => v * k)
  // integrate distance → positions
  const effFactor = (s.efficiency_wh_km ?? 150) / 1000
  const startT = Date.parse(s.start_date)
  const sb = s.start_battery_level ?? 80
  const eb = s.end_battery_level ?? sb
  const out: PathPoint[] = []
  let dist = 0
  let j = 0
  let prevElev = elevationAt(pts[0][0], pts[0][1])
  for (let i = 0; i < n; i++) {
    if (i > 0) dist += ((speeds[i - 1] + speeds[i]) / 2) * (dt / 3600)
    const d = Math.min(dist, totalKm)
    while (j < cum.length - 2 && cum[j + 1] < d) j++
    const segLen = cum[j + 1] - cum[j] || 1
    const f = Math.min(1, Math.max(0, (d - cum[j]) / segLen))
    const lat = pts[j][0] + (pts[j + 1][0] - pts[j][0]) * f
    const lon = pts[j][1] + (pts[j + 1][1] - pts[j][1]) * f
    const elev = elevationAt(lat, lon)
    const v = speeds[i]
    const vPrev = i > 0 ? speeds[i - 1] : 0
    const acc = ((v - vPrev) / 3.6) / dt // m/s²
    const vms = v / 3.6
    let p = v * effFactor + (1900 * acc * vms) / 1000 + (1900 * 9.81 * ((elev - prevElev) / dt)) / 1000
    p = Math.max(-65, Math.min(rec.summary.power_max ?? 200, p))
    prevElev = elev
    out.push([
      round(lat, 6),
      round(lon, 6),
      Math.round(startT + i * dt * 1000),
      round(v, 1),
      round(p, 1),
      round(elev, 1),
      Math.round(sb + ((eb - sb) * i) / (n - 1)),
    ])
  }
  // Keep the summary consistent with the samples the charts show.
  s.speed_max = Math.round(Math.max(...out.map((q) => q[3] ?? 0)))
  s.power_max = Math.round(Math.max(...out.map((q) => q[4] ?? 0)))
  s.power_min = Math.round(Math.min(...out.map((q) => q[4] ?? 0)))
  pathCache.set(id, out)
  return out
}

export function driveDetail(id: number): DriveDetail | null {
  const rec = drives[id - 1]
  if (!rec) return null
  const path = drivePath(id) // computes first so the summary reflects the samples
  return { ...rec.summary, path }
}

// ---------------------------------------------------------------- charge samples
export function chargeDetail(id: number): ChargeDetail | null {
  const rec = charges[id - 1]
  if (!rec) return null
  const s = rec.summary
  const r = mulberry32(id * 104729)
  const start = Date.parse(s.start_date)
  const dur = (s.duration_min ?? 30) * 60_000
  const dc = s.kind === 'dc'
  const n = Math.min(300, Math.max(20, Math.round(dur / (dc ? 30_000 : 90_000))))
  const sb = s.start_battery_level ?? 20
  const eb = s.end_battery_level ?? 80
  const temp = s.outside_temp_avg ?? 14
  const samples: ChargePoint[] = []
  for (let i = 0; i < n; i++) {
    const f = i / (n - 1)
    const soc = sb + (eb - sb) * (dc ? 1 - (1 - f) ** 1.6 : f)
    let p: number
    let v: number
    let a: number
    if (dc) {
      const peak = rec.powerKw
      const taper = soc < 35 ? 1 : Math.max(0.18, 1 - (soc - 35) / 55)
      const rampUp = Math.min(1, (i + 1) / 4)
      p = peak * taper * rampUp * between(r, 0.97, 1.02)
      v = 340 + soc * 0.9 + between(r, -2, 2)
      a = (p * 1000) / v
    } else {
      const rampUp = Math.min(1, (i + 1) / 3)
      const tail = f > 0.96 ? 0.6 : 1
      p = rec.powerKw * rampUp * tail * between(r, 0.98, 1.01)
      v = 238 + between(r, -3, 3)
      a = (p * 1000) / v
    }
    samples.push([Math.round(start + f * dur), Math.round(soc), round(p, 1), Math.round(v), Math.round(a), round(temp + Math.sin(f * 3) * 0.6, 1)])
  }
  const g = geofences.find((f) => f.id === s.place.geofence_id)
  const cost_breakdown = g?.tariff?.enabled ? priceSession(g.tariff.schedule, s, car.free_supercharging) : null
  return { ...s, samples, cost_breakdown }
}

// ---------------------------------------------------------------- departure
export const departurePlans = new Map<number, DeparturePlan>()

// ---------------------------------------------------------------- car control (mock only; nothing leaves the browser)
/** Applied on top of the simulation for a while after a mock command, so toggles visibly react. */
export const controlOverride: { until: number; patch: Partial<LiveState> } = { until: 0, patch: {} }
const minsAgo = (m: number) => new Date(NOW - m * 60_000).toISOString()
export const commandLog: CommandLogEntry[] = [
  { id: 4, at: minsAgo(18), car_id: 1, user: 'demo@example.com', via: 'ui', command: 'auto_conditioning_start', params: {}, result: 'ok', detail: null, duration_ms: 1240 },
  { id: 3, at: minsAgo(95), car_id: 1, user: 'demo@example.com', via: 'ui', command: 'set_charge_limit', params: { percent: 80 }, result: 'ok', detail: null, duration_ms: 980 },
  { id: 2, at: minsAgo(60 * 9), car_id: 1, user: 'demo@example.com', via: 'ui', command: 'charge_start', params: {}, result: 'failed', detail: 'vehicle unavailable', duration_ms: 2110 },
  { id: 1, at: minsAgo(60 * 26), car_id: 1, user: 'demo@example.com', via: 'ui', command: 'door_lock', params: {}, result: 'ok', detail: null, duration_ms: 1530 },
]

// ---------------------------------------------------------------- live state simulation
// Driven by wall-clock ticks (2 s), so GET /state and SSE agree. The default scenario is the car
// PARKED at Home, plugged in and charging at ~11 kW AC: SoC rises in real time (about 1 % every
// 4 minutes) and time-to-full counts down; at the limit it stays plugged in, complete.
// Nothing moves unless the demo controls (or `?mockPhase=`) pick another phase:
//   charging (default) | done | driving | navigating | asleep
export const TICK_MS = 2000
const T0 = NOW
const P_DRIVE = 90 // ticks for one Home → Palo Alto drive (3 min, then it starts over)
const P_PARK_WAKE = 13 // ticks parked before the car falls asleep

/** Home charging session: started before the page loaded, at 48 %, towards the 80 % limit. */
const HOME_SESSION = { startSoc: 48, limit: 80, startedAt: NOW - 52 * 60_000, kw: 11 }

const outPath = densify(routeWaypoints(LOCS.home, LOCS.paloalto, mulberry32(99)), mulberry32(100))
function alongRoute(frac: number): { lat: number; lon: number; heading: number } {
  const { pts, cum } = outPath
  const total = cum[cum.length - 1]
  const d = Math.max(0, Math.min(total, frac * total))
  let j = 0
  while (j < cum.length - 2 && cum[j + 1] < d) j++
  const segF = (d - cum[j]) / (cum[j + 1] - cum[j] || 1)
  const lat = pts[j][0] + (pts[j + 1][0] - pts[j][0]) * segF
  const lon = pts[j][1] + (pts[j + 1][1] - pts[j][1]) * segF
  const dy = pts[j + 1][0] - pts[j][0]
  const dx = (pts[j + 1][1] - pts[j][1]) * Math.cos((lat * Math.PI) / 180)
  const heading = (Math.round((Math.atan2(dx, dy) * 180) / Math.PI) + 360) % 360
  return { lat, lon, heading }
}
const ROUTE_KM = round(outPath.cum[outPath.cum.length - 1] * 1.15, 1)

export type MockPhase = 'charging' | 'done' | 'driving' | 'navigating' | 'asleep'
const PHASES: MockPhase[] = ['charging', 'done', 'driving', 'navigating', 'asleep']

/**
 * Mock-only: the simulated car's phase, from the demo controls or
 * `?mockPhase=charging|done|driving|navigating|asleep` (remembered for the tab session).
 * `driving` is a drive without a route in the nav; `navigating` has a destination and ETA.
 */
export function mockPhase(): MockPhase {
  try {
    const q = new URL(window.location.href).searchParams.get('mockPhase')
    if (q !== null) window.sessionStorage.setItem('aperture.mockPhase', q)
    const v = window.sessionStorage.getItem('aperture.mockPhase')
    return PHASES.includes(v as MockPhase) ? (v as MockPhase) : 'charging'
  } catch {
    return 'charging'
  }
}

/** The default home session at `now` (also used by the smart-charge mock). */
export function homeCharge(now = Date.now()): { soc: number; kw: number; done: boolean; startSoc: number; limit: number; startedAt: number; doneAt: number } {
  const { startSoc, limit, startedAt, kw } = HOME_SESSION
  const hours = Math.max(0, now - startedAt) / 3_600_000
  const soc = Math.min(limit, startSoc + ((hours * kw) / CAPACITY_KWH) * 100)
  const doneAt = startedAt + (((limit - startSoc) / 100) * CAPACITY_KWH * 3_600_000) / kw
  return { soc, kw, done: soc >= limit, startSoc, limit, startedAt, doneAt }
}

export function liveStateAt(now = Date.now()): LiveState {
  const phase = mockPhase()
  const clock = Math.max(0, Math.floor((now - T0) / TICK_MS))
  const r = mulberry32(clock * 31 + 7)
  const home = LOCS.home
  const pa = LOCS.paloalto
  const tempOut = round(outsideTempAt(now, r), 1)
  const st: LiveState = {
    car_id: 1, updated_at: new Date(now).toISOString(), display_name: 'Demo',
    state: 'online', since: null, healthy: true, version: '2026.44.3', update_available: true, update_version: '2026.44.7',
    latitude: home.lat, longitude: home.lon, heading: 92, elevation: round(elevationAt(home.lat, home.lon), 0),
    geofence: 'Home', shift_state: 'P', speed: 0, power: 0, odometer: odometerKm(),
    battery_level: 80, usable_battery_level: 79,
    est_battery_range_km: null, rated_battery_range_km: null, ideal_battery_range_km: null,
    plugged_in: false, charge_port_door_open: false,
    charge_energy_added: null, charge_limit_soc: 80, charger_power: 0, charger_voltage: 0, charger_actual_current: 0, charger_phases: null,
    charge_current_request: 48, charge_current_request_max: 48, time_to_full_charge: null, scheduled_charging_start_time: null,
    locked: true, sentry_mode: false, windows_open: false, doors_open: false, trunk_open: false, frunk_open: false, is_user_present: false,
    is_climate_on: false, is_preconditioning: false, inside_temp: round(tempOut + 4, 1), outside_temp: tempOut,
    tpms_pressure_fl: 2.9, tpms_pressure_fr: 2.9, tpms_pressure_rl: 2.95, tpms_pressure_rr: 2.925,
    active_route_destination: null, active_route_minutes_to_arrival: null, active_route_miles_to_arrival: null,
    active_route_km_to_arrival: null, active_route_energy_at_arrival: null, active_route_traffic_minutes_delay: null, center_display_state: null,
  }
  let soc: number
  const hc = homeCharge(now)
  if (phase === 'charging' && !hc.done) {
    soc = hc.soc
    const power = round(hc.kw + between(r, -0.35, 0.25), 2)
    Object.assign(st, {
      state: 'charging', since: new Date(hc.startedAt).toISOString(), plugged_in: true, charge_port_door_open: true,
      charge_energy_added: round(((soc - hc.startSoc) / 100) * CAPACITY_KWH, 2), charger_power: power, charger_voltage: Math.round(240 + between(r, -2, 2)),
      charger_actual_current: 46 + Math.round(between(r, 0, 2)), charger_phases: 1,
      time_to_full_charge: round(Math.max(0, hc.doneAt - now) / 3_600_000, 2),
    })
  } else if (phase === 'charging' || phase === 'done') {
    soc = hc.limit
    Object.assign(st, {
      state: 'online', since: new Date(phase === 'done' ? now - 9 * 60_000 : hc.doneAt).toISOString(), plugged_in: true, charge_port_door_open: true,
      charge_energy_added: round(((hc.limit - hc.startSoc) / 100) * CAPACITY_KWH, 2), time_to_full_charge: 0,
    })
  } else if (phase === 'driving' || phase === 'navigating') {
    // Only these phases move the car: Home → Palo Alto in 3 minutes, then it starts over.
    const t = clock % P_DRIVE
    const frac = t / P_DRIVE
    const pos = alongRoute(frac)
    soc = 80 - 11 * frac
    const speed = Math.round(frac < 0.08 || frac > 0.93 ? between(r, 20, 45) : between(r, 88, 112))
    const minutes = Math.max(1, Math.round((1 - frac) * 42))
    const trafficDelay = Math.round(3 * (1 - frac))
    Object.assign(st, {
      state: 'driving', since: new Date(now - (t + 1) * TICK_MS).toISOString(), shift_state: 'D', speed, power: Math.round(speed * 0.16 + between(r, -12, 20)),
      latitude: round(pos.lat, 6), longitude: round(pos.lon, 6), heading: pos.heading, elevation: Math.round(elevationAt(pos.lat, pos.lon)),
      geofence: null, is_user_present: true, locked: true, is_climate_on: true, inside_temp: 21,
      odometer: round(odometerKm() + ROUTE_KM * frac, 1),
    })
    if (phase === 'navigating')
      Object.assign(st, {
        active_route_destination: 'Palo Alto',
        active_route_minutes_to_arrival: minutes + trafficDelay,
        active_route_km_to_arrival: round(ROUTE_KM * (1 - frac), 1),
        active_route_miles_to_arrival: round((ROUTE_KM * (1 - frac)) / 1.609344, 1),
        active_route_energy_at_arrival: 69,
        active_route_traffic_minutes_delay: trafficDelay,
      })
  } else {
    // Asleep: parked in Palo Alto after the drive.
    soc = 69
    Object.assign(st, {
      state: 'asleep', since: new Date(now - (20 + P_PARK_WAKE) * 60_000).toISOString(), latitude: pa.lat, longitude: pa.lon, heading: 210,
      elevation: Math.round(elevationAt(pa.lat, pa.lon)), geofence: 'Supercharger Palo Alto', sentry_mode: false,
      odometer: round(odometerKm() + ROUTE_KM, 1), inside_temp: round(tempOut + 2, 1),
      scheduled_charging_start_time: (() => {
        const d = new Date(now)
        d.setHours(23, 30, 0, 0)
        return d.toISOString()
      })(),
    })
  }
  st.battery_level = Math.round(soc)
  st.usable_battery_level = Math.max(0, Math.round(soc) - 1)
  st.rated_battery_range_km = round(soc * RANGE_PER_PCT, 1)
  st.ideal_battery_range_km = round(soc * RANGE_PER_PCT * 1.04, 1)
  st.est_battery_range_km = round(soc * RANGE_PER_PCT * 0.86, 1)
  if (now < controlOverride.until) Object.assign(st, controlOverride.patch)
  return st
}
