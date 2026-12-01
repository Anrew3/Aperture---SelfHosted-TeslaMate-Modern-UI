/// <reference types="vite/client" />
interface ImportMetaEnv {
  readonly VITE_MOCK?: string
  readonly VITE_DEV_PMTILES?: string
  /** '1' in the GitHub Pages demo build (implies VITE_MOCK) */
  readonly VITE_DEMO?: string
}
interface ImportMeta {
  readonly env: ImportMetaEnv
}
