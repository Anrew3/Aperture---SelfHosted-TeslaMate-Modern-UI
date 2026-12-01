import * as DM from '@radix-ui/react-dropdown-menu'
import { useNavigate } from '@tanstack/react-router'
import { LogOut } from 'iconoir-react'
import { api } from '@/api/client'
import { useMe } from '@/api/queries'
import { canSignOut, signOut, ssoProviderName } from '@/lib/session'

/** Avatar (initial) with identity and sign-out; hidden when there is no user. */
export function UserMenu() {
  const me = useMe()
  const navigate = useNavigate()
  const m = me.data
  if (!m?.user) return null
  const initial = m.user.trim().charAt(0).toUpperCase() || '?'
  const doSignOut = async () => {
    const r = await signOut(m, { logout: api.logout, assign: (u) => window.location.assign(u) })
    if (r === 'login') void navigate({ to: '/login' })
  }
  return (
    <DM.Root>
      <DM.Trigger
        className="grid size-7 place-items-center rounded-full bg-sunken text-[13px] font-semibold text-fg transition-colors hover:bg-[color-mix(in_oklab,var(--bg-sunken)_90%,black)] focus:outline-none focus-visible:ring-4 focus-visible:ring-accent/25"
        aria-label={`Account: ${m.user}`}
      >
        {initial}
      </DM.Trigger>
      <DM.Portal>
        <DM.Content align="end" sideOffset={8} className="z-50 w-64 rounded-[14px] bg-popover p-1.5 shadow-pop">
          <div className="px-3 py-2">
            <div className="truncate text-sm font-semibold">{m.user}</div>
            <div className="text-xs text-muted">via {ssoProviderName(m.auth_mode)}</div>
          </div>
          {canSignOut(m) ? (
            <DM.Item
              onSelect={() => void doSignOut()}
              className="flex cursor-pointer items-center gap-2 rounded-[10px] px-3 py-2 text-sm outline-none data-[highlighted]:bg-elev"
            >
              <LogOut className="size-4 text-muted" /> Sign out
            </DM.Item>
          ) : null}
        </DM.Content>
      </DM.Portal>
    </DM.Root>
  )
}
