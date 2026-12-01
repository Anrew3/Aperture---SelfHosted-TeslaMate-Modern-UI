import { createRootRouteWithContext, Outlet, useNavigate, useRouterState } from '@tanstack/react-router'
import type { QueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'
import { onUnauthorized } from '@/api/client'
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
  useEffect(() => configureMotion(reduced), [reduced])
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
