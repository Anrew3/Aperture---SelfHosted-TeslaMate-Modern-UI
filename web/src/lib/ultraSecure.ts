// Ultra Secure Mode (Settings → Privacy & Security): switch states, the on/off flow and which
// features are blocked. Pure; the UI and tests share it. Contract: docs/API.md "Ultra Secure Mode".
import type { SecurityPatch, SecuritySettings } from '@/api/types'

export const ULTRA_DESCRIPTION = "Aperture won't contact the internet and can't send any command to your car. TeslaMate data keeps working."
export const LOCKED_NOTE = 'Locked by APERTURE_ULTRA_SECURE'
export const CLOUDFLARE_NOTE = 'Cloudflare sign-in keys stay reachable if you use Cloudflare Access.'
export const BLOCKED_PILL = 'Blocked by Ultra Secure Mode'

/** Services that need the internet (each one is off while Internet Access is off). */
export const INTERNET_SERVICES: { id: InternetFeature; label: string; host: string }[] = [
  { id: 'dcfc', label: 'DCFC Tracker', host: 'dcfctracker.com' },
  { id: 'ion', label: "Ion's cloud provider", host: 'Anthropic, OpenAI or Gemini' },
  { id: 'nhtsa', label: 'NHTSA', host: 'VIN decode and recalls' },
  { id: 'eia', label: 'EIA', host: 'U.S. fuel prices' },
  { id: 'ecb', label: 'ECB', host: 'exchange rates' },
  { id: 'tesla', label: 'Tesla Connection', host: 'MyTeslaMate, Teslemetry or the Tesla Fleet API' },
]
export type InternetFeature = 'dcfc' | 'ion' | 'nhtsa' | 'eia' | 'ecb' | 'tesla'

export interface SwitchView {
  checked: boolean
  disabled: boolean
}

export interface UltraView {
  ultra: SwitchView
  internet: SwitchView
  controls: SwitchView & { available: boolean }
  locked: boolean
  /** a grey note under the switches, or null */
  note: string | null
}

/**
 * What the three switches show. Ultra Secure on → both sub-switches show off and can't be changed
 * (the effective state). Locked → everything is disabled and the lock note is shown.
 */
export function ultraView(s: SecuritySettings | undefined): UltraView {
  if (!s) {
    const off = { checked: false, disabled: true }
    return { ultra: off, internet: off, controls: { ...off, available: false }, locked: false, note: null }
  }
  const available = s.car_control === 'enabled'
  return {
    ultra: { checked: s.ultra_secure || s.locked, disabled: s.locked },
    internet: { checked: s.effective.internet, disabled: s.locked || s.ultra_secure },
    controls: {
      checked: available && s.effective.vehicle_controls,
      disabled: s.locked || s.ultra_secure || !available,
      available,
    },
    locked: s.locked,
    note: s.locked ? LOCKED_NOTE : null,
  }
}

export type UltraAction = { kind: 'put'; patch: SecurityPatch } | { kind: 'confirm' } | { kind: 'locked' } | { kind: 'none' }

/** Toggling the master switch: on is instant, off opens the confirmation sheet, locked does nothing. */
export function toggleUltra(s: SecuritySettings | undefined, want: boolean): UltraAction {
  if (!s) return { kind: 'none' }
  if (s.locked) return { kind: 'locked' }
  if (want === s.ultra_secure) return { kind: 'none' }
  return want ? { kind: 'put', patch: { ultra_secure: true } } : { kind: 'confirm' }
}

/** The PUT sent when the confirmation sheet is accepted. */
export const CONFIRM_OFF: SecurityPatch = { ultra_secure: false, confirm: true }

/** Shown in the confirmation sheet: what comes back when the mode is turned off. */
export function confirmOffText(s: SecuritySettings): string {
  const parts: string[] = []
  if (s.internet_access) parts.push('Aperture may contact the internet services you turned on again')
  if (s.vehicle_controls && s.car_control === 'enabled') parts.push('commands can be sent to your car again after you confirm each one')
  return parts.length ? `${parts.join(', and ')}.` : 'Internet Access and Vehicle Controls stay off; turn them on separately.'
}

/** Whether the internet / vehicle controls are blocked right now (for the inline pills). */
export function blocked(s: SecuritySettings | undefined): { internet: boolean; controls: boolean; ultra: boolean } {
  if (!s) return { internet: false, controls: false, ultra: false }
  return { internet: !s.effective.internet, controls: s.car_control === 'enabled' && !s.effective.vehicle_controls, ultra: s.ultra_secure || s.locked }
}

/** Label for the pill: Ultra Secure when that is the cause, else the switch that is off. */
export function blockedLabel(s: SecuritySettings | undefined, what: 'internet' | 'controls'): string | null {
  const b = blocked(s)
  if (!b[what]) return null
  if (b.ultra) return BLOCKED_PILL
  return what === 'internet' ? 'Internet Access is off' : 'Vehicle Controls are off'
}
