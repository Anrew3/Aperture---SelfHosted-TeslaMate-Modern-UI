import { Eye } from 'lucide-react'
import { useCarControl, useCommandLog } from '@/api/queries'
import type { CarCommandName, CommandLogEntry } from '@/api/types'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorState } from '@/components/ui/states'
import { LABELS, LOG_TONE, logParams } from '@/lib/carControl'
import { dateTime } from '@/lib/format'

/** Settings: a subtle read-only note when car control is off; status + audit log when on. */
export function CarControlSection() {
  const cc = useCarControl()
  if (!cc.loaded) return null
  if (!cc.enabled) return <ReadOnlyNote reason={cc.reason} />
  return <CarControlCard commands={cc.commands} />
}

export function ReadOnlyNote({ reason }: { reason: string | null }) {
  return (
    <div data-reveal data-readonly className="flex items-start gap-3 px-1 text-sm text-muted">
      <Eye className="mt-0.5 size-4 shrink-0 text-subtle" />
      <div>
        <span className="font-medium text-fg/80">Read-only mode.</span> Aperture only reads data from TeslaMate and cannot control the car
        {reason ? <span className="text-subtle"> ({reason})</span> : null}.
      </div>
    </div>
  )
}

function CarControlCard({ commands }: { commands: CarCommandName[] }) {
  const log = useCommandLog(true)
  return (
    <Card data-reveal data-car-control>
      <CardHeader
        eyebrow="Car control"
        title="Commands & audit log"
        subtitle="Sent through TeslaMateApi after you confirm. Every attempt is recorded."
        action={<Badge tone="accent">Enabled</Badge>}
      />
      <CardBody className="space-y-5 pt-3">
        <div>
          <div className="mb-2 text-xs font-medium text-muted">Allowed commands</div>
          <div className="flex flex-wrap gap-1.5">
            {commands.map((c) => (
              <Badge key={c}>{LABELS[c] ?? c}</Badge>
            ))}
          </div>
        </div>
        <div>
          <div className="mb-2 text-xs font-medium text-muted">Recent commands</div>
          {log.isError ? (
            <ErrorState error={log.error} onRetry={() => log.refetch()} />
          ) : !log.data ? (
            <div className="space-y-2">
              <Skeleton className="h-10" />
              <Skeleton className="h-10" />
            </div>
          ) : log.data.length === 0 ? (
            <div className="rounded-lg bg-inset px-4 py-3 text-sm text-muted">No commands sent yet.</div>
          ) : (
            <ul className="divide-y divide-line rounded-lg bg-inset">
              {log.data.map((e) => (
                <LogRow key={e.id} e={e} />
              ))}
            </ul>
          )}
        </div>
      </CardBody>
    </Card>
  )
}

function LogRow({ e }: { e: CommandLogEntry }) {
  const p = logParams(e)
  return (
    <li className="flex items-center gap-3 px-4 py-2.5 text-sm">
      <div className="min-w-0 flex-1">
        <div className="truncate font-medium">
          {LABELS[e.command] ?? e.command}
          {p ? <span className="font-normal text-muted"> · {p}</span> : null}
        </div>
        <div className="truncate text-xs text-subtle">
          {dateTime(e.at)} · {e.user ?? 'local'}
          {e.via !== 'ui' ? ` · via ${e.via}` : ''}
          {e.detail ? ` · ${e.detail.replace(/_/g, ' ')}` : ''}
        </div>
      </div>
      <Badge tone={LOG_TONE[e.result]}>{e.result}</Badge>
    </li>
  )
}
