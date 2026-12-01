import type { CarCommandName, CommandLogEntry, CommandParams, CommandResult, DeparturePlan } from '@/api/types'

export const CHARGE_LIMIT_MIN = 50
export const CHARGE_LIMIT_MAX = 100
export const AMPS_MIN = 1
export const AMPS_MAX = 48

/** Commands that need a second, explicit confirmation in the UI. */
export const DOUBLE_CONFIRM: readonly CarCommandName[] = ['door_unlock', 'charge_port_door_open']
export const needsSecondConfirm = (c: CarCommandName) => DOUBLE_CONFIRM.includes(c)

export const LABELS: Record<CarCommandName, string> = {
  wake_up: 'Wake up',
  charge_start: 'Start charging',
  charge_stop: 'Stop charging',
  set_charge_limit: 'Set charge limit',
  set_charging_amps: 'Set charging current',
  charge_port_door_open: 'Open charge port',
  charge_port_door_close: 'Close charge port',
  auto_conditioning_start: 'Turn on climate',
  auto_conditioning_stop: 'Turn off climate',
  set_temps: 'Set temperature',
  door_lock: 'Lock',
  door_unlock: 'Unlock',
  honk_horn: 'Honk horn',
  flash_lights: 'Flash lights',
  set_scheduled_departure: 'Send departure to car',
}

export interface PendingCommand {
  command: CarCommandName
  params?: CommandParams
}

export interface Copy {
  title: string
  body: string
  confirmLabel: string
  destructive?: boolean
}

/** What the confirmation sheet says (step 1). */
export function confirmCopy({ command, params }: PendingCommand, carName = 'your car'): Copy {
  switch (command) {
    case 'set_charge_limit':
      return { title: `Set charge limit to ${params?.percent}%?`, body: `${carName} will charge to ${params?.percent}%.`, confirmLabel: 'Set limit' }
    case 'set_charging_amps':
      return { title: `Charge at ${params?.charging_amps} A?`, body: `Changes the charging current requested by ${carName}.`, confirmLabel: 'Set current' }
    case 'set_temps':
      return { title: `Set climate to ${params?.driver_temp}°C?`, body: `Driver and passenger temperature for ${carName}.`, confirmLabel: 'Set' }
    case 'door_unlock':
      return { title: `Unlock ${carName}?`, body: 'Anyone near the car will be able to open it.', confirmLabel: 'Continue', destructive: true }
    case 'charge_port_door_open':
      return { title: 'Open the charge port?', body: 'The charge port door opens and unlatches the cable.', confirmLabel: 'Continue', destructive: true }
    case 'set_scheduled_departure': {
      const t = typeof params?.departure_time === 'number' ? hhmm(params.departure_time) : '—'
      const parts = [params?.preconditioning_enabled ? 'precondition the cabin' : null, params?.off_peak_charging_enabled ? 'finish charging' : null].filter(Boolean)
      return params?.enable
        ? { title: `Send ${t} departure to the car?`, body: `${carName} will ${parts.join(' and ')} by ${t}.`, confirmLabel: 'Send' }
        : { title: 'Turn off scheduled departure in the car?', body: `${carName} stops preconditioning and scheduled charging for departure.`, confirmLabel: 'Turn off' }
    }
    case 'honk_horn':
      return { title: 'Honk the horn?', body: 'Everyone nearby will hear it.', confirmLabel: 'Honk' }
    case 'flash_lights':
      return { title: 'Flash the lights?', body: `${carName} flashes its headlights once.`, confirmLabel: 'Flash' }
    case 'wake_up':
      return { title: `Wake ${carName}?`, body: 'Waking the car uses a little energy and keeps it awake for a while.', confirmLabel: 'Wake' }
    default:
      return { title: `${LABELS[command]}?`, body: `This sends “${LABELS[command].toLowerCase()}” to ${carName}.`, confirmLabel: LABELS[command] }
  }
}

/** Step 2 for unlock / charge-port-open. */
export function secondCopy(command: CarCommandName, carName = 'your car'): Copy {
  return command === 'door_unlock'
    ? { title: 'Are you sure?', body: `${carName} will be unlocked remotely. Only continue if you can see the car or trust who is with it.`, confirmLabel: 'Unlock now', destructive: true }
    : { title: 'Are you sure?', body: 'Only open the charge port when you are at the car and about to plug in or unplug.', confirmLabel: 'Open now', destructive: true }
}

