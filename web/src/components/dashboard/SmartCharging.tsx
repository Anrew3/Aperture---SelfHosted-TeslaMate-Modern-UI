import { useState } from 'react'
import { Brain, Calendar, Flash, Leaf, MapPin, Pause, Play, WarningTriangle } from 'iconoir-react'
import type { SmartCharge, SmartChargePatch, SmartChargePlan } from '@/api/types'
import { useCarControl, useSettings, useSmartCharge, useUpdateSmartCharge } from '@/api/queries'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/ui/dialog'
import { Switch } from '@/components/ui/switch'
import { useCommandFlow } from '@/components/control/CommandSheet'
import { useViewOnly } from '@/components/common/ViewOnly'
import { money } from '@/lib/format'
import { useNow } from '@/hooks/useNow'
import {
  KIND_BG,
  KIND_FILL,
  KIND_LABEL,
  POWER_SOURCE,
  automationLine,
  automationTone,
  dayTime,
  hasPlan,
  hm,
  positionSpans,
  showIndicator,
  windowLabel,
} from '@/lib/smartCharge'
import { cn } from '@/lib/utils'

/** Planned windows over the rate schedule, from now to departure. */
export function SmartTimeline({ plan, now }: { plan: SmartChargePlan; now: number }) {
  const from = Math.min(now, Date.parse(plan.computed_at))
  const to = Math.max(Date.parse(plan.departure), from + 60_000)
  const rates = positionSpans(plan.rates, from, to)
  const windows = positionSpans(plan.windows, from, to)
  const tz = plan.timezone
  return (
    <div data-smart-timeline>
      <div className="relative h-7 overflow-hidden rounded-lg bg-sunken" role="img" aria-label={`Charging plan: ${plan.windows.map((w) => `${windowLabel(w.start, w.end, tz)} ${KIND_LABEL[w.kind]}`).join(', ') || 'no charging needed'}`}>
        {rates.map(({ item, left, width }) => (
          <div key={`r${item.start}`} className={cn('absolute inset-y-0', KIND_BG[item.kind])} style={{ left: `${left}%`, width: `${width}%` }} />
        ))}
        {windows.map(({ item, left, width }) => (
          <div
            key={`w${item.start}`}
            data-window={item.kind}
            title={`${windowLabel(item.start, item.end, tz)} · ${KIND_LABEL[item.kind]}`}
            className={cn('absolute inset-y-1.5 rounded-[5px]', KIND_FILL[item.kind])}
            style={{ left: `${left}%`, width: `max(${width}%, 3px)` }}
          />
        ))}
      </div>
      <div className="mt-1.5 flex justify-between text-[11px] text-muted tabular">
        <span>Now {hm(from, tz)}</span>
        <span>Leave {dayTime(plan.departure, tz)}</span>
      </div>
      <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-[11px] text-muted" aria-hidden>
        {(['free', 'cheap', 'regular'] as const)
          .filter((k) => plan.rates.some((r) => r.kind === k))
          .map((k) => (
            <span key={k} className="inline-flex items-center gap-1.5">
              <span className={cn('size-2.5 rounded-[3px]', KIND_FILL[k])} /> {KIND_LABEL[k]}
            </span>
          ))}
      </div>
    </div>
  )
}

function Stat({ label, value, tone }: { label: string; value: string; tone?: 'ok' }) {
  return (
    <div className="min-w-0">
      <div className="text-[11px] font-medium uppercase tracking-wide text-subtle">{label}</div>
      <div className={cn('truncate text-[17px] font-semibold tabular', tone === 'ok' && 'text-ok')}>{value}</div>
    </div>
  )
}

/** Persistent indicator while automation is switched on, with the "Pause automation" kill control. */
export function SmartChargeIndicator({ data, onPause, busy, readOnly = false }: { data: SmartCharge; onPause: (paused: boolean) => void; busy?: boolean; readOnly?: boolean }) {
  if (!showIndicator(data)) return null
  const a = data.automation
  const paused = data.settings.paused
  const tone = automationTone(a)
  return (
    <div
      data-smart-indicator
      role="status"
      className={cn(
        'flex min-w-0 items-center gap-3 rounded-xl px-3 py-2.5 text-sm',
        tone === 'danger' ? 'bg-danger/10' : tone === 'warn' ? 'bg-warn/10' : paused ? 'bg-sunken' : 'bg-ok/10',
      )}
    >
      <span className="relative grid size-7 shrink-0 place-items-center rounded-full bg-elev">
        <Brain className={cn('size-4', tone === 'danger' ? 'text-danger' : tone === 'warn' ? 'text-warn' : paused ? 'text-muted' : 'text-ok')} />
        {!paused && tone === 'ok' ? <span className="absolute -right-0.5 -top-0.5 size-2 animate-pulse rounded-full bg-ok" /> : null}
      </span>
      <div className="min-w-0 flex-1">
        <div className="font-medium">{paused ? 'Automatic charging paused' : a.state === 'failed' ? 'Automatic charging stopped' : 'Automatic charging on'}</div>
        <div className="truncate text-xs text-muted">{paused ? 'No commands are sent until you resume' : automationLine(a, data.plan)}</div>
      </div>
      {readOnly ? null : <Button size="sm" variant="secondary" className="shrink-0" disabled={busy} onClick={() => onPause(!paused)} aria-label={paused ? 'Resume automation' : 'Pause automation'} data-pause>
        {paused ? <Play /> : <Pause />}
        {paused ? 'Resume' : (
          <>
            <span className="sm:hidden">Pause</span>
            <span className="hidden sm:inline">Pause automation</span>
          </>
        )}
      </Button>}
    </div>
  )
}

