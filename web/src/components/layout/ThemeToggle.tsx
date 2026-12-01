import { Moon, Sun } from 'lucide-react'
import { useApp } from '@/hooks/app'

export function ThemeToggle() {
  const { resolvedTheme, setTheme } = useApp()
  const dark = resolvedTheme === 'dark'
  return (
    <button
      type="button"
      onClick={() => setTheme(dark ? 'light' : 'dark')}
      className="grid size-9 place-items-center rounded-full text-muted transition-colors hover:bg-sunken hover:text-fg"
      aria-label={dark ? 'Switch to light theme' : 'Switch to dark theme'}
    >
      {dark ? <Sun className="size-[18px]" /> : <Moon className="size-[18px]" />}
    </button>
  )
}
