import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { useQueryClient } from '@tanstack/react-query'
import { Lock } from 'lucide-react'
import { useState, type FormEvent } from 'react'
import { api, ApiError } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Input, Label } from '@/components/ui/input'

export const Route = createFileRoute('/login')({
  validateSearch: (s: Record<string, unknown>): { next?: string } => ({ next: typeof s.next === 'string' && s.next.startsWith('/') ? s.next : undefined }),
  component: Login,
})

function Login() {
  const { next } = Route.useSearch()
  const navigate = useNavigate()
  const qc = useQueryClient()
  const [password, setPassword] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      await api.login(password)
      await qc.invalidateQueries()
      void navigate({ to: next && next !== '/login' ? next : '/' })
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) setError('Wrong password.')
      else if (err instanceof ApiError && err.status === 429) setError('Too many attempts. Wait a minute and try again.')
      else if (err instanceof ApiError && (err.status === 404 || err.status === 400 || err.status === 405))
        setError('Password sign-in isn’t enabled on this server. Access is controlled by Tailscale.')
      else setError(err instanceof Error ? err.message : 'Sign-in failed')
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="grid min-h-dvh place-items-center bg-bg px-5">
      <form onSubmit={submit} className="w-full max-w-[400px]">
        <h1 className="text-[40px] font-semibold leading-tight tracking-[-0.02em]">Sign in.</h1>
        <p className="mt-2 text-[17px] text-muted">Enter the password configured for this instance.</p>
        <div className="mt-10">
          <Label htmlFor="pw">Password</Label>
          <Input id="pw" className="h-12 bg-elev text-[17px]" type="password" autoComplete="current-password" autoFocus value={password} onChange={(e) => setPassword(e.target.value)} />
        </div>
        {error ? (
          <p role="alert" className="mt-3 text-sm text-danger">
            {error}
          </p>
        ) : null}
        <Button type="submit" size="lg" className="mt-6 w-full" disabled={busy || !password}>
          <Lock /> {busy ? 'Signing in…' : 'Sign in'}
        </Button>
      </form>
    </div>
  )
}
