import type { AiProposal } from '@/api/types'
import { money } from './format'

const LABELS: Record<string, string> = {
  cost: 'Cost',
  cost_source: 'Source',
  name: 'Name',
  latitude: 'Latitude',
  longitude: 'Longitude',
  radius_m: 'Radius',
  billing_type: 'Billing',
  cost_per_unit: 'Price per unit',
  session_fee: 'Session fee',
  charges_inside: 'Charges inside',
  drive_ends_inside: 'Drive ends inside',
  charges: 'Charges assigned',
  suggestion: 'Suggestion',
  station: 'Station',
  network: 'Network',
  enabled: 'Plan',
  time: 'Leave at',
  days: 'Days',
  timezone: 'Time zone',
  target_soc: 'Target charge',
  command: 'Command',
  schedule: 'Schedule',
  default_rate: 'Default rate',
  rules: 'Rules',
  this_week: 'This week',
  percent: 'Charge limit',
  charging_amps: 'Charging current',
  driver_temp: 'Driver temperature',
  passenger_temp: 'Passenger temperature',
}
const MONEY = new Set(['cost', 'cost_per_unit', 'session_fee'])
const HIDDEN = new Set(['currency', 'cost_source', 'suggestion'])
const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']

export interface DiffRow {
  key: string
  label: string
  before: string | null
  after: string | null
  changed: boolean
}

export function formatValue(key: string, v: unknown, currency: string): string {
  if (v === null || v === undefined) return key === 'cost' ? 'No cost' : '—'
  if (MONEY.has(key) && typeof v === 'number') return money(v, currency, { digits: 2 })
  if (key === 'radius_m' && typeof v === 'number') return `${Math.round(v)} m`
  if ((key === 'target_soc' || key === 'percent') && typeof v === 'number') return `${v}%`
  if (key === 'charging_amps' && typeof v === 'number') return `${v} A`
  if ((key === 'driver_temp' || key === 'passenger_temp') && typeof v === 'number') return `${v} °C`
  if ((key === 'latitude' || key === 'longitude') && typeof v === 'number') return v.toFixed(5)
  if (key === 'enabled' && typeof v === 'boolean') return v ? 'On' : 'Off'
  if (key === 'billing_type') return v === 'per_minute' ? 'Per minute' : 'Per kWh'
  if (key === 'days' && Array.isArray(v)) return v.length ? v.map((d) => DAYS[Number(d)] ?? d).join(', ') : 'Next occurrence'
  if (typeof v === 'boolean') return v ? 'Yes' : 'No'
  return String(v)
}

/** Before/after rows for a proposal card (changed fields first). */
export function diffRows(p: Pick<AiProposal, 'before' | 'after'>, fallbackCurrency = 'USD'): DiffRow[] {
  const before = p.before ?? {}
  const after = p.after ?? {}
  const currency = String(after.currency ?? before.currency ?? fallbackCurrency)
  const keys = [...new Set([...Object.keys(before), ...Object.keys(after)])].filter((k) => !HIDDEN.has(k))
  const rows = keys.map((k) => {
    const b = p.before && k in before ? formatValue(k, before[k], currency) : null
    // A field only in `before` is unchanged (e.g. context like charges assigned), unless the target is removed.
    const a = p.after ? (k in after ? formatValue(k, after[k], currency) : b) : null
    return { key: k, label: LABELS[k] ?? k.replace(/_/g, ' '), before: b, after: a, changed: b !== a }
  })
  return [...rows.filter((r) => r.changed), ...rows.filter((r) => !r.changed)]
}

export function statusText(p: AiProposal): string {
  switch (p.status) {
    case 'pending':
      return 'Waiting for you'
    case 'applied':
      return 'Applied'
    case 'dismissed':
      return 'Dismissed'
    case 'undone':
      return 'Undone'
    case 'expired':
      return 'Expired'
  }
}
