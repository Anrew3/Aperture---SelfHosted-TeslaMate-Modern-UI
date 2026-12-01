import { useEffect, useMemo, useRef, useState } from 'react'
import { NavArrowDown, Plus, Trash } from 'iconoir-react'
import type { BillingType, Rate, RateRule, RateSchedule, Weekday } from '@/api/types'
import { AnimatedTabs } from '@/components/fx/animated-tabs'
import { Button } from '@/components/ui/button'
import { Input, Label } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { currencySymbol } from '@/lib/format'
import {
  DAYS,
  DAY_LABELS,
  DAY_MIN,
  MONTH_LABELS,
  PRESETS,
  type PresetId,
  type PricingMode,
  SNAP_MIN,
  buildPreset,
  hoursByRate,
  matchPreset,
  maxKwhPrice,
  moveEdge,
  newRule,
  parseHHMM,
  rateColor,
  rateLabel,
  ruleRangeText,
  rulePieces,
  snap,
  validateSchedule,
  weekSummary,
} from '@/lib/tariff'
import { cn } from '@/lib/utils'

export interface FlatPricing {
  billing_type: BillingType
  cost_per_unit: number | null
  session_fee: number | null
}

const numOrNull = (s: string) => {
  if (s.trim() === '') return null
  const n = Number(s.replace(',', '.'))
  return Number.isFinite(n) && n >= 0 ? n : null
}

/** Decimal input that keeps the typed text (e.g. "0.") while the parsed value lags. */
export function DecimalField({ id, value, onChange, placeholder = '—', className, ariaLabel }: { id?: string; value: number | null; onChange: (v: number | null) => void; placeholder?: string; className?: string; ariaLabel?: string }) {
  const [text, setText] = useState(value == null ? '' : String(value))
  const last = useRef(value)
  useEffect(() => {
    if (value !== last.current) {
      setText(value == null ? '' : String(value))
      last.current = value
    }
  }, [value])
  return (
    <Input
      id={id}
      aria-label={ariaLabel}
      inputMode="decimal"
      placeholder={placeholder}
      className={cn('font-mono', className)}
      value={text}
      onChange={(e) => {
        setText(e.target.value)
        const v = numOrNull(e.target.value)
        last.current = v
        onChange(v)
      }}
    />
  )
}

/** The geofence editor's "Pricing" section: Flat (TeslaMate) / Schedule / Always free. */
export function PricingSection({
  mode,
  onModeChange,
  schedule,
  onScheduleChange,
  flat,
  onFlatChange,
  currency,
}: {
  mode: PricingMode
  onModeChange: (m: PricingMode) => void
  schedule: RateSchedule
  onScheduleChange: (s: RateSchedule) => void
  flat: FlatPricing
  onFlatChange: (patch: Partial<FlatPricing>) => void
  currency: string
}) {
  const sym = currencySymbol(currency)
  return (
    <section className="space-y-4" aria-label="Pricing">
      <div>
        <Label>Pricing</Label>
        <AnimatedTabs
          size="sm"
          ariaLabel="Pricing mode"
          value={mode}
          onChange={onModeChange}
          options={[
            { value: 'flat', label: 'Flat' },
            { value: 'schedule', label: 'Schedule' },
            { value: 'free', label: 'Always free' },
          ]}
        />
      </div>
      {mode === 'flat' ? (
        <div className="space-y-3">
          <AnimatedTabs
            size="sm"
            ariaLabel="Billing type"
            value={flat.billing_type}
            onChange={(v) => onFlatChange({ billing_type: v })}
            options={[
              { value: 'per_kwh', label: 'Per kWh' },
              { value: 'per_minute', label: 'Per minute' },
            ]}
          />
          <div className="grid grid-cols-2 gap-3">
            <div>
              <Label htmlFor="gf-cost">
                Cost {sym}/{flat.billing_type === 'per_kwh' ? 'kWh' : 'min'}
              </Label>
              <DecimalField id="gf-cost" value={flat.cost_per_unit} onChange={(v) => onFlatChange({ cost_per_unit: v })} />
            </div>
            <div>
              <Label htmlFor="gf-fee">Session fee {sym}</Label>
              <DecimalField id="gf-fee" value={flat.session_fee} onChange={(v) => onFlatChange({ session_fee: v })} />
            </div>
          </div>
          <p className="text-xs text-subtle">TeslaMate prices every session here with this one rate.</p>
        </div>
      ) : mode === 'free' ? (
        <div className="rounded-lg bg-inset p-4 text-sm">
          <div className="font-medium text-ok">Charging here is always free.</div>
          <p className="mt-1 text-xs text-muted">Aperture records each session at no cost. The flat TeslaMate price is kept aside and comes back if you switch to Flat.</p>
        </div>
      ) : (
        <ScheduleEditor schedule={schedule} onChange={onScheduleChange} currency={currency} fallbackPrice={flat.cost_per_unit} />
      )}
    </section>
  )
}

