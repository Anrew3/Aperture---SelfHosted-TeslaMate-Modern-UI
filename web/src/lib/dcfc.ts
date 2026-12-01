import type { ChargeSummary, CostSource, DcfcSettings, DcfcStatus, FxConverted, PriceUnit, SuggestionStatus } from '@/api/types'
import { money, relative } from './format'

/** DCFC Tracker prices are always USD. */
export const DCFC_CURRENCY = 'USD'
export const DCFC_URL = 'https://dcfctracker.com'
export const DCFC_DEVELOPERS_URL = 'https://dcfctracker.com/developers'

/** Mirrors the backend check: `dcfc_` prefix, [A-Za-z0-9_-], 12..200 chars. */
export function validateKeyInput(v: string): string | null {
  const k = v.trim()
  if (!k) return 'Paste your DCFC Tracker API key.'
  if (!k.startsWith('dcfc_')) return 'A DCFC Tracker API key starts with dcfc_.'
  if (k.length < 12 || k.length > 200) return 'That key has an unexpected length.'
  if (!/^[A-Za-z0-9_-]+$/.test(k)) return 'That key contains characters that are not allowed.'
  return null
}

/** "••••abcd" — the only form of a saved key the UI ever shows. */
export function maskedKey(last4: string | null): string {
  return `••••${last4 ?? ''}`
}

export function keySourceLabel(key: DcfcSettings['key']): string {
  if (!key.configured) return 'Not set'
  return key.source === 'env' ? 'Set via environment' : 'Saved in Settings'
}

/** Why a key cannot be saved from Settings, or null when it can. */
export function keyReadOnlyReason(s: DcfcSettings): string | null {
  if (s.key.source === 'env') return 'Set via the APERTURE_DCFC_API_KEY environment variable. Change it there.'
  if (!s.key.writable)
    return `Mount a volume at ${s.key.state_dir || '/data/state'} to save keys from Settings, or set APERTURE_DCFC_API_KEY.`
  return null
}

export function rateLabel(rate: number, unit: PriceUnit): string {
  const digits = Math.abs(rate * 100 - Math.round(rate * 100)) < 1e-9 ? 2 : 3
  return `${money(rate, DCFC_CURRENCY, { digits })}/${unit === 'minute' ? 'min' : 'kWh'}`
}

/** The small chip on the charging list: only for pending suggestions on sessions without a cost.
 *  Shows the ECB-converted amount when there is one. */
export function recommendedChip(c: Pick<ChargeSummary, 'cost' | 'price_suggestion'>): string | null {
  const s = c.price_suggestion
  if (!s || s.status !== 'pending' || c.cost != null) return null
  const fx = s.converted
  return `Recommended ${fx ? money(fx.cost, fx.currency, { digits: 2 }) : money(s.cost, DCFC_CURRENCY, { digits: 2 })}`
}

/** "converted at ECB rate of 27 Nov 2026 (1 USD = 0.9467 EUR)". */
export function fxLine(fx: FxConverted, locale?: string): string {
  const d = new Date(`${fx.date}T00:00:00Z`).toLocaleDateString(locale, { day: 'numeric', month: 'short', year: 'numeric', timeZone: 'UTC' })
  return `converted at ECB rate of ${d} (1 USD = ${fx.rate.toFixed(4)} ${fx.currency})`
}

export function statusLabel(s: SuggestionStatus): string {
  switch (s) {
    case 'pending':
      return 'Waiting for you'
    case 'accepted':
      return 'Accepted'
    case 'rejected':
      return 'Rejected'
    case 'auto':
      return 'Applied automatically'
    case 'undone':
      return 'Undone'
  }
}

export function costSourceLabel(s: CostSource | null): string | null {
  switch (s) {
    case 'teslamate':
      return 'From TeslaMate'
    case 'geofence':
      return 'From the geofence tariff'
    case 'manual':
      return 'Entered manually'
    case 'dcfc':
      return 'From DCFC Tracker'
    case 'schedule':
      return 'From the time-of-use schedule'
    case 'tesla':
      return 'Billed by Tesla'
    default:
      return null
  }
}

/** One line for Settings: quota and last sync. */
export function statusLine(st: DcfcStatus | undefined, now = Date.now()): string {
  if (!st) return ''
  if (!st.configured) return 'No key yet. Nothing is sent to DCFC Tracker until you add one.'
  const parts: string[] = []
  if (st.running) parts.push('Syncing…')
  const q = st.quota
  if (q?.remaining != null) parts.push(`${q.remaining.toLocaleString('en-US')}${q.limit != null ? ` of ${q.limit.toLocaleString('en-US')}` : ''} requests left today`)
  parts.push(st.last_sync ? `Last sync ${relative(st.last_sync, now)}` : 'Not synced yet')
  if (st.pending > 0) parts.push(`${st.pending} to review`)
  return parts.join(' · ')
}
