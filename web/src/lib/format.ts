import { distance, distanceLabel, efficiency, effLabel, pressure, pressureLabel, speed, speedLabel, temperature, tempLabel, type Units } from './units'

const DASH = '—'

const nfCache = new Map<string, Intl.NumberFormat>()
function nf(opts: Intl.NumberFormatOptions, locale?: string): Intl.NumberFormat {
  const key = `${locale ?? ''}|${JSON.stringify(opts)}`
  let f = nfCache.get(key)
  if (!f) {
    try {
      f = new Intl.NumberFormat(locale, opts)
    } catch {
      // invalid currency code etc. — fall back to a plain number
      const { style: _s, currency: _c, ...rest } = opts
      f = new Intl.NumberFormat(locale, rest)
    }
    nfCache.set(key, f)
  }
  return f
}

export function num(v: number | null | undefined, digits = 0, locale?: string): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return DASH
  return nf({ maximumFractionDigits: digits, minimumFractionDigits: digits }, locale).format(v)
}

export function money(v: number | null | undefined, currency: string, opts: { digits?: number; locale?: string } = {}): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return DASH
  const digits = opts.digits
  return nf(
    { style: 'currency', currency, ...(digits !== undefined ? { minimumFractionDigits: digits, maximumFractionDigits: digits } : {}) },
    opts.locale,
  ).format(v)
}

/** Cost per energy unit, e.g. "$0.32/kWh" with 2–3 significant decimals. */
export function moneyPerKwh(v: number | null | undefined, currency: string, locale?: string): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return DASH
  return `${money(v, currency, { digits: v < 1 ? 3 : 2, locale })}/kWh`
}

export function currencySymbol(currency: string, locale?: string): string {
  try {
    const parts = new Intl.NumberFormat(locale, { style: 'currency', currency }).formatToParts(0)
    return parts.find((p) => p.type === 'currency')?.value ?? currency
  } catch {
    return currency
  }
}

export const fmt = {
  dist: (km: number | null | undefined, u: Units, digits = 0) =>
    km == null ? DASH : `${num(distance(km, u.length), digits)} ${distanceLabel(u.length)}`,
  speed: (kmh: number | null | undefined, u: Units) => (kmh == null ? DASH : `${num(speed(kmh, u.length))} ${speedLabel(u.length)}`),
  temp: (c: number | null | undefined, u: Units, digits = 1) => (c == null ? DASH : `${num(temperature(c, u.temp), digits)}${tempLabel(u.temp)}`),
  eff: (wh: number | null | undefined, u: Units) => (wh == null ? DASH : `${num(efficiency(wh, u.length))} ${effLabel(u.length)}`),
  pressure: (bar: number | null | undefined, u: Units) =>
    bar == null ? DASH : `${num(pressure(bar, u.length), u.length === 'mi' ? 0 : 1)} ${pressureLabel(u.length)}`,
  kwh: (v: number | null | undefined, digits = 1) => (v == null ? DASH : `${num(v, digits)} kWh`),
  kw: (v: number | null | undefined, digits = 0) => (v == null ? DASH : `${num(v, digits)} kW`),
  pct: (v: number | null | undefined, digits = 0) => (v == null ? DASH : `${num(v, digits)}%`),
  ratio: (v: number | null | undefined, digits = 0) => (v == null ? DASH : `${num(v * 100, digits)}%`),
}

/** "1 h 23 min", "45 min", "2 d 3 h". */
export function duration(minutes: number | null | undefined): string {
  if (minutes == null || !Number.isFinite(minutes)) return DASH
  const m = Math.max(0, Math.round(minutes))
  if (m < 60) return `${m} min`
  const h = Math.floor(m / 60)
  const rm = m % 60
  if (h < 24) return rm ? `${h} h ${rm} min` : `${h} h`
  const d = Math.floor(h / 24)
  const rh = h % 24
  return rh ? `${d} d ${rh} h` : `${d} d`
}

/** Countdown "1:05:09" / "4:09" from seconds. */
export function countdown(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds))
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const sec = s % 60
  const pad = (n: number) => String(n).padStart(2, '0')
  return h > 0 ? `${h}:${pad(m)}:${pad(sec)}` : `${m}:${pad(sec)}`
}

/** Human countdown without seconds: "42 min", "1 h 05 min". */
export function countdownHuman(seconds: number): string {
  const m = Math.max(0, Math.ceil(seconds / 60))
  if (seconds <= 0) return '0 min'
  if (m < 60) return `${m} min`
  const h = Math.floor(m / 60)
  return `${h} h ${String(m % 60).padStart(2, '0')} min`
}

export function clockTime(d: Date | string | number, locale?: string): string {
  return new Date(d).toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' })
}

export function dateTime(d: string | number | Date | null | undefined, locale?: string): string {
  if (d == null) return DASH
  return new Date(d).toLocaleString(locale, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' })
}

export function shortDate(d: string | number | Date | null | undefined, locale?: string): string {
  if (d == null) return DASH
  return new Date(d).toLocaleDateString(locale, { month: 'short', day: 'numeric', year: 'numeric' })
}

/** "3 min ago", "in 2 h", "yesterday". */
export function relative(d: string | number | Date | null | undefined, now = Date.now(), locale?: string): string {
  if (d == null) return DASH
  const diff = (new Date(d).getTime() - now) / 1000
  const abs = Math.abs(diff)
  const rtf = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' })
  if (abs < 45) return rtf.format(Math.round(diff), 'second')
  if (abs < 2700) return rtf.format(Math.round(diff / 60), 'minute')
  if (abs < 64800) return rtf.format(Math.round(diff / 3600), 'hour')
  if (abs < 2592000) return rtf.format(Math.round(diff / 86400), 'day')
  if (abs < 31536000) return rtf.format(Math.round(diff / 2592000), 'month')
  return rtf.format(Math.round(diff / 31536000), 'year')
}

export function placeName(p: { geofence_name: string | null; address: string | null } | null | undefined): string {
  if (!p) return 'Unknown'
  return p.geofence_name ?? p.address ?? 'Unknown location'
}
