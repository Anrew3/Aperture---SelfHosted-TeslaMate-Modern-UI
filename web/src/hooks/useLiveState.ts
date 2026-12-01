import { useEffect, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { API_BASE, api } from '@/api/client'
import { useSession } from '@/lib/session'
import { qk, useCarState } from '@/api/queries'
import type { LiveEvent, LiveState } from '@/api/types'

export type StreamStatus = 'connecting' | 'open' | 'reconnecting' | 'closed'

/**
 * Live state for one car: initial GET /cars/:id/state, then SSE /stream updates
 * written into the query cache. EventSource reconnects natively; on hard errors
 * (readyState CLOSED) we back off and reopen ourselves.
 */
export function useLiveState(carId: number | undefined): { state: LiveState | undefined; status: StreamStatus; isLoading: boolean; error: unknown } {
  const qc = useQueryClient()
  const q = useCarState(carId)
  const [status, setStatus] = useState<StreamStatus>('connecting')
  const { expired, authMode } = useSession()

  useEffect(() => {
    // Paused while the proxy session is expired (the banner asks for a reload).
    if (carId == null || expired) return
    let es: EventSource | null = null
    let retry = 0
    let errors = 0
    let probing = false
    let timer: ReturnType<typeof setTimeout> | undefined
    let disposed = false

    const open = () => {
      if (disposed) return
      es = new EventSource(`${API_BASE}/stream`, { withCredentials: true })
      es.onopen = () => {
        retry = 0
        errors = 0
        setStatus('open')
      }
      const onState = (ev: MessageEvent<string>) => {
        try {
          const data = JSON.parse(ev.data) as LiveEvent
          if (data.type === 'state' && data.car_id === carId) qc.setQueryData(qk.state(carId), data.state)
        } catch {
          /* ignore malformed */
        }
      }
      es.addEventListener('state', onState as EventListener)
      es.onerror = () => {
        if (!es) return
        // Behind Cloudflare Access an expired session makes EventSource fail on a cross-origin
        // redirect. After repeated errors, probe /auth/me: the client marks the session expired
        // if that fails too (401 or TypeError).
        errors++
        if (errors >= 2 && authMode === 'cloudflare_access' && !probing) {
          probing = true
          api
            .me()
            .catch(() => undefined)
            .finally(() => {
              probing = false
            })
        }
        if (es.readyState === EventSource.CLOSED) {
          es.close()
          setStatus('reconnecting')
          const delay = Math.min(30_000, 1000 * 2 ** retry++)
          timer = setTimeout(open, delay)
        } else setStatus('reconnecting')
      }
    }
    open()
    return () => {
      disposed = true
      if (timer) clearTimeout(timer)
      es?.close()
      setStatus('closed')
    }
  }, [carId, qc, expired, authMode])

  return { state: q.data, status, isLoading: q.isLoading, error: q.error }
}
