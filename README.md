# Apiferry

**A free, open-source, self-hosted Postman alternative, written in Rust.** It looks and works the way
Postman does, so you already know how to use it. Use it alone on your computer, or run one small server
and share every collection with your whole team.

[Website](https://saikatnjm.github.io/apiferry/) · [Docs](docs/README.md) · MIT licence

[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/apiferry/)

![Apiferry's main window: collections on the left, request tabs, a GET request with its JSON response, and the console below](site/assets/shots/main.webp)

<sub>The real app, version 0.2.14 on Linux, with the demo collection from <code>examples/</code>.</sub>

## Why people switch

- **Light.** The desktop app is one 18 MB program drawn natively in Rust: no Electron, no browser inside.
  It opens in about a quarter of a second, uses about 80 MB of memory while idle, and no CPU at all when you're not using it
  ([how this was measured](docs/native-ui.md)).
- **Familiar.** Collections, folders, environments, `{{variables}}`, request tabs, Params / Authorization /
  Headers / Body / Scripts, the same shortcuts, and `pm.*` scripts that run as they are.
- **Yours.** Work alone with nothing leaving your PC, or self-host the team server: one program, one SQLite
  file, about 10 MB of memory, unlimited users and teams. No account with us, no cloud, no seat limits.
- **Live team sync.** Every save reaches your teammates at once. If two people change the same request, the
  second one is asked which version to keep. Nothing is overwritten silently.

## Install

**Desktop app** (Windows, macOS, Linux):

```bash
curl -fsSL https://saikatnjm.github.io/apiferry/app.sh | sh        # Linux, macOS
```
```powershell
irm https://saikatnjm.github.io/apiferry/app.ps1 | iex             # Windows (PowerShell)
```

Then open **Apiferry** from your app menu and pick **This computer**. That's it.

**Team server** (only needed to share with a team):

```bash
curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | sh    # Linux, macOS
```
```powershell
irm https://saikatnjm.github.io/apiferry/install.ps1 | iex         # Windows (PowerShell)
```
```bash
docker run -d --name apiferry --restart unless-stopped -p 8080:8080 -v apiferry-data:/data ghcr.io/saikatnjm/apiferry
```

The installer starts the server and prints the address to open and a one-time setup code. Open the address,
create the admin account, and share the address with your team. With Docker, `docker logs apiferry` shows
the code.

No admin rights needed. Every download is checked against the release's checksums before it is installed.
Packages (.deb, .dmg, .exe), Docker Compose and building from source: [docs/install.md](docs/install.md).

## Switching from Postman

1. **Export** from Postman: a collection's **...** menu → **Export** → **Collection v2.1**. Export your
   environments the same way.
2. **Import** into Apiferry: press **Ctrl+O** and drop the files in.
3. **Keep working.** Same layout, same shortcuts, and your scripts run as they are.

What carries over, and what doesn't yet: [docs/switch-from-postman.md](docs/switch-from-postman.md).
Insomnia, Hoppscotch, OpenAPI / Swagger, HAR, cURL and Apidog import too.

## What's inside

- **Requests:** HTTP, GraphQL (with schema suggestions and subscriptions), WebSocket, Socket.IO, gRPC, MQTT
  and server-sent events. Requests go straight from your PC, so `localhost` and office-network APIs work.
- **Scripts and tests:** pre-request and test scripts with the `pm.*` API, a Collection Runner, and the
  same runner on the command line for CI ([scripts](docs/scripting.md), [command line](docs/cli.md)).
- **Import anything:** drop a file, paste text, or paste a link to any API docs page. Export: Postman v2.1.
- **Teams like Postman's:** teams with as many workspaces as they need, private workspaces, personal
  workspaces, Owner / Admin / Editor / Viewer roles, invite links, history and restore, comments
  ([teams](docs/teams.md)).
- **Team chat** in the desktop app: channels, direct messages, @mentions, files and snippets, search
  across your chats (Ctrl+F) and pinned messages, all kept on your own team server
  ([team chat](docs/teams.md#team-chat-desktop-app)).
- **Sign-in:** passwords, single sign-on (Google, Microsoft, Okta and others), LDAP / Active Directory,
  two-step codes ([sign-in](docs/sign-in.md)).
- **Extras:** mock servers, monitors, published API documentation, and a built-in MCP server so AI
  assistants can read and send your requests ([AI / MCP](docs/mcp.md)).

## Docs

Start with [Install](docs/install.md) and [Switching from Postman](docs/switch-from-postman.md). Everything
else is in the [docs index](docs/README.md): self-hosting and HTTPS, teams, sign-in, scripts, shortcuts,
settings and more.

## Contributing

Bug reports, ideas and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md). Security problems:
[SECURITY.md](SECURITY.md). What's next: [ROADMAP.md](ROADMAP.md).

| Folder | What it is |
|---|---|
| `crates/native` | The desktop app (egui, native Rust) for Windows, Linux and macOS |
| `crates/server` | The team server: accounts, teams, REST API, live sync, MCP; serves the web app |
| `crates/web` | The browser app (Rust compiled to WebAssembly) |
| `crates/core` | Shared by all: data model, `{{variable}}` handling, auth, importers, the HTTP engine |
| `crates/desktop` | The old WebView desktop app, replaced by `crates/native` |

---

Made by [Saikat](https://saikatroy.netlify.app/) · [Buy me a coffee](https://buymeacoffee.com/njmsaikat)
