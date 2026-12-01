import { describe, expect, it } from 'vitest'
import type { FleetProviderInfo, PathPoint, TeslaBillBrief, TeslaFleetSettings, TeslaFleetStatus } from '@/api/types'
import { costSourceLabel } from './dcfc'
import {
  FSD_LEGEND, PROVIDER_FACTS, billOutcome, blockedReason, choiceOf, fsdDistance, fsdLine, fsdRuns, maskedToken, pctLabel, providerFor, providerHosts,
  regionOf, sessionStatusLabel, sessionStatusTone, sessionsLine, statusLine, teslaFxLine, tokenEnvVar, tokenLabel, tokenReadOnlyReason,
} from './fleet'

const NOW = Date.parse('2026-11-30T12:00:00Z')

const status = (over: Partial<TeslaFleetStatus> = {}): TeslaFleetStatus => ({
  provider: 'teslemetry', configured: true, blocked: null, running: false, last_sync: new Date(NOW - 5 * 60_000).toISOString(),
  last_result: { fetched: 3, new: 1, matched: 1, applied: 2, unmatched: 1, skipped_manual: 0, needs_fx: 0 }, last_error: null,
  backfill_done: true, synced_through: null, calls_today: 37, daily_call_cap: 200, retry_after: null,
  sessions: { total: 12, applied: 9, matched: 1, unmatched: 1, needs_fx: 0, skipped_manual: 1 },
  fsd: { available: true, stream: 'connected', last_sample_at: new Date(NOW - 60_000).toISOString(), samples: 1284, history_synced_at: null, last_error: null },
  ...over,
})

const tesla: FleetProviderInfo = {
  id: 'tesla_eu', label: 'Tesla Fleet API (Europe)', kind: 'direct', host: 'fleet-api.prd.eu.vn.cloud.tesla.com', auth_host: 'fleet-auth.prd.vn.cloud.tesla.com',
  charging_history: true, fsd_miles: false, token_kind: 'refresh_token', pricing_url: null, token_url: null,
}

describe('fleet providers', () => {
  it('maps the three Tesla regions onto one choice and back', () => {
    expect(choiceOf('tesla_cn')).toBe('tesla')
    expect(choiceOf('teslemetry')).toBe('teslemetry')
    expect(regionOf('tesla_eu')).toBe('eu')
    expect(providerFor('tesla', 'tesla_cn')).toBe('tesla_cn')
    expect(providerFor('tesla', 'none')).toBe('tesla_na')
    expect(providerFor('myteslamate', 'tesla_eu')).toBe('myteslamate')
  })

  it('lists the hosts and names the token', () => {
    expect(providerHosts(tesla)).toEqual(['fleet-api.prd.eu.vn.cloud.tesla.com', 'fleet-auth.prd.vn.cloud.tesla.com'])
    expect(providerHosts(undefined)).toEqual([])
    expect(tokenLabel(tesla)).toBe('Refresh token')
    expect(tokenLabel({ token_kind: 'api_token' })).toBe('API token')
    expect(tokenEnvVar('teslemetry')).toBe('APERTURE_TESLEMETRY_TOKEN')
    expect(tokenEnvVar('tesla_na')).toBe('APERTURE_TESLA_REFRESH_TOKEN')
    expect(tokenEnvVar('none')).toBeNull()
    expect(maskedToken('demo')).toBe('••••demo')
  })

  it('explains why a token cannot be saved', () => {
    const s = { provider: 'teslemetry', token: { configured: true, source: 'settings', last4: 'demo' }, writable: true, state_dir: '/data/state' } as Pick<TeslaFleetSettings, 'provider' | 'token' | 'writable' | 'state_dir'>
    expect(tokenReadOnlyReason(s)).toBeNull()
    expect(tokenReadOnlyReason({ ...s, token: { ...s.token, source: 'env' } })).toMatch(/APERTURE_TESLEMETRY_TOKEN/)
    expect(tokenReadOnlyReason({ ...s, writable: false })).toMatch(/Mount a volume at \/data\/state/)
  })

  it('says when Ultra Secure Mode blocks the connection', () => {
    expect(blockedReason({ internet_access: true, ultra_secure_locked: false })).toBeNull()
    expect(blockedReason({ internet_access: false, ultra_secure_locked: false })).toMatch(/Ultra Secure Mode/)
    expect(blockedReason({ internet_access: false, ultra_secure_locked: true })).toMatch(/APERTURE_ULTRA_SECURE/)
    expect(blockedReason({ internet_access: true, ultra_secure_locked: false }, { blocked: 'egress denied' })).toBe('Blocked: egress denied.')
  })

  it('has the comparison facts (MyTeslaMate is paid, Teslemetry alone unlocks FSD)', () => {
    const mtm = PROVIDER_FACTS.find((f) => f.choice === 'myteslamate')!
    expect(mtm.cost).toMatch(/Paid, pay-as-you-go: 500 credits for €1/)
    expect(PROVIDER_FACTS.filter((f) => f.unlocks.includes('FSD')).map((f) => f.choice)).toEqual(['teslemetry'])
  })
})

