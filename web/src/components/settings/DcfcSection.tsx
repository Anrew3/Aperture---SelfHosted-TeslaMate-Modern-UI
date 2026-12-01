import { useState } from 'react'
import { KeyRound, RefreshCw } from 'lucide-react'
import { useDcfc, useDcfcStatus, useSyncDcfc, useTestDcfc, useUpdateDcfc } from '@/api/queries'
import type { DcfcMode } from '@/api/types'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Segmented } from '@/components/ui/segmented'
import { Switch } from '@/components/ui/switch'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorState } from '@/components/ui/states'
import { DcfcAttribution } from '@/components/charging/PriceSuggestion'
import { keyReadOnlyReason, keySourceLabel, maskedKey, statusLine, validateKeyInput } from '@/lib/dcfc'

function Row({ label, hint, children }: { label: string; hint?: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-2 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-6">
      <div className="min-w-0">
        <div className="text-sm font-medium">{label}</div>
        {hint ? <div className="text-xs text-subtle">{hint}</div> : null}
      </div>
      <div className="min-w-0 sm:max-w-[60%] sm:shrink-0">{children}</div>
    </div>
  )
}

/** Settings → "Charging prices · DCFC Tracker". The key is write-only: only ••••last4 is ever shown. */
export function DcfcSection() {
  const q = useDcfc()
  const status = useDcfcStatus(!!q.data)
  const update = useUpdateDcfc()
  const test = useTestDcfc()
  const sync = useSyncDcfc()
  const [key, setKey] = useState('')
  const [editing, setEditing] = useState(false)
  const [touched, setTouched] = useState(false)
  const s = q.data
  const keyError = touched ? validateKeyInput(key) : null
  const readOnly = s ? keyReadOnlyReason(s) : null
  const showInput = s && !readOnly && (!s.key.configured || editing)

  const saveKey = () => {
    setTouched(true)
    if (validateKeyInput(key)) return
    update.mutate(
      { api_key: key.trim() },
      {
        onSuccess: () => {
          setKey('')
          setTouched(false)
          setEditing(false)
          test.reset()
        },
      },
    )
  }

  return (
    <Card data-reveal data-dcfc id="dcfc">
      <CardHeader
        eyebrow="Integrations"
        title="Charging prices · DCFC Tracker"
        subtitle="When a DC fast-charging session has no price from TeslaMate or a geofence, look it up with DCFC Tracker."
        action={update.isPending ? <Badge>Saving…</Badge> : null}
      />
      <CardBody className="divide-y divide-line pt-1">
        {q.isError ? (
          <ErrorState error={q.error} onRetry={() => q.refetch()} />
        ) : !s ? (
          <div className="space-y-3 py-3">
            <Skeleton className="h-10" />
            <Skeleton className="h-10" />
            <Skeleton className="h-10" />
          </div>
        ) : (
          <>
            <Row
              label="API key"
              hint={
                s.key.configured ? (
                  keySourceLabel(s.key)
                ) : (
                  <>
                    Your own Pro key from{' '}
                    <a href="https://dcfctracker.com/developers" target="_blank" rel="noopener noreferrer" className="text-link hover:underline">
                      dcfctracker.com/developers
                    </a>
                  </>
                )
              }
            >
              {showInput ? (
                <form
                  className="flex w-full flex-col gap-2 sm:w-[340px]"
                  onSubmit={(e) => {
                    e.preventDefault()
                    saveKey()
                  }}
                >
                  <div className="flex gap-2">
                    <Input
                      type="password"
                      autoComplete="off"
                      spellCheck={false}
                      aria-label="DCFC Tracker API key"
                      placeholder="dcfc_…"
                      value={key}
                      onChange={(e) => setKey(e.target.value)}
                      onBlur={() => key && setTouched(true)}
                      aria-invalid={!!keyError}
                      className="h-9 font-mono text-sm"
                    />
                    <Button type="submit" size="md" disabled={update.isPending || !key.trim()}>
                      Save
                    </Button>
                  </div>
                  {keyError ? <div className="text-xs text-danger">{keyError}</div> : null}
                  {s.key.configured ? (
                    <button type="button" className="self-start text-xs text-link hover:underline" onClick={() => setEditing(false)}>
                      Cancel
                    </button>
                  ) : null}
                </form>
              ) : s.key.configured ? (
                <div className="flex flex-wrap items-center gap-2">
                  <span className="inline-flex h-9 items-center gap-2 rounded-[10px] bg-inset px-3 font-mono text-sm tracking-wider">
                    <KeyRound className="size-3.5 text-muted" />
                    {maskedKey(s.key.last4)}
                  </span>
                  {s.key.source === 'env' ? <Badge tone="neutral">Set via environment</Badge> : null}
                  {!readOnly ? (
                    <>
                      <Button size="sm" variant="ghost" onClick={() => setEditing(true)}>
                        Replace
                      </Button>
                      <Button size="sm" variant="ghost" className="text-danger" onClick={() => update.mutate({ clear_key: true })}>
                        Remove
                      </Button>
                    </>
                  ) : null}
                </div>
              ) : null}
              {readOnly && !(s.key.source === 'env') ? <div className="max-w-[340px] text-xs text-warn">{readOnly}</div> : null}
            </Row>

            <Row
              label="Test key"
              hint={
                test.data
                  ? `${test.data.plan.toUpperCase()} plan · ${test.data.remaining.toLocaleString('en-US')} of ${test.data.limit.toLocaleString('en-US')} requests left today`
                  : 'Checks the key with DCFC Tracker’s usage endpoint (free)'
              }
            >
              <div className="flex items-center gap-2">
                {test.isSuccess ? <Badge tone="ok">Key works</Badge> : null}
                {test.isError ? <span className="text-xs text-danger">{(test.error as Error).message}</span> : null}
                <Button size="sm" variant="secondary" disabled={!s.key.configured || test.isPending} onClick={() => test.mutate()}>
                  {test.isPending ? 'Testing…' : 'Test key'}
                </Button>
              </div>
            </Row>

            <Row label="Look up prices" hint="Runs in the background for new DC sessions without a price">
              <Switch aria-label="Look up prices" checked={s.enabled} onCheckedChange={(v) => update.mutate({ enabled: v })} />
            </Row>

            <Row
              label="When a price is found"
              hint={
                !s.auto_available
                  ? `Auto needs USD as the app currency (now ${s.currency}) or ECB exchange rates (Settings → Insights); prices are only recommended.`
                  : s.mode === 'auto'
                    ? s.fx_enabled && s.currency.toUpperCase() !== 'USD'
                      ? `The USD price is converted to ${s.currency} at the ECB rate of the session day and written to the session; you can undo it.`
                      : 'The price is written to the session; you can undo it.'
                    : 'You accept or reject each recommended price.'
              }
            >
              <Segmented<DcfcMode>
                size="sm"
                ariaLabel="Price mode"
                value={s.mode}
                onChange={(v) => update.mutate({ mode: v })}
                options={[
                  { value: 'suggest', label: 'Recommended — confirm price' },
                  { value: 'auto', label: 'Auto' },
                ]}
              />
            </Row>

            <Row label="Tesla member rate" hint="Use the Tesla-vehicle rate at Superchargers when DCFC Tracker lists one">
              <Switch aria-label="Tesla member rate" checked={s.use_member_rate} onCheckedChange={(v) => update.mutate({ use_member_rate: v })} />
            </Row>

            <div className="flex flex-col gap-3 pt-4 sm:flex-row sm:items-center sm:justify-between">
              <div className="min-w-0">
                <div className="text-xs text-muted">{statusLine(status.data)}</div>
                {status.data?.last_error ? <div className="text-xs text-danger">{status.data.last_error}</div> : null}
                <DcfcAttribution className="text-xs text-subtle" />
              </div>
              <Button
                size="sm"
                variant="secondary"
                className="self-start sm:self-auto"
                disabled={!s.key.configured || sync.isPending || status.data?.running}
                onClick={() => sync.mutate()}
              >
                <RefreshCw className={status.data?.running ? 'animate-spin' : undefined} /> Sync now
              </Button>
            </div>
            {update.isError ? <div className="pt-2 text-xs text-danger">{(update.error as Error).message}</div> : null}
          </>
        )}
      </CardBody>
    </Card>
  )
}