// ------------------------------------------------------------------ editor

const RATE_TYPES: { value: Rate['type']; label: string }[] = [
  { value: 'free', label: 'Free' },
  { value: 'per_kwh', label: 'Per kWh' },
  { value: 'per_minute', label: 'Per minute' },
]

function withType(r: Rate, type: Rate['type'], fallback: number): Rate {
  if (type === 'free') return { type: 'free' }
  const price = r.type === 'free' ? fallback : r.price
  return { type, price }
}

export function ScheduleEditor({ schedule, onChange, currency, fallbackPrice }: { schedule: RateSchedule; onChange: (s: RateSchedule) => void; currency: string; fallbackPrice: number | null }) {
  const [selected, setSelected] = useState<number | null>(null)
  const [brush, setBrush] = useState<Rate>({ type: 'free' })
  const month = new Date().getMonth() + 1
  const summary = weekSummary(schedule, currency, month)
  const preset = matchPreset(schedule)
  const error = validateSchedule(schedule)
  const basePrice = schedule.default.type === 'per_kwh' ? schedule.default.price : (fallbackPrice ?? 0.31)
  const sym = currencySymbol(currency)

  const applyPreset = (id: PresetId) => {
    setSelected(null)
    onChange({ ...buildPreset(id, { timezone: schedule.timezone, price: basePrice }), session_fee: schedule.session_fee })
  }
  const setRule = (i: number, r: RateRule) => onChange({ ...schedule, rules: schedule.rules.map((x, j) => (j === i ? r : x)) })
  const removeRule = (i: number) => {
    onChange({ ...schedule, rules: schedule.rules.filter((_, j) => j !== i) })
    setSelected(null)
  }
  const addRule = (r: RateRule) => {
    onChange({ ...schedule, rules: [...schedule.rules, r] })
    setSelected(schedule.rules.length)
  }

  return (
    <div className="space-y-4">
      <div className="-mx-1 flex flex-wrap gap-1.5" role="group" aria-label="Presets">
        {PRESETS.map((p) => (
          <button
            key={p.id}
            type="button"
            onClick={() => applyPreset(p.id)}
            title={p.hint}
            aria-pressed={preset === p.id}
            className={cn(
              'rounded-full px-3 py-1.5 text-[13px] transition-colors',
              preset === p.id ? 'bg-accent text-accent-fg' : 'bg-sunken text-fg hover:bg-[color-mix(in_oklab,var(--bg-sunken)_90%,black)]',
            )}
          >
            {p.label}
          </button>
        ))}
      </div>

      <div className="rounded-lg bg-inset px-4 py-3" aria-live="polite">
        <div className="text-[11px] font-semibold uppercase tracking-[0.02em] text-muted">This week</div>
        <div className="mt-0.5 text-[15px] font-semibold tracking-[-0.01em]" data-testid="week-summary">
          {summary ? summary.charAt(0).toUpperCase() + summary.slice(1) : '—'}
        </div>
      </div>

      <WeekTimeline schedule={schedule} selected={selected} onSelect={setSelected} onRuleChange={setRule} onCreate={(from, to) => addRule(newRule(from, to, brush, brush.type === 'free' ? 'Free' : 'Discount'))} />

      <div className="flex flex-wrap items-center gap-2 text-xs text-muted">
        <span>Drag on a day to add</span>
        <AnimatedTabs
          size="sm"
          ariaLabel="New block rate"
          value={brush.type === 'free' ? 'free' : 'price'}
          onChange={(v) => setBrush(v === 'free' ? { type: 'free' } : { type: 'per_kwh', price: Math.round(basePrice * 50) / 100 })}
          options={[
            { value: 'free', label: 'Free' },
            { value: 'price', label: 'Discount' },
          ]}
        />
        {brush.type !== 'free' ? (
          <span className="flex items-center gap-1">
            <DecimalField ariaLabel="Discount price" className="h-8 w-20 text-sm" value={brush.price} onChange={(v) => setBrush({ type: 'per_kwh', price: v ?? 0 })} />
            {sym}/kWh
          </span>
        ) : null}
      </div>

      <RateLegend schedule={schedule} currency={currency} month={month} />

      <div className="space-y-2">
        <div className="flex items-center justify-between">
          <Label className="mb-0">Rules</Label>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => addRule(newRule(4 * DAY_MIN + 21 * 60, 6 * DAY_MIN + 21 * 60, { type: 'free' }, 'New rule'))}
            disabled={schedule.rules.length >= 64}
          >
            <Plus /> Add rule
          </Button>
        </div>
        {schedule.rules.length === 0 ? <div className="rounded-lg bg-inset px-4 py-3 text-xs text-muted">No rules: the default rate applies all week.</div> : null}
        <ul className="space-y-1.5">
          {schedule.rules.map((r, i) => (
            <RuleRow
              key={i}
              index={i}
              rule={r}
              open={selected === i}
              onToggle={() => setSelected(selected === i ? null : i)}
              onChange={(x) => setRule(i, x)}
              onRemove={() => removeRule(i)}
              currency={currency}
              color={rateColor(r.rate, maxKwhPrice(schedule))}
              fallbackPrice={basePrice}
            />
          ))}
        </ul>
      </div>

      <div>
        <Label>Otherwise</Label>
        <RatePicker rate={schedule.default} onChange={(d) => onChange({ ...schedule, default: d })} currency={currency} fallbackPrice={basePrice} label="Default rate" />
      </div>
      <div className="grid grid-cols-[96px_minmax(0,1fr)] gap-3">
        <div>
          <Label htmlFor="gf-sched-fee">Fee {sym}</Label>
          <DecimalField id="gf-sched-fee" value={schedule.session_fee} onChange={(v) => onChange({ ...schedule, session_fee: v })} />
        </div>
        <div>
          <Label htmlFor="gf-tz">Time zone</Label>
          <Input id="gf-tz" list="gf-tz-list" value={schedule.timezone} onChange={(e) => onChange({ ...schedule, timezone: e.target.value.trim() })} />
          <datalist id="gf-tz-list">
            {['America/Los_Angeles', 'America/Denver', 'America/Chicago', 'America/New_York', 'Europe/London', 'Europe/Berlin', 'Europe/Amsterdam', 'Australia/Sydney', 'Asia/Tokyo', 'UTC'].map((z) => (
              <option key={z} value={z} />
            ))}
          </datalist>
        </div>
      </div>
      {error ? <div className="text-xs text-danger">{error}</div> : null}
    </div>
  )
}

