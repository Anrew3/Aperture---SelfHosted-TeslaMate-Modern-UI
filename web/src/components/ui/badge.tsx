import { cva, type VariantProps } from 'class-variance-authority'
import type { HTMLAttributes } from 'react'
import { cn } from '@/lib/utils'

const badge = cva('inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-medium [&_svg]:size-3', {
  variants: {
    tone: {
      neutral: 'bg-sunken text-muted',
      accent: 'bg-accent/10 text-accent',
      ok: 'bg-ok/10 text-ok',
      warn: 'bg-warn/10 text-warn',
      danger: 'bg-danger/10 text-danger',
      charge: 'bg-ok/10 text-ok',
      dc: 'bg-sunken text-fg',
      regen: 'bg-sunken text-muted',
    },
  },
  defaultVariants: { tone: 'neutral' },
})

export function Badge({ className, tone, ...props }: HTMLAttributes<HTMLSpanElement> & VariantProps<typeof badge>) {
  return <span className={cn(badge({ tone }), className)} {...props} />
}
