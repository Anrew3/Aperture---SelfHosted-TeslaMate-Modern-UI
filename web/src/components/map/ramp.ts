/** Sequential single-hue ramp (low → high): pale blue → UniFi blue → deep navy. */
export const RAMP: [number, number, number][] = [
  [191, 219, 254],
  [96, 165, 250],
  [0, 111, 255],
  [29, 78, 216],
  [23, 37, 84],
]
export function ramp(t: number): [number, number, number] {
  const x = Math.max(0, Math.min(1, t)) * (RAMP.length - 1)
  const i = Math.min(RAMP.length - 2, Math.floor(x))
  const k = x - i
  const a = RAMP[i]
  const b = RAMP[i + 1]
  return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k].map(Math.round) as [number, number, number]
}
export const RAMP_CSS = `linear-gradient(90deg, ${RAMP.map((c) => `rgb(${c.join(',')})`).join(',')})`
