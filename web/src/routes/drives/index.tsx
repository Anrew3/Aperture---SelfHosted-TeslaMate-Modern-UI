import { createFileRoute, Link } from '@tanstack/react-router'
import { useMemo, useState } from 'react'
import { ArrowRight, Clock, Gauge, Leaf, Route as RouteIcon, Zap } from 'lucide-react'
import { useDriveStats, useDrivesInfinite } from '@/api/queries'
import type { Bucket, DriveStats, DriveSummary } from '@/api/types'
import { useApp } from '@/hooks/app'
import { Reveal } from '@/components/fx/reveal'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { EmptyState, ErrorState } from '@/components/ui/states'
import { StatTile } from '@/components/dashboard/StatTile'
import { PageHeader } from '@/components/common/PageHeader'
import { BucketTabs, PresetTabs, bucketLabel, defaultBucket } from '@/components/common/RangeControls'
import { InfiniteSentinel } from '@/components/common/InfiniteSentinel'
import { ChartCard } from '@/components/charts/ChartCard'
import { EChart, axis, xaxis, baseOption, useChartTheme, type ChartTheme, type EChartOption } from '@/components/charts/EChart'
import { duration, fmt, num, placeName } from '@/lib/format'
import { distance, distanceLabel, efficiency, effLabel, speed, speedLabel, temperature, tempLabel, type Units } from '@/lib/units'
import { presetRange, type RangePreset } from '@/lib/utils'

export const Route = createFileRoute('/drives/')({ component: Drives })

