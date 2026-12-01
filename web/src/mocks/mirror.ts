// MSW mocks for the "TeslaMateApi mirror" data source (docs/API.md "Data source: TeslaMateApi mirror").
// Dev/demo only: nothing here contacts MyTeslaMate or any TeslaMateApi. Fake host only.
//
// Mock switch, remembered for the tab session (like ?mockControl / ?mockViewOnlyLocked):
//   ?mockSource=teslamate  → TeslaMate's own database (default)
//   ?mockSource=mirror     → TeslaMateApi mirror, history fully imported
//   ?mockSource=importing  → TeslaMateApi mirror, first import still running (the banner shows)
import { delay, http, HttpResponse } from 'msw'
import { API_BASE } from '@/api/client'
import type { DataSource, MirrorStatus } from '@/api/types'
import { param } from './auth'
import { mockInternet } from './control'
import { charges, drives } from './data'

export type MockSourceMode = 'teslamate' | 'mirror' | 'importing'
export const MOCK_SOURCE_KEY = 'aperture.mockSource'
export const MOCK_TMAPI_HOST = 'demo.api.myteslamate.com'

/** Test hook: overrides the URL/session switch (null = use the switch). */
let forced: MockSourceMode | null = null
export function setMockSource(mode: MockSourceMode | null) {
  forced = mode
  resetMockMirror()
}

export function mockSourceMode(): MockSourceMode {
  if (forced) return forced
  const v = param('mockSource', MOCK_SOURCE_KEY)
  return v === 'mirror' || v === 'importing' ? v : 'teslamate'
}
export const mockSource = (): DataSource => (mockSourceMode() === 'teslamate' ? 'teslamate' : 'teslamateapi')

// ---- state: the import advances on its own (≈ 2 drives/s) and by 300 details per "Sync now", like the backend's per-run cap.
const IMPORT = { drives: 3000, charges: 820, startDrives: 1234, startCharges: 310 }
const RUN_CAP = 300
const SYNC_MS = 2_500
const state = { startedAt: 0, extra: 0, syncUntil: 0, lastSyncAt: 0 }

export function resetMockMirror() {
  Object.assign(state, { startedAt: 0, extra: 0, syncUntil: 0, lastSyncAt: 0 })
}

const iso = (t: number) => new Date(t).toISOString()

export function mirrorStatus(now = Date.now()): MirrorStatus {
  const mode = mockSourceMode()
  if (mode === 'teslamate')
    return {
      source: 'teslamate', host: null, auth: null, token_last4: null, reachable: null, blocked_reason: null, syncing: false,
      last_sync_at: null, last_success_at: null, last_error: null, live_polled_at: null,
      counts: { cars: 0, drives: 0, drives_with_path: 0, charges: 0, charges_with_curve: 0, updates: 0 }, backfill_complete: true,
    }
  state.startedAt ||= now
  state.lastSyncAt ||= now - 3 * 60_000
  const net = mockInternet()
  let counts: MirrorStatus['counts']
  if (mode === 'importing') {
    const done = Math.min(IMPORT.drives, IMPORT.startDrives + state.extra + Math.floor((now - state.startedAt) / 500))
    const ratio = done / IMPORT.drives
    const curves = Math.min(IMPORT.charges, Math.max(IMPORT.startCharges, Math.round(IMPORT.charges * ratio)))
    counts = { cars: 1, drives: IMPORT.drives, drives_with_path: done, charges: IMPORT.charges, charges_with_curve: curves, updates: 14 }
  } else {
    counts = { cars: 1, drives: drives.length, drives_with_path: drives.length, charges: charges.length, charges_with_curve: charges.length, updates: 14 }
  }
  const syncing = net && now < state.syncUntil
  return {
    source: 'teslamateapi',
    host: MOCK_TMAPI_HOST,
    auth: 'basic',
    token_last4: 'x7Qe',
    reachable: net,
    blocked_reason: net ? null : 'Ultra Secure Mode is on: internet access is off',
    syncing,
    last_sync_at: iso(state.lastSyncAt),
    last_success_at: net ? iso(state.lastSyncAt) : iso(state.lastSyncAt - 3600_000),
    last_error: null,
    live_polled_at: net ? iso(now - 12_000) : null,
    counts,
    backfill_complete: counts.drives_with_path >= counts.drives && counts.charges_with_curve >= counts.charges,
  }
}

/** POST /mirror/sync: 404 in "teslamate" mode, 409 busy while a run is active, else 202. */
export function mockMirrorSync(now = Date.now()): [number, MirrorStatus | { error: { code: string; message: string } }] {
  if (mockSourceMode() === 'teslamate') return [404, { error: { code: 'not_found', message: 'Not found' } }]
  if (now < state.syncUntil) return [409, { error: { code: 'busy', message: 'A sync is already running' } }]
  mirrorStatus(now) // initialise the clock
  state.lastSyncAt = now
  if (mockInternet()) {
    state.syncUntil = now + SYNC_MS
    if (mockSourceMode() === 'importing') state.extra += RUN_CAP
  }
  return [202, mirrorStatus(now)]
}

const latency = () => delay(120 + Math.random() * 200)

export const makeMirrorHandlers = (API = API_BASE) => [
  http.get(`${API}/mirror`, async () => {
    await latency()
    return HttpResponse.json(mirrorStatus())
  }),
  http.post(`${API}/mirror/sync`, async ({ request }) => {
    if (request.headers.get('X-Aperture') !== '1') return HttpResponse.json({ error: { code: 'csrf', message: 'Missing X-Aperture header' } }, { status: 403 })
    await latency()
    const [status, body] = mockMirrorSync()
    return HttpResponse.json(body, { status })
  }),
]

export const mirrorHandlers = makeMirrorHandlers()
