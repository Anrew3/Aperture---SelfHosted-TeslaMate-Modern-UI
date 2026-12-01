// Data source helpers (docs/API.md "Data source: TeslaMateApi mirror"). Pure, so they are unit-tested.
import type { DataSource, MirrorStatus } from '@/api/types'

export const MIRROR_DOCS_URL = 'https://github.com/ApertureEV/aperture/blob/main/docs/MIRROR.md'

export const SOURCE_LABEL: Record<DataSource, string> = {
  teslamate: 'TeslaMate (direct database)',
  teslamateapi: 'TeslaMateApi mirror',
}

export const AUTH_LABEL: Record<NonNullable<MirrorStatus['auth']>, string> = {
  basic: 'Basic Auth',
  bearer: 'Bearer token',
}

const nf = new Intl.NumberFormat('en-US')
/** "1,234 of 3,000" */
export function ofLine(done: number, total: number): string {
  return `${nf.format(Math.min(done, total))} of ${nf.format(total)}`
}

/** 0..100, rounded down so 99.9 % never reads as done. */
export function percent(done: number, total: number): number {
  if (total <= 0) return 100
  return Math.max(0, Math.min(100, Math.floor((done / total) * 100)))
}

/** Mirror mode with the first import still running: the "Importing your history" ribbon shows. */
export function isImporting(s: MirrorStatus | undefined): s is MirrorStatus {
  return s?.source === 'teslamateapi' && !s.backfill_complete
}

/** Connection state as one word + tone, for the "Connection" row. */
export function reachLine(s: MirrorStatus): { text: string; tone: 'ok' | 'danger' | 'muted' } {
  if (s.blocked_reason) return { text: 'Blocked', tone: 'muted' }
  if (s.reachable === null) return { text: 'Not checked yet', tone: 'muted' }
  return s.reachable ? { text: 'Reachable', tone: 'ok' } : { text: 'Not reachable', tone: 'danger' }
}
