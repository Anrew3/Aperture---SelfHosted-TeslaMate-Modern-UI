// View-only mode (Settings → Privacy & Security): switch state and the on/off flow. Pure; the UI
// and tests share it. Turning it on is instant; turning it off needs a confirmation; while
// APERTURE_VIEW_ONLY=on it is locked (the backend doesn't even register PUT /security).
import type { SecurityPatch, SecuritySettings } from '@/api/types'

export const VIEW_ONLY_DESCRIPTION = 'Aperture only displays data. Settings, costs, places, Ion, syncs and car commands are all read-only.'
export const VIEW_ONLY_LOCKED_NOTE = 'Locked by APERTURE_VIEW_ONLY'
export const VIEW_ONLY_CONFIRM_TEXT = 'Editing comes back everywhere: settings, costs, places, Ion and (if enabled) car commands.'

export function viewOnlyView(s: SecuritySettings | undefined): { checked: boolean; disabled: boolean; locked: boolean } {
  if (!s) return { checked: false, disabled: true, locked: false }
  return { checked: s.view_only || s.view_only_locked, disabled: s.view_only_locked, locked: s.view_only_locked }
}

export type ViewOnlyAction = { kind: 'put'; patch: SecurityPatch } | { kind: 'confirm' } | { kind: 'locked' } | { kind: 'none' }

export function toggleViewOnly(s: SecuritySettings | undefined, want: boolean): ViewOnlyAction {
  if (!s) return { kind: 'none' }
  if (s.view_only_locked) return { kind: 'locked' }
  if (want === s.view_only) return { kind: 'none' }
  return want ? { kind: 'put', patch: { view_only: true } } : { kind: 'confirm' }
}

/** The only PUT /security body the backend accepts while View-only mode is on. */
export const CONFIRM_VIEW_ONLY_OFF: SecurityPatch = { view_only: false, confirm: true }
