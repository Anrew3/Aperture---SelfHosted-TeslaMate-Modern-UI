// Writes the tiny hand-made demo dataset in src/mocks/datasets/sample/: the unit tests run on it, and the demo
// falls back to it when the full Austin dataset (tools/demo-gen) is missing. Same files and schema as
// tools/demo-gen's web output (see SCHEMA.md there), but ~6 weeks, coarse hand-drawn roads (not routed) and
// made-up physics. Fictional driver; Home is not a real address. Deterministic:
//   node scripts/make-sample-dataset.mjs
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { latLngToCell } from 'h3-js'

const OUT = path.join(path.dirname(fileURLToPath(import.meta.url)), '../src/mocks/datasets/sample')
const TZ = 'America/Chicago'
const CAP = 75 // kWh usable
const RATED_KM_PER_PCT = 4.9
const EFF = 0.153 // kWh per rated km

function mulberry32(seed) {
  let a = seed >>> 0
  return () => {
    a = (a + 0x6d2b79f5) >>> 0
    let t = a
    t = Math.imul(t ^ (t >>> 15), t | 1)
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
}
const r = mulberry32(0x5a11)
const between = (lo, hi) => lo + r() * (hi - lo)
const round = (v, d = 2) => Math.round(v * 10 ** d) / 10 ** d
function hav(a, b) {
  const R = 6371.0088, k = Math.PI / 180
  const dLat = (b[0] - a[0]) * k, dLon = (b[1] - a[1]) * k
  const h = Math.sin(dLat / 2) ** 2 + Math.cos(a[0] * k) * Math.cos(b[0] * k) * Math.sin(dLon / 2) ** 2
  return 2 * R * Math.asin(Math.min(1, Math.sqrt(h)))
}
const local = (ms) =>
  Object.fromEntries(
    new Intl.DateTimeFormat('en-CA', { timeZone: TZ, year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', weekday: 'short', hourCycle: 'h23' })
      .formatToParts(new Date(ms))
      .map((x) => [x.type, x.value]),
  )
const monthOf = (ms) => {
  const p = local(ms)
  return `${p.year}-${p.month}`
}
const minuteOfDay = (ms) => {
  const p = local(ms)
  return Number(p.hour) * 60 + Number(p.minute)
}
const iso = (ms) => new Date(Math.round(ms / 1000) * 1000).toISOString().replace('.000Z', 'Z')

// ---------------------------------------------------------------- places (made-up addresses near public landmarks)
const C = [30.2747, -97.7404] // downtown spine (I-35 / Cesar Chavez)
const PLACES = [
  { id: 'home', name: 'Home', kind: 'home', lat: 30.2981, lon: -97.7059, address: 'Home, Austin', via: [[30.2905, -97.7105], [30.283, -97.724]], fence: { radius: 60, cost: 0.14 } },
  { id: 'ut_garage', name: 'UT Austin garage', kind: 'campus_charger', lat: 30.2862, lon: -97.7365, address: 'UT Austin garage, Austin', via: [[30.2845, -97.733], [30.28, -97.736]], fence: { radius: 120, cost: 0.09 } },
  { id: 'coffee', name: 'Coffee shop', kind: 'work', lat: 30.2508, lon: -97.7494, address: 'Coffee shop, Austin', via: [[30.26, -97.747], [30.268, -97.744]], fence: { radius: 70, cost: null } },
  { id: 'grocery', name: 'Grocery', kind: 'grocery', lat: 30.3072, lon: -97.7398, address: 'Grocery, Austin', via: [[30.296, -97.74], [30.285, -97.74]], fence: { radius: 80, cost: null } },
  { id: 'mall', name: 'Mall', kind: 'shopping', lat: 30.4021, lon: -97.7253, address: 'Mall, Austin', via: [[30.37, -97.73], [30.33, -97.735], [30.3, -97.738]], fence: { radius: 150, cost: null } },
  { id: 'sc_austin', name: 'Supercharger Austin North', kind: 'supercharger', lat: 30.358, lon: -97.733, address: 'Supercharger Austin North, Austin', via: [[30.33, -97.735], [30.3, -97.738]], fence: { radius: 60, cost: 0.42 } },
  { id: 'sc_nb', name: 'Supercharger New Braunfels', kind: 'supercharger', lat: 29.731, lon: -98.079, address: 'Supercharger New Braunfels, New Braunfels', away: true,
    via: [[29.89, -97.93], [30.05, -97.82], [30.2, -97.76], [30.25, -97.745]], fence: { radius: 60, cost: null } },
  { id: 'satx', name: 'River Walk', kind: 'destination', lat: 29.4252, lon: -98.4895, address: 'River Walk, San Antonio', away: true,
    via: [[29.56, -98.34], [29.731, -98.079], [29.89, -97.93], [30.05, -97.82], [30.2, -97.76], [30.25, -97.745]], fence: { radius: 250, cost: null } },
]
const P = Object.fromEntries(PLACES.map((p) => [p.id, p]))
const SC_TOU = { sc_nb: { flat: null, tou: [[600, 1140, 0.44], [1140, 1380, 0.38], [1380, 600, 0.19]] }, sc_austin: { flat: 0.42, tou: [] } }
const geofences = PLACES.map((p, i) => ({
  id: i + 1, name: p.name, place_id: p.id, latitude: p.lat, longitude: p.lon, radius: p.fence.radius, billing_type: 'per_kwh', cost_per_unit: p.fence.cost, session_fee: null,
}))
const placeObj = (p) => {
  const g = geofences.find((x) => x.place_id === p.id)
  return { address: p.address, geofence_id: g.id, geofence_name: g.name, latitude: p.lat, longitude: p.lon }
}

function densify(pts, stepKm = 0.03) {
  const out = [pts[0]]
  for (let i = 1; i < pts.length; i++) {
    const n = Math.max(1, Math.ceil(hav(pts[i - 1], pts[i]) / stepKm))
    for (let k = 1; k <= n; k++) out.push([pts[i - 1][0] + ((pts[i][0] - pts[i - 1][0]) * k) / n, pts[i - 1][1] + ((pts[i][1] - pts[i - 1][1]) * k) / n])
  }
  const cum = [0]
  for (let i = 1; i < out.length; i++) cum.push(cum[i - 1] + hav(out[i - 1], out[i]))
  return { pts: out, cum }
}
const elev = (lat, lon) => Math.round(150 + 60 * Math.sin(lat * 40) * Math.cos(lon * 33) + 20 * Math.sin(lon * 90))
const routes = new Map()
function routeFor(a, b) {
  const id = `${a.id}__${b.id}`
  if (!routes.has(id)) routes.set(id, densify([[a.lat, a.lon], ...a.via, C, ...[...b.via].reverse(), [b.lat, b.lon]]))
  return { id, ...routes.get(id) }
}

// ---------------------------------------------------------------- simulation
const drives = []
const charges = []
const states = []
const positions = {} // month -> [{ id, n, c }]
const samples = {} // month -> [{ id, n, c }]
let odo = 18_240
let soc = 74
const tempAt = (ms) => round(15 + 6 * Math.sin(((minuteOfDay(ms) / 60 - 9) / 24) * 2 * Math.PI) + between(-2, 2), 1)
const delta = (xs) => xs.map((x, i) => (i === 0 ? x : x - xs[i - 1]))
const cols = (rows, scale) => scale.map((s, c) => delta(rows.map((row) => Math.round(row[c] * s))))

function drive(a, b, start) {
  const rt = routeFor(a, b)
  const total = rt.cum.at(-1)
  const highway = !!(a.away || b.away)
  const cruise = highway ? between(100, 115) : between(38, 52)
  const startSoc = soc
  const temp = tempAt(start)
  const rows = []
  let d = 0, t = 0, v = 0, j = 0, stop = 0, e = 0, prevElev = elev(a.lat, a.lon)
  while (d < total) {
    const remain = total - d
    let target = cruise * (0.85 + 0.15 * Math.sin(t / 47))
    if (!highway && stop <= 0 && r() < 0.006) stop = Math.round(between(15, 45))
    if (stop > 0) {
      target = 0
      stop--
    }
    if (remain < 0.4) target = Math.min(target, 15 + remain * 60)
    v += Math.max(-9, Math.min(5, target - v))
    v = Math.max(remain < 0.05 ? 8 : 0, v)
    d += v / 3600
    while (j < rt.cum.length - 2 && rt.cum[j + 1] < d) j++
    const f = Math.min(1, Math.max(0, (d - rt.cum[j]) / (rt.cum[j + 1] - rt.cum[j] || 1)))
    const lat = rt.pts[j][0] + (rt.pts[j + 1][0] - rt.pts[j][0]) * f
    const lon = rt.pts[j][1] + (rt.pts[j + 1][1] - rt.pts[j][1]) * f
    const el = elev(lat, lon)
    const acc = (target - v) / 3.6
    let p = v * (EFF + 0.0006 * Math.max(0, 15 - temp)) * (highway ? 1.15 : 1) + (2000 * Math.max(-3, Math.min(3, acc)) * (v / 3.6)) / 3000 + (2000 * 9.81 * (el - prevElev)) / 1000
    p = Math.max(-60, Math.min(220, p))
    prevElev = el
    e += p / 3600
    if (t % 10 === 0) rows.push([t, lat, lon, v, p, el, d])
    t++
  }
  const energy = Math.max(0.2, e)
  const endSoc = soc - (energy / CAP) * 100
  const end = start + t * 1000
  const id = drives.length + 1
  const startRange = round(startSoc * RATED_KM_PER_PCT, 2)
  const endRange = round(endSoc * RATED_KM_PER_PCT, 2)
  const used = round((startRange - endRange) * EFF, 2)
  const asc = rows.reduce((acc, row, i) => (i && row[5] > rows[i - 1][5] ? acc + row[5] - rows[i - 1][5] : acc), 0)
  const desc = rows.reduce((acc, row, i) => (i && row[5] < rows[i - 1][5] ? acc + rows[i - 1][5] - row[5] : acc), 0)
  const month = monthOf(start)
  drives.push({
    id, car_id: 1, start_date: iso(start), end_date: iso(end), duration_min: Math.round(t / 60), start: placeObj(a), end: placeObj(b),
    distance_km: round(total, 3), speed_max: Math.round(Math.max(...rows.map((x) => x[3]))), power_max: Math.round(Math.max(...rows.map((x) => x[4]))), power_min: Math.round(Math.min(...rows.map((x) => x[4]))),
    start_battery_level: Math.round(startSoc), end_battery_level: Math.round(endSoc), start_range_km: startRange, end_range_km: endRange,
    energy_kwh: used, efficiency_wh_km: round((used * 1000) / total, 1), outside_temp_avg: temp, inside_temp_avg: round(between(20, 22.5), 1), ascent: Math.round(asc), descent: Math.round(desc),
    start_km: round(odo, 3), end_km: round(odo + total, 3), from: a.id, to: b.id, route_id: rt.id, purpose: highway ? 'trip' : 'errand', samples: rows.length, month,
  })
  const abs = rows.map((x) => {
    const s = startSoc + ((endSoc - startSoc) * x[0]) / t
    return [start / 1000 + x[0], x[1], x[2], x[3], x[4], x[5], Math.round(s), odo + x[6], s * RATED_KM_PER_PCT, temp, 21]
  })
  ;(positions[month] ??= []).push({ id, n: abs.length, c: cols(abs, [1, 1e5, 1e5, 1, 1, 1, 1, 100, 100, 10, 10]) })
  states.push([start / 1000, end / 1000, 'driving'])
  odo += total
  soc = endSoc
  return end
}

function scRate(id, ms) {
  const p = SC_TOU[id]
  if (!p.tou.length) return p.flat
  const m = minuteOfDay(ms)
  return p.tou.find(([a, b]) => (a < b ? m >= a && m < b : m >= a || m < b))[2]
}

function charge(at, start, target, kind, limit = 80) {
  const id = charges.length + 1
  const dc = kind === 'dc'
  const peak = dc ? between(150, 190) : at.id === 'ut_garage' ? 6.6 : 11.5
  const rows = []
  let s = soc, t = 0, added = 0
  const step = dc ? 20 : 60
  const startSoc = soc
  while (s < target) {
    const taper = dc ? (s < 30 ? 1 : Math.max(0.2, 1 - (s - 30) / 60)) : 1
    const ramp = Math.min(1, (t / step + 1) / 3)
    const p = Math.round(peak * taper * ramp)
    const v = dc ? Math.round(360 + s * 0.8) : 240
    const kwh = (p * (dc ? 0.97 : 0.92) * step) / 3600
    const ttfMin = Math.round(((target - s) / 100) * CAP / Math.max(1, p * (dc ? 0.5 : 0.92)) * 60)
    rows.push([start / 1000 + t, Math.round(s), p, v, Math.round((p * 1000) / v), added, s * RATED_KM_PER_PCT, tempAt(start + t * 1000), ttfMin])
    added += kwh
    s += (kwh / CAP) * 100
    t += step
  }
  const endSoc = Math.min(s, target)
  rows.push([start / 1000 + t, Math.round(endSoc), 0, dc ? 0 : 240, 0, added, endSoc * RATED_KM_PER_PCT, tempAt(start + t * 1000), 0])
  const end = start + t * 1000
  const used = added / (dc ? 0.97 : 0.92)
  const rate = at.kind === 'supercharger' ? scRate(at.id, start) : at.fence.cost
  const cost = round(rate * (dc ? added : used), 2)
  const month = monthOf(start)
  const g = geofences.find((x) => x.place_id === at.id)
  charges.push({
    id, car_id: 1, start_date: iso(start), end_date: iso(end), duration_min: Math.round(t / 60), place: placeObj(at), kind,
    fast_charger_brand: dc ? 'Tesla' : null, energy_added_kwh: round(added, 2), energy_used_kwh: round(used, 2), charger_efficiency: round(added / used, 3),
    start_battery_level: Math.round(startSoc), end_battery_level: Math.round(endSoc), start_range_km: round(startSoc * RATED_KM_PER_PCT, 2), end_range_km: round(endSoc * RATED_KM_PER_PCT, 2),
    power_max_kw: Math.max(...rows.map((x) => x[2])), outside_temp_avg: tempAt(start), cost, cost_per_kwh: round(cost / added, 3),
    cost_source: g.cost_per_unit != null ? 'geofence' : 'teslamate', price_suggestion: null, tesla_bill: null,
    place_id: at.id, geofence_id: g.id, site: dc ? 'supercharger' : at.id === 'home' ? 'home' : 'campus', rate_per_kwh: rate, charge_limit_soc: limit, complete: true, samples: rows.length, month,
  })
  ;(samples[month] ??= []).push({ id, n: rows.length, c: cols(rows, [1, 1, 1, 1, 1, 100, 100, 10, 1]) })
  states.push([start / 1000, end / 1000, 'charging'])
  soc = endSoc
  return end
}

// 6 weeks: Mon 2026-10-19 .. Sat 2026-11-28 (local days, 06:00 UTC is midnight CST / 01:00 CDT)
const DAY = 86_400_000
const first = Date.UTC(2026, 9, 19, 5)
let loc = P.home
for (let d = 0; d < 41; d++) {
  const day = first + d * DAY
  const wd = new Date(day).getUTCDay()
  const at = (h) => day + h * 3_600_000 + Math.round(between(0, 25)) * 60_000
  const plan = []
  if (wd >= 1 && wd <= 5) {
    plan.push([P.ut_garage, 7.9])
    if (r() < 0.35) plan.push([P.coffee, 12.2])
    if (plan.at(-1)[0] !== P.ut_garage) plan.push([P.ut_garage, 13.4])
    if (r() < 0.3) plan.push([P.grocery, 17.4])
    plan.push([P.home, 18.2])
  } else if (d === 12 || d === 26) {
    plan.push(['trip']) // Saturday trip to San Antonio and back, a Supercharger stop each way
  } else {
    plan.push([r() < 0.5 ? P.mall : P.grocery, 10.5], [P.home, 13.5])
  }
  let t = 0
  for (const step of plan) {
    if (step[0] === 'trip') {
      if (soc < 85) t = charge(P.home, day + 1 * 3_600_000, 90, 'ac', 90) + 30 * 60_000
      t = Math.max(t, at(8))
      t = drive(P.home, P.sc_nb, t) + 4 * 60_000
      t = charge(P.sc_nb, t, 80, 'dc') + 5 * 60_000
      t = drive(P.sc_nb, P.satx, t) + 5 * 3_600_000
      t = drive(P.satx, P.sc_nb, t) + 4 * 60_000
      t = charge(P.sc_nb, t, 75, 'dc') + 5 * 60_000
      t = drive(P.sc_nb, P.home, t)
      loc = P.home
      continue
    }
    const [dest, hour] = step
    if (dest === loc) continue
    t = Math.max(t + 20 * 60_000, at(hour))
    if (loc === P.home && soc < 30) {
      t = drive(loc, P.sc_austin, t) + 3 * 60_000
      t = charge(P.sc_austin, t, 75, 'dc') + 4 * 60_000
      loc = P.sc_austin
    }
    t = drive(loc, dest, t)
    loc = dest
    if (dest === P.ut_garage && soc < 60 && r() < 0.5) t = charge(P.ut_garage, t + 5 * 60_000, Math.min(80, soc + 20), 'ac')
  }
  if (loc === P.home && soc < 58 && d < 40) charge(P.home, day + 23.1 * 3_600_000, 80, 'ac')
}
states.sort((a, b) => a[0] - b[0])

// ---------------------------------------------------------------- heatmaps per month (all resolutions in one file)
function decode(c, scale) {
  const acc = c.map(() => 0)
  return c[0].map((_, i) => c.map((col, k) => (acc[k] += col[i]) / scale[k]))
}
const heat = {}
for (const [m, list] of Object.entries(positions)) {
  const resolutions = {}
  let bounds = null
  for (let res = 6; res <= 11; res++) {
    const cells = new Map()
    for (const pd of list) {
      const rows = decode(pd.c, [1, 1e5, 1e5, 1, 1, 1, 1, 100, 100, 10, 10])
      for (let i = 1; i < rows.length; i++) {
        const a = rows[i - 1], b = rows[i]
        const dt = b[0] - a[0]
        const km = hav([a[1], a[2]], [b[1], b[2]])
        if (dt <= 0 || dt > 60 || km > 2) continue
        const kwh = (((a[4] + b[4]) / 2) * dt) / 3600
        const h = latLngToCell((a[1] + b[1]) / 2, (a[2] + b[2]) / 2, res)
        const c = cells.get(h) ?? [h, 0, 0, 0, 0]
        if (kwh >= 0) c[1] += kwh
        else c[2] -= kwh
        c[3] += km
        c[4]++
        cells.set(h, c)
        if (res === 6) {
          bounds ??= [a[2], a[1], a[2], a[1]]
          bounds = [Math.min(bounds[0], b[2]), Math.min(bounds[1], b[1]), Math.max(bounds[2], b[2]), Math.max(bounds[3], b[1])]
        }
      }
    }
    const rows = [...cells.values()].sort((x, y) => x[0].localeCompare(y[0])).map(([h, k, rg, km, n]) => [h, Math.round(k * 1000), Math.round(rg * 1000), Math.round(km * 1000), n])
    resolutions[res] = { max_wh: Math.max(0, ...rows.map((x) => x[1])), cells: rows }
  }
  heat[m] = { drives: list.length, bounds, columns: ['h3', 'consumed_wh', 'regen_wh', 'meters', 'samples'], resolutions }
}

// ---------------------------------------------------------------- write
const months = Object.keys(positions).sort()
const meta = {
  schema_version: 1,
  generator: 'web/scripts/make-sample-dataset.mjs (hand-made sample)',
  timezone: TZ,
  span: { start: drives[0].start_date, end: iso(Math.max(Date.parse(drives.at(-1).end_date), Date.parse(charges.at(-1).end_date))) },
  units: 'metric (km, km/h, kWh, kW, °C, bar); money USD',
  car: { id: 1, name: 'Demo', model: '3', trim_badging: 'LR AWD', marketing_name: 'Long Range', year: 2021, vin: '***********000000', efficiency: EFF, exterior_color: 'MidnightSilver', wheel_type: 'Aero18', free_supercharging: false, battery_capacity_kwh: CAP },
  persona: 'Tiny hand-made sample: a fictional student in Austin, TX. All people and the home location are invented.',
  settings: { unit_of_length: 'mi', unit_of_temperature: 'F', preferred_range: 'rated', unit_of_pressure: 'psi', currency: 'USD' },
  rates: { home_per_kwh: 0.14, home_name: 'Home (flat)', campus_per_kwh: 0.09, campus_name: 'UT garage', superchargers: SC_TOU },
  attribution: ['Sample places and roads drawn by hand near public landmarks (not routed)'],
  months: months.map((m) => ({ month: m, drives: positions[m].length, charges: samples[m]?.length ?? 0 })),
}
fs.rmSync(OUT, { recursive: true, force: true })
fs.mkdirSync(OUT, { recursive: true })
const w = (f, v) => fs.writeFileSync(path.join(OUT, f), JSON.stringify(v))
w('meta.json', meta)
w('places.json', {
  places: PLACES.map((p, i) => ({ id: p.id, name: p.name, kind: p.kind, address: p.address, street: null, latitude: p.lat, longitude: p.lon, geofence_id: i + 1 })),
  geofences,
})
w('drives.json', { drives })
w('charges.json', { charges })
w('states.json', { columns: ['start_unix_s', 'end_unix_s', 'state'], states, updates: [], initial_version: '2026.38.6' })
for (const m of months) {
  w(`positions-${m}.json`, { month: m, columns: ['t', 'lat', 'lon', 'speed', 'power', 'elevation', 'battery_level', 'odometer', 'rated_range', 'outside_temp', 'inside_temp'], scale: [1, 1e5, 1e5, 1, 1, 1, 1, 100, 100, 10, 10], drives: positions[m] })
  w(`charge-samples-${m}.json`, { month: m, columns: ['t', 'battery_level', 'charger_power', 'charger_voltage', 'charger_actual_current', 'charge_energy_added', 'rated_range', 'outside_temp', 'time_to_full_min'], scale: [1, 1, 1, 1, 1, 100, 100, 10, 1], charges: samples[m] ?? [] })
  w(`heatmap-${m}.json`, heat[m])
}
console.log(`sample: ${drives.length} drives, ${charges.length} charges, months ${months.join(', ')} → ${path.relative(process.cwd(), OUT)}`)
