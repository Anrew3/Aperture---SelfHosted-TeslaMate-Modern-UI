import { forwardRef, useEffect, useImperativeHandle, useRef, useState, type ReactNode } from 'react'
import * as maplibregl from 'maplibre-gl'
import { MapboxOverlay } from '@deck.gl/mapbox'
import type { Layer, PickingInfo } from '@deck.gl/core'
import { Compass, LocateFixed, Minus, Plus } from 'lucide-react'
import { useMapConfig } from '@/api/queries'
import { useApp } from '@/hooks/app'
import { useReducedMotion } from '@/hooks/useMotion'
import { cn } from '@/lib/utils'
import { buildMapStyle } from './style'
import { setupMapLibre } from './setup'

export type Bounds = [number, number, number, number]

export interface MapHandle {
  map: maplibregl.Map | null
  fitBounds: (b: Bounds, opts?: { padding?: number; maxZoom?: number }) => void
  flyTo: (lng: number, lat: number, zoom?: number) => void
}

export interface MapViewProps {
  className?: string
  layers?: (Layer | null | false | undefined)[]
  initialCenter?: [number, number]
  initialZoom?: number
  pitch?: number
  interactive?: boolean
  controls?: boolean
  fitTo?: Bounds | null
  fitPadding?: number
  getTooltip?: (info: PickingInfo) => string | { html?: string; text?: string; className?: string; style?: Record<string, string> } | null
  onClick?: (e: maplibregl.MapMouseEvent) => void
  onLoad?: (map: maplibregl.Map) => void
  children?: ReactNode
  /** Visible "no basemap" hint when pmtiles_url is null. */
  showNoTilesHint?: boolean
}

/**
 * No hardcoded home region. A map without `initialCenter` starts on the whole world and, once the
 * basemap's header is read, frames the basemap's own bounds; `fitTo` (the data's bounds from the API)
 * then takes over as soon as the page has it.
 */
const WORLD: { center: [number, number]; zoom: number } = { center: [0, 20], zoom: 1 }

