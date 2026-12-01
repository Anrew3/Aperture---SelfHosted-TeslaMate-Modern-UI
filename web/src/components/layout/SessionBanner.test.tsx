import { afterEach, describe, expect, it } from 'vitest'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { request } from '@/api/client'
import { session } from '@/lib/session'
import { SessionBanner } from './SessionBanner'

afterEach(() => session.reset())

const render = () => renderToStaticMarkup(createElement(SessionBanner))

describe('SessionBanner', () => {
  it('renders nothing while the session is fine', () => {
    expect(render()).toBe('')
  })

  it('appears after an SSO 401, with Cloudflare wording and a Reload action', async () => {
    const f = async () => new Response(JSON.stringify({ error: { code: 'unauthorized', message: 'x', auth_mode: 'cloudflare_access' } }), { status: 401 })
    await request('/cars', {}, f as unknown as typeof fetch).catch(() => {})
    const html = render()
    expect(html).toContain('role="alert"')
    expect(html).toContain('Your Cloudflare session expired.')
    expect(html).toContain('Reload')
  })

  it('uses generic wording for Pangolin', async () => {
    const f = async () => new Response(JSON.stringify({ error: { code: 'unauthorized', message: 'x', auth_mode: 'pangolin' } }), { status: 401 })
    await request('/cars', {}, f as unknown as typeof fetch).catch(() => {})
    expect(render()).toContain('Your session expired.')
  })
})
