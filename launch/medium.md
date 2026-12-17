# Medium: technical article

Ready to post (checked 2026-12-17: Hashnode link filled in, all links return 200). Not published yet.

## Fields

| Medium field | Copy this |
|---|---|
| Title | `Keeping a desktop API client at 79 MB idle with Rust and egui` |
| Subtitle | `No browser engine, one process, 0% CPU when idle. What I measured and what I cut.` |
| Tags (max 5) | `Rust`, `Software Engineering`, `Performance`, `Open Source`, `Developer Tools` |
| Image | `images/chart-memory-idle-1200x675.png` as the top image, `images/cover-hashnode-devto-1600x840.png` is also fine |
| Canonical | not needed (different text from the Hashnode article) |

## Tips for Medium

- Replace `https://njmsaikat.hashnode.dev/free-self-hosted-postman-alternative-rust` with the Hashnode article address.
- Medium does not read Markdown on paste. Paste the text, then: type ``` for code blocks, select a heading line and use the "T" (title) tool, and make the tables screenshots (use the chart image) or short lists. The simplest way: publish on Hashnode first, then use Medium's **Import a story** with the Hashnode URL, and edit the title, subtitle and the closing links.

========== COPY FROM THE NEXT LINE ==========

Most API clients ship a web browser. Postman and Insomnia are Electron apps, so each one carries its own Chromium and Node.js. When I measured them, an idle Postman used 599 MB across 7 processes. That made me wonder how small an API client could be if it did not carry a browser at all.

The result is [Apiferry](https://github.com/saikatnjm/apiferry), an open-source (MIT) API client written in Rust. The desktop app is one 18 MB program that idles at 79 MB. I am its author, it has one main developer, and this post is the technical side: how it is built, what I measured, and what I tried and threw away. The story and the team-server angle are in the [main article on Hashnode](https://njmsaikat.hashnode.dev/free-self-hosted-postman-alternative-rust).

## The measurements first

One machine: Intel Core i5-7400 (4 cores, 2017), 8 GB RAM, Ubuntu with GNOME, SATA SSD. Each app launched 3 times with a fresh profile, one at a time, fully closed between runs. Median shown.

- **Idle memory:** PSS summed over the whole process tree after 30 s idle. PSS splits shared pages between processes, so shared libraries are not counted twice.
- **Ready:** a window exists and the whole process tree is under 10% of one core, averaged over 1.5 s. Electron apps never go fully silent, so "settled" is the fair bar.
- **Idle CPU:** CPU time of the whole tree over 15 s, window open, untouched.

| | Apiferry 0.2.12 | Postman 11.71.7 | Insomnia 13.5.0 | Yaak 2026.9.1 |
|---|---|---|---|---|
| Idle memory | 79 MB | 599 MB | 755 MB | 438 MB |
| Peak while starting | 97 MB | 995 MB | 1,215 MB | 613 MB |
| Ready | 0.10 s | 9.3 s | 7.7 s | 2.0 s |
| Idle CPU | 0.0% | 13.5% | 2.9% | 0.6% |
| Processes | 1 | 7 | 7 | 4 |
| Installed | 18 MB | 653 MB | 1,654 MB | 229 MB |

Caveats, because they matter:

- Insomnia's "ready" and idle CPU are its better numbers from an earlier run on the same PC. On the newer run its GPU process kept redrawing at about 87% CPU, and I did not want to rig it against them.
- Yaak is a Tauri app and uses the OS web engine, which is not counted in its size.
- Linux only. Windows and macOS are not measured yet.
- Apiferry has fewer features than the others. That is part of the story, not a footnote.

The scripts (`scripts/bench-desktop.py`, `scripts/bench.py`) and raw runs are in the repo.

## Why there is no browser in it

Apiferry's desktop UI is drawn with [egui](https://github.com/emilk/egui), an immediate-mode GUI library. In immediate mode there is no retained tree of widgets and no DOM. Each frame, your code runs and describes what should be on screen, and egui turns that into triangles for the GPU. When nothing changes, nothing needs to be repainted, and the app can sleep. That is where the 0.0% idle CPU comes from. There is no timer, no animation loop, no background JavaScript.

The rest of the app is plain Rust that is shared with the server and the web app through one `core` crate: the data model, `{{variable}}` handling, auth, importers and the HTTP engine. `pm.*` scripts run on QuickJS (through rquickjs), a small JavaScript engine, not on V8.

And the app has a team server inside it. Choosing "This computer" runs the same server code on `127.0.0.1` with a local SQLite database. So working alone and working with a team use the same code path.

Rust helps in a quiet way too. There is no garbage collector, so memory is freed when it is no longer used, and there are no heap-growth surprises. Sending 42 requests from a demo collection added about 1 MB to the native app in my early prototype test, against 11 to 15 MB for the WebView build I replaced.

## From 18 MB down and back: size work with receipts

I keep a file, `docs/native-ui.md`, with every size experiment. Here are the ones worth sharing.

**One copy of the server-call code (kept).** The app talks to its server through a function that was generic over the reply type and the callback. Rust monomorphizes generics, so each of about 300 call sites got its own copy of the whole request code: 1,215 copies, 445 KB. I split it. One non-generic `call_raw` does the request, and only parsing the reply and running the callback stay per call site. The program got 0.49 MB smaller with the same behaviour.

**No response compression in the built-in server (kept).** The server crate has a `compression` feature, on by default, so the team server and the Docker image still send gzip and brotli. The desktop app turns it off. Its built-in server only talks to the app over `127.0.0.1`, where compressing every answer and unpacking it again is wasted work. That removed the encoders and saved 0.95 MB.

**`opt-level = "z"` instead of `"s"` (kept).** 1.24 MB smaller. I checked speed by sending the demo requests three times: 1.07 s with `"s"`, 1.13 s with `"z"`, inside the noise of 0.7 to 1.5 s. A cleaner speed test is still on my list.

**`panic = "abort"` (not done).** It would save about 2 MB, because unwind tables are 2.3 MB of the file. But a panic would then close the whole app, with unsaved work, instead of failing one request. Tokio turns a panicking task into an error, and rquickjs catches panics inside scripts, so unwinding is doing useful work for me. Not worth it.

**System fonts (not done).** I expected to save the size of the built-in fonts, 0.67 MB. But built-in fonts are read straight from the program file and shared, while a loaded font is copied into the app's own memory. DejaVu Sans is 760 KB, and the macOS system font is several MB. It would also change how text looks on each system. Kept the built-in fonts.

**Building without position-independent code (not done).** It removes 0.57 MB of relocations but turns off address randomisation, a security protection. UPX compression was not tried either: it costs memory at run time and upsets antivirus tools.

The build settings, in short: `opt-level = "z"`, fat LTO, one codegen unit, stripped.

## Memory is not a straight line

A note of humility. My own history shows that idle memory moves for reasons that are not always the code:

| Build | Program | Idle (PSS) |
|---|---|---|
| Early build, 2026-12-11 | 18.02 MB | 79 MB |
| With team chat, 2026-12-12 | 16.37 MB | 85 MB |
| 0.2.10 (chat with files and snippets) | 18.36 MB | 58 MB |
| 0.2.11 | 17.90 MB | 80 MB |
| 0.2.12 | 18.18 MB | 79 MB |
| 0.2.13 | 18.26 MB | 77 MB |

The 0.2.10 figure of 58 MB was a median of 3 on one day, and I measured 0.2.10 again at 80 MB in the same hour as 0.2.11. The 0.2.11 release also measured 79 MB in the same hour as 0.2.12, and 0.2.13 measured 77 MB next to a 0.2.12 control that measured 77 MB too. PSS depends on what else the PC is doing. So I treat "about 79 MB" as the honest number and I do not claim 58. If you benchmark it, run it a few times, on a quiet machine.

## The web app and the server

The server is also one Rust binary: 12 ms to start, 9.2 MB idle, 36 MB with a 5,000-request workspace, and 13 MB on disk including the web app. The web UI is Rust compiled to WebAssembly (Leptos) and is 599 KB with Brotli in 0.2.13, as the server sends it. CI fails any pull request that takes it over 600 KB, so every new feature has to pay for itself. That rule has already forced a few small refactors, like boxing event handlers to one shared type so the UI library's event code is built once per event kind instead of once per handler.

A save reaches a teammate's screen in 2.3 ms (median) over WebSocket.

## What I would warn you about

- egui is excellent for speed and size, but it is not a native-looking toolkit. Text editing, accessibility and right-to-left text need more care than in a browser.
- This is one developer's project. It is young. Windows and macOS builds are not code-signed yet.

## Try it, break it

- Repo: https://github.com/saikatnjm/apiferry
- Benchmarks: https://saikatnjm.github.io/apiferry/benchmarks.html
- Size experiments: `docs/native-ui.md` in the repo

If you find a flaw in my method, or a number that does not repeat on your machine, please open an issue. That helps more than a star, though a star is welcome too.
