import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { useState, lazy, Suspense } from 'react'
import { Activity, Database, Hexagon, LogOut, Palette, Radio, Ruler, User } from 'lucide-react'
import { api } from '@/api/client'
import { useHealth, useMe, useSettings, useUpdateSettings } from '@/api/queries'
import type { AppSettings } from '@/api/types'
import { useApp } from '@/hooks/app'
import { Reveal } from '@/components/fx/reveal'
import { AnimatedTabs } from '@/components/fx/animated-tabs'
import { PageHeader } from '@/components/common/PageHeader'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Select } from '@/components/ui/select'
import { Slider } from '@/components/ui/slider'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorState } from '@/components/ui/states'
import { money } from '@/lib/format'
import { canSignOut, signOut, ssoProviderName } from '@/lib/session'
import { DcfcSection } from '@/components/settings/DcfcSection'
import { TeslaFleetSection } from '@/components/settings/TeslaFleetSection'
import { CarControlSection } from '@/components/settings/CarControlSection'
import { InsightsSection } from '@/components/settings/InsightsSection'
import { ParkingSection } from '@/components/settings/ParkingSection'
import { NotificationsSection } from '@/components/settings/NotificationsSection'
import { IonSection } from '@/components/settings/IonSection'
import { McpSection } from '@/components/settings/McpSection'
import { VehicleSection } from '@/components/settings/VehicleSection'

export const Route = createFileRoute('/settings')({ component: SettingsPage })

const CURRENCIES = ['USD', 'EUR', 'GBP', 'CHF', 'NOK', 'SEK', 'DKK', 'PLN', 'CAD', 'AUD', 'NZD', 'JPY', 'CNY', 'KRW', 'INR', 'BRL', 'MXN', 'ZAR']

function Row({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-2 py-3 sm:flex-row sm:items-center sm:justify-between">
      <div>
        <div className="text-sm font-medium">{label}</div>
        {hint ? <div className="text-xs text-subtle">{hint}</div> : null}
      </div>
      <div className="sm:max-w-[60%]">{children}</div>
    </div>
  )
}

// Pages demo only (compiled out of the normal build).
const DemoNote = import.meta.env.VITE_DEMO === '1' ? lazy(() => import('@/demo/DemoChrome').then((m) => ({ default: m.DemoSettingsNote }))) : null

