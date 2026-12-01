/**
 * Time-of-use schedules on the weekly clock (mirrors backend/src/tariff/schedule.rs
 * for the editor and its live preview). The editor works in local wall-clock
 * minutes of the week (Mon 00:00 = 0 … Sun 23:59 = 10079); DST-exact pricing
 * happens on the server.
 */
import type { GeofenceTariff, Rate, RateRule, RateSchedule, WeekTime, Weekday } from '@/api/types'
import { money } from './format'

export const DAYS: Weekday[] = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun']
export const DAY_LABELS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun']
export const MONTH_LABELS = ['J', 'F', 'M', 'A', 'M', 'J', 'J', 'A', 'S', 'O', 'N', 'D']
export const DAY_MIN = 1440
export const WEEK_MIN = 7 * DAY_MIN
export const SNAP_MIN = 15
export const MAX_RULES = 64

export type PricingMode = 'flat' | 'schedule' | 'free'

// ------------------------------------------------------------------ time

export function parseHHMM(s: string): number | null {
  const m = /^(\d{2}):(\d{2})$/.exec(s)
  if (!m) return null
  const h = Number(m[1])
  const mi = Number(m[2])
  return h < 24 && mi < 60 ? h * 60 + mi : null
}

export function fmtHHMM(minOfDay: number): string {
  const m = ((Math.round(minOfDay) % DAY_MIN) + DAY_MIN) % DAY_MIN
  return `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`
}

export function weekMinute(w: WeekTime): number {
  return DAYS.indexOf(w.day) * DAY_MIN + (parseHHMM(w.time) ?? 0)
}

export function toWeekTime(m: number): WeekTime {
  const x = ((Math.round(m) % WEEK_MIN) + WEEK_MIN) % WEEK_MIN
  return { day: DAYS[Math.floor(x / DAY_MIN)], time: fmtHHMM(x % DAY_MIN) }
}

export const snap = (m: number, step = SNAP_MIN) => Math.round(m / step) * step

/** Monday-based day index (0 = Mon) of a JS Date's local day. */
export const mondayIndex = (d: Date) => (d.getDay() + 6) % 7

// ----------------------------------------------------------------- rules

/** Length on the weekly clock in minutes (end ≤ start wraps; end == start = whole week). */
export function ruleMinutes(r: Pick<RateRule, 'start' | 'end'>): number {
  const s = weekMinute(r.start)
  const e = weekMinute(r.end)
  return e > s ? e - s : WEEK_MIN - s + e
}

export function ruleMatches(r: RateRule, m: number, month?: number): boolean {
  if (month != null && r.months && !r.months.includes(month)) return false
  const s = weekMinute(r.start)
  const e = weekMinute(r.end)
  if (s < e) return s <= m && m < e
  if (s > e) return m >= s || m < e
  return true
}

/** Index of the rule in force at week minute `m` (null = default). Highest priority wins, ties → earlier. */
export function ruleAt(s: RateSchedule, m: number, month?: number): number | null {
  let best: number | null = null
  s.rules.forEach((r, i) => {
    if (ruleMatches(r, m, month) && (best == null || r.priority > s.rules[best].priority)) best = i
  })
  return best
}

export function rateAt(s: RateSchedule, m: number, month?: number): Rate {
  const i = ruleAt(s, m, month)
  return i == null ? s.default : s.rules[i].rate
}

export interface WeekSegment {
  start: number
  end: number
  rule: number | null
  rate: Rate
}

/** The week [0, WEEK_MIN) split where the rule in force changes. */
export function weekSegments(s: RateSchedule, month?: number): WeekSegment[] {
  const cuts = new Set<number>([0, WEEK_MIN])
  for (const r of s.rules) {
    cuts.add(weekMinute(r.start))
    cuts.add(weekMinute(r.end))
  }
  const pts = [...cuts].sort((a, b) => a - b)
  const out: WeekSegment[] = []
  for (let i = 0; i + 1 < pts.length; i++) {
    const [a, b] = [pts[i], pts[i + 1]]
    if (b <= a) continue
    const rule = ruleAt(s, a, month)
    const last = out[out.length - 1]
    if (last && last.rule === rule) last.end = b
    else out.push({ start: a, end: b, rule, rate: rule == null ? s.default : s.rules[rule].rate })
  }
  return out
}

