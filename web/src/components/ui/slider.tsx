import * as S from '@radix-ui/react-slider'
import { cn } from '@/lib/utils'

export function Slider({ className, ...props }: S.SliderProps) {
  return (
    <S.Root className={cn('relative flex h-6 w-full touch-none select-none items-center', className)} {...props}>
      <S.Track className="relative h-1 grow overflow-hidden rounded-full bg-sunken">
        <S.Range className="absolute h-full rounded-full bg-accent" />
      </S.Track>
      {(props.value ?? props.defaultValue ?? [0]).map((_, i) => (
        <S.Thumb
          key={i}
          className="block size-5 rounded-full bg-white shadow-[0_1px_4px_rgba(0,0,0,0.25)] focus-visible:outline-none focus-visible:ring-4 focus-visible:ring-accent/25"
          aria-label="Value"
        />
      ))}
    </S.Root>
  )
}