export const MapView = forwardRef<MapHandle, MapViewProps>(function MapView(
  { className, layers, initialCenter, initialZoom = 11, pitch = 0, interactive = true, controls = true, fitTo, fitPadding = 48, getTooltip, onClick, onLoad, children, showNoTilesHint = true },
  ref,
) {
  const el = useRef<HTMLDivElement>(null)
  const mapRef = useRef<maplibregl.Map | null>(null)
  const overlayRef = useRef<MapboxOverlay | null>(null)
  const [loaded, setLoaded] = useState(false)
  const { resolvedTheme } = useApp()
  const cfg = useMapConfig()
  const reduced = useReducedMotion()
  const dark = resolvedTheme === 'dark'
  const cfgReady = cfg.isSuccess || cfg.isError
  const pmtilesUrl = cfg.data?.pmtiles_url ?? null
  const onClickRef = useRef(onClick)
  const onLoadRef = useRef(onLoad)
  const fitToRef = useRef(fitTo)
  useEffect(() => {
    onClickRef.current = onClick
    onLoadRef.current = onLoad
    fitToRef.current = fitTo
  })

  // Create map once config is known.
  useEffect(() => {
    if (!el.current || !cfgReady) return
    setupMapLibre()
    const map = new maplibregl.Map({
      container: el.current,
      style: buildMapStyle({ pmtilesUrl, dark, attribution: cfg.data?.attribution }),
      center: initialCenter ?? WORLD.center,
      zoom: initialCenter ? initialZoom : WORLD.zoom,
      pitch,
      interactive,
      attributionControl: pmtilesUrl ? { compact: true } : false,
      fadeDuration: reduced ? 0 : 300,
      localIdeographFontFamily: 'sans-serif',
    })
    const overlay = new MapboxOverlay({ interleaved: false, layers: [], getTooltip: getTooltip as never })
    map.addControl(overlay as unknown as maplibregl.IControl)
    map.on('click', (e) => onClickRef.current?.(e))
    map.on('load', () => {
      // Until the page's data bounds arrive, frame the basemap's coverage (its pmtiles header bounds).
      const bounds = (map.getSource('protomaps') as maplibregl.VectorTileSource | undefined)?.bounds
      if (!initialCenter && !fitToRef.current && bounds) map.fitBounds(bounds as maplibregl.LngLatBoundsLike, { animate: false, padding: 0 })
      setLoaded(true)
      onLoadRef.current?.(map)
    })
    mapRef.current = map
    overlayRef.current = overlay
    const unregister = import.meta.env.VITE_DEMO === '1' ? registerTestMap(map) : undefined
    const ro = new ResizeObserver(() => map.resize())
    ro.observe(el.current)
    return () => {
      unregister?.()
      ro.disconnect()
      overlay.finalize()
      map.remove()
      mapRef.current = null
      overlayRef.current = null
      setLoaded(false)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cfgReady, pmtilesUrl])

  // Theme switch → swap style (deck overlay persists).
  useEffect(() => {
    const map = mapRef.current
    if (!map) return
    map.setStyle(buildMapStyle({ pmtilesUrl, dark, attribution: cfg.data?.attribution }), { diff: false })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [dark])

  useEffect(() => {
    overlayRef.current?.setProps({ layers: (layers ?? []).filter(Boolean) as Layer[], getTooltip: getTooltip as never })
  }, [layers, getTooltip, loaded])

  const fitKey = fitTo ? fitTo.map((n) => n.toFixed(5)).join(',') : ''
  useEffect(() => {
    const map = mapRef.current
    if (!map || !fitTo || !loaded) return
    fitCamera(map, fitTo, fitPadding, pitch, reduced)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fitKey, loaded])

  useImperativeHandle(
    ref,
    () => ({
      get map() {
        return mapRef.current
      },
      fitBounds: (b, opts) => {
        if (mapRef.current) fitCamera(mapRef.current, b, opts?.padding ?? fitPadding, pitch, reduced, opts?.maxZoom)
      },
      flyTo: (lng, lat, zoom) => {
        const m = mapRef.current
        if (!m) return
        if (reduced) m.jumpTo({ center: [lng, lat], zoom: zoom ?? m.getZoom() })
        else m.flyTo({ center: [lng, lat], zoom: zoom ?? m.getZoom(), speed: 1.2, curve: 1.5, essential: true })
      },
    }),
    [fitPadding, reduced, pitch],
  )

  return (
    <div className={cn('relative overflow-hidden', className)}>
      {/* inline style: maplibre-gl.css (unlayered) would otherwise override Tailwind's layered `absolute` */}
      <div ref={el} style={{ position: 'absolute', inset: 0 }} />
      {!cfgReady ? <div className="skeleton absolute inset-0" /> : null}
      {controls && interactive ? (
        <div className="absolute right-4 top-4 z-10 flex flex-col gap-2">
          <div className="flex flex-col gap-2">
            <MapBtn label="Zoom in" onClick={() => mapRef.current?.zoomIn()}>
              <Plus />
            </MapBtn>
            <MapBtn label="Zoom out" onClick={() => mapRef.current?.zoomOut()}>
              <Minus />
            </MapBtn>
          </div>
          <div className="flex flex-col gap-2">
            <MapBtn label="Reset north" onClick={() => mapRef.current?.resetNorthPitch()}>
              <Compass />
            </MapBtn>
            {fitTo ? (
              <>
                    <MapBtn
                  label="Fit to data"
                  onClick={() => {
                    if (mapRef.current) fitCamera(mapRef.current, fitTo, fitPadding, pitch, reduced)
                  }}
                >
                  <LocateFixed />
                </MapBtn>
              </>
            ) : null}
          </div>
        </div>
      ) : null}
      {showNoTilesHint && cfgReady && !pmtilesUrl ? (
        <div className="pointer-events-none absolute bottom-3 left-3 z-10 rounded-full bg-popover px-2.5 py-1 text-[11px] text-muted shadow-pop">
          No basemap configured
        </div>
      ) : null}
      {children}
    </div>
  )
})

/** What the demo smoke test reads from `window.__apertureMapReady()` for every mounted map. */
export interface MapReadyState {
  loaded: boolean
  tilesLoaded: boolean
  /** The camera is still flying (e.g. fitting to the data's bounds). */
  moving: boolean
  /** The basemap source (Protomaps) is in the style and has loaded its tiles. */
  basemap: boolean
  /** Basemap features drawn in view: roads (lines) and labels (symbols). */
  roads: number
  labels: number
  center: [number, number]
  zoom: number
}

const testMaps = new Set<maplibregl.Map>()

function readyState(m: maplibregl.Map): MapReadyState {
  const basemap = !!m.getSource('protomaps') && m.isSourceLoaded('protomaps')
  const ids = (pred: (l: maplibregl.LayerSpecification) => boolean) =>
    (m.getStyle()?.layers ?? []).filter((l) => 'source' in l && l.source === 'protomaps' && pred(l)).map((l) => l.id)
  const drawn = (layers: string[]) => (basemap && layers.length ? m.queryRenderedFeatures({ layers }).length : 0)
  const c = m.getCenter()
  return {
    loaded: m.loaded(),
    tilesLoaded: m.areTilesLoaded(),
    moving: m.isMoving(),
    basemap,
    roads: drawn(ids((l) => l.type === 'line' && l.id.startsWith('roads'))),
    labels: drawn(ids((l) => l.type === 'symbol')),
    center: [c.lng, c.lat],
    zoom: m.getZoom(),
  }
}

/** Demo builds only: a tiny hook for scripts/smoke-demo.mjs to check that the basemap really loaded. */
function registerTestMap(map: maplibregl.Map): () => void {
  testMaps.add(map)
  const w = window as unknown as { __apertureMapReady?: () => MapReadyState[] }
  w.__apertureMapReady ??= () => [...testMaps].map(readyState)
  return () => testMaps.delete(map)
}

function MapBtn({ children, label, onClick }: { children: ReactNode; label: string; onClick: () => void }) {
  return (
    <button type="button" aria-label={label} title={label} onClick={onClick} className="grid size-8 place-items-center rounded-full bg-popover text-fg/80 shadow-pop transition-colors hover:text-fg [&_svg]:size-4">
      {children}
    </button>
  )
}

/**
 * Fit bounds, then tilt. MapLibre's fitBounds ignores pitch when sizing, so we
 * size the camera flat and back the zoom off a little when pitched.
 */
function fitCamera(map: maplibregl.Map, b: Bounds, padding: number, pitch: number, reduced: boolean, maxZoom = 15) {
  const [a, c, d, e] = b
  if (a === d && c === e) {
    map.jumpTo({ center: [a, c], zoom: 14 })
    return
  }
  const w = map.getContainer().clientWidth
  const h = map.getContainer().clientHeight
  const pad = Math.max(0, Math.min(padding, w / 6, h / 6))
  const cam = map.cameraForBounds([[a, c], [d, e]], { padding: pad, maxZoom, pitch: 0 })
  if (!cam) return
  const zoom = (cam.zoom ?? 12) - (pitch ? 0.15 : 0)
  if (reduced) map.jumpTo({ center: cam.center, zoom, pitch, bearing: 0 })
  else map.flyTo({ center: cam.center, zoom, pitch, bearing: 0, duration: 1400, essential: true })
}

export function boundsOf(points: [number, number][]): Bounds | null {
  if (!points.length) return null
  let a = Infinity, b = Infinity, c = -Infinity, d = -Infinity
  for (const [lng, lat] of points) {
    if (lng < a) a = lng
    if (lat < b) b = lat
    if (lng > c) c = lng
    if (lat > d) d = lat
  }
  return [a, b, c, d]
}

/** Circle polygon (lng/lat ring) for a geofence. */
export function circlePolygon(lng: number, lat: number, radiusM: number, steps = 64): [number, number][] {
  const out: [number, number][] = []
  const dLat = radiusM / 111_320
  const dLng = radiusM / (111_320 * Math.cos((lat * Math.PI) / 180))
  for (let i = 0; i <= steps; i++) {
    const t = (i / steps) * Math.PI * 2
    out.push([lng + dLng * Math.cos(t), lat + dLat * Math.sin(t)])
  }
  return out
}

export function haversineM(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const R = 6_371_000
  const toR = Math.PI / 180
  const dLat = (lat2 - lat1) * toR
  const dLon = (lon2 - lon1) * toR
  const a = Math.sin(dLat / 2) ** 2 + Math.cos(lat1 * toR) * Math.cos(lat2 * toR) * Math.sin(dLon / 2) ** 2
  return 2 * R * Math.asin(Math.sqrt(a))
}
