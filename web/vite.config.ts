/// <reference types="vitest/config" />
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { tanstackRouter } from '@tanstack/router-plugin/vite'
import { fileURLToPath, URL } from 'node:url'
import { copyFileSync, createReadStream, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import type { Plugin } from 'vite'

const backend = 'http://127.0.0.1:8080'

/** GitHub Pages demo (`pnpm build:demo`, VITE_DEMO=1): MSW mocks, served under this base. */
const DEMO_BASE = '/aperture/'
const demo = process.env.VITE_DEMO === '1'

/**
 * Dev-only: serve a local Protomaps extract at /tiles/basemap.pmtiles when
 * APERTURE_DEV_PMTILES=<path> is set (HTTP Range → 206). Never used in builds.
 */
function devPmtiles(file: string | undefined): Plugin {
  return {
    name: 'aperture-dev-pmtiles',
    apply: 'serve',
    configureServer(server) {
      if (!file) return
      server.middlewares.use('/tiles/basemap.pmtiles', (req, res) => {
        let size: number
        try {
          size = statSync(file).size
        } catch {
          res.statusCode = 404
          res.end()
          return
        }
        res.setHeader('Accept-Ranges', 'bytes')
        res.setHeader('Content-Type', 'application/octet-stream')
        res.setHeader('Cache-Control', 'no-cache')
        const m = /^bytes=(\d*)-(\d*)$/.exec(req.headers.range ?? '')
        if (!m) {
          res.setHeader('Content-Length', String(size))
          if (req.method === 'HEAD') return res.end()
          createReadStream(file).pipe(res)
          return
        }
        let start = m[1] === '' ? size - Number(m[2]) : Number(m[1])
        let end = m[1] === '' || m[2] === '' ? size - 1 : Number(m[2])
        start = Math.max(0, start)
        end = Math.min(size - 1, end)
        if (start > end || start >= size) {
          res.statusCode = 416
          res.setHeader('Content-Range', `bytes */${size}`)
          res.end()
          return
        }
        res.statusCode = 206
        res.setHeader('Content-Range', `bytes ${start}-${end}/${size}`)
        res.setHeader('Content-Length', String(end - start + 1))
        if (req.method === 'HEAD') return res.end()
        createReadStream(file, { start, end }).pipe(res)
      })
    },
  }
}

const devPmtilesFile = process.env.APERTURE_DEV_PMTILES

/** The MSW worker lives in public/ for dev only; never ship it. */
function dropMockWorker(): Plugin {
  return {
    name: 'aperture-drop-mock-worker',
    apply: 'build',
    closeBundle() {
      rmSync(fileURLToPath(new URL('./dist/mockServiceWorker.js', import.meta.url)), { force: true })
    },
  }
}

/** Static paths the demo's MSW service worker must never see: they go to the network exactly as in the real app. */
const MSW_BYPASS_PREFIXES = ['tiles/', 'fonts/']

/**
 * Patch MSW's service worker so requests under `<base>tiles/` (the pmtiles basemap, fetched with
 * HTTP Range) and `<base>fonts/` (map glyphs) are not intercepted at all: the worker returns before
 * `respondWith`, so the browser fetches them itself, exactly as in the real app (no worker). Through
 * the worker, every Range request was a message round trip to the page and a passthrough fetch from
 * the worker, which the real app never does and which some browsers handle poorly for Range requests.
 */
function bypassStatic(worker: string, base: string = DEMO_BASE): string {
  const anchor = "addEventListener('fetch', function (event) {"
  if (!worker.includes(anchor)) throw new Error('demo build: mockServiceWorker.js fetch listener not found; update bypassStatic()')
  const prefixes = JSON.stringify(MSW_BYPASS_PREFIXES.map((p) => `${base}${p}`))
  return worker.replace(
    anchor,
    `${anchor}
  // Aperture demo: static map assets (basemap tiles, glyphs) bypass the mock worker entirely.
  if (${prefixes}.some((p) => new URL(event.request.url).pathname.startsWith(p))) {
    return
  }
`,
  )
}

/**
 * Demo build only: ship the MSW worker, a 404.html SPA fallback (GitHub Pages serves it for
 * deep links such as /aperture/drives/112), .nojekyll, a manifest scoped to the base, and the
 * demo-only favicon (brand/favicon.svg, the Ion mark, under dist/demo/ so the normal build never ships it).
 */
function demoPages(): Plugin {
  const dist = (f: string) => fileURLToPath(new URL(`./dist/${f}`, import.meta.url))
  return {
    name: 'aperture-demo-pages',
    apply: 'build',
    transformIndexHtml(html) {
      return html.replace(/<link rel="icon"[^>]*>/, `<link rel="icon" type="image/svg+xml" href="${DEMO_BASE}demo/favicon.svg" />`)
    },
    closeBundle() {
      mkdirSync(dist('demo'), { recursive: true })
      copyFileSync(fileURLToPath(new URL('../brand/favicon.svg', import.meta.url)), dist('demo/favicon.svg'))
      const require = createRequire(import.meta.url)
      writeFileSync(dist('mockServiceWorker.js'), bypassStatic(readFileSync(require.resolve('msw/mockServiceWorker.js'), 'utf8')))
      copyFileSync(dist('index.html'), dist('404.html'))
      writeFileSync(dist('.nojekyll'), '')
      const manifest = JSON.parse(readFileSync(dist('manifest.webmanifest'), 'utf8'))
      manifest.start_url = DEMO_BASE
      manifest.scope = DEMO_BASE
      manifest.icons = [{ src: `${DEMO_BASE}demo/favicon.svg`, sizes: 'any', type: 'image/svg+xml' }]
      writeFileSync(dist('manifest.webmanifest'), `${JSON.stringify(manifest, null, 2)}\n`)
    },
  }
}

export default defineConfig(({ command }) => ({
  base: demo ? DEMO_BASE : '/',
  define: {
    // Only the dev server exposes the local basemap to the MSW map-config mock.
    'import.meta.env.VITE_DEV_PMTILES': JSON.stringify(command === 'serve' && devPmtilesFile ? '/tiles/basemap.pmtiles' : ''),
    // The demo implies mock mode; elsewhere VITE_MOCK comes from the environment as before.
    'import.meta.env.VITE_DEMO': JSON.stringify(demo ? '1' : ''),
    ...(demo ? { 'import.meta.env.VITE_MOCK': JSON.stringify('1') } : {}),
  },
  plugins: [
    tanstackRouter({ target: 'react', autoCodeSplitting: true, routesDirectory: 'src/routes' }),
    react(),
    tailwindcss(),
    demo ? demoPages() : dropMockWorker(),
    devPmtiles(devPmtilesFile),
  ],
  resolve: {
    alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) },
  },
  server: {
    proxy: {
      '/api': { target: backend, changeOrigin: false },
      '/tiles': { target: backend, changeOrigin: false },
    },
  },
  build: {
    outDir: 'dist',
    sourcemap: false,
    chunkSizeWarningLimit: 2100,
    rolldownOptions: {
      output: {
        // Emit MapLibre's module worker as .js so any static server sends a JS MIME type.
        assetFileNames: (info) => (info.names?.[0]?.endsWith('.mjs') ? 'assets/[name]-[hash].js' : 'assets/[name]-[hash][extname]'),
      },
    },
  },
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts', 'src/**/*.test.tsx'],
    setupFiles: ['src/mocks/test-setup.ts'],
  },
}))
