// MSW browser worker — only imported (dynamically) when VITE_MOCK=1.
import { setupWorker } from 'msw/browser'
import { BASE, withBase } from '@/lib/base'
import { handlers } from './handlers'

export async function startMocks(): Promise<void> {
  const worker = setupWorker(...handlers)
  await worker.start({
    onUnhandledFrame: 'bypass', // msw 3: renamed from onUnhandledRequest
    quiet: true,
    // Under the Pages demo base the worker (and its scope) live at /aperture/.
    serviceWorker: { url: withBase('/mockServiceWorker.js'), options: { scope: BASE } },
  })
}
