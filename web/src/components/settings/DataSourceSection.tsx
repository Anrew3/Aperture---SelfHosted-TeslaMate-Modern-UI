import { Refresh } from 'iconoir-react'
import { useDataSource, useMirrorStatus, useSyncMirror } from '@/api/queries'
import type { MirrorStatus } from '@/api/types'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorState } from '@/components/ui/states'
import { EditOnly } from '@/components/common/ViewOnly'
import { dateTime, relative } from '@/lib/format'
import { AUTH_LABEL, MIRROR_DOCS_URL, SOURCE_LABEL, ofLine, percent, reachLine } from '@/lib/mirror'
import { cn } from '@/lib/utils'
import { BlockedNotice, MaskedKey, SettingsGroup, SettingsRow } from './ios'

const TONE = { ok: 'text-ok', danger: 'text-danger', muted: 'text-muted' } as const

function Footer() {
  return (
    <>
      Set on the server with APERTURE_SOURCE and APERTURE_TMAPI_*; read-only here.{' '}
      <a href={MIRROR_DOCS_URL} target="_blank" rel="noopener noreferrer" className="text-link hover:underline">
        Setup guide
      </a>
    </>
  )
}

/** Settings → Data source: where Aperture's data comes from, and the TeslaMateApi mirror's status. */
export function DataSourceSection() {
  const source = useDataSource()
  const q = useMirrorStatus(source === 'teslamateapi')
  if (source === undefined)
    return (
      <SettingsGroup>
        <div className="p-4">
          <Skeleton className="h-12" />
        </div>
      </SettingsGroup>
    )
  if (source === 'teslamate')
    return (
      <div data-data-source="teslamate" className="space-y-7">
        <SettingsGroup footer={<Footer />}>
          <SettingsRow sid="source.mode" label="Source" hint="Aperture reads TeslaMate’s database and live MQTT updates directly.">
            <span className="text-[15px] text-muted">{SOURCE_LABEL.teslamate}</span>
          </SettingsRow>
        </SettingsGroup>
      </div>
    )
  if (q.isError)
    return (
      <SettingsGroup>
        <div className="p-4">
          <ErrorState error={q.error} onRetry={() => q.refetch()} />
        </div>
      </SettingsGroup>
    )
  if (!q.data)
    return (
      <SettingsGroup>
        <div className="space-y-3 p-4">
          <Skeleton className="h-24" />
          <Skeleton className="h-32" />
        </div>
      </SettingsGroup>
    )
  return <MirrorBody s={q.data} />
}

function MirrorBody({ s }: { s: MirrorStatus }) {
  const sync = useSyncMirror()
  const reach = reachLine(s)
  const c = s.counts
  const busy = s.syncing || sync.isPending
  return (
    <div data-data-source="teslamateapi" className="space-y-7">
      <SettingsGroup footer={<Footer />}>
        <SettingsRow sid="source.mode" label="Source" hint="Aperture keeps its own copy of your data, read from your TeslaMateApi.">
          <span className="text-[15px] text-muted">{SOURCE_LABEL.teslamateapi}</span>
        </SettingsRow>
      </SettingsGroup>

      <SettingsGroup title="TeslaMateApi">
        {s.blocked_reason ? <BlockedNotice label="Sync is paused">{s.blocked_reason}.</BlockedNotice> : null}
        <SettingsRow sid="source.host" label="Host">
          <span className="break-all font-mono text-[13px] text-muted">{s.host ?? '—'}</span>
        </SettingsRow>
        <SettingsRow label="Sign-in">
          <span className="text-[15px] text-muted">{s.auth ? AUTH_LABEL[s.auth] : '—'}</span>
        </SettingsRow>
        <SettingsRow label={s.auth === 'bearer' ? 'Token' : 'Password'}>
          <MaskedKey last4={s.token_last4} />
        </SettingsRow>
        <SettingsRow label="Connection">
          <span className={cn('text-[15px]', TONE[reach.tone])} data-mirror-reach>
            {reach.text}
          </span>
        </SettingsRow>
      </SettingsGroup>

      <SettingsGroup title="Sync" footer="Aperture checks for new drives and charges every 5 minutes.">
        <SettingsRow sid="source.status" label="Last sync" hint={s.last_sync_at ? dateTime(s.last_sync_at) : undefined}>
          <span className="text-[15px] text-muted">{s.syncing ? 'Syncing…' : s.last_sync_at ? relative(s.last_sync_at) : 'Not yet'}</span>
        </SettingsRow>
        {s.last_success_at && s.last_success_at !== s.last_sync_at ? (
          <SettingsRow label="Last successful sync">
            <span className="text-[15px] text-muted">{relative(s.last_success_at)}</span>
          </SettingsRow>
        ) : null}
        {s.last_error ? (
          <SettingsRow label="Last error" stack>
            <span className="text-[13px] text-danger" data-mirror-error>
              {s.last_error}
            </span>
          </SettingsRow>
        ) : null}
        <EditOnly>
          <SettingsRow sid="source.sync" label="Sync now" hint={sync.isError ? <span className="text-danger">{(sync.error as Error).message}</span> : undefined}>
            <Button size="sm" variant="secondary" disabled={busy || !!s.blocked_reason} onClick={() => sync.mutate()} data-mirror-sync>
              <Refresh className={s.syncing ? 'animate-spin' : undefined} /> Sync now
            </Button>
          </SettingsRow>
        </EditOnly>
      </SettingsGroup>

      <SettingsGroup
        title="History import"
        footer={
          s.backfill_complete
            ? 'Every drive has its route and every charge its curve.'
            : 'Routes and charge curves are fetched a few at a time, up to 300 per sync. Until then, older drives show without a map.'
        }
      >
        <Progress sid="source.backfill" label="Drives with route" done={c.drives_with_path} total={c.drives} />
        <Progress label="Charges with charge curve" done={c.charges_with_curve} total={c.charges} />
      </SettingsGroup>
    </div>
  )
}

function Progress({ label, done, total, sid }: { label: string; done: number; total: number; sid?: string }) {
  const p = percent(done, total)
  return (
    <SettingsRow sid={sid} label={label} hint={<span className="tabular">{ofLine(done, total)}</span>}>
      <div className="flex items-center gap-3">
        <div className="h-1 w-28 overflow-hidden rounded-full bg-sunken" role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={p}>
          <div className="h-full rounded-full bg-fg transition-[width] duration-500" style={{ width: `${p}%` }} />
        </div>
        <span className="w-10 text-right text-[13px] tabular text-muted">{p}%</span>
      </div>
    </SettingsRow>
  )
}
