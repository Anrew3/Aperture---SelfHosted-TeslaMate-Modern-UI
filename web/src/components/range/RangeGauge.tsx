import { useRef } from 'react'
import type { SocBand } from '@/api/types'
import { gsap, useGSAP, useReducedMotion } from '@/hooks/useMotion'
import { CountUp } from '@/components/fx/count-up'
import { gaugeFraction, type Tone } from '@/lib/range'
import { num } from '@/lib/format'

const SWEEP = 270
const R = 44
const C = 2 * Math.PI * R
const ARC = (C * SWEEP) / 360

const TONE: Record<Tone, string> = { ok: 'var(--ok)', warn: 'var(--warn)', danger: 'var(--danger)' }

/**
 * Apple-style 270° gauge for the arrival SoC: the median as a solid arc, the
 * P10–P90 band as a soft arc behind it, and a tick at the reserve. Animated
 * once with GSAP (instant with reduced motion).
 */
export function RangeGauge({ band, reserve, tone, size = 220, caption }: { band: SocBand; reserve: number; tone: Tone; size?: number; caption?: string }) {
  const ref = useRef<SVGSVGElement>(null)
  const reduced = useReducedMotion()
  const p50 = gaugeFraction(band.p50)
  const lo = gaugeFraction(band.p10)
  const hi = gaugeFraction(band.p90)
  useGSAP(
    () => {
      const main = ref.current?.querySelector('[data-main]')
      const spread = ref.current?.querySelector('[data-band]')
      const d = reduced ? 0 : 0.9
      if (main) gsap.fromTo(main, { strokeDashoffset: ARC }, { strokeDashoffset: ARC * (1 - p50), duration: d, ease: 'power3.out' })
      if (spread) gsap.fromTo(spread, { opacity: 0 }, { opacity: 1, duration: d, delay: reduced ? 0 : 0.35, ease: 'power2.out' })
    },
    { scope: ref, dependencies: [p50, lo, hi, reduced] },
  )
  // The band is an arc from lo to hi: dash of (hi − lo) starting at lo.
  const bandLen = Math.max(0.004, hi - lo) * ARC
  const reserveAngle = 135 + gaugeFraction(reserve) * SWEEP
  const rx = 50 + (R + 7) * Math.cos((reserveAngle * Math.PI) / 180)
  const ry = 50 + (R + 7) * Math.sin((reserveAngle * Math.PI) / 180)
  const rx2 = 50 + (R - 7) * Math.cos((reserveAngle * Math.PI) / 180)
  const ry2 = 50 + (R - 7) * Math.sin((reserveAngle * Math.PI) / 180)
  return (
    <div className="relative grid place-items-center" style={{ width: size, height: size }} role="img" aria-label={`Arrival ${num(band.p50)} percent, likely between ${num(band.p10)} and ${num(band.p90)} percent`}>
      <svg ref={ref} viewBox="0 0 100 100" className="absolute inset-0" aria-hidden>
        <g transform="rotate(135 50 50)">
          <circle cx="50" cy="50" r={R} fill="none" stroke="var(--ring-track)" strokeWidth="7" strokeLinecap="round" strokeDasharray={`${ARC} ${C}`} />
          <circle
            data-band
            cx="50"
            cy="50"
            r={R}
            fill="none"
            stroke={TONE[tone]}
            strokeOpacity="0.22"
            strokeWidth="7"
            strokeLinecap="round"
            strokeDasharray={`${bandLen} ${C}`}
            strokeDashoffset={-lo * ARC}
          />
          <circle data-main cx="50" cy="50" r={R} fill="none" stroke={TONE[tone]} strokeWidth="7" strokeLinecap="round" strokeDasharray={`${ARC} ${C}`} strokeDashoffset={ARC} />
        </g>
        <line x1={rx2} y1={ry2} x2={rx} y2={ry} stroke="var(--fg-muted)" strokeWidth="1.2" strokeLinecap="round" />
      </svg>
      <div className="relative text-center">
        <div className="text-[13px] font-medium text-muted">{caption ?? 'On arrival'}</div>
        <div className="flex items-start justify-center font-semibold leading-none tracking-[-0.03em]">
          <CountUp value={Math.max(0, band.p50)} format={(v) => num(v)} className="text-[64px] tabular" />
          <span className="mt-2 text-[24px] text-muted">%</span>
        </div>
        <div className="mt-1 text-[13px] tabular text-muted">
          {num(Math.max(0, band.p10))}–{num(Math.max(0, band.p90))}% likely
        </div>
      </div>
    </div>
  )
}
