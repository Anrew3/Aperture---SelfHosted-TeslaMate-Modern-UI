// Copies a small set of Noto Sans SDF glyph ranges (Latin, Latin-ext, Greek,
// Cyrillic, punctuation) from the `smp-noto-glyphs` dev dependency into
// public/fonts/noto/<range>.pbf (un-gzipped) so MapLibre can render labels
// fully offline. Ranges that are not copied resolve to an empty glyph set at
// runtime (see src/components/map/glyphs.ts).
import { createRequire } from 'node:module'
import { gunzipSync } from 'node:zlib'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const here = path.dirname(fileURLToPath(import.meta.url))
const require = createRequire(import.meta.url)
const pkgDir = path.dirname(require.resolve('smp-noto-glyphs/package.json'))
const src = path.join(pkgDir, 'fixtures', 'glyphs')
const out = path.join(here, '..', 'public', 'fonts', 'noto')

export const RANGES = [
  '0-255', '256-511', '512-767', '768-1023', '1024-1279', '1280-1535',
  '7680-7935', '7936-8191', '8192-8447', '8448-8703',
]

fs.mkdirSync(out, { recursive: true })
let bytes = 0
for (const r of RANGES) {
  const gz = fs.readFileSync(path.join(src, `${r}.pbf.gz`))
  const buf = gunzipSync(gz)
  fs.writeFileSync(path.join(out, `${r}.pbf`), buf)
  bytes += buf.length
}
fs.writeFileSync(path.join(out, 'ranges.json'), JSON.stringify(RANGES))
console.log(`copy-glyphs: wrote ${RANGES.length} ranges (${(bytes / 1024).toFixed(0)} KiB) to public/fonts/noto`)