function SettingsPage() {
  const s = useSettings()
  const me = useMe()
  const health = useHealth()
  const update = useUpdateSettings()
  const { theme, setTheme } = useApp()
  const navigate = useNavigate()
  const [resLocal, setRes] = useState<number | null>(null)
  const res = resLocal ?? s.data?.app.heatmap_default_resolution ?? null
  const put = (p: Partial<AppSettings>) => update.mutate(p)

  return (
    <Reveal className="mx-auto max-w-3xl space-y-10">
      <PageHeader title="Settings" subtitle="Preferences for this Aperture instance" />
      {DemoNote ? (
        <Suspense fallback={null}>
          <DemoNote />
        </Suspense>
      ) : null}
      {s.isError ? (
        <Card>
          <ErrorState error={s.error} onRetry={() => s.refetch()} />
        </Card>
      ) : (
        <>
          <Card data-reveal>
            <CardHeader title="Preferences" icon={<Palette />} action={update.isPending ? <Badge>Saving…</Badge> : update.isSuccess ? <Badge tone="ok">Saved</Badge> : null} />
            <CardBody className="divide-y divide-line pt-0">
              <Row label="Theme">
                <AnimatedTabs
                  size="sm"
                  ariaLabel="Theme"
                  value={theme}
                  onChange={setTheme}
                  options={[
                    { value: 'system', label: 'System' },
                    { value: 'dark', label: 'Dark' },
                    { value: 'light', label: 'Light' },
                  ]}
                />
              </Row>
              <Row label="Currency" hint={s.data ? `Example: ${money(1234.5, s.data.app.currency)}` : undefined}>
                {s.data ? (
                  <Select
                    ariaLabel="Currency"
                    className="w-40"
                    value={s.data.app.currency}
                    onValueChange={(v) => put({ currency: v })}
                    options={[...new Set([s.data.app.currency, ...CURRENCIES])].map((c) => ({ value: c, label: c }))}
                  />
                ) : (
                  <Skeleton className="h-9 w-40" />
                )}
              </Row>
              <Row label="Heat-map detail" hint="Default H3 resolution (6 = coarse, 11 = street level)">
                <div className="flex w-56 items-center gap-3">
                  <Hexagon className="size-4 text-muted" />
                  <Slider min={6} max={11} step={1} value={[res ?? 9]} onValueChange={([v]) => setRes(v)} onValueCommit={([v]) => put({ heatmap_default_resolution: v })} aria-label="Default heat-map resolution" />
                  <span className="w-5 font-mono text-sm tabular">{res ?? '—'}</span>
                </div>
              </Row>
              {update.isError ? <div className="py-2 text-xs text-danger">{(update.error as Error).message}</div> : null}
            </CardBody>
          </Card>

          <Card data-reveal>
            <CardHeader title="TeslaMate units" icon={<Ruler />} subtitle="Read from TeslaMate; change them in TeslaMate’s settings." />
            <CardBody className="grid grid-cols-2 gap-3 sm:grid-cols-4">
              {s.data ? (
                <>
                  <Info label="Distance" value={s.data.teslamate.unit_of_length === 'mi' ? 'Miles' : 'Kilometres'} />
                  <Info label="Temperature" value={s.data.teslamate.unit_of_temperature === 'F' ? '°F' : '°C'} />
                  <Info label="Range" value={s.data.teslamate.preferred_range === 'ideal' ? 'Ideal' : 'Rated'} />
                  <Info label="Language" value={s.data.teslamate.language} />
                </>
              ) : (
                [0, 1, 2, 3].map((i) => <Skeleton key={i} className="h-14" />)
              )}
            </CardBody>
          </Card>
        </>
      )}

      <Card data-reveal>
        <CardHeader title="System" icon={<Activity />} />
        <CardBody className="grid grid-cols-2 gap-3 sm:grid-cols-4">
          {health.data ? (
            <>
              <Info label="Status" value={<Badge tone={health.data.status === 'ok' ? 'ok' : 'warn'}>{health.data.status}</Badge>} />
              <Info label="Database" value={<Status ok={health.data.db} icon={<Database className="size-3.5" />} />} />
              <Info label="MQTT" value={<Status ok={health.data.mqtt} icon={<Radio className="size-3.5" />} />} />
              <Info label="Version" value={<span className="font-mono text-xs">{health.data.version}</span>} />
              <Info label="TeslaMate schema" value={<span className="font-mono text-xs">{health.data.teslamate_schema_version ?? '—'}</span>} className="col-span-2" />
            </>
          ) : health.isError ? (
            <div className="col-span-full">
              <ErrorState error={health.error} onRetry={() => health.refetch()} />
            </div>
          ) : (
            [0, 1, 2, 3].map((i) => <Skeleton key={i} className="h-14" />)
          )}
        </CardBody>
      </Card>

      <Card data-reveal>
        <CardHeader eyebrow="Account" title="Signed in" />
        <CardBody className="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
          {me.data ? (
            <div className="flex min-w-0 items-center gap-3">
              <div className="grid size-11 shrink-0 place-items-center rounded-full bg-inset text-[17px] font-semibold">
                {(me.data.user ?? '?').trim().charAt(0).toUpperCase() || <User className="size-5" />}
              </div>
              <div className="min-w-0">
                <div className="truncate text-[17px] font-medium">
                  {me.data.user ? (
                    <>
                      Signed in as <span className="font-semibold">{me.data.user}</span>
                    </>
                  ) : (
                    'Not signed in'
                  )}
                </div>
                <div className="text-sm text-muted">via {ssoProviderName(me.data.auth_mode)}</div>
                {me.data.auth_mode === 'cloudflare_access' ? (
                  <div className="mt-1 text-xs text-subtle">Signing out ends your Cloudflare Access session for all apps of your team.</div>
                ) : null}
              </div>
            </div>
          ) : (
            <Skeleton className="h-11 w-64" />
          )}
          {canSignOut(me.data) && me.data ? (
            <Button
              variant="secondary"
              onClick={async () => {
                const r = await signOut(me.data, { logout: api.logout, assign: (u) => window.location.assign(u) })
                if (r === 'login') void navigate({ to: '/login' })
              }}
            >
              <LogOut /> Sign out
            </Button>
          ) : null}
        </CardBody>
      </Card>

      <IonSection />
      <McpSection />
      <VehicleSection />
      <InsightsSection />
      <ParkingSection />
      <NotificationsSection />
      <DcfcSection />
      <TeslaFleetSection />

      <CarControlSection />
    </Reveal>
  )
}

function Info({ label, value, className }: { label: string; value: React.ReactNode; className?: string }) {
  return (
    <div className={`rounded-lg bg-inset px-4 py-3 ${className ?? ''}`}>
      <div className="text-[11px] text-subtle">{label}</div>
      <div className="mt-1 text-sm font-medium">{value}</div>
    </div>
  )
}
function Status({ ok, icon }: { ok: boolean; icon: React.ReactNode }) {
  return (
    <span className={`inline-flex items-center gap-1.5 ${ok ? 'text-ok' : 'text-danger'}`}>
      {icon} {ok ? 'Connected' : 'Down'}
    </span>
  )
}
