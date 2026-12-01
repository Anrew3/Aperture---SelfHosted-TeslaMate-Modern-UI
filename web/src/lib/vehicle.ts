import type { BatteryHealth, Chemistry, Recall, VinDecode, WarrantyItem } from '@/api/types'
import { num } from './format'
import { distance, distanceLabel, type LengthUnit } from './units'

const r1 = (v: number) => Math.round(v * 10) / 10

/** Same rule as the backend: health vs the nominal capacity when known, else the estimate. */
export function withNominal(b: BatteryHealth, nominal: number | null): BatteryHealth {
  const n = nominal != null && nominal > 0 && Number.isFinite(nominal) ? nominal : null
  const out: BatteryHealth = { ...b, nominal_capacity_kwh: n }
  if (n != null && b.current_capacity_kwh != null) {
    const h = r1(Math.min(100, (b.current_capacity_kwh / n) * 100))
    out.health_pct = h
    out.degradation_pct = r1(100 - h)
    out.basis = 'nominal'
  }
  return out
}

export function chemistryLabel(c: Chemistry): string {
  switch (c) {
    case 'lfp':
      return 'LFP (lithium iron phosphate)'
    case 'nca':
      return 'NCA (nickel cobalt aluminium)'
    case 'nmc':
      return 'NMC (nickel manganese cobalt)'
    default:
      return 'Unknown'
  }
}

export function chemistryShort(c: Chemistry): string {
  return c === 'unknown' ? 'Unknown' : c.toUpperCase()
}

/** "Unlimited" or "193,121 km" / "120,000 mi" (rounded to the nearest 1,000). */
export function warrantyDistance(km: number | null, u: LengthUnit): string {
  if (km == null) return 'Unlimited'
  const v = Math.round(distance(km, u) / 1000) * 1000
  return `${num(v)} ${distanceLabel(u)}`
}

/** Share of the warranty used up, by time and by distance (0..100). */
export function warrantyProgress(
  item: WarrantyItem,
  deliveryDate: string,
  odometerKm: number | null,
): { timePct: number; distancePct: number | null; limitedBy: 'time' | 'distance' } {
  const start = Date.parse(`${deliveryDate}T00:00:00Z`)
  const end = Date.parse(`${item.ends_on}T00:00:00Z`)
  const now = end - item.days_left * 86_400_000
  const timePct = end > start ? clamp(((now - start) / (end - start)) * 100) : 100
  const distancePct = item.km != null && odometerKm != null ? clamp((odometerKm / item.km) * 100) : null
  return { timePct: r1(timePct), distancePct: distancePct == null ? null : r1(distancePct), limitedBy: distancePct != null && distancePct > timePct ? 'distance' : 'time' }
}

const clamp = (v: number) => Math.max(0, Math.min(100, v))

/** "2 years 3 months left" / "Expired". */
export function timeLeft(days: number): string {
  if (days <= 0) return 'Expired'
  if (days < 60) return `${days} day${days === 1 ? '' : 's'} left`
  const months = Math.round(days / 30.44)
  const y = Math.floor(months / 12)
  const m = months % 12
  const parts = [y ? `${y} year${y === 1 ? '' : 's'}` : '', m ? `${m} month${m === 1 ? '' : 's'}` : ''].filter(Boolean)
  return `${parts.join(' ')} left`
}

/** Real vs rated efficiency in words. */
export function efficiencyVerdict(ratioPct: number | null): string {
  if (ratioPct == null) return 'Not enough driving yet'
  if (ratioPct <= 100) return `${num(100 - ratioPct, 0)}% better than rated`
  if (ratioPct <= 110) return 'Close to rated'
  return `${num(ratioPct - 100, 0)}% above rated`
}

/** Rows of the VIN decode table, in position order. */
export function decodeRows(d: VinDecode): { pos: string; name: string; code: string; value: string; known: boolean }[] {
  const row = (pos: string, name: string, c: { code: string; label: string; known: boolean }) => ({ pos, name, code: c.code, value: c.label, known: c.known })
  return [
    row('1–3', 'Manufacturer', d.manufacturer),
    row('4', 'Model', d.model),
    row('5', 'Body', d.body),
    row('6', 'Restraints', d.restraints),
    row('7', 'Battery / energy', d.battery),
    row('8', 'Drive unit', d.drive_unit),
    { pos: '10', name: 'Model year', code: '', value: d.model_year != null ? String(d.model_year) : 'unknown', known: d.model_year != null },
    row('11', 'Plant', d.plant),
  ]
}

/** Short flags for a recall: park outside, do not drive, fixed over the air. */
export function recallFlags(r: Recall): string[] {
  const f: string[] = []
  if (r.park_it) f.push('Do not drive')
  if (r.park_outside) f.push('Park outside')
  if (r.ota) f.push('Over-the-air fix')
  return f
}

/** `YYYY-MM-DD` validation for the delivery-date field (2008-01-01 .. today). */
export function validDeliveryDate(s: string, today = new Date()): string | null {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(s)) return 'Use YYYY-MM-DD'
  const t = Date.parse(`${s}T00:00:00Z`)
  if (Number.isNaN(t) || new Date(t).toISOString().slice(0, 10) !== s) return 'Not a valid date'
  if (s < '2008-01-01' || t > today.getTime() + 86_400_000) return 'Must be between 2008 and today'
  return null
}
