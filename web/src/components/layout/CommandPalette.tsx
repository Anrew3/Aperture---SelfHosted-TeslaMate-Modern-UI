import { Command } from 'cmdk'
import * as D from '@radix-ui/react-dialog'
import { useNavigate } from '@tanstack/react-router'
import { BatteryCharging, HalfMoon, PathArrow as RouteIcon, Search, SunLight } from 'iconoir-react'
import { useEffect, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '@/api/client'
import { useApp, useUnits } from '@/hooks/app'
import { dateTime, fmt, money, placeName } from '@/lib/format'
import { NAV } from './nav'
import { useAsk } from '@/components/ai/ask-context'
import { IonMark } from '@/components/ai/IonMark'

export function CommandPalette({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const navigate = useNavigate()
  const { carId, resolvedTheme, setTheme } = useApp()
  const units = useUnits()
  const [search, setSearch] = useState('')
  const { ask } = useAsk()

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        onOpenChange(!open)
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [open, onOpenChange])

  const drives = useQuery({ queryKey: ['palette', 'drives', carId], queryFn: () => api.drives(carId!, { limit: 25 }), enabled: open && carId != null, staleTime: 60_000 })
  const charges = useQuery({ queryKey: ['palette', 'charges', carId], queryFn: () => api.charges(carId!, { limit: 25 }), enabled: open && carId != null, staleTime: 60_000 })

  const go = (fn: () => void) => {
    onOpenChange(false)
    setSearch('')
    fn()
  }
  const item = 'flex cursor-pointer items-center gap-3 rounded-[10px] px-3 py-2.5 text-[15px] aria-selected:bg-elev [&_svg]:size-4 [&_svg]:text-muted'
  const group = 'px-1 py-1 [&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:pb-1 [&_[cmdk-group-heading]]:pt-2 [&_[cmdk-group-heading]]:text-[11px] [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:uppercase [&_[cmdk-group-heading]]:tracking-wide [&_[cmdk-group-heading]]:text-subtle'

  return (
    <D.Root open={open} onOpenChange={onOpenChange}>
      <D.Portal>
        <D.Overlay className="fixed inset-0 z-50 bg-black/30" />
        <D.Content className="fixed left-1/2 top-[12vh] z-50 w-[calc(100%-2rem)] max-w-xl -translate-x-1/2 overflow-hidden rounded-[20px] bg-popover shadow-pop focus:outline-none">
          <D.Title className="sr-only">Command palette</D.Title>
          <D.Description className="sr-only">Jump to pages, drives and charges</D.Description>
          <Command label="Command palette" loop>
            <div className="flex items-center gap-2 border-b border-line px-5">
              <Search className="size-4 text-subtle" />
              <Command.Input value={search} onValueChange={setSearch} placeholder="Jump to page, drive, charge…" className="h-14 flex-1 bg-transparent text-[17px] outline-none placeholder:text-subtle" />
            </div>
            <Command.List className="max-h-[60vh] overflow-y-auto p-1">
              <Command.Empty className="px-4 py-8 text-center text-sm text-muted">No results.</Command.Empty>
              <Command.Group heading="Ion" className={group}>
                <Command.Item
                  value={`ask ion ${search}`}
                  onSelect={() => {
                    const q = search.trim()
                    go(() => ask(q || undefined))
                  }}
                  className={item}
                >
                  <IonMark size={18} />
                  <span className="min-w-0 flex-1 truncate">{search.trim() ? <>Ask Ion: <span className="text-muted">{search.trim()}</span></> : 'Ask Ion'}</span>
                  <span className="shrink-0 text-xs text-subtle">⏎</span>
                </Command.Item>
              </Command.Group>
              <Command.Group heading="Pages" className={group}>
                {NAV.map((n) => (
                  <Command.Item key={n.to} value={`page ${n.label}`} onSelect={() => go(() => void navigate({ to: n.to }))} className={item}>
                    <n.icon /> {n.label}
                  </Command.Item>
                ))}
                <Command.Item value="toggle theme dark light" onSelect={() => go(() => setTheme(resolvedTheme === 'dark' ? 'light' : 'dark'))} className={item}>
                  {resolvedTheme === 'dark' ? <SunLight /> : <HalfMoon />} Toggle theme
                </Command.Item>
              </Command.Group>
              {drives.data?.items.length ? (
                <Command.Group heading="Recent drives" className={group}>
                  {drives.data.items.map((d) => (
                    <Command.Item
                      key={d.id}
                      value={`drive ${d.id} ${placeName(d.start)} ${placeName(d.end)} ${dateTime(d.start_date)}`}
                      onSelect={() => go(() => void navigate({ to: '/drives/$id', params: { id: String(d.id) } }))}
                      className={item}
                    >
                      <RouteIcon />
                      <span className="min-w-0 flex-1 truncate">
                        {placeName(d.start)} → {placeName(d.end)}
                      </span>
                      <span className="shrink-0 text-xs text-subtle">
                        {fmt.dist(d.distance_km, units, 1)} · {dateTime(d.start_date)}
                      </span>
                    </Command.Item>
                  ))}
                </Command.Group>
              ) : null}
              {charges.data?.items.length ? (
                <Command.Group heading="Recent charges" className={group}>
                  {charges.data.items.map((c) => (
                    <Command.Item
                      key={c.id}
                      value={`charge ${c.id} ${placeName(c.place)} ${dateTime(c.start_date)}`}
                      onSelect={() => go(() => void navigate({ to: '/charging/$id', params: { id: String(c.id) } }))}
                      className={item}
                    >
                      <BatteryCharging />
                      <span className="min-w-0 flex-1 truncate">{placeName(c.place)}</span>
                      <span className="shrink-0 text-xs text-subtle">
                        {fmt.kwh(c.energy_added_kwh)} · {money(c.cost, units.currency)} · {dateTime(c.start_date)}
                      </span>
                    </Command.Item>
                  ))}
                </Command.Group>
              ) : null}
            </Command.List>
          </Command>
        </D.Content>
      </D.Portal>
    </D.Root>
  )
}
