import { describe, expect, it } from 'vitest'
import type { RateSchedule } from '@/api/types'
import {
  DAY_MIN,
  WEEK_MIN,
  buildPreset,
  fmtHHMM,
  hoursByRate,
  isAlwaysFree,
  matchPreset,
  moveEdge,
  newRule,
  parseHHMM,
  pricingMode,
  rateAt,
  ruleMinutes,
  rulePieces,
  ruleRangeText,
  toWeekTime,
  validateSchedule,
  weekMinute,
  weekSegments,
  weekSummary,
} from './tariff'

const TZ = 'America/Los_Angeles'
const at = (day: number, h: number, m = 0) => day * DAY_MIN + h * 60 + m // day 0 = Mon

describe('weekly clock', () => {
  it('parses and formats times', () => {
    expect(parseHHMM('21:00')).toBe(1260)
    expect(parseHHMM('24:00')).toBeNull()
    expect(parseHHMM('7:00')).toBeNull()
    expect(fmtHHMM(1260)).toBe('21:00')
    expect(weekMinute({ day: 'fri', time: '21:00' })).toBe(at(4, 21))
    expect(toWeekTime(WEEK_MIN)).toEqual({ day: 'mon', time: '00:00' })
    expect(toWeekTime(at(6, 23, 45))).toEqual({ day: 'sun', time: '23:45' })
  })
})

describe('presets', () => {
  it('free weekends: Fri 21:00 → Sun 21:00 is 48 h free', () => {
    const s = buildPreset('free_weekends', { timezone: TZ, price: 0.31 })
    expect(s.rules).toHaveLength(1)
    expect(ruleMinutes(s.rules[0])).toBe(48 * 60)
    expect(rateAt(s, at(4, 20, 59))).toEqual({ type: 'per_kwh', price: 0.31 })
    expect(rateAt(s, at(4, 21))).toEqual({ type: 'free' })
    expect(rateAt(s, at(6, 20, 59))).toEqual({ type: 'free' })
    expect(rateAt(s, at(6, 21))).toEqual({ type: 'per_kwh', price: 0.31 })
    expect(weekSummary(s, 'USD')).toBe('free 48 h, $0.31/kWh otherwise')
    expect(matchPreset(s)).toBe('free_weekends')
  })

  it('free nights: seven daily rules that wrap midnight (and the week)', () => {
    const s = buildPreset('free_nights', { timezone: TZ, price: 0.4 })
    expect(s.rules).toHaveLength(7)
    expect(s.rules[6].start).toEqual({ day: 'sun', time: '21:00' })
    expect(s.rules[6].end).toEqual({ day: 'mon', time: '07:00' })
    expect(rateAt(s, at(0, 3))).toEqual({ type: 'free' }) // Monday 03:00, from Sunday's rule
    expect(rateAt(s, at(2, 12))).toEqual({ type: 'per_kwh', price: 0.4 })
    expect(hoursByRate(s)).toEqual([
      { rate: { type: 'per_kwh', price: 0.4 }, hours: 98 },
      { rate: { type: 'free' }, hours: 70 },
    ])
    expect(matchPreset(s)).toBe('free_nights')
  })

  it('always free, off-peak and per-minute', () => {
    const free = buildPreset('always_free', { timezone: TZ, price: 0.31 })
    expect(isAlwaysFree(free)).toBe(true)
    expect(weekSummary(free, 'USD')).toBe('free all week')
    const off = buildPreset('off_peak', { timezone: TZ, price: 0.3, offPeakPrice: 0.12 })
    expect(weekSummary(off, 'USD')).toBe('$0.12/kWh 56 h, $0.30/kWh otherwise')
    expect(buildPreset('off_peak', { timezone: TZ, price: 0.3 }).rules[0].rate).toEqual({ type: 'per_kwh', price: 0.15 })
    const pm = buildPreset('per_minute', { timezone: TZ, price: 0.3, minutePrice: 0.2 })
    expect(weekSummary(pm, 'USD')).toBe('$0.20/min all week')
    for (const s of [free, off, pm]) expect(validateSchedule(s)).toBeNull()
  })
})

