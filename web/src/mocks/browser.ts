// MSW browser worker — only imported (dynamically) when VITE_MOCK=1.
import { setupWorker } from 'msw/browser'
import { BASE, withBase } from '@/lib/base'

export async function startMocks(): Promise<void> {
  // Load the demo dataset's small files first: the handler modules build their tables from it on import.
  const { initData } = await import('./data')
  await initData()
  const { handlers } = await import('./handlers')
  const worker = setupWorker(...handlers)
  await worker.start({
    onUnhandledFrame: 'bypass', // msw 3: renamed from onUnhandledRequest
    quiet: true,
    // Under the Pages demo base the worker (and its scope) live at /aperture/.
    serviceWorker: { url: withBase('/mockServiceWorker.js'), options: { scope: BASE } },
  })
}
