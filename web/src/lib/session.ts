import { useSyncExternalStore } from 'react'
import type { AuthMode, Me } from '@/api/types'

/** Modes where an external proxy owns the login (no Aperture password form). */
export const SSO_MODES: readonly AuthMode[] = ['cloudflare_access', 'pangolin', 'proxy_header']
export const isSsoMode = (m: AuthMode | null | undefined): m is 'cloudflare_access' | 'pangolin' | 'proxy_header' =>
  m != null && (SSO_MODES as readonly string[]).includes(m)

export interface SessionState {
  /** last known auth mode (from /auth/me or a 401 body) */
  authMode: AuthMode | null
  /** the proxy session expired: show the banner, pause polling and SSE */
  expired: boolean
}

let state: SessionState = { authMode: null, expired: false }
const listeners = new Set<() => void>()
function emit(next: SessionState) {
  if (next.authMode === state.authMode && next.expired === state.expired) return
  state = next
  listeners.forEach((l) => l())
}

export const session = {
  get: (): SessionState => state,
  subscribe(fn: () => void): () => void {
    listeners.add(fn)
    return () => listeners.delete(fn)
  },
  setAuthMode(mode: AuthMode) {
    emit({ ...state, authMode: mode })
  },
  markExpired(mode?: AuthMode | null) {
    emit({ authMode: mode ?? state.authMode, expired: true })
  },
  /** test helper */
  reset() {
    emit({ authMode: null, expired: false })
  },
}

export function useSession(): SessionState {
  return useSyncExternalStore(session.subscribe, session.get, session.get)
}

export function ssoProviderName(mode: AuthMode | null | undefined): string {
  switch (mode) {
    case 'cloudflare_access':
      return 'Cloudflare Access'
    case 'pangolin':
      return 'Pangolin'
    case 'proxy_header':
      return 'your SSO proxy'
    case 'tailscale':
      return 'Tailscale'
    case 'password':
      return 'password'
    default:
      return 'no authentication (development)'
  }
}

/** Whether a "Sign out" control makes sense for this identity (docs/API.md "UI behaviour"). */
export function canSignOut(me: Pick<Me, 'auth_mode' | 'logout_url'> | undefined): boolean {
  if (!me) return false
  switch (me.auth_mode) {
    case 'password':
    case 'cloudflare_access':
      return true
    case 'pangolin':
    case 'proxy_header':
      return me.logout_url != null
    default:
      return false
  }
}

/**
 * Sign out: POST /auth/logout, then leave for the proxy's logout URL when there is one.
 * Returns where the caller should go when no external navigation happened.
 */
export async function signOut(
  me: Pick<Me, 'auth_mode' | 'logout_url'>,
  deps: { logout: () => Promise<unknown>; assign: (url: string) => void },
): Promise<'external' | 'login' | 'stay'> {
  try {
    await deps.logout()
  } catch {
    /* still leave: the proxy logout is what ends an SSO session */
  }
  if (me.logout_url) {
    deps.assign(me.logout_url)
    return 'external'
  }
  return me.auth_mode === 'password' ? 'login' : 'stay'
}
