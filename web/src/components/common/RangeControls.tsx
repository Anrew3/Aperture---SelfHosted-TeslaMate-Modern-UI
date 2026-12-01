import type { Bucket } from '@/api/types'
import { AnimatedTabs } from '@/components/fx/animated-tabs'
import { RANGE_PRESETS, type RangePreset } from '@/lib/utils'

export function PresetTabs({ value, onChange }: { value: RangePreset; onChange: (v: RangePreset) => void }) {
  return <AnimatedTabs size="sm" ariaLabel="Date range" value={value} onChange={onChange} options={RANGE_PRESETS.map((p) => ({ value: p.id, label: p.label }))} />
}

export function BucketTabs({ value, onChange }: { value: Bucket; onChange: (v: Bucket) => void }) {
  return (
    <AnimatedTabs
      size="sm"
      ariaLabel="Group by"
      value={value}
      onChange={onChange}
      options={[
        { value: 'day', label: 'Day' },
        { value: 'week', label: 'Week' },
        { value: 'month', label: 'Month' },
        { value: 'year', label: 'Year' },
      ]}
    />
  )
}

export function bucketLabel(iso: string, b: Bucket): string {
  const d = new Date(iso)
  switch (b) {
    case 'day':
      return d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })
    case 'week':
      return d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })
    case 'month':
      return d.toLocaleDateString(undefined, { month: 'short', year: '2-digit' })
    case 'year':
      return String(d.getUTCFullYear())
  }
}

/** Sensible default bucket for a preset. */
export function defaultBucket(p: RangePreset): Bucket {
  return p === '7d' || p === '30d' ? 'day' : p === '90d' ? 'week' : p === 'all' ? 'month' : 'month'
}
