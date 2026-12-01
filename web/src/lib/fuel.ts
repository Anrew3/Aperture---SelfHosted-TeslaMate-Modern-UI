// "Cost savings vs. petrol": unit conversions, the comparison classes and display helpers.
// The backend (backend/src/fuel/) is the source of truth; the classes and maths here mirror it
// for the MSW mocks and for the Settings inputs (MPG ↔ L/100 km, per gallon ↔ per litre).
import type { ComparisonVehicle, EiaArea, FuelFallbackReason, InsightSettings, Savings, VehicleClass, VehicleClassId } from '@/api/types'
import { KM_PER_MI, type LengthUnit } from './units'

/** Litres per US gallon (exact). */
export const L_PER_US_GAL = 3.785411784
/** L/100 km = MPG_FACTOR / MPG. */
export const MPG_FACTOR = (100 * L_PER_US_GAL) / KM_PER_MI
/** kg CO₂ per litre (km units) and per US gallon (mile units), tank-to-wheel. */
export const PETROL_CO2_KG_PER_L = 2.31
export const PETROL_CO2_KG_PER_US_GAL = 8.887

export const mpgToL100 = (mpg: number) => (mpg > 0 ? MPG_FACTOR / mpg : Number.POSITIVE_INFINITY)
export const l100ToMpg = (l: number) => (l > 0 ? MPG_FACTOR / l : Number.POSITIVE_INFINITY)
export const perGalToPerL = (p: number) => p / L_PER_US_GAL
export const perLToPerGal = (p: number) => p * L_PER_US_GAL
export const co2KgPerL = (u: LengthUnit) => (u === 'mi' ? PETROL_CO2_KG_PER_US_GAL / L_PER_US_GAL : PETROL_CO2_KG_PER_L)

const r1 = (v: number) => Math.round(v * 10) / 10

/** Mirror of backend/src/fuel/classes.rs (median fueleconomy.gov combined ratings; models and ids cited there). */
export const VEHICLE_CLASSES: VehicleClass[] = (
  [
    ['midsize_sedan_v6', 'Midsize sedan (V6)', 24, 'premium', 'Toyota Camry V6, Nissan Maxima, Kia Stinger V6', ['Model 3']],
    ['large_luxury_sedan_v8', 'Large luxury sedan (V8)', 20, 'premium', 'Mercedes S 580, BMW 760i, Audi S8', ['Model S']],
    ['midsize_suv_v6', 'Midsize SUV (V6)', 20, 'regular', 'Jeep Grand Cherokee V6, Ford Explorer 3.0 V6, Kia Telluride V6', ['Model Y']],
    ['large_suv_v8', 'Large SUV (V8)', 16, 'premium', 'Cadillac Escalade, Mercedes GLS 580, Chevrolet Tahoe V8', ['Model X']],
    ['fullsize_pickup_v8', 'Full-size pickup (V8)', 19, 'regular', 'Ford F-150 5.0 V8, Ram 1500 5.7 V8, Chevrolet Silverado 5.3 V8', ['Cybertruck']],
  ] as const
).map(([id, label, mpg, grade, examples, tesla_models]) => ({
  id,
  label,
  mpg,
  l_per_100km: r1(mpgToL100(mpg)),
  grade,
  examples,
  tesla_models: [...tesla_models],
}))

export const EIA_AREAS: { id: EiaArea; label: string }[] = [
  { id: 'NUS', label: 'U.S. average' },
  { id: 'R10', label: 'East Coast (PADD 1)' },
  { id: 'R20', label: 'Midwest (PADD 2)' },
  { id: 'R30', label: 'Gulf Coast (PADD 3)' },
  { id: 'R40', label: 'Rocky Mountain (PADD 4)' },
  { id: 'R50', label: 'West Coast (PADD 5)' },
  { id: 'SCA', label: 'California' },
]

/** Same rule as the backend: TeslaMate `cars.model` → class; unknown → midsize sedan. */
export function autoClass(model: string | null | undefined): VehicleClassId {
  let m = (model ?? '').trim().toLowerCase()
  if (m.startsWith('model')) m = m.slice(5).trim()
  switch (m) {
    case '3':
      return 'midsize_sedan_v6'
    case 's':
      return 'large_luxury_sedan_v8'
    case 'y':
      return 'midsize_suv_v6'
    case 'x':
      return 'large_suv_v8'
    case 'ct':
    case 'cybertruck':
    case 'cyber truck':
      return 'fullsize_pickup_v8'
    default:
      return 'midsize_sedan_v6'
  }
}

export const classById = (id: VehicleClassId) => VEHICLE_CLASSES.find((c) => c.id === id) ?? VEHICLE_CLASSES[0]

export function resolveVehicle(s: InsightSettings, model: string | null | undefined): ComparisonVehicle {
  const cls = s.vehicle_mode === 'custom' ? null : classById(s.vehicle_mode === 'class' && s.vehicle_class ? s.vehicle_class : autoClass(model))
  const l100 = cls ? mpgToL100(cls.mpg) : s.petrol_l_per_100km
  const grade = s.fuel_grade === 'auto' ? (cls?.grade ?? 'regular') : s.fuel_grade
  return {
    mode: s.vehicle_mode,
    class_id: cls?.id ?? null,
    label: cls?.label ?? 'Custom',
    mpg: r1(l100ToMpg(l100)),
    l_per_100km: Math.round(l100 * 100) / 100,
    grade,
    car_model: model ?? null,
  }
}