describe('rules', () => {
  const base: RateSchedule = { timezone: TZ, default: { type: 'per_kwh', price: 0.3 }, rules: [], session_fee: null }

  it('priority wins, ties go to the earlier rule', () => {
    const s: RateSchedule = {
      ...base,
      rules: [
        { ...newRule(at(0, 0), at(0, 6), { type: 'per_kwh', price: 0.1 }, 'Night'), priority: 0 },
        { ...newRule(at(0, 2), at(0, 3), { type: 'free' }, 'Boost'), priority: 5 },
        { ...newRule(at(0, 0), at(0, 6), { type: 'per_kwh', price: 0.2 }, 'Tie'), priority: 0 },
      ],
    }
    expect(rateAt(s, at(0, 1))).toEqual({ type: 'per_kwh', price: 0.1 })
    expect(rateAt(s, at(0, 2, 30))).toEqual({ type: 'free' })
  })

  it('months filter', () => {
    const s: RateSchedule = { ...base, rules: [{ ...newRule(at(0, 16), at(0, 21), { type: 'per_kwh', price: 0.6 }, 'Summer'), months: [6, 7, 8] }] }
    expect(rateAt(s, at(0, 17), 7)).toEqual({ type: 'per_kwh', price: 0.6 })
    expect(rateAt(s, at(0, 17), 11)).toEqual({ type: 'per_kwh', price: 0.3 })
    expect(validateSchedule({ ...s, rules: [{ ...s.rules[0], months: [] }] })).toMatch(/month/)
  })

  it('splits rules into day pieces for the timeline', () => {
    const fw = buildPreset('free_weekends', { timezone: TZ, price: 0.31 }).rules[0]
    expect(rulePieces(fw)).toEqual([
      { day: 4, from: 1260, to: 1440, isStart: true, isEnd: false },
      { day: 5, from: 0, to: 1440, isStart: false, isEnd: false },
      { day: 6, from: 0, to: 1260, isStart: false, isEnd: true },
    ])
    const sunNight = newRule(at(6, 23), at(0, 7), { type: 'free' }, 'x')
    expect(rulePieces(sunNight).map((p) => p.day)).toEqual([6, 0])
    expect(ruleRangeText(fw)).toBe('Fri 21:00 → Sun 21:00')
  })

  it('moves edges with snapping and never to zero length', () => {
    const r = newRule(at(4, 21), at(6, 21), { type: 'free' }, 'Free weekend')
    expect(moveEdge(r, 'end', at(6, 22, 7)).end).toEqual({ day: 'sun', time: '22:00' })
    expect(moveEdge(r, 'start', at(6, 21))).toBe(r)
  })

  it('week segments merge and cover the week', () => {
    const s = buildPreset('free_weekends', { timezone: TZ, price: 0.31 })
    const segs = weekSegments(s)
    expect(segs.map((g) => [g.start, g.end, g.rule])).toEqual([
      [0, at(4, 21), null],
      [at(4, 21), at(6, 21), 0],
      [at(6, 21), WEEK_MIN, null],
    ])
  })

  it('validates like the server', () => {
    expect(validateSchedule(base)).toBeNull()
    expect(validateSchedule({ ...base, timezone: ' ' })).toBeTruthy()
    expect(validateSchedule({ ...base, default: { type: 'per_kwh', price: -1 } })).toBeTruthy()
    expect(validateSchedule({ ...base, rules: [{ ...newRule(0, 60, { type: 'free' }, ''), name: '  ' }] })).toMatch(/name/)
  })

  it('pricing mode from a tariff', () => {
    expect(pricingMode(null)).toBe('flat')
    const t = { geofence_id: 1, enabled: true, schedule: buildPreset('always_free', { timezone: TZ, price: 0.3 }), updated_at: '', enabled_at: null, saved_flat: null }
    expect(pricingMode(t)).toBe('free')
    expect(pricingMode({ ...t, schedule: buildPreset('free_weekends', { timezone: TZ, price: 0.3 }) })).toBe('schedule')
    expect(pricingMode({ ...t, enabled: false })).toBe('flat')
  })
})
