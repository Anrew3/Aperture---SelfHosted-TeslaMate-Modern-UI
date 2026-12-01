import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { createRouter, RouterProvider } from '@tanstack/react-router'
import { IconoirProvider } from 'iconoir-react'
import { ApiError } from '@/api/client'
import { routerBasepath } from '@/lib/base'
import { routeTree } from './routeTree.gen'
import './styles.css'

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 30_000,
      refetchOnWindowFocus: false,
      retry: (count, err) => !(err instanceof ApiError && err.status >= 400 && err.status < 500) && count < 2,
    },
  },
})

// Iconoir defaults (Apple-style line icons): 1.5 stroke, 20px in list rows, currentColor.
// Dense UI (buttons, chips, table cells) sizes icons down to 18/16px with Tailwind size-* classes,
// which win over these width/height attributes.
const ICON_DEFAULTS = { strokeWidth: 1.5, width: 20, height: 20, color: 'currentColor' } as const

const router = createRouter({
  routeTree,
  basepath: routerBasepath(),
  context: { queryClient },
  defaultPreload: 'intent',
  scrollRestoration: true,
  defaultViewTransition: true,
})

// A navigation that starts while the previous view transition is still running makes the browser
// skip the old one and reject its promises ("Transition was skipped"). That is expected on fast
// clicks, not an error; keep it out of the console.
window.addEventListener('unhandledrejection', (e) => {
  const r = e.reason as { name?: string; message?: string } | null
  if (r?.name === 'AbortError' && /transition was skipped/i.test(r.message ?? '')) e.preventDefault()
})

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router
  }
}

async function start() {
  if (import.meta.env.VITE_MOCK === '1') {
    if (import.meta.env.VITE_DEMO === '1') (await import('./demo/state')).resetDemoSession()
    const { startMocks } = await import('./mocks/browser')
    await startMocks()
  }
  createRoot(document.getElementById('root')!).render(
    <StrictMode>
      <IconoirProvider iconProps={ICON_DEFAULTS}>
        <QueryClientProvider client={queryClient}>
          <RouterProvider router={router} />
        </QueryClientProvider>
      </IconoirProvider>
    </StrictMode>,
  )
}
void start()