function Drives() {
  const { carId, units } = useApp()
  const [preset, setPreset] = useState<RangePreset>('90d')
  const [bucket, setBucket] = useState<Bucket>('week')
  const range = useMemo(() => presetRange(preset), [preset])
  const stats = useDriveStats(carId, { ...range, bucket })
  const t = useChartTheme()

  return (
    <Reveal className="space-y-12" deps={[carId]}>
      <PageHeader
        title="Drives"
        subtitle="Distance, energy and efficiency"
        actions={
          <>
            <PresetTabs
              value={preset}
              onChange={(p) => {
                setPreset(p)
                setBucket(defaultBucket(p))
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
            <StatTile label="Distance" icon={<RouteIcon />} loading={stats.isLoading} value={stats.data ? distance(stats.data.totals.distance_km, units.length) : null} format={(v) => num(v)} unit={distanceLabel(units.length)} sub={stats.data ? `${stats.data.totals.drives} drives` : undefined} />
            <StatTile label="Energy used" icon={<Zap />} loading={stats.isLoading} value={stats.data?.totals.energy_kwh} format={(v) => num(v)} unit="kWh" glow="var(--dc)" />
            <StatTile label="Efficiency" icon={<Leaf />} loading={stats.isLoading} value={stats.data?.totals.efficiency_wh_km != null ? efficiency(stats.data.totals.efficiency_wh_km, units.length) : null} format={(v) => num(v)} unit={effLabel(units.length)} glow="var(--charge)" />
            <StatTile label="Time driving" icon={<Clock />} loading={stats.isLoading} value={stats.data?.totals.duration_min} format={(v) => duration(v)} sub={stats.data?.totals.avg_speed_kmh != null ? `avg ${fmt.speed(stats.data.totals.avg_speed_kmh, units)}` : undefined} glow="var(--accent-2)" />
          </section>
          <section className="grid gap-5 lg:grid-cols-2">
            <ChartCard title="Distance & energy" loading={stats.isLoading} empty={!stats.data?.buckets.length}>
              {stats.data ? <EChart option={distanceEnergyOption(stats.data, bucket, units, t)} height={260} /> : null}
            </ChartCard>
            <ChartCard title="Efficiency over time" loading={stats.isLoading} empty={!stats.data?.buckets.length}>
              {stats.data ? <EChart option={effTimeOption(stats.data, bucket, units, t)} height={260} /> : null}
            </ChartCard>
            <ChartCard title="Efficiency vs temperature" subtitle="Bubble size = distance" loading={stats.isLoading} empty={!stats.data?.efficiency_by_temp.length}>
              {stats.data ? <EChart option={effTempOption(stats.data, units, t)} height={240} /> : null}
            </ChartCard>
            <ChartCard title="Efficiency vs speed" subtitle="By average drive speed" loading={stats.isLoading} empty={!stats.data?.efficiency_by_speed.length}>
              {stats.data ? <EChart option={effSpeedOption(stats.data, units, t)} height={240} /> : null}
            </ChartCard>
          </section>
        </>
      )}
      <DriveList carId={carId} range={range} units={units} />
    </Reveal>
  )
}

function distanceEnergyOption(s: DriveStats, b: Bucket, u: Units, t: ChartTheme): EChartOption {
  const base = baseOption(t)
  return {
    ...base,
    xAxis: { type: 'category', data: s.buckets.map((x) => bucketLabel(x.start, b)), ...xaxis(t, { splitLine: { show: false } }) },
    yAxis: [
      { type: 'value', name: distanceLabel(u.length), nameTextStyle: { color: t.subtle, fontSize: 10 }, ...axis(t) },
      { type: 'value', name: 'kWh', nameTextStyle: { color: t.subtle, fontSize: 10 }, ...axis(t, { splitLine: { show: false } }) },
    ],
    series: [
      { name: 'Distance', type: 'bar', data: s.buckets.map((x) => +distance(x.distance_km, u.length).toFixed(1)), itemStyle: { color: t.accent, borderRadius: [4, 4, 0, 0] }, barMaxWidth: 18, animationDelay: (i: number) => i * 8 },
      { name: 'Energy', type: 'line', yAxisIndex: 1, smooth: 0.2, symbol: 'none', data: s.buckets.map((x) => +x.energy_kwh.toFixed(1)), lineStyle: { color: t.dc, width: 2, cap: 'round', join: 'round' }, itemStyle: { color: t.dc } },
    ],
  }
}

function effTimeOption(s: DriveStats, b: Bucket, u: Units, t: ChartTheme): EChartOption {
  const vals = s.buckets.map((x) => (x.efficiency_wh_km != null ? Math.round(efficiency(x.efficiency_wh_km, u.length)) : null))
  return {
    ...baseOption(t),
    legend: { show: false },
    xAxis: { type: 'category', data: s.buckets.map((x) => bucketLabel(x.start, b)), boundaryGap: false, ...xaxis(t, { splitLine: { show: false } }) },
    yAxis: { type: 'value', scale: true, name: effLabel(u.length), nameTextStyle: { color: t.subtle, fontSize: 10 }, ...axis(t) },
    series: [
      {
        name: 'Efficiency',
        type: 'line',
        smooth: 0.2,
        connectNulls: true,
        symbol: 'circle',
        symbolSize: 4,
        data: vals,
        lineStyle: { color: t.accent, width: 2, cap: 'round', join: 'round' },
        itemStyle: { color: t.accent },
        markLine: s.totals.efficiency_wh_km != null ? { silent: true, symbol: 'none', lineStyle: { color: t.subtle, type: 'dashed', width: 1 }, label: { color: t.subtle, formatter: 'avg', fontSize: 11, position: 'insideEndTop' }, data: [{ yAxis: Math.round(efficiency(s.totals.efficiency_wh_km, u.length)) }] } : undefined,
      },
    ],
  }
}

function effTempOption(s: DriveStats, u: Units, t: ChartTheme): EChartOption {
  const maxD = Math.max(1, ...s.efficiency_by_temp.map((x) => x.distance_km))
  return {
    ...baseOption(t),
    legend: { show: false },
    tooltip: { ...(baseOption(t).tooltip as object), trigger: 'item', formatter: (p: { value: number[] }) => `${num(p.value[0])}${tempLabel(u.temp)}: <b>${num(p.value[1])} ${effLabel(u.length)}</b><br/>${num(p.value[2])} ${distanceLabel(u.length)}` },
    xAxis: { type: 'value', scale: true, name: tempLabel(u.temp), nameTextStyle: { color: t.subtle, fontSize: 10 }, ...xaxis(t, { splitLine: { show: false } }) },
    yAxis: { type: 'value', scale: true, name: effLabel(u.length), nameTextStyle: { color: t.subtle, fontSize: 10 }, ...axis(t) },
    series: [
      {
        type: 'scatter',
        data: s.efficiency_by_temp.map((x) => [+temperature(x.temp_c + 2.5, u.temp).toFixed(1), Math.round(efficiency(x.efficiency_wh_km, u.length)), Math.round(distance(x.distance_km, u.length))]),
        symbolSize: (v: number[]) => 8 + 26 * Math.sqrt(distance(v[2], 'km') / distance(maxD, u.length)),
        itemStyle: { color: t.accent, opacity: 0.55, borderColor: t.accent, borderWidth: 1 },
      },
    ],
  }
}

function effSpeedOption(s: DriveStats, u: Units, t: ChartTheme): EChartOption {
  return {
    ...baseOption(t),
    legend: { show: false },
    xAxis: { type: 'category', data: s.efficiency_by_speed.map((x) => `${num(speed(x.speed_kmh, u.length))}`), name: speedLabel(u.length), nameTextStyle: { color: t.subtle, fontSize: 10 }, ...xaxis(t, { splitLine: { show: false } }) },
    yAxis: { type: 'value', name: effLabel(u.length), nameTextStyle: { color: t.subtle, fontSize: 10 }, ...axis(t) },
    series: [
      {
        name: 'Efficiency',
        type: 'bar',
        data: s.efficiency_by_speed.map((x) => Math.round(efficiency(x.efficiency_wh_km, u.length))),
        itemStyle: { color: t.accent, borderRadius: [4, 4, 0, 0] },
        barMaxWidth: 26,
        animationDelay: (i: number) => i * 15,
      },
    ],
  }
}

function DriveList({ carId, range, units }: { carId: number | undefined; range: { from?: string; to?: string }; units: Units }) {
  const q = useDrivesInfinite(carId, range)
  const items = q.data?.pages.flatMap((p) => p.items) ?? []
  return (
    <Card data-reveal>
      <CardHeader title="All drives" icon={<RouteIcon />} />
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
          <EmptyState icon={<RouteIcon />} title="No drives in this range" />
        ) : (
          <>
            <ul className="divide-y divide-line">
              {items.map((d) => (
                <DriveRow key={d.id} d={d} units={units} />
              ))}
            </ul>
            <InfiniteSentinel hasMore={!!q.hasNextPage} loading={q.isFetchingNextPage} onMore={() => void q.fetchNextPage()} />
          </>
        )}
      </CardBody>
    </Card>
  )
}

