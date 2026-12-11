# Apiferry Native: the plan

Goal: the desktop app drawn natively in Rust (egui), so it feels as familiar as Postman but uses a fraction of
the resources. Postman's layout, names, shortcuts and workflow, in Apiferry's own look: cyan to violet, never
Postman's logo, name-as-brand or orange. The web UI (`crates/web`) stays for browser and team access. The server
(`crates/server`) is unchanged: the native app is one more client of its REST + WebSocket API.

Budget the whole app must stay inside (prototype measured 73 MB idle, 0.10 s ready, 1 process):
idle memory **under 110 MB PSS**, time to ready **under 0.3 s**, **0% CPU** while idle (repaint only on input,
network events or running animations), binary **under 15 MB**.

## Architecture (crates/native)

```
main.rs        window, fonts, theme install, App::ui dispatch
app.rs         App: owns State + Net; top-level layout (header, sidebar, tabs, workbench, footer, modals)
state.rs       State: everything the web Store (crates/web/src/store.rs) holds, as plain fields
               (me, workspaces, collections, items, envs, tabs, history, settings, notices, console, ...).
               Methods mirror the Store: open_item, close_tab, save, send, apply(Event), move_item, ...
net.rs         Net: one tokio runtime (2 worker threads, built lazily) + an inbox.
               net.call(Method, path, Option<body>, |st: &mut State, Result<Value, ApiError>| ...)
               runs the request off-thread, queues the closure, calls ctx.request_repaint().
               App::ui drains the inbox first each frame. Also: the live WebSocket (/api/ws) with reconnect,
               and engine sends (apiferry_core::engine::send) the same way.
local.rs       "This computer": starts apiferry_server::start_local (same as crates/desktop) when chosen.
persist.rs     small JSON files in the app's config dir: servers, token, open tabs, settings, history.
theme.rs       palettes (dark default, light), spacing, radii, text styles, egui Visuals; method colours.
icons.rs       the SVG icons of crates/web/src/icons.rs, drawn with egui's painter (own tiny path parser).
widgets/       reusable pieces: code editor (highlight JSON/JS/XML/HTML/GraphQL + {{var}} chips),
               kv table (Postman's key/value grid with bulk edit), tabs strip, split panes, tree,
               context menu, toast, modal, command palette, method badge, status pill, dropdown.
ui/            one file per screen, each porting the matching web module:
               signin, sidebar (collections/envs/history/activity), request (url bar, params, auth,
               headers, body, scripts, settings), response (pretty/raw/preview, headers, cookies,
               tests, timings, examples), env editor, globals/vault, console, runner, graphql,
               websocket, socketio, grpc, modals (import/export, share/publish docs, mock, monitor,
               fork/merge, roles, team, workspace, settings, shortcuts), comments/changelog panel,
               notifications dock, collection/folder overview.
script/        pm.* scripts: QuickJS (rquickjs, small and fast) running the same sandbox as
               crates/web/assets/sandbox.js: pm.environment/collectionVariables/globals/variables,
               pm.request, pm.response, pm.test + pm.expect (chai subset), pm.sendRequest,
               console.*, pm.visualizer (rendered as a table/plain text). Pre-request + tests,
               folder and collection scripts in Postman's order. A fresh, time-limited context per run.
```

Rules: no emoji in the UI (icons only); keep the console ASCII sloth + coffee link where the web app has them;
no new crates except eframe/egui and rquickjs, plus ones already in the root Cargo.lock; every network
call goes through Net; no busy loops, polling or timers that repaint while idle.

## Lightweight rules (from the user: as light as possible, never at the cost of a feature or a bug)

- No dependency or crate feature unless a feature needs it; default-features off; audit `cargo tree -d`
  for duplicate versions before each release.
- Nothing runs while idle: no timers, polling or repaint loops. One lazily-built tokio runtime (max 2 workers).
  The QuickJS runtime is created only when a script exists and dropped after the run.
- Derived data is cached (pretty JSON, highlighted layouts). Big text is rendered by visible rows only.
  A closed tab frees its response.
- Release profile is measured, not guessed: opt-level "s" vs "z" compared on size, memory and speed.
  Embedded fonts vs system fonts decided by measurement.
- Plain, everyday words in the UI. No jargon.

## Rust flavour (part of the brand, not decoration)

Developers pick tools "rewritten in Rust" (uv, Ruff, Zed, Codex); Rust has been the most admired language in the
Stack Overflow survey for years. Apiferry should wear that proudly and *prove* it, tastefully:

- **Live proof in the status bar**: "Native Rust · 74 MB · started in 0.10 s" read from the app's own process
  (memory refreshed only when the status bar repaints anyway, never by a timer). Clicking it opens
  "Under the hood": the crate stack (egui, tokio, reqwest, rustls, QuickJS), "no Electron, no WebView,
  no garbage collector", and a side-by-side of our numbers vs typical Electron clients, linking the benchmark.
- **Rust-native touches developers recognise**: `cargo install apiferry`; a Ferris-friendly empty state
  (Ferris is the public-domain Rust mascot; the Rust logo itself is a trademark: never use it);
  monospace tabular numbers; a crisp, compiler-like console (`warning:`/`error:` styling for script output).
- **An optional "Ferrous" theme** (deep rust-iron and steel, opt-in, never the default; distinct from
  any other product's brand colour). Default stays Apiferry cyan to violet.
- **Launch where Rust developers are**: r/rust (show-and-tell), This Week in Rust, Show HN, awesome-rust,
  crates.io for `apiferry-core`. Site and README lead with "Native Rust. No Electron. No WebView."

## Milestones

1. **Foundation**: theme, icons, Net, State, sign-in (team server or This computer), snapshot load,
   live sync, sidebar tree, tabs, request builder, send, response viewer, save. Daily use works.
2. **Editors**: params/headers/body (all types), auth (all types), variables (highlight, hover, autocomplete),
   environments, globals, vault, cookies, history, code snippets, cURL paste/import, examples.
3. **Scripts and tests**: QuickJS pm.*, test results, console, collection runner (iterations, data files).
4. **Team**: workspaces/teams switcher, roles, invites, comments, changelog/versions, notifications,
   publish docs, mock servers, monitors, fork/merge, spec sync, MCP tokens, admin, 2FA/SSO sign-in.
5. **Protocols**: GraphQL (schema + query editor), WebSocket, Socket.IO, gRPC.
6. **Premium polish**: command palette (Ctrl+K), every Postman shortcut, smooth tab/sidebar animations,
   drag and drop everywhere, light/dark/system theme, zoom, high-DPI, accessibility, empty states.
7. **Ship**: replace crates/desktop in release.yml (Linux deb/AppImage, Windows, macOS), bench numbers on
   the site, docs.

## Working agreement for parallel agents

- Each agent owns the files named in its brief; it never edits another agent's files. Shared files
  (Cargo.toml, main.rs, app.rs, state.rs, mod lists) change only through the lead.
- Builds are serialised machine-wide and gentle on the PC: always run cargo through
  `/tmp/claude-1000/s/284953805660/scratchpad/ncargo.sh <subcommand> ...` (flock + 2 cores + nice 19 + 1 job).
  Prefer `ncargo.sh check`; run `ncargo.sh test` for your own unit tests. Never run cargo any other way.
- Port behaviour from the matching web module; when unsure, the web module is the spec.
