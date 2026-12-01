import { createFileRoute, Link } from '@tanstack/react-router'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import * as maplibregl from 'maplibre-gl'
import { H3HexagonLayer } from '@deck.gl/geo-layers'
import type { PickingInfo } from '@deck.gl/core'
import { BatteryMedium, CalendarDays, Car, EyeOff, ExternalLink, Footprints, Loader2, MapPin, ShieldAlert, Thermometer, Zap } from 'lucide-react'
import { useFindMyCar, useParkingHeatmap, useParkingSpots, useParkingStays } from '@/api/queries'
import type { FindMyCar, ParkingCell, ParkingStay } from '@/api/types'
import { useApp } from '@/hooks/app'
import { gsap, useGSAP, useReducedMotion } from '@/hooks/useMotion'
import { Reveal } from '@/components/fx/reveal'
import { PageHeader } from '@/components/common/PageHeader'
import { PresetTabs } from '@/components/common/RangeControls'
import { MapView, type MapHandle } from '@/components/map/MapView'
import { MapTabs } from '@/components/map/MapTabs'
import { RAMP_CSS, ramp } from '@/components/map/ramp'
import { createCarMarkerElement, updateCarMarker } from '@/components/map/CarMarker'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import { EmptyState, ErrorState } from '@/components/ui/states'
import { dateTime, num, placeName, relative, shortDate } from '@/lib/format'
import { localDay, prefersAppleMaps, stayDuration, walkingLinks } from '@/lib/parking'
import { temperature, tempLabel } from '@/lib/units'
import { cn, presetRange, type RangePreset } from '@/lib/utils'

export const Route = createFileRoute('/parking')({ component: ParkingPage })

function ParkingPage() {
  const { carId } = useApp()
  return (
    <Reveal className="space-y-12" deps={[carId]}>
      <PageHeader title="Parking" subtitle="Where your car spends its time." actions={<MapTabs value="parking" />} />
      <FindMyCarCard />
      <HeatSection />
      <ParkedOn />
    </Reveal>
  )
}

