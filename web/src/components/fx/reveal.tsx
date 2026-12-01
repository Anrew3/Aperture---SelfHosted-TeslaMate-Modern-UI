import { useRef, type HTMLAttributes } from 'react'
import { gsap, useGSAP, useReducedMotion } from '@/hooks/useMotion'

/** Staggers direct children marked [data-reveal] in on mount (page/section transitions). */
export function Reveal({ children, className, deps = [], ...props }: HTMLAttributes<HTMLDivElement> & { deps?: unknown[] }) {
  const ref = useRef<HTMLDivElement>(null)
  const reduced = useReducedMotion()
  useGSAP(
    () => {
      if (reduced) return
      const items = gsap.utils.toArray<HTMLElement>('[data-reveal]', ref.current)
      if (!items.length) return
      gsap.from(items, { y: 10, opacity: 0, filter: 'blur(6px)', duration: 0.3, stagger: 0.06, ease: 'power2.out', clearProps: 'transform,opacity,filter' })
    },
    { scope: ref, dependencies: [reduced, ...deps] },
  )
  return (
    <div ref={ref} className={className} {...props}>
      {children}
    </div>
  )
}