/** The pieces of a rule per day row: `[from, to)` minutes of day (to ≤ 1440). */
export function rulePieces(r: Pick<RateRule, 'start' | 'end'>): { day: number; from: number; to: number; isStart: boolean; isEnd: boolean }[] {
  const s = weekMinute(r.start)
  const len = ruleMinutes(r)
  const out: { day: number; from: number; to: number; isStart: boolean; isEnd: boolean }[] = []
  let at = s
  let left = len
  while (left > 0) {
    const day = Math.floor((at % WEEK_MIN) / DAY_MIN)
    const from = at % DAY_MIN
    const take = Math.min(left, DAY_MIN - from)
    out.push({ day, from, to: from + take, isStart: at === s, isEnd: take === left && len < WEEK_MIN })
    at = (at + take) % WEEK_MIN
    left -= take
  }
  return out
}

// ----------------------------------------------------------------- rates

export function rateEquals(a: Rate, b: Rate): boolean {
  if (a.type !== b.type) return false
  if (a.type === 'free' || b.type === 'free') return true
  return Math.abs(a.price - b.price) < 1e-9
}

export function rateLabel(r: Rate, currency: string): string {
  if (r.type === 'free') return 'Free'
  return `${money(r.price, currency, { digits: 2 })}/${r.type === 'per_kwh' ? 'kWh' : 'min'}`
}

/** Hours per distinct rate in a week, most hours first. */
export function hoursByRate(s: RateSchedule, month?: number): { rate: Rate; hours: number }[] {
  const out: { rate: Rate; hours: number }[] = []
  for (const g of weekSegments(s, month)) {
    const h = (g.end - g.start) / 60
    const x = out.find((o) => rateEquals(o.rate, g.rate))
    if (x) x.hours += h
    else out.push({ rate: g.rate, hours: h })
  }
  return out.sort((a, b) => b.hours - a.hours)
}

const hoursText = (h: number) => (Math.abs(h - Math.round(h)) < 0.01 ? `${Math.round(h)} h` : `${h.toFixed(1)} h`)

/** "free 48 h, $0.31/kWh otherwise" (for "This week: …"). */
export function weekSummary(s: RateSchedule, currency: string, month?: number): string {
  const h = hoursByRate(s, month)
  if (!h.length) return ''
  const label = (r: Rate) => (r.type === 'free' ? 'free' : rateLabel(r, currency))
  if (h.length === 1) return `${label(h[0].rate)} all week`
  const [main, ...rest] = h
  return `${rest.map((x) => `${label(x.rate)} ${hoursText(x.hours)}`).join(', ')}, ${label(main.rate)} otherwise`
}

/** Fill colour of a rate block (free = green, per kWh = blue by price, per minute = orange). */
export function rateColor(r: Rate, maxKwhPrice: number): string {
  if (r.type === 'free') return 'color-mix(in srgb, var(--ok) 78%, white)'
  if (r.type === 'per_minute') return 'color-mix(in srgb, var(--dc) 70%, white)'
  const t = maxKwhPrice > 0 ? Math.min(1, r.price / maxKwhPrice) : 1
  return `color-mix(in srgb, var(--accent) ${Math.round(35 + 55 * t)}%, white)`
}

export function maxKwhPrice(s: RateSchedule): number {
  return Math.max(0, ...[s.default, ...s.rules.map((r) => r.rate)].map((r) => (r.type === 'per_kwh' ? r.price : 0)))
}

// ------------------------------------------------------------ validation

/** Mirrors `RateSchedule::validate`; null when valid. */
export function validateSchedule(s: RateSchedule): string | null {
  if (!s.timezone.trim()) return 'Choose a time zone'
  const badRate = (r: Rate) => r.type !== 'free' && !(Number.isFinite(r.price) && r.price >= 0 && r.price < 100000)
  if (badRate(s.default)) return 'Enter a valid price for the default rate'
  if (s.rules.length > MAX_RULES) return `At most ${MAX_RULES} rules`
  if (s.session_fee != null && !(Number.isFinite(s.session_fee) && s.session_fee >= 0)) return 'Session fee must be ≥ 0'
  for (const [i, r] of s.rules.entries()) {
    const n = r.name.trim().length
    if (n === 0 || n > 60) return `Rule ${i + 1}: name must be 1–60 characters`
    if (badRate(r.rate)) return `Rule ${i + 1}: enter a valid price`
    if (r.months && (r.months.length === 0 || r.months.some((m) => m < 1 || m > 12))) return `Rule ${i + 1}: pick at least one month`
    if (parseHHMM(r.start.time) == null || parseHHMM(r.end.time) == null) return `Rule ${i + 1}: times must be HH:MM`
  }
  return null
}

export function isAlwaysFree(s: RateSchedule): boolean {
  return s.default.type === 'free' && s.rules.every((r) => r.rate.type === 'free') && !(s.session_fee && s.session_fee > 0)
}