function RatePicker({ rate, onChange, currency, fallbackPrice, label }: { rate: Rate; onChange: (r: Rate) => void; currency: string; fallbackPrice: number; label: string }) {
  const sym = currencySymbol(currency)
  return (
    <div className="flex items-center gap-2">
      <Select<Rate['type']> ariaLabel={`${label} type`} value={rate.type} onValueChange={(t) => onChange(withType(rate, t, fallbackPrice))} options={RATE_TYPES} className="w-32 shrink-0" />
      {rate.type !== 'free' ? (
        <div className="flex min-w-0 items-center gap-1 text-xs text-muted">
          <DecimalField ariaLabel={`${label} price`} className="h-9 w-20 text-sm" value={rate.price} onChange={(v) => onChange({ ...rate, price: v ?? 0 })} />
          <span className="whitespace-nowrap">
            {sym}/{rate.type === 'per_kwh' ? 'kWh' : 'min'}
          </span>
        </div>
      ) : null}
    </div>
  )
}

function RateLegend({ schedule, currency, month }: { schedule: RateSchedule; currency: string; month: number }) {
  const hours = hoursByRate(schedule, month)
  const max = maxKwhPrice(schedule)
  return (
    <ul className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted" aria-label="Rates this week">
      {hours.map((h, i) => (
        <li key={i} className="flex items-center gap-1.5">
          <span className="size-2.5 rounded-[3px]" style={{ background: rateColor(h.rate, max) }} />
          <span className="text-fg">{rateLabel(h.rate, currency)}</span>
          <span className="tabular">{Math.round(h.hours * 10) / 10} h</span>
        </li>
      ))}
    </ul>
  )
}

// ---------------------------------------------------------------- timeline

type Drag = { kind: 'create'; day: number; a: number; b: number } | { kind: 'resize'; rule: number; edge: 'start' | 'end' }

