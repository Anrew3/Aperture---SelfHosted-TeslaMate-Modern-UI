import { describe, expect, it } from 'vitest'
import { bucketMetricOption, niceRange, summarize } from './options'
import { chartTheme } from './theme'

const t = chartTheme(false)
const starts = ['2026-09-07T00:00:00Z', '2026-09-14T00:00:00Z', '2026-09-21T00:00:00Z', '2026-09-28T00:00:00Z']

type Opt = {
  xAxis: { data: string[]; boundaryGap: boolean }
  yAxis: { min: number; max: number; interval: number; axisLine: { show: boolean } }
  series: { type: string; markLine?: { data: { yAxis: number }[] }; itemStyle?: { borderRadius: unknown }; smoothMonotone?: string; showSymbol?: boolean }[]
  tooltip: { formatter: (ps: { dataIndex: number }[]) => string }
}

describe('summarize', () => {
  it('totals and averages the known values', () => {
    expect(summarize([10, null, 30])).toEqual({ total: 40, avg: 20, count: 2, max: 30, min: 10 })
    expect(summarize([])).toEqual({ total: 0, avg: null, count: 0, max: 0, min: 0 })
  })
})

describe('niceRange', () => {
  it('rounds a non-zero range outward with at most 3 gridlines', () => {
    const r = niceRange(143, 173, 2)
    expect(r.min).toBeLessThanOrEqual(143)
    expect(r.max).toBeGreaterThanOrEqual(173)
    expect((r.max - r.min) / r.interval).toBeLessThanOrEqual(3)
  })
  it('pads a flat series', () => {
    const r = niceRange(50, 50)
    expect(r.max).toBeGreaterThan(r.min)
  })
})

describe('bucketMetricOption', () => {
  it('bars: rounded tops, nice zero-based axis, avg reference line, smart labels', () => {
    const o = bucketMetricOption(t, { starts, values: [100, 40, 448, 60], bucket: 'week', unit: 'km', kind: 'bar', locale: 'en-US' }) as unknown as Opt
    expect(o.series[0].type).toBe('bar')
    expect(o.series[0].itemStyle?.borderRadius).toEqual([6, 6, 0, 0])
    expect(o.yAxis).toMatchObject({ min: 0, max: 500, interval: 250 })
    expect(o.yAxis.axisLine.show).toBe(false)
    expect(o.series[0].markLine?.data[0].yAxis).toBe(162)
    expect(o.xAxis.data).toEqual(['Sep 7', 'Sep 14', 'Sep 21', 'Sep 28'])
  })

  it('tooltip shows the bucket, the value with unit and the delta vs average', () => {
    const o = bucketMetricOption(t, { starts, values: [100, 40, 448, 60], bucket: 'week', unit: 'km', kind: 'bar', locale: 'en-US' }) as unknown as Opt
    const html = o.tooltip.formatter([{ dataIndex: 2 }])
    expect(html).toContain('Week of Sep')
    expect(html).toContain('448')
    expect(html).toContain('km')
    expect(html).toContain('+177% vs avg')
  })

  it('line: monotone smooth series with an explicit avg, dots for sparse data', () => {
    const o = bucketMetricOption(t, { starts: starts.slice(0, 2), values: [150, 170], bucket: 'week', unit: 'Wh/km', kind: 'line', avg: 160 }) as unknown as Opt
    expect(o.series[0].type).toBe('line')
    expect(o.series[0].smoothMonotone).toBe('x')
    expect(o.series[0].showSymbol).toBe(true)
    expect(o.series[0].markLine?.data[0].yAxis).toBe(160)
    expect(o.yAxis.min).toBeLessThanOrEqual(150)
  })

  it('handles an all-null series without throwing', () => {
    const o = bucketMetricOption(t, { starts, values: [null, null, null, null], bucket: 'week', unit: 'km', kind: 'bar' }) as unknown as Opt
    expect(o.series[0].markLine).toBeUndefined()
    expect(o.yAxis.max).toBeGreaterThan(0)
  })
})
