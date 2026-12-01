import { useSecurity } from '@/api/queries'
import { blockedLabel } from '@/lib/ultraSecure'

/** "Blocked by Ultra Secure Mode" (or which switch is off) while the feature can't work; else null. */
export function useBlockedLabel(what: 'internet' | 'controls'): string | null {
  return blockedLabel(useSecurity().data, what)
}
