import { useState, type ReactNode } from 'react'
import { AirConditioner, BatteryCharging, EvPlug, LightBulb, Lock, LockSlash, Megaphone, SystemShut } from 'iconoir-react'
import type { CarCommandName, LiveState } from '@/api/types'
import { useCarControl } from '@/api/queries'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import { Switch } from '@/components/ui/switch'
import { AMPS_MAX, AMPS_MIN, CHARGE_LIMIT_MAX, CHARGE_LIMIT_MIN, type PendingCommand } from '@/lib/carControl'
import { fmt } from '@/lib/format'
import { useCommandFlow } from './CommandSheet'
import { useViewOnly } from '@/components/common/ViewOnly'

/** Overview tile; renders nothing unless car control is enabled on the server. */
export function ControlsTile({ state, carId, carName }: { state: LiveState | undefined; carId: number | undefined; carName?: string }) {
  const cc = useCarControl()
  // View-only mode: no command can be sent, so the tile is not shown.
  const viewOnly = useViewOnly()
  if (!cc.enabled || carId == null || viewOnly) return null
  return <ControlsCard commands={cc.commands} state={state} carId={carId} carName={carName} />
}

function ToggleRow({ icon, label, sub, checked, disabled, onChange, id }: { icon: ReactNode; label: string; sub?: ReactNode; checked: boolean; disabled?: boolean; onChange: (v: boolean) => void; id: string }) {
  return (
    <div className="flex items-center gap-3.5 py-3.5">
      <div className={`grid size-9 shrink-0 place-items-center rounded-full ${checked ? 'bg-accent/10 text-accent' : 'bg-sunken text-muted'} [&_svg]:size-[18px]`}>{icon}</div>
      <div className="min-w-0 flex-1">
        <label htmlFor={id} className="block text-[15px] font-medium">
          {label}
        </label>
        {sub ? <div className="truncate text-[13px] text-muted">{sub}</div> : null}
      </div>
      <Switch id={id} checked={checked} disabled={disabled} onCheckedChange={onChange} aria-label={label} />
    </div>
  )
}

function SliderRow({ label, value, min, max, unit, disabled, onCommit, hint }: { label: string; value: number; min: number; max: number; unit: string; disabled?: boolean; onCommit: (v: number) => void; hint?: string }) {
  const [draft, setDraft] = useState<number | null>(null)
  const shown = draft ?? value
  return (
    <div className="py-3.5">
      <div className="mb-2 flex items-baseline justify-between">
        <span className="text-[15px] font-medium">{label}</span>
        <span className="font-mono text-sm tabular">
          {shown}
          {unit}
        </span>
      </div>
      <Slider
        value={[shown]}
        min={min}
        max={max}
        step={1}
        disabled={disabled}
        aria-label={label}
        onValueChange={([v]) => setDraft(v)}
        onValueCommit={([v]) => {
          setDraft(null)
          if (v !== value) onCommit(v)
        }}
      />
      {hint ? <div className="mt-1.5 text-xs text-subtle">{hint}</div> : null}
    </div>
  )
}

