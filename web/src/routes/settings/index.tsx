import { createFileRoute, redirect } from '@tanstack/react-router'
import { SettingsRoot } from '@/components/settings/SettingsPages'
import { LEGACY_HASH, sectionPath } from '@/lib/settingsNav'

export const Route = createFileRoute('/settings/')({
  // Old `/settings#ion` style anchors keep working: they land on the new page.
  beforeLoad: ({ location }) => {
    const hit = LEGACY_HASH[location.hash.replace(/^#/, '')]
    if (hit) throw redirect({ to: sectionPath(hit.section) as '/', search: (hit.row ? { hl: `${hit.section}.${hit.row}` } : {}) as never, replace: true })
  },
  component: SettingsRoot,
})
