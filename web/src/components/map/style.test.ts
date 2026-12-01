import { describe, expect, it, vi } from 'vitest'

vi.stubGlobal('window', { location: { origin: 'http://aperture.test' } })

describe('buildMapStyle', async () => {
  const { buildMapStyle } = await import('./style')
  // style-spec ships with maplibre-gl as a transitive dependency
  const spec = (await import('@maplibre/maplibre-gl-style-spec')) as unknown as { validateStyleMin: (s: unknown) => { message: string }[] }

  it('builds a valid tile-less fallback style', () => {
    const s = buildMapStyle({ pmtilesUrl: null, dark: true })
    expect(s.sources).toEqual({})
    expect(spec.validateStyleMin(s)).toEqual([])
  })

  for (const dark of [true, false]) {
    it(`builds a valid offline ${dark ? 'dark' : 'light'} pmtiles style`, () => {
      const s = buildMapStyle({ pmtilesUrl: '/tiles/basemap.pmtiles', dark })
      expect(spec.validateStyleMin(s)).toEqual([])
      const json = JSON.stringify(s)
      // No remote glyphs/sprites/tiles: only our custom protocols.
      expect(s.sprite).toBeUndefined()
      expect(s.glyphs).toBe('aperture-glyphs://{fontstack}/{range}')
      expect(json).toContain('pmtiles://http://aperture.test/tiles/basemap.pmtiles')
      expect(json).not.toMatch(/https?:\/\/(?!aperture\.test)/)
      expect(s.layers.some((l) => l.layout && Object.keys(l.layout).some((k) => k.startsWith('icon-')))).toBe(false)
      // City and town names stay (their townspot icon needs a sprite, so only the icon goes).
      const locality = s.layers.find((l) => l.id === 'places_locality')
      expect(locality?.layout && 'text-field' in locality.layout).toBe(true)
    })
  }
})
