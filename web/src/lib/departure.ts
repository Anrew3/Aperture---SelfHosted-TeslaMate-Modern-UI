import type { DeparturePlan, LiveState } from '@/api/types'

/** Parse "HH:MM" → minutes since midnight (null when invalid). */
export function parseHHMM(t: string): number | null {
  const m = /^(\d{1,2}):(\d{2})$/.exec(t)
  if (!m) return null
  const h = Number(m[1])
  const mi = Number(m[2])
  if (h > 23 || mi > 59) return null
  return h * 60 + mi
}

/** Wall-clock parts of `d` in IANA `tz`. */
function zonedParts(d: Date, tz: string): { y: number; mo: number; da: number; h: number; mi: number; wd: number } {
  let f: Intl.DateTimeFormat
  try {
    f = new Intl.DateTimeFormat('en-US', { timeZone: tz, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', weekday: 'short' })
  } catch {
    f = new Intl.DateTimeFormat('en-US', { hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', weekday: 'short' })
  }
  const p = Object.fromEntries(f.formatToParts(d).map((x) => [x.type, x.value]))
  const wd = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'].indexOf(p.weekday)
  return { y: +p.year, mo: +p.month, da: +p.day, h: +p.hour % 24, mi: +p.minute, wd }
}

/**
 * Next departure instant for a plan, as a UTC Date. Walks forward day by day
 * (up to 8) in the plan's timezone and picks the first matching weekday whose
 * HH:MM is still in the future. Empty `days` = next occurrence of HH:MM.
 */
export function nextDeparture(plan: Pick<DeparturePlan, 'time' | 'days' | 'timezone'>, now = new Date()): Date | null {
  const mins = parseHHMM(plan.time)
  if (mins == null) return null
  const tz = plan.timezone || 'UTC'
  for (let i = 0; i < 8; i++) {
    // Probe a time on day i; compute its wall-clock date in tz.
    const probe = new Date(now.getTime() + i * 86400000)
    const z = zonedParts(probe, tz)
    if (plan.days.length && !plan.days.includes(z.wd)) continue
    // Offset between tz wall clock and UTC at probe.
    const wallAsUtc = Date.UTC(z.y, z.mo - 1, z.da, z.h, z.mi)
    const offset = wallAsUtc - Math.floor(probe.getTime() / 60000) * 60000
    const candidate = new Date(Date.UTC(z.y, z.mo - 1, z.da, Math.floor(mins / 60), mins % 60) - offset)
    if (candidate.getTime() > now.getTime()) return candidate
  }
  return null
}

export type Verdict =
  | { kind: 'unknown'; reason: string }
  | { kind: 'ready'; target: number; readyAt: Date | null }
  | { kind: 'short'; target: number; socAtDeparture: number; readyAt: Date | null; advice: 'plug_in' | 'raise_power' }

export interface Readiness {
  departure: Date | null
  target: number | null
  kwhNeeded: number | null
  /** estimated time target SoC is reached (null if not charging / unknown) */
  readyAt: Date | null
  verdict: Verdict
}

/**
 * Readiness per docs/API.md:
 * kwh_needed = max(0, target − battery_level)/100 × capacity;
 * eta = now + kwh_needed / charger_power (or time_to_full_charge when target == limit).
 */
export function readiness(
  plan: Pick<DeparturePlan, 'time' | 'days' | 'timezone' | 'target_soc'>,
  live: Pick<LiveState, 'battery_level' | 'charge_limit_soc' | 'charger_power' | 'time_to_full_charge' | 'plugged_in' | 'state'> | undefined,
  capacityKwh: number | null | undefined,
  now = new Date(),
): Readiness {
  const departure = nextDeparture(plan, now)
  const target = plan.target_soc ?? live?.charge_limit_soc ?? null
  const soc = live?.battery_level ?? null
  if (!departure) return { departure, target, kwhNeeded: null, readyAt: null, verdict: { kind: 'unknown', reason: 'No upcoming departure' } }
  if (target == null || soc == null) return { departure, target, kwhNeeded: null, readyAt: null, verdict: { kind: 'unknown', reason: 'Waiting for battery data' } }
  if (soc >= target) return { departure, target, kwhNeeded: 0, readyAt: now, verdict: { kind: 'ready', target, readyAt: now } }
  if (!capacityKwh) return { departure, target, kwhNeeded: null, readyAt: null, verdict: { kind: 'unknown', reason: 'Battery capacity unknown' } }

  const kwhNeeded = (Math.max(0, target - soc) / 100) * capacityKwh
  const power = live?.charger_power ?? 0
  const charging = power > 0.1
  let readyAt: Date | null = null
  if (charging) {
    const useTtf = live?.charge_limit_soc != null && target === live.charge_limit_soc && live.time_to_full_charge != null && live.time_to_full_charge > 0
    const hours = useTtf ? live!.time_to_full_charge! : kwhNeeded / power
    readyAt = new Date(now.getTime() + hours * 3600_000)
  }
  if (readyAt && readyAt.getTime() <= departure.getTime()) return { departure, target, kwhNeeded, readyAt, verdict: { kind: 'ready', target, readyAt } }

  const hoursLeft = Math.max(0, (departure.getTime() - now.getTime()) / 3600_000)
  const gainedKwh = charging ? power * hoursLeft : 0
  const socAtDeparture = Math.min(target, soc + (gainedKwh / capacityKwh) * 100)
  return {
    departure,
    target,
    kwhNeeded,
    readyAt,
    verdict: { kind: 'short', target, socAtDeparture, readyAt, advice: charging ? 'raise_power' : 'plug_in' },
  }
}

export const WEEKDAYS = ['S', 'M', 'T', 'W', 'T', 'F', 'S']

export function browserTimezone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
  } catch {
    return 'UTC'
  }
}