describe('fleet status lines', () => {
  it('summarises the sync', () => {
    expect(statusLine(undefined)).toBe('')
    expect(statusLine(status({ provider: 'none', configured: false }), NOW)).toMatch(/^Off/)
    expect(statusLine(status({ configured: false }), NOW)).toMatch(/Not configured/)
    const line = statusLine(status({ running: true, retry_after: new Date(NOW + 3_600_000).toISOString() }), NOW)
    expect(line).toContain('Syncing…')
    expect(line).toContain('Last sync 5 minutes ago')
    expect(line).toContain('3 fetched, 2 applied, 1 unmatched')
    expect(line).toContain('37 / 200 calls today')
    expect(line).toContain('rate limited, retrying in 1 hour')
  })

  it('counts sessions and describes the FSD stream', () => {
    expect(sessionsLine(status())).toBe('12 billed sessions · 9 applied · 1 matched only · 1 unmatched · 1 manual kept')
    expect(sessionsLine(status({ sessions: { total: 0, applied: 0, matched: 0, unmatched: 0, needs_fx: 0, skipped_manual: 0 } }))).toBeNull()
    expect(fsdLine(status(), NOW)).toBe('Streaming · last sample 1 minute ago · 1,284 samples')
    expect(fsdLine(status({ fsd: { ...status().fsd, available: false } }), NOW)).toBeNull()
  })

  it('labels session statuses and bills', () => {
    expect(sessionStatusLabel('needs_fx')).toBe('Needs exchange rate')
    expect(sessionStatusLabel('skipped_manual')).toBe('Manual cost kept')
    expect(sessionStatusTone('applied')).toBe('ok')
    expect(sessionStatusTone('needs_fx')).toBe('warn')
    expect(costSourceLabel('tesla')).toBe('Billed by Tesla')
    const b: TeslaBillBrief = { session_id: 'x', site_name: 'Demo', total: 20, currency: 'EUR', energy_kwh: 40, fx: { from: 'EUR', to: 'USD', rate: 1.0512, date: '2026-11-27', source: 'ecb' }, applied_cost: 21.02, status: 'applied' }
    expect(teslaFxLine(b.fx!, 'en-GB')).toBe('converted at ECB rate of 27 Nov 2026 (1 EUR = 1.0512 USD)')
    expect(billOutcome(b, 'USD')).toBe('$21.02 written to this session')
    expect(billOutcome({ ...b, status: 'needs_fx', fx: null, applied_cost: null }, 'USD')).toMatch(/Needs an exchange rate.*EUR to USD/)
  })
})

describe('FSD helpers', () => {
  it('formats distance in the TeslaMate unit', () => {
    expect(fsdDistance(16.09, 'km')).toBe('16.1 km')
    expect(fsdDistance(16.09, 'mi')).toBe('10.0 mi')
    expect(fsdDistance(null, 'mi')).toBe('—')
    expect(pctLabel(64.2)).toBe('64%')
    expect(pctLabel(4.25)).toBe('4.3%')
    expect(pctLabel(null)).toBe('—')
    expect(FSD_LEGEND).toBe('≈ FSD (1-mile resolution)')
  })

  // 11 points, 10 s apart, moving east along the equator
  const path: PathPoint[] = Array.from({ length: 11 }, (_, i) => [0, i * 0.01, 1_000_000 + i * 10_000, 50, 10, 0, 80])

  it('maps segment time ranges onto the path with interpolated ends', () => {
    const runs = fsdRuns(path, [{ start_ms: 1_000_000 + 15_000, end_ms: 1_000_000 + 35_000, km: 1.609 }])
    expect(runs).toHaveLength(1)
    const r = runs[0]
    expect(r.timestamps).toEqual([15_000, 20_000, 30_000, 35_000])
    expect(r.path[0][0]).toBeCloseTo(0.015)
    expect(r.path[1]).toEqual([0.02, 0])
    expect(r.path[3][0]).toBeCloseTo(0.035)
  })

  it('merges touching segments, clamps to the drive and drops empty ones', () => {
    const t = (s: number) => 1_000_000 + s * 1000
    const runs = fsdRuns(path, [
      { start_ms: t(60), end_ms: t(80), km: 1.609 },
      { start_ms: t(40), end_ms: t(60), km: 1.609 },
      { start_ms: t(90), end_ms: t(200), km: 1.609 },
      { start_ms: t(-50), end_ms: t(-10), km: 1.609 },
    ])
    expect(runs).toHaveLength(2)
    expect(runs[0].timestamps[0]).toBe(40_000)
    expect(runs[0].timestamps[runs[0].timestamps.length - 1]).toBe(80_000)
    expect(runs[1].timestamps).toEqual([90_000, 100_000])
    expect(fsdRuns(path, [])).toEqual([])
    expect(fsdRuns(path.slice(0, 1), [{ start_ms: t(0), end_ms: t(10), km: 1 }])).toEqual([])
  })
})
