import { useState } from 'react'
import { KeyRound, ShieldCheck } from 'lucide-react'
import { useAiSettings, useUpdateAiSettings } from '@/api/queries'
import type { AiEffort, AiProvider, AiSettings } from '@/api/types'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Segmented } from '@/components/ui/segmented'
import { Switch } from '@/components/ui/switch'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorState } from '@/components/ui/states'
import { IonMark } from '@/components/ai/IonMark'
import { money } from '@/lib/format'
import { maskedKey } from '@/lib/dcfc'

function Row({ label, hint, children }: { label: string; hint?: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-2 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-6">
      <div className="min-w-0">
        <div className="text-sm font-medium">{label}</div>
        {hint ? <div className="text-xs text-subtle">{hint}</div> : null}
      </div>
      <div className="min-w-0 sm:max-w-[62%] sm:shrink-0">{children}</div>
    </div>
  )
}

const PROVIDER_SHORT: Record<AiProvider, string> = { anthropic: 'Anthropic', openai: 'OpenAI', gemini: 'Gemini', local: 'Local' }
const KEY_PLACEHOLDER: Record<AiProvider, string> = { anthropic: 'sk-ant-…', openai: 'sk-…', gemini: 'API key', local: 'optional' }

/** Month-to-date spend vs cap, with a slim bar. */
export function SpendMeter({ usage }: { usage: AiSettings['usage'] }) {
  const pct = usage.cap_usd > 0 ? Math.min(100, (usage.spent_usd / usage.cap_usd) * 100) : 100
  return (
    <div className="w-full sm:w-[300px]">
      <div className="flex items-baseline justify-between text-xs">
        <span className="font-medium tabular">{money(usage.spent_usd, 'USD', { digits: 2 })} this month</span>
        <span className="text-subtle tabular">of {money(usage.cap_usd, 'USD', { digits: 0 })}</span>
      </div>
      <div className="mt-1.5 h-1.5 overflow-hidden rounded-full bg-sunken">
        <div className={`h-full rounded-full ${pct >= 100 ? 'bg-danger' : pct > 80 ? 'bg-warn' : 'bg-accent'}`} style={{ width: `${pct}%` }} />
      </div>
      <div className="mt-1 text-[11px] text-subtle tabular">
        {usage.requests} requests · {Math.round(usage.cache_read_tokens / 1000)}k cached tokens
        {usage.unpriced_requests ? ` · ${usage.unpriced_requests} without a known price` : ''}
      </div>
    </div>
  )
}

