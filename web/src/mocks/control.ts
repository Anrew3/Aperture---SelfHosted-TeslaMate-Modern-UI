import type { CarCommandName, Settings } from '@/api/types'
import { param } from './auth'

/**
 * Mock car-control switch (dev only), remembered for the tab session:
 *   ?mockControl=on           → enabled with every command (default in the mock)
 *   ?mockControl=off          → "disabled by environment" (read-only; no controls anywhere)
 *   ?mockControl=notcompiled  → "not compiled in"
 *   ?mockCommands=a,b         → narrow the allowlist
 */
export const ALL_COMMANDS: CarCommandName[] = [
  'wake_up', 'charge_start', 'charge_stop', 'set_charge_limit', 'set_charging_amps', 'charge_port_door_open',
  'charge_port_door_close', 'auto_conditioning_start', 'auto_conditioning_stop', 'set_temps', 'door_lock',
  'door_unlock', 'honk_horn', 'flash_lights', 'set_scheduled_departure',
]

export function mockCarControl(): Pick<Settings, 'car_control' | 'car_control_reason' | 'car_commands'> {
  const v = param('mockControl', 'aperture.mockControl')
  if (v === 'off') return { car_control: 'disabled', car_control_reason: 'disabled by environment', car_commands: [] }
  if (v === 'notcompiled') return { car_control: 'disabled', car_control_reason: 'not compiled in', car_commands: [] }
  const only = param('mockCommands', 'aperture.mockCommands')
  const commands = only ? ALL_COMMANDS.filter((c) => only.split(',').includes(c)) : ALL_COMMANDS
  return { car_control: 'enabled', car_control_reason: null, car_commands: commands }
}
