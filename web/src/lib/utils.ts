import { clsx, type ClassValue } from 'clsx'
import { twMerge } from 'tailwind-merge'

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}

/** Preferences storage; the Pages demo keeps them per tab only (a reload resets the demo). */
function prefs(): Storage {
  return import.meta.env.VITE_DEMO === '1' ? window.sessionStorage : window.localStorage
}

export function storageGet(key: string): string | null {
  try {
    return prefs().getItem(key)
  } catch {
    return null
  }
}
export function storageSet(key: string, value: string | null): void {
  try {
    if (value === null) prefs().removeItem(key)
    else prefs().setItem(key, value)
  } catch {
    /* storage unavailable (private mode etc.) */
  }
}

export function clamp(v: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, v))
}

export function prefersReducedMotion(): boolean {
  try {
    return window.matchMedia('(prefers-reduced-motion: reduce)').matches
  } catch {
    return false
  }
}

/** Date range presets used across Drives / Charging / Map. */
export type RangePreset = '7d' | '30d' | '90d' | 'ytd' | '1y' | 'all'
export const RANGE_PRESETS: { id: RangePreset; label: string }[] = [
  { id: '7d', label: '7D' },
  { id: '30d', label: '30D' },
  { id: '90d', label: '90D' },
  { id: 'ytd', label: 'YTD' },
  { id: '1y', label: '1Y' },
  { id: 'all', label: 'All' },
]
export function presetRange(p: RangePreset, now = new Date()): { from?: string; to?: string } {
  const day = 86400000
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate())
  const to = new Date(startOfToday.getTime() + day).toISOString()
  switch (p) {
    case '7d':
      return { from: new Date(startOfToday.getTime() - 6 * day).toISOString(), to }
    case '30d':
      return { from: new Date(startOfToday.getTime() - 29 * day).toISOString(), to }
    case '90d':
      return { from: new Date(startOfToday.getTime() - 89 * day).toISOString(), to }
    case 'ytd':
      return { from: new Date(now.getFullYear(), 0, 1).toISOString(), to }
    case '1y':
      return { from: new Date(startOfToday.getTime() - 364 * day).toISOString(), to }
    case 'all':
      return {}
  }
}

/** Parse a CSS color or TeslaMate exterior_color name into a hex tint. */
export function exteriorColorHex(name: string | null | undefined): string {
  const n = (name ?? '').toLowerCase().replace(/[^a-z]/g, '')
  const map: Record<string, string> = {
    white: '#e9ecef', pearlwhite: '#eceff1', solidblack: '#1b1e22', black: '#1b1e22', obsidianblack: '#24262b',
    midnightsilver: '#4a5057', midnightsilvermetallic: '#4a5057', silver: '#a7adb4', silvermetallic: '#a7adb4',
    steelgrey: '#5f666e', stealthgrey: '#4b5056', quicksilver: '#b9bec4', deepblue: '#1f3f8a', deepbluemetallic: '#1f3f8a',
    blue: '#2952a3', red: '#a3171f', redmulticoat: '#a3171f', ultrared: '#b3121c', grey: '#6b7178', gray: '#6b7178',
  }
  if (map[n]) return map[n]
  if (/^#[0-9a-f]{3,8}$/i.test(name ?? '')) return name as string
  return '#9aa3ad'
}
