import { beforeEach, describe, expect, it } from 'vitest'
import { applyDemoChange, KEYS, readDemoState, resetDemoSession } from './state'

class MemStore {
  m = new Map<string, string>()
  get length() {
    return this.m.size
  }
  key(i: number) {
    return [...this.m.keys()][i] ?? null
  }
  getItem(k: string) {
    return this.m.get(k) ?? null
  }
  setItem(k: string, v: string) {
    this.m.set(k, v)
  }
  removeItem(k: string) {
    this.m.delete(k)
  }
}

describe('demo controls state', () => {
  let s: MemStore
  beforeEach(() => {
    s = new MemStore()
  })

  it('defaults to a parked, charging car with controls, no auth and no expiry', () => {
    expect(readDemoState(s)).toEqual({ phase: 'charging', control: true, auth: 'none', expired: false, ultraLocked: false })
  })

  it('falls back to defaults when storage is unavailable', () => {
    expect(readDemoState(null)).toEqual({ phase: 'charging', control: true, auth: 'none', expired: false, ultraLocked: false })
    expect(applyDemoChange({ type: 'phase', phase: 'driving' }, null).phase).toBe('charging')
  })

  it('pins and unpins the car phase', () => {
    expect(applyDemoChange({ type: 'phase', phase: 'navigating' }, s).phase).toBe('navigating')
    expect(s.getItem(KEYS.phase)).toBe('navigating')
    expect(applyDemoChange({ type: 'phase', phase: 'charging' }, s).phase).toBe('charging')
    expect(s.getItem(KEYS.phase)).toBeNull()
  })

  it('ignores unknown stored values', () => {
    s.setItem(KEYS.phase, 'flying')
    s.setItem(KEYS.auth, 'kerberos')
    expect(readDemoState(s)).toMatchObject({ phase: 'charging', auth: 'none' })
  })

  it('toggles car control', () => {
    expect(applyDemoChange({ type: 'control', on: false }, s).control).toBe(false)
    expect(s.getItem(KEYS.control)).toBe('off')
    expect(applyDemoChange({ type: 'control', on: true }, s).control).toBe(true)
  })

  it('switching auth signs out and clears an expiry', () => {
    s.setItem(KEYS.signedIn, '1')
    s.setItem(KEYS.expire, '1')
    const st = applyDemoChange({ type: 'auth', auth: 'password' }, s)
    expect(st).toMatchObject({ auth: 'password', expired: false })
    expect(s.getItem(KEYS.signedIn)).toBeNull()
  })

  it('session expiry moves a non-SSO mode to Cloudflare Access', () => {
    expect(applyDemoChange({ type: 'expire' }, s)).toMatchObject({ auth: 'cloudflare_access', expired: true })
  })

  it('session expiry keeps an SSO mode', () => {
    applyDemoChange({ type: 'auth', auth: 'pangolin' }, s)
    expect(applyDemoChange({ type: 'expire' }, s)).toMatchObject({ auth: 'pangolin', expired: true })
  })

  it('a reload resets the session and seeds from URL params', () => {
    s.setItem(KEYS.expire, '1')
    s.setItem(KEYS.control, 'off')
    s.setItem('aperture.theme', 'dark')
    s.setItem('other.key', 'kept')
    const clean = resetDemoSession(s, 'https://example.test/aperture/drives/1?mockPhase=charging&x=1#top')
    expect(clean).toBe('/aperture/drives/1?x=1#top')
    expect(readDemoState(s)).toEqual({ phase: 'charging', control: true, auth: 'none', expired: false, ultraLocked: false })
    expect(s.getItem('aperture.theme')).toBeNull()
    expect(s.getItem('other.key')).toBe('kept')
  })

  it('leaves the URL alone without mock params', () => {
    expect(resetDemoSession(s, 'https://example.test/aperture/')).toBeNull()
  })
})
