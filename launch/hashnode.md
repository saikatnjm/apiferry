# Hashnode: main article (canonical home)

Not published. Copy each field into Hashnode, then paste the article text.

## Fields

| Hashnode field | Copy this |
|---|---|
| Title | `A free, self-hosted Postman alternative in Rust that idles at 80 MB` |
| Subtitle | `Apiferry is an open-source API client with a team server you run yourself. No account, no cloud, no seat limits. It is young, and I want your feedback.` |
| Tags (max 5) | `api`, `rust`, `opensource`, `developer-tools`, `postman` (type each and pick the match from the list) |
| Cover image | `images/cover-hashnode-devto-1600x840.png` |
| URL slug (Settings) | `free-self-hosted-postman-alternative-rust` |
| SEO title (Settings → SEO) | `Free, self-hosted Postman alternative in Rust (80 MB idle)` |
| SEO description | `Apiferry is a free, open-source Postman alternative written in Rust. Native app, no login, self-hosted team server. Measured: 80 MB idle vs Postman's 599 MB.` |
| Canonical / "originally published" | leave empty. This is the original. |

## Images to add inside the article

1. Right under the heading **"Postman vs Apiferry: the measured numbers"**: drag in `images/chart-memory-idle-1200x675.png` (alt text: `Memory at idle: Apiferry 80 MB, Yaak 438 MB, Postman 599 MB, Insomnia 755 MB`).
2. Optional: one real screenshot of the app under "What Apiferry is".

## Before you publish

- [ ] The next release is out (the article says chat search, pins and office-network routing are "in the next release"; if it is out, change "next release" to the version number).
- [ ] Numbers still match `site/assets/data.js`.
- [ ] Postman's pricing sentence is still true on their pricing page.

========== COPY FROM THE NEXT LINE ==========

I use an API client every day. For years that meant Postman. This is the story of how I built a free, open-source Postman alternative in Rust, and what I measured. It is a good tool, but over time it became hard to love. It takes several seconds to open. It sits at hundreds of megabytes of memory when I am not even using it. It wants me to sign in. And my team's collections live in someone else's cloud.

So I built my own. It is called **Apiferry**. It is a native desktop app written in Rust, it looks and works like Postman, and you can run your own team server with a single small program.

This article covers why I built it, what it is, the numbers I measured, how it stays small, and where it is still weak. I am the only main developer, and the project is young. I will be honest about that all the way through.

## Why I looked for a lightweight Postman alternative

Three things bothered me.

**It is heavy.** Postman and Insomnia are Electron apps. Each one ships its own copy of a web browser (Chromium) and Node.js. That is a lot of software just to send an HTTP request. On my old laptop it shows: slow starts, a fan that spins up, and a window that eats memory while I read documentation in the next tab.

**It wants a login.** I wanted a Postman alternative that works offline, with no login. I do not want to sign in to a cloud account first. Sometimes I am offline. Sometimes the API I test is on my own machine, or on a private office network that a cloud service cannot reach.

**Team sharing lives in the vendor's cloud.** To share collections with colleagues, the usual answer is to put them on the vendor's servers and pay per seat. As far as I can see on Postman's pricing page, teams now need a paid plan. Please check their current page yourself, because plans change. For a small team that just wants to share requests, that feels like a lot.

I wanted something that opens at once, works with no account, and lets a team share everything through one server they own.

## What Apiferry is: a free, open-source API client

Apiferry has two parts.

1. **The desktop app** for Windows, macOS and Linux. It is a single 18 MB program, drawn natively with a Rust library called egui. There is no browser inside it. Open it, pick "This computer", and you can work alone. Nothing leaves your PC.
2. **The team server.** One small program (or a Docker container) with one SQLite file. Your team connects to it from the desktop app or from a web page the server also serves. There are no seat limits and no account with us.

It is built to feel familiar if you know Postman:

- Collections, folders, environments and `{{variables}}`
- Request tabs with Params, Authorization, Headers, Body and Scripts
- Pre-request and test scripts with the `pm.*` API, a Collection Runner, and the same runner on the command line for CI
- HTTP, GraphQL, WebSocket, Socket.IO, gRPC, MQTT and server-sent events
- Import from Postman, Insomnia, Hoppscotch, OpenAPI/Swagger, HAR, cURL and Apidog. Export to Postman v2.1.
- Teams, workspaces, roles (Owner, Admin, Editor, Viewer), invite links, version history, comments
- Sign-in with passwords, single sign-on, LDAP / Active Directory and two-step codes
- A built-in MCP server, so AI assistants can read and send your requests

It is MIT licensed. The code is on GitHub.

## Postman vs Apiferry: the measured numbers

