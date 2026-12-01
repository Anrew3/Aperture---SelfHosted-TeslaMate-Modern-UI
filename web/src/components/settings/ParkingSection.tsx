import { useGeofences, useParkingSettings, useUpdateParkingSettings } from '@/api/queries'
import { Switch } from '@/components/ui/switch'
import { Skeleton } from '@/components/ui/skeleton'
import { SaveState, SettingsGroup } from './ios'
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
    <SettingsGroup
      id="parking"
      data-setting="places.parking"
      title="Hide places from the parking heat map"
      action={<SaveState pending={update.isPending} success={update.isSuccess} />}
      footer="Stays inside these geofences are left out of the parking heat map and top spots. The stay list still shows them."
    >
        {s.isError || g.isError ? (
          <div className="p-4">
            <ErrorState error={s.error ?? g.error} onRetry={() => void (s.refetch(), g.refetch())} />
          </div>
        ) : !s.data || !g.data ? (
          <div className="space-y-3 px-4 py-3">
            <Skeleton className="h-6 w-2/3" />
            <Skeleton className="h-6 w-1/2" />
          </div>
        ) : g.data.length ? (
          g.data.map((f) => (
            <label key={f.id} className="flex min-h-[48px] items-center justify-between gap-4 px-4 py-2.5">
              <span className="min-w-0 truncate text-[15px] font-medium">{f.name}</span>
              <Switch checked={hidden.has(f.id)} onCheckedChange={(on) => toggle(f.id, on)} aria-label={`Hide ${f.name} from the parking heat map`} />
            </label>
          ))
        ) : (
          <div className="px-4 py-3 text-sm text-muted">No geofences yet. Add Home or Work under Geofences to hide them here.</div>
        )}
    </SettingsGroup>
  )
}
