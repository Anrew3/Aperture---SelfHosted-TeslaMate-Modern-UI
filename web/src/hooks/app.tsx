import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'
import { useCars, useSettings, useUpdateSettings } from '@/api/queries'
import type { AppSettings, Car } from '@/api/types'
import { DEFAULT_UNITS, unitsFromSettings, type Units } from '@/lib/units'
import { storageGet, storageSet } from '@/lib/utils'

type Theme = AppSettings['theme']

interface AppCtx {
  units: Units
  cars: Car[]
  car: Car | undefined
  carId: number | undefined
  setCarId: (id: number) => void
  theme: Theme
  resolvedTheme: 'dark' | 'light'
  setTheme: (t: Theme) => void
}

const Ctx = createContext<AppCtx | null>(null)

const CAR_KEY = 'aperture.car'
const THEME_KEY = 'aperture.theme'

function systemDark(): boolean {
  try {
    return window.matchMedia('(prefers-color-scheme: dark)').matches
  } catch {
    return true
  }
}

export function AppProvider({ children }: { children: ReactNode }) {
  const settings = useSettings()
  const cars = useCars()
  const updateSettings = useUpdateSettings()
  const [storedCar, setStoredCar] = useState<number | undefined>(() => {
    const v = Number(storageGet(CAR_KEY))
    return Number.isFinite(v) && v > 0 ? v : undefined
  })
  const [localTheme, setLocalTheme] = useState<Theme | null>(() => (storageGet(THEME_KEY) as Theme | null) ?? null)
  const [sysDark, setSysDark] = useState(systemDark)

  useEffect(() => {
    let mq: MediaQueryList
    try {
      mq = window.matchMedia('(prefers-color-scheme: dark)')
    } catch {
      return
    }
    const on = () => setSysDark(mq.matches)
    mq.addEventListener('change', on)
    return () => mq.removeEventListener('change', on)
  }, [])

  const theme: Theme = localTheme ?? settings.data?.app.theme ?? 'light'
  const resolvedTheme = theme === 'system' ? (sysDark ? 'dark' : 'light') : theme

  useEffect(() => {
    const root = document.documentElement
    root.classList.toggle('dark', resolvedTheme === 'dark')
    root.classList.toggle('light', resolvedTheme === 'light')
    document.querySelector('meta[name="theme-color"]')?.setAttribute('content', resolvedTheme === 'dark' ? '#000000' : '#ffffff')
  }, [resolvedTheme])

  const { mutate: saveSettings } = updateSettings
  const viewOnly = settings.data?.view_only === true
  const setTheme = useCallback(
    (t: Theme) => {
      setLocalTheme(t)
      storageSet(THEME_KEY, t)
      // View-only mode: the theme stays a local (per-browser) choice; the server refuses writes.
      if (!viewOnly) saveSettings({ theme: t })
    },
    [saveSettings, viewOnly],
  )

  const list = useMemo(() => cars.data ?? [], [cars.data])
  const car = list.find((c) => c.id === storedCar) ?? list[0]
  const setCarId = useCallback((id: number) => {
    setStoredCar(id)
    storageSet(CAR_KEY, String(id))
  }, [])

  const value = useMemo<AppCtx>(
    () => ({
      units: settings.data ? unitsFromSettings(settings.data) : DEFAULT_UNITS,
      cars: list,
      car,
      carId: car?.id,
      setCarId,
      theme,
      resolvedTheme,
      setTheme,
    }),
    [settings.data, list, car, setCarId, theme, resolvedTheme, setTheme],
  )
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>
}

export function useApp(): AppCtx {
  const v = useContext(Ctx)
  if (!v) throw new Error('useApp outside AppProvider')
  return v
}
export const useUnits = () => useApp().units
/** The app context when inside AppProvider (null on the bare login page). */
export const useMaybeApp = (): AppCtx | null => useContext(Ctx)
