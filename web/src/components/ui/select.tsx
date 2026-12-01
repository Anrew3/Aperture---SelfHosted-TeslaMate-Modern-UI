import * as S from '@radix-ui/react-select'
import { Check, NavArrowDown } from 'iconoir-react'
import type { ReactNode } from 'react'
import { cn } from '@/lib/utils'

export interface Option<T extends string> {
  value: T
  label: ReactNode
}

export function Select<T extends string>({
  value,
  onValueChange,
  options,
  placeholder,
  className,
  ariaLabel,
}: {
  value: T | undefined
  onValueChange: (v: T) => void
  options: Option<T>[]
  placeholder?: string
  className?: string
  ariaLabel?: string
}) {
  return (
    <S.Root value={value} onValueChange={(v) => onValueChange(v as T)}>
      <S.Trigger
        aria-label={ariaLabel}
        className={cn(
          'inline-flex h-9 min-w-0 items-center justify-between gap-2 rounded-full bg-sunken px-4 text-sm focus:outline-none focus:ring-4 focus:ring-accent/20',
          className,
        )}
      >
        <span className="truncate">
          <S.Value placeholder={placeholder} />
        </span>
        <S.Icon>
          <NavArrowDown className="size-4 text-muted" />
        </S.Icon>
      </S.Trigger>
      <S.Portal>
        <S.Content position="popper" sideOffset={6} className="z-50 max-h-72 min-w-[var(--radix-select-trigger-width)] overflow-hidden rounded-[14px] bg-popover p-1.5 shadow-pop">
          <S.Viewport>
            {options.map((o) => (
              <S.Item
                key={o.value}
                value={o.value}
                className="relative flex cursor-pointer select-none items-center rounded-lg py-2 pl-8 pr-3 text-sm outline-none data-[highlighted]:bg-elev"
              >
                <S.ItemIndicator className="absolute left-2">
                  <Check className="size-4 text-accent" />
                </S.ItemIndicator>
                <S.ItemText>{o.label}</S.ItemText>
              </S.Item>
            ))}
          </S.Viewport>
        </S.Content>
      </S.Portal>
    </S.Root>
  )
}
