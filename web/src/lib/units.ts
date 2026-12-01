import type { Settings } from '@/api/types'

export const KM_PER_MI = 1.609344

export type LengthUnit = 'km' | 'mi'
export type TempUnit = 'C' | 'F'

export interface Units {
  length: LengthUnit
  temp: TempUnit
  preferredRange: 'ideal' | 'rated'
  currency: string
  locale?: string
}

export const DEFAULT_UNITS: Units = { length: 'km', temp: 'C', preferredRange: 'rated', currency: 'USD' }

export function unitsFromSettings(s: Settings | undefined): Units {
  if (!s) return DEFAULT_UNITS
  return {
    length: s.teslamate.unit_of_length,
    temp: s.teslamate.unit_of_temperature,
    preferredRange: s.teslamate.preferred_range,
    currency: s.app.currency || 'USD',
  }
}

export const kmToMi = (km: number) => km / KM_PER_MI
export const miToKm = (mi: number) => mi * KM_PER_MI
export const cToF = (c: number) => (c * 9) / 5 + 32
export const fToC = (f: number) => ((f - 32) * 5) / 9

/** Distance from km into the display unit. */
export function distance(km: number, u: LengthUnit): number {
  return u === 'mi' ? kmToMi(km) : km
}
/** Speed from km/h into km/h or mph. */
export function speed(kmh: number, u: LengthUnit): number {
  return u === 'mi' ? kmToMi(kmh) : kmh
}
export function temperature(c: number, u: TempUnit): number {
  return u === 'F' ? cToF(c) : c
}
/** Efficiency Wh/km into Wh/km or Wh/mi. */
export function efficiency(whPerKm: number, u: LengthUnit): number {
  return u === 'mi' ? whPerKm * KM_PER_MI : whPerKm
}
/** bar → bar or psi (imperial users usually expect psi). */
export function pressure(bar: number, u: LengthUnit): number {
  return u === 'mi' ? bar * 14.5038 : bar
}

export const distanceLabel = (u: LengthUnit) => (u === 'mi' ? 'mi' : 'km')
export const speedLabel = (u: LengthUnit) => (u === 'mi' ? 'mph' : 'km/h')
export const tempLabel = (u: TempUnit) => (u === 'F' ? '°F' : '°C')
export const effLabel = (u: LengthUnit) => (u === 'mi' ? 'Wh/mi' : 'Wh/km')
export const pressureLabel = (u: LengthUnit) => (u === 'mi' ? 'psi' : 'bar')

/** Pick the preferred range field from a LiveState-like object. */
export function preferredRangeKm(
  s: { rated_battery_range_km: number | null; ideal_battery_range_km: number | null; est_battery_range_km: number | null },
  pref: 'ideal' | 'rated',
): number | null {
  const v = pref === 'ideal' ? s.ideal_battery_range_km : s.rated_battery_range_km
  return v ?? s.rated_battery_range_km ?? s.ideal_battery_range_km ?? s.est_battery_range_km
}