I like claims I can check, so I wrote a benchmark script and put everything in the repository.

All of these were measured on one machine: an Intel Core i5-7400 (4 cores, from 2017), 8 GB of RAM, Ubuntu with GNOME. Each app was launched three times with a fresh profile, one at a time, and I report the median. Idle memory is PSS (it counts shared pages fairly) summed over the whole process tree, after 30 seconds of idle.

| | Apiferry 0.2.11 | Postman 11.71.7 | Insomnia 13.5.0 | Yaak 2026.9.1 |
|---|---|---|---|---|
| Memory at idle | **80 MB** | 599 MB | 755 MB | 438 MB |
| Peak memory while starting | **97 MB** | 995 MB | 1,215 MB | 613 MB |
| Time until ready | **0.24 s** | 9.3 s | 7.7 s | 2.0 s |
| CPU while idle (of one core) | **0.0%** | 13.5% | 2.9% | 0.6% |
| Processes while idle | **1** | 7 | 7 | 4 |
| Installed size | **18 MB** | 653 MB | 1,654 MB | 229 MB |
| Download size | **8.4 MB** | 174 MB | 463 MB | 80 MB |

A few honest notes on these numbers:

- **"Ready"** means a window exists and the app's whole process tree has settled. Electron apps never go fully quiet, so "settled" is the fair bar.
- For **Insomnia**, the "ready" time and the idle CPU are its better numbers from an earlier run on the same PC. On the newer run its graphics process kept redrawing at about 87% CPU, and I did not want to be unfair to it.
- **Yaak** is also a Tauri/Rust app, and it uses the web engine that comes with the operating system. That engine is not counted in its size.
- This is **one old Linux PC**. I have not yet measured Windows or macOS. Your numbers will differ. The scripts are in the repository, so you can run them yourself and tell me if I got something wrong.

The team server is small too, measured with `scripts/bench.py`:

- 12 ms to start
- 9.2 MB of memory at idle, and 36 MB with a 5,000-request workspace loaded
- 2.3 ms (median) from one person saving to the change showing on a teammate's screen
- 158 ms to import 5,000 requests
- The whole server and its web app are one 13 MB file

## How Rust and egui keep it light

Most of the saving comes from what the app does not include.

**No browser engine.** An Electron app starts a copy of Chromium, often with several helper processes. Apiferry is one process. The user interface is drawn straight to the window by egui, which is an "immediate mode" toolkit: each frame, the code describes what to show, and the toolkit draws it. There is no page, no DOM and no JavaScript framework in the way.

**No garbage collector.** Rust frees memory at the moment it is no longer used. Memory does not pile up waiting for a cleanup pass.

**Idle means idle.** The app only repaints when something changes. That is why CPU use is 0.0% when you leave it open and do not touch it.

**Size work, with measurements.** I treated the file size and memory like a budget. For example, the app's server code was generic over the reply type, so each of about 300 call sites carried its own copy of the whole request code. I moved the shared part into one function, and the program got half a megabyte smaller with the same behaviour. I also turned off response compression in the built-in server, because it only talks to the app over `127.0.0.1`, where compressing and unpacking every answer is wasted work. I wrote down the things I tried and did not keep, too, such as a smaller build setting that would make a crash close the whole app and lose your work. Not worth it.

The long version, with the build table, is in the repository under `docs/native-ui.md`.

## A free, self-hosted team server you can run in five minutes

The team server is the part I am most happy with, because it removes the cloud question.

```bash
curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | sh
```

On Windows there is a PowerShell one-liner, and there is a Docker image too. The installer starts the server, prints the address to open and a one-time setup code. You open the address, make the admin account, and share the link with your team. That is the whole setup. It needs no admin rights. Every download is checked against the release's checksums, and nothing is installed if they do not match.

Then the team gets live sync. Every save reaches teammates in a couple of milliseconds. If two people change the same request, the second person is asked which version to keep. Nothing is overwritten quietly. There is history with restore, comments, an audit log for admins, and roles per workspace or per collection.

Your data is one SQLite file that you can back up like any other file. Secrets in the Vault stay on your own computer and are never sent to the server.

## The office network and the tunnel

Many teams run their server on a machine in the office and reach it from home through a tunnel, such as Cloudflare Tunnel, Caddy or a VPN. That usually means two addresses and a lot of switching.

The next release makes this automatic. In the office, the app talks straight to the server over the LAN, so nothing goes through the tunnel and chat and sync feel instant. Outside the office, it uses the public address by itself. It switches routes when a connection drops and checks the office route again every two minutes. A request that never reached the server is retried once on the other route.

