import { Slot } from '@radix-ui/react-slot'
import { cva, type VariantProps } from 'class-variance-authority'
import type { AnchorHTMLAttributes, ButtonHTMLAttributes } from 'react'
import { NavArrowRight } from 'iconoir-react'
import { cn } from '@/lib/utils'

/** Apple-style pill buttons. */
export const buttonVariants = cva(
  'inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-full font-normal transition-colors duration-200 ease-out focus-visible:outline-none focus-visible:ring-4 focus-visible:ring-accent/25 disabled:pointer-events-none disabled:opacity-40 [&_svg]:size-4 [&_svg]:shrink-0',
  {
    variants: {
      variant: {
        default: 'bg-accent text-accent-fg hover:bg-[color-mix(in_oklab,var(--accent)_88%,black)]',
        secondary: 'bg-sunken text-fg hover:bg-[color-mix(in_oklab,var(--bg-sunken)_90%,black)]',
        ghost: 'text-link hover:bg-sunken',
        outline: 'border border-line-strong text-fg hover:bg-elev',
        danger: 'bg-danger text-white hover:bg-[color-mix(in_oklab,var(--danger)_88%,black)]',
      },
      size: {
        sm: 'h-8 px-3.5 text-sm',
        md: 'h-9 px-4 text-[15px]',
        lg: 'h-11 px-5 text-[17px]',
        icon: 'size-9',
      },
    },
    defaultVariants: { variant: 'default', size: 'md' },
  },
)

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement>, VariantProps<typeof buttonVariants> {
  asChild?: boolean
}

export function Button({ className, variant, size, asChild, ...props }: ButtonProps) {
  const Comp = asChild ? Slot : 'button'
  return <Comp className={cn(buttonVariants({ variant, size }), className)} {...props} />
}

/** Apple-style text link with a trailing chevron. */
export function ChevronLink({ className, children, ...props }: AnchorHTMLAttributes<HTMLAnchorElement>) {
  return (
    <a className={cn('inline-flex items-center gap-0.5 text-[15px] text-link hover:underline', className)} {...props}>
      {children}
      <NavArrowRight className="size-4" />
    </a>
  )
}
