// Scans dist/ for absolute http(s) URLs that could trigger a runtime remote
// fetch. Known-harmless strings (XML namespaces, license/doc links in comments
// or error messages) are listed in ALLOW; everything else is reported.
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const dist = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'dist')
const ALLOW = [
  /^https?:\/\/www\.w3\.org\//,
  /^https?:\/\/github\.com\//,
  /^https?:\/\/(www\.)?(openstreetmap|protomaps|maplibre|mapbox|deck\.gl|echarts\.apache|gsap|reactjs|react|tanstack|radix-ui|lucide|mswjs|fb\.me|developer\.mozilla|tc39|spdx|opensource|apache|jsperf|webpack|npmjs|cmdk|xmlpull|ns\.adobe|purl|json-schema|tailwindcss)\./,
  /^https?:\/\/(localhost|127\.0\.0\.1)/,
  // attribution/outbound links only (CSP connect-src 'self' blocks any fetch)
  /^https:\/\/dcfctracker\.com(\/|$)/,
  // "Walking directions": links the user's own device opens in an external maps app (never fetched)
  /^https:\/\/maps\.apple\.com\/\?daddr=/,
  /^https:\/\/www\.google\.com\/maps\/dir\/\?api=1&destination=/,
  // Pages demo only: the ribbon's link to the docs site
  /^https:\/\/apertureev\.github\.io\/docs\/$/,
]
const found = new Map()
function walk(d) {
  for (const f of fs.readdirSync(d)) {
    const p = path.join(d, f)
    if (fs.statSync(p).isDirectory()) walk(p)
    else if (/\.(js|mjs|css|html|json|webmanifest)$/.test(f)) {
      const s = fs.readFileSync(p, 'utf8')
      for (const m of s.matchAll(/https?:\/\/[^\s"'`)<>\\]+/g)) {
        const u = m[0]
        if (ALLOW.some((re) => re.test(u))) continue
        const k = `${path.relative(dist, p)}: ${u}`
        found.set(k, (found.get(k) ?? 0) + 1)
      }
    }
  }
}
walk(dist)
if (found.size === 0) console.log('check-offline: no unexpected absolute URLs in dist/')
else {
  console.log('check-offline: URLs to review (strings only; verify none are fetched at runtime):')
  for (const [k, n] of found) console.log(`  ${k}${n > 1 ? ` (x${n})` : ''}`)
}
