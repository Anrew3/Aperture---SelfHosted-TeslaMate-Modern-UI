import { useState } from 'react'
import { Copy, Check, Plug } from 'lucide-react'
import { useAiSettings, useCreateMcpClient, useMcpClients, useRevokeMcpClient, useUpdateAiSettings } from '@/api/queries'
import { Card, CardBody, CardHeader } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { relative } from '@/lib/format'

/** Settings → MCP clients: enable /mcp, create (token shown once) and revoke bearer tokens. */
export function McpSection() {
  const ai = useAiSettings()
  const update = useUpdateAiSettings()
  const enabled = !!ai.data?.mcp_enabled
  const clients = useMcpClients(enabled)
  const create = useCreateMcpClient()
  const revoke = useRevokeMcpClient()
  const [name, setName] = useState('')
  const [copied, setCopied] = useState(false)
  const endpoint = `${typeof window !== 'undefined' ? window.location.origin : ''}/mcp`
  const created = create.data

  return (
    <Card data-reveal id="mcp" data-mcp-settings>
      <CardHeader
        eyebrow="Integrations"
        title="MCP clients"
        subtitle="Use Aperture's tools from Claude Desktop or Claude Code over your tailnet. Write tools only create proposals you apply here."
      />
      <CardBody className="space-y-4 pt-2">
        <div className="flex items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="text-sm font-medium">MCP server</div>
            <div className="truncate font-mono text-xs text-subtle">{endpoint}</div>
          </div>
          <Switch aria-label="Enable MCP server" checked={enabled} disabled={!ai.data} onCheckedChange={(v) => update.mutate({ mcp_enabled: v })} />
        </div>

        {enabled ? (
          <>
            {created ? (
              <div className="rounded-[14px] bg-inset p-3" role="status">
                <div className="text-xs font-semibold text-muted">Token for “{created.client.name}”. Copy it now; it is not shown again.</div>
                <div className="mt-2 flex items-center gap-2">
                  <code className="min-w-0 flex-1 truncate rounded-[8px] bg-elev px-2 py-1.5 font-mono text-xs">{created.token}</code>
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => {
                      void navigator.clipboard?.writeText(created.token)
                      setCopied(true)
                    }}
                  >
                    {copied ? <Check /> : <Copy />} {copied ? 'Copied' : 'Copy'}
                  </Button>
                </div>
              </div>
            ) : null}

            <div className="divide-y divide-line overflow-hidden rounded-[14px] bg-inset">
              {clients.data?.length ? (
                clients.data.map((c) => (
                  <div key={c.id} className="flex items-center gap-3 px-3 py-2.5" data-mcp-client>
                    <Plug className="size-4 shrink-0 text-muted" />
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-sm font-medium">{c.name}</div>
                      <div className="truncate font-mono text-[11px] text-subtle">
                        {c.token_prefix}… · {c.last_used_at ? `used ${relative(c.last_used_at)}` : 'never used'}
                      </div>
                    </div>
                    {c.revoked_at ? (
                      <Badge>Revoked</Badge>
                    ) : (
                      <Button size="sm" variant="ghost" className="text-danger" disabled={revoke.isPending} onClick={() => revoke.mutate(c.id)}>
                        Revoke
                      </Button>
                    )}
                  </div>
                ))
              ) : (
                <div className="px-3 py-3 text-sm text-muted">No clients yet.</div>
              )}
            </div>

            <form
              className="flex gap-2"
              onSubmit={(e) => {
                e.preventDefault()
                if (!name.trim()) return
                setCopied(false)
                create.mutate(name.trim(), { onSuccess: () => setName('') })
              }}
            >
              <Input aria-label="Client name" placeholder="Client name, e.g. Claude Code on laptop" value={name} maxLength={60} onChange={(e) => setName(e.target.value)} className="h-9 text-sm" />
              <Button type="submit" size="md" disabled={!name.trim() || create.isPending}>
                Create token
              </Button>
            </form>
            {create.isError ? <div className="text-xs text-danger">{(create.error as Error).message}</div> : null}
          </>
        ) : null}
      </CardBody>
    </Card>
  )
}
