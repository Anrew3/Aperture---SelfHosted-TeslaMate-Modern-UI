/// <reference types="vitest/config" />
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { tanstackRouter } from '@tanstack/router-plugin/vite'
import { fileURLToPath, URL } from 'node:url'
import { createReadStream, rmSync, statSync } from 'node:fs'
import type { Plugin } from 'vite'

const backend = 'http://127.0.0.1:8080'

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

export default defineConfig(({ command }) => ({
  base: '/',
  define: {
    // Only the dev server exposes the local basemap to the MSW map-config mock.
    'import.meta.env.VITE_DEV_PMTILES': JSON.stringify(command === 'serve' && devPmtilesFile ? '/tiles/basemap.pmtiles' : ''),
  },
  plugins: [
    tanstackRouter({ target: 'react', autoCodeSplitting: true, routesDirectory: 'src/routes' }),
    react(),
    tailwindcss(),
    dropMockWorker(),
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
  },
}))
