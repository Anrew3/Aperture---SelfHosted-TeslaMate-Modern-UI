import { useEffect, useState } from 'react'
import gsap from 'gsap'
import { useGSAP } from '@gsap/react'

gsap.registerPlugin(useGSAP)

/** Reactive prefers-reduced-motion flag. */
export function useReducedMotion(): boolean {
  const [reduced, setReduced] = useState(() => {
    try {
      return window.matchMedia('(prefers-reduced-motion: reduce)').matches
    } catch {
      return false
    }
  })
  useEffect(() => {
    let mq: MediaQueryList
    try {
      mq = window.matchMedia('(prefers-reduced-motion: reduce)')
    } catch {
      return
    }
    const on = () => setReduced(mq.matches)
    mq.addEventListener('change', on)
    return () => mq.removeEventListener('change', on)
  }, [])
  return reduced
}

/** Global GSAP defaults; reduced motion collapses durations. */
export function configureMotion(reduced: boolean) {
  gsap.defaults({ ease: 'power3.out', duration: reduced ? 0 : 0.6 })
  gsap.globalTimeline.timeScale(reduced ? 100 : 1)
}

export { gsap, useGSAP }