/** Apple-style weekly timeline: 7 rows × 24 h. Drag on a row to add a block; drag a block's edge to resize. */
export function WeekTimeline({
  schedule,
  selected,
  onSelect,
  onRuleChange,
  onCreate,
}: {
  schedule: RateSchedule
  selected: number | null
  onSelect: (i: number | null) => void
  onRuleChange: (i: number, r: RateRule) => void
  onCreate: (fromWeekMin: number, toWeekMin: number) => void
}) {
  const tracks = useRef<(HTMLDivElement | null)[]>([])
  const [drag, setDrag] = useState<Drag | null>(null)
  const latest = useRef({ schedule, onRuleChange, onCreate })
  useEffect(() => {
    latest.current = { schedule, onRuleChange, onCreate }
  })
  const max = maxKwhPrice(schedule)
  const pieces = useMemo(() => schedule.rules.flatMap((r, i) => rulePieces(r).map((p) => ({ ...p, rule: i }))), [schedule.rules])
  const today = (new Date().getDay() + 6) % 7

  /** Day row under the pointer (nearest) and minute of day (0..1440, snapped). */
  const locate = (clientX: number, clientY: number, fixedDay?: number) => {
    let day = fixedDay ?? 0
    if (fixedDay == null) {
      let best = Infinity
      tracks.current.forEach((el, i) => {
        if (!el) return
        const r = el.getBoundingClientRect()
        const d = clientY < r.top ? r.top - clientY : clientY > r.bottom ? clientY - r.bottom : 0
        if (d < best) {
          best = d
          day = i
        }
      })
    }
    const el = tracks.current[day]
    if (!el) return { day, minute: 0 }
    const r = el.getBoundingClientRect()
    const x = Math.min(1, Math.max(0, (clientX - r.left) / Math.max(1, r.width)))
    return { day, minute: snap(x * DAY_MIN) }
  }

  useEffect(() => {
    if (!drag) return
    const move = (e: PointerEvent) => {
      if (drag.kind === 'create') {
        const { minute } = locate(e.clientX, e.clientY, drag.day)
        setDrag({ ...drag, b: minute })
      } else {
        const { day, minute } = locate(e.clientX, e.clientY)
        const { schedule: s, onRuleChange: set } = latest.current
        const r = s.rules[drag.rule]
        if (r) set(drag.rule, moveEdge(r, drag.edge, day * DAY_MIN + minute))
      }
    }
    const up = () => {
      if (drag.kind === 'create') {
        const from = Math.min(drag.a, drag.b)
        const to = Math.max(drag.a, drag.b)
        if (to - from >= SNAP_MIN) latest.current.onCreate(drag.day * DAY_MIN + from, drag.day * DAY_MIN + to)
      }
      setDrag(null)
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
    window.addEventListener('pointercancel', up)
    return () => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
      window.removeEventListener('pointercancel', up)
    }
  }, [drag])

  const pct = (m: number) => `${(m / DAY_MIN) * 100}%`
  const defaultBg = schedule.default.type === 'free' ? rateColor(schedule.default, max) : `color-mix(in srgb, ${rateColor(schedule.default, max)} 38%, var(--bg-sunken))`

  return (
    <div className="select-none rounded-lg bg-inset p-3" role="group" aria-label="Weekly schedule">
      <div className="grid grid-cols-[30px_1fr] gap-x-2">
        <div />
        <div className="relative mb-1 h-3.5 text-[10px] tabular text-subtle" aria-hidden>
          {[0, 6, 12, 18, 24].map((h) => (
            <span key={h} className={cn('absolute top-0', h === 0 ? '' : h === 24 ? '-translate-x-full' : '-translate-x-1/2')} style={{ left: pct(h * 60) }}>
              {h === 24 ? '24' : String(h).padStart(2, '0')}
            </span>
          ))}
        </div>
        {DAYS.map((d: Weekday, day) => (
          <div key={d} className="contents">
            <div className={cn('flex h-8 items-center text-[11px] font-medium', day === today ? 'text-accent' : 'text-muted')}>{DAY_LABELS[day]}</div>
            <div
              ref={(el) => {
                tracks.current[day] = el
              }}
              data-testid={`track-${d}`}
              className="relative my-[3px] h-[26px] cursor-crosshair touch-pan-y overflow-hidden rounded-[7px]"
              style={{ background: defaultBg }}
              onPointerDown={(e) => {
                if (e.button !== 0 || e.target !== e.currentTarget) return
                const { minute } = locate(e.clientX, e.clientY, day)
                onSelect(null)
                setDrag({ kind: 'create', day, a: minute, b: minute })
              }}
            >
              {[6, 12, 18].map((h) => (
                <span key={h} className="pointer-events-none absolute inset-y-0 w-px bg-white/60" style={{ left: pct(h * 60) }} />
              ))}
              {pieces
                .filter((p) => p.day === day)
                .map((p, k) => {
                  const r = schedule.rules[p.rule]
                  const wide = p.to - p.from >= 240
                  return (
                    <div
                      key={`${p.rule}-${k}`}
                      role="button"
                      tabIndex={-1}
                      aria-label={`${r.name}, ${ruleRangeText(r)}`}
                      onPointerDown={(e) => {
                        e.stopPropagation()
                        onSelect(p.rule)
                      }}
                      className={cn(
                        'absolute inset-y-[2px] flex items-center overflow-hidden rounded-[5px] px-1.5 text-[10px] font-semibold text-white',
                        p.isStart ? '' : 'rounded-l-none',
                        p.isEnd ? '' : 'rounded-r-none',
                        selected === p.rule && 'ring-2 ring-fg/70 ring-offset-0',
                      )}
                      style={{ left: pct(p.from), width: pct(p.to - p.from), background: rateColor(r.rate, max) }}
                    >
                      {wide ? <span className="truncate drop-shadow-[0_1px_1px_rgba(0,0,0,0.18)]">{r.name}</span> : null}
                      {p.isStart ? (
                        <span
                          aria-label={`Move start of ${r.name}`}
                          className="absolute inset-y-0 left-0 w-2.5 cursor-ew-resize touch-none"
                          onPointerDown={(e) => {
                            e.stopPropagation()
                            onSelect(p.rule)
                            setDrag({ kind: 'resize', rule: p.rule, edge: 'start' })
                          }}
                        />
                      ) : null}
                      {p.isEnd ? (
                        <span
                          aria-label={`Move end of ${r.name}`}
                          className="absolute inset-y-0 right-0 w-2.5 cursor-ew-resize touch-none"
                          onPointerDown={(e) => {
                            e.stopPropagation()
                            onSelect(p.rule)
                            setDrag({ kind: 'resize', rule: p.rule, edge: 'end' })
                          }}
                        />
                      ) : null}
                    </div>
                  )
                })}
              {drag?.kind === 'create' && drag.day === day && drag.a !== drag.b ? (
                <div
                  className="pointer-events-none absolute inset-y-[2px] rounded-[5px] border-2 border-dashed border-accent bg-accent/15"
                  style={{ left: pct(Math.min(drag.a, drag.b)), width: pct(Math.abs(drag.b - drag.a)) }}
                />
              ) : null}
            </div>
          </div>
        ))}
      </div>
    </div>
  )
}

