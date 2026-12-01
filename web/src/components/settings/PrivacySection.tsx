import { useState } from 'react'
import { Lock } from 'lucide-react'
import { useAiSettings, useCarControl, useHealth, useSecurity, useUpdateAiSettings, useUpdateSecurity } from '@/api/queries'
import { Switch } from '@/components/ui/switch'
import { ConfirmDialog } from '@/components/ui/dialog'
import { ErrorState } from '@/components/ui/states'
import {
  CLOUDFLARE_NOTE, CONFIRM_OFF, INTERNET_SERVICES, LOCKED_NOTE, ULTRA_DESCRIPTION, confirmOffText, toggleUltra, ultraView,
} from '@/lib/ultraSecure'
import { CarControlCard } from './CarControlSection'
import { IconTile, LoadingRows, SettingsGroup, SettingsRow } from './ios'

/** The three switches: Ultra Secure Mode (master) with Internet Access and Vehicle Controls underneath. */
export function UltraSecureGroup() {
  const q = useSecurity()
  const update = useUpdateSecurity()
  const [confirming, setConfirming] = useState(false)
  const s = q.data
  const v = ultraView(s)
  const onUltra = (want: boolean) => {
    const a = toggleUltra(s, want)
    if (a.kind === 'put') update.mutate(a.patch)
    else if (a.kind === 'confirm') setConfirming(true)
  }
  const controlsHint = !s
    ? null
    : s.car_control !== 'enabled'
      ? `Not available: ${s.car_control_reason === 'not compiled in' ? 'this build has no car-control feature' : 'APERTURE_CAR_CONTROL is off'}. Aperture is read-only.`
      : s.ultra_secure || s.locked
        ? 'Compiled in and enabled, but forced off by Ultra Secure Mode. Nothing can be sent to the car.'
        : s.vehicle_controls
          ? 'Compiled in and enabled. Every command still needs your confirmation.'
          : 'Compiled in and enabled, but switched off here. Nothing can be sent to the car.'

  return (
    <>
      <SettingsGroup
        data-ultra-secure
        data-state={v.locked ? 'locked' : v.ultra.checked ? 'on' : 'off'}
        footer={
          v.locked ? (
            <span className="inline-flex items-center gap-1.5 font-medium text-fg" data-locked-note>
              <Lock className="size-3.5" /> {LOCKED_NOTE}
            </span>
          ) : (
            'Turning it on takes effect at once. Turning it off asks you to confirm.'
          )
        }
      >
        {q.isError ? (
          <div className="p-4">
            <ErrorState error={q.error} onRetry={() => q.refetch()} />
          </div>
        ) : !s ? (
          <LoadingRows n={3} />
        ) : (
          <>
            <SettingsRow
              sid="privacy.ultra"
              icon={<IconTile icon="shield" tone="fg" className="size-[40px] rounded-[10px] [&_svg]:size-[22px]" />}
              label={<span className="text-[17px] font-semibold">Ultra Secure Mode</span>}
              hint={ULTRA_DESCRIPTION}
              className="py-4"
            >
              <Switch aria-label="Ultra Secure Mode" checked={v.ultra.checked} disabled={v.ultra.disabled || update.isPending} onCheckedChange={onUltra} />
            </SettingsRow>
            <SettingsRow
              sid="privacy.internet"
              label="Internet Access"
              hint={
                <>
                  {v.internet.checked ? 'Turning it off blocks:' : 'Blocked now:'}{' '}
                  <span data-blocked-services>{INTERNET_SERVICES.map((x) => x.label).join(', ')}</span>. {CLOUDFLARE_NOTE}
                </>
              }
            >
              <Switch
                aria-label="Internet Access"
                checked={v.internet.checked}
                disabled={v.internet.disabled || update.isPending}
                onCheckedChange={(on) => update.mutate({ internet_access: on })}
              />
            </SettingsRow>
            <SettingsRow
              sid="privacy.controls"
              label="Vehicle Controls"
              hint={
                <>
                  {controlsHint}
                </>
              }
            >
              <Switch
                aria-label="Vehicle Controls"
                checked={v.controls.checked}
                disabled={v.controls.disabled || update.isPending}
                onCheckedChange={(on) => update.mutate({ vehicle_controls: on })}
              />
            </SettingsRow>
            {update.isError ? <div className="px-4 py-2 text-xs text-danger">{(update.error as Error).message}</div> : null}
          </>
        )}
      </SettingsGroup>
      {s ? (
        <ConfirmDialog
          open={confirming}
          onOpenChange={setConfirming}
          title="Turn off Ultra Secure Mode?"
          description={confirmOffText(s)}
          confirmLabel="Turn Off"
          destructive
          onConfirm={() => update.mutate(CONFIRM_OFF)}
        />
      ) : null}
    </>
  )
}

/** Settings → Privacy & Security. */
export function PrivacySection({ advanced = false }: { advanced?: boolean }) {
  if (advanced) return <PrivacyAdvanced />
  return (
    <>
      <UltraSecureGroup />
      <PrivacyGroup />
    </>
  )
}

function PrivacyGroup() {
  const ai = useAiSettings()
  const update = useUpdateAiSettings()
  return (
    <SettingsGroup title="Privacy" footer="Ion only sees what its tools return. API keys, drive paths and TeslaMate credentials are never sent.">
      <SettingsRow
        sid="privacy.location"
        label="Location sharing for Ion"
        hint={ai.data?.share_precise_locations ? 'Precise coordinates are shared with the AI provider' : 'Coordinates rounded to about 1 km, addresses reduced to the city'}
      >
        <Switch
          aria-label="Share precise locations with Ion"
          checked={!!ai.data?.share_precise_locations}
          disabled={!ai.data}
          onCheckedChange={(on) => update.mutate({ share_precise_locations: on })}
        />
      </SettingsRow>
      <SettingsRow sid="privacy.vin" label="VIN masking" hint="The API only ever returns the last 6 characters of your VIN. The full VIN never leaves the server, except to NHTSA if you turn on VIN decode.">
        <span className="font-mono text-sm text-muted">***********000000</span>
      </SettingsRow>
    </SettingsGroup>
  )
}

function PrivacyAdvanced() {
  const health = useHealth()
  const sec = useSecurity()
  const cc = useCarControl()
  const e = health.data?.egress
  return (
    <>
      <SettingsGroup
        title="Network"
        footer={
          <>
            Compare the fingerprint with the value in the release notes. A different value means the binary was built from a modified network policy (docs/NETWORK.md).
          </>
        }
      >
        <SettingsRow sid="privacy.fingerprint" label="Egress fingerprint" stack hint={<span className="break-all font-mono text-[12px]">{e?.fingerprint ?? '—'}</span>} />
        <SettingsRow
          sid="privacy.egress"
          label="Network destinations"
          stack
          hint={
            e ? (
              <>
                Internet: {e.internet_access ? (e.external.length ? e.external.join(', ') : 'none (no online feature is on)') : 'off'}
                <br />
                Your Docker network: {e.internal.length ? e.internal.join(', ') : 'none'}
                {e.tailnet ? ' · tailnet allowed' : ''}
              </>
            ) : (
              '—'
            )
          }
        />
      </SettingsGroup>
      {sec.data?.car_control === 'enabled' ? <CarControlCard commands={cc.commands} /> : null}
    </>
  )
}
