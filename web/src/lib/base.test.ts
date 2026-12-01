import { describe, expect, it } from 'vitest'
import { normalizeBase, routerBasepath, stripBase, withBase } from './base'

describe('base path helpers', () => {
  it('normalises bases', () => {
    expect(normalizeBase('/')).toBe('/')
    expect(normalizeBase('')).toBe('/')
    expect(normalizeBase('aperture')).toBe('/aperture/')
    expect(normalizeBase('/aperture')).toBe('/aperture/')
    expect(normalizeBase('/aperture/')).toBe('/aperture/')
  })

  it('is the identity at the root base (production)', () => {
    expect(withBase('/api/v1', '/')).toBe('/api/v1')
    expect(withBase('/fonts/noto/0-255.pbf', '/')).toBe('/fonts/noto/0-255.pbf')
    expect(stripBase('/drives/112', '/')).toBe('/drives/112')
    expect(routerBasepath('/')).toBeUndefined()
  })

  it('prefixes app paths under the demo base', () => {
    expect(withBase('/api/v1', '/aperture/')).toBe('/aperture/api/v1')
    expect(withBase('tiles/basemap.pmtiles', '/aperture/')).toBe('/aperture/tiles/basemap.pmtiles')
    expect(withBase('mockServiceWorker.js', '/aperture/')).toBe('/aperture/mockServiceWorker.js')
    expect(withBase('/', '/aperture/')).toBe('/aperture/')
  })

  it('leaves absolute URLs alone', () => {
    expect(withBase('https://example.com/x', '/aperture/')).toBe('https://example.com/x')
    expect(withBase('pmtiles://x', '/aperture/')).toBe('pmtiles://x')
  })

  it('strips the base from pathnames', () => {
    expect(stripBase('/aperture/drives/112', '/aperture/')).toBe('/drives/112')
    expect(stripBase('/aperture/', '/aperture/')).toBe('/')
    expect(stripBase('/aperture', '/aperture/')).toBe('/')
    expect(stripBase('/aperture/login', '/aperture/')).toBe('/login')
    expect(stripBase('/other', '/aperture/')).toBe('/other')
  })

  it('derives the router basepath', () => {
    expect(routerBasepath('/aperture/')).toBe('/aperture')
  })
})
