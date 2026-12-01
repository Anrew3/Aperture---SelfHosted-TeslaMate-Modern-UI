/** Pure option builders for the per-bucket activity charts (Drives distance / energy / efficiency, charging cost). */
import type { Bucket } from '@/api/types'
import { num } from '@/lib/format'
import {
  avgMarkLine, axis, barSeries, baseOption, bucketAxisLabels, bucketTitle, compactNumber, deltaVsAvg, lineSeries, niceScale, tooltipBase, tooltipCard, xaxis,
  type ChartTheme,
} from './theme'

export interface BucketMetric {
  /** bucket start ISO timestamps (UTC) */
  starts: string[]
  values: (number | null)[]
  bucket: Bucket
  unit: string
  kind: 'bar' | 'line'
  /** decimals in the tooltip */
  digits?: number
  /** reference line value; defaults to the mean of the non-null values */
  avg?: number | null
  /** custom value formatter for tooltip + axis (e.g. money) */
  format?: (v: number) => string
  locale?: string
}

export function summarize(values: (number | null)[]): { total: number; avg: number | null; count: number; max: number; min: number } {
  const xs = values.filter((v): v is number => v != null && Number.isFinite(v))
  const total = xs.reduce((a, b) => a + b, 0)
  return { total, avg: xs.length ? total / xs.length : null, count: xs.length, max: xs.length ? Math.max(...xs) : 0, min: xs.length ? Math.min(...xs) : 0 }
}

/** Nice [min, max] around the data for non-zero-based line charts (2 intervals). */
export function niceRange(min: number, max: number, ticks = 2): { min: number; max: number; interval: number } {
  if (!Number.isFinite(min) || !Number.isFinite(max)) return { min: 0, max: 1, interval: 0.5 }
  if (max - min < 1e-9) {
    const pad = Math.max(1, Math.abs(max) * 0.1)
    min -= pad
    max += pad
  }
  const span = niceScale(max - min, ticks).interval
  const lo = Math.floor(min / span) * span
  const hi = Math.ceil(max / span) * span
  // a range that grew to more intervals: widen the step so there are at most ticks+1 lines
  const n = Math.round((hi - lo) / span)
  if (n > ticks + 1) {
    const step = niceScale(hi - lo, ticks).interval
    const l2 = Math.floor(min / step) * step
    return { min: l2, max: Math.ceil(max / step) * step, interval: step }
  }
  return { min: lo, max: hi, interval: span }
}

export function bucketMetricOption(t: ChartTheme, m: BucketMetric): Record<string, unknown> {
  const s = summarize(m.values)
  const avg = m.avg !== undefined ? m.avg : s.avg
  const fmt = m.format ?? ((v: number) => num(v, m.digits ?? 0))
  const scale = m.kind === 'bar' ? niceScale(Math.max(s.max, avg ?? 0), 2) : niceRange(Math.min(s.min, avg ?? s.min), Math.max(s.max, avg ?? s.max), 2)
  const sparse = s.count <= 2
  const base = baseOption(t)
  const tb = tooltipBase(t)
  return {
    ...base,
    legend: { show: false },
    grid: { left: 4, right: m.kind === 'line' && !sparse ? 20 : 8, top: 22, bottom: 4, containLabel: true },
    tooltip: {
      ...tb,
      axisPointer: m.kind === 'bar' ? { ...tb.axisPointer, type: 'shadow' } : tb.axisPointer,
      formatter: (ps: { dataIndex: number }[]) => {
        const i = ps[0]?.dataIndex ?? 0
        const v = m.values[i]
        return tooltipCard(t, bucketTitle(m.starts[i], m.bucket, m.locale), [{ value: v == null ? '—' : fmt(v), unit: m.format ? undefined : m.unit }], deltaVsAvg(v, avg))
      },
    },
    xAxis: { type: 'category', data: bucketAxisLabels(m.starts, m.bucket, m.locale), boundaryGap: m.kind === 'bar' || sparse, ...xaxis(t) },
    yAxis: {
      type: 'value',
      min: scale.min,
      max: scale.max,
      interval: scale.interval,
      ...axis(t, { axisLabel: { color: t.subtle, fontSize: 12, margin: 10, formatter: (v: number) => compactNumber(v) } }),
    },
    series: [
      m.kind === 'bar'
        ? barSeries(t, { name: m.unit, color: t.accent, data: m.values, extra: { markLine: avgMarkLine(t, avg) } })
        : lineSeries(t, { name: m.unit, color: t.accent, data: m.values, area: true, dots: sparse, extra: { markLine: avgMarkLine(t, avg) } }),
    ],
  }
}
