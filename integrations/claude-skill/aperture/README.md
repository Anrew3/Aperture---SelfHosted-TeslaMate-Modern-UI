# Aperture MCP server + Claude skill

Use Aperture's tools from Claude Desktop or Claude Code. The MCP server is part of Aperture (`/mcp`,
Streamable HTTP) and is reached over your tailnet like the web UI. Write tools only create proposals;
you apply them in Aperture.

## 1. Enable the server and create a token

1. In Aperture: **Settings → MCP clients**, switch on **MCP server**.
2. Enter a client name (e.g. "Claude Code on laptop") and press **Create token**.
3. Copy the token now (`apmcp_…`). Aperture stores only an argon2 hash; it is not shown again.
   Revoke it there at any time; the list shows when each token was last used.

The normal Aperture auth layer still applies: the request must come through your tailnet (`tailscale
serve`) or SSO proxy like any browser request. In `password` mode the bearer token replaces the session
cookie for `/mcp`.

## 2. Claude Code

```sh
claude mcp add --transport http aperture https://<your-aperture-host>/mcp \
  --header "Authorization: Bearer <APERTURE_MCP_TOKEN>"
```

## 3. Claude Desktop

Add the server under **Settings → Connectors**, or edit `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "aperture": {
      "type": "http",
      "url": "https://<your-aperture-host>/mcp",
      "headers": { "Authorization": "Bearer <APERTURE_MCP_TOKEN>" }
    }
  }
}
```

`<your-aperture-host>` is the tailnet name `tailscale serve` gives Aperture. Your computer must be on the
tailnet. Keep the token out of shared files and repositories.

## 4. The skill

Copy `integrations/claude-skill/aperture/` (with `SKILL.md`) into your skills folder, e.g.
`~/.claude/skills/aperture/` for Claude Code, or upload it as a skill in Claude Desktop. It teaches the
monthly cost review, fixing unpriced sessions, geofence hygiene and the efficiency deep-dive, and it
never claims a proposal was applied.

## Privacy

Through MCP your data goes to whichever model your Claude client uses. Aperture's "Share precise
locations" setting (Settings → Ion) applies here too: by default coordinates are rounded to about 1 km,
addresses are reduced to the city, and VINs and drive paths are never returned.
