import { DARK, LIGHT, layers as pmLayers, type Flavor } from '@protomaps/basemaps'
import type { LayerSpecification, StyleSpecification } from 'maplibre-gl'

export const GLYPHS_URL = 'aperture-glyphs://{fontstack}/{range}'

/** Soft, low-contrast "Apple Maps"-like flavours derived from Protomaps light/dark. */
const SOFT_LIGHT: Flavor = {
  ...LIGHT,
  // Outside the extract's coverage: read as sea rather than a blank strip.
  background: '#cde3f4',
  earth: '#f5f5f3',
  park_a: '#e4efdf',
  park_b: '#dcebd6',
  wood_a: '#e2eddc',
  wood_b: '#dbe8d4',
  scrub_a: '#e8efe2',
  scrub_b: '#e3ecdc',
  hospital: '#f3eeee',
  industrial: '#efefed',
  school: '#f1efeb',
  pedestrian: '#f2f2f0',
  sand: '#f1eee6',
  beach: '#f2efe5',
  aerodrome: '#efeff0',
  runway: '#e6e6e8',
  zoo: '#e4eee0',
  military: '#efefed',
  glacier: '#fafafa',
  water: '#cde3f4',
  buildings: '#ebebe8',
  pier: '#fafafa',
  other: '#ffffff',
  minor_service: '#ffffff',
  minor_a: '#ffffff',
  minor_b: '#ffffff',
  link: '#ffffff',
  major: '#ffffff',
  highway: '#ffffff',
  minor_service_casing: '#e6e6e4',
  minor_casing: '#e3e3e1',
  link_casing: '#dcdcda',
  major_casing_early: '#dadad8',
  major_casing_late: '#dadad8',
  highway_casing_early: '#d2d2d0',
  highway_casing_late: '#d2d2d0',
  railway: '#dededc',
  boundaries: '#d6d6d4',
  roads_label_minor: '#9a9a9e',
  roads_label_minor_halo: '#ffffff',
  roads_label_major: '#8a8a8f',
  roads_label_major_halo: '#ffffff',
  ocean_label: '#8eb3cf',
  city_label: '#6b6b70',
  city_label_halo: '#ffffff',
  subplace_label: '#9a9a9e',
  subplace_label_halo: '#ffffff',
  state_label: '#b4b4b8',
  state_label_halo: '#ffffff',
  country_label: '#a5a5aa',
  pois: undefined,
  landcover: {
    grassland: '#ebf1e6', barren: '#f2f0ea', urban_area: '#f2f2f0', farmland: '#edf2e7', glacier: '#fafafa', scrub: '#ecf1e5', forest: '#e1ecdb',
  },
}

const SOFT_DARK: Flavor = {
  ...DARK,
  background: '#0a0d12',
  earth: '#121212',
  park_a: '#141a15',
  park_b: '#151c16',
  wood_a: '#141a15',
  wood_b: '#151b16',
  scrub_a: '#141815',
  scrub_b: '#151915',
  hospital: '#171515',
  industrial: '#151515',
  school: '#161515',
  pedestrian: '#161616',
  sand: '#181716',
  beach: '#181716',
  aerodrome: '#161616',
  runway: '#1f1f1f',
  zoo: '#141a15',
  military: '#151515',
  glacier: '#1c1c1c',
  water: '#0a0d12',
  buildings: '#1a1a1a',
  pier: '#1c1c1c',
  other: '#222222',
  minor_service: '#202020',
  minor_a: '#242424',
  minor_b: '#242424',
  link: '#2b2b2b',
  major: '#2b2b2b',
  highway: '#353535',
  minor_service_casing: '#121212',
  minor_casing: '#121212',
  link_casing: '#121212',
  major_casing_early: '#121212',
  major_casing_late: '#121212',
  highway_casing_early: '#121212',
  highway_casing_late: '#121212',
  railway: '#262626',
  boundaries: '#333333',
  roads_label_minor: '#6b6b6b',
  roads_label_minor_halo: '#0e0e0e',
  roads_label_major: '#7a7a7a',
  roads_label_major_halo: '#0e0e0e',
  ocean_label: '#4a5a6a',
  city_label: '#a1a1a1',
  city_label_halo: '#0e0e0e',
  subplace_label: '#6b6b6b',
  subplace_label_halo: '#0e0e0e',
  state_label: '#555555',
  state_label_halo: '#0e0e0e',
  country_label: '#666666',
  pois: undefined,
  landcover: {
    grassland: '#141914', barren: '#171716', urban_area: '#141414', farmland: '#141914', glacier: '#1c1c1c', scrub: '#141814', forest: '#131913',
  },
}

