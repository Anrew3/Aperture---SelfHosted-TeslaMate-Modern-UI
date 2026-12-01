import { useRef, type HTMLAttributes } from 'react'
import { gsap, useGSAP, useReducedMotion } from '@/hooks/useMotion'

/**
 * Fades/lifts each `[data-scroll-reveal]` child in as it scrolls into view (once). Subtle, GSAP only,
 * nothing at all with reduced motion; print CSS forces everything visible.
 */
export function ScrollReveal({ children, className, deps = [], ...props }: HTMLAttributes<HTMLDivElement> & { deps?: unknown[] }) {
  const ref = useRef<HTMLDivElement>(null)
  const reduced = useReducedMotion()
  useGSAP(
    () => {
      if (reduced || typeof IntersectionObserver === 'undefined') return
      const items = gsap.utils.toArray<HTMLElement>('[data-scroll-reveal]', ref.current)
      const below = items.filter((el) => el.getBoundingClientRect().top > window.innerHeight * 0.9)
      gsap.set(below, { opacity: 0, y: 24 })
      const io = new IntersectionObserver(
        (entries) => {
          for (const e of entries) {
            if (!e.isIntersecting) continue
            io.unobserve(e.target)
            gsap.to(e.target, { opacity: 1, y: 0, duration: 0.6, ease: 'power2.out', clearProps: 'transform,opacity' })
          }
        },
        { threshold: 0.15 },
      )
      below.forEach((el) => io.observe(el))
      return () => io.disconnect()
    },
    { scope: ref, dependencies: [reduced, ...deps] },
  )
  return (
    <div ref={ref} className={className} {...props}>
      {children}
    </div>
  )
}
