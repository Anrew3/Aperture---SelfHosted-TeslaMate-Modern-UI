import { createRootRouteWithContext, Outlet, useNavigate, useRouterState } from '@tanstack/react-router'
import { onlineManager, type QueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'
import { api, onUnauthorized } from '@/api/client'
import { session, useSession } from '@/lib/session'
import { AppProvider } from '@/hooks/app'
import { AppShell } from '@/components/layout/AppShell'
import { TooltipProvider } from '@/components/ui/tooltip'
import { EmptyState } from '@/components/ui/states'
import { Button } from '@/components/ui/button'
import { Compass } from 'lucide-react'
import { configureMotion, useReducedMotion } from '@/hooks/useMotion'

export const Route = createRootRouteWithContext<{ queryClient: QueryClient }>()({
  component: Root,
  notFoundComponent: () => (
    <EmptyState
      icon={<Compass />}
      title="Page not found"
      hint="That page doesn’t exist."
      action={
        <Button asChild variant="secondary" size="sm">
          <a href="/">Go to dashboard</a>
        </Button>
      }
    />
  ),
})

function Root() {
  const navigate = useNavigate()
  const pathname = useRouterState({ select: (s) => s.location.pathname })
  const reduced = useReducedMotion()
  const { expired } = useSession()
  useEffect(() => configureMotion(reduced), [reduced])
  // Learn the auth mode early so 401s / network errors are interpreted correctly.
  useEffect(() => {
    api
      .me()
      .then((m) => session.setAuthMode(m.auth_mode))
      .catch(() => undefined)
  }, [])
  // Pause polling and refetches while the proxy session is expired (until the user reloads).
  useEffect(() => {
    if (expired) onlineManager.setOnline(false)
  }, [expired])
  useEffect(
    () =>
      onUnauthorized(() => {
        if (window.location.pathname !== '/login') void navigate({ to: '/login', search: { next: window.location.pathname } })
      }),
    [navigate],
  )
  if (pathname === '/login') return <Outlet />
  return (
    <AppProvider>
      <TooltipProvider>
        <AppShell>
          <Outlet />
        </AppShell>
      </TooltipProvider>
    </AppProvider>
  )
}
