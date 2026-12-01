import { describe, expect, it } from 'vitest'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { Health, MirrorStatus, Settings } from '@/api/types'
import { qk } from '@/api/queries'
import { settings as mockSettings } from '@/mocks/data'
import { DataSourceSection } from './DataSourceSection'

const health = (source?: Health['source']): Health =>
  ({ status: 'ok', db: true, mqtt: source !== 'teslamateapi', version: 'test', teslamate_schema: 'ok', car_control: 'disabled', ...(source ? { source } : {}) }) as Health

const mirror = (over: Partial<MirrorStatus> = {}): MirrorStatus => ({
  source: 'teslamateapi', host: 'demo.api.myteslamate.com', auth: 'basic', token_last4: 'x7Qe', reachable: true, blocked_reason: null, syncing: false,
  last_sync_at: '2026-11-30T12:00:00Z', last_success_at: '2026-11-30T12:00:00Z', last_error: null, live_polled_at: null,
  counts: { cars: 1, drives: 3000, drives_with_path: 1234, charges: 820, charges_with_curve: 310, updates: 14 },
  backfill_complete: false,
  ...over,
})

function render(h: Health, m?: MirrorStatus, viewOnly = false) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, enabled: false } } })
  qc.setQueryData<Settings>(qk.settings, { ...mockSettings, view_only: viewOnly })
  qc.setQueryData(qk.health, h)
  if (m) qc.setQueryData(qk.mirror, m)
  return renderToStaticMarkup(createElement(QueryClientProvider, { client: qc }, createElement(DataSourceSection)))
}

describe('Settings → Data source', () => {
  it('TeslaMate mode (and an older backend without Health.source): direct database, no mirror details', () => {
    for (const h of [health('teslamate'), health()]) {
      const html = render(h)
      expect(html).toContain('data-data-source="teslamate"')
      expect(html).toContain('TeslaMate (direct database)')
      expect(html).not.toContain('Sync now')
      expect(html).toContain('APERTURE_SOURCE')
      expect(html).toContain('docs/MIRROR.md')
    }
  })

  it('mirror mode: host, auth, masked token, connection, last sync, progress and Sync now', () => {
    const html = render(health('teslamateapi'), mirror())
    expect(html).toContain('data-data-source="teslamateapi"')
    expect(html).toContain('TeslaMateApi mirror')
    expect(html).toContain('demo.api.myteslamate.com')
    expect(html).toContain('Basic Auth')
    expect(html).toContain('••••x7Qe')
    expect(html).toContain('Reachable')
    expect(html).toContain('1,234 of 3,000')
    expect(html).toContain('310 of 820')
    expect(html).toContain('aria-valuenow="41"')
    expect(html).toMatch(/<button[^>]*data-mirror-sync[^>]*>.*?Sync now<\/button>/)
    expect(html).not.toMatch(/<button[^>]*disabled=""[^>]*data-mirror-sync/)
    expect(html).toContain('docs/MIRROR.md')
  })

  it('shows the last error, a blocked reason (sync disabled) and a finished import', () => {
    const html = render(
      health('teslamateapi'),
      mirror({ reachable: false, last_error: 'HTTP 401 from TeslaMateApi', blocked_reason: 'Ultra Secure Mode is on', backfill_complete: true,
        counts: { cars: 1, drives: 10, drives_with_path: 10, charges: 4, charges_with_curve: 4, updates: 1 } }),
    )
    expect(html).toContain('HTTP 401 from TeslaMateApi')
    expect(html).toContain('data-blocked-notice')
    expect(html).toContain('Ultra Secure Mode is on')
    expect(html).toContain('Blocked')
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*>.*?Sync now<\/button>/)
    expect(html).toContain('Every drive has its route')
  })

  it('bearer auth labels the secret "Token"', () => {
    const html = render(health('teslamateapi'), mirror({ auth: 'bearer' }))
    expect(html).toContain('Bearer token')
    expect(html).toContain('>Token<')
  })

  it('View-only mode hides Sync now but keeps the status', () => {
    const html = render(health('teslamateapi'), mirror(), true)
    expect(html).not.toContain('Sync now')
    expect(html).toContain('1,234 of 3,000')
  })
})
