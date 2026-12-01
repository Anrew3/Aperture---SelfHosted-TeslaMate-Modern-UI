import type { ChargeWindow, DeparturePlan, RateKind, RateSpan, SmartCharge, SmartChargeAutomation, SmartChargeSettings } from '@/api/types'
import { nextDeparture } from '@/lib/departure'
import { param } from './auth'
import { rateAt } from '@/lib/tariff'
import { capacityKwh, geofences, homePlace, liveStateAt } from './data'
import { localWeekMinute } from './tariff'

/**
 * Mock smart charging (dev only; fake data). The Demo car is parked and plugged in at Home, whose
 * time-of-use schedule comes from the demo dataset (America/Chicago). The plan starts from the live
 * SoC and charger power.
 *   ?mockSmart=weekend  → departure next Monday 07:00
 *   ?mockSmart=short    → only 3 h left: "won't make it"
 *   ?mockSmart=away     → not at a geofence with a schedule
 *   ?mockSmart=failed   → automation gave up (car control on)
 *   ?mockSmartAuto=on   → automation already switched on (car control on)
 */
const DEFAULT_POWER = 11.5
const EFF = 0.92
/** Home's geofence (data.ts) and its schedule. */
function homeGeofence() {
  const h = homePlace()
  return geofences.find((g) => g.latitude === h?.lat && g.longitude === h?.lon) ?? geofences.find((g) => g.name === 'Home')
}

export const smartSettings = new Map<number, SmartChargeSettings>()

export function defaultSmartSettings(carId: number): SmartChargeSettings {
  const auto = param('mockSmartAuto', 'aperture.mockSmartAuto') === 'on'
  return {
    car_id: carId,
    enabled: true,
    default_power_kw: 7.4,
    automation: auto,
    paused: false,
    automation_enabled_by: auto ? 'demo@example.com' : null,
    automation_enabled_at: auto ? new Date().toISOString() : null,
  }
}

