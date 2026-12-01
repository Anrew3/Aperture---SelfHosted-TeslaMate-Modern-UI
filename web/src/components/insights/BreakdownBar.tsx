import type { EnergyBreakdown } from '@/api/types'
import { breakdownSegments, type BreakdownKey } from '@/lib/insights'
import { num } from '@/lib/format'

export const SEGMENT_COLORS: Record<BreakdownKey, string> = {
  driving: 'var(--accent)',
  charging_loss: 'var(--fg-subtle)',
  idle_asleep: 'var(--regen)',
  idle_awake: 'var(--warn)',
  other: 'color-mix(in oklab, var(--fg-subtle) 35%, transparent)',
}

/** "Where did my kWh go": one horizontal stacked bar plus a legend with kWh and share. */
export function BreakdownBar({ data }: { data: EnergyBreakdown }) {
  const segs = breakdownSegments(data)
  if (!segs.length) return <div className="text-sm text-muted">No energy recorded in this range.</div>
  return (
    <div>
      <div className="flex h-4 w-full overflow-hidden rounded-full bg-sunken" role="img" aria-label="Energy breakdown">
        {segs.map((s) => (
          <div key={s.key} data-segment={s.key} title={`${s.label}: ${num(s.kwh, 1)} kWh`} style={{ width: `${(s.share * 100).toFixed(2)}%`, background: SEGMENT_COLORS[s.key] }} />
        ))}
      </div>
      <ul className="mt-5 grid gap-x-8 gap-y-3 sm:grid-cols-2">
        {segs.map((s) => (
          <li key={s.key} className="flex items-baseline justify-between gap-3 text-[15px]">
            <span className="flex min-w-0 items-center gap-2">
              <span className="size-2.5 shrink-0 rounded-full" style={{ background: SEGMENT_COLORS[s.key] }} />
              <span className="truncate">{s.label}</span>
            </span>
            <span className="shrink-0 tabular text-muted">
              <span className="font-semibold text-fg">{num(s.kwh, 1)}</span> kWh · {num(s.share * 100)}%
            </span>
          </li>
        ))}
      </ul>
    </div>
  )
}
