import { useNavigate } from '@tanstack/react-router'
import { AnimatedTabs } from '@/components/fx/animated-tabs'

/** Switch between the two map pages: energy heat map and parking history. */
export function MapTabs({ value }: { value: 'energy' | 'parking' }) {
  const navigate = useNavigate()
  return (
    <AnimatedTabs
      ariaLabel="Map"
      value={value}
      onChange={(v) => void navigate({ to: v === 'energy' ? '/map' : '/parking' })}
      options={[
        { value: 'energy', label: 'Energy' },
        { value: 'parking', label: 'Parking' },
      ]}
    />
  )
}
