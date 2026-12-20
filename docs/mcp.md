# Use Apiferry from Claude and other AI tools (MCP)

Apiferry has a built-in [MCP](https://modelcontextprotocol.io) server at `/mcp`. Connect an AI
assistant and it can read your collections, write documentation, create requests, import specs
and call your APIs, with your permissions.

Overview page with the same setup: <https://saikatnjm.github.io/apiferry/ai.html>

## 1. Connect in three clicks

Desktop app: user menu (your initial, top right) → **Account and AI tools**, or click the **AI** chip in
the bottom bar. Then:

1. Pick your tool (Claude Code, Cursor, Gemini CLI…).
2. Click **Connect**. Apiferry makes a token named after the tool and shows the
   exact text to paste, and where it goes. Copy it now: the token is shown only once.
3. Paste it, and restart the tool if it was open (in VS Code: reload the window). The panel turns
   green with **Connected: Claude Code 2.1** as soon as the tool makes its first call.

Browser app (**Settings and AI tools**): name the token and click **Create token**. It shows the
address, the header and the Claude Code command; for other tools use the table in
[By hand](#2-by-hand). Once the tool connects, it shows under the token.

The token acts as you: it sees your workspaces and has your roles. Revoke it any time under
**API tokens**. It is Apiferry's own (`af_...`), not a key from an AI company.

## 2. By hand

Any AI tool that speaks MCP can connect, whichever model it runs: Claude, GPT, Gemini, or a local
model. Every client needs the same two things: the URL `https://<your server>/mcp` and the header
`Authorization: Bearer af_...`. Make a token with **+ New token for a script** under **Your tokens**
(browser app: **Create token**), then use the line for your tool.

Formats checked against each tool's own docs on 2026-12-12. Replace `HOST` and `af_TOKEN`.

| Tool | Where | What to add |
|---|---|---|
| Claude Code | terminal | `claude mcp add --scope user --transport http apiferry https://HOST/mcp --header "Authorization: Bearer af_TOKEN"` |
| Claude.ai, Claude Desktop | Settings → Connectors → Add custom connector | URL `https://HOST/mcp`, sign-in **API key** sent as `Authorization: Bearer`, the token. Needs a server reachable from the internet over HTTPS |
| Gemini CLI | terminal | `gemini mcp add --transport http --header "Authorization: Bearer af_TOKEN" apiferry https://HOST/mcp` |
| OpenAI Codex CLI | `~/.codex/config.toml` | `[mcp_servers.apiferry]` then `url = "https://HOST/mcp"` and `http_headers = { "Authorization" = "Bearer af_TOKEN" }` |
| Cursor | `~/.cursor/mcp.json` | `{"mcpServers":{"apiferry":{"url":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}}` |
| VS Code (Copilot) | `.vscode/mcp.json` | `{"servers":{"apiferry":{"type":"http","url":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}}` |
| Windsurf | `~/.codeium/windsurf/mcp_config.json` | `{"mcpServers":{"apiferry":{"serverUrl":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}}` |
| Cline | MCP Servers → Configure | `{"mcpServers":{"apiferry":{"type":"streamableHttp","url":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}}` |
| Zed | settings file | `"context_servers": {"apiferry": {"url":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}` |
| LM Studio (local models) | Program → Install → Edit mcp.json | `{"mcpServers":{"apiferry":{"url":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}}` |
| Tools without header support (JetBrains AI Assistant, older clients) | their MCP settings, as a command | `npx -y mcp-remote https://HOST/mcp --header "Authorization:Bearer af_TOKEN"` (needs Node.js) |

Ollama runs models but isn't an MCP client itself: use it through a tool above that supports it
(for example LM Studio, Cline or Open WebUI).

**ChatGPT** connects to custom MCP servers only by signing in with OAuth, and only to servers
reachable from the internet over HTTPS. Apiferry doesn't offer OAuth sign-in for MCP yet, so use
one of the tools above.

A plain `http://` address works for tools on your own network (all of them except Claude.ai and
ChatGPT, which connect from the internet).

## 3. See which AI tools are connected

When an AI tool connects, it tells Apiferry its name and version (for example *Claude Code 2.1*).
Apiferry keeps that next to the token it used. It can't see which model the tool runs, or your
account at the AI company.

- **Bottom bar** (desktop app): a small **AI 2/3** chip shows how many of your tools were active in the last
  5 minutes, out of all the tools that used your tokens. Hover it for the list; click it for your
  tokens. It only appears once a tool has connected.
- **Your tokens** (Account → AI tools) list the tools under each token, with when each was last
  active. One token can be used by several tools; each shows on its own line.
- **Server admins** see every member's tools in the desktop app under Server admin → **AI tools**, and can revoke
  any token there. Revoking a token disconnects every tool that uses it.

MCP has no open connection, so "active" means the tool made a call in the last 5 minutes.

## 4. What it can do

| Tool | Does |
|---|---|
| `list_workspaces`, `list_collections`, `get_collection`, `get_item` | Read your workspaces and request trees |
| `create_collection`, `update_collection`, `create_folder`, `create_request`, `update_request`, `move_item`, `delete_item`, `delete_collection` | Organise and edit (needs Editor role). Requests, folders and collections take pre-request and test scripts (`pm.*`); requests also take captures, e.g. save `body.access` to `TOKEN` after each send. A deleted collection can be restored from Trash. |
| `import` | Import from a link (any API docs page) or pasted text: OpenAPI, Swagger, Postman, Insomnia, Hoppscotch, HAR, cURL |
| `export_collection` | Postman v2.1 JSON |
| `list_environments`, `create_environment`, `set_environment_variables` | Environments |
| `send_request` | Send a saved or ad-hoc request with variables and inherited auth resolved |
| `notify_team` | Post a note to a workspace's Team updates, linked to the request it is about, so teammates get a notification (the admin must have switched Team updates on) |

Example prompts:

- "Import https://petstore3.swagger.io into a new collection and write a description for every request."
- "Log in with the Auth/Login request and store the token in the Dev environment."
- "Add an Auth collection whose login saves the token to TOKEN, and make every collection use Bearer {{TOKEN}}."
- "Send every GET request in Orders and tell me which ones fail."
- "Add the new refresh_token field to the Login request's docs and tell the team what changed."
