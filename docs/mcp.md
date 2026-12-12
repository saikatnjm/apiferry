# Use Apiferry from Claude and other AI tools (MCP)

Apiferry has a built-in [MCP](https://modelcontextprotocol.io) server at `/mcp`. Connect an AI
assistant and it can read your collections, write documentation, create requests, import specs
and call your APIs, with your permissions.

Overview page with the same setup: <https://saikatnjm.github.io/apiferry/ai.html>

## 1. Create an API token

In the web app, click **Settings → AI / MCP · API tokens → Create**. In the desktop app, it is in your
account (the account menu in the top bar), under **API tokens**. Copy it (it starts with `af_` and is shown once).
The token acts as you: it sees your workspaces and has your roles. Revoke it any time.

## 2. Connect

Any AI tool that speaks MCP can connect, whichever model it runs: Claude, GPT, Gemini, or a local
model. The token is Apiferry's own (`af_...`), not a key from an AI company. Every client needs the
same two things: the URL `https://<your server>/mcp` and the header `Authorization: Bearer af_...`.
The desktop app fills both in for you: after **Create**, pick your tool under **Copy setup for** and
paste.

Formats checked against each tool's own docs on 2026-12-12. Replace `HOST` and `af_TOKEN`.

| Tool | Where | What to add |
|---|---|---|
| Claude Code | terminal | `claude mcp add --transport http apiferry https://HOST/mcp --header "Authorization: Bearer af_TOKEN"` |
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

## 3. What it can do

| Tool | Does |
|---|---|
| `list_workspaces`, `list_collections`, `get_collection`, `get_item` | Read your workspaces and request trees |
| `create_collection`, `update_collection`, `create_folder`, `create_request`, `update_request`, `move_item`, `delete_item` | Organise and edit (needs Editor role) |
| `import` | Import from a link (any API docs page) or pasted text: OpenAPI, Swagger, Postman, Insomnia, Hoppscotch, HAR, cURL |
| `export_collection` | Postman v2.1 JSON |
| `list_environments`, `create_environment`, `set_environment_variables` | Environments |
| `send_request` | Send a saved or ad-hoc request with variables and inherited auth resolved |
| `notify_team` | Post a note to a workspace's Team updates, linked to the request it is about, so teammates get a notification (the admin must have switched Team updates on) |

Example prompts:

- "Import https://petstore3.swagger.io into a new collection and write a description for every request."
- "Log in with the Auth/Login request and store the token in the Dev environment."
- "Send every GET request in Orders and tell me which ones fail."
- "Add the new refresh_token field to the Login request's docs and tell the team what changed."
