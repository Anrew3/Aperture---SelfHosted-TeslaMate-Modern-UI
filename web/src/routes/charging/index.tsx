import { createFileRoute, Link } from '@tanstack/react-router'
import { useMemo, useState } from 'react'
import { BatteryCharging, Coins, Gift, MapPin, PlugZap, Zap } from 'lucide-react'
import { useChargeStats, useChargesInfinite, useGeofences } from '@/api/queries'
import type { Bucket, ChargeStats, ChargeSummary } from '@/api/types'
import { useApp } from '@/hooks/app'
import { Reveal } from '@/components/fx/reveal'
import { AnimatedTabs } from '@/components/fx/animated-tabs'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Select } from '@/components/ui/select'
import { Skeleton } from '@/components/ui/skeleton'
import { EmptyState, ErrorState } from '@/components/ui/states'
import { StatTile } from '@/components/dashboard/StatTile'
import { PageHeader } from '@/components/common/PageHeader'
import { RecommendedChip } from '@/components/charging/PriceSuggestion'
import { recommendedChip } from '@/lib/dcfc'
import { BucketTabs, PresetTabs, bucketLabel, defaultBucket } from '@/components/common/RangeControls'
import { InfiniteSentinel } from '@/components/common/InfiniteSentinel'
import { EChart, axis, xaxis, baseOption, useChartTheme, type ChartTheme, type EChartOption } from '@/components/charts/EChart'
import { ChartCard } from '@/components/charts/ChartCard'
import { currencySymbol, duration, fmt, money, moneyPerKwh, num, placeName } from '@/lib/format'
import { presetRange, type RangePreset } from '@/lib/utils'
import type { Units } from '@/lib/units'

export const Route = createFileRoute('/charging/')({ component: Charging })

function Charging() {
  const { carId, units, car } = useApp()
  const [preset, setPreset] = useState<RangePreset>('1y')
  const [bucket, setBucket] = useState<Bucket>('month')
  const range = useMemo(() => presetRange(preset), [preset])
  const stats = useChargeStats(carId, { ...range, bucket })
  const t = useChartTheme()
  const tot = stats.data?.totals

  return (
    <Reveal className="space-y-12" deps={[carId]}>
      <PageHeader
        title="Charging"
        subtitle="What charging costs you, and where"
        actions={
          <>
            <PresetTabs
              value={preset}
              onChange={(p) => {
                setPreset(p)
                setBucket(defaultBucket(p) === 'day' ? 'week' : defaultBucket(p))
              }}
            />
            <BucketTabs value={bucket} onChange={setBucket} />
          </>
        }
      />
      {stats.isError ? (
        <Card>
          <ErrorState error={stats.error} onRetry={() => stats.refetch()} />
        </Card>
      ) : (
        <>
          <section className="grid grid-cols-2 gap-5 lg:grid-cols-4">
            <StatTile label="Total cost" icon={<Coins />} loading={stats.isLoading} value={tot?.cost} format={(v) => money(v, units.currency, { digits: 0 })} glow="var(--dc)" sub={tot ? `${tot.sessions} sessions · ${duration(tot.duration_min)}` : undefined} className="col-span-2 lg:col-span-1" />
            <StatTile label="Avg cost / kWh" icon={<Zap />} loading={stats.isLoading} value={tot?.avg_cost_per_kwh} format={(v) => money(v, units.currency, { digits: 3 })} unit="/kWh" />
            <StatTile label="Energy added" icon={<BatteryCharging />} loading={stats.isLoading} value={tot?.energy_added_kwh} format={(v) => num(v)} unit="kWh" glow="var(--charge)" sub={tot ? `${fmt.kwh(tot.energy_used_kwh, 0)} drawn · ${fmt.ratio(tot.charger_efficiency)} efficient` : undefined} />
            <StatTile label="Free energy" icon={<Gift />} loading={stats.isLoading} value={tot?.free_kwh} format={(v) => num(v)} unit="kWh" glow="var(--accent-2)" sub={car?.free_supercharging ? 'Free Supercharging' : tot && tot.avg_cost_per_kwh ? `≈ ${money(tot.free_kwh * tot.avg_cost_per_kwh, units.currency, { digits: 0 })} saved` : undefined} />
          </section>
          <section className="grid gap-5 lg:grid-cols-3">
            <div className="lg:col-span-2">
              <ChartCard title="Cost & energy" subtitle="AC vs DC energy (bars) and cost (line)" loading={stats.isLoading} empty={!stats.data?.buckets.length}>
                {stats.data ? <EChart option={costOption(stats.data, bucket, units, t)} height={280} /> : null}
              </ChartCard>
            </div>
            <ChartCard title="AC / DC split" loading={stats.isLoading} empty={!tot || tot.ac_kwh + tot.dc_kwh === 0}>
              {tot ? <AcDcSplit ac={tot.ac_kwh} dc={tot.dc_kwh} free={tot.free_kwh} /> : null}
            </ChartCard>
          </section>
          <section className="grid gap-5 lg:grid-cols-2">
            <LocationsTable stats={stats.data} loading={stats.isLoading} units={units} />
            <ChartCard title="State of charge" subtitle="Where sessions start and end" loading={stats.isLoading} empty={!stats.data?.soc_start_histogram.length}>
              {stats.data ? <EChart option={socOption(stats.data, t)} height={260} /> : null}
            </ChartCard>
          </section>
        </>
      )}
      <SessionList carId={carId} range={range} units={units} />
    </Reveal>
  )
}

