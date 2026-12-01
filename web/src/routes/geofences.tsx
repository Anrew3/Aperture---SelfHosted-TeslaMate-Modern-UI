import { createFileRoute } from '@tanstack/react-router'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import * as maplibregl from 'maplibre-gl'
import { PolygonLayer, ScatterplotLayer } from '@deck.gl/layers'
import type { PickingInfo } from '@deck.gl/core'
import { AlertTriangle, Calculator, Loader2, MapPin, MousePointerClick, Plus, Save, Trash2, X } from 'lucide-react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from '@/api/client'
import { useDeleteGeofence, useGeofences, useSaveGeofence } from '@/api/queries'
import type { Geofence, GeofenceInput, RecalcResult } from '@/api/types'
import { useApp } from '@/hooks/app'
import { MapView, boundsOf, circlePolygon, haversineM, type MapHandle } from '@/components/map/MapView'
import { AnimatedTabs } from '@/components/fx/animated-tabs'
import { Card } from '@/components/ui/card'
import { PageHeader } from '@/components/common/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { ConfirmDialog, Dialog } from '@/components/ui/dialog'
import { Input, Label } from '@/components/ui/input'
import { Slider } from '@/components/ui/slider'
import { Skeleton } from '@/components/ui/skeleton'
import { EmptyState, ErrorState } from '@/components/ui/states'
import { currencySymbol, money, num } from '@/lib/format'
import { cn } from '@/lib/utils'

export const Route = createFileRoute('/geofences')({ component: GeofencesPage })

interface Draft extends GeofenceInput {
  id?: number
}

const toDraft = (g: Geofence): Draft => ({
  id: g.id,
  name: g.name,
  latitude: g.latitude,
  longitude: g.longitude,
  radius: g.radius,
  billing_type: g.billing_type,
  cost_per_unit: g.cost_per_unit,
  session_fee: g.session_fee,
})
const toInput = ({ id: _id, ...rest }: Draft): GeofenceInput => rest

