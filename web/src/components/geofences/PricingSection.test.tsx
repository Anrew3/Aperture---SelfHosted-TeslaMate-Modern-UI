import { describe, expect, it, vi } from 'vitest'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import type { ChargeDetail, RateSchedule } from '@/api/types'
import { buildPreset } from '@/lib/tariff'
import { CostBreakdownCard } from '@/components/charging/CostBreakdown'
import { PricingSection, ScheduleEditor, WeekTimeline } from './PricingSection'

const TZ = 'America/Los_Angeles'
const weekends = buildPreset('free_weekends', { timezone: TZ, price: 0.31 })
const flat = { billing_type: 'per_kwh' as const, cost_per_unit: 0.31, session_fee: null }

const editor = (s: RateSchedule) => renderToStaticMarkup(createElement(ScheduleEditor, { schedule: s, onChange: vi.fn(), currency: 'USD', fallbackPrice: 0.31 }))
const section = (mode: 'flat' | 'schedule' | 'free') =>
  renderToStaticMarkup(createElement(PricingSection, { mode, onModeChange: vi.fn(), schedule: weekends, onScheduleChange: vi.fn(), flat, onFlatChange: vi.fn(), currency: 'USD' }))

describe('PricingSection', () => {
  it('offers Flat / Schedule / Always free', () => {
    const html = section('flat')
    for (const l of ['Flat', 'Schedule', 'Always free']) expect(html).toContain(`>${l}<`)
    expect(html).toContain('id="gf-cost"')
    expect(section('free')).toContain('Charging here is always free.')
    expect(section('free')).not.toContain('id="gf-cost"')
  })

  it('schedule mode shows presets, the weekly timeline and the live summary', () => {
    const html = section('schedule')
    for (const p of ['Free weekends', 'Free nights', 'Always free', 'Off-peak discount', 'Per-minute']) expect(html).toContain(p)
    expect(html).toContain('Free 48 h, $0.31/kWh otherwise')
  })
})

describe('ScheduleEditor', () => {
  it('highlights the matching preset', () => {
    const html = editor(weekends)
    expect(html).toMatch(/aria-pressed="true"[^>]*>Free weekends</)
    expect(html).toMatch(/aria-pressed="false"[^>]*>Free nights</)
  })

  it('lists rules with their weekly range and rate', () => {
    const html = editor(buildPreset('off_peak', { timezone: TZ, price: 0.3, offPeakPrice: 0.12 }))
    expect(html.match(/Off-peak/g)?.length).toBeGreaterThanOrEqual(7)
    expect(html).toContain('Sun 23:00 → Mon 07:00')
    expect(html).toContain('$0.12/kWh 56 h, $0.30/kWh otherwise'.replace(/^./, (c) => c.toUpperCase()))
  })

  it('reports invalid schedules', () => {
    const bad: RateSchedule = { ...weekends, rules: [{ ...weekends.rules[0], name: ' ' }] }
    expect(editor(bad)).toContain('Rule 1: name must be 1–60 characters')
  })
})

describe('WeekTimeline', () => {
  it('draws 7 day rows and splits a Fri → Sun rule into three blocks with edge handles', () => {
    const html = renderToStaticMarkup(createElement(WeekTimeline, { schedule: weekends, selected: null, onSelect: vi.fn(), onRuleChange: vi.fn(), onCreate: vi.fn() }))
    for (const d of ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun']) expect(html).toContain(`data-testid="track-${d}"`)
    expect(html.match(/aria-label="Free weekend, Fri 21:00 → Sun 21:00"/g)).toHaveLength(3)
    expect(html).toContain('aria-label="Move start of Free weekend"')
    expect(html).toContain('aria-label="Move end of Free weekend"')
    // Friday block starts at 21:00 = 87.5 % of the row
    expect(html).toContain('left:87.5%')
  })
})

describe('CostBreakdownCard', () => {
  it('shows each rate segment and the total', () => {
    const c = {
      id: 6, cost: 6.82, cost_breakdown: {
        total: 6.82, session_fee: null, free_supercharging: false, energy_kwh: 33,
        segments: [
          { start: '2026-11-23T04:00:00Z', end: '2026-11-23T05:00:00Z', rate: { type: 'free' }, rule: 'Free weekend', energy_kwh: 11, minutes: 60, cost: 0 },
          { start: '2026-11-23T05:00:00Z', end: '2026-11-23T07:00:00Z', rate: { type: 'per_kwh', price: 0.31 }, rule: null, energy_kwh: 22, minutes: 120, cost: 6.82 },
        ],
      },
    } as unknown as ChargeDetail
    const html = renderToStaticMarkup(createElement(CostBreakdownCard, { c, currency: 'USD' }))
    expect(html).toContain('Free weekend')
    expect(html).toContain('Standard rate')
    expect(html).toContain('$6.82')
    expect(html).toContain('33.0 kWh billed')
    expect(html).not.toContain('is different')
    expect(renderToStaticMarkup(createElement(CostBreakdownCard, { c: { ...c, cost_breakdown: null }, currency: 'USD' }))).toBe('')
  })
})