function AcDcSplit({ ac, dc, free }: { ac: number; dc: number; free: number }) {
  const total = ac + dc || 1
  return (
    <div className="flex h-[240px] flex-col justify-center gap-5">
      <div className="flex h-2 overflow-hidden rounded-full bg-sunken">
        <div className="bg-accent transition-[width] duration-500" style={{ width: `${(ac / total) * 100}%` }} />
        <div className="bg-line-strong transition-[width] duration-500" style={{ width: `${(dc / total) * 100}%` }} />
      </div>
      <div className="grid grid-cols-2 gap-3">
        <div className="rounded-lg bg-inset p-4">
          <div className="flex items-center gap-1.5 text-xs text-muted">
            <span className="size-2 rounded-full bg-accent" /> AC
          </div>
          <div className="mt-1 text-xl font-semibold tabular">{num((ac / total) * 100)}%</div>
          <div className="text-xs text-subtle tabular">{fmt.kwh(ac, 0)}</div>
        </div>
        <div className="rounded-lg bg-inset p-4">
          <div className="flex items-center gap-1.5 text-xs text-muted">
            <span className="size-2 rounded-full bg-line-strong" /> DC
          </div>
          <div className="mt-1 text-xl font-semibold tabular">{num((dc / total) * 100)}%</div>
          <div className="text-xs text-subtle tabular">{fmt.kwh(dc, 0)}</div>
        </div>
      </div>
      {free > 0 ? (
        <div className="flex items-center gap-2 text-xs text-muted">
          <Gift className="size-3.5 text-muted" /> {fmt.kwh(free, 0)} free
        </div>
      ) : null}
    </div>
  )
}

function costOption(s: ChargeStats, b: Bucket, u: Units, t: ChartTheme): EChartOption {
  const sym = currencySymbol(u.currency)
  return {
    ...baseOption(t),
    xAxis: { type: 'category', data: s.buckets.map((x) => bucketLabel(x.start, b)), ...xaxis(t, { splitLine: { show: false } }) },
    yAxis: [
      { type: 'value', name: 'kWh', nameTextStyle: { color: t.subtle, fontSize: 10 }, ...axis(t) },
      { type: 'value', name: sym, nameTextStyle: { color: t.subtle, fontSize: 10 }, ...axis(t, { splitLine: { show: false } }) },
    ],
    series: [
      { name: 'AC', type: 'bar', stack: 'e', data: s.buckets.map((x) => +x.ac_kwh.toFixed(1)), itemStyle: { color: t.accent }, barMaxWidth: 18, animationDelay: (i: number) => i * 10 },
      { name: 'DC', type: 'bar', stack: 'e', data: s.buckets.map((x) => +x.dc_kwh.toFixed(1)), itemStyle: { color: t.series[2], borderRadius: [4, 4, 0, 0] }, barMaxWidth: 18, animationDelay: (i: number) => i * 10 + 40 },
      {
        name: 'Cost',
        type: 'line',
        yAxisIndex: 1,
        smooth: 0.2,
        symbol: 'circle',
        symbolSize: 4,
        data: s.buckets.map((x) => (x.cost != null ? +x.cost.toFixed(2) : null)),
        lineStyle: { color: t.fg, width: 2, cap: 'round', join: 'round' },
        itemStyle: { color: t.fg },
        tooltip: { valueFormatter: (v: number) => money(v, u.currency) },
      },
    ],
  }
}

