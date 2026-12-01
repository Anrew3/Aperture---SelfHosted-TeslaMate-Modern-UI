import { useEffect, useMemo, useState } from 'react'
import { ArrowLeft, BatteryCharging, Building, CursorPointer, Flash, InfoCircle, MapPin, PathArrow as RouteIcon, Search, SystemRestart } from 'iconoir-react'
import { useCarState, useDrivesInfinite, usePlaceSearch, useRangePrediction } from '@/api/queries'
import type { RangePrediction, RangeRequestQuery } from '@/api/types'
import { useApp } from '@/hooks/app'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { Slider } from '@/components/ui/slider'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorState } from '@/components/ui/states'
import { AnimatedTabs } from '@/components/fx/animated-tabs'
import { duration, fmt, num, placeName, shortDate } from '@/lib/format'
import { distance, distanceLabel, efficiency, effLabel, speed, speedLabel, temperature, tempLabel } from '@/lib/units'
import { verdictTone } from '@/lib/range'
import { cn } from '@/lib/utils'
import { RangeGauge } from './RangeGauge'

export type RangeDest =
  | { kind: 'point'; lat: number; lon: number; label: string | null }
  | { kind: 'geofence' | 'address' | 'drive'; id: number; label: string }

export function destQuery(d: RangeDest): RangeRequestQuery {
  switch (d.kind) {
    case 'point':
      return { lat: Number(d.lat.toFixed(6)), lon: Number(d.lon.toFixed(6)), ...(d.label ? { label: d.label } : {}) }
    case 'geofence':
      return { geofence_id: d.id }
    case 'address':
      return { address_id: d.id }
    case 'drive':
      return { drive_id: d.id }
  }
}

function useDebounced<T>(v: T, ms = 250): T {
  const [d, setD] = useState(v)
  useEffect(() => {
    const t = setTimeout(() => setD(v), ms)
    return () => clearTimeout(t)
  }, [v, ms])
  return d
}

/** Destination picker + options + result. `onPickOnMap` shows the "click the map" hint (map page). */
export function RangePlanner({ dest, onDest, pickOnMap, onResult, className }: { dest: RangeDest | null; onDest: (d: RangeDest | null) => void; pickOnMap?: boolean; onResult?: (p: RangePrediction | null) => void; className?: string }) {
  const { carId } = useApp()
  const state = useCarState(carId).data
  const [soc, setSoc] = useState<number | null>(null)
  const [roundTrip, setRoundTrip] = useState(false)
  const [climate, setClimate] = useState(true)
  const startSoc = soc ?? state?.battery_level ?? 80
  const q = useDebounced<RangeRequestQuery | null>(
    dest ? { ...destQuery(dest), ...(soc != null ? { start_soc: soc } : {}), round_trip: roundTrip, ...(climate ? {} : { climate: false }) } : null,
  )
  const p = useRangePrediction(carId, q)
  const result = dest ? (p.data ?? null) : null
  useEffect(() => onResult?.(result), [result, onResult])

  if (!dest) return <DestinationPicker onPick={onDest} pickOnMap={pickOnMap} className={className} />

  return (
    <div className={cn('space-y-5', className)}>
      <div className="flex items-center gap-3">
        <button type="button" onClick={() => onDest(null)} className="grid size-8 shrink-0 place-items-center rounded-full bg-sunken text-muted hover:text-fg" aria-label="Choose another destination">
          <ArrowLeft className="size-4" />
        </button>
        <div className="min-w-0 flex-1">
          <div className="text-xs font-semibold uppercase tracking-[0.02em] text-muted">To</div>
          <div className="truncate text-[17px] font-semibold">{dest.label ?? p.data?.destination.label ?? 'Dropped pin'}</div>
        </div>
        {p.isFetching ? <SystemRestart className="size-4 animate-spin text-muted" /> : null}
      </div>

      {p.isError ? (
        <ErrorState error={p.error} onRetry={() => p.refetch()} />
      ) : p.data ? (
        <RangeResult p={p.data} />
      ) : (
        <div className="flex flex-col items-center gap-4 py-4">
          <Skeleton className="size-[220px] rounded-full" />
          <Skeleton className="h-6 w-56" />
        </div>
      )}

      <div className="space-y-4 rounded-xl bg-elev p-4">
        <div className="flex items-center gap-3">
          <BatteryCharging className="size-4 shrink-0 text-muted" />
          <span className="w-24 shrink-0 text-sm">Leave with</span>
          <Slider min={5} max={100} step={1} value={[startSoc]} onValueChange={([v]) => setSoc(v)} aria-label="Departure state of charge" />
          <span className="w-11 shrink-0 text-right text-sm tabular">{num(startSoc)}%</span>
        </div>
        <label className="flex items-center justify-between gap-3 text-sm">
          <span>Round trip</span>
          <Switch checked={roundTrip} onCheckedChange={setRoundTrip} aria-label="Round trip" />
        </label>
        <label className="flex items-center justify-between gap-3 text-sm">
          <span>Include climate</span>
          <Switch checked={climate} onCheckedChange={setClimate} aria-label="Include climate" />
        </label>
      </div>
      <p className="text-xs text-subtle">Offline estimate from your own drives in TeslaMate. No traffic, weather or routing service is used.</p>
    </div>
  )
}

