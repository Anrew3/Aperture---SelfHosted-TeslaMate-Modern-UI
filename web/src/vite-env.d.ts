/// <reference types="vite/client" />
interface ImportMetaEnv {
  readonly VITE_MOCK?: string
  readonly VITE_DEV_PMTILES?: string
}
interface ImportMeta {
  readonly env: ImportMetaEnv
}
