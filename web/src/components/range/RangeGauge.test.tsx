import { describe, expect, it } from 'vitest'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { RangeGauge } from './RangeGauge'
import { destQuery } from './RangePlanner'

describe('RangeGauge', () => {
  it('labels the median and the P10–P90 band, in the verdict tone', () => {
    const html = renderToStaticMarkup(createElement(RangeGauge, { band: { p10: 28.4, p50: 34.2, p90: 38 }, reserve: 10, tone: 'ok' }))
    expect(html).toContain('aria-label="Arrival 34 percent, likely between 28 and 38 percent"')
    expect(html).toContain('28–38% likely')
    expect(html).toContain('stroke="var(--ok)"')
    expect(html).toContain('On arrival')
  })
  it('clamps negative arrivals to 0 % in the text', () => {
    const html = renderToStaticMarkup(createElement(RangeGauge, { band: { p10: -12, p50: -3, p90: 2 }, reserve: 10, tone: 'danger', caption: 'Back home' }))
    expect(html).toContain('0–2% likely')
    expect(html).toContain('stroke="var(--danger)"')
    expect(html).toContain('Back home')
  })
})

describe('destQuery', () => {
  it('maps each destination kind to exactly one query key', () => {
    expect(destQuery({ kind: 'point', lat: 37.123456789, lon: -122.5, label: null })).toEqual({ lat: 37.123457, lon: -122.5 })
    expect(destQuery({ kind: 'point', lat: 1, lon: 2, label: 'Pin' })).toEqual({ lat: 1, lon: 2, label: 'Pin' })
    expect(destQuery({ kind: 'geofence', id: 3, label: 'Work' })).toEqual({ geofence_id: 3 })
    expect(destQuery({ kind: 'address', id: 4, label: 'x' })).toEqual({ address_id: 4 })
    expect(destQuery({ kind: 'drive', id: 5, label: 'y' })).toEqual({ drive_id: 5 })
  })
})
