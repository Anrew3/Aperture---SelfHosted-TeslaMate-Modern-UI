import * as maplibregl from 'maplibre-gl'

/** Glowing dot + heading cone marker (DOM element, CSS animated). */
export function createCarMarkerElement(): HTMLDivElement {
  const el = document.createElement('div')
  el.className = 'ap-car-marker'
  el.innerHTML = `<div class="ap-car-cone"></div><div class="ap-car-halo"></div><div class="ap-car-dot"></div>`
  return el
}

export function updateCarMarker(m: maplibregl.Marker, lng: number, lat: number, heading: number | null) {
  m.setLngLat([lng, lat])
  const cone = m.getElement().querySelector<HTMLElement>('.ap-car-cone')
  if (cone) {
    cone.style.display = heading == null ? 'none' : ''
    cone.style.transform = `translate(-50%, -100%) rotate(${heading ?? 0}deg)`
  }
}
