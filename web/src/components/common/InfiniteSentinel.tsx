import { useEffect, useRef } from 'react'
import { Button } from '@/components/ui/button'

/** Triggers onMore when scrolled into view; also renders a manual button fallback. */
export function InfiniteSentinel({ hasMore, loading, onMore }: { hasMore: boolean; loading: boolean; onMore: () => void }) {
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const el = ref.current
    if (!el || !hasMore) return
    const io = new IntersectionObserver((e) => {
      if (e[0]?.isIntersecting && !loading) onMore()
    }, { rootMargin: '400px' })
    io.observe(el)
    return () => io.disconnect()
  }, [hasMore, loading, onMore])
  if (!hasMore) return <div className="py-6 text-center text-xs text-subtle">That’s everything.</div>
  return (
    <div ref={ref} className="flex justify-center py-6">
      <Button variant="ghost" size="sm" onClick={onMore} disabled={loading}>
        {loading ? 'Loading…' : 'Load more'}
      </Button>
    </div>
  )
}
