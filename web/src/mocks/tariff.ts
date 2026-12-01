/**
 * Mock time-of-use pricing (dev:mock only). Minute resolution in the schedule's
 * time zone via Intl; energy is spread evenly over the session (AC sessions
 * charge at near-constant power). The real, sample-exact maths is in Rust.
 */
import type { CostBreakdown, CostSegment, RateSchedule } from '@/api/types'
import { DAY_MIN, rateAt, ruleAt } from '@/lib/tariff'

const fmtCache = new Map<string, Intl.DateTimeFormat>()
const WD: Record<string, number> = { Mon: 0, Tue: 1, Wed: 2, Thu: 3, Fri: 4, Sat: 5, Sun: 6 }

/** Local week minute (Mon 00:00 = 0) and month (1..12) of `t` in `tz`. */
export function localWeekMinute(t: number, tz: string): { minute: number; month: number; hour: number } {
  let f = fmtCache.get(tz)
  if (!f) {
    f = new Intl.DateTimeFormat('en-US', { timeZone: tz, weekday: 'short', hour: '2-digit', minute: '2-digit', month: 'numeric', hourCycle: 'h23' })
    fmtCache.set(tz, f)
  }
  const p = Object.fromEntries(f.formatToParts(new Date(t)).map((x) => [x.type, x.value]))
  const hour = Number(p.hour) % 24
  return { minute: WD[p.weekday] * DAY_MIN + hour * 60 + Number(p.minute), month: Number(p.month), hour }
}

const r4 = (v: number) => Math.round(v * 1e4) / 1e4
const r2 = (v: number) => Math.round(v * 100) / 100

export function priceSession(
  s: RateSchedule,
  c: { start_date: string; end_date: string | null; energy_added_kwh: number | null; energy_used_kwh: number | null; fast_charger_brand: string | null },
  freeSupercharging: boolean,
): CostBreakdown {
  const billed = c.energy_used_kwh != null || c.energy_added_kwh != null ? Math.max(c.energy_used_kwh ?? 0, c.energy_added_kwh ?? 0) : null
  if (freeSupercharging && c.fast_charger_brand === 'Tesla') {
    return { total: 0, session_fee: null, free_supercharging: true, energy_kwh: billed, segments: [] }
  }
  const a = Date.parse(c.start_date)
  const b = Math.max(a + 60_000, Date.parse(c.end_date ?? c.start_date))
  const minutes = Math.round((b - a) / 60_000)
  const segs: (CostSegment & { _rule: number | null })[] = []
  for (let i = 0; i < minutes; i++) {
    const t = a + i * 60_000
    const { minute, month } = localWeekMinute(t, s.timezone)
    const rule = ruleAt(s, minute, month)
    const last = segs[segs.length - 1]
    if (last && last._rule === rule) {
      last.end = new Date(t + 60_000).toISOString()
      last.minutes += 1
    } else {
      segs.push({ _rule: rule, start: new Date(t).toISOString(), end: new Date(t + 60_000).toISOString(), rate: rateAt(s, minute, month), rule: rule == null ? null : s.rules[rule].name, energy_kwh: 0, minutes: 1, cost: 0 })
    }
  }
  let sum = 0
  for (const g of segs) {
    g.energy_kwh = r4(((billed ?? 0) * g.minutes) / minutes)
    g.cost = r4(g.rate.type === 'free' ? 0 : g.rate.type === 'per_kwh' ? g.rate.price * g.energy_kwh : g.rate.price * g.minutes)
    sum += g.cost
  }
  const fee = s.session_fee && s.session_fee > 0 ? s.session_fee : null
  const unknown = billed == null && segs.some((g) => g.rate.type === 'per_kwh')
  return {
    total: unknown ? null : r2(sum + (fee ?? 0)),
    session_fee: fee,
    free_supercharging: false,
    energy_kwh: billed,
    segments: segs.map(({ _rule: _r, ...g }) => g),
  }
}
