import { Link } from '@tanstack/react-router'
import type { ChargeDetail } from '@/api/types'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { money, num } from '@/lib/format'
import { billOutcome, sessionStatusLabel, sessionStatusTone, teslaFxLine } from '@/lib/fleet'

/** Charge detail: the Supercharger bill Tesla sent for this session (Tesla Fleet connection). */
export function TeslaBillCard({ c, currency }: { c: ChargeDetail; currency: string }) {
  const b = c.tesla_bill
  if (!b) return null
  return (
    <Card data-reveal data-tesla-bill>
      <CardHeader
        eyebrow="Billed by Tesla"
        title="Supercharger bill"
        subtitle={b.site_name ?? undefined}
        action={<Badge tone={sessionStatusTone(b.status)}>{sessionStatusLabel(b.status)}</Badge>}
      />
      <CardBody className="space-y-3 pt-3">
        <div className="flex items-baseline justify-between gap-3">
          <span className="text-sm text-muted">{b.energy_kwh != null ? `${num(b.energy_kwh, 1)} kWh billed` : 'Total'}</span>
          <span className="text-[28px] font-semibold leading-none tracking-[-0.02em] tabular">
            {b.total === 0 ? <span className="text-ok">Free</span> : b.currency ? money(b.total, b.currency, { digits: 2 }) : num(b.total, 2)}
          </span>
        </div>
        {b.fx ? (
          <div className="text-xs text-muted">
            {money(b.applied_cost, b.fx.to, { digits: 2 })} {teslaFxLine(b.fx)}
          </div>
        ) : null}
        <div className="text-xs text-subtle">{billOutcome(b, currency)}</div>
        <div className="text-xs text-subtle">
          From your Tesla charging history ·{' '}
          <Link to="/settings" hash="tesla" className="text-link hover:underline">
            Tesla connection
          </Link>
        </div>
      </CardBody>
    </Card>
  )
}
