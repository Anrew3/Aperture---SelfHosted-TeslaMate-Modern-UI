import { afterEach, describe, expect, it } from 'vitest'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { SecuritySettings } from '@/api/types'
import { qk } from '@/api/queries'
import { mockSecurity, mockUpdateSecurity, resetMockSecurity } from '@/mocks/control'
import { UltraSecureGroup } from './PrivacySection'

function render(s: SecuritySettings) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, enabled: false } } })
  qc.setQueryData(qk.security, s)
  return renderToStaticMarkup(createElement(QueryClientProvider, { client: qc }, createElement(UltraSecureGroup)))
}

/** aria-checked / data-disabled of the switch with this label. */
function sw(html: string, label: string) {
  const m = new RegExp(`<button[^>]*aria-label="${label}"[^>]*>`).exec(html)?.[0] ?? ''
  return { checked: /aria-checked="true"/.test(m), disabled: /disabled=""/.test(m) }
}

afterEach(() => resetMockSecurity())

describe('Settings → Privacy & Security: Ultra Secure Mode', () => {
  it('off: master switch with the description, both sub-switches on, blocked services listed', () => {
    const html = render(mockSecurity())
    expect(html).toContain('Ultra Secure Mode')
    expect(html).toContain('Aperture won&#x27;t contact the internet and can&#x27;t send any command to your car. TeslaMate data keeps working.')
    expect(sw(html, 'Ultra Secure Mode')).toEqual({ checked: false, disabled: false })
    expect(sw(html, 'Internet Access')).toEqual({ checked: true, disabled: false })
    expect(sw(html, 'Vehicle Controls')).toEqual({ checked: true, disabled: false })
    for (const s of ['DCFC Tracker', 'Ion&#x27;s cloud provider', 'NHTSA', 'EIA', 'ECB', 'Tesla Connection']) expect(html).toContain(s)
    expect(html).toContain('Cloudflare sign-in keys stay reachable if you use Cloudflare Access.')
    expect(html).toContain('data-state="off"')
  })

  it('on (instant, no confirmation): sub-switches off and disabled', () => {
    const r = mockUpdateSecurity({ ultra_secure: true })
    expect('ok' in r).toBe(true)
    const html = render(mockSecurity())
    expect(html).toContain('data-state="on"')
    expect(sw(html, 'Ultra Secure Mode')).toEqual({ checked: true, disabled: false })
    expect(sw(html, 'Internet Access')).toEqual({ checked: false, disabled: true })
    expect(sw(html, 'Vehicle Controls')).toEqual({ checked: false, disabled: true })
    expect(html).toContain('forced off by Ultra Secure Mode')
  })

  it('off needs confirm: true (the confirmation sheet)', () => {
    mockUpdateSecurity({ ultra_secure: true })
    expect(mockUpdateSecurity({ ultra_secure: false })).toEqual({ error: [400, 'confirmation_required', expect.any(String)] })
    const r = mockUpdateSecurity({ ultra_secure: false, confirm: true })
    expect('ok' in r && r.ok.effective.internet).toBe(true)
  })

  it('locked by APERTURE_ULTRA_SECURE: on, every switch disabled, lock note, loosening refused', () => {
    const s: SecuritySettings = { ...mockSecurity(), ultra_secure: true, locked: true, effective: { internet: false, vehicle_controls: false } }
    const html = render(s)
    expect(html).toContain('data-state="locked"')
    expect(html).toContain('Locked by APERTURE_ULTRA_SECURE')
    expect(sw(html, 'Ultra Secure Mode')).toEqual({ checked: true, disabled: true })
    expect(sw(html, 'Internet Access').disabled).toBe(true)
    expect(sw(html, 'Vehicle Controls').disabled).toBe(true)
  })
})
