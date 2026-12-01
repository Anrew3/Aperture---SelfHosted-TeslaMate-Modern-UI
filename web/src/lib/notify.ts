import type { NotificationSettings, NotifyEvent, NotifyProvider } from '@/api/types'

export const NOTIFY_EVENTS: { key: NotifyEvent; label: string; hint: string }[] = [
  { key: 'charge_complete', label: 'Charge complete', hint: 'Charging stopped at the limit while still plugged in' },
  { key: 'plugged_not_charging', label: 'Plugged in but not charging', hint: 'Plugged in for 10 min below the limit with no scheduled start' },
  { key: 'unplugged_below', label: 'Left unplugged', hint: 'Parked and unplugged under this level for 30 min' },
  { key: 'sentry_triggered', label: 'Sentry triggered', hint: 'Sentry Mode alert shown on the display (best effort)' },
  { key: 'update_available', label: 'Software update available', hint: 'Once per new version' },
  { key: 'smart_charge_failed', label: 'Smart charging stopped', hint: 'Automatic charging gave up after repeated failures' },
]

/** Events shown in Settings: smart-charging automation exists only with car control. */
export function visibleNotifyEvents(carControl: boolean) {
  return NOTIFY_EVENTS.filter((e) => carControl || e.key !== 'smart_charge_failed')
}

/**
 * Client-side check matching the backend: http(s) only, ≤ 512 chars, no user-info, whitespace, quotes,
 * `$`, `\` or backticks. Returns a message or null. Never echoes the URL.
 */
export function notifyUrlError(raw: string): string | null {
  const u = raw.trim()
  if (!u) return 'Enter a URL'
  if (u.length > 512) return 'The URL is too long'
  if (!/^https?:\/\//i.test(u)) return 'The URL must start with https:// (or http:// on your LAN)'
  if (/[\s'"`$\\]/.test(u)) return 'The URL must not contain spaces, quotes, $ or backslashes'
  let p: URL
  try {
    p = new URL(u)
  } catch {
    return 'This is not a valid URL'
  }
  if (p.username || p.password) return 'Put credentials in the token field, not in the URL'
  if (!isInternalNotifyUrl(u)) return 'Use a service on your private Docker network, like http://ntfy/aperture'
  return null
}

/**
 * Owner policy (mirrors the backend's `egress_blocked` check): notification targets must be services on the
 * private Docker network. Allowed hosts: a single-label Docker service name (`ntfy`), a name ending in
 * `.internal`, `.local`, `.lan` or `.home.arpa`, an RFC 1918 IPv4 literal or an IPv6 ULA (fc00::/7) literal.
 */
export function isInternalNotifyUrl(raw: string): boolean {
  let u: URL
  try {
    u = new URL(raw.trim())
  } catch {
    return false
  }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') return false
  const host = u.hostname.toLowerCase().replace(/\.$/, '')
  if (!host) return false
  if (host.startsWith('[')) {
    const h = host.slice(1, -1)
    return /^f[cd][0-9a-f]{0,2}:/.test(h)
  }
  const v4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(host)
  if (v4) {
    const [a, b] = [Number(v4[1]), Number(v4[2])]
    if (v4.slice(1).some((x) => Number(x) > 255)) return false
    return a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168)
  }
  if (!/^[a-z0-9-]+(\.[a-z0-9-]+)*$/.test(host)) return false
  if (!host.includes('.')) return true
  return ['.internal', '.local', '.lan', '.home.arpa'].some((s) => host.endsWith(s))
}

export const EGRESS_POLICY_NOTE =
  'Notifications are sent by the Aperture server only, to services on your private Docker network. Public internet addresses are blocked.'

export function urlPlaceholder(p: NotifyProvider): string {
  return p === 'ntfy' ? 'http://ntfy/aperture' : 'http://webhook.internal/aperture'
}

/** "ntfy · saved in Settings" — host only, never the path/topic. */
export function targetLabel(t: NotificationSettings['target']): string {
  if (!t.configured) return 'Not configured'
  const src = t.source === 'env' ? 'set via APERTURE_NOTIFY_URL' : t.source === 'file' ? 'set by APERTURE_NOTIFY_URL_FILE' : 'saved in Settings'
  return `${t.host ?? 'configured'} · ${src}`
}

export function notifyStatusLine(s: Pick<NotificationSettings, 'enabled' | 'target' | 'last_sent' | 'last_error'>, now = Date.now()): string {
  if (!s.target.configured) return 'No destination yet; nothing is sent.'
  if (!s.enabled) return 'Off: nothing is sent.'
  if (s.last_error) return 'Last delivery failed.'
  if (!s.last_sent) return 'On. Nothing sent yet.'
  const mins = Math.round((now - Date.parse(s.last_sent)) / 60_000)
  return `On. Last sent ${mins < 1 ? 'just now' : mins < 60 ? `${mins} min ago` : new Date(s.last_sent).toLocaleString()}.`
}
