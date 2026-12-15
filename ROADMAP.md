# Apiferry roadmap

Principles: **robust first, then fast and light.** Every feature ships with tests, a code review,
and a benchmark check (startup, RAM, sync latency, bundle size) so we never get slower.

## Next
- [ ] **Release the native desktop app** (the next tagged release): the one-line installers, the
      .deb / .dmg / .exe files and the Docker image all come from it.
- [ ] Redo the website benchmarks with the native app (they still show the v0.1.0 WebView app).
- [ ] Signed builds for macOS and Windows, so the first start shows no warning.
- [ ] Publish the crates on crates.io, so `cargo install apiferry` works.
- [ ] Measure the native app on Windows and macOS (only Linux is measured so far).
- [ ] Scripts: lodash, moment, cheerio, xml2Json and AES in CryptoJS (see docs/scripting.md).

## Native desktop app (done, 2026-12-11)
- [x] The desktop app is drawn natively in Rust with egui (`crates/native`), replacing the WebView
      (Tauri) app: one 16 MB program, 0.1 s to open, about 80 MB of memory idle, one process
      (docs/native-ui.md). The web app stays for browsers.
- [x] Includes This computer (built-in server) and team servers, live sync,
      teams and workspaces, `pm.*` scripts on QuickJS, the Runner, import and export, cookies,
      certificates, proxy, GraphQL, WebSocket, Socket.IO, gRPC, MQTT and SSE.
- [x] Release builds for Linux (.deb, .tar.gz), Windows (.exe) and macOS (.dmg, Apple Silicon and
      Intel), and one-line installers that check every download (scripts/install.sh, scripts/install.ps1).
- [x] The team server installer starts the server as a service and prints the address and setup code.

## Earlier (asked 2026-12-08)
- [x] **Standalone desktop app:** works with no server. It runs the server's code inside the app on
      127.0.0.1 with a local SQLite database in the app's data folder and signs in by itself
      ("Use on this computer" on the first screen). Connecting to a team server stays an option.
- [x] **One-click downloads:** modern Windows / macOS / Linux buttons on the site that download the
      right installer straight from the latest published release (stable asset names).
- [x] Re-tag v0.1.0 to the latest code and publish the release (done 2026-12-08).
- [x] First-run screen: no setup code on the server PC itself; the code stays the same across restarts (data/setup-code.txt). Browsers autofill the username into the Setup code field. Mark it
      `autocomplete="one-time-code"` and move it below Name/Email; say where the code is (console, or
      `journalctl --user -u apiferry | grep "Setup code"` with --service).

## v0.1 — core (done)
- Postman-style UI: sidebar (Collections / Environments / History), request tabs with preview tabs,
  method + URL + Send/Save, Params / Authorization / Headers / Body / Scripts / Docs, response viewer
  (Pretty / Raw / Preview / Headers, status, time, size), dark + light themes
- Collections with nested folders, environments, `{{variables}}`, auth inheritance
- Import: Postman v2.0/v2.1 collections, environments and data dumps; Insomnia v4 JSON; Hoppscotch;
  OpenAPI 3 / Swagger 2 JSON files. Export: Postman v2.1
- Self-hosted server: single binary, first-run admin setup, users, teams with roles
  (owner / admin / editor / viewer), unlimited members
- Real-time sync: every save reaches the team over WebSocket in ~2 ms; revision-based conflict
  detection ("Use theirs / Keep mine"); heartbeat + automatic resync after reconnect
- Web app + desktop app (Windows, Linux, macOS) from one Rust codebase

## v0.2 — import everything (in progress)
- [x] **Import from a link**: OpenAPI / Swagger spec URL, or a Swagger UI / ReDoc page link with
      auto-discovery (`/v3/api-docs`, `/swagger/v1/swagger.json`, `/openapi.json`, `/api-json`,
      `swagger-config`, `swagger-initializer.js`, ...)
- [x] OpenAPI / Swagger **YAML**
- [x] Insomnia v5 YAML, HAR files
- [x] **Re-sync a collection from its spec link** (keeps your saved examples, adds new endpoints)
- [x] Apidog: import its Postman / OpenAPI export (how-to: docs/from-apidog.md)
- [x] cURL import (paste a `curl` command into the URL bar, like Postman)

