import { createFileRoute } from '@tanstack/react-router'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { H3HexagonLayer } from '@deck.gl/geo-layers'
import { LineLayer, ScatterplotLayer } from '@deck.gl/layers'
import type { PickingInfo } from '@deck.gl/core'
import { BoxIso, Check, FilterList, Hexagon, NavArrowDown, Navigator, SystemRestart, Xmark } from 'iconoir-react'
import { useDrivesInfinite, useHeatmap, useMapConfig, useSettings } from '@/api/queries'
import type { HeatCell, HeatMetric, RangePrediction } from '@/api/types'
import { useApp } from '@/hooks/app'
import { gsap, useGSAP, useReducedMotion } from '@/hooks/useMotion'
import { MapView } from '@/components/map/MapView'
import { MapTabs } from '@/components/map/MapTabs'
import { RAMP_CSS, ramp } from '@/components/map/ramp'
import { RangePlanner, type RangeDest } from '@/components/range/RangePlanner'
import { AnimatedTabs } from '@/components/fx/animated-tabs'
import { PresetTabs } from '@/components/common/RangeControls'
import { PageHeader } from '@/components/common/PageHeader'
import { InfiniteSentinel } from '@/components/common/InfiniteSentinel'
import { Slider } from '@/components/ui/slider'
import { Button } from '@/components/ui/button'
import { Dialog } from '@/components/ui/dialog'
import { ErrorState } from '@/components/ui/states'
import { dateTime, fmt, num, placeName } from '@/lib/format'
import { distance, distanceLabel, efficiency, effLabel } from '@/lib/units'
import { cn, presetRange, type RangePreset } from '@/lib/utils'

export const Route = createFileRoute('/map')({ component: HeatMapPage })