// ------------------------------------------------------------------- rows

/** 24-hour "HH:MM" text field; commits only valid times. */
function TimeField({ value, onChange, ariaLabel }: { value: string; onChange: (v: string) => void; ariaLabel: string }) {
  const [text, setText] = useState(value)
  const last = useRef(value)
  useEffect(() => {
    if (value !== last.current) {
      setText(value)
      last.current = value
    }
  }, [value])
  return (
    <Input
      aria-label={ariaLabel}
      inputMode="numeric"
      placeholder="HH:MM"
      maxLength={5}
      value={text}
      aria-invalid={parseHHMM(text) == null}
      onChange={(e) => {
        setText(e.target.value)
        if (parseHHMM(e.target.value) != null) {
          last.current = e.target.value
          onChange(e.target.value)
        }
      }}
      onBlur={() => setText(value)}
      className="h-9 w-[76px] text-center font-mono text-sm"
    />
  )
}

function RuleRow({
  index,
  rule,
  open,
  onToggle,
  onChange,
  onRemove,
  currency,
  color,
  fallbackPrice,
}: {
  index: number
  rule: RateRule
  open: boolean
  onToggle: () => void
  onChange: (r: RateRule) => void
  onRemove: () => void
  currency: string
  color: string
  fallbackPrice: number
}) {
  const ref = useRef<HTMLLIElement>(null)
  useEffect(() => {
    if (open) ref.current?.scrollIntoView?.({ block: 'nearest', behavior: 'smooth' })
  }, [open])
  const dayOptions = DAYS.map((d, i) => ({ value: d, label: DAY_LABELS[i] }))
  const setTime = (edge: 'start' | 'end', v: string) => {
    if (parseHHMM(v) == null) return
    onChange({ ...rule, [edge]: { ...rule[edge], time: v } })
  }
  const toggleMonth = (m: number) => {
    const cur = rule.months ?? Array.from({ length: 12 }, (_, i) => i + 1)
    const next = cur.includes(m) ? cur.filter((x) => x !== m) : [...cur, m].sort((a, b) => a - b)
    onChange({ ...rule, months: next.length === 12 ? null : next })
  }
  return (
    <li ref={ref} className={cn('rounded-lg bg-inset', open && 'ring-1 ring-line-strong')}>
      <button type="button" onClick={onToggle} className="flex w-full items-center gap-2.5 px-3 py-2.5 text-left" aria-expanded={open}>
        <span className="size-3 shrink-0 rounded-[4px]" style={{ background: color }} />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13px] font-medium">{rule.name || `Rule ${index + 1}`}</span>
          <span className="block truncate text-[11px] tabular text-muted">
            {ruleRangeText(rule)}
            {rule.months ? ` · ${rule.months.length} mo` : ''}
          </span>
        </span>
        <span className="shrink-0 text-[12px] tabular text-muted">{rateLabel(rule.rate, currency)}</span>
        <NavArrowDown className={cn('size-4 shrink-0 text-subtle transition-transform', open && 'rotate-180')} />
      </button>
      {open ? (
        <div className="space-y-3 border-t border-line px-3 pb-3 pt-3">
          <div className="flex items-center gap-2">
            <Input aria-label="Rule name" value={rule.name} maxLength={60} onChange={(e) => onChange({ ...rule, name: e.target.value })} className="h-9 text-sm" />
            <Button type="button" variant="ghost" size="icon" className="text-danger hover:text-danger" onClick={onRemove} aria-label="Delete rule">
              <Trash />
            </Button>
          </div>
          <div className="grid grid-cols-[40px_1fr_auto] items-center gap-2 text-xs text-muted">
            {(['start', 'end'] as const).map((edge) => (
              <div key={edge} className="contents">
                <span>{edge === 'start' ? 'From' : 'Until'}</span>
                <Select<Weekday> ariaLabel={`${edge === 'start' ? 'Start' : 'End'} day`} value={rule[edge].day} onValueChange={(d) => onChange({ ...rule, [edge]: { ...rule[edge], day: d } })} options={dayOptions} className="w-full" />
                <TimeField ariaLabel={`${edge === 'start' ? 'Start' : 'End'} time`} value={rule[edge].time} onChange={(v) => setTime(edge, v)} />
              </div>
            ))}
          </div>
          <RatePicker rate={rule.rate} onChange={(r) => onChange({ ...rule, rate: r })} currency={currency} fallbackPrice={fallbackPrice} label="Rule rate" />
          <div>
            <div className="mb-1 flex items-center justify-between text-[11px] text-muted">
              <span>Months</span>
              <button type="button" className="text-link" onClick={() => onChange({ ...rule, months: null })} disabled={rule.months == null}>
                {rule.months == null ? 'All year' : 'Use all year'}
              </button>
            </div>
            <div className="grid grid-cols-12 gap-0.5" role="group" aria-label="Months">
              {MONTH_LABELS.map((m, i) => {
                const on = rule.months == null || rule.months.includes(i + 1)
                return (
                  <button
                    key={i}
                    type="button"
                    aria-pressed={on}
                    aria-label={new Date(2026, i, 1).toLocaleString('en', { month: 'long' })}
                    onClick={() => toggleMonth(i + 1)}
                    className={cn('h-7 rounded-md text-[11px] font-medium', on ? 'bg-accent/12 text-accent' : 'bg-sunken text-subtle')}
                  >
                    {m}
                  </button>
                )
              })}
            </div>
          </div>
          <div className="flex items-center gap-2 text-xs text-muted">
            <label htmlFor={`prio-${index}`}>Priority</label>
            <Input
              id={`prio-${index}`}
              type="number"
              min={-1000}
              max={1000}
              value={rule.priority}
              onChange={(e) => onChange({ ...rule, priority: Math.max(-1000, Math.min(1000, Math.round(Number(e.target.value) || 0))) })}
              className="h-8 w-20 font-mono text-sm"
            />
            <span className="text-subtle">Higher wins where rules overlap.</span>
          </div>
        </div>
      ) : null}
    </li>
  )
}