## v0.3 — daily-driver parity with Postman
- [x] Variable highlighting in the URL bar (green = resolved, red = missing) with hover values
- [x] `{{` autocomplete for variables (including `{{$random…}}` as you type, like Postman)
- [x] Code snippets (`</>`): cURL, Fetch, Axios, Python requests, Go, C# HttpClient, HTTPie
- [x] Cookies manager (per-domain jar), "Send and download"
- [x] File fields in form-data (Text / File per key) and binary bodies; the file (up to 10 MB) is kept with the request so teammates send the same one
- [x] Saved response examples per request
- [x] Globals scope (`pm.globals`, kept in this browser per workspace)
- [x] Initial vs current values: current values stay on this device (scripts, Capture and "Set as variable" write there); secret type; Persist All / Reset All
- [x] Collection runner (run a folder, see pass / fail table)
- [x] Find in response body (Ctrl+F)
- [x] Response time breakdown on hover (DNS lookup, connect + TLS + server wait, download)
- [x] Settings > Proxy (system / none / custom with bypass list) and Certificates (CA file, client certificates by host for mutual TLS)
- [x] Keyboard-first command palette (Ctrl+K)
- [x] Tab right-click menu (Duplicate, Close Others, Close to the Right, Close All, Reveal)
- [x] Request Settings tab: SSL verification, follow redirects, timeout per request
- [x] OAuth 2.0: Client Credentials and Password grants with Get New Access Token; Postman import/export
- [x] Response filter (JSONPath: `$.items[*].id`, `$..id`, slices) and word wrap
- [x] System theme (follows the OS light/dark setting live)

## v0.4 — scripts and tests
- [x] Pre-request and Post-response scripts with a `pm.*`-compatible API (pm.test, pm.expect,
      pm.response, pm.environment / collectionVariables / globals / variables, pm.request,
      pm.sendRequest, console.*). Runs in a throwaway Web Worker: the browser's own JS engine,
      no bytes added to the WebAssembly bundle, 10 s limit
- [x] Test Results tab (All / Passed / Failed) and a Console (Ctrl+Alt+C)
- [x] Collection- and folder-level scripts
- [x] Chained requests: `pm.environment.set` from a response (common lines), click-to-capture, Capture tab
- [x] **Visualizer**: `pm.visualizer.set(template, data)` with Handlebars templates (each / if /
      unless / with / else, @index / @key, ../), `pm.getData()` in the page; shown as Visualize in
      the response, in a sandboxed frame with no access to the app

## v0.6 — beyond HTTP
- [x] **WebSocket requests** (New → WebSocket): Connect, Message composer (Text / JSON, {{variables}}),
      Params, Headers, subprotocols, a searchable message log with handshake details; saved in
      collections like any request; the server relays the connection, as it does for HTTP
- [x] **Mock servers** (collection menu → Mock collection): answers with the saved examples that
      match method and path; `x-mock-response-name` / `x-mock-response-code`; one click makes an
      environment with `baseUrl` set to the mock
- [x] **Socket.IO requests** (New → Socket.IO, v3/v4 servers): namespace from the URL path, handshake
      path in Settings, emit events with a name and JSON / text argument, Ack, every received event
      logged with its name; the protocol is spoken in the app over the same relay (no library)
- [x] **GraphQL schema and autocomplete**: the schema is fetched by an introspection query sent
      like the request (its headers, auth and variables), on first focus of the query editor or
      with Refresh schema; fields, arguments and `__typename` are suggested where the caret is
      (aliases, fragments, `... on Type` understood); Ctrl+Space shows all; no GraphQL library
- [x] **gRPC requests** (New → gRPC): methods from server reflection or a pasted `.proto` (no
      protobuf library: a small parser and the JSON mapping in `core/src/proto.rs`), example
      messages, metadata, unary and all three streaming kinds, status, metadata and trailers;
      the server makes the HTTP/2 call
