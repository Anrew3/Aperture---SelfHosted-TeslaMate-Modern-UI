import { Link, useRouterState } from '@tanstack/react-router'
import { Search } from 'iconoir-react'
import { useState, type ReactNode } from 'react'
import { cn } from '@/lib/utils'
import { NAV } from './nav'
import { CarSelector } from './CarSelector'
import { ThemeToggle } from './ThemeToggle'
import { CommandPalette } from './CommandPalette'
import { AskProvider } from '@/components/ai/ask-context'
import { AskButton, AskSheet } from '@/components/ai/AskSheet'
import { SchemaBanner } from './SchemaBanner'
import { MirrorBanner } from './MirrorBanner'
import { SessionBanner } from './SessionBanner'
import { UserMenu } from './UserMenu'
import { UltraSecureShield } from '@/components/settings/SettingsPages'
import { ViewOnlyPill } from '@/components/common/ViewOnly'

const navGlass = 'bg-nav backdrop-blur-[20px] backdrop-saturate-[180%]'

export function AppShell({ children }: { children: ReactNode }) {
  const [paletteOpen, setPaletteOpen] = useState(false)
  const pathname = useRouterState({ select: (s) => s.location.pathname })
  const isActive = (to: string, also: readonly string[] = []) => (to === '/' ? pathname === '/' : [to, ...also].some((p) => pathname.startsWith(p)))

  return (
    <AskProvider>
    <div className="flex min-h-full flex-col">
      <header data-noprint className={cn('sticky top-0 z-30 h-[52px] border-b border-line', navGlass)}>
        <div className="mx-auto grid h-full max-w-[1200px] grid-cols-[1fr_auto] items-center md:grid-cols-[1fr_auto_1fr] gap-4 px-5">
          <div className="min-w-0">
            <CarSelector />
          </div>
          <nav className="hidden items-center gap-1 md:flex" aria-label="Main">
            {NAV.map((n) => (
              <Link
                key={n.to}
                to={n.to}
                className={cn(
                  'rounded-full px-3.5 py-1.5 text-sm font-medium transition-colors duration-200',
                  isActive(n.to, 'also' in n ? n.also : []) ? 'bg-sunken text-fg' : 'text-muted hover:text-fg',
                )}
              >
                {n.label}
              </Link>
            ))}
          </nav>
          <div className="flex items-center justify-end gap-1">
            <button
              type="button"
              onClick={() => setPaletteOpen(true)}
              className="grid size-9 place-items-center rounded-full text-muted transition-colors hover:bg-sunken hover:text-fg"
              aria-label="Search (⌘K)"
              title="Search (⌘K)"
            >
              <Search className="size-[18px]" />
            </button>
            <ViewOnlyPill className="mr-1" />
            <UltraSecureShield />
            <ThemeToggle />
            <div className="ml-1">
              <UserMenu />
            </div>
          </div>
        </div>
      </header>
      {/* One sticky stack under the top bar, so ribbons never overlap; a hairline between two. */}
      <div data-banners className="sticky top-[52px] z-20 empty:hidden [&>*+*]:border-t [&>*+*]:border-line">
        <SessionBanner />
        <SchemaBanner />
        <MirrorBanner />
      </div>

      <main className="mx-auto w-full max-w-[1200px] flex-1 px-5 pb-28 pt-8 md:pb-20 md:pt-12">{children}</main>

      {/* Phone tab bar */}
      <nav className={cn('pb-safe fixed inset-x-0 bottom-0 z-40 border-t border-line md:hidden', navGlass)} aria-label="Main">
        <div className="grid grid-cols-7">
          {NAV.map((n) => {
            const active = isActive(n.to, 'also' in n ? n.also : [])
            return (
              <Link key={n.to} to={n.to} className={cn('flex flex-col items-center gap-0.5 pb-1.5 pt-2 text-[10px] font-medium', active ? 'text-accent' : 'text-subtle')}>
                <n.icon className="size-[22px]" strokeWidth={active ? 2 : 1.6} />
                {n.short}
              </Link>
            )
          })}
        </div>
      </nav>
      <CommandPalette open={paletteOpen} onOpenChange={setPaletteOpen} />
      <AskButton />
      <AskSheet />
    </div>
    </AskProvider>
  )
}
