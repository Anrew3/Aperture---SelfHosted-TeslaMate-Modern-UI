// View-only mode (Settings → Privacy & Security, or APERTURE_VIEW_ONLY=on): the backend refuses every
// mutating request with 403 view_only, so the UI hides every control that would send one.
import { Link } from '@tanstack/react-router'
import { Eye } from 'iconoir-react'
import type { ReactNode } from 'react'
import { useSettings } from '@/api/queries'
import { cn } from '@/lib/utils'

export const VIEW_ONLY_LABEL = 'View-only'
export const VIEW_ONLY_NOTE = 'View-only mode is on. Aperture only displays data; nothing can be changed.'

/** Whether View-only mode is on (from GET /settings; false until it has loaded). */
export function useViewOnly(): boolean {
  return useSettings().data?.view_only === true
}

/** Renders `children` only while View-only mode is off (else `fallback`). */
export function EditOnly({ children, fallback = null }: { children: ReactNode; fallback?: ReactNode }) {
  return <>{useViewOnly() ? fallback : children}</>
}

/**
 * Wraps a block of form controls: while View-only mode is on every input, switch and button
 * inside is disabled (native `<fieldset disabled>`), so values stay readable but nothing is actionable.
 */
export function ViewOnlyFieldset({ children, className }: { children: ReactNode; className?: string }) {
  const viewOnly = useViewOnly()
  return (
    <fieldset disabled={viewOnly} data-view-only={viewOnly ? '' : undefined} className={cn('m-0 min-w-0 border-0 p-0', className)}>
      {children}
    </fieldset>
  )
}

/** Small inline note shown where an editor would be. */
export function ViewOnlyNote({ children = VIEW_ONLY_NOTE, className }: { children?: ReactNode; className?: string }) {
  return (
    <p data-view-only-note className={cn('inline-flex items-center gap-1.5 text-xs text-muted', className)}>
      <Eye className="size-3.5 shrink-0" aria-hidden />
      {children}
    </p>
  )
}

/** The subtle "View-only" pill in the top bar (links to Privacy & Security). */
export function ViewOnlyPill({ className }: { className?: string }) {
  if (!useViewOnly()) return null
  return (
    <Link
      to="/settings/$section"
      params={{ section: 'privacy' }}
      data-view-only-pill
      title={VIEW_ONLY_NOTE}
      aria-label={VIEW_ONLY_NOTE}
      className={cn(
        'inline-flex h-7 items-center gap-1 rounded-full border border-line px-2.5 text-xs font-medium text-accent transition-colors hover:bg-sunken',
        className,
      )}
    >
      <Eye className="size-3.5" aria-hidden />
      {VIEW_ONLY_LABEL}
    </Link>
  )
}
