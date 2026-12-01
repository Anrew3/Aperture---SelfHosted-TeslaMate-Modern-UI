import { describe, expect, it } from 'vitest'
import { nextDeparture, parseHHMM, readiness } from './departure'

const base = { battery_level: 50, charge_limit_soc: 80, charger_power: 0, time_to_full_charge: null, plugged_in: true, state: 'online' as const }

describe('departure planner', () => {
  it('parses HH:MM', () => {
    expect(parseHHMM('07:30')).toBe(450)
    expect(parseHHMM('24:00')).toBeNull()
    expect(parseHHMM('7:5')).toBeNull()
  })
  it('finds the next matching weekday in a timezone', () => {
    // Monday 2026-11-30 10:00Z; plan 08:00 UTC weekdays → Tuesday 08:00Z
    const now = new Date('2026-11-30T10:00:00Z')
    expect(nextDeparture({ time: '08:00', days: [1, 2, 3, 4, 5], timezone: 'UTC' }, now)?.toISOString()).toBe('2026-12-01T08:00:00.000Z')
    // same day later
    expect(nextDeparture({ time: '18:00', days: [], timezone: 'UTC' }, now)?.toISOString()).toBe('2026-11-30T18:00:00.000Z')
    // Saturday only → 2026-12-05
    expect(nextDeparture({ time: '09:00', days: [6], timezone: 'UTC' }, now)?.toISOString()).toBe('2026-12-05T09:00:00.000Z')
    // America/Los_Angeles (UTC-8 in winter): 07:30 local = 15:30Z
    expect(nextDeparture({ time: '07:30', days: [], timezone: 'America/Los_Angeles' }, now)?.toISOString()).toBe('2026-11-30T15:30:00.000Z')
  })
  it('is ready when SoC already at target', () => {
    const now = new Date('2026-11-30T10:00:00Z')
    const r = readiness({ time: '18:00', days: [], timezone: 'UTC', target_soc: 40 }, base, 75, now)
    expect(r.verdict.kind).toBe('ready')
  })
  it('computes eta from kwh_needed / charger_power', () => {
    const now = new Date('2026-11-30T10:00:00Z')
    // 30% of 75 kWh = 22.5 kWh @ 11 kW ≈ 2.045 h → ready ≈ 12:03Z, before 18:00
    const r = readiness({ time: '18:00', days: [], timezone: 'UTC', target_soc: null }, { ...base, charger_power: 11 }, 75, now)
    expect(r.kwhNeeded).toBeCloseTo(22.5)
    expect(r.verdict.kind).toBe('ready')
    expect(r.readyAt!.getTime() - now.getTime()).toBeCloseTo((22.5 / 11) * 3600_000, -3)
  })
  it('uses time_to_full_charge when target equals the limit', () => {
    const now = new Date('2026-11-30T10:00:00Z')
    const r = readiness({ time: '18:00', days: [], timezone: 'UTC', target_soc: 80 }, { ...base, charger_power: 11, time_to_full_charge: 3 }, 75, now)
    expect(r.readyAt?.toISOString()).toBe('2026-11-30T13:00:00.000Z')
  })
  it('reports shortfall and advice', () => {
    const now = new Date('2026-11-30T10:00:00Z')
    const notPlugged = readiness({ time: '11:00', days: [], timezone: 'UTC', target_soc: 90 }, base, 75, now)
    expect(notPlugged.verdict).toMatchObject({ kind: 'short', advice: 'plug_in', socAtDeparture: 50 })
    const slow = readiness({ time: '11:00', days: [], timezone: 'UTC', target_soc: 90 }, { ...base, charger_power: 7.5 }, 75, now)
    // 1 h × 7.5 kW = 7.5 kWh = +10%
    expect(slow.verdict).toMatchObject({ kind: 'short', advice: 'raise_power' })
    if (slow.verdict.kind === 'short') expect(slow.verdict.socAtDeparture).toBeCloseTo(60)
  })
  it('is unknown without capacity', () => {
    const r = readiness({ time: '18:00', days: [], timezone: 'UTC', target_soc: 90 }, base, null, new Date('2026-11-30T10:00:00Z'))
    expect(r.verdict.kind).toBe('unknown')
  })
})