/** "20 MPG" with miles, "11.8 L/100 km" with kilometres. */
export function consumptionLabel(v: Pick<ComparisonVehicle, 'mpg' | 'l_per_100km'>, u: LengthUnit): string {
  return u === 'mi' ? `${Number.isInteger(v.mpg) ? v.mpg : v.mpg.toFixed(1)} MPG` : `${v.l_per_100km.toFixed(1)} L/100 km`
}

const MODE_TAG: Record<ComparisonVehicle['mode'], string> = { auto: 'auto', class: 'chosen', custom: 'custom' }

/** "Midsize SUV (V6) · 20 MPG (auto)". */
export function comparedWith(v: ComparisonVehicle, u: LengthUnit): string {
  return `${v.label} · ${consumptionLabel(v, u)} (${MODE_TAG[v.mode]})`
}

/** Fuel unit for prices: gallons with miles, litres with kilometres. */
export const fuelUnit = (u: LengthUnit) => (u === 'mi' ? 'gal' : 'L')

/** A price per litre in the display unit (per gallon with miles). */
export const pricePerUnit = (perL: number, u: LengthUnit) => (u === 'mi' ? perLToPerGal(perL) : perL)
/** Petrol volume in the display unit (US gallons with miles). */
export const petrolVolume = (litres: number, u: LengthUnit) => (u === 'mi' ? litres / L_PER_US_GAL : litres)

/** A price entered in the display unit, back to per litre. */
export const pricePerLitre = (v: number, u: LengthUnit) => (u === 'mi' ? perGalToPerL(v) : v)

/** Where the petrol price came from, for captions: "EIA weekly average (U.S. average, regular)" / "your price". */
export function priceSourceLabel(s: Pick<Savings, 'fuel'>): string {
  const f = s.fuel
  if (f.price_source !== 'eia') return `your price (${f.grade})`
  const area = EIA_AREAS.find((a) => a.id === f.area)?.label ?? 'U.S. average'
  return `EIA weekly average (${area}, ${f.grade})${f.fx ? `, converted at ECB rates` : ''}`
}

/** One-line method note for savings: vehicle, price source, CO₂ factors. */
export function savingsCaption(s: Pick<Savings, 'fuel' | 'petrol_co2_kg_per_l' | 'settings' | 'ev_cost_complete'>, u: LengthUnit): string {
  const co2 = u === 'mi' ? `${(s.petrol_co2_kg_per_l * L_PER_US_GAL).toFixed(1)} kg CO₂/gal` : `${s.petrol_co2_kg_per_l.toFixed(2)} kg CO₂/L`
  return (
    `Compared with ${comparedWith(s.fuel.vehicle, u)} at the ${priceSourceLabel(s)} of each drive’s week; ` +
    `petrol ${co2}, grid ${Math.round(s.settings.grid_co2_g_per_kwh)} g CO₂/kWh.` +
    (s.ev_cost_complete ? '' : ' Incomplete: some charging sessions have no price.')
  )
}

export const FALLBACK_TEXT: Record<FuelFallbackReason, string> = {
  eia_disabled: 'EIA fetching is off, so your own price is used.',
  no_key: 'Add an EIA API key to fetch average prices. Your own price is used until then.',
  no_data: 'No EIA price for this week yet. Your own price is used until it arrives.',
  no_fx: 'EIA prices are in USD. Turn on ECB exchange rates to convert them. Your own price is used until then.',
}

/** Savings maths (mirror of backend/src/insights/savings.rs) for the mocks: per-day price lookup. */
export function computeFuelSavings(
  drives: { day: string; km: number }[],
  charges: { kwh: number; cost: number | null }[],
  opts: { l100: number; gridCo2: number; co2PerL: number; price: (day: string) => { perL: number; eia: boolean }; eia: boolean },
) {
  const r2 = (v: number) => Math.round(v * 100) / 100
  let distance = 0
  let litres = 0
  let petrolCost = 0
  let eiaKm = 0
  let fallbackKm = 0
  for (const d of drives) {
    if (!(d.km > 0)) continue
    const l = (d.km * opts.l100) / 100
    const p = opts.price(d.day)
    distance += d.km
    litres += l
    petrolCost += l * p.perL
    if (p.eia) eiaKm += d.km
    else if (opts.eia) fallbackKm += d.km
  }
  const evKwh = charges.reduce((a, c) => a + c.kwh, 0)
  const uncosted = charges.filter((c) => c.cost == null).reduce((a, c) => a + c.kwh, 0)
  const costed = charges.filter((c) => c.cost != null)
  const evCost = costed.length ? costed.reduce((a, c) => a + (c.cost ?? 0), 0) : null
  const evCo2 = (evKwh * opts.gridCo2) / 1000
  const petrolCo2 = litres * opts.co2PerL
  return {
    distance_km: r2(distance),
    ev_kwh: r2(evKwh),
    ev_cost: evCost == null ? null : r2(evCost),
    uncosted_kwh: r2(uncosted),
    ev_cost_complete: uncosted <= 0,
    petrol_litres: r2(litres),
    petrol_cost: r2(petrolCost),
    saved: evCost == null ? null : r2(petrolCost - evCost),
    ev_co2_kg: Math.round(evCo2 * 10) / 10,
    petrol_co2_kg: Math.round(petrolCo2 * 10) / 10,
    co2_saved_kg: Math.round((petrolCo2 - evCo2) * 10) / 10,
    avg_price_per_l: litres > 0 ? Math.round((petrolCost / litres) * 1000) / 1000 : null,
    eia_km: r2(eiaKm),
    fallback_km: r2(fallbackKm),
  }
}
