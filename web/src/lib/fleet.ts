import type {
  FleetProviderId, FleetProviderInfo, FsdSegment, PathPoint, TeslaBillBrief, TeslaFleetSettings, TeslaFleetStatus, TeslaFx, TeslaSessionStatus,
} from '@/api/types'
import { money, num, relative } from './format'
import { distance, distanceLabel, type LengthUnit } from './units'
import { externalReason } from './secrets'

// ---------------------------------------------------------------- providers
/** What the provider list in Settings offers: Tesla direct is one row with a region choice. */
export type ProviderChoice = 'none' | 'myteslamate' | 'teslemetry' | 'tesla'
export type TeslaRegion = 'na' | 'eu' | 'cn'

export const TESLA_REGIONS: { value: TeslaRegion; label: string; id: FleetProviderId }[] = [
  { value: 'na', label: 'NA / APAC', id: 'tesla_na' },
  { value: 'eu', label: 'Europe', id: 'tesla_eu' },
  { value: 'cn', label: 'China', id: 'tesla_cn' },
]

export const isTeslaDirect = (id: FleetProviderId): boolean => id === 'tesla_na' || id === 'tesla_eu' || id === 'tesla_cn'

export function choiceOf(id: FleetProviderId): ProviderChoice {
  return isTeslaDirect(id) ? 'tesla' : (id as Exclude<FleetProviderId, 'tesla_na' | 'tesla_eu' | 'tesla_cn'>)
}

export function regionOf(id: FleetProviderId): TeslaRegion {
  return TESLA_REGIONS.find((r) => r.id === id)?.value ?? 'na'
}

/** Provider id for a choice; Tesla direct keeps the current region (default North America). */
export function providerFor(choice: ProviderChoice, current: FleetProviderId): FleetProviderId {
  if (choice !== 'tesla') return choice
  return isTeslaDirect(current) ? current : 'tesla_na'
}

/** Hosts Aperture would contact for this provider (API host, then the token host). */
export function providerHosts(p: FleetProviderInfo | undefined): string[] {
  if (!p) return []
  return [p.host, p.auth_host].filter((h): h is string => !!h)
}

/** The environment variable that overrides the token of this provider. */
export function tokenEnvVar(id: FleetProviderId): string | null {
  switch (id) {
    case 'myteslamate':
      return 'APERTURE_MYTESLAMATE_TOKEN'
    case 'teslemetry':
      return 'APERTURE_TESLEMETRY_TOKEN'
    case 'tesla_na':
    case 'tesla_eu':
    case 'tesla_cn':
      return 'APERTURE_TESLA_REFRESH_TOKEN'
    default:
      return null
  }
}

export function tokenLabel(p: Pick<FleetProviderInfo, 'token_kind'> | undefined): string {
  return p?.token_kind === 'refresh_token' ? 'Refresh token' : 'API token'
}

/** "••••abcd" — the only form of a saved token the UI ever shows. */
export function maskedToken(last4: string | null): string {
  return `••••${last4 ?? ''}`
}

/** Why a token cannot be saved from Settings, or null when it can. */
export function tokenReadOnlyReason(s: Pick<TeslaFleetSettings, 'provider' | 'token' | 'writable' | 'state_dir'>): string | null {
  const env = tokenEnvVar(s.provider)
  const ext = externalReason(s.token.source, env)
  if (ext) return ext
  if (!s.writable) return `Mount a volume at ${s.state_dir || '/data/state'} to save tokens from Settings${env ? `, or set ${env}` : ''}.`
  return null
}

/** Blocked by Ultra Secure Mode (internet access off)? Returns the banner text or null. */
export function blockedReason(s: Pick<TeslaFleetSettings, 'internet_access' | 'ultra_secure_locked'> | undefined, st?: Pick<TeslaFleetStatus, 'blocked'>): string | null {
  if (s && !s.internet_access)
    return s.ultra_secure_locked
      ? 'Internet access is off (Ultra Secure Mode, forced by APERTURE_ULTRA_SECURE). Aperture cannot reach any Tesla Fleet provider; the saved settings are kept.'
      : 'Internet access is off (Ultra Secure Mode). Aperture cannot reach any Tesla Fleet provider until it is turned back on; the saved settings are kept.'
  if (st?.blocked) return `Blocked: ${st.blocked}.`
  return null
}

// ---------------------------------------------------------------- comparison table
export interface ProviderFacts {
  choice: ProviderChoice
  name: string
  cost: string
  costUrl: string | null
  setup: 'None' | 'Easy' | 'Advanced'
  setupHint: string
  resolution: string
  unlocks: string
  missing: string | null
}

