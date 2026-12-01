import type { Savings } from '@/api/types'
import { StatTile } from '@/components/dashboard/StatTile'
import { co2Label } from '@/lib/insights'
import { fuelUnit, petrolVolume, pricePerUnit } from '@/lib/fuel'
import { money, num } from '@/lib/format'
import { distance, distanceLabel, type Units } from '@/lib/units'

/** Saved / CO₂ avoided / petrol not burnt / average petrol price. Shared by the overview and Insights → Energy. */
export function SavingsTiles({ s, loading, units }: { s: Savings | undefined; loading?: boolean; units: Units }) {
  const co2 = co2Label(s?.co2_saved_kg)
  const u = units.length
  const incomplete = s != null && !s.ev_cost_complete
  return (
    <div className="grid grid-cols-2 gap-5 lg:grid-cols-4" data-savings-tiles>
      <StatTile
        label="Saved vs petrol"
        loading={loading}
        value={s?.saved}
        format={(x) => money(x, units.currency, { digits: 0 })}
        sub={
          s ? (
            <span title={incomplete ? `${num(s.uncosted_kwh)} kWh charged without a price` : undefined}>
              {incomplete ? <span className="font-medium text-warn">Incomplete · </span> : null}
              {money(s.petrol_cost, units.currency, { digits: 0 })} petrol − {money(s.ev_cost, units.currency, { digits: 0 })} EV
            </span>
          ) : undefined
        }
      />
      <StatTile
        label="CO₂ avoided"
        loading={loading}
        value={co2?.value ?? null}
        format={(x) => num(x, co2?.unit === 't' ? 2 : 0)}
        unit={co2?.unit}
        sub={s ? `${num(s.ev_co2_kg)} kg from the grid vs ${num(s.petrol_co2_kg)} kg` : undefined}
      />
      <StatTile
        label="Petrol not burnt"
        loading={loading}
        value={s ? petrolVolume(s.petrol_litres, u) : null}
        format={(x) => num(x)}
        unit={u === 'mi' ? 'gal' : 'L'}
        sub={s ? `${s.fuel.vehicle.label}` : undefined}
      />
      <StatTile
        label={s?.fuel.price_source === 'eia' ? 'Avg petrol price (EIA)' : 'Petrol price (yours)'}
        loading={loading}
        value={s?.fuel.avg_price_per_l != null ? pricePerUnit(s.fuel.avg_price_per_l, u) : null}
        format={(x) => money(x, units.currency, { digits: 2 })}
        unit={`/${fuelUnit(u)}`}
        sub={s ? priceSub(s, units) : undefined}
      />
    </div>
  )
}

function priceSub(s: Savings, units: Units): string {
  const f = s.fuel
  const parts: string[] = []
  if (f.price_source === 'eia') {
    parts.push('weekly average')
    if (f.fallback_km > 0) parts.push(`${num(distance(f.fallback_km, units.length))} ${distanceLabel(units.length)} at your price`)
    if (f.fx) parts.push(`ECB ${f.fx.currency}`)
  } else parts.push('your price')
  parts.push(f.grade)
  return parts.join(' · ')
}
