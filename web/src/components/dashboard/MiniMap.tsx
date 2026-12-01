import { useEffect, useMemo, useRef } from 'react'
import * as maplibregl from 'maplibre-gl'
import { PolygonLayer } from '@deck.gl/layers'
import { MapPin } from 'iconoir-react'
import type { Geofence, LiveState } from '@/api/types'
import { useGeofences } from '@/api/queries'
import { Card } from '@/components/ui/card'
import { MapView, circlePolygon, type MapHandle } from '@/components/map/MapView'
import { createCarMarkerElement, updateCarMarker } from '@/components/map/CarMarker'
import { EmptyState } from '@/components/ui/states'

export function MiniMap({ s }: { s: LiveState }) {
  const ref = useRef<MapHandle>(null)
  const marker = useRef<maplibregl.Marker | null>(null)
  const geofences = useGeofences()
  const has = s.latitude != null && s.longitude != null

  const layers = useMemo(
    () => [
      new PolygonLayer<Geofence>({
        id: 'mini-fences',
        data: geofences.data ?? [],
        getPolygon: (g) => circlePolygon(g.longitude, g.latitude, g.radius),
        getFillColor: [0, 111, 255, 20],
        getLineColor: [0, 111, 255, 140],
        lineWidthMinPixels: 1,
      }),
    ],
    [geofences.data],
  )

  useEffect(() => {
    const map = ref.current?.map
    if (!has || !map) return
    if (!marker.current) marker.current = new maplibregl.Marker({ element: createCarMarkerElement() }).setLngLat([s.longitude!, s.latitude!]).addTo(map)
    updateCarMarker(marker.current, s.longitude!, s.latitude!, s.heading)
    ref.current?.flyTo(s.longitude!, s.latitude!)
  }, [has, s.latitude, s.longitude, s.heading])

  useEffect(
    () => () => {
      marker.current?.remove()
      marker.current = null
    },
    [],
  )

  return (
    <Card className="relative h-72 overflow-hidden lg:h-full lg:min-h-72">
      {has ? (
        <MapView
          ref={ref}
          className="absolute inset-0"
          initialCenter={[s.longitude!, s.latitude!]}
          initialZoom={14}
          layers={layers}
          controls={false}
          onLoad={(map) => {
            marker.current?.remove()
            marker.current = new maplibregl.Marker({ element: createCarMarkerElement() }).setLngLat([s.longitude!, s.latitude!]).addTo(map)
            updateCarMarker(marker.current, s.longitude!, s.latitude!, s.heading)
          }}
        >
          <div className="absolute left-4 top-4 z-10 flex max-w-[70%] items-center gap-1.5 rounded-full bg-popover px-3 py-1.5 text-[13px] font-medium shadow-pop">
            <MapPin className="size-3.5 text-accent" />
            <span className="truncate">{s.geofence ?? 'Unknown location'}</span>
          </div>
        </MapView>
      ) : (
        <EmptyState icon={<MapPin />} title="No location yet" hint="The car hasn’t reported a position." />
      )}
    </Card>
  )
}
