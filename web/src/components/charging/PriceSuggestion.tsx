import { Check, Undo, Xmark } from 'iconoir-react'
import { usePriceSuggestion, usePriceSuggestionAction } from '@/api/queries'
import type { ChargeSummary } from '@/api/types'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { DCFC_CURRENCY, DCFC_URL, fxLine, rateLabel, recommendedChip, statusLabel } from '@/lib/dcfc'
import { money, shortDate } from '@/lib/format'
import { useViewOnly } from '@/components/common/ViewOnly'

/** "Recommended $x.xx" chip for the charging list (pending suggestions only). */
export function RecommendedChip({ c }: { c: Pick<ChargeSummary, 'cost' | 'price_suggestion'> }) {
  const label = recommendedChip(c)
  if (!label) return null
  return (
    <span
      className="inline-flex items-center whitespace-nowrap rounded-full bg-accent/10 px-2 py-0.5 text-[11px] font-medium text-accent"
      title={c.price_suggestion ? `${c.price_suggestion.station_name} · DCFC Tracker` : undefined}
    >
      {label}
    </span>
  )
}

/** "Prices from DCFC Tracker" with an outbound link (no fetches). */
export function DcfcAttribution({ href = DCFC_URL, className }: { href?: string | null; className?: string }) {
  return (
    <span className={className ?? 'text-xs text-subtle'}>
      Prices from{' '}
      <a href={href ?? DCFC_URL} target="_blank" rel="noopener noreferrer" className="text-link hover:underline">
        DCFC Tracker
      </a>
    </span>
  )
}

function Fact({ label, value }: { label: string; value: React.ReactNode }) {
  return (
    <div className="min-w-0 rounded-lg bg-inset px-3 py-2.5">
      <div className="text-[11px] text-subtle">{label}</div>
      <div className="mt-0.5 truncate text-sm font-medium tabular">{value}</div>
    </div>
  )
}

/** Session detail tile: the DCFC Tracker suggestion with Accept / Reject / Undo. */
export function SuggestionTile({ c, currency }: { c: ChargeSummary; currency: string }) {
  const has = c.price_suggestion != null
  const q = usePriceSuggestion(c.id, has)
  const m = usePriceSuggestionAction(c.id)
  const viewOnly = useViewOnly()
  if (!has) return null
  const s = q.data
  const status = s?.status ?? c.price_suggestion!.status
  // View-only mode: the suggestion is shown without Accept / Reject / Undo.
  const canAccept = !viewOnly && (status === 'pending' || status === 'rejected' || status === 'undone') && c.cost == null
  const canReject = !viewOnly && (status === 'pending' || status === 'undone')
  const canUndo = !viewOnly && (status === 'auto' || status === 'accepted')
  const fx = s?.converted ?? c.price_suggestion!.converted
  return (

    <Card data-reveal className="flex flex-col">
      <CardHeader
        eyebrow="Recommended price"
        title={fx ? money(fx.cost, fx.currency) : money(s?.cost ?? c.price_suggestion!.cost, DCFC_CURRENCY)}
        subtitle={s ? `${rateLabel(s.rate, s.unit)}${s.session_fee ? ` + ${money(s.session_fee, DCFC_CURRENCY)} fee` : ''}` : undefined}
        action={<Badge tone={status === 'pending' ? 'accent' : status === 'rejected' || status === 'undone' ? 'neutral' : 'ok'}>{statusLabel(status)}</Badge>}
      />
      <CardBody className="flex flex-1 flex-col gap-4">
        {s ? (
          <div className="grid grid-cols-2 gap-2">
            <div className="col-span-2">
              <Fact label="Station" value={s.station_name} />
            </div>
            <Fact label="Network" value={s.network ?? '—'} />
            <Fact label="Distance" value={`${Math.round(s.distance_m)} m`} />
            <Fact label="Rate" value={`${rateLabel(s.rate, s.unit)}${s.member_rate ? ' · member' : ''}`} />
            <Fact label="Price date" value={s.price_captured_at ? shortDate(s.price_captured_at) : 'Current price'} />
          </div>
        ) : q.isError ? (
          <div className="text-xs text-danger">{(q.error as Error).message}</div>
        ) : (
          <Skeleton className="h-[132px]" />
        )}
        {fx ? (
          <div className="text-xs text-muted">
            {money(s?.cost ?? c.price_suggestion!.cost, DCFC_CURRENCY)}, {fxLine(fx)}.
          </div>
        ) : currency.toUpperCase() !== DCFC_CURRENCY ? (
          <div className="text-xs text-muted">
            DCFC Tracker prices are in US dollars; your currency is {currency}. Turn on ECB exchange rates in Settings → Insights to convert them.
          </div>
        ) : null}
        {status === 'pending' && c.cost != null ? (
          <div className="text-xs text-muted">This session already has a cost, so the suggestion is not applied.</div>
        ) : null}
        {m.isError ? <div className="text-xs text-danger">{(m.error as Error).message}</div> : null}
        <div className="flex flex-wrap items-center gap-2">
          {canAccept ? (
            <Button size="sm" disabled={m.isPending} onClick={() => m.mutate('accept')}>
              <Check /> Accept
            </Button>
          ) : null}
          {canReject ? (
            <Button size="sm" variant="secondary" disabled={m.isPending} onClick={() => m.mutate('reject')}>
              <Xmark /> Reject
            </Button>
          ) : null}
          {canUndo ? (
            <Button size="sm" variant="secondary" disabled={m.isPending} onClick={() => m.mutate('undo')}>
              <Undo /> Undo
            </Button>
          ) : null}
          <DcfcAttribution href={s?.station_url} className="ml-auto text-xs text-subtle" />
        </div>
      </CardBody>
    </Card>
  )
}
