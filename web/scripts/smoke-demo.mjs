// Smoke test for the GitHub Pages demo, driven through the Orca built-in browser CLI (no
// Playwright dependency). Loads every route of a built demo served under /aperture/ (see
// serve-demo.mjs) at desktop and phone width and fails on console errors, a missing demo
// banner, an unrouted page, or horizontal overflow at 390px.
//   pnpm build:demo && pnpm serve:demo &   then   pnpm smoke:demo [baseUrl]
// ORCA_CLI_COMMAND (or `orca` on PATH) selects the CLI; the script opens and closes its own tab.
import { execFileSync } from 'node:child_process'

const ORCA = process.env.ORCA_CLI_COMMAND || 'orca'
const base = (process.argv[2] ?? 'http://127.0.0.1:4173/aperture/').replace(/\/?$/, '/')
const VIEWPORTS = [
  { name: 'desktop', width: 1440, height: 900, mobile: false },
  { name: 'phone', width: 390, height: 844, mobile: true },
]
const ROUTES = [
  '', 'drives', 'drives/:drive', 'charging', 'charging/:charge', 'map', 'geofences',
  'insights', 'insights/energy', 'insights/trips', 'insights/trips/:trip', 'insights/wrapped', 'insights/report', 'settings',
]

function orca(args, { page } = {}) {
  const out = execFileSync(ORCA, [...args, ...(page ? ['--page', page] : []), '--json'], { encoding: 'utf8', maxBuffer: 32 << 20 })
  const j = JSON.parse(out)
  if (!j.ok) throw new Error(`${args[0]}: ${JSON.stringify(j.error ?? j)}`)
  return j.result
}
const js = (page, expression) => {
  const r = orca(['eval', '--expression', expression], { page }).result
  try {
    return JSON.parse(r)
  } catch {
    return r
  }
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
/** Console errors logged since `mark` (the capture has no timestamps, so we log a marker first). */
function consoleErrors(page, mark) {
  const all = orca(['console', '--limit', '500'], { page }).entries ?? []
  const at = mark ? all.findLastIndex((e) => String(e.text).includes(mark)) : -1
  return all.slice(at + 1).filter((e) => e.level === 'error')
}
let marks = 0
const mark = (page) => {
  const m = `smoke-mark-${++marks}`
  js(page, `console.info(${JSON.stringify(m)}); 1`)
  return m
}

async function settle(page) {
  try {
    orca(['wait', '--selector', '[data-demo-banner]', '--timeout', '15000'], { page })
    orca(['wait', '--selector', 'main', '--timeout', '15000'], { page })
  } catch {
    /* reported below */
  }
  await sleep(1800) // data fetches (mock latency 150-400 ms), charts and maps
}

/** First detail link of a list page, e.g. /aperture/drives/112 → '112'. */
function firstId(page, prefix) {
  return js(page, `JSON.stringify((([...document.querySelectorAll('a[href*="/${prefix}/"]')].map((a) => a.getAttribute('href').match(/\\/${prefix}\\/(\\d+)/)).find(Boolean)) || [])[1] || null)`)
}

const failures = []
const page = orca(['tab', 'create', '--url', base]).browserPageId
try {
  await settle(page)
  // The capture must work, or "no console errors" would prove nothing.
  const m0 = mark(page)
  js(page, "console.error('smoke-selfcheck'); 1")
  if (!consoleErrors(page, m0).some((e) => String(e.text).includes('smoke-selfcheck')))
    console.warn('smoke: warning: console capture self-check failed; console errors may be missed')

  const ids = {}
  for (const [key, list, prefix] of [['drive', 'drives', 'drives'], ['charge', 'charging', 'charging'], ['trip', 'insights/trips', 'trips']]) {
    orca(['goto', '--url', base + list], { page })
    await settle(page)
    ids[key] = firstId(page, prefix)
    if (!ids[key]) failures.push(`${list}: no detail link found`)
  }

  for (const vp of VIEWPORTS) {
    for (const r of ROUTES) {
      const path = r.replace(/:(\w+)/, (_, k) => ids[k] ?? '1')
      const url = base + path
      const m = mark(page)
      orca(['goto', '--url', url], { page })
      orca(['viewport', '--width', String(vp.width), '--height', String(vp.height), ...(vp.mobile ? ['--mobile', '--scale', '3'] : [])], { page })
      await settle(page)
      const s = js(
        page,
        `JSON.stringify({ path: location.pathname, w: innerWidth, sw: document.documentElement.scrollWidth, banner: !!document.querySelector('[data-demo-banner]'), notFound: document.body.innerText.includes('Page not found'), title: document.querySelector('h1')?.textContent ?? null })`,
      )
      const errs = consoleErrors(page, m)
      const problems = []
      if (!s.banner) problems.push('no demo banner')
      if (s.notFound) problems.push('not found')
      if (vp.name === 'phone' && s.sw > s.w) problems.push(`horizontal overflow ${s.sw}px > ${s.w}px`)
      for (const e of errs) problems.push(`console: ${String(e.text).slice(0, 200)}`)
      console.log(`${problems.length ? 'FAIL' : 'ok  '} ${vp.name.padEnd(7)} /${path.padEnd(22)} ${s.title ?? ''}${problems.length ? `  ← ${problems.join('; ')}` : ''}`)
      if (problems.length) failures.push(`${vp.name} /${path}: ${problems.join('; ')}`)
    }
  }
} finally {
  try {
    orca(['tab', 'close', '--page', page])
  } catch {
    /* already closed */
  }
}
if (failures.length) {
  console.error(`\nsmoke: ${failures.length} failure(s)`)
  process.exit(1)
}
console.log(`\nsmoke: all ${ROUTES.length * VIEWPORTS.length} page loads passed`)
