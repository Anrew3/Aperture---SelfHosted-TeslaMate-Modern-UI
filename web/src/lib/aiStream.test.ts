import { describe, expect, it } from 'vitest'
import { ApiError } from '@/api/client'
import type { AiChatEvent, AiProposal } from '@/api/types'
import { applyEvent, createSseParser, newAssistantTurn, replaceProposal, streamChat } from './aiStream'

const frame = (e: AiChatEvent) => `event: ${e.type}\ndata: ${JSON.stringify(e)}\n\n`

const proposal: AiProposal = {
  id: 'prop_1',
  kind: 'charge_cost',
  status: 'pending',
  title: 'Set charge cost',
  summary: 'Set the cost to 12.34 USD.',
  reason: 'posted rate',
  before: { cost: null, currency: 'USD' },
  after: { cost: 12.34, currency: 'USD' },
  target: { type: 'charge', id: 5 },
  undoable: false,
  source: 'chat',
  source_label: 'Ion',
  conversation_id: 'conv_1',
  error: null,
  created_at: '2026-11-30T10:00:00Z',
  applied_at: null,
  expires_at: '2026-12-07T10:00:00Z',
}

describe('createSseParser', () => {
  it('handles frames split across chunks, CRLF, comments and multi-line data', () => {
    const p = createSseParser()
    const text = frame({ type: 'text', delta: 'Hello ' })
    expect(p.push(text.slice(0, 10))).toEqual([])
    expect(p.push(text.slice(10))).toEqual([{ type: 'text', delta: 'Hello ' }])
    expect(p.push(': keep-alive\n\n')).toEqual([])
    expect(p.push('event: text\r\ndata: {"type":"text",\r\ndata: "delta":"x"}\r\n\r\n')).toEqual([{ type: 'text', delta: 'x' }])
    expect(p.push('data: not json\n\n')).toEqual([])
  })
})

describe('applyEvent', () => {
  it('folds a streamed turn: text, tool chips, proposal, done', () => {
    const evs: AiChatEvent[] = [
      { type: 'text', delta: 'Let me ' },
      { type: 'text', delta: 'check.' },
      { type: 'tool', id: 't1', name: 'search_charges', label: 'Charges', status: 'running' },
      { type: 'tool', id: 't2', name: 'get_charge_stats', label: 'Charge stats', status: 'running' },
      { type: 'tool', id: 't1', name: 'search_charges', label: 'Charges', status: 'ok' },
      { type: 'tool', id: 't2', name: 'get_charge_stats', label: 'Charge stats', status: 'error' },
      { type: 'proposal', proposal },
      { type: 'text', delta: 'Proposed.' },
      { type: 'notice', code: 'fallback', message: 'Another model continued this answer.' },
      { type: 'done', stop_reason: 'end_turn', cost_usd: 0.01, month_spent_usd: 1, usage: { input_tokens: 1, output_tokens: 1, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 } },
    ]
    const t = evs.reduce(applyEvent, newAssistantTurn('a1'))
    expect(t.text).toBe('Let me check.\n\nProposed.')
    expect(t.tools.map((x) => [x.id, x.ok])).toEqual([
      ['t1', true],
      ['t2', false],
    ])
    expect(t.proposals).toHaveLength(1)
    expect(t.notices).toHaveLength(1)
    expect(t.streaming).toBe(false)
    expect(t.stopReason).toBe('end_turn')
  })

  it('records errors and replaces proposals after an action', () => {
    const t = applyEvent(newAssistantTurn('a'), { type: 'error', code: 'refusal', message: 'declined' })
    expect(t.error).toEqual({ code: 'refusal', message: 'declined' })
    expect(t.streaming).toBe(false)
    const withP = applyEvent(newAssistantTurn('b'), { type: 'proposal', proposal })
    const [after] = replaceProposal([withP], { ...proposal, status: 'applied', undoable: true })
    expect(after.proposals[0].status).toBe('applied')
  })
})

describe('streamChat', () => {
  it('reads an SSE body chunk by chunk and sends the CSRF header', async () => {
    const enc = new TextEncoder()
    const body = [frame({ type: 'conversation', conversation_id: 'c1', turn_id: 't' }), frame({ type: 'text', delta: 'Hi' })].join('')
    let init: RequestInit | undefined
    const f = async (_u: string, i: RequestInit) => {
      init = i
      const stream = new ReadableStream({
        start(c) {
          c.enqueue(enc.encode(body.slice(0, 33)))
          c.enqueue(enc.encode(body.slice(33)))
          c.close()
        },
      })
      return new Response(stream, { headers: { 'content-type': 'text/event-stream' } })
    }
    const got: AiChatEvent[] = []
    await streamChat({ message: 'hi' }, (e) => got.push(e), { fetchImpl: f as unknown as typeof fetch })
    expect(got.map((e) => e.type)).toEqual(['conversation', 'text'])
    expect((init?.headers as Record<string, string>)['X-Aperture']).toBe('1')
  })

  it('throws ApiError for a JSON error before the stream', async () => {
    const f = async () => new Response(JSON.stringify({ error: { code: 'spend_cap_reached', message: 'cap' } }), { status: 409, headers: { 'content-type': 'application/json' } })
    await expect(streamChat({ message: 'x' }, () => {}, { fetchImpl: f as unknown as typeof fetch })).rejects.toMatchObject({ code: 'spend_cap_reached', status: 409 })
    await expect(streamChat({ message: 'x' }, () => {}, { fetchImpl: f as unknown as typeof fetch })).rejects.toBeInstanceOf(ApiError)
  })
})
