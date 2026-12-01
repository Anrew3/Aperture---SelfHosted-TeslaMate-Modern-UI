import { describe, expect, it } from 'vitest'
import type { BatteryHealth, Recall, VinDecode, WarrantyItem } from '@/api/types'
import { chemistryLabel, chemistryShort, decodeRows, efficiencyVerdict, recallFlags, timeLeft, validDeliveryDate, warrantyDistance, warrantyProgress, withNominal } from './vehicle'

const health: BatteryHealth = {
  car_id: 1, samples: 1, baseline_capacity_kwh: 75, baseline_range_at_100_km: 500, current_capacity_kwh: 75, current_range_at_100_km: 500,
  nominal_capacity_kwh: null, basis: 'estimate', health_pct: 100, degradation_pct: 0, months: [], points: [],
}

describe('battery health vs nominal', () => {
  it('uses the nominal capacity when known, like the backend', () => {
    const b = withNominal(health, 80)
    expect(b.basis).toBe('nominal')
    expect(b.nominal_capacity_kwh).toBe(80)
    expect(b.health_pct).toBe(93.8)
    expect(b.degradation_pct).toBe(6.2)
    expect(withNominal(health, 70).health_pct).toBe(100)
  })
  it('falls back to the estimate', () => {
    expect(withNominal(health, null)).toEqual(health)
    const noCurrent = withNominal({ ...health, current_capacity_kwh: null }, 80)
    expect(noCurrent.basis).toBe('estimate')
    expect(noCurrent.health_pct).toBe(100)
  })
})

describe('labels', () => {
  it('chemistry', () => {
    expect(chemistryLabel('lfp')).toMatch(/iron phosphate/)
    expect(chemistryShort('nca')).toBe('NCA')
    expect(chemistryShort('unknown')).toBe('Unknown')
  })
  it('warranty distance in the user unit', () => {
    expect(warrantyDistance(null, 'km')).toBe('Unlimited')
    expect(warrantyDistance(193121, 'mi')).toBe('120,000 mi')
    expect(warrantyDistance(160934, 'km')).toBe('161,000 km')
  })
  it('time left', () => {
    expect(timeLeft(0)).toBe('Expired')
    expect(timeLeft(1)).toBe('1 day left')
    expect(timeLeft(45)).toBe('45 days left')
    expect(timeLeft(365 * 2 + 92)).toBe('2 years 3 months left')
    expect(timeLeft(366)).toBe('1 year left')
  })
  it('efficiency verdict', () => {
    expect(efficiencyVerdict(null)).toMatch(/Not enough/)
    expect(efficiencyVerdict(92)).toBe('8% better than rated')
    expect(efficiencyVerdict(105)).toBe('Close to rated')
    expect(efficiencyVerdict(118)).toBe('18% above rated')
  })
})

describe('warranty progress', () => {
  const item: WarrantyItem = { years: 8, km: 200_000, ends_on: '2029-01-01', days_left: 1461, km_left: 150_000, active: true }
  it('by time and distance', () => {
    const p = warrantyProgress(item, '2021-01-01', 50_000)
    expect(p.timePct).toBeCloseTo(50, 0)
    expect(p.distancePct).toBe(25)
    expect(p.limitedBy).toBe('time')
    expect(warrantyProgress(item, '2021-01-01', 180_000).limitedBy).toBe('distance')
    expect(warrantyProgress({ ...item, km: null }, '2021-01-01', 50_000).distancePct).toBeNull()
    expect(warrantyProgress({ ...item, days_left: 0 }, '2021-01-01', 500_000)).toMatchObject({ timePct: 100, distancePct: 100 })
  })
})

describe('VIN decode rows', () => {
  const c = (code: string, label: string) => ({ code, label, known: label !== 'unknown' })
  const d: VinDecode = {
    valid_format: true, check_digit_ok: true, manufacturer: c('5YJ', 'Tesla, Inc. (USA)'), region: 'North America', model: c('3', 'Model 3'),
    body: c('E', '4-door sedan, left-hand drive'), restraints: c('1', 'Seat belts'), battery: c('Z', 'unknown'), chemistry_hint: 'unknown',
    drive_unit: c('B', 'Dual motor – standard'), motors: 2, model_year: null, plant: c('F', 'Fremont, California, USA'),
  }
  it('lists positions in order and keeps unknowns visible', () => {
    const rows = decodeRows(d)
    expect(rows.map((r) => r.pos)).toEqual(['1–3', '4', '5', '6', '7', '8', '10', '11'])
    expect(rows.find((r) => r.pos === '7')).toMatchObject({ value: 'unknown', known: false })
    expect(rows.find((r) => r.pos === '10')).toMatchObject({ value: 'unknown', known: false })
    // Rows never carry the VIN, only single codes.
    expect(rows.every((r) => r.code.length <= 3)).toBe(true)
  })
})

describe('recalls and delivery date', () => {
  it('flags', () => {
    const r: Recall = { campaign: '24V000001', report_date: null, component: null, summary: null, consequence: null, remedy: null, park_it: true, park_outside: true, ota: true }
    expect(recallFlags(r)).toEqual(['Do not drive', 'Park outside', 'Over-the-air fix'])
    expect(recallFlags({ ...r, park_it: false, park_outside: false, ota: null })).toEqual([])
  })
  it('delivery date validation', () => {
    const today = new Date('2026-11-30T12:00:00Z')
    expect(validDeliveryDate('2021-03-15', today)).toBeNull()
    expect(validDeliveryDate('2021-02-30', today)).toBe('Not a valid date')
    expect(validDeliveryDate('15.03.2021', today)).toBe('Use YYYY-MM-DD')
    expect(validDeliveryDate('2007-12-31', today)).toMatch(/between/)
    expect(validDeliveryDate('2030-01-01', today)).toMatch(/between/)
  })
})