function GeofencesPage() {
  const q = useGeofences()
  const { units } = useApp()
  const mapRef = useRef<MapHandle>(null)
  const [draft, setDraft] = useState<Draft | null>(null)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [recalcFor, setRecalcFor] = useState<{ id: number; name: string; count: number } | null>(null)
  const save = useSaveGeofence()
  const del = useDeleteGeofence()
  const fences = useMemo(() => q.data ?? [], [q.data])
  const impact = useImpact(draft)

  const select = (g: Geofence) => {
    setDraft(toDraft(g))
    mapRef.current?.flyTo(g.longitude, g.latitude, 15)
  }
  const [picked, setPicked] = useState<Geofence | null>(null)
  useEffect(() => {
    if (!picked) return
    mapRef.current?.flyTo(picked.longitude, picked.latitude, 15)
  }, [picked])
  const startNew = (lng: number, lat: number) => setDraft({ name: '', latitude: lat, longitude: lng, radius: 100, billing_type: 'per_kwh', cost_per_unit: null, session_fee: null })

  const holder = useRef<HTMLDivElement>(null)

  const layers = useMemo(() => {
    const others = fences.filter((f) => f.id !== draft?.id)
    const overlapIds = new Set(impact.data?.overlaps.map((o) => o.id) ?? [])
    return [
      new PolygonLayer<Geofence>({
        id: 'fences',
        data: others,
        getPolygon: (g) => circlePolygon(g.longitude, g.latitude, g.radius),
        getFillColor: (g) => (overlapIds.has(g.id) ? [217, 119, 6, 40] : [107, 114, 128, 28]),
        getLineColor: (g) => (overlapIds.has(g.id) ? [217, 119, 6, 220] : [107, 114, 128, 200]),
        lineWidthMinPixels: 1.5,
        pickable: true,
        onClick: (info) => {
          if (info.object) {
            setDraft(toDraft(info.object))
            setPicked(info.object)
          }
          return true
        },
        updateTriggers: { getFillColor: [...overlapIds], getLineColor: [...overlapIds] },
      }),
      new ScatterplotLayer<Geofence>({
        id: 'fence-dots',
        data: others,
        getPosition: (g) => [g.longitude, g.latitude],
        getRadius: (g) => g.radius,
        radiusMinPixels: 5,
        radiusMaxPixels: 7,
        getFillColor: (g) => (overlapIds.has(g.id) ? [217, 119, 6, 255] : [107, 114, 128, 255]),
        getLineColor: [255, 255, 255, 230],
        stroked: true,
        lineWidthMinPixels: 1.5,
        pickable: true,
        onClick: (info) => {
          if (info.object) {
            setDraft(toDraft(info.object))
            setPicked(info.object)
          }
          return true
        },
        updateTriggers: { getFillColor: [...overlapIds] },
      }),
      draft
        ? new PolygonLayer<number>({
            id: 'draft',
            data: [0],
            getPolygon: () => circlePolygon(draft.longitude, draft.latitude, draft.radius),
            getFillColor: [0, 111, 255, 30],
            getLineColor: [0, 111, 255, 255],
            lineWidthMinPixels: 2,
            updateTriggers: { getPolygon: [draft.latitude, draft.longitude, draft.radius] },
          })
        : null,
    ]
  }, [fences, draft, impact.data, setDraft])

  // Draggable centre + radius handle markers.
  const centre = useRef<maplibregl.Marker | null>(null)
  const handle = useRef<maplibregl.Marker | null>(null)
  const draftRef = useRef(draft)
  useEffect(() => {
    draftRef.current = draft
  })
  const syncMarkers = useCallback(() => {
    const map = mapRef.current?.map
    const d = draftRef.current
    if (!map) return
    if (!d) {
      centre.current?.remove()
      handle.current?.remove()
      centre.current = handle.current = null
      return
    }
    const hp = handlePos(d)
    if (!centre.current) {
      const el = document.createElement('div')
      el.className = 'size-4 rounded-full border-[3px] border-white bg-[var(--accent)] shadow-[0_1px_3px_rgba(0,0,0,0.3)] cursor-grab'
      el.setAttribute('aria-label', 'Drag to move geofence')
      centre.current = new maplibregl.Marker({ element: el, draggable: true }).setLngLat([d.longitude, d.latitude]).addTo(map)
      centre.current.on('drag', () => {
        const p = centre.current!.getLngLat()
        setDraft((x) => (x ? { ...x, latitude: p.lat, longitude: p.lng } : x))
      })
    } else centre.current.setLngLat([d.longitude, d.latitude])
    if (!handle.current) {
      const el = document.createElement('div')
      el.className = 'size-3.5 rounded-full border-2 border-[var(--accent)] bg-white shadow-[0_1px_3px_rgba(0,0,0,0.3)] cursor-ew-resize'
      el.setAttribute('aria-label', 'Drag to resize geofence')
      handle.current = new maplibregl.Marker({ element: el, draggable: true }).setLngLat(hp).addTo(map)
      handle.current.on('drag', () => {
        const p = handle.current!.getLngLat()
        const cur = draftRef.current
        if (!cur) return
        const r = Math.max(10, Math.min(5000, Math.round(haversineM(cur.latitude, cur.longitude, p.lat, p.lng))))
        setDraft((x) => (x ? { ...x, radius: r } : x))
      })
      handle.current.on('dragend', () => {
        const cur = draftRef.current
        if (cur) handle.current?.setLngLat(handlePos(cur))
      })
    } else if (!(handle.current as unknown as { _isDragging?: boolean })._isDragging) handle.current.setLngLat(hp)
  }, [])
  useEffect(() => {
    syncMarkers()
  }, [draft, syncMarkers])
  useEffect(
    () => () => {
      centre.current?.remove()
      handle.current?.remove()
    },
    [],
  )

  const bounds = useMemo(() => boundsOf(fences.map((f) => [f.longitude, f.latitude])), [fences])
  const valid = draft != null && draft.name.trim().length > 0 && draft.radius > 0

  const doSave = () => {
    if (!draft || !valid) return
    const recalculable = impact.data?.charges_cost_recalculable ?? 0
    save.mutate(
      { id: draft.id, input: toInput(draft) },
      {
        onSuccess: (g) => {
          setDraft(toDraft(g))
          if (recalculable > 0) setRecalcFor({ id: g.id, name: g.name, count: recalculable })
        },
      },
    )
  }

  return (
    <div ref={holder} className="space-y-10">
      <PageHeader
        title="Geofences"
        subtitle="Name places and set what charging there costs."
        actions={
          <Button
            onClick={() => {
              const c = mapRef.current?.map?.getCenter()
              if (c) startNew(c.lng, c.lat)
            }}
          >
            <Plus /> New geofence
          </Button>
        }
      />
      <div className="grid gap-5 lg:grid-cols-[380px_1fr]">
        <div className="order-2 space-y-5 lg:order-1">
          {draft ? (
            <Editor
              draft={draft}
              setDraft={setDraft}
              impact={impact}
              currency={units.currency}
              saving={save.isPending}
              saveError={save.error}
              valid={valid}
              onSave={doSave}
              onCancel={() => setDraft(null)}
              onDelete={() => setConfirmDelete(true)}
            />
          ) : null}
          <Card className="overflow-hidden">
            {q.isLoading ? (
              <div className="space-y-2 p-3">
                {[0, 1, 2].map((i) => (
                  <Skeleton key={i} className="h-14" />
                ))}
              </div>
            ) : q.isError ? (
              <ErrorState error={q.error} onRetry={() => q.refetch()} />
            ) : !fences.length ? (
              <EmptyState icon={<MapPin />} title="No geofences yet" hint="Click anywhere on the map to add one." />
            ) : (
              <ul className="space-y-0.5 p-2">
                {fences.map((g) => (
                  <li key={g.id}>
                    <button type="button" onClick={() => select(g)} className={cn('flex w-full items-center gap-3 rounded-lg px-3 py-3 text-left transition-colors duration-[250ms] hover:bg-inset', draft?.id === g.id && 'bg-inset')}>
                      <div className="grid size-9 shrink-0 place-items-center rounded-full bg-inset text-muted">
                        <MapPin className="size-4" />
                      </div>
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-sm font-medium">{g.name}</div>
                        <div className="text-xs text-subtle">
                          {num(g.radius)} m · {g.stats.charges} charges · {g.stats.drives_start + g.stats.drives_end} drives
                        </div>
                      </div>
                      <div className="shrink-0 text-right text-xs tabular text-muted">
                        {g.cost_per_unit != null ? `${money(g.cost_per_unit, units.currency, { digits: 2 })}/${g.billing_type === 'per_kwh' ? 'kWh' : 'min'}` : 'No tariff'}
                      </div>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </Card>
        </div>
        <Card className="relative order-1 h-[52vh] min-h-80 overflow-hidden lg:order-2 lg:h-[640px]">
          <MapView
            ref={mapRef}
            className="absolute inset-0"
            layers={layers}
            getTooltip={fenceTooltip}
            fitTo={draft ? null : bounds}
            fitPadding={80}
            onLoad={() => syncMarkers()}
            onClick={(e) => {
              if (!draftRef.current) startNew(e.lngLat.lng, e.lngLat.lat)
            }}
          >
            {!draft ? (
              <div className="pointer-events-none absolute left-4 top-4 z-10 flex items-center gap-2 whitespace-nowrap rounded-full bg-popover px-3 py-1.5 text-[13px] text-muted shadow-pop">
                <MousePointerClick className="size-3.5" /> Click the map to add a geofence
              </div>
            ) : (
              <div className="pointer-events-none absolute left-4 right-16 top-4 z-10 w-fit rounded-full bg-popover px-3 py-1.5 text-[13px] text-muted shadow-pop">
                Drag the centre to move · drag the white handle to resize
              </div>
            )}
          </MapView>
        </Card>
      </div>
      <ConfirmDialog
        open={confirmDelete}
        onOpenChange={setConfirmDelete}
        destructive
        title={`Delete “${draft?.name}”?`}
        description="Drives and charges linked to this geofence will be unlinked. Their recorded costs stay as they are."
        confirmLabel="Delete"
        onConfirm={() => {
          if (draft?.id != null) del.mutate(draft.id, { onSuccess: () => setDraft(null) })
        }}
      />
      <RecalcDialog key={recalcFor?.id ?? 'none'} target={recalcFor} onClose={() => setRecalcFor(null)} currency={units.currency} />
    </div>
  )
}

function fenceTooltip(info: PickingInfo) {
  const g = info.object as Geofence | undefined
  if (!g || info.layer?.id !== 'fence-dots' && info.layer?.id !== 'fences') return null
  return {
    text: `${g.name} · ${Math.round(g.radius)} m`,
    style: { background: 'var(--bg-elev)', color: 'var(--fg)', border: '1px solid var(--border)', borderRadius: '6px', padding: '4px 8px', fontSize: '12px', boxShadow: '0 4px 12px rgba(0,0,0,.08)' },
  }
}

function handlePos(d: Draft): [number, number] {
  const dLng = d.radius / (111_320 * Math.cos((d.latitude * Math.PI) / 180))
  return [d.longitude + dLng, d.latitude]
}

function useDebounced<T>(value: T, ms: number): T {
  const [v, setV] = useState(value)
  useEffect(() => {
    const t = setTimeout(() => setV(value), ms)
    return () => clearTimeout(t)
  }, [value, ms])
  return v
}

function useImpact(draft: Draft | null) {
  const key = useDebounced(draft ? JSON.stringify(draft) : '', 400)
  const q = useQuery({
    queryKey: ['geofence-impact', key],
    enabled: key !== '',
    placeholderData: keepPreviousData,
    queryFn: ({ signal }) => {
      const d = JSON.parse(key) as Draft
      return api.geofenceImpact({ ...toInput(d), name: d.name || 'Untitled', ...(d.id != null ? { id: d.id } : {}) }, signal)
    },
  })
  return { data: draft ? (q.data ?? null) : null, loading: q.isFetching, error: q.error }
}

function Editor({
  draft,
  setDraft,
  impact,
  currency,
  saving,
  saveError,
  valid,
  onSave,
  onCancel,
  onDelete,
}: {
  draft: Draft
  setDraft: (fn: (d: Draft | null) => Draft | null) => void
  impact: ReturnType<typeof useImpact>
  currency: string
  saving: boolean
  saveError: unknown
  valid: boolean
  onSave: () => void
  onCancel: () => void
  onDelete: () => void
}) {
  const set = (patch: Partial<Draft>) => setDraft((d) => (d ? { ...d, ...patch } : d))
  const numOrNull = (s: string) => {
    if (s.trim() === '') return null
    const n = Number(s.replace(',', '.'))
    return Number.isFinite(n) && n >= 0 ? n : null
  }
  const sym = currencySymbol(currency)
  const i = impact.data
  return (
    <Card className="space-y-5 p-6">
      <div className="flex items-center justify-between">
        <div className="text-[21px] font-semibold tracking-[-0.015em]">{draft.id != null ? 'Edit geofence' : 'New geofence'}</div>
        <button type="button" onClick={onCancel} className="rounded-lg p-1 text-muted hover:bg-sunken hover:text-fg" aria-label="Close editor">
          <X className="size-4" />
        </button>
      </div>
      <div>
        <Label htmlFor="gf-name">Name</Label>
        <Input id="gf-name" value={draft.name} placeholder="e.g. Home" onChange={(e) => set({ name: e.target.value })} />
      </div>
      <div>
        <div className="mb-1.5 flex justify-between text-xs font-medium text-muted">
          <span>Radius</span>
          <span className="tabular">{num(draft.radius)} m</span>
        </div>
        <Slider min={10} max={1000} step={5} value={[Math.min(1000, draft.radius)]} onValueChange={([v]) => set({ radius: v })} aria-label="Radius" />
      </div>
      <div>
        <Label>Billing</Label>
        <AnimatedTabs
          size="sm"
          ariaLabel="Billing type"
          value={draft.billing_type}
          onChange={(v) => set({ billing_type: v })}
          options={[
            { value: 'per_kwh', label: 'Per kWh' },
            { value: 'per_minute', label: 'Per minute' },
          ]}
        />
      </div>
      <div className="grid grid-cols-2 gap-3">
        <div>
          <Label htmlFor="gf-cost">
            Cost {sym}/{draft.billing_type === 'per_kwh' ? 'kWh' : 'min'}
          </Label>
          <NumberField id="gf-cost" value={draft.cost_per_unit} onChange={(s) => set({ cost_per_unit: numOrNull(s) })} />
        </div>
        <div>
          <Label htmlFor="gf-fee">Session fee {sym}</Label>
          <NumberField id="gf-fee" value={draft.session_fee} onChange={(s) => set({ session_fee: numOrNull(s) })} />
        </div>
      </div>

      <div className="rounded-lg bg-inset p-4 text-xs">
        <div className="mb-2 flex items-center gap-1.5 font-medium text-muted">
          Impact preview {impact.loading ? <Loader2 className="size-3 animate-spin" /> : null}
        </div>
        {impact.error ? (
          <div className="text-danger">{(impact.error as Error).message}</div>
        ) : i ? (
          <div className="space-y-2">
            <div className="grid grid-cols-3 gap-2 text-center">
              <ImpactNum label="charges" value={i.charges_matched} />
              <ImpactNum label="drive starts" value={i.drives_start_matched} />
              <ImpactNum label="drive ends" value={i.drives_end_matched} />
            </div>
            {i.overlaps.length ? (
              <div className="flex items-start gap-1.5 text-warn">
                <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
                <span>Overlaps {i.overlaps.map((o) => o.name).join(', ')}</span>
              </div>
            ) : null}
            {i.charges_cost_recalculable ? <div className="text-muted">{i.charges_cost_recalculable} past charges inside can have their cost recalculated after saving.</div> : null}
          </div>
        ) : (
          <div className="text-subtle">Calculating…</div>
        )}
      </div>

      {saveError ? <div className="text-xs text-danger">{(saveError as Error).message}</div> : null}
      <div className="flex items-center gap-2">
        <Button onClick={onSave} disabled={!valid || saving}>
          <Save /> {saving ? 'Saving…' : 'Save'}
        </Button>
        {draft.id != null ? (
          <Button variant="ghost" className="ml-auto text-danger hover:text-danger" onClick={onDelete}>
            <Trash2 /> Delete
          </Button>
        ) : null}
      </div>
    </Card>
  )
}

function NumberField({ id, value, onChange }: { id: string; value: number | null; onChange: (s: string) => void }) {
  const [text, setText] = useState(value == null ? '' : String(value))
  const last = useRef(value)
  useEffect(() => {
    if (value !== last.current) {
      setText(value == null ? '' : String(value))
      last.current = value
    }
  }, [value])
  return (
    <Input
      id={id}
      inputMode="decimal"
      placeholder="—"
      className="font-mono"
      value={text}
      onChange={(e) => {
        setText(e.target.value)
        onChange(e.target.value)
      }}
    />
  )
}

function ImpactNum({ label, value }: { label: string; value: number }) {
  return (
    <div className="rounded-[10px] bg-elev px-2 py-2">
      <div className="text-base font-semibold tabular">{value}</div>
      <div className="text-[10px] text-subtle">{label}</div>
    </div>
  )
}

function RecalcDialog({ target, onClose, currency }: { target: { id: number; name: string; count: number } | null; onClose: () => void; currency: string }) {
  const [onlyEmpty, setOnlyEmpty] = useState(true)
  const [preview, setPreview] = useState<RecalcResult | null>(null)
  const [done, setDone] = useState<RecalcResult | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const run = async (dry: boolean) => {
    if (!target) return
    setBusy(true)
    setError(null)
    try {
      const r = await api.recalculateCosts(target.id, { dry_run: dry, only_empty: onlyEmpty })
      if (dry) setPreview(r)
      else setDone(r)
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Failed')
    } finally {
      setBusy(false)
    }
  }
  const r = done ?? preview
  return (
    <Dialog open={target != null} onOpenChange={(o) => !o && onClose()} title={`Recalculate costs of ${target?.count ?? 0} past charges?`} description={`Apply “${target?.name}”’s tariff to charging sessions inside it.`}>
      <div className="space-y-4">
        <AnimatedTabs
          size="sm"
          ariaLabel="Which charges"
          value={onlyEmpty ? 'empty' : 'all'}
          onChange={(v) => {
            setOnlyEmpty(v === 'empty')
            setPreview(null)
          }}
          options={[
            { value: 'empty', label: 'Only charges without a cost' },
            { value: 'all', label: 'All charges inside' },
          ]}
        />
        {r ? (
          <div className="rounded-lg bg-inset p-4 text-sm">
            <div className="flex items-center gap-2">
              {done ? <Badge tone="ok">Applied</Badge> : <Badge tone="accent">Preview</Badge>}
              <span>{r.charges_updated} charges</span>
            </div>
            <div className="mt-2 flex items-baseline gap-2 tabular">
              <span className="text-muted line-through">{money(r.total_cost_before, currency)}</span>
              <span>→</span>
              <span className="text-lg font-semibold">{money(r.total_cost_after, currency)}</span>
            </div>
            {r.sample.length ? (
              <ul className="mt-2 max-h-40 space-y-0.5 overflow-y-auto text-xs text-muted tabular">
                {r.sample.map((s) => (
                  <li key={s.charge_id} className="flex justify-between">
                    <span>Charge #{s.charge_id}</span>
                    <span>
                      {money(s.before, currency)} → {money(s.after, currency)}
                    </span>
                  </li>
                ))}
              </ul>
            ) : null}
          </div>
        ) : null}
        {preview && !done && preview.charges_updated === 0 && onlyEmpty ? <div className="text-xs text-muted">Every charge here already has a cost. Choose “All charges inside” to overwrite them.</div> : null}
        {error ? <div className="text-sm text-danger">{error}</div> : null}
        <div className="flex justify-end gap-2">
          <Button variant="ghost" onClick={onClose}>
            {done ? 'Close' : 'Not now'}
          </Button>
          {!done ? (
            preview ? (
              <Button onClick={() => run(false)} disabled={busy || preview.charges_updated === 0}>
                <Calculator /> {busy ? 'Applying…' : `Apply to ${preview.charges_updated}`}
              </Button>
            ) : (
              <Button variant="secondary" onClick={() => run(true)} disabled={busy}>
                <Calculator /> {busy ? 'Calculating…' : 'Preview changes'}
              </Button>
            )
          ) : null}
        </div>
      </div>
    </Dialog>
  )
}