export const PROVIDER_FACTS: ProviderFacts[] = [
  {
    choice: 'none',
    name: 'Off (Owner API only)',
    cost: 'Free',
    costUrl: null,
    setup: 'None',
    setupHint: 'TeslaMate keeps its own connection.',
    resolution: 'About 1 s (TeslaMate streaming)',
    unlocks: 'Nothing extra',
    missing: 'No billed Supercharger costs, no FSD miles',
  },
  {
    choice: 'myteslamate',
    name: 'MyTeslaMate',
    cost: 'Paid, pay-as-you-go: 500 credits for €1 (excl. tax), 1 credit = 300 API calls',
    costUrl: 'https://www.myteslamate.com/pricing/',
    setup: 'Easy',
    setupHint: 'Sign in at app.myteslamate.com with your Tesla account and copy the token from the Fleet page.',
    resolution: 'History only (Aperture does not use its stream)',
    unlocks: 'Supercharger history',
    missing: 'No FSD miles',
  },
  {
    choice: 'teslemetry',
    name: 'Teslemetry',
    cost: 'Paid subscription, per vehicle per year (7-day trial)',
    costUrl: 'https://teslemetry.com/pricing',
    setup: 'Easy',
    setupHint: 'Create a token in the Teslemetry console.',
    resolution: 'Fleet Telemetry: at most about once a minute for most fields; the FSD counter on every 1-mile step',
    unlocks: 'Supercharger history + FSD miles',
    missing: null,
  },
  {
    choice: 'tesla',
    name: 'Tesla Fleet API (direct)',
    cost: 'Tesla’s pay-per-use pricing, with a $10/month credit',
    costUrl: 'https://developer.tesla.com/docs/fleet-api/billing-and-limits',
    setup: 'Advanced',
    setupHint: 'Your own developer.tesla.com app, its client id and a refresh token.',
    resolution: 'History only (telemetry needs your own public fleet-telemetry server: not supported)',
    unlocks: 'Supercharger history',
    missing: 'No FSD miles',
  },
]

export const MYTESLAMATE_TOKEN_URL = 'https://app.myteslamate.com/fleet'

// ---------------------------------------------------------------- status
export function streamLabel(s: TeslaFleetStatus['fsd']['stream']): string {
  switch (s) {
    case 'connected':
      return 'Streaming'
    case 'idle':
      return 'Waiting for a drive'
    case 'error':
      return 'Stream error'
    default:
      return 'Off'
  }
}

/** One line for Settings: running, last sync, results, calls today and the rate limit. */
export function statusLine(st: TeslaFleetStatus | undefined, now = Date.now()): string {
  if (!st) return ''
  if (st.provider === 'none') return 'Off. Nothing is sent to Tesla or a Fleet provider.'
  if (!st.configured) return 'Not configured yet. Nothing is sent until the token is saved.'
  const parts: string[] = []
  if (st.running) parts.push(st.backfill_done ? 'Syncing…' : 'Backfilling history…')
  parts.push(st.last_sync ? `Last sync ${relative(st.last_sync, now)}` : 'Not synced yet')
  const r = st.last_result
  if (r) parts.push(`${r.fetched} fetched, ${r.applied} applied${r.unmatched ? `, ${r.unmatched} unmatched` : ''}`)
  parts.push(`${st.calls_today.toLocaleString('en-US')} / ${st.daily_call_cap.toLocaleString('en-US')} calls today`)
  if (st.retry_after && Date.parse(st.retry_after) > now) parts.push(`rate limited, retrying ${relative(st.retry_after, now)}`)
  return parts.join(' · ')
}

/** "42 sessions · 30 applied · 3 unmatched" */
export function sessionsLine(st: TeslaFleetStatus | undefined): string | null {
  if (!st || !st.sessions.total) return null
  const s = st.sessions
  const parts = [`${s.total} billed sessions`, `${s.applied} applied`]
  if (s.matched) parts.push(`${s.matched} matched only`)
  if (s.unmatched) parts.push(`${s.unmatched} unmatched`)
  if (s.skipped_manual) parts.push(`${s.skipped_manual} manual kept`)
  if (s.needs_fx) parts.push(`${s.needs_fx} need an exchange rate`)
  return parts.join(' · ')
}

/** "Streaming · last sample 3 min ago · 1,234 samples" */
export function fsdLine(st: TeslaFleetStatus | undefined, now = Date.now()): string | null {
  if (!st?.fsd.available) return null
  const f = st.fsd
  const parts = [streamLabel(f.stream)]
  parts.push(f.last_sample_at ? `last sample ${relative(f.last_sample_at, now)}` : 'no samples yet')
  if (f.samples) parts.push(`${f.samples.toLocaleString('en-US')} samples`)
  return parts.join(' · ')
}

export function sessionStatusLabel(s: TeslaSessionStatus): string {
  switch (s) {
    case 'applied':
      return 'Cost applied'
    case 'matched':
      return 'Matched'
    case 'unmatched':
      return 'No match'
    case 'ambiguous':
      return 'Ambiguous'
    case 'skipped_manual':
      return 'Manual cost kept'
    case 'needs_fx':
      return 'Needs exchange rate'
    case 'no_car':
      return 'Not a TeslaMate car'
  }
}