function HeatMapPage() {
  const { carId, units } = useApp()
  const settings = useSettings()
  const noTiles = useMapConfig().data?.pmtiles_url == null
  const reduced = useReducedMotion()
  const [metric, setMetric] = useState<HeatMetric>('energy')
  const [resolution, setResolution] = useState<number | null>(null)
  const [preset, setPreset] = useState<RangePreset>('90d')
  const [driveIds, setDriveIds] = useState<number[]>([])
  const [pickerOpen, setPickerOpen] = useState(false)
  const [extruded, setExtruded] = useState(false)
  // "Can I make it?" panel: a map click drops the destination.
  const [rangeOpen, setRangeOpen] = useState(false)
  const [rangeDest, setRangeDest] = useState<RangeDest | null>(null)
  const [rangeResult, setRangeResult] = useState<RangePrediction | null>(null)
  const range = useMemo(() => presetRange(preset), [preset])
  const res = resolution ?? settings.data?.app.heatmap_default_resolution ?? 9
  const [debouncedRes, setDebouncedRes] = useState(res)
  useEffect(() => {
    const t = setTimeout(() => setDebouncedRes(res), 250)
    return () => clearTimeout(t)
  }, [res])

  const q = useHeatmap(carId, { ...(driveIds.length ? {} : range), drive_ids: driveIds.length ? driveIds : undefined, resolution: debouncedRes, metric })
  const hm = q.data

  // Hex rise/fade animation, replayed when data changes.
  const holder = useRef<HTMLDivElement>(null)
  const [progress, setProgress] = useState(1)
  useGSAP(
    () => {
      if (!hm || reduced) {
        setProgress(1)
        return
      }
      const o = { p: 0 }
      gsap.to(o, { p: 1, duration: 0.6, ease: 'power2.out', onUpdate: () => setProgress(o.p) })
    },
    { dependencies: [hm, reduced], scope: holder },
  )

  const valueOf = useCallback((c: HeatCell) => (metric === 'energy' ? c.kwh : (c.wh_per_km ?? 0)), [metric])
  const max = metric === 'energy' ? (hm?.max_kwh ?? 1) : (hm?.max_wh_per_km ?? 1)
  // Robust colour scale: clip at the 97th percentile so one hot cell doesn't wash out the rest.
  const scaleMax = useMemo(() => {
    if (!hm?.cells.length) return max || 1
    const vals = hm.cells.map(valueOf).sort((a, b) => a - b)
    return vals[Math.floor(vals.length * 0.97)] || max || 1
  }, [hm, valueOf, max])

  const rangeLayers = useMemo(() => {
    if (!rangeOpen || !rangeResult) return []
    const o: [number, number] = [rangeResult.origin.longitude, rangeResult.origin.latitude]
    const d: [number, number] = [rangeResult.destination.longitude, rangeResult.destination.latitude]
    return [
      new LineLayer({ id: 'range-line', data: [{ o, d }], getSourcePosition: (x: { o: [number, number] }) => x.o, getTargetPosition: (x: { d: [number, number] }) => x.d, getColor: [0, 113, 227, 200], getWidth: 3, widthUnits: 'pixels' }),
      new ScatterplotLayer({ id: 'range-pts', data: [o, d], getPosition: (x: [number, number]) => x, getRadius: 7, radiusUnits: 'pixels', getFillColor: (x: [number, number]) => (x === d ? [0, 113, 227, 255] : [255, 255, 255, 255]), getLineColor: [0, 113, 227, 255], lineWidthMinPixels: 3, stroked: true }),
    ]
  }, [rangeOpen, rangeResult])

  const layers = useMemo(() => {
    if (!hm) return []
    return [
      new H3HexagonLayer<HeatCell>({
        id: 'heat',
        data: hm.cells,
        getHexagon: (c) => c.h3,
        getFillColor: (c) => {
          const t = valueOf(c) / scaleMax
          // Cells fade in by value: low cells appear later.
          return [...ramp(t), Math.round(220 * progress)] as [number, number, number, number]
        },
        getElevation: (c) => Math.min(1, valueOf(c) / scaleMax) * progress,
        elevationScale: extruded ? 900 / Math.pow(2, hm.resolution - 8) : 0,
        extruded,
        filled: true,
        stroked: false,
        coverage: 0.92,
        pickable: true,
        material: { ambient: 0.6, diffuse: 0.5, shininess: 20 },
        updateTriggers: { getFillColor: [progress, metric, scaleMax], getElevation: [progress, metric, scaleMax] },
      }),
      ...rangeLayers,
    ]
  }, [hm, progress, extruded, metric, scaleMax, valueOf, rangeLayers])

  const getTooltip = useCallback(
    (info: PickingInfo) => {
      const c = info.object as HeatCell | undefined
      if (!c) return null
      return {
        html: `<div style="font:12px Inter Variable,system-ui;line-height:1.5">
          <div style="font-weight:600;margin-bottom:2px">${num(c.kwh, 2)} kWh used</div>
          <div>Regen: ${num(c.regen_kwh, 2)} kWh</div>
          <div>${num(distance(c.km, units.length), 1)} ${distanceLabel(units.length)} · ${c.wh_per_km != null ? `${num(efficiency(c.wh_per_km, units.length))} ${effLabel(units.length)}` : '—'}</div>
          <div style="opacity:.6">${c.samples} samples</div></div>`,
        style: { background: 'var(--bg-elev)', color: 'var(--fg)', border: '1px solid var(--border)', borderRadius: '8px', padding: '8px 10px', boxShadow: '0 4px 12px rgba(0,0,0,.08)' },
      }
    },
    [units.length],
  )

  const legendMax = metric === 'energy' ? `${num(scaleMax, scaleMax < 1 ? 2 : 1)} kWh` : `${num(efficiency(scaleMax, units.length))} ${effLabel(units.length)}`

  return (
    <div ref={holder} className="space-y-8">
      <PageHeader
        title="Energy Map"
        subtitle="Where your car spends its energy."
        actions={<MapTabs value="energy" />}
      />
      <div className="relative h-[68vh] min-h-[460px] overflow-hidden rounded-xl bg-elev" data-reveal>
        <MapView
          className="absolute inset-0"
          layers={layers}
          getTooltip={getTooltip}
          fitTo={hm?.bounds ?? null}
          pitch={extruded ? 45 : 0}
          fitPadding={60}
          showNoTilesHint={false}
          onClick={(e) => {
            if (rangeOpen) setRangeDest({ kind: 'point', lat: e.lngLat.lat, lon: e.lngLat.lng, label: null })
          }}
        >
          {/* Controls panel */}
          <div
            className={cn(
              'absolute left-3 right-14 top-3 max-h-[calc(100%-1.5rem)] max-w-md space-y-3 overflow-y-auto overscroll-contain rounded-[20px] bg-popover p-4 shadow-pop md:right-auto md:w-[380px]',
              rangeOpen ? 'z-20' : 'z-10',
            )}
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-sm font-semibold">
                <Hexagon className="size-4 text-muted" /> Filters
                {q.isFetching ? <SystemRestart className="size-3.5 animate-spin text-muted" /> : null}
              </div>
              <AnimatedTabs
                size="sm"
                ariaLabel="Metric"
                value={metric}
                onChange={setMetric}
                options={[
                  { value: 'energy', label: 'kWh' },
                  { value: 'efficiency', label: effLabel(units.length) },
                ]}
              />
            </div>
            <div className={cn(driveIds.length && 'pointer-events-none opacity-40')}>
              <PresetTabs value={preset} onChange={setPreset} />
            </div>
            <div className="flex items-center gap-3">
              <span className="w-16 shrink-0 text-xs text-muted">Detail {res}</span>
              <Slider min={6} max={11} step={1} value={[res]} onValueChange={([v]) => setResolution(v)} aria-label="H3 resolution" />
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <Button variant="secondary" size="sm" onClick={() => setPickerOpen(true)}>
                <FilterList /> {driveIds.length ? `${driveIds.length} drive${driveIds.length > 1 ? 's' : ''}` : 'All drives in range'}
              </Button>
              {driveIds.length ? (
                <Button variant="ghost" size="sm" onClick={() => setDriveIds([])}>
                  <Xmark /> Clear
                </Button>
              ) : null}
              <Button variant={extruded ? 'secondary' : 'ghost'} size="sm" onClick={() => setExtruded((e) => !e)} aria-pressed={extruded} className="ml-auto">
                <BoxIso /> 3D
              </Button>
            </div>

            {/* "Can I make it?": an extra, collapsed at the bottom of the controls */}
            <div className="border-t border-line pt-1" data-testid="range-panel">
              <button
                type="button"
                onClick={() => setRangeOpen((o) => !o)}
                aria-expanded={rangeOpen}
                className="-mx-2 flex w-[calc(100%+1rem)] items-center gap-2 rounded-lg px-2 py-2 text-left text-sm text-muted transition-colors hover:bg-sunken hover:text-fg"
              >
                <Navigator className={cn('size-4', rangeOpen && 'text-accent')} />
                <span className={cn('flex-1', rangeOpen && 'font-medium text-fg')}>Can I make it?</span>
                <NavArrowDown className={cn('size-4 transition-transform duration-200', rangeOpen && 'rotate-180')} />
              </button>
              {rangeOpen ? (
                <div className="pb-1 pt-2">
                  <RangePlanner dest={rangeDest} onDest={setRangeDest} pickOnMap onResult={setRangeResult} />
                </div>
              ) : null}
            </div>
          </div>

          {/* Legend */}
          <div className={cn('absolute bottom-4 left-4 z-10 w-60 rounded-[20px] bg-popover p-4 text-xs shadow-pop', rangeOpen && 'hidden')}>
            <div className="mb-1.5 flex justify-between text-muted">
              <span>{metric === 'energy' ? 'Energy used' : 'Consumption'}</span>
              <span>{hm ? `${hm.drives} drives · ${hm.cells.length} cells` : ''}</span>
            </div>
            <div className="h-2 rounded-full" style={{ background: RAMP_CSS }} />
            <div className="mt-1 flex justify-between tabular text-subtle">
              <span>0</span>
              <span>{legendMax}+</span>
            </div>
            {noTiles ? <div className="mt-1.5 text-[10px] text-subtle">No basemap configured</div> : null}
          </div>

          {q.isError ? (
            <div className="absolute inset-x-3 top-1/3 z-10 mx-auto max-w-sm rounded-[20px] bg-popover shadow-pop">
              <ErrorState error={q.error} onRetry={() => q.refetch()} />
            </div>
          ) : hm && !hm.cells.length ? (
            <div className="absolute left-1/2 top-1/2 z-10 -translate-x-1/2 -translate-y-1/2 rounded-full bg-popover px-4 py-2 text-sm text-muted shadow-pop">No driving data for this selection</div>
          ) : null}
        </MapView>
      </div>
      {pickerOpen ? <DrivePicker open={pickerOpen} onOpenChange={setPickerOpen} range={range} selected={driveIds} onApply={setDriveIds} /> : null}
    </div>
  )
}

