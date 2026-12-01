// Serves dist/ (a `pnpm build:demo` output) the way GitHub Pages does, for local testing:
// under /aperture/, HTTP Range (206) for the pmtiles basemap, and 404.html for unknown paths.
//   node scripts/serve-demo.mjs [port]      (default 4173; binds 127.0.0.1 only)
import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const BASE = '/aperture/'
const dist = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'dist')
const port = Number(process.argv[2] ?? 4173)
const TYPES = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css',
  '.json': 'application/json', '.svg': 'image/svg+xml', '.webmanifest': 'application/manifest+json', '.woff2': 'font/woff2',
  '.pbf': 'application/x-protobuf', '.pmtiles': 'application/octet-stream', '.png': 'image/png',
}

function send(req, res, file, status = 200) {
  const { size, mtimeMs } = fs.statSync(file)
  res.setHeader('Content-Type', TYPES[path.extname(file)] ?? 'application/octet-stream')
  res.setHeader('Accept-Ranges', 'bytes')
  // The caching headers GitHub Pages sends, so the browser's HTTP cache behaves as it does there.
  res.setHeader('Cache-Control', 'max-age=600')
  const etag = `"${Math.floor(mtimeMs / 1000).toString(16)}-${size.toString(16)}"`
  res.setHeader('ETag', etag)
  res.setHeader('Last-Modified', new Date(mtimeMs).toUTCString())
  if (status === 200 && req.headers['if-none-match'] === etag) {
    res.writeHead(304)
    return res.end()
  }
  const m = /^bytes=(\d*)-(\d*)$/.exec(req.headers.range ?? '')
  if (!m || status !== 200) {
    res.writeHead(status, { 'Content-Length': size })
    if (req.method === 'HEAD') return res.end()
    return fs.createReadStream(file).pipe(res)
  }
  const start = m[1] === '' ? Math.max(0, size - Number(m[2])) : Number(m[1])
  const end = m[1] === '' || m[2] === '' ? size - 1 : Math.min(size - 1, Number(m[2]))
  if (start > end) {
    res.writeHead(416, { 'Content-Range': `bytes */${size}` })
    return res.end()
  }
  res.writeHead(206, { 'Content-Range': `bytes ${start}-${end}/${size}`, 'Content-Length': end - start + 1 })
  if (req.method === 'HEAD') return res.end()
  fs.createReadStream(file, { start, end }).pipe(res)
}

const server = http.createServer((req, res) => {
  const { pathname } = new URL(req.url ?? '/', 'http://localhost')
  if (pathname === '/' || pathname === BASE.slice(0, -1)) {
    res.writeHead(302, { Location: BASE })
    return res.end()
  }
  if (pathname.startsWith(BASE)) {
    let rel = decodeURIComponent(pathname.slice(BASE.length)) || 'index.html'
    if (rel.endsWith('/')) rel += 'index.html'
    const file = path.normalize(path.join(dist, rel))
    if (file.startsWith(dist) && fs.existsSync(file) && fs.statSync(file).isFile()) return send(req, res, file)
  }
  send(req, res, path.join(dist, '404.html'), 404)
})
server.listen(port, '127.0.0.1', () => console.log(`serve-demo: http://127.0.0.1:${port}${BASE}`))
for (const sig of ['SIGINT', 'SIGTERM']) process.on(sig, () => server.close(() => process.exit(0)))
