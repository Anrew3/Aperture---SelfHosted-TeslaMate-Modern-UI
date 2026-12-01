import { describe, expect, it } from 'vitest'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import type { EnergyBreakdown } from '@/api/types'
import { BreakdownBar } from './BreakdownBar'
import { insightTabFor } from './tabs'

const data: EnergyBreakdown = {
  car_id: 1, from: null, to: null, charged_kwh: 120, added_kwh: 108, charging_loss_kwh: 12, driving_kwh: 90, idle_kwh: 10,
  idle_awake_kwh: 4, idle_asleep_kwh: 6, other_kwh: 8,
}

describe('BreakdownBar', () => {
  it('renders one segment and legend row per positive bucket', () => {
    const html = renderToStaticMarkup(createElement(BreakdownBar, { data }))
    expect(html.match(/data-segment=/g)).toHaveLength(5)
    expect(html).toContain('Charging losses')
    expect(html).toContain('Idle, awake (sentry, climate)')
    expect(html).toContain('width:75.00%') // 90 / 120
  })
  it('shows an empty message when nothing was recorded', () => {
    const zero = { ...data, charging_loss_kwh: 0, driving_kwh: 0, idle_awake_kwh: 0, idle_asleep_kwh: 0, other_kwh: 0 }
    expect(renderToStaticMarkup(createElement(BreakdownBar, { data: zero }))).toContain('No energy recorded')
  })
})

describe('insightTabFor', () => {
  it('maps paths to sub-tabs', () => {
    expect(insightTabFor('/insights')).toBe('battery')
    expect(insightTabFor('/insights/')).toBe('battery')
    expect(insightTabFor('/insights/trips/12')).toBe('trips')
    expect(insightTabFor('/insights/report')).toBe('report')
  })
})
