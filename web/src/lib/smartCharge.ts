import type { AutomationState, RateKind, SmartCharge, SmartChargeAutomation, SmartChargePlan } from '@/api/types'

export const KIND_LABEL: Record<RateKind, string> = { free: 'Free', cheap: 'Cheap', regular: 'Regular' }

/** Rate background (light) and planned-window fill (solid) per kind. */
export const KIND_BG: Record<RateKind, string> = { free: 'bg-ok/15', cheap: 'bg-accent/12', regular: 'bg-sunken' }
export const KIND_FILL: Record<RateKind, string> = { free: 'bg-ok', cheap: 'bg-accent', regular: 'bg-fg/45' }

export interface Positioned<T> {
  item: T
  left: number // %
  width: number // %
}

/** Places spans on a [from, to] bar (percentages, clipped, empty ones dropped). */
export function positionSpans<T extends { start: string; end: string }>(spans: T[], from: number, to: number): Positioned<T>[] {
  const span = Math.max(1, to - from)
  const out: Positioned<T>[] = []
  for (const s of spans) {
    const a = Math.max(from, Date.parse(s.start))
    const b = Math.min(to, Date.parse(s.end))
    if (!(b > a)) continue
    out.push({ item: s, left: ((a - from) / span) * 100, width: ((b - a) / span) * 100 })
  }
  return out
}

/** "Fri 21:00" in `timeZone` (the departure plan's zone). */
export function dayTime(iso: string | number | Date, timeZone?: string): string {
  const d = new Date(iso)
  try {
    return new Intl.DateTimeFormat('en-GB', { weekday: 'short', hour: '2-digit', minute: '2-digit', hourCycle: 'h23', timeZone }).format(d).replace(',', '')
  } catch {
    return new Intl.DateTimeFormat('en-GB', { weekday: 'short', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(d).replace(',', '')
  }
}

/** "21:00" in `timeZone`. */
export function hm(iso: string | number | Date, timeZone?: string): string {
  const d = new Date(iso)
  try {
    return new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23', timeZone }).format(d)
  } catch {
    return new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(d)
  }
}

/** "Fri 21:00 – Sat 02:00", dropping the second weekday when it is the same day. */
export function windowLabel(start: string, end: string, timeZone?: string): string {
  const a = dayTime(start, timeZone)
  const b = dayTime(end, timeZone)
  return a.slice(0, 3) === b.slice(0, 3) ? `${a} – ${b.slice(4)}` : `${a} – ${b}`
}

export const POWER_SOURCE: Record<SmartChargePlan['power_source'], string> = {
  live: 'live charging power',
  last_session: 'last session here',
  default: 'default power',
}

export function hasPlan(s: SmartCharge | undefined): s is SmartCharge & { plan: SmartChargePlan } {
  return !!s && s.plan != null && (s.status === 'planned' || s.status === 'ready')
}

const STATE_COPY: Record<AutomationState, string> = {
  inactive: 'Off',
  paused: 'Paused',
  waiting: 'Waiting for the next window',
  charging: 'Charging in a planned window',
  done: 'Target reached',
  blocked: 'Waiting',
  backoff: 'Retrying',
  failed: 'Stopped after repeated failures',
}

/** One line for the persistent automation indicator. */
export function automationLine(a: SmartChargeAutomation, plan: SmartChargePlan | null): string {
  if (a.state === 'waiting' && plan?.start_at && Date.parse(plan.start_at) > Date.parse(plan.computed_at)) {
    return `Starts charging at ${dayTime(plan.start_at, plan.timezone)}`
  }
  const base = STATE_COPY[a.state]
  return a.message ? `${base} · ${a.message}` : base
}

/** Whether the automation needs attention (shown in warning colours). */
export function automationTone(a: SmartChargeAutomation): 'ok' | 'warn' | 'danger' | 'neutral' {
  if (a.state === 'failed') return 'danger'
  if (a.state === 'backoff' || a.state === 'blocked') return 'warn'
  if (a.state === 'paused') return 'neutral'
  return 'ok'
}

/** The indicator is shown whenever automation is switched on (active or paused). */
export function showIndicator(s: SmartCharge | undefined): boolean {
  return !!s && s.automation.available && s.settings.enabled && s.settings.automation
}
