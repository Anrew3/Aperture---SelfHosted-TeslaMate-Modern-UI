// The demo dataset loader and the tables built from it (on the small sample dataset, see test-setup.ts).
import { describe, expect, it } from 'vitest'
import { validateSchedule } from '@/lib/tariff'
import { chargeDetail, charges, DS, driveDetail, drives, geofences, homeCharge, lastState, liveStateAt, scSchedule } from './data'
import { defaultDatasetName, loadDataset, monthHeat, monthSamples, monthSpan, weekShift } from './dataset'

const DAY = 86_400_000

describe('demo dataset', () => {
  it('shifts by whole weeks so the last day is yesterday or up to six days before', () => {
    expect(DS.shiftMs % (7 * DAY)).toBe(0)
    const lastEnd = Math.max(...drives.map((d) => Date.parse(d.summary.end_date!)), ...charges.map((c) => Date.parse(c.summary.end_date!)))
    const ago = (Date.now() - lastEnd) / DAY
    expect(ago).toBeGreaterThan(0)
    expect(ago).toBeLessThan(8.1)
    // weekday is kept: a Saturday stays a Saturday
    expect(weekShift('2026-11-28T18:00:00Z', 'America/Chicago', Date.parse('2027-03-10T12:00:00Z')) % (7 * DAY)).toBe(0)
  })

  it('chains the odometer and battery from drive to drive', () => {
    for (let i = 1; i < drives.length; i++) {
      const a = drives[i - 1]
      const b = drives[i]
      expect(b.startOdometerKm).toBeCloseTo(a.endOdometerKm, 1)
      expect(Date.parse(b.summary.start_date)).toBeGreaterThanOrEqual(Date.parse(a.summary.end_date!))
      expect(b.endOdometerKm - b.startOdometerKm).toBeCloseTo(b.summary.distance_km!, 1)
    }
    expect(lastState.odometer_km).toBeCloseTo(drives.at(-1)!.endOdometerKm, 3)
  })

  it('loads a drive path and charge samples from their month file', async () => {
    const d = (await driveDetail(drives.at(-1)!.summary.id))!
    expect(d.path.length).toBeGreaterThan(5)
    expect(d.path[0][2]).toBeGreaterThanOrEqual(Date.parse(d.start_date) - 1000)
    expect(d.path.at(-1)![2]).toBeLessThanOrEqual(Date.parse(d.end_date!) + 1000)
    const c = (await chargeDetail(charges.at(-1)!.summary.id))!
    expect(c.samples.length).toBeGreaterThan(3)
    expect(c.samples[0][1]).toBe(c.start_battery_level)
    expect(c.samples.at(-1)![1]).toBe(c.end_battery_level)
    expect(c.samples.at(-1)![0]).toBeCloseTo(Date.parse(c.end_date!), -4)
  })

  it('has the months the drives point at, in local time', () => {
    for (const d of drives) {
      const span = monthSpan(DS, d.month)
      const t = Date.parse(d.summary.start_date)
      expect(t).toBeGreaterThanOrEqual(span.start)
      expect(t).toBeLessThan(span.end)
    }
  })

  it('prices: Home and UT flat, the time-of-use Supercharger as a valid schedule', () => {
    const home = geofences.find((g) => g.name === 'Home')!
    expect(home.cost_per_unit).toBe(0.14)
    const tou = geofences.find((g) => g.tariff?.enabled)!
    expect(validateSchedule(tou.tariff!.schedule)).toBeNull()
    expect(scSchedule({ flat: 0.42, tou: [] }, 'America/Chicago')).toBeNull()
    expect(charges.every((c) => c.summary.cost != null)).toBe(true)
  })

  it('live state: charging at Home on Level 2 from the last state, about 1 % per 4–5 minutes', () => {
    const now = Date.now()
    const a = liveStateAt(now)
    const b = liveStateAt(now + 10 * 60_000)
    expect(a.state).toBe('charging')
    expect(a.geofence).toBe('Home')
    expect(a.charger_power).toBeGreaterThan(11)
    expect(a.charger_power).toBeLessThan(12)
    const hc = homeCharge(now)
    expect(hc.startSoc).toBe(lastState.battery_level)
    const perMin = (homeCharge(now + 10 * 60_000).soc - hc.soc) / 10
    expect(1 / perMin).toBeGreaterThan(3.8)
    expect(1 / perMin).toBeLessThan(5.2)
    expect(b.time_to_full_charge!).toBeLessThan(a.time_to_full_charge!)
    expect(a.rated_battery_range_km).toBeGreaterThan(0)
  })
})

describe.runIf(defaultDatasetName() === 'austin')('Austin dataset (the demo)', () => {
  it('chains odometer and SoC, totals agree, and charge samples match their sessions', async () => {
    const ds = await loadDataset('austin')
    expect(ds.drives.length).toBeGreaterThan(1000)
    let km = 0
    for (let i = 1; i < ds.drives.length; i++) {
      expect(ds.drives[i].start_km).toBeCloseTo(ds.drives[i - 1].end_km, 2)
      expect(ds.drives[i].from).toBe(ds.drives[i - 1].to)
      km += ds.drives[i].distance_km ?? 0
    }
    expect(ds.drives.at(-1)!.end_km - ds.drives[0].end_km).toBeCloseTo(km, 0)
    const month = ds.charges.at(-1)!.month
    const samples = await monthSamples(ds, month)
    for (const c of ds.charges.filter((x) => x.month === month)) {
      const s = samples.get(c.id)!
      expect(s.at(-1)![1]).toBe(c.end_battery_level)
      expect(Math.abs(s.at(-1)![0] - Date.parse(c.end_date!))).toBeLessThanOrEqual(120_000)
    }
    expect((await monthHeat(ds, 9, month)).length).toBeGreaterThan(10)
    expect(ds.places.some((p) => p.kind === 'home')).toBe(true)
  })
})
