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
- **Desktop app:** drawn natively in Rust (egui) for Windows, Linux and macOS: no Electron, no WebView, one program. Work alone with **This computer** (the server is built in), or connect to your team's server. Requests go straight from your PC, so `localhost` and office-LAN APIs work.
- **Teams and workspaces, like Postman:** anyone can create a team; a team has as many workspaces as it needs, open to the whole team or private to chosen people; everyone keeps personal workspaces of their own. Owner / Admin / Editor / Viewer roles, unlimited users. Add a teammate by typing their email. See [docs/teams.md](docs/teams.md).
- **Team updates (optional):** changed an API? Click **Notify team** on the request, or write a line in the workspace's updates. Teammates get a notification and open the request in one click, so the "I changed /login" message no longer lives in a separate chat channel. Off until an admin switches it on.
- **Autosave (optional):** switch it on in Settings and pick the delay. It never overwrites a teammate's newer version.
- **Import anything:** drop a file, paste text or paste a link to any API docs page (Swagger UI, Redoc, springdoc, a raw spec). Postman v2.0 / v2.1 collections, environments and dumps, Insomnia v4 and v5, Hoppscotch, OpenAPI 3.x / Swagger 2 in JSON or YAML, HAR files and cURL commands. Imports from a link also get a quick security check (plain HTTP, missing auth, secrets in query strings…). **Export:** Postman v2.1.
- **Postman habits just work:** same layout, tabs and shortcuts; `pm.environment.set("token", pm.response.json().token)` in Post-response runs as-is; `{{$randomFirstName}}`, `{{$guid}}` and the other random-data variables. No-code extras: click any value in a JSON response to save it as a variable, kept fresh on every send.
- **AI ready:** built-in MCP server, so Claude and other assistants can read, document, import and send your requests. See [docs/mcp.md](docs/mcp.md).

**Docs:** [Install](docs/install.md) · [Try it locally (demo API + collection)](docs/try-locally.md) · [Self-hosting & HTTPS](docs/self-hosting.md) · [Teams, workspaces, updates](docs/teams.md) · [Using it alone](docs/single-user.md) · [Published API docs](docs/api-docs.md) · [AI / MCP](docs/mcp.md) · [Why it's light](docs/why-rust.md)

## Install

**Native Rust. No Electron. No WebView.** The desktop app is one 16 MB program that opens its window in
0.1 s and uses about 82 MB of memory while idle ([how this was measured](docs/native-ui.md#size-and-memory)).

**Desktop app**

```bash
curl -fsSL https://saikatnjm.github.io/apiferry/app.sh | sh       # Linux, macOS
```
```powershell
irm https://saikatnjm.github.io/apiferry/app.ps1 | iex            # Windows (PowerShell)
```

Open **Apiferry** from your app menu. Pick **This computer** to work alone, or type your team server's address.

**Team server** (only needed to share with a team)

```bash
docker run -d --name apiferry -p 8080:8080 -v apiferry-data:/data ghcr.io/saikatnjm/apiferry
```

`docker logs apiferry` shows the address to share and a one-time setup code. Open the address and create the
admin account.

That's it.

The native desktop downloads and the Docker image come with the next release; until then, build from
source. Packages (.deb, .dmg, .exe), `cargo install`, the server without Docker, and building from source:
[docs/install.md](docs/install.md). Running a server for real (service, HTTPS, backups): [docs/self-hosting.md](docs/self-hosting.md).

## Build from source

```bash
cd crates/native && cargo build --release      # desktop app -> target/release/apiferry-native
./scripts/build-web.sh                         # web UI -> crates/server/web-dist (needs wasm32 + wasm-bindgen-cli)
cargo build --release -p apiferry-server       # server -> target/release/apiferry-server
```

Details: [docs/install.md](docs/install.md) and [CONTRIBUTING.md](CONTRIBUTING.md). Tagging `v*` runs
`.github/workflows/release.yml`, which builds the server, its Docker image and the desktop app for Linux,
Windows and macOS (Intel + Apple Silicon).

## Layout

| Path | What |
|---|---|
| `crates/core` | Data model, `{{variable}}` resolution, auth, importers/exporter, native HTTP engine |
| `crates/server` | Axum server: auth, teams and workspaces, REST API, WebSocket sync, team updates, MCP, request proxy, embedded web app |
| `crates/web` | The browser UI (Leptos → WebAssembly), served by the server |
| `crates/native` | The desktop app (egui, native Rust) for Windows / Linux / macOS |
| `crates/desktop` | The old WebView desktop app (Tauri), replaced by `crates/native` |

## How sync works

Every collection, folder, request and environment has a revision number. Saving sends the
revision you started from. The server stores the change, bumps the revision and pushes it over
WebSocket to everyone who can open that workspace, and to nobody else. If someone saved first,
you get a "Use theirs / Keep mine" choice instead of silently overwriting their work (autosave
stops and asks, too). After a reconnect, the app reloads the workspace so nothing is missed.

See [ROADMAP.md](ROADMAP.md) for what's next.

---

Made by [Saikat](https://saikatroy.netlify.app/) · [☕ Buy me a coffee](https://buymeacoffee.com/njmsaikat)
