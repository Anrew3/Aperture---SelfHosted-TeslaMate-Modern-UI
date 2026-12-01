import { ApiError, API_BASE } from '@/api/client'
import type { AiChatEvent, AiChatRequest, AiMessage, AiProposal, AiStopReason, AiToolActivity, ApiErrorBody } from '@/api/types'

/** Incremental `text/event-stream` parser for POST /ai/chat (fetch can't use EventSource for POST). */
export function createSseParser() {
  let buf = ''
  return {
    push(chunk: string): AiChatEvent[] {
      buf += chunk.replace(/\r\n/g, '\n')
      const out: AiChatEvent[] = []
      let i: number
      while ((i = buf.indexOf('\n\n')) >= 0) {
        const frame = buf.slice(0, i)
        buf = buf.slice(i + 2)
        let event = 'message'
        const data: string[] = []
        for (const line of frame.split('\n')) {
          if (line.startsWith(':')) continue // keep-alive comment
          if (line.startsWith('event:')) event = line.slice(6).trim()
          else if (line.startsWith('data:')) data.push(line.slice(5).replace(/^ /, ''))
        }
        if (!data.length) continue
        try {
          const parsed = JSON.parse(data.join('\n')) as AiChatEvent
          if (parsed && typeof parsed === 'object' && 'type' in parsed) out.push(parsed)
          else if (event !== 'message') out.push({ ...(parsed as object), type: event } as AiChatEvent)
        } catch {
          /* ignore malformed frames */
        }
      }
      return out
    },
  }
}

/** Sends a chat message and calls `onEvent` for every streamed event. Pre-stream errors throw `ApiError`. */
export async function streamChat(
  body: AiChatRequest,
  onEvent: (e: AiChatEvent) => void,
  opts: { signal?: AbortSignal; fetchImpl?: typeof fetch } = {},
): Promise<void> {
  const f = opts.fetchImpl ?? fetch
  const res = await f(`${API_BASE}/ai/chat`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Accept: 'text/event-stream', 'X-Aperture': '1' },
    body: JSON.stringify(body),
    credentials: 'same-origin',
    signal: opts.signal,
  })
  const type = res.headers.get('content-type') ?? ''
  if (!res.ok || !type.includes('text/event-stream')) {
    let code = `http_${res.status}`
    let message = res.statusText || 'Request failed'
    try {
      const j = (await res.json()) as ApiErrorBody
      if (j?.error) {
        code = j.error.code ?? code
        message = j.error.message ?? message
      }
    } catch {
      /* not JSON */
    }
    throw new ApiError(res.status, code, message)
  }
  const parser = createSseParser()
  if (!res.body) {
    parser.push(await res.text()).forEach(onEvent)
    return
  }
  const reader = res.body.getReader()
  const dec = new TextDecoder()
  for (;;) {
    const { value, done } = await reader.read()
    if (done) break
    parser.push(dec.decode(value, { stream: true })).forEach(onEvent)
  }
  parser.push(dec.decode() + '\n\n').forEach(onEvent)
}

/** One chat bubble while (and after) it streams. */
export interface ChatTurn {
  id: string
  role: 'user' | 'assistant'
  text: string
  tools: AiToolActivity[]
  proposals: AiProposal[]
  notices: string[]
  error: { code: string; message: string } | null
  streaming: boolean
  stopReason: AiStopReason
}

export function newAssistantTurn(id: string): ChatTurn {
  return { id, role: 'assistant', text: '', tools: [], proposals: [], notices: [], error: null, streaming: true, stopReason: null }
}

export function turnFromMessage(m: AiMessage): ChatTurn {
  return { id: m.id, role: m.role, text: m.text, tools: m.tools, proposals: m.proposals, notices: [], error: null, streaming: false, stopReason: m.stop_reason }
}

/** Pure reducer: folds one stream event into the assistant bubble. */
export function applyEvent(t: ChatTurn, e: AiChatEvent): ChatTurn {
  switch (e.type) {
    case 'text':
      return { ...t, text: t.text + e.delta }
    case 'tool': {
      const ok = e.status === 'running' ? null : e.status === 'ok'
      const i = t.tools.findIndex((x) => x.id === e.id)
      const tool: AiToolActivity = { id: e.id, name: e.name, label: e.label, ok }
      const tools = i >= 0 ? t.tools.map((x, j) => (j === i ? tool : x)) : [...t.tools, tool]
      // A new paragraph after tool use reads better than run-on text.
      const text = e.status === 'running' && t.text && !t.text.endsWith('\n') ? t.text + '\n\n' : t.text
      return { ...t, tools, text }
    }
    case 'proposal': {
      const others = t.proposals.filter((p) => p.id !== e.proposal.id)
      return { ...t, proposals: [...others, e.proposal] }
    }
    case 'notice':
      return { ...t, notices: [...t.notices, e.message] }
    case 'done':
      return { ...t, streaming: false, stopReason: e.stop_reason }
    case 'error':
      return { ...t, streaming: false, error: { code: e.code, message: e.message } }
    default:
      return t
  }
}

/** Replaces a proposal everywhere it appears (after apply / dismiss / undo). */
export function replaceProposal(turns: ChatTurn[], p: AiProposal): ChatTurn[] {
  return turns.map((t) => (t.proposals.some((x) => x.id === p.id) ? { ...t, proposals: t.proposals.map((x) => (x.id === p.id ? p : x)) } : t))
}
