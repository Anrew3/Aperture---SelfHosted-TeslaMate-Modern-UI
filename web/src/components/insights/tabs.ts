export type InsightTab = 'battery' | 'vehicle' | 'energy' | 'trips' | 'fsd' | 'wrapped' | 'report'

export const INSIGHT_TABS: { value: InsightTab; label: string; title: string; to: '/insights' | '/insights/vehicle' | '/insights/energy' | '/insights/trips' | '/insights/fsd' | '/insights/wrapped' | '/insights/report' }[] = [
  { value: 'battery', label: 'Battery', title: 'Battery health', to: '/insights' },
  { value: 'vehicle', label: 'Vehicle', title: 'Your vehicle', to: '/insights/vehicle' },
  { value: 'energy', label: 'Energy', title: 'Energy', to: '/insights/energy' },
  { value: 'trips', label: 'Trips', title: 'Trips', to: '/insights/trips' },
  { value: 'fsd', label: 'FSD', title: 'FSD miles', to: '/insights/fsd' },
  { value: 'wrapped', label: 'Wrapped', title: 'Your year', to: '/insights/wrapped' },
  { value: 'report', label: 'Report', title: 'Monthly report', to: '/insights/report' },
]

export function insightTabFor(pathname: string): InsightTab {
  const seg = pathname.replace(/\/+$/, '').split('/')[2]
  return (INSIGHT_TABS.find((t) => t.value === seg)?.value ?? 'battery') as InsightTab
}
