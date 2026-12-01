import { useRef } from 'react'
import { gsap, useGSAP, useReducedMotion } from '@/hooks/useMotion'
import { cn } from '@/lib/utils'

/** Slim horizontal state-of-charge bar with a charge-limit marker. */
export function SocBar({ soc, limit, charging, className }: { soc: number | null; limit: number | null; charging: boolean; className?: string }) {
  const ref = useRef<HTMLDivElement>(null)
  const reduced = useReducedMotion()
  const pct = Math.max(0, Math.min(100, soc ?? 0))
  const tone = pct <= 15 ? 'bg-danger' : pct <= 25 ? 'bg-warn' : charging ? 'bg-ok' : 'bg-accent'
  useGSAP(
    () => {
      const fill = ref.current?.querySelector('[data-fill]')
      if (fill) gsap.to(fill, { width: `${pct}%`, duration: reduced ? 0 : 0.6, ease: 'power2.out' })
    },
    { scope: ref, dependencies: [pct, reduced] },
  )
  return (
    <div ref={ref} className={cn('relative', className)}>
      <div className="relative h-1.5 overflow-hidden rounded-full bg-sunken" role="meter" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100} aria-label="State of charge">
        <div data-fill className={cn('relative h-full overflow-hidden rounded-full', tone, charging && 'ap-sheen')} style={{ width: 0 }} />
      </div>
      {limit != null ? (
        <div className="absolute -top-1 -bottom-1 w-0.5 rounded-full bg-fg/30" style={{ left: `${limit}%` }} title={`Charge limit ${limit}%`} aria-hidden />
      ) : null}
    </div>
  )
}
