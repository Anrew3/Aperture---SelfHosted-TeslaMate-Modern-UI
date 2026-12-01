import type { HTMLAttributes, ReactNode } from 'react'
import { cn } from '@/lib/utils'

/** Borderless tile: soft grey fill, 20px radius, background tint on hover. */
export function Card({ className, ...props }: HTMLAttributes<HTMLDivElement>) {
  return <div className={cn('rounded-xl bg-elev transition-colors duration-[250ms] ease-out', className)} {...props} />
}

/** Tile heading: optional 12px eyebrow, 21px title, optional caption; actions on the right. */
export function CardHeader({
  title,
  eyebrow,
  action,
  className,
  subtitle,
}: {
  title: ReactNode
  /** @deprecated icons are no longer shown in tile headers */
  icon?: ReactNode
  eyebrow?: ReactNode
  action?: ReactNode
  subtitle?: ReactNode
  className?: string
}) {
  return (
    <div className={cn('flex items-start justify-between gap-4 px-6 pt-5', className)}>
      <div className="min-w-0">
        {eyebrow ? <div className="mb-1 text-xs font-semibold uppercase tracking-[0.02em] text-muted">{eyebrow}</div> : null}
        <div className="truncate text-[21px] font-semibold leading-tight tracking-[-0.015em]">{title}</div>
        {subtitle ? <div className="mt-1 text-sm text-muted">{subtitle}</div> : null}
      </div>
      {action ? <div className="shrink-0 pt-0.5">{action}</div> : null}
    </div>
  )
}

export function CardBody({ className, ...props }: HTMLAttributes<HTMLDivElement>) {
  return <div className={cn('px-6 pb-6 pt-4', className)} {...props} />
}
