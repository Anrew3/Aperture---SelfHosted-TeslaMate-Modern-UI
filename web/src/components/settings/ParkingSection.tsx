import { useGeofences, useParkingSettings, useUpdateParkingSettings } from '@/api/queries'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Switch } from '@/components/ui/switch'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorState } from '@/components/ui/states'

/** Settings → Parking: hide private places (home, work) from the parking heat map and top spots. */
export function ParkingSection() {
  const s = useParkingSettings()
  const g = useGeofences()
  const update = useUpdateParkingSettings()
  const hidden = new Set(s.data?.hidden_geofence_ids ?? [])
  const toggle = (id: number, on: boolean) => {
    const next = new Set(hidden)
    if (on) next.add(id)
    else next.delete(id)
    update.mutate({ hidden_geofence_ids: [...next].sort((a, b) => a - b) })
  }
  return (
    <Card data-reveal id="parking">
      <CardHeader
        eyebrow="Parking"
        title="Hide places from the heat map"
        subtitle="Stays inside these geofences are left out of the parking heat map and top spots. Find my car and the stay list still show them."
        action={update.isPending ? <Badge>Saving…</Badge> : update.isSuccess ? <Badge tone="ok">Saved</Badge> : null}
      />
      <CardBody className="divide-y divide-line pt-1">
        {s.isError || g.isError ? (
          <ErrorState error={s.error ?? g.error} onRetry={() => void (s.refetch(), g.refetch())} />
        ) : !s.data || !g.data ? (
          <div className="space-y-3 py-3">
            <Skeleton className="h-6 w-2/3" />
            <Skeleton className="h-6 w-1/2" />
          </div>
        ) : g.data.length ? (
          g.data.map((f) => (
            <label key={f.id} className="flex items-center justify-between gap-4 py-3">
              <span className="min-w-0 truncate text-sm font-medium">{f.name}</span>
              <Switch checked={hidden.has(f.id)} onCheckedChange={(on) => toggle(f.id, on)} aria-label={`Hide ${f.name} from the parking heat map`} />
            </label>
          ))
        ) : (
          <div className="py-3 text-sm text-muted">No geofences yet. Add Home or Work under Geofences to hide them here.</div>
        )}
      </CardBody>
    </Card>
  )
}
