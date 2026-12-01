// Ion (AI assistant) mocks: settings, a scripted streaming conversation with
// tool chips and a proposal card, proposals apply/dismiss/undo, MCP clients.
// Fake data only; no real keys (the "key" is just a last4 placeholder).
import { delay, http, HttpResponse } from 'msw'
import type { AiChatEvent, AiProposal, AiSettings, AiSettingsInput, McpClient } from '@/api/types'
import { charges } from './data'

const API = '/api/v1'
const now = () => new Date().toISOString()

const MODELS = {
  anthropic: [
    { id: 'claude-opus-5-5', label: 'Opus 5.5', input_usd_per_mtok: 4, output_usd_per_mtok: 20, cache_read_usd_per_mtok: 0.2 },
    { id: 'claude-sonnet-5-5', label: 'Sonnet 5.5', input_usd_per_mtok: 2, output_usd_per_mtok: 10, cache_read_usd_per_mtok: 0.1 },
    { id: 'claude-haiku-5-5', label: 'Haiku 5.5', input_usd_per_mtok: 0.1, output_usd_per_mtok: 0.5, cache_read_usd_per_mtok: 0.01 },
  ],
  openai: [
    { id: 'gpt-6.2-sol', label: 'GPT-6.2 Sol', input_usd_per_mtok: 2, output_usd_per_mtok: 10, cache_read_usd_per_mtok: 0.1 },
    { id: 'gpt-6.2-astra', label: 'GPT-6.2 Astra', input_usd_per_mtok: 8, output_usd_per_mtok: 40, cache_read_usd_per_mtok: 0.4 },
    { id: 'gpt-6.1-terra', label: 'GPT-6.1 Terra', input_usd_per_mtok: 1, output_usd_per_mtok: 5, cache_read_usd_per_mtok: 0.05 },
    { id: 'gpt-6-luna', label: 'GPT-6 Luna', input_usd_per_mtok: 0.1, output_usd_per_mtok: 0.5, cache_read_usd_per_mtok: 0.01 },
  ],
  gemini: [
    { id: 'gemini-3.8-flash', label: 'Gemini 3.8 Flash', input_usd_per_mtok: 1.5, output_usd_per_mtok: 7.5, cache_read_usd_per_mtok: 0.15 },
    { id: 'gemini-4-carbon', label: 'Gemini 4 Carbon', input_usd_per_mtok: 4, output_usd_per_mtok: 20, cache_read_usd_per_mtok: 0.2 },
    { id: 'gemini-3.5-flash-lite', label: 'Gemini 3.5 Flash-Lite', input_usd_per_mtok: 0.3, output_usd_per_mtok: 2.5, cache_read_usd_per_mtok: 0.03 },
  ],
  local: [],
} as const

const HOSTS = { anthropic: 'api.anthropic.com', openai: 'api.openai.com', gemini: 'generativelanguage.googleapis.com', local: null }
const LABELS = { anthropic: 'Anthropic', openai: 'OpenAI', gemini: 'Google Gemini', local: 'Local (OpenAI-compatible)' }

const state = {
  enabled: true,
  provider: 'anthropic' as AiSettings['provider'],
  models: { anthropic: 'claude-opus-5-5', openai: 'gpt-6.2-sol', gemini: 'gemini-3.8-flash', local: 'llama3.1' } as Record<string, string>,
  keys: { anthropic: 'demo', openai: null, gemini: null, local: null } as Record<string, string | null>,
  local_url: null as string | null,
  effort: 'medium' as AiSettings['effort'],
  monthly_cap_usd: 10,
  share_precise_locations: false,
  mcp_enabled: true,
  spent: 1.84,
  requests: 37,
}