On the security side: after you sign in, the server gives you a key of your own. Before the app sends your session over the LAN, it asks the server to prove it holds that key. The server answers that check only from the local network, never through a tunnel. So another machine that happens to have the same IP address on some other network gets nothing. One caveat I put on the site too: inside the office the traffic is plain HTTP, as on most office networks, so keep port 8080 closed on your router.

*(This feature is finished and tested, but it is in the next release, not the current one.)*

## Team chat

Apiferry also has chat built in: team channels, direct messages with read ticks, @mentions, and sharing requests, files and snippets. Messages are stored in your own server's database. History loads 50 at a time, and files download only when you click them.

The next release adds **search across your chats** (text and file names, the newest 50 matches, click to jump to the message) and **pinned messages** (up to 50 per chat).

I added chat because "can you send me that request?" is the most common thing teams say about API clients, and a link to the request inside the tool beats pasting it into another app.

## More in the app

Besides the big pieces above, here is what else is in the app today:

- **Vault:** keep tokens and passwords on your own computer only. Use them in requests and scripts without sharing them.
- **Save values from a response:** pick a value in the response and Apiferry saves it to a variable after each send. Or keep your own `pm.environment.set` line.
- **Find and replace** across every part of every request, with a preview before anything changes. Secrets stay masked.
- **Trash with Restore** for deleted collections, requests and environments.
- **Response viewer:** search the body, wrap long tokens, pick a format, and see a JSON list as a table.
- **Import from a link:** paste the address of a Swagger UI, ReDoc or OpenAPI page. Re-import later to add new endpoints without touching your edits.
- **Mock servers, monitors and published API documentation**, run from your own server.
- **Git backup** (off until you turn it on). It leaves tokens and secrets empty unless you tick the option to include them.
- **Password reset without email:** an admin approves a request and gives the person a one-time code.
- **A built-in MCP server**, so AI assistants can read and send your requests.

## How to migrate from Postman (step by step)

This is meant to take a few minutes.

1. In Postman, open a collection's **...** menu, choose **Export**, then **Collection v2.1**. Export environments the same way, or use Settings → Data → Export data for everything at once.
2. In Apiferry, press **Ctrl+O** and drop the files in. It shows what it found before it adds anything.
3. Keep working. The layout and the shortcuts are the same, and your `pm.*` scripts run as they are.

What comes across: folders, requests, bodies, path variables, descriptions, saved examples, variables, environments, and scripts at collection, folder and request level. Bearer, Basic, API key, OAuth 2.0, Digest and AWS Signature auth also come across.

What does not: some auth types (NTLM, Hawk, Akamai EdgeGrid, JWT) are kept in the file but not used when sending, so you set those by hand. Monitors, mock servers and published documentation are not part of Postman's export, so you set those up again. The full list is in `docs/switch-from-postman.md`.

## What it does not do yet (honest limits)

I would rather you hear this from me.

- **It is young, and mostly one person.** I am the main developer. There is no company behind it and no support contract. Bugs will be fixed as fast as one person can.
- **Linux is measured; Windows and macOS are not.** Builds for all three exist, but I have only run the benchmarks on Linux. Builds for macOS and Windows are not code-signed yet, so the first start may show a warning.
- **Postman does more.** Postman has Flows, a public API network, monitors that run from its own cloud, a long list of integrations, and a vendor with an SLA. If your team depends on those, stay where you are.
- **Script libraries.** Some libraries that Postman scripts can use, such as lodash, moment and cheerio, are not in Apiferry's script engine yet. They are on the roadmap.
- **The release is catching up with the code.** The newest features are not in a tagged release yet. The first time you try it, check the install page for what is current.

One more point about the benchmarks: they compare a young, small app with mature, large ones. Having fewer features is part of why it is light. I have tried to keep the weight down while adding things, and I measure after each release. You can judge whether I keep that promise.

## Try it

- **Website:** https://saikatnjm.github.io/apiferry/
- **Code and releases:** https://github.com/saikatnjm/apiferry
- **Benchmarks and how to repeat them:** https://saikatnjm.github.io/apiferry/benchmarks.html

Install the desktop app:

```bash
curl -fsSL https://saikatnjm.github.io/apiferry/app.sh | sh
```

Open it, pick **This computer**, and import one of your Postman collections. If it takes more than five minutes to get your first request sent, that is a bug in my onboarding, and I want to hear about it.

## I would love your feedback

If you try it, please tell me:

- What was the first thing that annoyed you?
- Which Postman feature did you miss?
- Did the numbers match what you saw on your machine?

You can open an issue on GitHub, or reply here. If it saves you time, a star on the repository helps other people find it. That matters a lot for a project with one developer and no marketing budget.

Thanks for reading.

— Saikat

