import { createFileRoute } from '@tanstack/react-router'
import { SettingsDetail } from '@/components/settings/SettingsPages'

/** `hl`: the row search jumped to ("<section>.<row>"), highlighted once. */
const validateSearch = (s: Record<string, unknown>): { hl?: string } => (typeof s.hl === 'string' && s.hl ? { hl: s.hl } : {})

export const Route = createFileRoute('/settings/$section/')({ validateSearch, component: Page })

function Page() {
  const { section } = Route.useParams()
  const { hl } = Route.useSearch()
  return <SettingsDetail key={section} id={section} hl={hl} />
}
