import * as maplibregl from 'maplibre-gl'
import { Protocol } from 'pmtiles'
// Ship MapLibre's worker as a same-origin module file (CSP worker-src 'self').
import { withBase } from '@/lib/base'
import workerUrl from 'maplibre-gl/dist/maplibre-gl-worker.mjs?url'

let done = false
let available: Set<string> | null = null
let availableLoad: Promise<Set<string>> | null = null

function glyphRanges(): Promise<Set<string>> {
  if (available) return Promise.resolve(available)
  availableLoad ??= fetch(withBase('/fonts/noto/ranges.json'))
    .then((r) => (r.ok ? (r.json() as Promise<string[]>) : []))
    .catch(() => [] as string[])
    .then((list) => (available = new Set(list)))
  return availableLoad
}

/**
 * One-time MapLibre setup: worker URL, pmtiles:// protocol, and an offline
 * glyph protocol that serves bundled Noto Sans ranges for every fontstack and
 * an empty glyph set for ranges we don't ship (never hits the network).
 */
export function setupMapLibre() {
  if (done) return
  done = true
  maplibregl.setWorkerUrl(workerUrl)
  const protocol = new Protocol()
  maplibregl.addProtocol('pmtiles', protocol.tile)
  maplibregl.addProtocol('aperture-glyphs', async (params) => {
    const m = /\/([0-9]+-[0-9]+)$/.exec(params.url)
    const range = m?.[1]
    const set = await glyphRanges()
    if (!range || !set.has(range)) return { data: new ArrayBuffer(0) }
    const res = await fetch(withBase(`/fonts/noto/${range}.pbf`))
    if (!res.ok) return { data: new ArrayBuffer(0) }
    return { data: await res.arrayBuffer() }
  })
}