/** Settings → Ion: provider, key, model, effort, spend cap, location sharing, privacy note. Keys are write-only. */
export function IonSection() {
  const q = useAiSettings()
  const update = useUpdateAiSettings()
  const [key, setKey] = useState('')
  const [editingKey, setEditingKey] = useState(false)
  const [customModel, setCustomModel] = useState<string | null>(null)
  const [cap, setCap] = useState<string | null>(null)
  const [localUrl, setLocalUrl] = useState<string | null>(null)
  const s = q.data
  const p = s?.providers.find((x) => x.id === s.provider)
  const curated = p?.models.some((m) => m.id === p.model)

  return (
    <Card data-reveal id="ion" data-ion-settings>
      <CardHeader
        eyebrow="Assistant"
        title={
          <span className="inline-flex items-center gap-2">
            <IonMark size={24} /> Ion
          </span>
        }
        subtitle="Ask questions about your drives, charging and costs. Ion only proposes changes; you apply them."
        action={update.isPending ? <Badge>Saving…</Badge> : null}
      />
      <CardBody className="divide-y divide-line pt-1">
        {q.isError ? (
          <ErrorState error={q.error} onRetry={() => q.refetch()} />
        ) : !s || !p ? (
          <div className="space-y-3 py-3">
            <Skeleton className="h-10" />
            <Skeleton className="h-10" />
          </div>
        ) : (
          <>
            <Row label="Ion" hint="When off, Aperture contacts no AI provider at all">
              <Switch aria-label="Enable Ion" checked={s.enabled} onCheckedChange={(v) => update.mutate({ enabled: v })} />
            </Row>

            <Row label="Provider" hint={p.host ? `Only ${p.host} is contacted` : 'An OpenAI-compatible server on your private network'}>
              <Segmented<AiProvider>
                size="sm"
                ariaLabel="AI provider"
                value={s.provider}
                onChange={(v) => {
                  setEditingKey(false)
                  setCustomModel(null)
                  update.mutate({ provider: v })
                }}
                options={s.providers.map((x) => ({ value: x.id, label: PROVIDER_SHORT[x.id] }))}
              />
            </Row>

            {s.provider === 'local' ? (
              <Row label="Server URL" hint="e.g. http://ollama:11434 — private addresses only">
                <form
                  className="flex w-full gap-2 sm:w-[340px]"
                  onSubmit={(e) => {
                    e.preventDefault()
                    if (localUrl !== null) update.mutate({ local_url: localUrl }, { onSuccess: () => setLocalUrl(null) })
                  }}
                >
                  <Input aria-label="Local server URL" value={localUrl ?? s.local_url ?? ''} onChange={(e) => setLocalUrl(e.target.value)} placeholder="http://ollama:11434" className="h-9 font-mono text-sm" />
                  <Button type="submit" size="md" disabled={localUrl === null}>
                    Save
                  </Button>
                </form>
              </Row>
            ) : null}

            <Row
              label={s.provider === 'local' ? 'API key (optional)' : 'API key'}
              hint={p.key.configured ? (p.key.source === 'env' ? 'Set via environment variable' : 'Saved in secrets.env on the server') : 'Stored on the server only; never shown again'}
            >
              {p.key.configured && !editingKey ? (
                <div className="flex flex-wrap items-center gap-2">
                  <span className="inline-flex h-9 items-center gap-2 rounded-[10px] bg-inset px-3 font-mono text-sm tracking-wider">
                    <KeyRound className="size-3.5 text-muted" />
                    {maskedKey(p.key.last4)}
                  </span>
                  {p.key.source === 'env' ? (
                    <Badge tone="neutral">Set via environment</Badge>
                  ) : (
                    <>
                      <Button size="sm" variant="ghost" onClick={() => setEditingKey(true)}>
                        Replace
                      </Button>
                      <Button size="sm" variant="ghost" className="text-danger" onClick={() => update.mutate({ clear_key: true })}>
                        Remove
                      </Button>
                    </>
                  )}
                </div>
              ) : (
                <form
                  className="flex w-full gap-2 sm:w-[340px]"
                  onSubmit={(e) => {
                    e.preventDefault()
                    if (!key.trim()) return
                    update.mutate({ api_key: key.trim() }, { onSuccess: () => (setKey(''), setEditingKey(false)) })
                  }}
                >
                  <Input
                    type="password"
                    autoComplete="off"
                    spellCheck={false}
                    aria-label={`${p.label} API key`}
                    placeholder={KEY_PLACEHOLDER[s.provider]}
                    value={key}
                    onChange={(e) => setKey(e.target.value)}
                    className="h-9 font-mono text-sm"
                    disabled={!s.keys_writable}
                  />
                  <Button type="submit" size="md" disabled={!key.trim() || update.isPending}>
                    Save
                  </Button>
                </form>
              )}
            </Row>

            <Row
              label="Model"
              hint={
                p.priced
                  ? (() => {
                      const m = p.models.find((x) => x.id === p.model)
                      return m ? `${money(m.input_usd_per_mtok, 'USD')} / ${money(m.output_usd_per_mtok, 'USD')} per million tokens in / out` : null
                    })()
                  : 'Price unknown: the spend cap cannot count this model'
              }
            >
              <div className="flex flex-col items-start gap-2 sm:items-end">
                {p.models.length ? (
                  <Segmented<string>
                    size="sm"
                    ariaLabel="Model"
                    value={curated && customModel === null ? p.model : '__custom'}
                    onChange={(v) => {
                      if (v === '__custom') setCustomModel(curated ? '' : p.model)
                      else {
                        setCustomModel(null)
                        update.mutate({ model: v })
                      }
                    }}
                    options={[...p.models.map((m) => ({ value: m.id, label: m.label })), { value: '__custom', label: 'Custom' }]}
                  />
                ) : null}
                {!p.models.length || customModel !== null || !curated ? (
                  <form
                    className="flex w-full gap-2 sm:w-[300px]"
                    onSubmit={(e) => {
                      e.preventDefault()
                      const v = (customModel ?? p.model).trim()
                      if (v) update.mutate({ model: v }, { onSuccess: () => setCustomModel(null) })
                    }}
                  >
                    <Input aria-label="Model id" value={customModel ?? p.model} onChange={(e) => setCustomModel(e.target.value)} placeholder="model id" className="h-9 font-mono text-sm" />
                    <Button type="submit" size="md" variant="secondary">
                      Use
                    </Button>
                  </form>
                ) : null}
              </div>
            </Row>

            <Row label="Effort" hint="How hard the model thinks: higher is slower and costs more">
              <Segmented<AiEffort>
                size="sm"
                ariaLabel="Effort"
                value={s.effort}
                onChange={(v) => update.mutate({ effort: v })}
                options={[
                  { value: 'low', label: 'Low' },
                  { value: 'medium', label: 'Medium' },
                  { value: 'high', label: 'High' },
                ]}
              />
            </Row>

            <Row label="Monthly spend cap" hint={<SpendMeter usage={s.usage} />}>
              <form
                className="flex items-center gap-2"
                onSubmit={(e) => {
                  e.preventDefault()
                  const v = Number(cap)
                  if (cap !== null && Number.isFinite(v) && v >= 0 && v <= 1000) update.mutate({ monthly_cap_usd: v }, { onSuccess: () => setCap(null) })
                }}
              >
                <span className="text-sm text-muted">$</span>
                <Input aria-label="Monthly spend cap in USD" inputMode="decimal" value={cap ?? String(s.monthly_cap_usd)} onChange={(e) => setCap(e.target.value)} className="h-9 w-24 text-sm tabular" />
                <Button type="submit" size="md" variant="secondary" disabled={cap === null}>
                  Set
                </Button>
              </form>
            </Row>

            <Row label="Share precise locations" hint="Off: coordinates rounded to about 1 km and addresses reduced to the city">
              <Switch aria-label="Share precise locations" checked={s.share_precise_locations} onCheckedChange={(v) => update.mutate({ share_precise_locations: v })} />
            </Row>

            <div className="flex gap-3 pt-4 text-xs text-muted" data-privacy-note>
              <ShieldCheck className="mt-0.5 size-4 shrink-0 text-ok" />
              <p>
                When you ask Ion something, Aperture sends {p.host ? <>to <span className="font-medium text-fg">{p.host}</span></> : 'to your local model server'}: your question, the
                current time and time zone, and the results of the tools Ion uses (drive and charge statistics, costs, place names,
                {s.share_precise_locations ? ' precise coordinates' : ' coordinates rounded to ~1 km, addresses reduced to the city'}). Never sent: API keys,
                your VIN, drive paths or TeslaMate credentials. Nothing is changed until you tap Apply.
              </p>
            </div>
            {update.isError ? <div className="pt-2 text-xs text-danger">{(update.error as Error).message}</div> : null}
          </>
        )}
      </CardBody>
    </Card>
  )
}
