import { describe, expect, it } from 'vitest'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import type { SmartCharge, SmartChargePlan } from '@/api/types'
import { SmartChargeIndicator, SmartChargingView, SmartTimeline, type SmartChargingViewProps } from './SmartCharging'
import { automationLine, dayTime, positionSpans, showIndicator, windowLabel } from '@/lib/smartCharge'
import { visibleNotifyEvents } from '@/lib/notify'

const TZ = 'America/Los_Angeles'
// Fake data: plugged in Friday 18:00 PST (02:00Z), leave Monday 07:00; free Fri 21:00 – Sun 21:00.
const NOW = Date.parse('2026-11-28T02:00:00Z')
const plan: SmartChargePlan = {
  computed_at: '2026-11-28T02:00:00Z',
  departure: '2026-11-30T15:00:00Z',
  timezone: TZ,
  geofence: { id: 1, name: 'Home' },
  current_soc: 30,
  target_soc: 80,
  capacity_kwh: 75,
  capacity_source: 'estimate',
  power_kw: 7.5,
  power_source: 'last_session',
  energy_needed_kwh: 37.5,
  charge_hours: 5,
  windows: [{ start: '2026-11-28T05:00:00Z', end: '2026-11-28T10:00:00Z', price_per_kwh: 0, kind: 'free', energy_kwh: 37.5, cost: 0, soc_from: 30, soc_to: 80 }],
  rates: [
    { start: '2026-11-28T02:00:00Z', end: '2026-11-28T05:00:00Z', price_per_kwh: 0.3, kind: 'regular' },
    { start: '2026-11-28T05:00:00Z', end: '2026-11-30T05:00:00Z', price_per_kwh: 0, kind: 'free' },
    { start: '2026-11-30T05:00:00Z', end: '2026-11-30T15:00:00Z', price_per_kwh: 0.3, kind: 'regular' },
  ],
  cost: 0,
  session_fee: null,
  charge_now_cost: 7.5,
  savings: 7.5,
  start_at: '2026-11-28T05:00:00Z',
  ready_at: '2026-11-28T10:00:00Z',
  meets_target: true,
  soc_at_departure: 80,
  earliest_ready_at: '2026-11-28T07:00:00Z',
  advice: 'Start charging at 21:00 Friday',
}

function data(over: Partial<SmartCharge> = {}, auto: Partial<SmartCharge['automation']> = {}, settings: Partial<SmartCharge['settings']> = {}): SmartCharge {
  return {
    car_id: 1,
    settings: { car_id: 1, enabled: true, default_power_kw: 7.4, automation: false, paused: false, automation_enabled_by: null, automation_enabled_at: null, ...settings },
    status: 'planned',
    reason: null,
    plan,
    automation: { available: false, active: false, state: 'inactive', message: null, last_command: null, failures: 0, retry_at: null, ...auto },
    ...over,
  }
}

const noop = () => {}
function view(d: SmartCharge, extra: Partial<SmartChargingViewProps> = {}) {
  return renderToStaticMarkup(
    createElement(SmartChargingView, { data: d, currency: 'USD', now: NOW, canStartNow: false, onPatch: noop, onChargeNow: noop, onRequestAutomation: noop, ...extra }),
  )
}

describe('smart charge helpers', () => {
  it('positions spans on the bar', () => {
    const p = positionSpans(plan.rates, NOW, Date.parse(plan.departure))
    expect(p).toHaveLength(3)
    expect(p[0].left).toBe(0)
    expect(p[1].width).toBeCloseTo((48 / 61) * 100, 5)
    expect(p.reduce((a, x) => a + x.width, 0)).toBeCloseTo(100, 6)
    // clipped and empty spans dropped
    expect(positionSpans([{ start: '2026-11-27T00:00:00Z', end: '2026-11-27T01:00:00Z' }], NOW, NOW + 3600_000)).toEqual([])
  })
  it('labels times in the plan time zone', () => {
    expect(dayTime(plan.start_at!, TZ)).toBe('Fri 21:00')
    expect(windowLabel(plan.windows[0].start, plan.windows[0].end, TZ)).toBe('Fri 21:00 – Sat 02:00')
    expect(windowLabel('2026-11-28T05:00:00Z', '2026-11-28T06:30:00Z', TZ)).toBe('Fri 21:00 – 22:30')
  })
  it('indicator only when automation is available and switched on', () => {
    expect(showIndicator(data())).toBe(false)
    expect(showIndicator(data({}, { available: false }, { automation: true }))).toBe(false)
    expect(showIndicator(data({}, { available: true }, { automation: true }))).toBe(true)
    expect(automationLine({ ...data().automation, state: 'waiting' }, plan)).toBe('Starts charging at Fri 21:00')
    expect(automationLine({ ...data().automation, state: 'backoff', message: 'retrying at 21:04 UTC' }, null)).toBe('Retrying · retrying at 21:04 UTC')
  })
  it('hides the smart-charging notification without car control', () => {
    expect(visibleNotifyEvents(false).map((e) => e.key)).not.toContain('smart_charge_failed')
    expect(visibleNotifyEvents(true).map((e) => e.key)).toContain('smart_charge_failed')
  })
})

