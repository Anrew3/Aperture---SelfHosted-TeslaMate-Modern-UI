import { useRef } from 'react'
import { gsap, useGSAP, useReducedMotion } from '@/hooks/useMotion'

/** Small ring showing remaining fraction of a time window (1 → 0). */
export function CountdownRing({ fraction, size = 88, color = 'var(--accent)', children }: { fraction: number; size?: number; color?: string; children?: React.ReactNode }) {
  const ref = useRef<SVGSVGElement>(null)
  const reduced = useReducedMotion()
  const r = 42
  const c = 2 * Math.PI * r
  const f = Math.max(0, Math.min(1, fraction))
  useGSAP(
    () => {
      const arc = ref.current?.querySelector('[data-arc]')
      if (arc) gsap.to(arc, { strokeDashoffset: c * (1 - f), duration: reduced ? 0 : 0.5, ease: 'power2.out' })
    },
    { scope: ref, dependencies: [f, reduced] },
  )
  return (
    <div className="relative grid shrink-0 place-items-center" style={{ width: size, height: size }}>
      <svg ref={ref} viewBox="0 0 100 100" className="absolute inset-0 -rotate-90" aria-hidden>
        <circle cx="50" cy="50" r={r} fill="none" stroke="var(--ring-track)" strokeWidth="4" />
        <circle data-arc cx="50" cy="50" r={r} fill="none" stroke={color} strokeWidth="4" strokeLinecap="round" strokeDasharray={c} strokeDashoffset={c} />
      </svg>
      <div className="relative max-w-[78%] text-center leading-tight">{children}</div>
    </div>
  )
}
