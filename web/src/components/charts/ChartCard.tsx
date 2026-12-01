import type { ReactNode } from 'react'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { EmptyState } from '@/components/ui/states'

export function ChartCard({ title, subtitle, loading, empty, children, action }: { title: string; subtitle?: string; loading?: boolean; empty?: boolean; children: ReactNode; action?: ReactNode }) {
  return (
    // min-w-0: a grid item must be able to shrink below its chart's last canvas width (window resize).
    <Card data-reveal className="min-w-0">
      <CardHeader title={title} subtitle={subtitle} action={action} />
      <CardBody className="pt-1">{loading ? <Skeleton className="h-[240px]" /> : empty ? <EmptyState title="No data in this range" className="h-[240px] py-0" /> : children}</CardBody>
    </Card>
  )
}