function socOption(s: ChargeStats, t: ChartTheme): EChartOption {
  const socs = Array.from({ length: 11 }, (_, i) => i * 10)
  const val = (h: { soc: number; count: number }[], soc: number) => h.find((x) => x.soc === soc)?.count ?? 0
  return {
    ...baseOption(t),
    xAxis: { type: 'category', data: socs.map((x) => `${x}%`), ...xaxis(t, { splitLine: { show: false } }) },
    yAxis: { type: 'value', minInterval: 1, ...axis(t) },
    series: [
      { name: 'Start', type: 'bar', data: socs.map((x) => val(s.soc_start_histogram, x)), itemStyle: { color: t.series[2], borderRadius: [4, 4, 0, 0] }, barGap: '10%', barMaxWidth: 14 },
      { name: 'End', type: 'bar', data: socs.map((x) => val(s.soc_end_histogram, x)), itemStyle: { color: t.accent, borderRadius: [4, 4, 0, 0] }, barMaxWidth: 14 },
    ],
  }
}

function LocationsTable({ stats, loading, units }: { stats: ChargeStats | undefined; loading: boolean; units: Units }) {
  const rows = stats?.by_location ?? []
  const max = Math.max(1, ...rows.map((r) => r.energy_added_kwh))
  return (
    <Card data-reveal>
      <CardHeader title="Top locations" icon={<MapPin />} />
      <CardBody className="pt-1">
        {loading ? (
          <Skeleton className="h-[240px]" />
        ) : !rows.length ? (
          <EmptyState title="No sessions in this range" />
        ) : (
          <div className="-mx-1 max-h-[300px] overflow-y-auto">
            <table className="w-full text-sm">
              <thead className="sticky top-0 bg-elev text-left text-[11px] uppercase tracking-wide text-subtle">
                <tr>
                  <th className="px-1 py-2 font-medium">Location</th>
                  <th className="px-1 py-2 text-right font-medium">kWh</th>
                  <th className="px-1 py-2 text-right font-medium">Cost</th>
                  <th className="px-1 py-2 text-right font-medium">/kWh</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-line">
                {rows.map((r) => (
                  <tr key={`${r.geofence_id}-${r.name}`}>
                    <td className="max-w-0 px-1 py-2">
                      <div className="truncate font-medium">{r.name}</div>
                      <div className="mt-1 h-1 rounded-full bg-sunken">
                        <div className="h-1 rounded-full bg-accent" style={{ width: `${(r.energy_added_kwh / max) * 100}%` }} />
                      </div>
                      <div className="mt-0.5 text-[11px] text-subtle">{r.sessions} sessions</div>
                    </td>
                    <td className="px-1 py-2 text-right tabular">{num(r.energy_added_kwh)}</td>
                    <td className="px-1 py-2 text-right tabular">{money(r.cost, units.currency, { digits: 0 })}</td>
                    <td className="px-1 py-2 text-right tabular text-muted">{r.cost_per_kwh != null ? money(r.cost_per_kwh, units.currency, { digits: 2 }) : '—'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </CardBody>
    </Card>
  )
}

type KindFilter = 'all' | 'ac' | 'dc'

function SessionList({ carId, range, units }: { carId: number | undefined; range: { from?: string; to?: string }; units: Units }) {
  const [kind, setKind] = useState<KindFilter>('all')
  const [fence, setFence] = useState<string>('all')
  const geofences = useGeofences()
  const q = useChargesInfinite(carId, { ...range, kind: kind === 'all' ? null : kind, geofence_id: fence === 'all' ? null : Number(fence) })
  const items = q.data?.pages.flatMap((p) => p.items) ?? []
  return (
    <Card data-reveal>
      <CardHeader
        title="Sessions"
        icon={<PlugZap />}
        action={
          <div className="flex flex-wrap items-center justify-end gap-2">
            <AnimatedTabs
              size="sm"
              ariaLabel="Charger type"
              value={kind}
              onChange={setKind}
              options={[
                { value: 'all', label: 'All' },
                { value: 'ac', label: 'AC' },
                { value: 'dc', label: 'DC' },
              ]}
            />
            <Select
              ariaLabel="Location"
              className="h-8 w-40 text-xs"
              value={fence}
              onValueChange={setFence}
              options={[{ value: 'all', label: 'All locations' }, ...(geofences.data ?? []).map((g) => ({ value: String(g.id), label: g.name }))]}
            />
          </div>
        }
      />
      <CardBody className="px-2 sm:px-3">
        {q.isLoading ? (
          <div className="space-y-2 p-2">
            {Array.from({ length: 6 }).map((_, i) => (
              <Skeleton key={i} className="h-16" />
            ))}
          </div>
        ) : q.isError ? (
          <ErrorState error={q.error} onRetry={() => q.refetch()} />
        ) : !items.length ? (
          <EmptyState icon={<PlugZap />} title="No charging sessions" hint="Try a wider date range or different filters." />
        ) : (
          <>
            <ul className="divide-y divide-line">
              {items.map((c) => (
                <SessionRow key={c.id} c={c} units={units} />
              ))}
            </ul>
            <InfiniteSentinel hasMore={!!q.hasNextPage} loading={q.isFetchingNextPage} onMore={() => void q.fetchNextPage()} />
          </>
        )}
      </CardBody>
    </Card>
  )
}

function SessionRow({ c, units }: { c: ChargeSummary; units: Units }) {
  const date = new Date(c.start_date)
  const free = c.cost === 0
  return (
    <li>
      <Link to="/charging/$id" params={{ id: String(c.id) }} className="flex items-center gap-3 rounded-lg px-3 py-3 transition-colors duration-[250ms] hover:bg-inset">
        <div className="w-11 shrink-0 text-center leading-tight">
          <div className="text-[10px] uppercase text-subtle">{date.toLocaleDateString(undefined, { month: 'short' })}</div>
          <div className="text-lg font-semibold tabular">{date.getDate()}</div>
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="truncate text-sm font-medium">{placeName(c.place)}</span>
            {c.kind ? <Badge tone="neutral">{c.kind.toUpperCase()}</Badge> : null}
          </div>
          <div className="mt-0.5 flex flex-wrap gap-x-3 text-xs text-subtle tabular">
            <span>
              {fmt.pct(c.start_battery_level)} → {fmt.pct(c.end_battery_level)}
            </span>
            <span>{duration(c.duration_min)}</span>
            <span className="hidden sm:inline">max {fmt.kw(c.power_max_kw)}</span>
          </div>
        </div>
        <div className="shrink-0 text-right tabular">
          <div className="flex items-center justify-end gap-2 text-sm font-semibold">
            <RecommendedChip c={c} />
            {recommendedChip(c) ? null : free ? <span className="text-ok">Free</span> : money(c.cost, units.currency)}
          </div>
          <div className="text-xs text-subtle">
            {fmt.kwh(c.energy_added_kwh)}
            <span className="hidden sm:inline"> · {c.cost_per_kwh != null ? moneyPerKwh(c.cost_per_kwh, units.currency) : ''}</span>
          </div>
        </div>
      </Link>
    </li>
  )
}
