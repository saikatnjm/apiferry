# Use Apiferry from Claude and other AI tools (MCP)

Apiferry has a built-in [MCP](https://modelcontextprotocol.io) server at `/mcp`. Connect an AI
assistant and it can read your collections, write documentation, create requests, import specs
and call your APIs, with your permissions.

## 1. Create an API token

In the web app, click **Settings → AI / MCP · API tokens → Create**. In the desktop app, it is in your
account (the account menu in the top bar), under **API tokens**. Copy it (it starts with `af_` and is shown once).
The token acts as you: it sees your workspaces and has your roles. Revoke it any time.

## 2. Connect

**Claude Code**

```bash
claude mcp add --transport http apiferry https://api.example.com/mcp --header "Authorization: Bearer af_..."
```

**Other MCP clients** (Claude Desktop, Cursor and others): add a "streamable HTTP" server with URL
`https://<your server>/mcp` and the header `Authorization: Bearer af_...`.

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
