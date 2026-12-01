import { describe, expect, it } from 'vitest'
import { countdown, countdownHuman, duration, fmt, money, moneyPerKwh, num, relative } from './format'
import type { Units } from './units'

const metric: Units = { length: 'km', temp: 'C', preferredRange: 'rated', currency: 'USD' }
const imperial: Units = { length: 'mi', temp: 'F', preferredRange: 'rated', currency: 'USD' }

describe('format', () => {
  it('formats numbers and nulls', () => {
    expect(num(null)).toBe('—')
    expect(num(Number.NaN)).toBe('—')
    expect(num(1234.567, 1, 'en-US')).toBe('1,234.6')
  })
  it('formats money via Intl, tolerating bad currency codes', () => {
    expect(money(12.5, 'USD', { locale: 'en-US' })).toBe('$12.50')
    expect(money(12.5, 'EUR', { locale: 'de-DE' })).toMatch(/12,50\s€/)
    expect(money(null, 'USD')).toBe('—')
    expect(money(3, 'NOT_A_CODE', { locale: 'en-US' })).toBe('3')
    expect(moneyPerKwh(0.2834, 'USD', 'en-US')).toBe('$0.283/kWh')
  })
  it('formats durations', () => {
    expect(duration(45)).toBe('45 min')
    expect(duration(60)).toBe('1 h')
    expect(duration(83)).toBe('1 h 23 min')
    expect(duration(60 * 27)).toBe('1 d 3 h')
    expect(duration(null)).toBe('—')
  })
  it('formats human countdowns', () => {
    expect(countdownHuman(42 * 60)).toBe('42 min')
    expect(countdownHuman(65 * 60)).toBe('1 h 05 min')
    expect(countdownHuman(16 * 3600 + 39 * 60)).toBe('16 h 39 min')
    expect(countdownHuman(20)).toBe('1 min')
    expect(countdownHuman(0)).toBe('0 min')
  })
  it('formats countdowns', () => {
    expect(countdown(65)).toBe('1:05')
    expect(countdown(3909)).toBe('1:05:09')
    expect(countdown(-5)).toBe('0:00')
  })
  it('converts units in fmt helpers', () => {
    expect(fmt.dist(100, metric)).toBe('100 km')
    expect(fmt.dist(100, imperial)).toBe('62 mi')
    expect(fmt.temp(20, imperial, 0)).toBe('68°F')
    expect(fmt.eff(150, imperial)).toBe('241 Wh/mi')
    expect(fmt.pct(null)).toBe('—')
  })
  it('formats relative time', () => {
    const now = Date.UTC(2026, 0, 1, 12)
    expect(relative(now - 5 * 60_000, now, 'en')).toBe('5 minutes ago')
    expect(relative(now + 2 * 3600_000, now, 'en')).toBe('in 2 hours')
  })
})
