import { useCallback, useReducer, type ReactNode } from 'react'
import { CheckCircle, ShieldAlert, SystemRestart, WarningTriangle } from 'iconoir-react'
import { useCarCommand } from '@/api/queries'
import { ApiError } from '@/api/client'
import { Dialog } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { confirmCopy, flow, resultMessage, secondCopy, type Flow, type PendingCommand } from '@/lib/carControl'

function errorMessage(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.code === 'rate_limited') return 'One command every few seconds, please. Try again in a moment.'
    if (e.code === 'teslamateapi_timeout') return 'TeslaMateApi did not answer in time. The car may be asleep.'
    return e.message
  }
  return e instanceof Error ? e.message : 'Something went wrong'
}

/** The confirmation sheet's content for a flow state (pure; rendered inside the dialog). */
export function CommandSheetBody({
  state,
  carName,
  onConfirm,
  onCancel,
}: {
  state: Flow
  carName?: string
  onConfirm: () => void
  onCancel: () => void
}): ReactNode {
  if (state.step === 'idle') return null
  const { pending } = state
  if (state.step === 'confirm' || state.step === 'confirm2') {
    const c = state.step === 'confirm' ? confirmCopy(pending, carName) : secondCopy(pending.command, carName)
    return (
      <div data-step={state.step}>
        {state.step === 'confirm2' ? (
          <div className="mb-3 flex items-center gap-2 rounded-lg bg-danger/10 px-3 py-2 text-sm text-danger">
            <ShieldAlert className="size-4 shrink-0" /> Second confirmation required
          </div>
        ) : null}
        <p className="text-[15px] text-muted">{c.body}</p>
        <div className="mt-6 flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
          <Button variant="secondary" size="lg" className="sm:h-9 sm:text-[15px]" onClick={onCancel}>
            Cancel
          </Button>
          <Button variant={c.destructive ? 'danger' : 'default'} size="lg" className="sm:h-9 sm:text-[15px]" onClick={onConfirm} data-confirm>
            {c.confirmLabel}
          </Button>
        </div>
      </div>
    )
  }
  if (state.step === 'sending') {
    return (
      <div className="flex items-center gap-3 py-2 text-[15px] text-muted" role="status">
        <SystemRestart className="size-5 animate-spin" /> Sending to the car…
      </div>
    )
  }
  const ok = state.step === 'done' && state.result.ok
  return (
    <div>
      <div className={`flex items-start gap-3 text-[15px] ${ok ? 'text-ok' : 'text-warn'}`} role="status">
        {ok ? <CheckCircle className="mt-0.5 size-5 shrink-0" /> : <WarningTriangle className="mt-0.5 size-5 shrink-0" />}
        <span className="text-fg">{state.step === 'done' ? resultMessage(state.result) : state.message}</span>
      </div>
      <div className="mt-6 flex justify-end">
        <Button variant="secondary" onClick={onCancel}>
          Close
        </Button>
      </div>
    </div>
  )
}

function sheetTitle(state: Flow, carName?: string): string {
  if (state.step === 'idle') return ''
  if (state.step === 'confirm') return confirmCopy(state.pending, carName).title
  if (state.step === 'confirm2') return secondCopy(state.pending.command, carName).title
  if (state.step === 'sending') return confirmCopy(state.pending, carName).title.replace(/\?$/, '')
  return state.step === 'done' && state.result.ok ? 'Sent' : 'Not done'
}

/**
 * Confirmation flow for car commands. `request()` opens the sheet; nothing is sent until the
 * user confirms (twice for unlock and opening the charge port).
 */
export function useCommandFlow(carId: number | undefined, carName?: string) {
  const [state, dispatch] = useReducer(flow, { step: 'idle' } as Flow)
  const send = useCarCommand(carId)

  const request = useCallback((pending: PendingCommand) => dispatch({ type: 'request', pending }), [])
  const confirm = () => {
    const next = flow(state, { type: 'confirm' })
    dispatch({ type: 'confirm' })
    if (next.step === 'sending') {
      send.mutate(next.pending, {
        onSuccess: (result) => dispatch({ type: 'success', result }),
        onError: (e) => dispatch({ type: 'failure', message: errorMessage(e) }),
      })
    }
  }
  const cancel = () => dispatch({ type: 'cancel' })

  const sheet = (
    <Dialog open={state.step !== 'idle'} onOpenChange={(o) => (!o ? cancel() : undefined)} title={sheetTitle(state, carName)} className="max-w-md">
      <CommandSheetBody state={state} carName={carName} onConfirm={confirm} onCancel={cancel} />
    </Dialog>
  )
  return { request, sheet, state, busy: state.step === 'sending' }
}
