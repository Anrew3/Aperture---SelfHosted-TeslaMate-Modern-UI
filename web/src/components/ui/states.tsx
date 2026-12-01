import { EmptyPage, Refresh, WarningTriangle } from 'iconoir-react'
import type { ReactNode } from 'react'
import { ApiError } from '@/api/client'
import { cn } from '@/lib/utils'
import { Button } from './button'

export function EmptyState({ title, hint, icon, className, action }: { title: string; hint?: ReactNode; icon?: ReactNode; className?: string; action?: ReactNode }) {
  return (
    <div className={cn('flex flex-col items-center justify-center gap-2 px-6 py-12 text-center', className)}>
      <div className="grid size-11 place-items-center rounded-full bg-sunken text-subtle [&_svg]:size-5">{icon ?? <EmptyPage />}</div>
      <div className="font-medium">{title}</div>
      {hint ? <div className="max-w-sm text-sm text-muted">{hint}</div> : null}
      {action}
    </div>
  )
}

export function ErrorState({ error, onRetry, className }: { error: unknown; onRetry?: () => void; className?: string }) {
  const msg = error instanceof ApiError ? `${error.message}${error.code ? ` (${error.code})` : ''}` : error instanceof Error ? error.message : 'Something went wrong'
  return (
    <div role="alert" className={cn('flex flex-col items-center justify-center gap-2 px-6 py-10 text-center', className)}>
      <div className="grid size-11 place-items-center rounded-full bg-danger/10 text-danger [&_svg]:size-5">
        <WarningTriangle />
      </div>
      <div className="font-medium">Couldn’t load this</div>
      <div className="max-w-sm text-sm text-muted">{msg}</div>
      {onRetry ? (
        <Button variant="secondary" size="sm" onClick={onRetry} className="mt-1">
          <Refresh /> Retry
        </Button>
      ) : null}
    </div>
  )
}