export function pricingMode(t: GeofenceTariff | null | undefined): PricingMode {
  if (!t?.enabled) return 'flat'
  return isAlwaysFree(t.schedule) ? 'free' : 'schedule'
}

// --------------------------------------------------------------- presets

export type PresetId = 'free_weekends' | 'free_nights' | 'always_free' | 'off_peak' | 'per_minute'

export interface PresetOptions {
  timezone: string
  /** Normal price per kWh (default rate). */
  price: number
  /** Off-peak price per kWh. */
  offPeakPrice?: number
  /** Per-minute price. */
  minutePrice?: number
}

/** The same window every day of the week (wraps midnight when `to` <= `from`). */
export const daily = (name: string, from: string, to: string, rate: Rate): RateRule[] => {
  const wraps = (parseHHMM(to) ?? 0) <= (parseHHMM(from) ?? 0)
  return DAYS.map((d, i) => ({
    name,
    start: { day: d, time: from },
    end: { day: wraps ? DAYS[(i + 1) % 7] : d, time: to },
    months: null,
    rate,
    priority: 0,
  }))
}

export const PRESETS: { id: PresetId; label: string; hint: string }[] = [
  { id: 'free_weekends', label: 'Free weekends', hint: 'Fri 21:00 – Sun 21:00' },
  { id: 'free_nights', label: 'Free nights', hint: '21:00 – 07:00' },
  { id: 'always_free', label: 'Always free', hint: 'No cost, ever' },
  { id: 'off_peak', label: 'Off-peak discount', hint: '23:00 – 07:00' },
  { id: 'per_minute', label: 'Per-minute', hint: 'Billed by time' },
]

export function buildPreset(id: PresetId, o: PresetOptions): RateSchedule {
  const base: RateSchedule = { timezone: o.timezone, default: { type: 'per_kwh', price: o.price }, rules: [], session_fee: null }
  switch (id) {
    case 'free_weekends':
      return {
        ...base,
        rules: [{ name: 'Free weekend', start: { day: 'fri', time: '21:00' }, end: { day: 'sun', time: '21:00' }, months: null, rate: { type: 'free' }, priority: 0 }],
      }
    case 'free_nights':
      return { ...base, rules: daily('Free night', '21:00', '07:00', { type: 'free' }) }
    case 'always_free':
      return { ...base, default: { type: 'free' } }
    case 'off_peak':
      return { ...base, rules: daily('Off-peak', '23:00', '07:00', { type: 'per_kwh', price: o.offPeakPrice ?? Math.round(o.price * 50) / 100 }) }
    case 'per_minute':
      return { ...base, default: { type: 'per_minute', price: o.minutePrice ?? 0.26 } }
  }
}

/** Which preset a schedule equals (for highlighting), if any. */
export function matchPreset(s: RateSchedule): PresetId | null {
  for (const p of PRESETS) {
    const price = s.default.type === 'per_kwh' ? s.default.price : 0.31
    const off = s.rules[0]?.rate.type === 'per_kwh' ? s.rules[0].rate.price : undefined
    const minute = s.default.type === 'per_minute' ? s.default.price : undefined
    const b = buildPreset(p.id, { timezone: s.timezone, price, offPeakPrice: off, minutePrice: minute })
    if (JSON.stringify({ ...b, session_fee: null }) === JSON.stringify({ ...s, session_fee: null })) return p.id
  }
  return null
}

// --------------------------------------------------------------- editing

/** A new rule covering `[from, to)` minutes of the week (to may equal WEEK_MIN). */
export function newRule(from: number, to: number, rate: Rate, name: string): RateRule {
  return { name, start: toWeekTime(from), end: toWeekTime(to), months: null, rate, priority: 0 }
}

/** Moves one edge of a rule to week minute `m` (snapped); refuses zero-length rules. */
export function moveEdge(r: RateRule, edge: 'start' | 'end', m: number): RateRule {
  const w = toWeekTime(snap(m))
  const next = { ...r, [edge]: w }
  return weekMinute(next.start) === weekMinute(next.end) ? r : next
}

/** Short "Fri 21:00 → Sun 21:00" text. */
export function ruleRangeText(r: Pick<RateRule, 'start' | 'end'>): string {
  const d = (w: WeekTime) => DAY_LABELS[DAYS.indexOf(w.day)]
  return `${d(r.start)} ${r.start.time} → ${d(r.end)} ${r.end.time}`
}

export function browserTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
  } catch {
    return 'UTC'
  }
}
