import type { AuthMode, Me } from '@/api/types'

/**
 * Mock auth switches (dev only), remembered for the tab session:
 *   ?mockAuth=cloudflare_access|pangolin|proxy_header|tailscale|password|none
 *   ?mockExpire=1        → every /api call returns 401 with auth_mode (session expired)
 *   ?mockExpire=network  → every /api call fails like a cross-origin redirect (TypeError)
 *   ?mockExpire=0        → back to normal
 *   ?mockLogoutUrl=/path → logout_url for pangolin / proxy_header
 */
const MODES: AuthMode[] = ['cloudflare_access', 'pangolin', 'proxy_header', 'tailscale', 'password', 'none']

export function param(name: string, key: string): string | null {
  try {
    const q = new URL(window.location.href).searchParams.get(name)
    if (q !== null) window.sessionStorage.setItem(key, q)
    return window.sessionStorage.getItem(key)
  } catch {
    return null
  }
}
function store(key: string, value: string | null) {
  try {
    if (value === null) window.sessionStorage.removeItem(key)
    else window.sessionStorage.setItem(key, value)
  } catch {
    /* ignore */
  }
}

export function mockAuthMode(): AuthMode {
  const v = param('mockAuth', 'aperture.mockAuth')
  return v && (MODES as string[]).includes(v) ? (v as AuthMode) : 'none'
}

export function mockExpire(): 'none' | '401' | 'network' {
  const v = param('mockExpire', 'aperture.mockExpire')
  return v === '1' ? '401' : v === 'network' ? 'network' : 'none'
}

export function mockMe(): Me {
  const mode = mockAuthMode()
  const logout = param('mockLogoutUrl', 'aperture.mockLogoutUrl')
  switch (mode) {
    case 'cloudflare_access':
      return { user: 'you@example.com', auth_mode: mode, logout_url: '/cdn-cgi/access/logout' }
    case 'pangolin':
    case 'proxy_header':
      return { user: 'you@example.com', auth_mode: mode, logout_url: logout || null }
    case 'tailscale':
      return { user: 'you@example.com', auth_mode: mode, logout_url: null }
    case 'password':
      return { user: 'admin', auth_mode: mode, logout_url: null }
    default:
      return { user: 'demo@example.com', auth_mode: 'none', logout_url: null }
  }
}

/** Password mode: signed-in flag for this tab. */
export const passwordSession = {
  signedIn(): boolean {
    try {
      return window.sessionStorage.getItem('aperture.mockSignedIn') === '1'
    } catch {
      return false
    }
  },
  set(v: boolean) {
    store('aperture.mockSignedIn', v ? '1' : null)
  },
}