function DestinationPicker({ onPick, pickOnMap, className }: { onPick: (d: RangeDest) => void; pickOnMap?: boolean; className?: string }) {
  const { carId } = useApp()
  const [text, setText] = useState('')
  const [tab, setTab] = useState<'places' | 'drives'>('places')
  const q = useDebounced(text.trim())
  const places = usePlaceSearch(carId, q, tab === 'places')
  const drives = useDrivesInfinite(tab === 'drives' ? carId : undefined, { limit: 12 })
  const recent = useMemo(() => (drives.data?.pages[0]?.items ?? []).filter((d) => d.end.latitude != null).slice(0, 12), [drives.data])
  const row = 'flex w-full items-center gap-3 rounded-xl px-3 py-2.5 text-left transition-colors hover:bg-sunken'
  return (
    <div className={cn('space-y-4', className)}>
      <div className="relative">
        <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-subtle" />
        <Input autoFocus value={text} onChange={(e) => { setText(e.target.value); setTab('places') }} placeholder="Search your places" aria-label="Search your places" className="pl-9" maxLength={100} />
      </div>
      {pickOnMap ? (
        <div className="flex items-center gap-2 rounded-xl bg-accent/10 px-3 py-2 text-[13px] text-accent">
          <CursorPointer className="size-4 shrink-0" /> Or click anywhere on the map.
        </div>
      ) : null}
      <AnimatedTabs size="sm" ariaLabel="Destination source" value={tab} onChange={setTab} options={[{ value: 'places', label: 'Places' }, { value: 'drives', label: 'Recent drives' }]} />
      <div className="-mx-1 max-h-[42vh] min-h-40 overflow-y-auto">
        {tab === 'places' ? (
          places.isLoading ? (
            <ListSkeleton />
          ) : places.data?.length ? (
            places.data.map((h) => (
              <button key={`${h.kind}${h.id}`} type="button" className={row} onClick={() => onPick({ kind: h.kind, id: h.id, label: h.label })}>
                <span className="grid size-8 shrink-0 place-items-center rounded-full bg-sunken text-muted">{h.kind === 'geofence' ? <MapPin className="size-4" /> : <Building className="size-4" />}</span>
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[15px] font-medium">{h.label}</span>
                  <span className="text-xs text-subtle">{h.kind === 'geofence' ? 'Geofence' : 'Past destination'}{h.visits ? ` · ${h.visits} visit${h.visits === 1 ? '' : 's'}` : ''}</span>
                </span>
              </button>
            ))
          ) : (
            <div className="px-3 py-8 text-center text-sm text-muted">{q ? 'No place you’ve driven to matches.' : 'No places yet.'}</div>
          )
        ) : drives.isLoading ? (
          <ListSkeleton />
        ) : (
          recent.map((d) => (
            <button key={d.id} type="button" className={row} onClick={() => onPick({ kind: 'drive', id: d.id, label: placeName(d.end) })}>
              <span className="grid size-8 shrink-0 place-items-center rounded-full bg-sunken text-muted">
                <RouteIcon className="size-4" />
              </span>
              <span className="min-w-0 flex-1">
                <span className="block truncate text-[15px] font-medium">{placeName(d.end)}</span>
                <span className="text-xs text-subtle">from {placeName(d.start)} · {shortDate(d.start_date)}</span>
              </span>
            </button>
          ))
        )}
      </div>
    </div>
  )
}

function ListSkeleton() {
  return (
    <div className="space-y-2 px-1">
      {[0, 1, 2, 3].map((i) => (
        <Skeleton key={i} className="h-12 rounded-xl" />
      ))}
    </div>
  )
}

const VERDICT_BADGE = { yes: 'You can make it', tight: 'Tight', charge_first: 'Charge first', stop_needed: 'Charging stop' } as const

