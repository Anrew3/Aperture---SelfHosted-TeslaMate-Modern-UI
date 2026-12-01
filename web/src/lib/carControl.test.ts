import { describe, expect, it } from 'vitest'
import type { CommandResult } from '@/api/types'
import {
  confirmCopy, departureCommandParams, departureNeedsSync, flow, hhmm, logParams, minutesAfterMidnight, needsSecondConfirm, resultMessage, secondCopy,
  type Flow,
} from './carControl'

const idle: Flow = { step: 'idle' }
const result: CommandResult = { id: 1, car_id: 1, command: 'charge_start', ok: true, reason: null, at: '2026-11-30T10:00:00Z' }

describe('confirmation flow', () => {
  it('needs exactly one confirm for ordinary commands', () => {
    let s = flow(idle, { type: 'request', pending: { command: 'charge_start' } })
    expect(s.step).toBe('confirm')
    s = flow(s, { type: 'confirm' })
    expect(s.step).toBe('sending')
    s = flow(s, { type: 'success', result })
    expect(s.step).toBe('done')
  })

  it('needs two confirms for unlock and opening the charge port', () => {
    for (const command of ['door_unlock', 'charge_port_door_open'] as const) {
      expect(needsSecondConfirm(command)).toBe(true)
      let s = flow(idle, { type: 'request', pending: { command } })
      s = flow(s, { type: 'confirm' })
      expect(s.step).toBe('confirm2')
      s = flow(s, { type: 'confirm' })
      expect(s.step).toBe('sending')
    }
    expect(needsSecondConfirm('door_lock')).toBe(false)
    expect(needsSecondConfirm('charge_port_door_close')).toBe(false)
  })

  it('cancel at either step sends nothing', () => {
    const a = flow(flow(idle, { type: 'request', pending: { command: 'door_unlock' } }), { type: 'cancel' })
    expect(a.step).toBe('idle')
    const b = flow(flow(flow(idle, { type: 'request', pending: { command: 'door_unlock' } }), { type: 'confirm' }), { type: 'cancel' })
    expect(b.step).toBe('idle')
  })

  it('ignores stray events and cannot be interrupted while sending', () => {
    expect(flow(idle, { type: 'confirm' })).toEqual(idle)
    expect(flow(idle, { type: 'success', result })).toEqual(idle)
    const sending = flow(flow(idle, { type: 'request', pending: { command: 'honk_horn' } }), { type: 'confirm' })
    expect(flow(sending, { type: 'cancel' })).toBe(sending)
    expect(flow(sending, { type: 'request', pending: { command: 'door_unlock' } })).toBe(sending)
    expect(flow(sending, { type: 'failure', message: 'x' })).toMatchObject({ step: 'error', message: 'x' })
  })
})

describe('copy', () => {
  it('describes params and warns for risky commands', () => {
    expect(confirmCopy({ command: 'set_charge_limit', params: { percent: 90 } }).title).toBe('Set charge limit to 90%?')
    expect(confirmCopy({ command: 'door_unlock' }, 'Demo')).toMatchObject({ title: 'Unlock Demo?', destructive: true })
    expect(secondCopy('door_unlock').confirmLabel).toBe('Unlock now')
    expect(secondCopy('charge_port_door_open').confirmLabel).toBe('Open now')
    expect(resultMessage({ ...result, ok: false, reason: 'vehicle_unavailable' })).toContain('vehicle unavailable')
  })
})

describe('departure', () => {
  const plan = { enabled: true, time: '07:30', precondition: true, charge_ready: false }
  it('builds set_scheduled_departure params', () => {
    expect(minutesAfterMidnight('07:30')).toBe(450)
    expect(hhmm(450)).toBe('07:30')
    expect(departureCommandParams(plan)).toEqual({ enable: true, departure_time: 450, preconditioning_enabled: true, off_peak_charging_enabled: false })
    expect(departureCommandParams({ ...plan, precondition: false }).enable).toBe(false)
    expect(departureCommandParams({ ...plan, enabled: false }).enable).toBe(false)
  })
  it('only offers to sync when something the car cares about changed', () => {
    const off = { enabled: true, time: '07:30', precondition: false, charge_ready: false }
    expect(departureNeedsSync(undefined, off)).toBe(false)
    expect(departureNeedsSync(off, { ...off, time: '08:00' })).toBe(false)
    expect(departureNeedsSync(off, plan)).toBe(true)
    expect(departureNeedsSync(plan, plan)).toBe(false)
    expect(departureNeedsSync(plan, { ...plan, time: '08:00' })).toBe(true)
    expect(departureNeedsSync(plan, off)).toBe(true) // turning it off must reach the car too
  })
  it('formats log params', () => {
    expect(logParams({ command: 'set_charge_limit', params: { percent: 80 } })).toBe('80%')
    expect(logParams({ command: 'set_scheduled_departure', params: departureCommandParams(plan) })).toBe('07:30 · precondition')
    expect(logParams({ command: 'door_lock', params: {} })).toBe('')
  })
})
