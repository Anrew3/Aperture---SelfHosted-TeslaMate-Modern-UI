/**
 * Base-path helpers. The normal build is served from `/` (BASE_URL = '/'), where every helper
 * is the identity. The GitHub Pages demo is built with Vite `base: '/aperture/'` (see
 * vite.config.ts `DEMO_BASE`), so absolute app paths (API, fonts, tiles, router) live under it.
 */
export const BASE: string = import.meta.env.BASE_URL || '/'

/** Normalise a base to the form `/` or `/x/y/`. */
export function normalizeBase(base: string): string {
  const b = `/${base.replace(/^\/+|\/+$/g, '')}/`
  return b === '//' ? '/' : b
}

/** `/fonts/a.pbf` → `/aperture/fonts/a.pbf` (an absolute app path under the base). */
export function withBase(path: string, base: string = BASE): string {
  if (/^[a-z][a-z0-9+.-]*:/i.test(path)) return path // already absolute (http:, pmtiles:, data:)
  return `${normalizeBase(base)}${path.replace(/^\/+/, '')}`
}

/** `/aperture/drives/1` → `/drives/1`; paths outside the base are returned unchanged. */
export function stripBase(pathname: string, base: string = BASE): string {
  const b = normalizeBase(base)
  if (b === '/') return pathname
  if (pathname === b || pathname === b.slice(0, -1)) return '/'
  return pathname.startsWith(b) ? `/${pathname.slice(b.length)}` : pathname
}

/** TanStack Router `basepath` (`/aperture`), or undefined for the root base. */
export function routerBasepath(base: string = BASE): string | undefined {
  const b = normalizeBase(base)
  return b === '/' ? undefined : b.slice(0, -1)
}
