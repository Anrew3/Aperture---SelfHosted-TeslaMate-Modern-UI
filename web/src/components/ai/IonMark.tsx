import { useId, useRef } from 'react'
import { gsap, useGSAP, useReducedMotion } from '@/hooks/useMotion'
import { cn } from '@/lib/utils'

export type IonState = 'idle' | 'thinking' | 'tool'

/**
 * Ion's mark: a soft blue orb with one tiny particle orbiting it (an ion).
 * idle → slow orbit + gentle breathing glow; thinking → faster orbit + subtle
 * pulse; tool → the particle leaves a short trail. Static with reduced motion.
 */
export function IonMark({ state = 'idle', size = 24, className }: { state?: IonState; size?: number; className?: string }) {
  const root = useRef<SVGSVGElement>(null)
  const reduced = useReducedMotion()
  const uid = useId().replace(/:/g, '')

  useGSAP(
    () => {
      if (reduced) return
      const q = gsap.utils.selector(root)
      const speed = state === 'idle' ? 6 : state === 'thinking' ? 1.6 : 2.2
      const orbit = gsap.to(q('[data-orbit]'), { rotation: 360, svgOrigin: '12 12', repeat: -1, ease: 'none', duration: speed })
      const trail = gsap.to(q('[data-trail]'), { rotation: 360, svgOrigin: '12 12', repeat: -1, ease: 'none', duration: speed, delay: -0.06 })
      const glow = gsap.to(q('[data-glow]'), {
        opacity: state === 'idle' ? 0.55 : 0.9,
        scale: state === 'idle' ? 1.06 : 1.14,
        svgOrigin: '12 12',
        yoyo: true,
        repeat: -1,
        ease: 'sine.inOut',
        duration: state === 'idle' ? 2.4 : 0.7,
      })
      const core = state === 'thinking' ? gsap.to(q('[data-core]'), { scale: 1.06, svgOrigin: '12 12', yoyo: true, repeat: -1, duration: 0.6, ease: 'sine.inOut' }) : null
      return () => {
        orbit.kill()
        trail.kill()
        glow.kill()
        core?.kill()
      }
    },
    { scope: root, dependencies: [state, reduced], revertOnUpdate: true },
  )

  return (
    <svg ref={root} width={size} height={size} viewBox="0 0 24 24" className={cn('shrink-0 overflow-visible', className)} aria-hidden data-ion-state={state}>
      <defs>
        <radialGradient id={`ion-core-${uid}`} cx="40%" cy="35%" r="70%">
          <stop offset="0%" stopColor="#8EC5FF" />
          <stop offset="55%" stopColor="#2F8CFF" />
          <stop offset="100%" stopColor="#0071E3" />
        </radialGradient>
        <radialGradient id={`ion-glow-${uid}`} cx="50%" cy="50%" r="50%">
          <stop offset="0%" stopColor="#0071E3" stopOpacity="0.45" />
          <stop offset="100%" stopColor="#0071E3" stopOpacity="0" />
        </radialGradient>
      </defs>
      <circle data-glow cx="12" cy="12" r="11.5" fill={`url(#ion-glow-${uid})`} opacity="0.4" />
      <circle data-core cx="12" cy="12" r="6.2" fill={`url(#ion-core-${uid})`} />
      <circle cx="10.2" cy="10" r="1.6" fill="#fff" opacity="0.35" />
      <g data-orbit>
        <ellipse cx="12" cy="12" rx="10" ry="10" fill="none" stroke="#0071E3" strokeOpacity="0.14" strokeWidth="0.6" />
        <circle cx="12" cy="2" r="1.35" fill="#0071E3" />
      </g>
      {state === 'tool' ? (
        <g data-trail>
          <path d="M 12 2 A 10 10 0 0 0 7.2 3.25" fill="none" stroke="#0071E3" strokeOpacity="0.45" strokeWidth="1.3" strokeLinecap="round" />
        </g>
      ) : null}
    </svg>
  )
}