function settings(): AiSettings {
  return {
    enabled: state.enabled,
    provider: state.provider,
    model: state.models[state.provider],
    local_url: state.local_url,
    effort: state.effort,
    monthly_cap_usd: state.monthly_cap_usd,
    share_precise_locations: state.share_precise_locations,
    mcp_enabled: state.mcp_enabled,
    keys_writable: true,
    state_dir: '/data/state',
    providers: (['anthropic', 'openai', 'gemini', 'local'] as const).map((id) => {
      const models = [...MODELS[id]]
      return {
        id,
        label: LABELS[id],
        host: HOSTS[id],
        key_required: id !== 'local',
        key: { configured: !!state.keys[id], source: state.keys[id] ? ('settings' as const) : null, last4: state.keys[id] ? 'x7Qa' : null },
        model: state.models[id],
        models,
        priced: models.some((m) => m.id === state.models[id]),
      }
    }),
    usage: {
      month: now().slice(0, 7),
      spent_usd: state.spent,
      cap_usd: state.monthly_cap_usd,
      remaining_usd: Math.max(0, state.monthly_cap_usd - state.spent),
      requests: state.requests,
      input_tokens: 412_000,
      output_tokens: 38_500,
      cache_read_tokens: 1_260_000,
      cache_write_tokens: 96_000,
      unpriced_requests: 0,
    },
  }
}

const proposals = new Map<string, AiProposal>()
let clients: McpClient[] = [
  { id: '1a2b3c4d', name: 'Claude Code (laptop)', token_prefix: 'apmcp_1a2b3c4d', created_at: '2026-11-02T18:20:00Z', last_used_at: new Date(Date.now() - 3_600_000).toISOString(), revoked_at: null },
]

function costProposal(conversation: string): AiProposal {
  const c = (charges.find((x) => x.summary.cost == null && x.summary.kind === 'dc') ?? charges[0]).summary
  const id = `prop_${Math.random().toString(36).slice(2, 10)}`
  const p: AiProposal = {
    id,
    kind: 'charge_cost',
    status: 'pending',
    title: 'Set charge cost',
    summary: `Set the cost of the DC charge on ${c.start_date.slice(0, 10)} at ${c.place.geofence_name ?? 'Demo Fast Plaza'} (${(c.energy_added_kwh ?? 0).toFixed(1)} kWh) from no cost to 14.62 USD.`,
    reason: 'The station posted 0.48 USD/kWh plus a 1.00 USD session fee on that day.',
    before: { cost: null, cost_source: null, currency: 'USD' },
    after: { cost: 14.62, currency: 'USD' },
    target: { type: 'charge', id: c.id },
    undoable: false,
    source: 'chat',
    source_label: 'Ion',
    conversation_id: conversation,
    error: null,
    created_at: now(),
    applied_at: null,
    expires_at: new Date(Date.now() + 7 * 86_400_000).toISOString(),
  }
  proposals.set(id, p)
  return p
}

function script(message: string, conversation: string): { ev: AiChatEvent; wait: number }[] {
  const out: { ev: AiChatEvent; wait: number }[] = [{ ev: { type: 'conversation', conversation_id: conversation, turn_id: 'turn_mock' }, wait: 50 }]
  const words = (t: string) => t.split(/(?<= )/).map((w) => ({ ev: { type: 'text', delta: w } as AiChatEvent, wait: 28 }))
  const tool = (id: string, name: string, label: string) => [
    { ev: { type: 'tool', id, name, label, status: 'running' } as AiChatEvent, wait: 250 },
    { ev: { type: 'tool', id, name, label, status: 'ok' } as AiChatEvent, wait: 500 },
  ]
  const unpriced = /price|unpriced|without/i.test(message)
  out.push(...tool('t1', 'search_charges', 'Charges'), ...tool('t2', 'get_charge_stats', 'Charge stats'))
  if (unpriced) {
    out.push(...words('One DC session has no price yet. Based on the posted rate at that station, I propose **14.62 USD**:\n\n'))
    out.push(...tool('t3', 'propose_charge_cost', 'Proposed charge cost'))
    out.push({ ev: { type: 'proposal', proposal: costProposal(conversation) }, wait: 120 })
    out.push(...words('It waits for your approval: tap **Apply** to save it, or Dismiss.'))
  } else {
    out.push(
      ...words(
        'Charging cost you **42.18 USD** last month across 11 sessions (186 kWh, 0.23 USD/kWh on average).\n\n- Home: 27.40 USD (149 kWh)\n- Fast chargers: 14.78 USD (37 kWh)\n\nOne DC session has no price yet; I can propose one.',
      ),
    )
  }
  out.push({
    ev: { type: 'done', stop_reason: 'end_turn', cost_usd: 0.0214, month_spent_usd: state.spent + 0.0214, usage: { input_tokens: 2100, output_tokens: 310, cache_read_input_tokens: 18400, cache_creation_input_tokens: 0 } },
    wait: 40,
  })
  return out
}