export interface SmartChargingViewProps {
  data: SmartCharge
  currency: string
  now: number
  /** car control enabled and `charge_start` allowlisted */
  canStartNow: boolean
  busy?: boolean
  onPatch: (p: SmartChargePatch) => void
  onChargeNow: () => void
  /** asks for confirmation before turning automation on */
  onRequestAutomation: () => void
}

/** Pure view of the "Smart charging" section (rendered by tests without a server). */
export function SmartChargingView({ data, currency, now, canStartNow, busy, onPatch, onChargeNow, onRequestAutomation }: SmartChargingViewProps) {
  const [showNow, setShowNow] = useState(false)
  const s = data.settings
  const a = data.automation
  const plan = hasPlan(data) ? data.plan : null
  const tz = plan?.timezone
  const automationOn = a.available && s.automation
  return (
    <div className="space-y-4" data-smart-charging>
      <div className="flex items-center justify-between gap-3">
        <label htmlFor="smart-enabled" className="text-sm">
          <span className="font-medium">Smart charging</span>
          <span className="block text-xs text-subtle">Charge in the free or cheapest hours before you leave</span>
        </label>
        <Switch id="smart-enabled" checked={s.enabled} disabled={busy} onCheckedChange={(v) => onPatch({ enabled: v })} />
      </div>

      {!s.enabled ? null : !plan ? (
        <div className="flex items-start gap-2 rounded-lg bg-elev px-3 py-2.5 text-sm text-muted" data-smart-status={data.status}>
          <MapPin className="mt-0.5 size-4 shrink-0" />
          <span>{data.reason ?? 'No plan yet.'}</span>
        </div>
      ) : (
        <>
          <div className="flex items-center gap-1.5 text-xs text-muted">
            <MapPin className="size-3.5" />
            <span>
              Using the schedule from <span className="font-medium text-fg">{plan.geofence.name}</span> · {plan.power_kw} kW ({POWER_SOURCE[plan.power_source]})
            </span>
          </div>

          <SmartTimeline plan={plan} now={now} />

          {data.status === 'ready' ? (
            <div className="text-sm text-muted">Already at {plan.target_soc}% — no charging needed before {dayTime(plan.departure, tz)}.</div>
          ) : (
            <>
              <div className="grid grid-cols-3 gap-3">
                <Stat label={plan.session_fee ? 'Est. cost incl. fee' : 'Est. cost'} value={money(plan.cost, currency)} />
                <Stat label="Saves" value={plan.savings > 0 ? money(plan.savings, currency) : '—'} tone={plan.savings > 0 ? 'ok' : undefined} />
                <Stat label="Ready" value={plan.ready_at ? dayTime(plan.ready_at, tz) : '—'} />
              </div>

              {plan.windows.length ? (
                <ul className="space-y-1 text-xs">
                  {plan.windows.map((w) => (
                    <li key={w.start} className="flex items-center gap-2">
                      <span className={cn('size-2 shrink-0 rounded-full', KIND_FILL[w.kind])} />
                      <span className="tabular">{windowLabel(w.start, w.end, tz)}</span>
                      <span className="text-subtle">
                        {KIND_LABEL[w.kind]} · {w.energy_kwh.toFixed(1)} kWh · {money(w.cost, currency)}
                      </span>
                    </li>
                  ))}
                </ul>
              ) : null}

              {!plan.meets_target ? (
                <div className="flex items-start gap-2 rounded-lg bg-warn/10 px-3 py-2.5 text-sm" data-smart-warning>
                  <WarningTriangle className="mt-0.5 size-4 shrink-0 text-warn" />
                  <div>
                    <div className="font-medium">
                      Won’t make it: {Math.floor(plan.soc_at_departure)}% of {plan.target_soc}% by {dayTime(plan.departure, tz)}
                    </div>
                    <div className="text-xs text-muted">Charging now and without breaks, it’s ready {dayTime(plan.earliest_ready_at, tz)} at the earliest.</div>
                  </div>
                </div>
              ) : null}

              {!(automationOn && !s.paused) ? (
                <div className="flex items-start gap-2 text-sm" data-smart-advice>
                  <Calendar className="mt-0.5 size-4 shrink-0 text-accent" />
                  <span>
                    <span className="font-medium">{plan.advice}</span>
                    {a.available ? null : <span className="block text-xs text-subtle">Advisory: start and stop charging from the car or the Tesla app.</span>}
                  </span>
                </div>
              ) : null}

              <div className="flex flex-wrap items-center gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => (canStartNow ? onChargeNow() : setShowNow((v) => !v))}
                  data-charge-now
                >
                  <Flash /> Charge now instead
                </Button>
                {plan.savings > 0 ? (
                  <span className="inline-flex items-center gap-1 text-xs text-ok">
                    <Leaf className="size-3.5" /> {money(plan.savings, currency)} less than charging now
                  </span>
                ) : null}
              </div>
              {showNow ? (
                <div className="rounded-lg bg-elev px-3 py-2.5 text-xs text-muted" data-charge-now-note>
                  Charging now: ready {dayTime(plan.earliest_ready_at, tz)}, about {money(plan.charge_now_cost, currency)}. Start it from the car or the Tesla app.
                </div>
              ) : null}
            </>
          )}

          {a.available ? (
            <div className="space-y-3 border-t border-line pt-4" data-smart-automation>
              <div className="flex items-center justify-between gap-3">
                <label htmlFor="smart-auto" className="text-sm">
                  <span className="font-medium">Automatically start/stop charging for this plan</span>
                  <span className="block text-xs text-subtle">Aperture sends charge start, stop and limit through car control while plugged in at {plan.geofence.name}</span>
                </label>
                <Switch
                  id="smart-auto"
                  checked={s.automation}
                  disabled={busy}
                  onCheckedChange={(v) => (v ? onRequestAutomation() : onPatch({ automation: false }))}
                />
              </div>
            </div>
          ) : null}
        </>
      )}
    </div>
  )
}