export function RangeResult({ p }: { p: RangePrediction }) {
  const { units } = useApp()
  const tone = verdictTone(p.verdict)
  const [more, setMore] = useState(false)
  return (
    <div className="space-y-5" data-testid="range-result">
      <div className="flex flex-col items-center text-center">
        <RangeGauge band={p.return ?? p.arrival} reserve={p.reserve_pct} tone={tone} caption={p.return ? 'Back home' : 'On arrival'} />
        <Badge tone={tone} className="mt-1">{VERDICT_BADGE[p.verdict]}</Badge>
        <div className="mt-2 text-[24px] font-semibold leading-tight tracking-[-0.02em]">{p.headline}</div>
        <div className="mt-1 text-sm text-muted">
          {p.round_trip && p.return ? `Arrive with ${num(Math.max(0, p.arrival.p50))}% (${num(Math.max(0, p.arrival.p10))}–${num(Math.max(0, p.arrival.p90))}%), then drive back` : `Leave with at least ${num(Math.min(100, p.min_departure_soc))}% to keep ${num(p.reserve_pct)}% in reserve`}
          {p.min_departure_soc > 100 ? ' · more than a full charge' : ''}
        </div>
      </div>

      <div className="grid grid-cols-2 gap-3">
        <Stat label={p.round_trip ? 'Distance (each way)' : 'Distance'} value={`${num(distance(p.route.distance_km, units.length))} ${distanceLabel(units.length)}`} sub={p.route.source === 'past_drive' ? `From ${p.route.matched_drives} past drive${p.route.matched_drives === 1 ? '' : 's'}` : `Estimate · straight line × ${num(p.route.detour_factor ?? 1.25, 2)}`} />
        <Stat label={p.round_trip ? 'Energy (both ways)' : 'Energy'} value={fmt.kwh(p.energy_kwh.p50)} sub={`${num(p.energy_kwh.p10, 1)}–${num(p.energy_kwh.p90, 1)} kWh`} />
        <Stat label="Drive time" value={duration(p.route.duration_min * (p.round_trip ? 2 : 1))} sub={`~${num(speed(p.route.speed_kmh, units.length))} ${speedLabel(units.length)} average`} />
        <Stat label="Leave with" value={`≥ ${num(Math.min(100, p.min_departure_soc))}%`} sub={`Now ${num(p.start_soc)}%`} />
      </div>

      {p.chargers.length ? (
        <div className="rounded-xl bg-elev p-4">
          <div className="mb-2 flex items-center gap-2 text-sm font-semibold">
            <Flash className="size-4 text-accent" /> DC chargers you’ve used on the way
          </div>
          <ul className="space-y-2">
            {p.chargers.map((c) => (
              <li key={`${c.name}${c.latitude}`} className="flex items-center gap-3 text-sm">
                <span className="min-w-0 flex-1 truncate">{c.name}</span>
                <span className="shrink-0 text-xs tabular text-muted">
                  {num(distance(c.along_km, units.length))} {distanceLabel(units.length)} in · {c.sessions}× · last {shortDate(c.last_used)}
                </span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}

      <div>
        <Button variant="ghost" size="sm" onClick={() => setMore((m) => !m)} aria-expanded={more} className="-ml-3">
          <InfoCircle /> How this is estimated
        </Button>
        {more ? (
          <div className="mt-2 space-y-3 rounded-xl bg-elev p-4 text-sm">
            <ul className="list-disc space-y-1 pl-5 text-muted">
              {p.notes.map((n) => (
                <li key={n}>{n}</li>
              ))}
            </ul>
            <dl className="grid grid-cols-2 gap-x-4 gap-y-1.5 text-[13px]">
              <dt className="text-muted">Base consumption</dt>
              <dd className="text-right tabular">{num(efficiency(p.model.base_wh_km, units.length))} {effLabel(units.length)}</dd>
              <dt className="text-muted">Outside</dt>
              <dd className="text-right tabular">{p.outside_temp_c != null ? `${num(temperature(p.outside_temp_c, units.temp))} ${tempLabel(units.temp)}` : '—'}</dd>
              <dt className="text-muted">Climate</dt>
              <dd className="text-right tabular">{num(p.model.climate_kwh, 1)} kWh</dd>
              <dt className="text-muted">Elevation</dt>
              <dd className="text-right tabular">{num(p.model.elevation_kwh, 1)} kWh</dd>
              <dt className="text-muted">Regen recovered</dt>
              <dd className="text-right tabular">{num(p.model.regen_fraction * 100)}% {p.model.regen_source === 'learned' ? '(learned)' : '(typical)'}</dd>
              <dt className="text-muted">Battery</dt>
              <dd className="text-right tabular">{num(p.model.capacity_kwh)} kWh</dd>
            </dl>
          </div>
        ) : null}
      </div>
    </div>
  )
}

function Stat({ label, value, sub }: { label: string; value: string; sub?: string }) {
  return (
    <div className="rounded-xl bg-elev px-4 py-3">
      <div className="text-xs text-muted">{label}</div>
      <div className="mt-0.5 text-[19px] font-semibold tabular tracking-[-0.01em]">{value}</div>
      {sub ? <div className="mt-0.5 truncate text-xs text-subtle">{sub}</div> : null}
    </div>
  )
}
