# Reddit drafts

Not posted. You post them yourself.

**Before every post:** read that subreddit's rules and sidebar *today*. Self-promotion rules differ and change. Many subs want you to be an active member first (roughly "10% of your posts can be your own project"). If you have not taken part in a sub before, spend a week commenting helpfully first. Some subs need a mod's OK, or only allow projects on a set day. If the rules say no, don't post. Do not post the same text to all of them on the same day, and don't cross-post to many subs at once.

Reply to every comment. Say it is your own project in the post itself (all drafts do).

**Versions (updated 2026-12-20):** the current release is **0.2.14**. The benchmark numbers were measured on **0.2.12** and say so. 0.2.13 was re-measured at 77 MB idle, next to a 0.2.12 control that also measured 77 MB, so "about 79 MB" still holds. On 0.2.13 the time until ready varied from 0.10 to 0.39 s (median 0.25 s, while the 0.2.12 control measured 0.10 s), and 0.2.14 was not re-measured. So no draft promises "under a quarter of a second" any more: quote the 0.10 s median and say it was 0.2.12.

**Screenshots:** Reddit and HN readers want to see the app. Real screenshots are on the site (homepage tour): https://saikatnjm.github.io/apiferry/ (files in `site/assets/shots/`: main window, environments, scripts, runner). On subs that allow image posts, attach the main window; otherwise link the site.

---

## 1. r/rust

**Flair:** `🛠️ project` (check the current flair list; it has been called "project" or "Project" before)

**Title:** `Apiferry: a Postman-style API client in Rust + egui (one process, ~79 MB idle), with a self-hosted team server`

**Body:**

Hi r/rust. I'm the author of Apiferry, an open-source (MIT) API client. I'm sharing it here because most of it is Rust, and I'd like feedback from people who know the ecosystem.

- **Desktop app:** egui, no WebView, one process. 18 MB program, ready in 0.10 s (median), 79 MB idle (PSS, whole process tree), 0.0% CPU when untouched. Measured on 0.2.12 on an i5-7400 with 8 GB on Linux, median of 3 runs. Windows and macOS are not measured yet. The current release is 0.2.14.
- **Server:** axum + SQLite, one binary, about 9 MB idle. Live sync over WebSocket.
- **Web app:** Leptos compiled to WASM, 598 KB with Brotli in 0.2.14. CI fails a PR that goes over 600 KB, so every feature has to pay for itself.
- **Shared `core` crate** for the data model, importers, auth and the HTTP engine. `pm.*` scripts run on QuickJS via rquickjs.
- **Built-in MCP server**, so AI tools (Claude Code, Cursor and others) can read and send your requests; 0.2.13 added a three-click Connect panel.
- **Install:** one-line installers, the GitHub releases, or Rustyard (the Rust app store).

Size work I wrote up in docs/native-ui.md, including what I did *not* do: `panic = "abort"` (would lose unsaved work on a panic), system fonts (costs memory), UPX. One win was un-monomorphizing a generic `Net::call` that had ~1,200 copies, which saved ~0.5 MB.

Honest bits: it's young, one main developer, and Postman does a lot more.

Things I'd love opinions on: egui patterns for large editors and long lists, and whether my benchmark method is fair.

Repo: https://github.com/saikatnjm/apiferry
Benchmarks and method: https://saikatnjm.github.io/apiferry/benchmarks.html
Screenshots: https://saikatnjm.github.io/apiferry/

---

## 2. r/selfhosted

**Flair:** pick the one that fits current rules (often "Release", "Software Development" or "New Project"; some times you must use a specific "AI" or "Vibe-coded" disclosure flair. Read the rules).

**Title:** `Apiferry: self-hosted API client server for teams (Postman alternative), one binary + SQLite, ~10 MB RAM`

**Body:**

Hi r/selfhosted. I made Apiferry, a free, open-source (MIT) API client. The part for this sub is the team server.

- One small program and one SQLite file. No Postgres, Redis or Node. About 9 MB of RAM idle, 36 MB with a 5,000-request workspace (my measurements).
- Install with a one-liner (checks checksums, no admin rights, runs as a service) or Docker:
  `docker run -d --name apiferry --restart unless-stopped -p 8080:8080 -v apiferry-data:/data ghcr.io/saikatnjm/apiferry`
- No account with us, no telemetry service, no seat limits. Teams, workspaces, roles, invite links, version history, comments, audit log, and a built-in chat.
- Sign-in: passwords (argon2), SSO (Google, Microsoft, Okta...), LDAP / AD, two-step codes.
- Works behind Cloudflare Tunnel, Caddy or a VPN. It switches automatically between your office LAN address and the public one.
- Backups: a Git backup option that leaves secrets empty unless you tick a box. Vault secrets never leave a user's own computer.
- AI tools: a built-in MCP server, so Claude Code, Cursor and others can use your collections through your own server, with tokens you can see and revoke.
- Upgrades keep your data, and the install page shows how to go back to an older version if a new one gives you trouble.

It talks to a desktop app (Windows, macOS, Linux) that looks like Postman. Alone, you can skip the server entirely.

Honest bits: it's young and mostly one developer. Keep port 8080 closed on your router and use HTTPS for any public address.

Repo: https://github.com/saikatnjm/apiferry
Self-hosting guide: https://github.com/saikatnjm/apiferry/blob/main/docs/self-hosting.md

I'd like to hear what's missing for your setup (reverse proxy examples, backup, SSO).

---

## 3. r/webdev (or r/programming)

r/webdev is the better fit. r/programming is strict about project posts and usually wants a technical article, not a launch. If you use r/programming, post the technical Medium article (once published) instead of the project.

**Flair (r/webdev):** `Showoff Saturday` if the sub restricts project posts to that day (it often does; check). Otherwise follow the current rules.

**Title:** `Showoff Saturday: I built a Postman alternative in Rust that idles at 79 MB (Postman: 599 MB)`
(Use "Showoff Saturday" in the title only if the rules ask for it.)

**Body:**

I got tired of waiting for Postman to open and watching it sit on hundreds of MB, so I built Apiferry: a free, open-source, Postman-style API client.

On one old Linux PC (i5-7400, 8 GB), measured three times each (Apiferry 0.2.12; the current release is 0.2.14):

| | Apiferry 0.2.12 | Postman 11.71.7 |
|---|---|---|
| Idle memory | 79 MB | 599 MB |
| Time to ready | 0.10 s | 9.3 s |
| Installed size | 18 MB | 653 MB |

It's native Rust with no embedded browser. It imports Postman collections (v2.1) and environments, runs your `pm.*` scripts, and handles HTTP, GraphQL, WebSocket, gRPC, MQTT and SSE. For teams there is an optional self-hosted server with live sync, so you don't need anyone's cloud.

I'm the author. It's young, one main developer, and Postman still has features it lacks (Flows, cloud monitors, many integrations). Windows and macOS aren't benchmarked yet.

What would stop you from switching? That's the feedback I'm after.

Repo: https://github.com/saikatnjm/apiferry
Site, with screenshots: https://saikatnjm.github.io/apiferry/

---

## Order and spacing

r/rust first, r/selfhosted two or three days later, r/webdev another few days after. Not on the same day as Show HN. See README.md.
