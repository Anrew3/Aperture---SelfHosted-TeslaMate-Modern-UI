import { describe, expect, it, vi } from 'vitest'
import { ApiError, buildQuery, onUnauthorized, request } from './client'
import { session } from '@/lib/session'

function mockFetch(status: number, body: unknown, statusText = '') {
  return vi.fn(async (_url: string, _init?: RequestInit) =>
    new Response(body === undefined ? null : typeof body === 'string' ? body : JSON.stringify(body), { status, statusText }),
  )
}

describe('api client', () => {
  it('builds query strings, skipping empty values and joining arrays', () => {
    expect(buildQuery({ a: 1, b: undefined, c: null, d: '', e: [1, 2, 3], f: [] })).toBe('?a=1&e=1%2C2%2C3')
    expect(buildQuery({})).toBe('')
  })

  it('GET sends no CSRF header and uses same-origin credentials', async () => {
    const f = mockFetch(200, { ok: true })
    const r = await request<{ ok: boolean }>('/health', {}, f as unknown as typeof fetch)
    expect(r.ok).toBe(true)
    const [url, init] = f.mock.calls[0]
    expect(url).toBe('/api/v1/health')
    expect(init?.credentials).toBe('same-origin')
    expect((init?.headers as Record<string, string>)['X-Aperture']).toBeUndefined()
  })

  it('mutating requests send X-Aperture: 1 and a JSON body', async () => {
    const f = mockFetch(200, { id: 1 })
    await request('/charges/1', { method: 'PATCH', body: { cost: 1.5 } }, f as unknown as typeof fetch)
    const [, init] = f.mock.calls[0]
    const h = init?.headers as Record<string, string>
    expect(h['X-Aperture']).toBe('1')
    expect(h['Content-Type']).toBe('application/json')
    expect(init?.body).toBe('{"cost":1.5}')
  })

  it('parses the error envelope into ApiError', async () => {
    const f = mockFetch(403, { error: { code: 'csrf', message: 'Missing X-Aperture header' } })
    await expect(request('/geofences', { method: 'POST', body: {} }, f as unknown as typeof fetch)).rejects.toMatchObject({
      name: 'ApiError',
      status: 403,
      code: 'csrf',
      message: 'Missing X-Aperture header',
    })
  })

  it('handles non-JSON errors and 204', async () => {
    const f = mockFetch(502, 'Bad gateway', 'Bad Gateway')
    const err = (await request('/x', {}, f as unknown as typeof fetch).catch((e: unknown) => e)) as ApiError
    expect(err).toBeInstanceOf(ApiError)
    expect(err.code).toBe('http_502')
    const g = vi.fn(async () => new Response(null, { status: 204 }))
    await expect(request('/geofences/1', { method: 'DELETE' }, g as unknown as typeof fetch)).resolves.toBeUndefined()
  })

  it('notifies unauthorized listeners on a password-mode (or mode-less) 401', async () => {
    session.reset()
    const spy = vi.fn()
    const off = onUnauthorized(spy)
    await request('/cars', {}, mockFetch(401, { error: { code: 'unauthorized', message: 'nope', auth_mode: 'password' } }) as unknown as typeof fetch).catch(() => {})
    await request('/cars', {}, mockFetch(401, { error: { code: 'unauthorized', message: 'nope' } }) as unknown as typeof fetch).catch(() => {})
    expect(spy).toHaveBeenCalledTimes(2)
    expect(session.get().expired).toBe(false)
    off()
  })

  it('maps network failures to code "network"', async () => {
    const f = vi.fn(async () => {
      throw new TypeError('Failed to fetch')
    })
    await expect(request('/cars', {}, f as unknown as typeof fetch)).rejects.toMatchObject({ code: 'network', status: 0 })
  })
})