describe('Smart charging section', () => {
  it('timeline shows free / cheap / regular spans and planned windows', () => {
    const html = renderToStaticMarkup(createElement(SmartTimeline, { plan, now: NOW }))
    expect(html).toContain('data-window="free"')
    expect(html).toContain('bg-ok/15')
    expect(html).toContain('Leave Mon 07:00')
    expect(html).toContain('Charging plan: Fri 21:00 – Sat 02:00 Free')
  })

  it('advisory without car control: no automation switch, an explicit start time', () => {
    const html = view(data())
    expect(html).toContain('Using the schedule from <span class="font-medium text-fg">Home</span>')
    expect(html).toContain('Start charging at 21:00 Friday')
    expect(html).toContain('Advisory')
    expect(html).toContain('Charge now instead')
    expect(html).toContain('$7.50')
    expect(html).not.toContain('data-smart-automation')
    expect(html).not.toContain('Automatically start/stop')
  })

  it('automatic with car control: the switch, and no advice while it runs', () => {
    const off = view(data({}, { available: true }))
    expect(off).toContain('Automatically start/stop charging for this plan')
    expect(off).toContain('Start charging at 21:00 Friday')
    expect(off).not.toContain('Advisory')
    const on = view(data({}, { available: true, active: true, state: 'waiting' }, { automation: true }))
    expect(on).toContain('data-smart-automation')
    expect(on).not.toContain('data-smart-advice')
    expect(on).toMatch(/id="smart-auto"[^>]*aria-checked="true"|aria-checked="true"[^>]*id="smart-auto"/)
  })

  it('explains and hides the plan when not at a scheduled geofence', () => {
    const html = view(data({ status: 'not_at_scheduled_geofence', reason: 'The car is not at a geofence with a rate schedule, so there is nothing to plan.', plan: null }, { available: true }))
    expect(html).toContain('data-smart-status="not_at_scheduled_geofence"')
    expect(html).toContain('nothing to plan')
    expect(html).not.toContain('data-smart-timeline')
    expect(html).not.toContain('data-smart-automation')
  })

  it("warns when it won't make it, with the earliest-ready alternative", () => {
    const short = { ...plan, meets_target: false, ready_at: null, soc_at_departure: 62.4, advice: "Charge now: it won't reach 80% by 07:00 Monday" }
    const html = view(data({ plan: short }))
    expect(html).toContain('data-smart-warning')
    expect(html).toContain('62% of 80% by Mon 07:00')
    expect(html).toContain('ready Fri 23:00 at the earliest')
  })

  it('shows nothing of the plan while smart charging is off', () => {
    const html = view(data({ status: 'off', reason: 'Smart charging is off.', plan: null }, {}, { enabled: false }))
    expect(html).toContain('Smart charging')
    expect(html).not.toContain('data-smart-status')
    expect(html).not.toContain('data-smart-timeline')
  })
})

describe('automation indicator', () => {
  it('is persistent while on, with a Pause control', () => {
    const html = renderToStaticMarkup(createElement(SmartChargeIndicator, { data: data({}, { available: true, active: true, state: 'waiting' }, { automation: true }), onPause: noop }))
    expect(html).toContain('Automatic charging on')
    expect(html).toContain('Pause automation')
    expect(html).toContain('Starts charging at Fri 21:00')
  })
  it('shows Resume when paused and the failure state in danger colours', () => {
    const paused = renderToStaticMarkup(createElement(SmartChargeIndicator, { data: data({}, { available: true, state: 'paused' }, { automation: true, paused: true }), onPause: noop }))
    expect(paused).toContain('Automatic charging paused')
    expect(paused).toContain('Resume')
    const failed = renderToStaticMarkup(
      createElement(SmartChargeIndicator, { data: data({}, { available: true, active: true, state: 'failed', message: 'Gave up after 5 attempts' }, { automation: true }), onPause: noop }),
    )
    expect(failed).toContain('bg-danger/10')
    expect(failed).toContain('Automatic charging stopped')
    expect(failed).toContain('Gave up after 5 attempts')
  })
  it('renders nothing without car control', () => {
    expect(renderToStaticMarkup(createElement(SmartChargeIndicator, { data: data({}, {}, { automation: true }), onPause: noop }))).toBe('')
  })
})
