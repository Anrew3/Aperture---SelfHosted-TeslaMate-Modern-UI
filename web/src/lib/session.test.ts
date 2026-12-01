import { afterEach, describe, expect, it, vi } from 'vitest'
import { ApiError, onUnauthorized, request } from '@/api/client'
import { canSignOut, session, signOut } from './session'

const json401 = (auth_mode?: string) =>
  vi.fn(async () => new Response(JSON.stringify({ error: { code: 'unauthorized', message: 'expired', ...(auth_mode ? { auth_mode } : {}) } }), { status: 401 }))

afterEach(() => session.reset())

describe('401 → session-expired banner', () => {
  for (const mode of ['cloudflare_access', 'pangolin', 'proxy_header'] as const) {
    it(`marks the session expired (no login redirect) for ${mode}`, async () => {
      const login = vi.fn()
      const off = onUnauthorized(login)
      const err = await request('/cars', {}, json401(mode) as unknown as typeof fetch).catch((e: unknown) => e)
      expect(err).toBeInstanceOf(ApiError)
      expect((err as ApiError).authMode).toBe(mode)
      expect(session.get()).toEqual({ authMode: mode, expired: true })
      expect(login).not.toHaveBeenCalled()
      off()
    })
  }

  it('does not show the banner or the login page for tailscale 401s', async () => {
    const login = vi.fn()
    const off = onUnauthorized(login)
    await request('/cars', {}, json401('tailscale') as unknown as typeof fetch).catch(() => {})
    expect(session.get().expired).toBe(false)
    expect(login).not.toHaveBeenCalled()
    off()
  })

  it('behind Cloudflare, retries a fetch TypeError once silently, then shows the banner', async () => {
    session.setAuthMode('cloudflare_access')
    const f = vi.fn(async () => {
      throw new TypeError('Failed to fetch')
    })
    const err = await request('/cars', {}, f as unknown as typeof fetch).catch((e: unknown) => e)
    expect(f).toHaveBeenCalledTimes(2)
    expect((err as ApiError).code).toBe('session_expired')
    expect(session.get().expired).toBe(true)
  })

  it('behind Cloudflare, a TypeError that succeeds on retry stays silent', async () => {
    session.setAuthMode('cloudflare_access')
    let n = 0
    const f = vi.fn(async () => {
      if (n++ === 0) throw new TypeError('Failed to fetch')
      return new Response('{"ok":true}', { status: 200 })
    })
    await expect(request('/cars', {}, f as unknown as typeof fetch)).resolves.toEqual({ ok: true })
    expect(session.get().expired).toBe(false)
  })

  it('outside Cloudflare, a TypeError is a plain network error (no retry, no banner)', async () => {
    session.setAuthMode('pangolin')
    const f = vi.fn(async () => {
      throw new TypeError('Failed to fetch')
    })
    const err = await request('/cars', {}, f as unknown as typeof fetch).catch((e: unknown) => e)
    expect(f).toHaveBeenCalledTimes(1)
    expect((err as ApiError).code).toBe('network')
    expect(session.get().expired).toBe(false)
  })
})

describe('sign out', () => {
  it('shows sign-out only where it can work', () => {
    expect(canSignOut({ auth_mode: 'password', logout_url: null })).toBe(true)
    expect(canSignOut({ auth_mode: 'cloudflare_access', logout_url: '/cdn-cgi/access/logout' })).toBe(true)
    expect(canSignOut({ auth_mode: 'pangolin', logout_url: null })).toBe(false)
    expect(canSignOut({ auth_mode: 'pangolin', logout_url: 'https://auth.example.com/logout' })).toBe(true)
    expect(canSignOut({ auth_mode: 'proxy_header', logout_url: null })).toBe(false)
    expect(canSignOut({ auth_mode: 'tailscale', logout_url: null })).toBe(false)
    expect(canSignOut({ auth_mode: 'none', logout_url: null })).toBe(false)
    expect(canSignOut(undefined)).toBe(false)
  })

  it('POSTs /auth/logout with the CSRF header, then navigates to logout_url', async () => {
    const order: string[] = []
    const f = vi.fn(async (url: string, init?: RequestInit) => {
      order.push(`${init?.method} ${url} ${(init?.headers as Record<string, string>)['X-Aperture']}`)
      return new Response(null, { status: 204 })
    })
    const assign = vi.fn((u: string) => order.push(`assign ${u}`))
    const r = await signOut(
      { auth_mode: 'cloudflare_access', logout_url: '/cdn-cgi/access/logout' },
      { logout: () => request('/auth/logout', { method: 'POST' }, f as unknown as typeof fetch), assign },
    )
    expect(r).toBe('external')
    expect(order).toEqual(['POST /api/v1/auth/logout 1', 'assign /cdn-cgi/access/logout'])
  })

  it('still leaves for the SSO logout_url if the POST fails', async () => {
    const assign = vi.fn()
    const r = await signOut({ auth_mode: 'pangolin', logout_url: 'https://auth.example.com/logout' }, { logout: () => Promise.reject(new Error('x')), assign })
    expect(r).toBe('external')
    expect(assign).toHaveBeenCalledWith('https://auth.example.com/logout')
  })

  it('returns to the login page in password mode', async () => {
    const assign = vi.fn()
    const r = await signOut({ auth_mode: 'password', logout_url: null }, { logout: async () => undefined, assign })
    expect(r).toBe('login')
    expect(assign).not.toHaveBeenCalled()
  })
})
