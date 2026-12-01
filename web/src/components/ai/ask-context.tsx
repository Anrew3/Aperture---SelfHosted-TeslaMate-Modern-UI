import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from 'react'

interface AskCtx {
  open: boolean
  setOpen: (o: boolean) => void
  /** Opens the sheet, optionally sending `prompt` right away. */
  ask: (prompt?: string) => void
  pendingPrompt: string | null
  takePendingPrompt: () => string | null
}

const Ctx = createContext<AskCtx | null>(null)

export function AskProvider({ children }: { children: ReactNode }) {
  const [open, setOpen] = useState(false)
  const [pendingPrompt, setPending] = useState<string | null>(null)
  const ask = useCallback((prompt?: string) => {
    if (prompt) setPending(prompt)
    setOpen(true)
  }, [])
  const takePendingPrompt = useCallback(() => {
    const p = pendingPrompt
    if (p) setPending(null)
    return p
  }, [pendingPrompt])
  const value = useMemo(() => ({ open, setOpen, ask, pendingPrompt, takePendingPrompt }), [open, ask, pendingPrompt, takePendingPrompt])
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>
}

export function useAsk(): AskCtx {
  const c = useContext(Ctx)
  if (!c) throw new Error('useAsk outside AskProvider')
  return c
}
