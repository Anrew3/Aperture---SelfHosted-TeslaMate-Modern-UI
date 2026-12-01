import { describe, expect, it, vi } from 'vitest'
import { createElement, isValidElement, type ReactElement, type ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import type { AiProposal } from '@/api/types'
import { diffRows } from '@/lib/proposals'
import { ProposalCard } from './ProposalCard'

const base: AiProposal = {
  id: 'prop_1',
  kind: 'geofence_update',
  status: 'pending',
  title: 'Update geofence',
  summary: 'Update the geofence “Work”.',
  reason: 'Work charges at 0.42 USD/kWh',
  before: { name: 'Work', radius_m: 80, billing_type: 'per_kwh', cost_per_unit: null, session_fee: null },
  after: { name: 'Work', radius_m: 80, billing_type: 'per_kwh', cost_per_unit: 0.42, session_fee: null },
  target: { type: 'geofence', id: 2 },
  undoable: false,
  source: 'chat',
  source_label: 'Ion',
  conversation_id: 'c',
  error: null,
  created_at: '2026-11-30T10:00:00Z',
  applied_at: null,
  expires_at: '2026-12-07T10:00:00Z',
}

const html = (p: AiProposal) => renderToStaticMarkup(createElement(ProposalCard, { proposal: p, currency: 'USD', onAction: () => {} }))

/** Finds elements in an (unrendered) element tree whose text includes `text`. */
function find(node: ReactNode, text: string, out: ReactElement<{ onClick: () => void }>[] = []): ReactElement<{ onClick: () => void }>[] {
  if (Array.isArray(node)) node.forEach((n) => find(n, text, out))
  else if (isValidElement(node)) {
    const props = node.props as { children?: ReactNode; onClick?: () => void }
    const kids = props.children
    const flat = (Array.isArray(kids) ? kids : [kids]).filter((k) => typeof k === 'string').join('')
    if (props.onClick && flat.includes(text)) out.push(node as ReactElement<{ onClick: () => void }>)
    find(kids, text, out)
  }
  return out
}

describe('ProposalCard', () => {
  it('shows the before → after diff with changed fields first, and Apply / Dismiss while pending', () => {
    const h = html(base)
    expect(h).toContain('Proposed change')
    expect(h).toContain('Waiting for you')
    expect(h).toContain('Why: Work charges at 0.42 USD/kWh')
    expect(h).toContain('Apply')
    expect(h).toContain('Dismiss')
    expect(h).not.toContain('Undo')
    expect(h.indexOf('Price per unit')).toBeLessThan(h.indexOf('Radius'))
    const rows = diffRows(base)
    expect(rows[0]).toMatchObject({ key: 'cost_per_unit', before: '—', changed: true })
    expect(rows[0].after).toMatch(/0\.42/)
  })

  it('calls back with the chosen action', () => {
    const onAction = vi.fn()
    const tree = ProposalCard({ proposal: base, onAction })
    find(tree, 'Apply')[0].props.onClick()
    find(tree, 'Dismiss')[0].props.onClick()
    expect(onAction.mock.calls).toEqual([['apply'], ['dismiss']])
    const applied = ProposalCard({ proposal: { ...base, status: 'applied', undoable: true }, onAction })
    find(applied, 'Undo')[0].props.onClick()
    expect(onAction).toHaveBeenLastCalledWith('undo')
  })

  it('applied shows Undo only when undoable; dismissed has no actions', () => {
    expect(html({ ...base, status: 'applied', undoable: true })).toContain('Undo')
    expect(html({ ...base, status: 'applied', undoable: false })).not.toContain('Undo')
    const d = html({ ...base, status: 'dismissed' })
    expect(d).toContain('Dismissed')
    expect(d).not.toContain('Apply')
  })

  it('formats money and removal; labels MCP proposals', () => {
    const h = html({ ...base, kind: 'charge_cost', before: { cost: null, currency: 'USD' }, after: { cost: 14.62, currency: 'USD' }, source: 'mcp', source_label: 'MCP: Claude Code' })
    expect(h).toContain('No cost')
    expect(h).toMatch(/14\.62/)
    expect(h).toContain('MCP: Claude Code')
    expect(html({ ...base, kind: 'geofence_delete', after: null })).toContain('Removed')
  })
})
