import { createFileRoute } from '@tanstack/react-router'
import { SettingsDetail } from '@/components/settings/SettingsPages'

const validateSearch = (s: Record<string, unknown>): { hl?: string } => (typeof s.hl === 'string' && s.hl ? { hl: s.hl } : {})

export const Route = createFileRoute('/settings/$section/advanced')({ validateSearch, component: Page })

function Page() {
  const { section } = Route.useParams()
  const { hl } = Route.useSearch()
  return <SettingsDetail key={`${section}/advanced`} id={section} advanced hl={hl} />
}
