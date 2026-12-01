// MSW browser worker — only imported (dynamically) when VITE_MOCK=1.
import { setupWorker } from 'msw/browser'
import { handlers } from './handlers'

export async function startMocks(): Promise<void> {
  const worker = setupWorker(...handlers)
  await worker.start({
    onUnhandledFrame: 'bypass', // msw 3: renamed from onUnhandledRequest
    quiet: true,
    serviceWorker: { url: '/mockServiceWorker.js' },
  })
}
