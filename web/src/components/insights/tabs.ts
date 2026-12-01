export type InsightTab = 'battery' | 'energy' | 'trips' | 'wrapped' | 'report'

export const INSIGHT_TABS: { value: InsightTab; label: string; title: string; to: '/insights' | '/insights/energy' | '/insights/trips' | '/insights/wrapped' | '/insights/report' }[] = [
  { value: 'battery', label: 'Battery', title: 'Battery health', to: '/insights' },
  { value: 'energy', label: 'Energy', title: 'Where your energy goes', to: '/insights/energy' },
  { value: 'trips', label: 'Trips', title: 'Trips', to: '/insights/trips' },
  { value: 'wrapped', label: 'Wrapped', title: 'Your year', to: '/insights/wrapped' },
  { value: 'report', label: 'Report', title: 'Monthly report', to: '/insights/report' },
]

export function insightTabFor(pathname: string): InsightTab {
  const seg = pathname.replace(/\/+$/, '').split('/')[2]
  return (INSIGHT_TABS.find((t) => t.value === seg)?.value ?? 'battery') as InsightTab
}