// ------------------------------------------------------------ confirm flow

export type Flow =
  | { step: 'idle' }
  | { step: 'confirm'; pending: PendingCommand }
  | { step: 'confirm2'; pending: PendingCommand }
  | { step: 'sending'; pending: PendingCommand }
  | { step: 'done'; pending: PendingCommand; result: CommandResult }
  | { step: 'error'; pending: PendingCommand; message: string }

export type FlowEvent =
  | { type: 'request'; pending: PendingCommand }
  | { type: 'confirm' }
  | { type: 'cancel' }
  | { type: 'success'; result: CommandResult }
  | { type: 'failure'; message: string }

/**
 * Confirmation state machine. Nothing is sent until the flow reaches `sending`, which
 * takes one `confirm` (two for {@link DOUBLE_CONFIRM} commands).
 */
export function flow(s: Flow, e: FlowEvent): Flow {
  switch (e.type) {
    case 'request':
      return s.step === 'sending' ? s : { step: 'confirm', pending: e.pending }
    case 'cancel':
      return s.step === 'sending' ? s : { step: 'idle' }
    case 'confirm':
      if (s.step === 'confirm') return needsSecondConfirm(s.pending.command) ? { step: 'confirm2', pending: s.pending } : { step: 'sending', pending: s.pending }
      if (s.step === 'confirm2') return { step: 'sending', pending: s.pending }
      return s
    case 'success':
      return s.step === 'sending' ? { step: 'done', pending: s.pending, result: e.result } : s
    case 'failure':
      return s.step === 'sending' ? { step: 'error', pending: s.pending, message: e.message } : s
  }
}

/** "The car said no" / network error message for the sheet. */
export function resultMessage(r: CommandResult): string {
  if (r.ok) return 'Done. The car accepted the command.'
  return `The car didn’t accept it${r.reason ? `: ${r.reason.replace(/_/g, ' ')}` : ''}.`
}

// --------------------------------------------------------------- departure

export function hhmm(minutes: number): string {
  return `${String(Math.floor(minutes / 60)).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`
}
export function minutesAfterMidnight(time: string): number {
  const [h, m] = time.split(':').map(Number)
  return (h || 0) * 60 + (m || 0)
}

/** `set_scheduled_departure` params for a saved plan. */
export function departureCommandParams(plan: Pick<DeparturePlan, 'enabled' | 'time' | 'precondition' | 'charge_ready'>): CommandParams {
  return {
    enable: plan.enabled && (plan.precondition || plan.charge_ready),
    departure_time: minutesAfterMidnight(plan.time),
    preconditioning_enabled: plan.precondition,
    off_peak_charging_enabled: plan.charge_ready,
  }
}

/** Whether saving a plan should offer to send it to the car. */
export function departureNeedsSync(
  before: Pick<DeparturePlan, 'enabled' | 'time' | 'precondition' | 'charge_ready'> | undefined,
  after: Pick<DeparturePlan, 'enabled' | 'time' | 'precondition' | 'charge_ready'>,
): boolean {
  const active = (p: typeof after) => p.enabled && (p.precondition || p.charge_ready)
  if (!before) return active(after)
  if (active(after)) return JSON.stringify(departureCommandParams(before)) !== JSON.stringify(departureCommandParams(after))
  return active(before)
}

// --------------------------------------------------------------- audit log

export function logParams(e: Pick<CommandLogEntry, 'command' | 'params'>): string {
  const p = e.params ?? {}
  switch (e.command) {
    case 'set_charge_limit':
      return `${p.percent}%`
    case 'set_charging_amps':
      return `${p.charging_amps} A`
    case 'set_temps':
      return `${p.driver_temp}°C`
    case 'set_scheduled_departure':
      return p.enable ? `${hhmm(Number(p.departure_time))}${p.preconditioning_enabled ? ' · precondition' : ''}${p.off_peak_charging_enabled ? ' · charge' : ''}` : 'off'
    default:
      return ''
  }
}

export const LOG_TONE: Record<CommandLogEntry['result'], 'ok' | 'warn' | 'danger' | 'neutral'> = {
  ok: 'ok',
  failed: 'warn',
  error: 'danger',
  pending: 'neutral',
}
