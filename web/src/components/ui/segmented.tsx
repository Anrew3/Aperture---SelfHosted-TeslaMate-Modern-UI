import { AnimatedTabs } from '@/components/fx/animated-tabs'

/** Thin alias: segmented control = animated pill tabs. */
export function Segmented<T extends string>(props: {
  value: T
  onChange: (v: T) => void
  options: { value: T; label: React.ReactNode }[]
  size?: 'sm' | 'md'
  className?: string
  ariaLabel?: string
}) {
  return <AnimatedTabs {...props} />
}
