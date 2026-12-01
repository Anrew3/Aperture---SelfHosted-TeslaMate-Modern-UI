import { useEffect, useMemo, useRef } from 'react'
import * as echarts from 'echarts/core'
import { BarChart, LineChart, ScatterChart } from 'echarts/charts'
import {
  AxisPointerComponent, DataZoomInsideComponent, GridComponent, LegendComponent, MarkAreaComponent, MarkLineComponent, TooltipComponent,
} from 'echarts/components'
import { CanvasRenderer } from 'echarts/renderers'
import { LegacyGridContainLabel } from 'echarts/features'
import type { EChartsCoreOption } from 'echarts/core'
import { useApp } from '@/hooks/app'
import { useReducedMotion } from '@/hooks/useMotion'
import { cn } from '@/lib/utils'

echarts.use([
  BarChart, LineChart, ScatterChart, GridComponent, TooltipComponent, LegendComponent, AxisPointerComponent,
  DataZoomInsideComponent, MarkLineComponent, MarkAreaComponent, CanvasRenderer, LegacyGridContainLabel,
])

export type EChartOption = EChartsCoreOption

export interface ChartTheme {
  fg: string
  muted: string
  subtle: string
  grid: string
  tooltipBg: string
  tooltipBorder: string
  accent: string
  accent2: string
  charge: string
  dc: string
  regen: string
  warn: string
  danger: string
  series: string[]
}

export function useChartTheme(): ChartTheme {
  const { resolvedTheme } = useApp()
  return useMemo(() => {
    const dark = resolvedTheme === 'dark'
    // Blue is the primary series; neutral greys for secondary series. Status colours only for status.
    const accent = dark ? '#2997ff' : '#0071e3'
    const grey = dark ? '#86868b' : '#86868b'
    return {
      fg: dark ? '#f5f5f7' : '#1d1d1f',
      muted: dark ? '#86868b' : '#6e6e73',
      subtle: dark ? '#6e6e73' : '#86868b',
      grid: dark ? '#2c2c2e' : '#d2d2d7',
      tooltipBg: dark ? '#1c1c1e' : '#ffffff',
      tooltipBorder: 'transparent',
      accent,
      accent2: grey,
      charge: accent,
      dc: grey,
      regen: dark ? '#7db4ff' : '#93c0ff',
      warn: dark ? '#f59e0b' : '#d97706',
      danger: dark ? '#ef4444' : '#dc2626',
      series: [accent, grey, dark ? '#3a3a3c' : '#d2d2d7'],
    }
  }, [resolvedTheme])
}

/** Shared base option pieces (axes, tooltip) styled for the current theme. */
export function baseOption(t: ChartTheme): EChartOption {
  return {
    backgroundColor: 'transparent',
    textStyle: { fontFamily: '-apple-system, BlinkMacSystemFont, "SF Pro Text", "Inter Variable", system-ui, sans-serif', color: t.muted },
    grid: { left: 8, right: 12, top: 24, bottom: 28, containLabel: true },
    tooltip: {
      trigger: 'axis',
      backgroundColor: t.tooltipBg,
      borderColor: t.tooltipBorder,
      borderWidth: 0,
      padding: [8, 12],
      textStyle: { color: t.fg, fontSize: 13 },
      extraCssText: 'border-radius:12px;box-shadow:0 4px 12px rgba(0,0,0,.08);',
      axisPointer: { type: 'line', lineStyle: { color: t.subtle, width: 1 } },
    },
    legend: { bottom: 0, left: 'center', icon: 'circle', itemWidth: 8, itemHeight: 8, itemGap: 16, textStyle: { color: t.muted, fontSize: 12 } },
  }
}
/** Minimal axis: no gridlines, 12px grey labels. */
export function axis(t: ChartTheme, extra: Record<string, unknown> = {}) {
  return {
    axisLine: { show: false },
    axisTick: { show: false },
    axisLabel: { color: t.muted, fontSize: 12 },
    splitLine: { show: false },
    ...extra,
  }
}
/** X axis with only a baseline. */
export function xaxis(t: ChartTheme, extra: Record<string, unknown> = {}) {
  return axis(t, { axisLine: { show: true, lineStyle: { color: t.grid, width: 1 } }, ...extra })
}

/**
 * Thin React wrapper over tree-shaken ECharts. Re-applies the option on change
 * (notMerge), resizes with its container, connects to `group` for synced hover.
 */
export function EChart({
  option,
  className,
  group,
  onEvents,
  height = 240,
}: {
  option: EChartOption
  className?: string
  group?: string
  onEvents?: Record<string, (p: unknown) => void>
  height?: number | string
}) {
  const el = useRef<HTMLDivElement>(null)
  const chart = useRef<echarts.ECharts | null>(null)
  const reduced = useReducedMotion()

  useEffect(() => {
    if (!el.current) return
    const c = echarts.init(el.current, undefined, { renderer: 'canvas' })
    chart.current = c
    const ro = new ResizeObserver(() => c.resize())
    ro.observe(el.current)
    return () => {
      ro.disconnect()
      c.dispose()
      chart.current = null
    }
  }, [])

  useEffect(() => {
    const c = chart.current
    if (!c) return
    c.setOption({ animation: !reduced, animationDuration: 500, animationDurationUpdate: 300, animationEasing: 'cubicOut', ...option }, { notMerge: true })
  }, [option, reduced])

  useEffect(() => {
    const c = chart.current
    if (!c || !group) return
    c.group = group
    echarts.connect(group)
  }, [group])

  useEffect(() => {
    const c = chart.current
    if (!c || !onEvents) return
    for (const [k, fn] of Object.entries(onEvents)) c.on(k, fn)
    return () => {
      for (const [k, fn] of Object.entries(onEvents)) c.off(k, fn)
    }
  }, [onEvents])

  return <div ref={el} className={cn('w-full', className)} style={{ height }} />
}