export function sessionStatusTone(s: TeslaSessionStatus): 'ok' | 'accent' | 'warn' | 'neutral' {
  switch (s) {
    case 'applied':
      return 'ok'
    case 'matched':
      return 'accent'
    case 'needs_fx':
    case 'ambiguous':
      return 'warn'
    default:
      return 'neutral'
  }
}

/** "converted at ECB rate of 27 Nov 2026 (1 EUR = 1.0512 USD)". */
export function teslaFxLine(fx: TeslaFx, locale?: string): string {
  const d = new Date(`${fx.date}T00:00:00Z`).toLocaleDateString(locale, { day: 'numeric', month: 'short', year: 'numeric', timeZone: 'UTC' })
  return `converted at ECB rate of ${d} (1 ${fx.from} = ${fx.rate.toFixed(4)} ${fx.to})`
}

/** What the bill did to the session's cost, in one line. */
export function billOutcome(b: TeslaBillBrief, appCurrency: string): string {
  switch (b.status) {
    case 'applied':
      return b.applied_cost != null ? `${money(b.applied_cost, appCurrency, { digits: 2 })} written to this session` : 'Written to this session'
    case 'matched':
      return 'Matched; the cost was not changed (importing costs is off, or it already equals the bill)'
    case 'skipped_manual':
      return 'Your manual cost is kept (turn on “Replace manual costs” to use the bill)'
    case 'needs_fx':
      return `Needs an exchange rate: turn on ECB rates in Settings → Insights to convert ${b.currency ?? 'the bill'} to ${appCurrency}`
    case 'ambiguous':
      return 'More than one session fits this bill; the cost was not changed'
    case 'unmatched':
      return 'Not matched to this session'
    case 'no_car':
      return 'The bill’s VIN is not a TeslaMate car'
  }
}

// ---------------------------------------------------------------- FSD
export const FSD_LEGEND = '≈ FSD (1-mile resolution)'
export const FSD_NOTE = 'An approximation from Tesla’s 1-mile FSD counter: it shows how many FSD miles were added and roughly where, not when FSD was engaged.'

/** FSD distance in the display unit, e.g. "12.9 mi" / "20.9 km". */
export function fsdDistance(km: number | null | undefined, u: LengthUnit, digits = 1): string {
  if (km == null) return '—'
  return `${num(distance(km, u), digits)} ${distanceLabel(u)}`
}

export function pctLabel(pct: number | null | undefined): string {
  return pct == null ? '—' : `${num(pct, pct > 0 && pct < 10 ? 1 : 0)}%`
}

export interface FsdRun {
  /** [lon, lat] */
  path: [number, number][]
  /** ms since the drive's first point (same clock as the animated route) */
  timestamps: number[]
}

function lerpAt(a: PathPoint, b: PathPoint, t: number): [number, number] {
  const span = b[2] - a[2]
  const f = span > 0 ? Math.min(1, Math.max(0, (t - a[2]) / span)) : 0
  return [a[1] + (b[1] - a[1]) * f, a[0] + (b[0] - a[0]) * f]
}

/**
 * The stretches of a drive's path that fall in the FSD segments' time ranges, for shading the map.
 * Each segment becomes one run with interpolated ends; touching segments are merged.
 */
export function fsdRuns(path: PathPoint[], segments: FsdSegment[]): FsdRun[] {
  if (path.length < 2 || !segments.length) return []
  const t0 = path[0][2]
  const tEnd = path[path.length - 1][2]
  const ranges = segments
    .map((s) => [Math.max(t0, Math.min(s.start_ms, s.end_ms)), Math.min(tEnd, Math.max(s.start_ms, s.end_ms))] as [number, number])
    .filter(([a, b]) => b > a)
    .sort((x, y) => x[0] - y[0])
  const merged: [number, number][] = []
  for (const r of ranges) {
    const last = merged[merged.length - 1]
    if (last && r[0] <= last[1]) last[1] = Math.max(last[1], r[1])
    else merged.push([r[0], r[1]])
  }
  const runs: FsdRun[] = []
  for (const [a, b] of merged) {
    const pts: [number, number][] = []
    const ts: number[] = []
    // first point at or after a
    let i = path.findIndex((p) => p[2] >= a)
    if (i < 0) continue
    if (path[i][2] > a && i > 0) {
      pts.push(lerpAt(path[i - 1], path[i], a))
      ts.push(a - t0)
    }
    for (; i < path.length && path[i][2] <= b; i++) {
      pts.push([path[i][1], path[i][0]])
      ts.push(path[i][2] - t0)
    }
    if (i < path.length && i > 0 && path[i - 1][2] < b) {
      pts.push(lerpAt(path[i - 1], path[i], b))
      ts.push(b - t0)
    }
    if (pts.length >= 2) runs.push({ path: pts, timestamps: ts })
  }
  return runs
}
