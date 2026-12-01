import type { ChargeDetail, CostSegment, Rate } from '@/api/types'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { clockTime, money, num } from '@/lib/format'
import { rateColor, rateLabel } from '@/lib/tariff'
import { cn } from '@/lib/utils'

const maxPrice = (segs: CostSegment[]) => Math.max(0, ...segs.map((s) => (s.rate.type === 'per_kwh' ? s.rate.price : 0)))
const weekday = (iso: string) => new Date(iso).toLocaleDateString(undefined, { weekday: 'short' })

function segmentLabel(s: CostSegment, r: Rate): string {
  return s.rule ?? (r.type === 'free' ? 'Free' : 'Standard rate')
}

/** A stacked bar of a session's rate segments, sized by energy (by time when no energy). */
export function SegmentBar({ segments, currency, compact = false }: { segments: CostSegment[]; currency: string; compact?: boolean }) {
  const byEnergy = segments.some((s) => s.energy_kwh > 0)
  const total = segments.reduce((a, s) => a + (byEnergy ? s.energy_kwh : s.minutes), 0) || 1
  const max = maxPrice(segments)
  return (
    <div className={cn('flex w-full overflow-hidden rounded-full bg-sunken', compact ? 'h-1.5' : 'h-2.5')} role="img" aria-label={segments.map((s) => `${segmentLabel(s, s.rate)} ${rateLabel(s.rate, currency)}`).join(', ')}>
      {segments.map((s, i) => (
        <span key={i} className="h-full" style={{ width: `${((byEnergy ? s.energy_kwh : s.minutes) / total) * 100}%`, background: rateColor(s.rate, max) }} />
      ))}
    </div>
  )
}

/** Session detail: cost by rate segment (only for geofences with an enabled schedule). */
export function CostBreakdownCard({ c, currency }: { c: ChargeDetail; currency: string }) {
  const b = c.cost_breakdown
  if (!b) return null
  const max = maxPrice(b.segments)
  const differs = b.total != null && c.cost != null && Math.abs(b.total - c.cost) >= 0.005
  return (
    <Card data-reveal>
      <CardHeader eyebrow="Time-of-use" title="Cost by rate" subtitle={b.free_supercharging ? 'Free Supercharging applies; the schedule is not used.' : undefined} />
      <CardBody className="space-y-4 pt-3">
        {b.segments.length ? <SegmentBar segments={b.segments} currency={currency} /> : null}
        <ul className="divide-y divide-line">
          {b.segments.map((s, i) => (
            <li key={i} className="flex items-center gap-3 py-2.5 first:pt-0">
              <span className="size-2.5 shrink-0 rounded-[3px]" style={{ background: rateColor(s.rate, max) }} />
              <div className="min-w-0 flex-1">
                <div className="truncate text-sm font-medium">{segmentLabel(s, s.rate)}</div>
                <div className="text-xs tabular text-muted">
                  {weekday(s.start)} {clockTime(s.start)}–{clockTime(s.end)} · {num(s.energy_kwh, 1)} kWh · {rateLabel(s.rate, currency)}
                </div>
              </div>
              <div className={cn('shrink-0 text-sm font-semibold tabular', s.cost === 0 && 'text-ok')}>{s.cost === 0 ? 'Free' : money(s.cost, currency)}</div>
            </li>
          ))}
        </ul>
        {b.session_fee ? (
          <div className="flex justify-between text-sm">
            <span className="text-muted">Session fee</span>
            <span className="tabular">{money(b.session_fee, currency)}</span>
          </div>
        ) : null}
        <div className="flex items-baseline justify-between border-t border-line pt-3">
          <span className="text-sm text-muted">Total{b.energy_kwh != null ? ` · ${num(b.energy_kwh, 1)} kWh billed` : ''}</span>
          <span className="text-[21px] font-semibold tabular tracking-[-0.015em]">{b.total === 0 ? <span className="text-ok">Free</span> : money(b.total, currency)}</span>
        </div>
        {differs ? <div className="text-xs text-warn">The stored cost ({money(c.cost, currency)}) is different. Recalculate costs in Geofences to apply the schedule.</div> : null}
      </CardBody>
    </Card>
  )
}
