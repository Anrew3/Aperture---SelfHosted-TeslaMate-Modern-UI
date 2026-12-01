import { useState } from 'react'
import { useInsightSettings, useUpdateInsightSettings } from '@/api/queries'
import type { InsightSettings } from '@/api/types'
import { useApp } from '@/hooks/app'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorState } from '@/components/ui/states'
import { INSIGHT_BOUNDS, validateInsightSetting } from '@/lib/insights'
import { currencySymbol } from '@/lib/format'

function Row({ label, hint, children }: { label: string; hint?: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-2 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-6">
      <div className="min-w-0">
        <div className="text-sm font-medium">{label}</div>
        {hint ? <div className="text-xs text-subtle">{hint}</div> : null}
      </div>
      <div className="min-w-0 sm:shrink-0">{children}</div>
    </div>
  )
}

/** Number input that saves on blur / Enter when valid. */
function NumberField({ k, value, unit, step, onSave }: { k: keyof InsightSettings; value: number; unit: string; step: number; onSave: (k: keyof InsightSettings, v: number) => void }) {
  const [draft, setDraft] = useState<string | null>(null)
  const shown = draft ?? String(value)
  const error = draft != null ? validateInsightSetting(k, Number(draft)) : null
  const commit = () => {
    if (draft == null) return
    const v = Number(draft)
    if (!validateInsightSetting(k, v) && v !== value) onSave(k, v)
    if (!validateInsightSetting(k, v)) setDraft(null)
  }
  const [lo, hi] = INSIGHT_BOUNDS[k]
  return (
    <div className="flex flex-col items-start gap-1 sm:items-end">
      <div className="flex items-center gap-2">
        <Input
          type="number"
          inputMode="decimal"
          aria-label={k}
          min={lo}
          max={hi}
          step={step}
          value={shown}
          aria-invalid={!!error}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => e.key === 'Enter' && commit()}
          className="h-9 w-28 text-right tabular"
        />
        <span className="w-20 text-sm text-muted">{unit}</span>
      </div>
      {error ? <div className="text-xs text-danger">{error}</div> : null}
    </div>
  )
}

/** Settings → Insights: trip grouping and the static CO₂ / petrol comparison (no external API). */
export function InsightsSection() {
  const q = useInsightSettings()
  const update = useUpdateInsightSettings()
  const { units } = useApp()
  const s = q.data
  const save = (k: keyof InsightSettings, v: number) => update.mutate({ [k]: v })
  return (
    <Card data-reveal id="insights">
      <CardHeader
        eyebrow="Insights"
        title="Trips, CO₂ and savings"
        subtitle="Static values used by Insights; nothing is fetched from the internet."
        action={update.isPending ? <Badge>Saving…</Badge> : update.isSuccess ? <Badge tone="ok">Saved</Badge> : null}
      />
      <CardBody className="divide-y divide-line pt-1">
        {q.isError ? (
          <ErrorState error={q.error} onRetry={() => q.refetch()} />
        ) : !s ? (
          <div className="space-y-3 py-3">
            <Skeleton className="h-10" />
            <Skeleton className="h-10" />
          </div>
        ) : (
          <>
            <Row label="Trip gap" hint="Drives closer together than this belong to the same trip">
              <NumberField k="trip_gap_hours" value={s.trip_gap_hours} unit="hours" step={0.5} onSave={save} />
            </Row>
            <Row label="Trip minimum distance" hint="A trip needs a DC charge or more than this distance">
              <NumberField k="trip_min_km" value={s.trip_min_km} unit="km" step={10} onSave={save} />
            </Row>
            <Row label="Grid carbon intensity" hint="CO₂ per kWh drawn from your charger (check your utility’s mix)">
              <NumberField k="grid_co2_g_per_kwh" value={s.grid_co2_g_per_kwh} unit="g CO₂/kWh" step={10} onSave={save} />
            </Row>
            <Row label="Petrol car consumption" hint="The car you compare against">
              <NumberField k="petrol_l_per_100km" value={s.petrol_l_per_100km} unit="L/100 km" step={0.1} onSave={save} />
            </Row>
            <Row label="Petrol price" hint={`In ${units.currency}, per litre`}>
              <NumberField k="petrol_price_per_l" value={s.petrol_price_per_l} unit={`${currencySymbol(units.currency)}/L`} step={0.01} onSave={save} />
            </Row>
            {update.isError ? <div className="pt-2 text-xs text-danger">{(update.error as Error).message}</div> : null}
          </>
        )}
      </CardBody>
    </Card>
  )
}
