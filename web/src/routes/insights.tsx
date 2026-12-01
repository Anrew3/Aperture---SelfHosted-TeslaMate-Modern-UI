import { Outlet, createFileRoute, useNavigate, useRouterState } from '@tanstack/react-router'
import { AnimatedTabs } from '@/components/fx/animated-tabs'
import { INSIGHT_TABS, insightTabFor, type InsightTab } from '@/components/insights/tabs'

export const Route = createFileRoute('/insights')({ component: InsightsLayout })

/** One "Insights" nav entry; the sections live in sub-tabs so the top nav stays small. */
function InsightsLayout() {
  const pathname = useRouterState({ select: (s) => s.location.pathname })
  const navigate = useNavigate()
  const active = insightTabFor(pathname)
  return (
    <div className="space-y-10">
      <div className="flex flex-col gap-4 md:flex-row md:items-end md:justify-between" data-noprint>
        <div>
          <div className="mb-2 text-xs font-semibold uppercase tracking-[0.02em] text-muted">Insights</div>
          <h1 className="text-[40px] font-semibold leading-[1.08] tracking-[-0.02em] md:text-[48px]">{INSIGHT_TABS.find((t) => t.value === active)?.title}</h1>
        </div>
        <AnimatedTabs<InsightTab>
          ariaLabel="Insights sections"
          size="sm"
          value={active}
          onChange={(v) => void navigate({ to: INSIGHT_TABS.find((t) => t.value === v)!.to })}
          options={INSIGHT_TABS.map((t) => ({ value: t.value, label: t.label }))}
        />
      </div>
      <Outlet />
    </div>
  )
}
