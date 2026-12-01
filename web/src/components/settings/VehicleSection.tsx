import { useState } from 'react'
import { useUpdateVehicle, useUpdateVehicleSettings, useVehicle, useVehicleSettings } from '@/api/queries'
import { useApp } from '@/hooks/app'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { ErrorState } from '@/components/ui/states'
import { shortDate } from '@/lib/format'
import { validDeliveryDate } from '@/lib/vehicle'
import { BlockedNotice, BlockedPill, LoadingRows, NavRow, SaveState, SettingsGroup, SettingsRow, shows, type Part } from './ios'
import { useBlockedLabel } from './useBlocked'

/** Settings → Vehicle: profile link, delivery date (warranty), recalls; VIN decode behind Advanced. NHTSA is opt-in. */
export function VehicleSection({ part = 'all' }: { part?: Part }) {
  const { carId, car } = useApp()
  const q = useVehicleSettings()
  const update = useUpdateVehicleSettings()
  const v = useVehicle(carId)
  const blocked = useBlockedLabel('internet')
  const s = q.data
  const main = shows(part, false)
  const adv = shows(part, true)
  return (
    <>
      {main ? (
        <SettingsGroup footer="Decoded on this server from the VIN. The full VIN never leaves the backend unmasked.">
          <NavRow sid="vehicle.profile" to="/insights/vehicle" icon="car" label="Vehicle profile" detail={car?.name ?? 'Specs, battery, warranty'} />
        </SettingsGroup>
      ) : null}
      <SettingsGroup
        id="vehicle"
        data-vehicle-settings
        title={part === 'advanced' ? 'NHTSA' : 'Warranty & recalls'}
        action={blocked && (s?.nhtsa_recalls || s?.nhtsa_vin_decode) ? <BlockedPill label={blocked} /> : <SaveState pending={update.isPending} success={update.isSuccess} />}
        footer={
          part === 'advanced'
            ? 'Sends your VIN to vpic.nhtsa.dot.gov once, to fill gaps and cross-check the offline decode. Off by default.'
            : 'Recalls send make, model and year only (no VIN) to api.nhtsa.gov, at most once a day. Off by default.'
        }
      >
        {q.isError ? (
          <div className="p-4">
            <ErrorState error={q.error} onRetry={() => q.refetch()} />
          </div>
        ) : !s ? (
          <LoadingRows />
        ) : (
          <>
            {main ? (
              <DeliveryRow
                carId={carId}
                current={v.data?.delivery_override ?? null}
                teslamate={v.data?.warranty?.delivery_source === 'teslamate' ? v.data.warranty.delivery_date : null}
              />
            ) : null}
            {main ? (
              <SettingsRow sid="vehicle.recalls" label="Check recalls" hint={s.nhtsa_recalls && blocked ? blocked : 'NHTSA recall campaigns for your model and year'}>
                <Switch aria-label="Check recalls" checked={s.nhtsa_recalls} onCheckedChange={(x) => update.mutate({ nhtsa_recalls: x })} />
              </SettingsRow>
            ) : null}
            {adv ? <BlockedNotice label={part === 'advanced' ? blocked : null} /> : null}
            {adv ? (
              <SettingsRow sid="vehicle.vin-decode" label="Decode VIN with NHTSA" hint="Sends your VIN to vpic.nhtsa.dot.gov once. Off by default.">
                <Switch aria-label="Decode VIN with NHTSA" checked={s.nhtsa_vin_decode} onCheckedChange={(x) => update.mutate({ nhtsa_vin_decode: x })} />
              </SettingsRow>
            ) : null}
            {update.isError ? <div className="px-4 py-2 text-xs text-danger">{(update.error as Error).message}</div> : null}
          </>
        )}
      </SettingsGroup>
    </>
  )
}

function DeliveryRow({ carId, current, teslamate }: { carId: number | undefined; current: string | null; teslamate: string | null }) {
  const save = useUpdateVehicle(carId)
  const [draft, setDraft] = useState<string | null>(null)
  const shown = draft ?? current ?? ''
  const error = draft ? validDeliveryDate(draft) : null
  const commit = () => {
    if (draft == null || error) return
    save.mutate(draft === '' ? null : draft, { onSuccess: () => setDraft(null) })
  }
  return (
    <SettingsRow
      sid="vehicle.delivery"
      label="Delivery date"
      hint={current ? 'Warranty starts on this date.' : teslamate ? `Using the first TeslaMate data (${shortDate(teslamate)}).` : 'Warranty start; defaults to the first TeslaMate data.'}
    >
      <div className="flex flex-col items-start gap-1 sm:items-end">
        <div className="flex items-center gap-2">
          <Input
            type="date"
            aria-label="Delivery date"
            value={shown}
            aria-invalid={!!error}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={commit}
            onKeyDown={(e) => e.key === 'Enter' && commit()}
            className="h-9 w-40 tabular"
          />
          {current ? (
            <Button variant="secondary" size="sm" onClick={() => save.mutate(null, { onSuccess: () => setDraft(null) })}>
              Reset
            </Button>
          ) : null}
        </div>
        {error ? <div className="text-xs text-danger">{error}</div> : save.isError ? <div className="text-xs text-danger">{(save.error as Error).message}</div> : null}
      </div>
    </SettingsRow>
  )
}
