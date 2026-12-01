import { useState } from 'react'
import { Link } from '@tanstack/react-router'
import { useUpdateVehicle, useUpdateVehicleSettings, useVehicle, useVehicleSettings } from '@/api/queries'
import { useApp } from '@/hooks/app'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorState } from '@/components/ui/states'
import { shortDate } from '@/lib/format'
import { validDeliveryDate } from '@/lib/vehicle'

function Row({ label, hint, children }: { label: string; hint?: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-2 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-6">
      <div className="min-w-0">
        <div className="text-sm font-medium">{label}</div>
        {hint ? <div className="text-xs text-subtle">{hint}</div> : null}
      </div>
      <div className="min-w-0 sm:shrink-0">{children}</div>
    </div>
  )
}

/** Settings → Vehicle: the two opt-in NHTSA lookups (both off by default) and the delivery date. */
export function VehicleSection() {
  const { carId } = useApp()
  const q = useVehicleSettings()
  const update = useUpdateVehicleSettings()
  const v = useVehicle(carId)
  const s = q.data
  return (
    <Card data-reveal id="vehicle" data-vehicle-settings>
      <CardHeader
        eyebrow="Vehicle"
        title="Vehicle profile"
        subtitle={
          <>
            Decoded on this server from the VIN.{' '}
            <Link to="/insights/vehicle" className="text-link">
              Open the profile
            </Link>
          </>
        }
        action={update.isPending ? <Badge>Saving…</Badge> : update.isSuccess ? <Badge tone="ok">Saved</Badge> : null}
      />
      <CardBody className="divide-y divide-line pt-1">
        {q.isError ? (
          <ErrorState error={q.error} onRetry={() => q.refetch()} />
        ) : !s ? (
          <div className="space-y-3 py-3">
            <Skeleton className="h-10" />
            <Skeleton className="h-10" />
          </div>
        ) : (
          <>
            <Row label="Decode VIN with NHTSA" hint="Sends your VIN to vpic.nhtsa.dot.gov once, to fill gaps and cross-check the offline decode. Off by default.">
              <Switch aria-label="Decode VIN with NHTSA" checked={s.nhtsa_vin_decode} onCheckedChange={(x) => update.mutate({ nhtsa_vin_decode: x })} />
            </Row>
            <Row label="Check recalls" hint="Sends make, model and year only (no VIN) to api.nhtsa.gov, at most once a day. Off by default.">
              <Switch aria-label="Check recalls" checked={s.nhtsa_recalls} onCheckedChange={(x) => update.mutate({ nhtsa_recalls: x })} />
            </Row>
            <DeliveryRow carId={carId} current={v.data?.delivery_override ?? null} teslamate={v.data?.warranty?.delivery_source === 'teslamate' ? v.data.warranty.delivery_date : null} />
            {update.isError ? <div className="pt-2 text-xs text-danger">{(update.error as Error).message}</div> : null}
          </>
        )}
      </CardBody>
    </Card>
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
    <Row label="Delivery date" hint={current ? 'Warranty starts on this date.' : teslamate ? `Using the first TeslaMate data (${shortDate(teslamate)}).` : 'Warranty start; defaults to the first TeslaMate data.'}>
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
    </Row>
  )
}