/** "Time to go → Departure → Smart charging", wired to the API. */
export function SmartChargingSection({ carId, carName }: { carId: number | undefined; carName?: string }) {
  const q = useSmartCharge(carId)
  const upd = useUpdateSmartCharge(carId)
  const settings = useSettings()
  const cc = useCarControl()
  const flow = useCommandFlow(carId, carName)
  const [confirm, setConfirm] = useState(false)
  const now = useNow(30_000)
  if (!q.data) return null
  const data = q.data
  const canStartNow = cc.enabled && cc.commands.includes('charge_start')
  return (
    <div className="space-y-3 rounded-lg bg-inset p-4">
      <SmartChargingView
        data={data}
        currency={settings.data?.app.currency ?? 'USD'}
        now={now}
        canStartNow={canStartNow}
        busy={upd.isPending}
        onPatch={(p) => upd.mutate(p)}
        onRequestAutomation={() => setConfirm(true)}
        onChargeNow={() => {
          // The scheduler would stop a charge outside the plan: pause it first.
          if (data.settings.automation && !data.settings.paused) upd.mutate({ paused: true })
          flow.request({ command: 'charge_start' })
        }}
      />
      {upd.isError ? <div className="text-xs text-danger">{(upd.error as Error).message}</div> : null}
      <ConfirmDialog
        open={confirm}
        onOpenChange={setConfirm}
        title="Charge automatically for this plan?"
        description={`While ${carName ?? 'the car'} is plugged in at ${data.plan?.geofence.name ?? 'this geofence'}, Aperture will send charge start, charge stop and the charge limit to the car at the planned times. Every command is logged; you can pause it any time.`}
        confirmLabel="Turn on"
        onConfirm={() => upd.mutate({ automation: true, confirm: true })}
      />
      {flow.sheet}
    </div>
  )
}

/** The indicator wired to the API (shown on both Time to go tabs). */
export function SmartChargeBanner({ carId }: { carId: number | undefined }) {
  const q = useSmartCharge(carId)
  const upd = useUpdateSmartCharge(carId)
  const viewOnly = useViewOnly()
  if (!q.data) return null
  return <SmartChargeIndicator data={q.data} busy={upd.isPending} onPause={(paused) => upd.mutate({ paused })} readOnly={viewOnly} />
}
