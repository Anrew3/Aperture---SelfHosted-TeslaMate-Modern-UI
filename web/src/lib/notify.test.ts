import { describe, expect, it } from 'vitest'
import { isInternalNotifyUrl, notifyStatusLine, notifyUrlError, targetLabel } from './notify'

describe('isInternalNotifyUrl (private Docker network only)', () => {
  it('allows Docker service names, internal suffixes and private IP literals', () => {
    for (const u of [
      'http://ntfy/aperture', 'https://ntfy:8443/x', 'http://hooks.internal/a', 'http://ntfy.local/a', 'http://box.lan/a',
      'http://ntfy.home.arpa/a', 'http://10.0.0.5/a', 'http://172.16.0.2:8080/a', 'http://172.31.255.1/a', 'http://192.168.1.9/a',
      'http://[fd12:3456::1]/a', 'http://[fc00::2]/a',
    ]) {
      expect(isInternalNotifyUrl(u), u).toBe(true)
    }
  })
  it('blocks public hosts, public IPs and other schemes', () => {
    for (const u of [
      'https://ntfy.sh/topic', 'https://example.com/hook', 'http://8.8.8.8/a', 'http://172.32.0.1/a', 'http://11.0.0.1/a',
      'http://[2001:db8::1]/a', 'ftp://ntfy/a', 'http://ntfy.local.example.com/a', 'not a url', 'http://300.1.1.1/a',
    ]) {
      expect(isInternalNotifyUrl(u), u).toBe(false)
    }
  })
})

describe('notifyUrlError', () => {
  it('accepts internal URLs', () => {
    expect(notifyUrlError('http://ntfy/some-secret-topic')).toBeNull()
    expect(notifyUrlError('http://ntfy.lan:8080/aperture')).toBeNull()
  })
  it('rejects public hosts, other schemes, user-info, shell characters and long URLs', () => {
    expect(notifyUrlError('')).toBe('Enter a URL')
    expect(notifyUrlError('https://ntfy.sh/topic')).toMatch(/Docker network/)
    expect(notifyUrlError('ftp://ntfy/t')).toMatch(/https/)
    expect(notifyUrlError('http://user:pw@ntfy/t')).toMatch(/token/)
    expect(notifyUrlError('http://ntfy/a b')).toMatch(/spaces/)
    expect(notifyUrlError('http://ntfy/$(id)')).toMatch(/\$/)
    expect(notifyUrlError(`http://ntfy/${'a'.repeat(520)}`)).toMatch(/too long/)
  })
  it('never echoes the URL in a message', () => {
    expect(notifyUrlError('http://ntfy/topic-secret-xyz$')).not.toContain('topic-secret-xyz')
    expect(notifyUrlError('https://public.example/topic-secret-xyz')).not.toContain('topic-secret-xyz')
  })
})

describe('labels', () => {
  const target = { configured: true, source: 'settings' as const, host: 'ntfy', writable: true, state_dir: '/data/state' }
  it('shows only the host', () => {
    expect(targetLabel(target)).toBe('ntfy · saved in secrets.env')
    expect(targetLabel({ ...target, source: 'env' })).toContain('APERTURE_NOTIFY_URL')
    expect(targetLabel({ ...target, configured: false })).toBe('Not configured')
  })
  it('status line', () => {
    const now = Date.parse('2026-11-30T12:00:00Z')
    expect(notifyStatusLine({ enabled: true, target: { ...target, configured: false }, last_sent: null, last_error: null })).toMatch(/nothing is sent/)
    expect(notifyStatusLine({ enabled: false, target, last_sent: null, last_error: null })).toMatch(/^Off/)
    expect(notifyStatusLine({ enabled: true, target, last_sent: '2026-11-30T11:55:00Z', last_error: null }, now)).toBe('On. Last sent 5 min ago.')
    expect(notifyStatusLine({ enabled: true, target, last_sent: null, last_error: 'HTTP 500' })).toBe('Last delivery failed.')
  })
})