export const aiHandlers = [
  http.get(`${API}/ai/settings`, async () => {
    await delay(120)
    return HttpResponse.json(settings())
  }),
  http.put(`${API}/ai/settings`, async ({ request }) => {
    const b = (await request.json()) as AiSettingsInput
    const target = b.provider ?? state.provider
    if (b.enabled !== undefined) state.enabled = b.enabled
    if (b.provider) state.provider = b.provider
    if (b.model) state.models[target] = b.model
    if (b.local_url !== undefined) state.local_url = b.local_url || null
    if (b.effort) state.effort = b.effort
    if (b.monthly_cap_usd !== undefined) state.monthly_cap_usd = b.monthly_cap_usd
    if (b.share_precise_locations !== undefined) state.share_precise_locations = b.share_precise_locations
    if (b.mcp_enabled !== undefined) state.mcp_enabled = b.mcp_enabled
    if (b.api_key) state.keys[target] = 'set'
    if (b.clear_key) state.keys[target] = null
    await delay(150)
    return HttpResponse.json(settings())
  }),
  http.post(`${API}/ai/chat`, async ({ request }) => {
    const body = (await request.json()) as { message: string; conversation_id?: string | null }
    const conversation = body.conversation_id ?? `conv_${Math.random().toString(36).slice(2, 8)}`
    const steps = script(body.message, conversation)
    const enc = new TextEncoder()
    const stream = new ReadableStream({
      async start(ctl) {
        for (const s of steps) {
          await new Promise((r) => setTimeout(r, s.wait))
          ctl.enqueue(enc.encode(`event: ${s.ev.type}\ndata: ${JSON.stringify(s.ev)}\n\n`))
        }
        state.spent += 0.0214
        state.requests += 2
        ctl.close()
      },
    })
    return new HttpResponse(stream, { headers: { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-cache' } })
  }),
  http.get(`${API}/ai/conversations`, () => HttpResponse.json([])),
  http.get(`${API}/ai/proposals`, ({ request }) => {
    const st = new URL(request.url).searchParams.get('status')
    return HttpResponse.json([...proposals.values()].filter((p) => !st || p.status === st))
  }),
  http.post(`${API}/ai/proposals/:id/:action`, async ({ params }) => {
    const p = proposals.get(String(params.id))
    if (!p) return HttpResponse.json({ error: { code: 'not_found', message: 'no such proposal' } }, { status: 404 })
    await delay(300)
    const action = String(params.action)
    if (action === 'apply' && p.status === 'pending') Object.assign(p, { status: 'applied', undoable: true, applied_at: now() })
    else if (action === 'dismiss' && p.status === 'pending') p.status = 'dismissed'
    else if (action === 'undo' && p.status === 'applied') Object.assign(p, { status: 'undone', undoable: false })
    else return HttpResponse.json({ error: { code: 'proposal_not_pending', message: `the proposal is ${p.status}` } }, { status: 409 })
    return HttpResponse.json(p)
  }),
  http.get(`${API}/ai/audit`, () => HttpResponse.json([])),
  http.get(`${API}/ai/mcp/clients`, () => HttpResponse.json(clients)),
  http.post(`${API}/ai/mcp/clients`, async ({ request }) => {
    const { name } = (await request.json()) as { name: string }
    const id = Math.random().toString(16).slice(2, 10).padEnd(8, '0')
    const c: McpClient = { id, name, token_prefix: `apmcp_${id}`, created_at: now(), last_used_at: null, revoked_at: null }
    clients = [c, ...clients]
    // A visibly fake demo token (mock only).
    return HttpResponse.json({ client: c, token: `apmcp_${id}_DEMO-TOKEN-SHOWN-ONCE-not-a-real-secret` }, { status: 201 })
  }),
  http.delete(`${API}/ai/mcp/clients/:id`, ({ params }) => {
    clients = clients.map((c) => (c.id === params.id ? { ...c, revoked_at: now() } : c))
    return new HttpResponse(null, { status: 204 })
  }),
]