function localParts(t: number, tz: string): { wd: number; h: number; m: number } {
  const f = new Intl.DateTimeFormat('en-US', { timeZone: tz, weekday: 'short', hour: 'numeric', minute: 'numeric', hourCycle: 'h23' })
  const p = Object.fromEntries(f.formatToParts(new Date(t)).map((x) => [x.type, x.value]))
  return { wd: ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'].indexOf(p.weekday), h: +p.hour % 24, m: +p.minute }
}

function priceAt(t: number): number {
  const g = homeGeofence()
  const sch = g?.tariff?.enabled ? g.tariff.schedule : null
  if (!sch) return g?.cost_per_unit ?? 0.13
  const { minute, month } = localWeekMinute(t, sch.timezone)
  const rate = rateAt(sch, minute, month)
  return rate.type === 'per_kwh' ? rate.price : 0
}

/** Schedule spans between two instants, in 15-minute steps (merged). */
function spans(from: number, to: number): { start: number; end: number; price: number }[] {
  const out: { start: number; end: number; price: number }[] = []
  const step = 15 * 60_000
  let t = from
  while (t < to) {
    const next = Math.min(to, (Math.floor(t / step) + 1) * step)
    const price = priceAt(t)
    const last = out[out.length - 1]
    if (last && last.price === price && last.end === t) last.end = next
    else out.push({ start: t, end: next, price })
    t = next
  }
  return out
}

const kindOf = (p: number, max: number): RateKind => (p === 0 ? 'free' : p < max ? 'cheap' : 'regular')
const iso = (t: number) => new Date(t).toISOString().replace(/\.\d{3}Z$/, 'Z')
const r2 = (v: number) => Math.round(v * 100) / 100

export function mockSmartCharge(carId: number, plan: DeparturePlan, carControl: { enabled: boolean; commands: string[] }, now = Date.now()): SmartCharge {
  const scenario = param('mockSmart', 'aperture.mockSmart')
  const settings = smartSettings.get(carId) ?? defaultSmartSettings(carId)
  const available = carControl.enabled && ['charge_start', 'charge_stop', 'set_charge_limit'].every((c) => carControl.commands.includes(c))
  const active = available && settings.enabled && settings.automation && !settings.paused
  const automation: SmartChargeAutomation = {
    available,
    active,
    state: !available || !settings.automation ? 'inactive' : settings.paused ? 'paused' : 'waiting',
    message: null,
    last_command: null,
    failures: 0,
    retry_at: null,
  }
  const base = { car_id: carId, settings, automation }
  if (!settings.enabled) return { ...base, status: 'off', reason: 'Smart charging is off.', plan: null }
  if (!plan.enabled) return { ...base, status: 'planner_off', reason: 'Turn on the departure planner to plan charging.', plan: null }
  const live = liveStateAt(now)
  const home = homeGeofence()
  if (scenario === 'away' || !home || live.geofence !== home.name)
    return { ...base, status: 'not_at_scheduled_geofence', reason: 'The car is not at a geofence with a rate schedule, so there is nothing to plan.', plan: null }

  const tz = plan.timezone || 'UTC'
  let departure = nextDeparture(plan, new Date(now))?.getTime() ?? now + 12 * 3600_000
  if (scenario === 'weekend') {
    // Next Monday 07:00 local.
    let t = now + 3600_000
    while (!(localParts(t, tz).wd === 1 && localParts(t, tz).h === 7)) t += 15 * 60_000
    const { m } = localParts(t, tz)
    departure = t - m * 60_000
  }
  if (scenario === 'short') departure = now + 3 * 3600_000
  const target = plan.target_soc ?? 80
  const SOC = live.battery_level ?? 50
  const charging = (live.charger_power ?? 0) > 0
  const POWER = charging ? Math.round((live.charger_power ?? DEFAULT_POWER) * 10) / 10 : DEFAULT_POWER
  const energy = Math.max(0, ((target - SOC) / 100) * capacityKwh())
  const hours = energy / POWER
  const sched = spans(now, departure)
  const max = Math.max(...sched.map((s) => s.price), 0)
  const rates: RateSpan[] = sched.map((s) => ({ start: iso(s.start), end: iso(s.end), price_per_kwh: s.price, kind: kindOf(s.price, max) }))

  // Cheapest first, ties → earliest; then back in time order.
  let left = hours * 3600_000
  const picks: { start: number; end: number; price: number }[] = []
  for (const s of [...sched].sort((a, b) => a.price - b.price || a.start - b.start)) {
    if (left <= 0) break
    const take = Math.min(left, s.end - s.start)
    picks.push({ start: s.start, end: s.start + take, price: s.price })
    left -= take
  }
  picks.sort((a, b) => a.start - b.start)
  let soc = SOC
  const windows: ChargeWindow[] = []
  for (const p of picks) {
    const last = windows[windows.length - 1]
    const e = ((p.end - p.start) / 3600_000) * POWER
    const to = Math.min(target, soc + (e / capacityKwh()) * 100)
    const kwh = ((to - soc) / 100) * capacityKwh()
    if (last && Date.parse(last.end) === p.start && last.price_per_kwh === p.price) {
      last.end = iso(p.end)
      last.energy_kwh = r2(last.energy_kwh + kwh)
      last.cost = r2(last.cost + (kwh / EFF) * p.price)
      last.soc_to = Math.round(to * 10) / 10
    } else {
      windows.push({ start: iso(p.start), end: iso(p.end), price_per_kwh: p.price, kind: kindOf(p.price, max), energy_kwh: r2(kwh), cost: r2((kwh / EFF) * p.price), soc_from: Math.round(soc * 10) / 10, soc_to: Math.round(to * 10) / 10 })
    }
    soc = to
  }
  const meets = soc >= target - 0.05
  const cost = r2(windows.reduce((a, w) => a + w.cost, 0))
  const nowHours = ((Math.min(soc, target) - SOC) / 100) * capacityKwh() / POWER
  const nowCost = r2(spans(now, now + nowHours * 3600_000).reduce((a, s) => a + (((s.end - s.start) / 3600_000) * POWER) / EFF * s.price, 0))
  const startAt = windows[0]?.start ?? null
  const fmt = (t: number) => new Intl.DateTimeFormat('en-GB', { timeZone: tz, hour: '2-digit', minute: '2-digit', weekday: 'long', hourCycle: 'h23' }).format(new Date(t)).replace(/^(\w+) (.*)$/, '$2 $1')
  const advice = !meets
    ? `Charge now: it won't reach ${target}% by ${fmt(departure)}`
    : startAt && Date.parse(startAt) <= now + 60_000
      ? `Charge now, until ${fmt(Date.parse(windows[0].end))}`
      : startAt
        ? `Start charging at ${fmt(Date.parse(startAt))}`
        : 'No charging needed'
  if (scenario === 'failed' && available && settings.automation) {
    Object.assign(automation, {
      state: 'failed',
      failures: 5,
      message: 'Gave up after 5 attempts (charge_start: vehicle unavailable). Pause and resume, or replug, to try again.',
      last_command: { command: 'charge_start', at: iso(now - 4 * 60_000), ok: false, detail: 'vehicle unavailable' },
    } satisfies Partial<SmartChargeAutomation>)
  }
  return {
    ...base,
    status: energy <= 0 ? 'ready' : 'planned',
    reason: energy <= 0 ? `Already at ${target}%.` : null,
    plan: {
      computed_at: iso(now),
      departure: iso(departure),
      timezone: tz,
      geofence: { id: home.id, name: home.name },
      current_soc: SOC,
      target_soc: target,
      capacity_kwh: capacityKwh(),
      capacity_source: 'estimate',
      power_kw: POWER,
      power_source: charging ? 'live' : 'last_session',
      energy_needed_kwh: r2(energy),
      charge_hours: r2(hours),
      windows,
      rates,
      cost,
      session_fee: null,
      charge_now_cost: nowCost,
      savings: r2(Math.max(0, nowCost - cost)),
      start_at: startAt,
      ready_at: meets ? (windows[windows.length - 1]?.end ?? iso(now)) : null,
      meets_target: meets,
      soc_at_departure: Math.round(soc * 10) / 10,
      earliest_ready_at: iso(now + hours * 3600_000),
      advice,
    },
  }
}
