import { describe, expect, it } from 'vitest'
import type { Savings } from '@/api/types'
import { DEFAULT_INSIGHT_SETTINGS } from './insights'
import {
  L_PER_US_GAL, VEHICLE_CLASSES, autoClass, co2KgPerL, comparedWith, computeFuelSavings, consumptionLabel, l100ToMpg, mpgToL100, perGalToPerL,
  petrolVolume, pricePerLitre, pricePerUnit, resolveVehicle, savingsCaption,
} from './fuel'

describe('fuel units', () => {
  it('converts MPG, L/100 km, gallons and litres', () => {
    expect(mpgToL100(21)).toBeCloseTo(11.2007, 3)
    expect(l100ToMpg(mpgToL100(33.3))).toBeCloseTo(33.3, 9)
    expect(perGalToPerL(L_PER_US_GAL)).toBeCloseTo(1, 12)
    expect(pricePerUnit(1, 'mi')).toBeCloseTo(L_PER_US_GAL, 9)
    expect(pricePerUnit(1.8, 'km')).toBe(1.8)
    expect(pricePerLitre(pricePerUnit(0.8, 'mi'), 'mi')).toBeCloseTo(0.8, 12)
    expect(petrolVolume(L_PER_US_GAL * 4, 'mi')).toBeCloseTo(4, 12)
    expect(co2KgPerL('km')).toBe(2.31)
    expect(co2KgPerL('mi') * L_PER_US_GAL).toBeCloseTo(8.887, 9)
  })
})

describe('comparison vehicle', () => {
  it('auto-selects the larger-engine class from the Tesla model', () => {
    expect(autoClass('3')).toBe('midsize_sedan_v6')
    expect(autoClass('S')).toBe('large_luxury_sedan_v8')
    expect(autoClass('Y')).toBe('midsize_suv_v6')
    expect(autoClass('Model X')).toBe('large_suv_v8')
    expect(autoClass('Cybertruck')).toBe('fullsize_pickup_v8')
    expect(autoClass(null)).toBe('midsize_sedan_v6')
    for (const c of VEHICLE_CLASSES) expect(autoClass(c.tesla_models[0])).toBe(c.id)
  })

  it('shows "Compared with" in the TeslaMate units', () => {
    const v = resolveVehicle(DEFAULT_INSIGHT_SETTINGS, 'Y')
    expect(comparedWith(v, 'mi')).toBe('Midsize SUV (V6) · 20 MPG (auto)')
    expect(comparedWith(v, 'km')).toBe('Midsize SUV (V6) · 11.8 L/100 km (auto)')
    const picked = resolveVehicle({ ...DEFAULT_INSIGHT_SETTINGS, vehicle_mode: 'class', vehicle_class: 'fullsize_pickup_v8' }, 'Y')
    expect(comparedWith(picked, 'mi')).toBe('Full-size pickup (V8) · 19 MPG (chosen)')
    const custom = resolveVehicle({ ...DEFAULT_INSIGHT_SETTINGS, vehicle_mode: 'custom', petrol_l_per_100km: 9.4 }, 'Y')
    expect(custom.label).toBe('Custom')
    expect(consumptionLabel(custom, 'mi')).toBe('25 MPG')
    expect(custom.grade).toBe('regular')
    expect(resolveVehicle(DEFAULT_INSIGHT_SETTINGS, 'X').grade).toBe('premium')
    expect(resolveVehicle({ ...DEFAULT_INSIGHT_SETTINGS, fuel_grade: 'regular' }, 'X').grade).toBe('regular')
  })
})

describe('savings maths', () => {
  it('prices each drive with its own week and falls back to my price', () => {
    const weekly: Record<string, number> = { '2026-11-02': 3, '2026-11-09': 4 }
    const price = (day: string) => {
      const p = weekly[day]
      return p != null ? { perL: perGalToPerL(p), eia: true } : { perL: 2, eia: false }
    }
    const km = 100 * 1.609344
    const r = computeFuelSavings(
      [
        { day: '2026-11-02', km },
        { day: '2026-11-09', km },
        { day: '2026-10-01', km: 10 },
      ],
      [
        { kwh: 30, cost: 6 },
        { kwh: 10, cost: null },
      ],
      { l100: mpgToL100(25), gridCo2: 400, co2PerL: co2KgPerL('mi'), price, eia: true },
    )
    // 4 gal × $3 + 4 gal × $4 + 10 km at $2/L
    expect(r.petrol_cost).toBeCloseTo(28 + ((10 * mpgToL100(25)) / 100) * 2, 1)
    expect(r.ev_cost).toBe(6)
    expect(r.ev_cost_complete).toBe(false)
    expect(r.uncosted_kwh).toBe(10)
    expect(r.saved).toBeCloseTo(r.petrol_cost - 6, 2)
    expect(r.fallback_km).toBe(10)
    expect(r.eia_km).toBeCloseTo(2 * km, 2)
    expect(r.ev_co2_kg).toBe(16)
  })

  it('reports null savings without any known charging cost', () => {
    const r = computeFuelSavings([{ day: '2026-11-02', km: 100 }], [{ kwh: 15, cost: null }], {
      l100: 8, gridCo2: 400, co2PerL: 2.31, price: () => ({ perL: 1.8, eia: false }), eia: false,
    })
    expect(r.saved).toBeNull()
    expect(r.petrol_litres).toBe(8)
    expect(r.fallback_km).toBe(0)
  })

  it('caption names the vehicle, the price source and the CO₂ factors', () => {
    const vehicle = resolveVehicle(DEFAULT_INSIGHT_SETTINGS, 'Y')
    const s = {
      fuel: { vehicle, price_source: 'eia', grade: 'regular', area: 'R50', avg_price_per_l: 1, eia_km: 1, fallback_km: 0, fx: null },
      petrol_co2_kg_per_l: 8.887 / L_PER_US_GAL,
      settings: DEFAULT_INSIGHT_SETTINGS,
      ev_cost_complete: false,
    } as unknown as Savings
    const c = savingsCaption(s, 'mi')
    expect(c).toContain('Midsize SUV (V6) · 20 MPG (auto)')
    expect(c).toContain('EIA weekly average (West Coast (PADD 5), regular)')
    expect(c).toContain('8.9 kg CO₂/gal')
    expect(c).toContain('Incomplete')
  })
})