// ---------------------------------------------------------------- Find my car
function FindMyCarCard() {
  const { carId } = useApp()
  const q = useFindMyCar(carId)
  const c = q.data
  const ref = useRef<MapHandle>(null)
  const marker = useRef<maplibregl.Marker | null>(null)
  const has = c?.latitude != null && c.longitude != null

  const place = (map: maplibregl.Map) => {
    if (!c || c.latitude == null || c.longitude == null) return
    marker.current?.remove()
    marker.current = new maplibregl.Marker({ element: createCarMarkerElement() }).setLngLat([c.longitude, c.latitude]).addTo(map)
    updateCarMarker(marker.current, c.longitude, c.latitude, null)
  }
  useEffect(() => {
    const map = ref.current?.map
    if (map && has) {
      place(map)
      ref.current?.flyTo(c!.longitude!, c!.latitude!)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [c?.latitude, c?.longitude])
  useEffect(
    () => () => {
      marker.current?.remove()
      marker.current = null
    },
    [],
  )

  return (
    <section data-reveal>
      <div className="mb-5">
        <div className="mb-1 text-xs font-semibold uppercase tracking-[0.02em] text-muted">Find my car</div>
        <h2 className="text-[28px] font-semibold leading-tight tracking-[-0.02em]">{c ? (c.parked ? 'Parked.' : 'On the move.') : 'Locating…'}</h2>
      </div>
      <Card className="relative h-[420px] overflow-hidden md:h-[380px]" data-testid="find-my-car">
        {q.isError ? (
          <ErrorState error={q.error} onRetry={() => q.refetch()} />
        ) : !c ? (
          <Skeleton className="absolute inset-0 rounded-none" />
        ) : has ? (
          <MapView ref={ref} className="absolute inset-0" initialCenter={[c.longitude!, c.latitude!]} initialZoom={16} controls={false} showNoTilesHint={false} onLoad={place}>
            <FindMyCarOverlay c={c} />
          </MapView>
        ) : (
          <EmptyState icon={<MapPin />} title="No location yet" hint="The car hasn’t reported a position." />
        )}
      </Card>
    </section>
  )
}

function FindMyCarOverlay({ c }: { c: FindMyCar }) {
  const links = walkingLinks(c.latitude!, c.longitude!)
  const apple = prefersAppleMaps()
  const primary = apple ? { href: links.apple, label: 'Apple Maps' } : { href: links.google, label: 'Google Maps' }
  const secondary = apple ? { href: links.google, label: 'Google Maps' } : { href: links.apple, label: 'Apple Maps' }
  const card = useRef<HTMLDivElement>(null)
  const reduced = useReducedMotion()
  useGSAP(() => {
    if (card.current && !reduced) gsap.from(card.current, { y: 16, opacity: 0, duration: 0.5, ease: 'power3.out' })
  }, { scope: card, dependencies: [reduced] })
  return (
    <div ref={card} className="absolute inset-x-3 bottom-3 z-10 rounded-[20px] bg-popover p-4 shadow-pop md:inset-x-auto md:left-4 md:w-[360px]">
      <div className="flex items-start gap-3">
        <span className="grid size-10 shrink-0 place-items-center rounded-full bg-accent text-accent-fg">
          <Car className="size-5" />
        </span>
        <div className="min-w-0 flex-1">
          <div className="truncate text-[17px] font-semibold">{c.place ? placeName(c.place) : 'Unknown place'}</div>
          <div className="text-sm text-muted">
            {c.parked ? (c.since ? `Parked ${stayDuration(c.hours)} · since ${dateTime(c.since)}` : 'Parked') : 'Driving now'}
          </div>
        </div>
        {c.battery_level != null ? (
          <Badge tone="neutral" className="shrink-0 tabular">
            <BatteryMedium /> {num(c.battery_level)}%
          </Badge>
        ) : null}
      </div>
      <div className="mt-4 flex flex-wrap items-center gap-2">
        <a
          href={primary.href}
          target="_blank"
          rel="noopener noreferrer"
          className="inline-flex h-9 items-center gap-1.5 rounded-full bg-accent px-4 text-[15px] text-accent-fg transition-colors hover:bg-[color-mix(in_oklab,var(--accent)_88%,black)] [&_svg]:size-4"
          data-testid="walking-directions"
        >
          <Footprints /> Walking directions
        </a>
        <a href={secondary.href} target="_blank" rel="noopener noreferrer" className="inline-flex h-9 items-center gap-1 rounded-full px-3 text-sm text-link hover:bg-sunken [&_svg]:size-3.5">
          {secondary.label} <ExternalLink />
        </a>
      </div>
      <p className="mt-2 flex items-center gap-1 text-xs text-subtle">
        <ExternalLink className="size-3" /> Opens {primary.label} on this device. Aperture doesn’t send your location anywhere.
      </p>
    </div>
  )
}

// ---------------------------------------------------------------- heat map + top spots
function HeatSection() {
  const { carId } = useApp()
  const reduced = useReducedMotion()
  const [preset, setPreset] = useState<RangePreset>('90d')
  const range = useMemo(() => presetRange(preset), [preset])
  const hm = useParkingHeatmap(carId, { ...range, resolution: 9 })
  const spots = useParkingSpots(carId, { ...range, limit: 8 })
  const data = hm.data
  const [progress, setProgress] = useState(1)
  const holder = useRef<HTMLDivElement>(null)
  useGSAP(
    () => {
      if (!data || reduced) {
        setProgress(1)
        return
      }
      const o = { p: 0 }
      gsap.to(o, { p: 1, duration: 0.6, ease: 'power2.out', onUpdate: () => setProgress(o.p) })
    },
    { dependencies: [data, reduced], scope: holder },
  )
  const scaleMax = useMemo(() => {
    if (!data?.cells.length) return 1
    // log scale: one home cell would otherwise wash out everything else
    return Math.log1p(data.max_hours) || 1
  }, [data])
  const layers = useMemo(
    () =>
      data
        ? [
            new H3HexagonLayer<ParkingCell>({
              id: 'parking-heat',
              data: data.cells,
              getHexagon: (c) => c.h3,
              getFillColor: (c) => [...ramp(Math.log1p(c.hours) / scaleMax), Math.round(215 * progress)] as [number, number, number, number],
              filled: true,
              stroked: false,
              coverage: 0.9,
              pickable: true,
              updateTriggers: { getFillColor: [progress, scaleMax] },
            }),
          ]
        : [],
    [data, progress, scaleMax],
  )
  // Frame the places where the car spends most of its time (a single far-away trip would zoom out too far).
  const fit = useMemo(() => {
    const all = spots.data?.items ?? []
    const top = all[0]
    const pts = top ? all.filter((p) => Math.abs(p.latitude - top.latitude) < 0.25 && Math.abs(p.longitude - top.longitude) < 0.3).slice(0, 6) : []
    if (!pts.length) return data?.bounds ?? null
    const lons = pts.map((p) => p.longitude)
    const lats = pts.map((p) => p.latitude)
    return [Math.min(...lons) - 0.01, Math.min(...lats) - 0.01, Math.max(...lons) + 0.01, Math.max(...lats) + 0.01] as [number, number, number, number]
  }, [spots.data, data?.bounds])
  const getTooltip = useCallback((info: PickingInfo) => {
    const c = info.object as ParkingCell | undefined
    if (!c) return null
    return {
      html: `<div style="font:12px Inter Variable,system-ui;line-height:1.5"><div style="font-weight:600">${stayDuration(c.hours)} parked</div><div style="opacity:.7">${c.stays} stay${c.stays === 1 ? '' : 's'}</div></div>`,
      style: { background: 'var(--bg-elev)', color: 'var(--fg)', border: '1px solid var(--border)', borderRadius: '8px', padding: '8px 10px', boxShadow: '0 4px 12px rgba(0,0,0,.08)' },
    }
  }, [])

  return (
    <section ref={holder} className="space-y-5">
      <div className="flex flex-wrap items-end justify-between gap-4" data-reveal>
        <div>
          <div className="mb-1 text-xs font-semibold uppercase tracking-[0.02em] text-muted">Time parked</div>
          <h2 className="text-[28px] font-semibold leading-tight tracking-[-0.02em]">Where it waits.</h2>
        </div>
        <PresetTabs value={preset} onChange={setPreset} />
      </div>
      <div className="grid grid-cols-1 gap-5 lg:grid-cols-[1.6fr_1fr] [&>*]:min-w-0">
        <div className="relative h-[460px] overflow-hidden rounded-xl bg-elev" data-reveal data-testid="parking-heatmap">
          <MapView className="absolute inset-0" layers={layers} getTooltip={getTooltip} fitTo={fit} fitPadding={60} showNoTilesHint={false}>
            <div className="absolute bottom-4 left-4 z-10 w-60 rounded-[20px] bg-popover p-4 text-xs shadow-pop">
              <div className="mb-1.5 flex justify-between text-muted">
                <span className="flex items-center gap-1.5">Hours parked {hm.isFetching ? <Loader2 className="size-3 animate-spin" /> : null}</span>
                <span>{data ? `${data.stays} stays` : ''}</span>
              </div>
              <div className="h-2 rounded-full" style={{ background: RAMP_CSS }} />
              <div className="mt-1 flex justify-between tabular text-subtle">
                <span>&lt; 1 h</span>
                <span>{data ? stayDuration(data.max_hours) : ''}</span>
              </div>
              {data?.hidden_stays ? (
                <Link to="/settings" hash="parking" className="mt-2 flex items-center gap-1 text-[11px] text-muted hover:text-fg">
                  <EyeOff className="size-3" /> {data.hidden_stays} stays at hidden places not shown
                </Link>
              ) : null}
            </div>
            {hm.isError ? (
              <div className="absolute inset-x-3 top-1/3 z-10 mx-auto max-w-sm rounded-[20px] bg-popover shadow-pop">
                <ErrorState error={hm.error} onRetry={() => hm.refetch()} />
              </div>
            ) : data && !data.cells.length ? (
              <div className="absolute left-1/2 top-1/2 z-10 -translate-x-1/2 -translate-y-1/2 rounded-full bg-popover px-4 py-2 text-sm text-muted shadow-pop">No stays in this range</div>
            ) : null}
          </MapView>
        </div>
        <Card data-reveal>
          <CardHeader eyebrow="Top spots" title="Most time parked" subtitle={data ? `${stayDuration(data.total_hours)} in total` : undefined} />
          <CardBody className="pt-3">
            {spots.isError ? (
              <ErrorState error={spots.error} onRetry={() => spots.refetch()} />
            ) : !spots.data ? (
              <div className="space-y-2">
                {[0, 1, 2, 3].map((i) => (
                  <Skeleton key={i} className="h-11 rounded-lg" />
                ))}
              </div>
            ) : spots.data.items.length ? (
              <ol className="space-y-1" data-testid="parking-spots">
                {spots.data.items.map((s, i) => {
                  const share = data?.total_hours ? s.total_hours / data.total_hours : 0
                  return (
                    <li key={s.key} className="rounded-lg px-1 py-2">
                      <div className="flex items-center gap-3">
                        <span className="w-5 shrink-0 text-right text-sm tabular text-subtle">{i + 1}</span>
                        <span className="min-w-0 flex-1 truncate text-[15px] font-medium">{s.label}</span>
                        <span className="shrink-0 text-sm tabular">{stayDuration(s.total_hours)}</span>
                      </div>
                      <div className="ml-8 mt-1.5 flex items-center gap-3">
                        <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-sunken">
                          <div className="h-full rounded-full bg-accent" style={{ width: `${Math.max(2, share * 100)}%` }} />
                        </div>
                        <span className="shrink-0 text-xs tabular text-subtle">
                          {s.stays}× · {s.soc_lost_per_day != null && s.soc_lost_per_day >= 0.05 ? `−${num(s.soc_lost_per_day, 1)}%/day` : `last ${shortDate(s.last_parked)}`}
                        </span>
                      </div>
                    </li>
                  )
                })}
              </ol>
            ) : (
              <EmptyState title="No stays yet" hint="Stays appear after the car has been parked between drives." className="py-6" />
            )}
          </CardBody>
        </Card>
      </div>
    </section>
  )
}

// ---------------------------------------------------------------- where was I parked on <date>
function todayStr(): string {
  const d = new Date()
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
}

function ParkedOn() {
  const { carId } = useApp()
  const [day, setDay] = useState(todayStr)
  const w = localDay(day)
  const q = useParkingStays(carId, { ...(w ?? {}), limit: 50 }, w != null)
  return (
    <section className="space-y-5">
      <div className="flex flex-wrap items-end justify-between gap-4" data-reveal>
        <div>
          <div className="mb-1 text-xs font-semibold uppercase tracking-[0.02em] text-muted">History</div>
          <h2 className="text-[28px] font-semibold leading-tight tracking-[-0.02em]">Where was I parked?</h2>
        </div>
        <label className="flex items-center gap-2 text-sm text-muted">
          <CalendarDays className="size-4" />
          <span className="sr-only">Day</span>
          <Input type="date" value={day} max={todayStr()} onChange={(e) => setDay(e.target.value)} className="h-9 w-[170px]" aria-label="Day" />
        </label>
      </div>
      <Card data-reveal>
        <CardBody className="pt-5">
          {!w ? (
            <div className="py-6 text-center text-sm text-muted">Pick a day.</div>
          ) : q.isError ? (
            <ErrorState error={q.error} onRetry={() => q.refetch()} />
          ) : !q.data ? (
            <div className="space-y-2">
              {[0, 1, 2].map((i) => (
                <Skeleton key={i} className="h-14 rounded-lg" />
              ))}
            </div>
          ) : q.data.items.length ? (
            <ul className="divide-y divide-line" data-testid="parked-on">
              {q.data.items.map((s) => (
                <StayRow key={`${s.drive_id}`} s={s} />
              ))}
            </ul>
          ) : (
            <EmptyState icon={<MapPin />} title="No stays that day" hint="The car was not parked between drives on this day, or TeslaMate has no data for it." className="py-6" />
          )}
        </CardBody>
      </Card>
    </section>
  )
}

function StayRow({ s }: { s: ParkingStay }) {
  const { units } = useApp()
  return (
    <li className="flex items-start gap-3 py-3">
      <span className={cn('mt-0.5 grid size-9 shrink-0 place-items-center rounded-full', s.end == null ? 'bg-accent text-accent-fg' : 'bg-sunken text-muted')}>
        <MapPin className="size-4" />
      </span>
      <div className="min-w-0 flex-1">
        <div className="truncate text-[15px] font-medium">{placeName(s.place)}</div>
        <div className="text-xs text-subtle">
          {dateTime(s.start)} → {s.end ? dateTime(s.end) : `now (${relative(s.start)})`}
        </div>
        <div className="mt-1.5 flex flex-wrap gap-1.5">
          {s.charged ? (
            <Badge tone="ok">
              <Zap /> Charged{s.charged_kwh != null ? ` ${num(s.charged_kwh, 1)} kWh` : ''}
            </Badge>
          ) : null}
          {s.soc_lost != null && !s.charged ? <Badge>−{num(Math.max(0, s.soc_lost), 1)}% while parked</Badge> : null}
          {s.outside_temp != null ? (
            <Badge>
              <Thermometer /> {num(temperature(s.outside_temp, units.temp))} {tempLabel(units.temp)}
            </Badge>
          ) : null}
          {s.sentry_likely ? (
            <Badge tone="warn" title="The car stayed awake most of the time: likely Sentry Mode or climate (TeslaMate does not log Sentry Mode)">
              <ShieldAlert /> Likely Sentry
            </Badge>
          ) : null}
        </div>
      </div>
      <div className="shrink-0 text-right text-sm font-medium tabular">{stayDuration(s.hours)}</div>
    </li>
  )
}
