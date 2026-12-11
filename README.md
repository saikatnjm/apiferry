# Apiferry

**[Website & benchmarks](https://saikatnjm.github.io/apiferry/)** · 🦀 Written in Rust · MIT

> Measured on the same PC against Postman 11.71 and Insomnia 13.5: **50× smaller** on disk,
> **13× less CPU** while idle, **4.8× faster** to a usable window, **2× less memory**.
> [Method and raw numbers](https://saikatnjm.github.io/apiferry/benchmarks.html).

**An open-source, self-hosted Postman alternative with a Postman-style interface**, written in Rust end to end.
If you use Postman, you already know how to use it: it works like the API clients developers already know (collections, folders, environments,
`{{variables}}`, request tabs, Params / Authorization / Headers / Body, a response viewer),
and every save syncs to your whole team instantly.

- **Server:** one binary with the web app built in. SQLite storage, no other services needed.
- **Web app:** Rust compiled to WebAssembly (Leptos). Open the server's address in any browser.
- **Desktop app:** the same UI in the system WebView (Tauri, no bundled Chromium), for Windows, Linux and macOS. Requests go straight from your PC, so `localhost` and office-LAN APIs work.
- **Teams and workspaces, like Postman:** anyone can create a team; a team has as many workspaces as it needs, open to the whole team or private to chosen people; everyone keeps personal workspaces of their own. Owner / Admin / Editor / Viewer roles, unlimited users. Add a teammate by typing their email. See [docs/teams.md](docs/teams.md).
- **Team updates (optional):** changed an API? Click **Notify team** on the request, or write a line in the workspace's updates. Teammates get a notification and open the request in one click, so the "I changed /login" message no longer lives in a separate chat channel. Off until an admin switches it on.
- **Autosave (optional):** switch it on in Settings and pick the delay. It never overwrites a teammate's newer version.
- **Import anything:** drop a file, paste text or paste a link to any API docs page (Swagger UI, Redoc, springdoc, a raw spec). Postman v2.0 / v2.1 collections, environments and dumps, Insomnia v4 and v5, Hoppscotch, OpenAPI 3.x / Swagger 2 in JSON or YAML, HAR files and cURL commands. Imports from a link also get a quick security check (plain HTTP, missing auth, secrets in query strings…). **Export:** Postman v2.1.
- **Postman habits just work:** same layout, tabs and shortcuts; `pm.environment.set("token", pm.response.json().token)` in Post-response runs as-is; `{{$randomFirstName}}`, `{{$guid}}` and the other random-data variables. No-code extras: click any value in a JSON response to save it as a variable, kept fresh on every send.
- **AI ready:** built-in MCP server, so Claude and other assistants can read, document, import and send your requests. See [docs/mcp.md](docs/mcp.md).

**Docs:** [Try it locally (demo API + collection)](docs/try-locally.md) · [Self-hosting & HTTPS](docs/self-hosting.md) · [Teams, workspaces, updates](docs/teams.md) · [Using it alone](docs/single-user.md) · [AI / MCP](docs/mcp.md) · [Why it's light](docs/why-rust.md)

## Run the server (2 minutes)

**Step-by-step guides:** [Install](https://saikatnjm.github.io/apiferry/install.html) (server + desktop app, every OS) ·
[Connect to a server](https://saikatnjm.github.io/apiferry/connect.html) (team address, invites, firewall, HTTPS, troubleshooting)

### Option A: one command

```bash
# Linux / macOS (add  -s -- --service  to start on boot)
curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | sh
```
```powershell
# Windows (PowerShell)
irm https://saikatnjm.github.io/apiferry/install.ps1 | iex
```

Or download `apiferry-server` for your OS from [Releases](https://github.com/saikatnjm/apiferry/releases/latest) (or build it, see below). Then:

1. Run it:
   ```bash
   ./apiferry-server
   ```
   It prints something like:
   ```
     Apiferry server 0.1.0
     data:   /home/you/.local/share/apiferry
     local:  http://localhost:8080
     team:   http://192.168.1.10:8080   <- share this with your team
     Setup code: K7MPQ2XR   (asked for once, so nobody else can claim this server)
   ```
2. Open the link and **create the admin account** with the setup code the server printed. The first account is the administrator.
3. Create a team from **Workspaces → + Create team**, then add teammates by email in **Members & invites** (an account is made for anyone who doesn't have one yet), or send them an invite link.

Options: `--port 8080`, `--host 0.0.0.0`, `--data <folder>` (default: `~/.local/share/apiferry`, macOS `~/Library/Application Support/Apiferry`, Windows `%LOCALAPPDATA%\Apiferry`), `--allow-signup`
(or the env vars `APIFERRY_PORT`, `APIFERRY_HOST`, `APIFERRY_DATA`, `APIFERRY_ALLOW_SIGNUP`, `APIFERRY_USERS_CREATE_TEAMS`).

### Option B: Docker

```bash
docker compose up -d
```

Data lives in the `apiferry-data` volume. Back it up by copying `apiferry.db` (SQLite).

### Run as a service (Linux, systemd)

```ini
# /etc/systemd/system/apiferry.service
[Unit]
Description=Apiferry
After=network.target

[Service]
ExecStart=/opt/apiferry/apiferry-server --data /var/lib/apiferry
Restart=always
User=apiferry

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl enable --now apiferry
```

On Windows Server, run `apiferry-server.exe` with Task Scheduler ("At startup"), or wrap it with NSSM as a service.

## Desktop app

Install the `.msi` / `.exe` (Windows), `.deb` / `.AppImage` (Ubuntu 22.04+, Mint) or `.dmg` (macOS).
On first start, enter the server URL your admin shared (for example `http://192.168.1.10:8080`) and sign in.

## Build from source

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
./scripts/build-web.sh                         # web UI → crates/server/web-dist
cargo build --release -p apiferry-server       # → target/release/apiferry-server
```

Desktop app (Linux needs `libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev`):

```bash
cd crates/desktop && npx @tauri-apps/cli@2 build
```

Tagging `v*` runs `.github/workflows/release.yml`, which builds the server for Linux, Windows and macOS (Intel + Apple Silicon) plus the desktop installers.

## Layout

| Path | What |
|---|---|
| `crates/core` | Data model, `{{variable}}` resolution, auth, importers/exporter, native HTTP engine |
| `crates/server` | Axum server: auth, teams and workspaces, REST API, WebSocket sync, team updates, MCP, request proxy, embedded web app |
| `crates/web` | The UI (Leptos → WebAssembly), shared by web and desktop |
| `crates/desktop` | Tauri shell for Windows / Linux / macOS |

## How sync works

Every collection, folder, request and environment has a revision number. Saving sends the
revision you started from. The server stores the change, bumps the revision and pushes it over
WebSocket to everyone who can open that workspace, and to nobody else. If someone saved first,
you get a "Use theirs / Keep mine" choice instead of silently overwriting their work (autosave
stops and asks, too). After a reconnect, the app reloads the workspace so nothing is missed.

See [ROADMAP.md](ROADMAP.md) for what's next.

---

Made by [Saikat](https://saikatroy.netlify.app/) · [☕ Buy me a coffee](https://buymeacoffee.com/njmsaikat)
