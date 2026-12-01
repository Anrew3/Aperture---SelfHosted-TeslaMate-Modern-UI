// Demo controls state for the GitHub Pages demo. The MSW mocks read these sessionStorage keys on
// every request (see src/mocks/auth.ts, control.ts, data.ts), so switching only writes a key and
// refetches. Nothing is kept beyond this tab, and a reload starts the demo over.
import type { AuthMode } from '@/api/types'

/** The demo opens parked at Home and charging; only driving/navigating move the car. */
export type DemoPhase = 'charging' | 'done' | 'driving' | 'navigating' | 'asleep'
export const DEFAULT_PHASE: DemoPhase = 'charging'

export const DEMO_PHASES: { value: DemoPhase; label: string }[] = [
  { value: 'charging', label: 'Charging' },
  { value: 'done', label: 'Charged' },
  { value: 'driving', label: 'Driving' },
  { value: 'navigating', label: 'Navigating' },
  { value: 'asleep', label: 'Asleep' },
]

export const DEMO_AUTH_MODES: { value: AuthMode; label: string }[] = [
  { value: 'none', label: 'None' },
  { value: 'password', label: 'Password' },
  { value: 'cloudflare_access', label: 'Cloudflare' },
  { value: 'pangolin', label: 'Pangolin' },
  { value: 'proxy_header', label: 'SSO header' },
  { value: 'tailscale', label: 'Tailscale' },
]

export interface DemoState {
  phase: DemoPhase
  control: boolean
  auth: AuthMode
  expired: boolean
  /** as if APERTURE_ULTRA_SECURE=on: Ultra Secure Mode locked on */
  ultraLocked: boolean
}

/** sessionStorage keys shared with the mocks, and the URL params that seed them. */
export const KEYS = {
  phase: 'aperture.mockPhase',
  control: 'aperture.mockControl',
  auth: 'aperture.mockAuth',
  expire: 'aperture.mockExpire',
  signedIn: 'aperture.mockSignedIn',
  ultraLocked: 'aperture.mockUltraLocked',
} as const
const URL_PARAMS: Record<string, string> = {
  mockPhase: KEYS.phase,
  mockControl: KEYS.control,
  mockAuth: KEYS.auth,
  mockExpire: KEYS.expire,
  mockUltraLocked: KEYS.ultraLocked,
  mockCommands: 'aperture.mockCommands',
  mockLogoutUrl: 'aperture.mockLogoutUrl',
  mockUltraSecure: 'aperture.mockUltraSecure',
}

type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem' | 'key' | 'length'>

function session(): Store | null {
  try {
    return window.sessionStorage
  } catch {
    return null
  }
}
function get(s: Store | null, k: string): string | null {
  try {
    return s?.getItem(k) ?? null
  } catch {
    return null
  }
}
function put(s: Store | null, k: string, v: string | null) {
  try {
    if (v === null) s?.removeItem(k)
    else s?.setItem(k, v)
  } catch {
    /* storage unavailable: the demo just keeps its defaults */
  }
}

export function readDemoState(s: Store | null = session()): DemoState {
  const phase = get(s, KEYS.phase)
  const auth = get(s, KEYS.auth)
  return {
    phase: DEMO_PHASES.some((p) => p.value === phase) ? (phase as DemoPhase) : DEFAULT_PHASE,
    control: get(s, KEYS.control) !== 'off' && get(s, KEYS.control) !== 'notcompiled',
    auth: DEMO_AUTH_MODES.some((m) => m.value === auth) ? (auth as AuthMode) : 'none',
    expired: get(s, KEYS.expire) === '1',
    ultraLocked: get(s, KEYS.ultraLocked) === '1',
  }
}

export type DemoChange =
  | { type: 'phase'; phase: DemoPhase }
  | { type: 'control'; on: boolean }
  | { type: 'auth'; auth: AuthMode }
  | { type: 'expire' }
  | { type: 'ultraLocked'; on: boolean }

const SSO: AuthMode[] = ['cloudflare_access', 'pangolin', 'proxy_header']

/** Write one change for the mocks to pick up; returns the new state. */
export function applyDemoChange(change: DemoChange, s: Store | null = session()): DemoState {
  switch (change.type) {
    case 'phase':
      put(s, KEYS.phase, change.phase === DEFAULT_PHASE ? null : change.phase)
      break
    case 'control':
      put(s, KEYS.control, change.on ? 'on' : 'off')
      break
    case 'ultraLocked':
      put(s, KEYS.ultraLocked, change.on ? '1' : null)
      break
    case 'auth':
      put(s, KEYS.auth, change.auth)
      put(s, KEYS.signedIn, null)
      put(s, KEYS.expire, null)
      break
    case 'expire':
      // An expiry banner only exists behind an SSO proxy; pick Cloudflare Access if needed.
      if (!SSO.includes(readDemoState(s).auth)) put(s, KEYS.auth, 'cloudflare_access')
      put(s, KEYS.expire, '1')
      break
  }
  return readDemoState(s)
}

/**
 * Start every page load fresh: drop the previous demo session's `aperture.*` keys, then seed from
 * any `?mock*` params (kept for screenshots and links) and remove them from the URL so later
 * switches are not overridden. Returns the cleaned URL (or null when nothing changed).
 */
export function resetDemoSession(s: Store | null = session(), href: string | null = currentHref()): string | null {
  try {
    const stale: string[] = []
    for (let i = 0; s && i < s.length; i++) {
      const k = s.key(i)
      if (k?.startsWith('aperture.')) stale.push(k)
    }
    stale.forEach((k) => put(s, k, null))
  } catch {
    /* ignore */
  }
  if (!href) return null
  const url = new URL(href)
  let changed = false
  for (const [param, key] of Object.entries(URL_PARAMS)) {
    const v = url.searchParams.get(param)
    if (v === null) continue
    put(s, key, v)
    url.searchParams.delete(param)
    changed = true
  }
  if (!changed) return null
  const clean = `${url.pathname}${url.search}${url.hash}`
  try {
    window.history.replaceState(window.history.state, '', clean)
  } catch {
    /* not in a browser (tests) */
  }
  return clean
}

function currentHref(): string | null {
  try {
    return window.location.href
  } catch {
    return null
  }
}
