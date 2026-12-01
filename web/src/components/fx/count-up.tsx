import { useRef } from 'react'
import { gsap, useGSAP, useReducedMotion } from '@/hooks/useMotion'

/** Number that counts up from its previous value (or 0) using GSAP. */
export function CountUp({ value, format, className, duration = 0.6 }: { value: number | null | undefined; format: (v: number) => string; className?: string; duration?: number }) {
  const el = useRef<HTMLSpanElement>(null)
  const last = useRef(0)
  const reduced = useReducedMotion()
  useGSAP(
    () => {
      if (!el.current) return
      if (value == null || !Number.isFinite(value)) {
        el.current.textContent = '—'
        return
      }
      const obj = { v: last.current }
      if (reduced) {
        el.current.textContent = format(value)
        last.current = value
        return
      }
      gsap.to(obj, {
        v: value,
        duration,
        ease: 'power3.out',
        onUpdate: () => {
          if (el.current) el.current.textContent = format(obj.v)
        },
        onComplete: () => {
          last.current = value
        },
      })
    },
    { dependencies: [value, reduced], scope: el },
  )
  return (
    <span ref={el} className={className}>
    </span>
  )
}