function DrivePicker({ open, onOpenChange, range, selected, onApply }: { open: boolean; onOpenChange: (o: boolean) => void; range: { from?: string; to?: string }; selected: number[]; onApply: (ids: number[]) => void }) {
  const { carId, units } = useApp()
  const q = useDrivesInfinite(open ? carId : undefined, range)
  const [sel, setSel] = useState<Set<number>>(new Set(selected))
  const items = q.data?.pages.flatMap((p) => p.items) ?? []
  const toggle = (id: number) =>
    setSel((s) => {
      const n = new Set(s)
      if (n.has(id)) n.delete(id)
      else n.add(id)
      return n
    })
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="Choose drives" description="Show the heat map for specific drives only." className="max-w-xl">
      <div className="-mx-2 max-h-[55vh] overflow-y-auto">
        {items.map((d) => {
          const on = sel.has(d.id)
          return (
            <button key={d.id} type="button" onClick={() => toggle(d.id)} className="flex w-full items-center gap-3 rounded-xl px-2 py-2.5 text-left hover:bg-sunken" aria-pressed={on}>
              <span className={cn('grid size-4 shrink-0 place-items-center rounded border', on ? 'border-accent bg-accent text-accent-fg' : 'border-line-strong')}>{on ? <Check className="size-3.5" /> : null}</span>
              <span className="min-w-0 flex-1">
                <span className="block truncate text-sm font-medium">
                  {placeName(d.start)} → {placeName(d.end)}
                </span>
                <span className="text-xs text-subtle">{dateTime(d.start_date)}</span>
              </span>
              <span className="shrink-0 text-right text-xs tabular text-muted">{fmt.dist(d.distance_km, units, 1)}</span>
            </button>
          )
        })}
        {q.isLoading ? <div className="p-4 text-center text-sm text-muted">Loading…</div> : <InfiniteSentinel hasMore={!!q.hasNextPage} loading={q.isFetchingNextPage} onMore={() => void q.fetchNextPage()} />}
      </div>
      <div className="mt-4 flex items-center gap-2">
        <span className="text-xs text-muted">{sel.size} selected</span>
        <Button variant="ghost" size="sm" className="ml-auto" onClick={() => setSel(new Set())}>
          Clear
        </Button>
        <Button
          size="sm"
          onClick={() => {
            onApply([...sel])
            onOpenChange(false)
          }}
        >
          {sel.size ? 'Show selected' : 'All drives in range'}
        </Button>
      </div>
    </Dialog>
  )
}