/** Layers we drop for a quieter map: POIs (need sprites), shields, addresses, oneway arrows, minor labels. */
const DROP = new Set(['pois', 'roads_shields', 'address_label', 'roads_oneway', 'roads_labels_minor', 'earth_label_islands', 'places_country', 'places_region'])

/** Multiply a line-width value/zoom-interpolation's numeric outputs (zoom exprs must stay top-level). */
function scaleWidth(w: unknown, k: number): unknown {
  if (typeof w === 'number') return w * k
  if (Array.isArray(w) && w[0] === 'interpolate') {
    // ['interpolate', type, input, stop, out, stop, out, ...] → outputs at even indices ≥ 4
    return w.map((v, i) => (i >= 4 && i % 2 === 0 && typeof v === 'number' ? v * k : v))
  }
  if (Array.isArray(w) && w[0] === 'step') {
    // ['step', input, out0, stop, out, ...] → outputs at even indices ≥ 2
    return w.map((v, i) => (i >= 2 && i % 2 === 0 && typeof v === 'number' ? v * k : v))
  }
  return w
}

function soften(l: LayerSpecification, dark: boolean): LayerSpecification | null {
  if (DROP.has(l.id)) return null
  if (l.type === 'symbol' && l.layout && 'icon-image' in l.layout) {
    // We ship no sprite. Labels that pair an icon with text (city and town names) keep the text,
    // centred on the point; icon-only layers go.
    if (!('text-field' in l.layout)) return null
    const layout = Object.fromEntries(
      Object.entries(l.layout).filter(([k]) => !k.startsWith('icon-') && !['text-variable-anchor', 'text-radial-offset', 'text-justify'].includes(k)),
    )
    l = { ...l, layout: { ...layout, 'text-anchor': 'center' } } as LayerSpecification
  }
  if (l.type === 'line') {
    const layout = { ...(l.layout ?? {}), 'line-join': 'round', 'line-cap': 'round' } as typeof l.layout
    const paint = { ...(l.paint ?? {}) } as Record<string, unknown>
    if (l.id.startsWith('boundaries')) {
      paint['line-opacity'] = 0.35
      paint['line-dasharray'] = [2, 2]
    }
    if (l.id === 'roads_rail') paint['line-opacity'] = 0.5
    // Thinner, quieter roads (Apple-Maps-like hierarchy).
    if (l.id.startsWith('roads_') && typeof paint['line-width'] !== 'undefined') {
      paint['line-width'] = scaleWidth(paint['line-width'], 0.8)
    }
    return { ...l, layout, paint } as LayerSpecification
  }
  if (l.type === 'fill' && l.id === 'buildings') {
    return { ...l, paint: { ...(l.paint ?? {}), 'fill-opacity': dark ? 0.6 : 0.7 } } as LayerSpecification
  }
  if (l.type === 'symbol') {
    const paint = { ...(l.paint ?? {}), 'text-halo-width': 1.4, 'text-halo-blur': 0.6 } as Record<string, unknown>
    return { ...l, paint } as LayerSpecification
  }
  return l
}

export function buildMapStyle(opts: { pmtilesUrl: string | null; dark: boolean; attribution?: string | null }): StyleSpecification {
  const bg = opts.dark ? SOFT_DARK.earth : SOFT_LIGHT.earth
  if (!opts.pmtilesUrl) {
    return {
      version: 8,
      glyphs: GLYPHS_URL,
      sources: {},
      layers: [{ id: 'background', type: 'background', paint: { 'background-color': bg } }],
    }
  }
  const abs = opts.pmtilesUrl.startsWith('/') ? `${window.location.origin}${opts.pmtilesUrl}` : opts.pmtilesUrl
  const flavor = opts.dark ? SOFT_DARK : SOFT_LIGHT
  const base = pmLayers('protomaps', flavor, { lang: 'en' })
    .map((l) => soften(l as LayerSpecification, opts.dark))
    .filter((l): l is LayerSpecification => l !== null)
  return {
    version: 8,
    glyphs: GLYPHS_URL,
    sources: {
      protomaps: {
        type: 'vector',
        url: `pmtiles://${abs}`,
        attribution: opts.attribution ?? '© OpenStreetMap',
      },
    },
    layers: base,
  }
}
