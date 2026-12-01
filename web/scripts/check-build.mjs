// Asserts what a build in dist/ contains. Fails the build on a mismatch.
//   node scripts/check-build.mjs          normal build: no MSW worker, no mocks, no demo UI, base '/'
//   node scripts/check-build.mjs --demo   Pages demo: worker, 404.html SPA fallback, base '/aperture/'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const dist = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'dist')
const demo = process.argv.includes('--demo')
const errors = []
const exists = (f) => fs.existsSync(path.join(dist, f))
const read = (f) => fs.readFileSync(path.join(dist, f), 'utf8')

function jsFiles(d = dist) {
  return fs.readdirSync(d, { withFileTypes: true }).flatMap((e) => {
    const p = path.join(d, e.name)
    if (e.isDirectory()) return jsFiles(p)
    return /\.(js|mjs)$/.test(e.name) ? [p] : []
  })
}
// Strings that only exist in the mock layer / demo chrome.
const MOCK_MARKERS = ['mockServiceWorker', 'aperture.mockPhase', 'data-demo-banner', 'data-demo-controls']
const bundle = jsFiles()
  .filter((f) => path.basename(f) !== 'mockServiceWorker.js')
  .map((f) => fs.readFileSync(f, 'utf8'))
  .join('\n')

if (!exists('index.html')) errors.push('dist/index.html is missing')
else if (demo) {
  if (!exists('mockServiceWorker.js')) errors.push('demo: mockServiceWorker.js is missing')
  if (!exists('404.html') || read('404.html') !== read('index.html')) errors.push('demo: 404.html must be a copy of index.html')
  if (!exists('.nojekyll')) errors.push('demo: .nojekyll is missing')
  if (!exists('demo/favicon.svg') || !read('index.html').includes('/aperture/demo/favicon.svg')) errors.push('demo: favicon is missing')
  if (!/src="\/aperture\/assets\//.test(read('index.html'))) errors.push('demo: index.html assets are not under /aperture/')
  for (const m of MOCK_MARKERS) if (!bundle.includes(m)) errors.push(`demo: bundle is missing "${m}"`)
} else {
  for (const f of ['mockServiceWorker.js', '404.html', '.nojekyll', 'demo', 'tiles/basemap.pmtiles']) if (exists(f)) errors.push(`dist/${f} must not ship in the normal build`)
  for (const m of MOCK_MARKERS) if (bundle.includes(m)) errors.push(`normal build contains the mock/demo marker "${m}"`)
  if (/(src|href)="\/aperture\//.test(read('index.html'))) errors.push('normal build index.html uses the demo base path')
}

if (errors.length) {
  console.error(`check-build${demo ? ' --demo' : ''}: FAILED`)
  for (const e of errors) console.error(`  - ${e}`)
  process.exit(1)
}
console.log(`check-build${demo ? ' --demo' : ''}: ok`)
