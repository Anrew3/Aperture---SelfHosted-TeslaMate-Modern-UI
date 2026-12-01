import { ArrowRight, Check, Undo, Xmark } from 'iconoir-react'
import type { AiProposal } from '@/api/types'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'
import { diffRows, statusText } from '@/lib/proposals'

/**
 * A change the assistant proposed. Nothing is written until the user taps Apply;
 * applied proposals can be undone when the feature supports it.
 */
export function ProposalCard({
  proposal: p,
  currency = 'USD',
  busy,
  error,
  onAction,
  readOnly = false,
  className,
}: {
  proposal: AiProposal
  currency?: string
  busy?: boolean
  error?: string | null
  onAction: (action: 'apply' | 'dismiss' | 'undo') => void
  /** View-only mode: no Apply / Dismiss / Undo */
  readOnly?: boolean
  className?: string
}) {
  const rows = diffRows(p, currency)
  const tone = p.status === 'applied' ? 'ok' : p.status === 'pending' ? 'accent' : 'neutral'
  return (
    <div
      data-proposal={p.id}
      data-status={p.status}
      className={cn('rounded-[18px] bg-elev p-4', p.status !== 'pending' && p.status !== 'applied' && 'opacity-70', className)}
    >
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="text-xs font-semibold uppercase tracking-[0.02em] text-muted">Proposed change</div>
          <div className="mt-0.5 text-[17px] font-semibold leading-snug tracking-[-0.01em]">{p.title}</div>
        </div>
        <Badge tone={tone} className="shrink-0">
          {statusText(p)}
        </Badge>
      </div>
      <p className="mt-2 text-sm leading-relaxed">{p.summary}</p>
      {p.reason ? <p className="mt-1 text-xs text-muted">Why: {p.reason}</p> : null}

      {rows.length ? (
        <div className="mt-3 overflow-hidden rounded-[12px] bg-inset" role="table" aria-label="Before and after">
          {rows.map((r) => (
            <div key={r.key} role="row" className="grid grid-cols-[minmax(0,0.9fr)_minmax(0,1fr)_auto_minmax(0,1fr)] items-center gap-2 border-b border-line px-3 py-2 text-[13px] last:border-0">
              <span role="cell" className="truncate text-muted">
                {r.label}
              </span>
              <span role="cell" className={cn('truncate tabular', r.changed && r.before !== null && 'text-muted line-through decoration-1')}>
                {r.before ?? '—'}
              </span>
              <ArrowRight className={cn('size-3.5', r.changed ? 'text-accent' : 'text-subtle')} aria-hidden />
              <span role="cell" className={cn('truncate tabular', r.changed && 'font-semibold')}>
                {r.after ?? 'Removed'}
              </span>
            </div>
          ))}
        </div>
      ) : null}

      <div className="mt-3 flex flex-wrap items-center gap-2">
        {readOnly ? null : p.status === 'pending' ? (
          <>
            <Button size="sm" disabled={busy} onClick={() => onAction('apply')}>
              <Check /> Apply
            </Button>
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => onAction('dismiss')}>
              <Xmark /> Dismiss
            </Button>
          </>
        ) : p.undoable ? (
          <Button size="sm" variant="secondary" disabled={busy} onClick={() => onAction('undo')}>
            <Undo /> Undo
          </Button>
        ) : null}
        <span className="ml-auto text-[11px] text-subtle">{p.source === 'mcp' ? p.source_label : 'Ion'}</span>
      </div>
      {error ? <div className="mt-2 text-xs text-danger">{error}</div> : null}
    </div>
  )
}