export function ControlsCard({ commands, state: s, carId, carName }: { commands: CarCommandName[]; state: LiveState | undefined; carId: number; carName?: string }) {
  const { request, sheet, busy } = useCommandFlow(carId, carName)
  const can = (c: CarCommandName) => commands.includes(c)
  const ask = (p: PendingCommand) => request(p)
  if (commands.length === 0) return null

  const charging = s?.state === 'charging' || (s?.charger_power ?? 0) > 0
  const climateOn = !!s?.is_climate_on
  const locked = s?.locked !== false
  const asleep = s?.state === 'asleep' || s?.state === 'offline'
  const limit = s?.charge_limit_soc ?? 80
  const ampsMax = Math.min(AMPS_MAX, Math.max(AMPS_MIN, s?.charge_current_request_max ?? AMPS_MAX))
  const amps = Math.min(ampsMax, Math.max(AMPS_MIN, s?.charge_current_request ?? ampsMax))

  return (
    <Card data-controls className="h-full">
      <CardHeader
        eyebrow="Controls"
        title={carName ?? 'Your car'}
        subtitle="Every command asks you to confirm first."
        action={busy ? <Badge tone="accent">Sending…</Badge> : asleep ? <Badge>Asleep</Badge> : <Badge tone="ok">Online</Badge>}
      />
      <CardBody className="pt-2">
        <div className="grid gap-x-12 md:grid-cols-2">
          <div className="divide-y divide-line">
            {can('charge_start') || can('charge_stop') ? (
              <ToggleRow
                id="ctl-charge"
                icon={<BatteryCharging />}
                label="Charging"
                sub={charging ? `${fmt.kw(s?.charger_power ?? null)} · to ${limit}%` : s?.plugged_in ? 'Plugged in, not charging' : 'Not plugged in'}
                checked={charging}
                disabled={busy || (charging ? !can('charge_stop') : !can('charge_start'))}
                onChange={(v) => ask({ command: v ? 'charge_start' : 'charge_stop' })}
              />
            ) : null}
            {can('auto_conditioning_start') || can('auto_conditioning_stop') ? (
              <ToggleRow
                id="ctl-climate"
                icon={<AirConditioner />}
                label="Climate"
                sub={s?.inside_temp != null ? `Inside ${Math.round(s.inside_temp)}°C${climateOn ? ' · on' : ''}` : climateOn ? 'On' : 'Off'}
                checked={climateOn}
                disabled={busy || (climateOn ? !can('auto_conditioning_stop') : !can('auto_conditioning_start'))}
                onChange={(v) => ask({ command: v ? 'auto_conditioning_start' : 'auto_conditioning_stop' })}
              />
            ) : null}
            {can('door_lock') || can('door_unlock') ? (
              <ToggleRow
                id="ctl-lock"
                icon={locked ? <Lock /> : <LockSlash />}
                label="Locked"
                sub={locked ? 'Doors locked' : 'Unlocked'}
                checked={locked}
                disabled={busy || (locked ? !can('door_unlock') : !can('door_lock'))}
                onChange={(v) => ask({ command: v ? 'door_lock' : 'door_unlock' })}
              />
            ) : null}
            {can('charge_port_door_open') || can('charge_port_door_close') ? (
              <div className="flex items-center gap-3.5 py-3.5">
                <div className="grid size-9 shrink-0 place-items-center rounded-full bg-sunken text-muted [&_svg]:size-[18px]">
                  <EvPlug />
                </div>
                <div className="min-w-0 flex-1">
                  <div className="text-[15px] font-medium">Charge port</div>
                  <div className="text-[13px] text-muted">{s?.charge_port_door_open ? 'Open' : 'Closed'}</div>
                </div>
                {s?.charge_port_door_open ? (
                  can('charge_port_door_close') ? (
                    <Button size="sm" variant="secondary" disabled={busy} onClick={() => ask({ command: 'charge_port_door_close' })}>
                      Close
                    </Button>
                  ) : null
                ) : can('charge_port_door_open') ? (
                  <Button size="sm" variant="secondary" disabled={busy} onClick={() => ask({ command: 'charge_port_door_open' })}>
                    Open
                  </Button>
                ) : null}
              </div>
            ) : null}
          </div>
          <div>
            <div className="divide-y divide-line">
              {can('set_charge_limit') ? (
                <SliderRow
                  label="Charge limit"
                  value={Math.min(CHARGE_LIMIT_MAX, Math.max(CHARGE_LIMIT_MIN, limit))}
                  min={CHARGE_LIMIT_MIN}
                  max={CHARGE_LIMIT_MAX}
                  unit="%"
                  disabled={busy}
                  onCommit={(v) => ask({ command: 'set_charge_limit', params: { percent: v } })}
                />
              ) : null}
              {can('set_charging_amps') ? (
                <SliderRow
                  label="Charging current"
                  value={amps}
                  min={AMPS_MIN}
                  max={ampsMax}
                  unit=" A"
                  disabled={busy}
                  hint={`Up to ${ampsMax} A on this charger`}
                  onCommit={(v) => ask({ command: 'set_charging_amps', params: { charging_amps: v } })}
                />
              ) : null}
            </div>
            {can('wake_up') || can('flash_lights') || can('honk_horn') ? (
              <div className="mt-4 flex flex-wrap gap-2">
                {can('wake_up') ? (
                  <Button size="sm" variant="secondary" disabled={busy} onClick={() => ask({ command: 'wake_up' })}>
                    <SystemShut /> Wake
                  </Button>
                ) : null}
                {can('flash_lights') ? (
                  <Button size="sm" variant="secondary" disabled={busy} onClick={() => ask({ command: 'flash_lights' })}>
                    <LightBulb /> Flash
                  </Button>
                ) : null}
                {can('honk_horn') ? (
                  <Button size="sm" variant="secondary" disabled={busy} onClick={() => ask({ command: 'honk_horn' })}>
                    <Megaphone /> Honk
                  </Button>
                ) : null}
              </div>
            ) : null}
          </div>
        </div>
      </CardBody>
      {sheet}
    </Card>
  )
}
