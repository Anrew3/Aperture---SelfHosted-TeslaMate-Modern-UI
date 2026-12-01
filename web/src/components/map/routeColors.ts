/** Power (kW) → RGBA. Consumption: pale → UniFi blue → deep blue. Regen: green. */
export function powerColor(kw: number | null, dark: boolean): [number, number, number, number] {
  if (kw == null) return dark ? [113, 113, 122, 220] : [156, 163, 175, 220]
  // Only meaningful regen is green; light coasting reads as low consumption.
  if (kw < -5) return [22, 163, 74, 240]
  const t = Math.min(1, Math.max(0, kw) / 120)
  const stops: [number, number, number][] = dark
    ? [[125, 180, 255], [47, 136, 255], [29, 78, 216]]
    : [[147, 192, 255], [0, 111, 255], [23, 37, 140]]
  const x = t * 2
  const i = Math.min(1, Math.floor(x))
  const k = x - i
  const a = stops[i]
  const b = stops[i + 1]
  return [Math.round(a[0] + (b[0] - a[0]) * k), Math.round(a[1] + (b[1] - a[1]) * k), Math.round(a[2] + (b[2] - a[2]) * k), 240]
}