- [x] **MQTT requests** (New → MQTT, 3.1.1, mqtt:// and mqtts://): subscribe to topics on connect,
      publish with QoS and retain, username and password; spoken by the server over the relay
- [x] **GraphQL subscriptions**: a `subscription` query opens a WebSocket (graphql-transport-ws or
      graphql-ws) and each event is added to the response; Cancel ends it
- [x] Postman export keeps WebSocket, Socket.IO, MQTT and gRPC settings (an `_apiferry` field
      Postman ignores), so they survive a round trip

## v0.7 — outside the app
- [x] **Command-line runner**: `apiferry-server run collection.json -e env.json` with Newman's
      options (iterations, data files, folders, --bail, JSON report, exit codes); scripts run in
      Node.js with the app's own sandbox when it is installed (docs/cli.md)
- [x] **Monitors** (collection menu → Monitor): the server runs a collection every 5 minutes to
      daily with an environment and keeps the last result; Run now
- [x] **Packages** (`pm.require`): shared script code per workspace (workspace menu → Packages)
- [x] **Vault** (`pm.vault`, `{{vault:name}}`): secrets kept in your browser only
- [x] **Published API documentation** (collection menu): a public page with Markdown descriptions,
      code samples, example responses, search and an environment for `{{baseUrl}}` (docs/api-docs.md)
- [x] **CI**: unit tests, the size budget and the end-to-end checks on every pull request

## v0.5 — team features
- [x] Teams and workspaces like Postman: a team has many workspaces, open to the team or private
      to chosen people with their own roles; personal workspaces; move a workspace in or out of a team
- [x] Add people by email (for the server's admin, an account with a one-time temporary password
      is made when needed);
      everyone can change their own name and password
- [x] Team updates: a per-workspace "what I changed" feed with a **Notify team** button on each
      request, unread counts, system notification and sound; off until an admin switches it on
- [x] Team chat in the desktop app: channels and direct messages, read ticks, @mentions, files
      and snippets, notification sound and unread badge (0.2.10, 0.2.11); search one chat or all
      chats (Ctrl+F) and pin up to 50 messages per chat (0.2.12)
- [x] Autosave with a delay you choose (never overwrites a teammate's newer version)
- [x] Activity feed (who changed what), version history per request with restore
- [x] Comments on requests
- [x] Fork / merge a collection, share a read-only link (/share/{token}: docs page + Postman download, secrets hidden)
- [x] Roles per collection
- [x] Audit log for admins
- [x] Digest and AWS Signature v4 auth (signed by the engine; Postman, Insomnia and Hoppscotch import/export)

### Collaboration plan (lightweight)
Rules for every phase: no new libraries; one small SQLite table each; panels load their data
only when opened (nothing added to the workspace snapshot or startup); live updates reuse the
existing WebSocket events. Budget: under ~80 KB more WebAssembly for all five phases.
Result: +58 KB gzipped (823 → 881 KB; +169 KB before compression).
Re-sync, read-only links, Digest and AWS auth: +12 KB more (881 → 893 KB gzipped).
Visualizer, WebSocket requests, mock servers: +25 KB more (893 → 918 KB gzipped); server +0.4 MB.
Size pass: every `on:` handler boxed to one shared type (`util::ev_fn`), so the UI library's event
code is built once per event kind instead of once per handler: 918 → 868 KB gzipped
(639 → 617 KB Brotli, which is what the server actually sends).
Budget now measured in Brotli, as sent. Second pass: reactive attributes and `<Show>` boxed
(`util::rx`, `util::When`), one shared `<For>` (`util::each`) and one shared sort (`util::sort_with`):
617 → 593 KB Brotli (868 → 826 KB gzipped). Source paths in panic messages are remapped, so the
shipped file no longer contains the build machine's home folder.
Third pass (2026-12-11): JSON is always read through a `serde_json::Value` (`de::from_json`), and the
tagged enums (Auth, Body, ItemData, Event) are read by hand (`core/src/de.rs`), so each type has
one reader instead of a text one plus serde's buffered "Content" one: 597 → 561 KB Brotli.
Socket.IO requests +4 KB, GraphQL autocomplete +8 KB: 569 KB Brotli (791 KB gzipped).
Sign-in methods, gRPC, MQTT, subscriptions, vault, packages and monitors +30 KB: 599 KB Brotli
(833 KB gzipped). The budget is now full: the next feature has to pay for itself.
Fourth pass (2026-12-11): structs are read only from JSON objects (`de::from_value`), so serde's
unused struct-from-array reader is gone from every type, and the API helpers share one fetch:
599 → 587 KB Brotli (817 KB gzipped). CI now fails a pull request that goes over 600 KB.
wasm-opt `-Oz --gufa -Oz --converge`: 585 KB (816 KB gzipped).

Idle cost (2026-12-11): the monitor scheduler sleeps until the next monitor is due (none: no
wakeups), and the app's 10 s connection watchdog became one timer re-armed by each message.
An idle server with no one connected: 6 → 0 wakeups in 130 s, 10.3 MB RSS. At most 4 worker
threads, however many cores the machine has.

1. **History and activity (done).** A `versions` table filled where documents are saved. Edits by
   the same person within 10 minutes fold into one version; at most 50 versions per document.
   Deletes keep the last copy, so a deleted request, folder, collection or environment can
   be restored. Right-side panel per request: History (who, when, view, restore). Workspace
   Activity feed: who changed what, with restore for deletes. Documents made before this
   keep their earlier state on their first change.
2. **Comments (done)** on requests and collections: a `comments` table, a Comments panel beside
   History, a count on the button, edit/delete your own (workspace admins can delete any).
3. **Audit log for admins (done):** an append-only `audit` table (sign-ins, failed sign-ins, users,
   teams, roles, invites, tokens, server settings, workspace deletes), capped at 20,000 rows,
   a filterable list in Admin settings.
4. **Roles per collection (done):** a `collection_roles` table that gives one person Editor or Viewer
   on one collection, over their workspace role. Every collection, request and folder change
   checks it; the client gets only its own overrides.
5. **Fork and merge (done):** fork a collection into any workspace you can edit; the fork remembers
   its source and which request is which. Merge into the source and Pull from it, with a
   summary (changed, added, removed) before anything is written, and versions recorded so a
   merge can be undone request by request. Fork links live in a `forks` table (not in the
   collection), so the snapshot is unchanged. Requests only the target has are left alone.

Setup made easier (done): no setup code is asked for on the server PC itself; the code
stays the same across restarts, is kept in `setup-code.txt` and shown by
`apiferry-server --setup-code`; the app's server box also takes an invite link.

## Authentication plan
1. **Email + password (now).** Works on an office LAN with no internet, no third party.
   Argon2 hashing, 30-day idle session expiry, admin-created accounts.
2. **Invite links and add-by-email (done).** A link with a role, expiry and use count, or an
   account made from an email with a temporary password the person must replace at first sign-in.
3. **Single sign-on via OpenID Connect (done).** One generic OIDC integration covers Google
   Workspace, Microsoft Entra ID / Office 365, Keycloak, Authentik, Okta. Restrict to your
   company domain (e.g. only `@company.com`). Note: Google and Microsoft require the server to be
   reachable at an HTTPS domain for the login redirect, so SSO is for servers with a domain;
   plain-LAN servers keep using email + password.
4. **Done (2026-12-11):** single sign-on (OIDC, PKCE), two-step codes (TOTP, RFC 6238) and
   LDAP / Active Directory sign-in, all in Settings → Sign-in methods (docs/sign-in.md).
   API tokens for CI were already there.

## Performance budget (measured with `scripts/bench.py`)
| Metric | Budget | v0.1 |
|---|---|---|
| Server startup | < 50 ms | 12 ms |
| Server RAM idle | < 20 MB | 9 MB |
| Save → teammate sees it (p95) | < 10 ms | 3.3 ms |
| Open 5,000-request workspace | < 150 ms | 64 ms |
| Web UI download (WebAssembly, Brotli, as the server sends it) | < 600 KB | 460 KB gzip at v0.1; now 585 KB (816 KB gzip) |