function DriveRow({ d, units }: { d: DriveSummary; units: Units }) {
  const date = new Date(d.start_date)
  return (
    <li>
      <Link to="/drives/$id" params={{ id: String(d.id) }} className="flex items-center gap-3 rounded-lg px-3 py-3 transition-colors duration-[250ms] hover:bg-inset">
        <div className="w-11 shrink-0 text-center leading-tight">
          <div className="text-[10px] uppercase text-subtle">{date.toLocaleDateString(undefined, { month: 'short' })}</div>
          <div className="text-lg font-semibold tabular">{date.getDate()}</div>
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 items-center gap-1.5 text-sm font-medium">
            <span className="truncate">{placeName(d.start)}</span>
            <ArrowRight className="size-3.5 shrink-0 text-subtle" />
            <span className="truncate">{placeName(d.end)}</span>
          </div>
          <div className="mt-0.5 flex flex-wrap gap-x-3 text-xs text-subtle tabular">
            <span>{date.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })}</span>
            <span>{duration(d.duration_min)}</span>
            <span className="hidden sm:inline">
              <Gauge className="mr-0.5 inline size-3" />
              {fmt.speed(d.speed_max, units)}
            </span>
            <span className="hidden sm:inline">{fmt.temp(d.outside_temp_avg, units, 0)}</span>
          </div>
        </div>
        <div className="shrink-0 text-right tabular">
          <div className="text-sm font-semibold">{fmt.dist(d.distance_km, units, 1)}</div>
          <div className="text-xs text-subtle">{fmt.eff(d.efficiency_wh_km, units)}</div>
        </div>
      </Link>
    </li>
  )
}
