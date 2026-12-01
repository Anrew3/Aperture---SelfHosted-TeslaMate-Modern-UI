import { describe, expect, it } from 'vitest'
import {
  DEFAULT_SPREAD, chargersNear, climateKw, corridor, elevationKwh, energyBand, learnModel, legEnergy, massKg, matchRadiusKm, matchRoute, socBand, verdict,
  verdictTone, weightedQuantile, type DriveSample, type Endpoints,
} from './range'

// Same cases as backend/src/range/{model,route}.rs so the demo mirrors the backend.
function s(km: number, whKm: number, speed: number, temp: number): DriveSample {
  const minutes = (km / speed) * 60
  return { km, kwh: (whKm * km) / 1000 + climateKw(temp) * (minutes / 60), minutes, temp, ascent: null, descent: null }
}

describe('energy model', () => {
  it('climate power and elevation', () => {
    expect(climateKw(null)).toBe(0)
    expect(climateKw(20)).toBe(0)
    expect(climateKw(0)).toBeCloseTo(2.16)
    expect(climateKw(34)).toBeCloseTo(0.8)
    expect(climateKw(-40)).toBe(4)
    expect(elevationKwh(2000, 100, 0, 0.6)).toBeCloseTo(0.60556, 4)
    expect(elevationKwh(2000, 0, 100, 0.6)).toBeCloseTo(-0.327, 3)
    expect(massKg('3')).toBe(1930)
    expect(massKg(null)).toBe(2080)
  })

  it('learns speed and temperature bands', () => {
    const v: DriveSample[] = []
    for (let i = 0; i < 6; i++) v.push(s(20, 140, 45, 20), s(60, 180, 105, 20), s(20, 168, 45, 2))
    const m = learnModel(v, 1930, null)
    expect(m.source).toBe('history')
    expect(m.speed.get(40)).toBeCloseTo(154)
    expect(m.speed.get(100)).toBeCloseTo(180)
    expect(m.overall).toBeCloseTo(169.6)
    const leg = legEnergy(m, { km: 100, speed: 100, temp: 0, ascent: 0, descent: 0 })
    expect(leg.climate).toBeCloseTo(2.16)
    expect(legEnergy(m, { km: 100, speed: 100, temp: 0, ascent: 0, descent: 0 }, false).climate).toBe(0)
  })

  it('learns the regen fraction and falls back without history', () => {
    const v: DriveSample[] = []
    for (let i = 0; i < 10; i++) {
      v.push(s(30, 150, 60, 20))
      const d = 100 + 20 * i
      const x = s(30, 150, 60, 20)
      x.kwh -= (0.7 * 2000 * 9.81 * d) / 3.6e6
      x.descent = d
      x.ascent = 0
      v.push(x)
    }
    const m = learnModel(v, 2000, null)
    expect(m.regenLearned).toBe(true)
    expect(Math.abs(m.regen - 0.7)).toBeLessThan(0.05)
    const f = learnModel([], 2000, 168)
    expect(f.source).toBe('car_efficiency')
    expect(f.spread).toEqual(DEFAULT_SPREAD)
    expect(learnModel([], 2000, null).source).toBe('default')
  })

  it('confidence band from drive variance', () => {
    const v: DriveSample[] = []
    for (let i = 0; i < 20; i++) {
      const x = s(20, 150, 50, 20)
      x.kwh *= i % 5 === 0 ? 0.8 : i % 5 === 1 ? 1.2 : 1
      v.push(x)
    }
    const m = learnModel(v, 2000, null)
    expect(m.spread[0]).toBeLessThan(1)
    expect(m.spread[1]).toBeGreaterThan(1)
    const [a, b, c] = energyBand(m, 10)
    expect(a).toBeLessThan(b)
    expect(b).toBeLessThan(c)
    expect(weightedQuantile([[1, 1], [2, 1], [3, 8]], 0.2)).toBe(2)
    expect(weightedQuantile([], 0.5)).toBeNull()
  })

  it('SoC band and verdicts', () => {
    const b = socBand(80, [18, 20, 24], 80)
    expect(b).toEqual({ p10: 50, p50: 55, p90: 57.5 })
    expect(verdict(b, 24, 80, 10)).toEqual({ verdict: 'yes', headline: 'Yes, with ~55% left', min: 40 })
    expect(verdict({ p10: 7, p50: 12, p90: 15 }, 50, 75, 10).verdict).toBe('tight')
    expect(verdict({ p10: -5, p50: 2, p90: 4 }, 52, 75, 10).headline).toBe('Charge to 80% first')
    expect(verdict({ p10: -5, p50: 2, p90: 4 }, 71, 75, 10).verdict).toBe('stop_needed')
    expect(verdictTone('yes')).toBe('ok')
    expect(verdictTone('tight')).toBe('warn')
    expect(verdictTone('charge_first')).toBe('danger')
  })
})

describe('route heuristics', () => {
  const HOME = { lat: 37.7793, lon: -122.4193 }
  const MONTEREY = { lat: 36.6002, lon: -121.8947 }
  const ep = (id: number, start: typeof HOME, end: typeof HOME, km: number, ascent: number | null = null, descent: number | null = null): Endpoints => ({
    driveId: id, startMs: id * 1000, start, end, km, minutes: (km / 90) * 60, ascent, descent,
  })

  it('matches forward and reverse drives', () => {
    expect(matchRadiusKm(2)).toBe(0.5)
    expect(matchRadiusKm(500)).toBe(3)
    const near = { lat: 37.78, lon: -122.42 }
    const drives = [ep(1, HOME, MONTEREY, 190, 300, 320), ep(2, MONTEREY, HOME, 180, 330, 310), ep(4, HOME, MONTEREY, 0.5)]
    const m = matchRoute(near, MONTEREY, drives)!
    expect(m.matched).toBe(2)
    expect(m.driveId).toBe(2)
    expect(m.reversed).toBe(true)
    expect(m.distanceKm).toBe(185)
    expect([m.ascent, m.descent]).toEqual([310, 330])
    expect(matchRoute(HOME, { lat: 38.58, lon: -121.49 }, drives)).toBeNull()
  })

  it('finds past DC chargers along the way', () => {
    const [along, off] = corridor({ lat: 37, lon: -122 }, { lat: 38, lon: -122 }, { lat: 37.5, lon: -122.1 })
    expect(along).toBeCloseTo(55.6, 0)
    expect(off).toBeCloseTo(8.8, 0)
    const gilroy = { lat: 37.0058, lon: -121.5683 }
    const c = chargersNear(HOME, MONTEREY, [
      { name: 'Gilroy', geofenceId: null, at: gilroy, startIso: '2026-11-14T10:10:00Z', powerKw: 150 },
      { name: 'Gilroy', geofenceId: null, at: { lat: 37.006, lon: -121.5685 }, startIso: '2026-11-20T10:10:00Z', powerKw: 250 },
      { name: 'Sacramento', geofenceId: 7, at: { lat: 38.58, lon: -121.49 }, startIso: '2026-10-01T10:00:00Z', powerKw: 150 },
    ])
    expect(c).toHaveLength(1)
    expect(c[0]).toMatchObject({ name: 'Gilroy', sessions: 2, max_power_kw: 250, last_used: '2026-11-20T10:10:00Z' })
  })
})
