# Native desktop app (egui): measurements

`crates/native` draws the desktop UI with [egui](https://github.com/emilk/egui) instead of a WebView. It reuses
`apiferry-core` for everything that isn't drawing: importers, variables, auth, the HTTP engine and the no-code
captures (a sign-in's token is saved automatically). The first table below was measured on the early prototype
(before team sync, scripts and the built-in server); the size work after it on the full app.

## Results (2026-12-11, Intel Core i5-7400, Ubuntu, X11)

Same script for both apps (`scripts/bench-desktop.py`, median of 3 launches, both pinned to the same 2 cores):

| | WebView app (Tauri + WebKitGTK, v0.1.0 release) | Native prototype (egui) | Difference |
|---|---|---|---|
| Time to ready | 0.92 s | **0.10 s** | 9× faster |
| Memory at idle (PSS) | 220 MB | **73 MB** | 3× less |
| Peak memory (RSS) | 377 MB | **83 MB** | 4.5× less |
| Processes | 3 | **1** | |
| CPU while idle | 0.1% | **0.0%** | |
| Memory after sending 42 requests | +11 to +15 MB | **+1 MB** | |
| Program size | 7.4 MB | 8.9 MB (4.2 MB gzipped) | |

The usage row comes from the same demo collection (14 requests, 3 rounds) against `scripts/demo-api.py`. The
WebView number was measured with the same web engine (WebKitGTK) through a test window, because the real WebView
app can't be driven by a script.

What the prototype doesn't have yet, and will add memory: the built-in "This computer" server (8 to 17 MB
measured), more screens and editors, and a script engine for `pm.*` scripts. Windows and macOS are not measured.

## Size and memory

Measured 2026-12-11 on the full app (commit f4398f1: team sync, `pm.*` scripts, the built-in "This computer"
server, WebSocket / GraphQL / gRPC / MQTT / SSE), Linux x86_64, release build. Size is the file in bytes.
Idle memory is PSS from `/proc/<pid>/smaps_rollup` 10 s after start, with the demo collection open in a
"This computer" workspace; start-up is launch to window on screen. Each build was made from the same source,
changing one thing at a time. Memory and start-up: median of 3 launches on 2 cores (2026-12-12).

| Build | Program size | Idle memory (PSS) | Start-up |
|---|---|---|---|
| Before: `opt-level = "s"`, fat LTO, 1 codegen unit, stripped | 18.02 MB | 79 MB (median of 3) | 0.10 s |
| Built-in server without response compression | 17.07 MB (-0.95 MB) | not measured separately | not measured separately |
| ...and `opt-level = "z"` | **15.82 MB** (-2.20 MB in total) | not measured separately | not measured separately |
| Same settings, later source with more features (2026-12-11 evening) | **16.12 MB** | **82 MB** (median of 3) | **0.10 s** |
| With team chat and per-field privacy (2026-12-12) | **16.37 MB** | **85 MB** (median of 3, see [bench/](../bench/README.md)) | **0.10 s** |
| 0.2.10: WhatsApp-style chat, files, snippets, emoji font (2026-12-13) | **18.36 MB** | **58 MB** (median of 3) | **0.10 s** |
| 0.2.11: one shared copy of the server-call code, plus reset screens, notifications (2026-12-13) | **17.90 MB** (-0.49 MB) | **80 MB** (median of 3; the 0.2.10 release measured the same 80 MB in the same hour, see [bench/](../bench/README.md)) | **0.24 s** |
| 0.2.12: chat search and pins, office network switching, Vault, Trash, find and replace, JSON body check (2026-12-14) | **18.18 MB** (+0.28 MB) | **79 MB** (median of 3, the release download; the 0.2.11 release measured the same 79 MB in the same hour, see [bench/](../bench/README.md)) | **0.10 s** |
| 0.2.13: AI tools you can see and connect in three clicks, Copy buttons that say Copied, steady dialogs (2026-12-15) | **18.27 MB** (+0.09 MB) | not measured yet | not measured yet |
| 0.2.14: links in the app open your browser again, Star on GitHub (2026-12-17) | **18.27 MB** (+0.01 MB) | not measured yet | not measured yet |
| 0.2.15: long response bodies fill their pane, import from Django docs links, MCP scripts and delete collection (2026-12-20) | **18.29 MB** (+0.02 MB) | not measured yet | not measured yet |

Kept:

- **One copy of the server-call code.** `Net::call` was generic over the reply type and the callback, so each
  of its ~300 call sites carried its own copy of the whole request (1,215 copies, 445 KB). The request now
  lives in one non-generic `call_raw`; only parsing the reply and running the callback stay per call site
  (0.49 MB smaller, same behaviour). For comparison, v0.2.6 built the same way is 18.07 MB:
  everything since (chat, files, snippets, reset screens, notifications) now fits in less.
- **No response compression in the built-in server.** The server crate has a new `compression` feature (on by
  default, so the team server and Docker image still send gzip / brotli). The desktop app turns it off: its
  server only talks to the app over 127.0.0.1, where compressing every answer and unpacking it again is
  wasted work. This drops the brotli and gzip encoders (0.95 MB).
- **`opt-level = "z"`** instead of `"s"`: 1.24 MB smaller. CPU use for sending every demo request 3 times
  (42 sends, median of 3) was 1.07 s with `"s"` and 1.13 s with `"z"`, inside the run-to-run noise
  (0.7 to 1.5 s); a cleaner speed check is still to do.

Looked at and not done:

- **`panic = "abort"`** would save roughly 2 MB (the unwind tables are 2.3 MB of the file), but a panic would
  then close the whole app, with unsaved work, instead of failing one request: tokio turns a panicking task
  (a server handler, a send) into an error, rquickjs catches panics inside scripts, and the server's own
  release profile keeps unwinding for the same reason. Not worth it.
- **System fonts instead of egui's built-in ones.** egui 0.38 no longer bundles its emoji fonts, so the
  built-in fonts are only 0.67 MB (Ubuntu Light 362 KB, Hack 309 KB, a 4 KB icon font). Loading a system
  font would save at most that much on disk but cost more memory: built-in fonts are read straight from the
  program file and shared, while a loaded font is copied into the app's own memory (DejaVu Sans is 760 KB,
  Segoe UI about 1 MB, the macOS system font several MB). Text would also look and measure differently on
  each system. Kept the built-in fonts.
- **Fewer dependency features.** With fat LTO, code nobody calls is dropped anyway, so unused tokio / hyper /
  axum features cost nothing on disk; the reqwest features (gzip, brotli, deflate, charset, multipart, HTTP/2)
  are all features users see. `cargo tree -d` shows small duplicates only (base64 0.22 / 0.23, miniz_oxide
  0.8 / 0.9, webpki-roots 0.26 which just re-exports 1.x, getrandom, rustix), all pulled in by dependencies.
- **Building without position-independent code** would remove 0.57 MB of relocations but turns off address
  randomisation, a security protection. Not done. Compressing the program (UPX) was not tried: it uses more
  memory at run time and upsets antivirus tools.
- What is left, biggest first: the app itself (1.2 MB of code), the server (1.0 MB), Rust's standard and
  formatting code (1 MB), egui and its text stack (vello, harfrust, skrifa: 1.7 MB), QuickJS and SQLite
  (0.75 MB of C), TLS (rustls + ring, 0.45 MB), winit / Wayland / X11 (0.55 MB). Everything is used.

The program needs no window libraries at build time and links only libc on Linux: X11 / Wayland, OpenGL and
xkbcommon are loaded when it starts.

## Try it

```bash
cd crates/native && cargo build --release
./target/release/apiferry-native my-collection.json my-environment.json
```

`APIFERRY_BENCH_ROUNDS=3 APIFERRY_BENCH_OUT=/tmp/out.txt` makes it send every request 3 times by itself (for
measuring memory while in use).

## Copy and paste

Ctrl+C / Ctrl+X / Ctrl+V work in every text box. On Linux, **Shift+Insert** pastes too, as in GTK apps
and terminals: clipboard managers press it to paste (SuperV does by default), and egui on its own
treats it as paste only on Windows (`src/paste.rs`).

## Before tagging a release: look at it

Headless tests (`src/ui/headless.rs`) measure: every dialog keeps its size and fits the screen,
every text box takes typing and paste, Esc closes dialogs, menus fit their items, needed build
features stay on. They can't tell whether something *looks* wrong (an icon on top of a word, a
blank title-bar button). So before each tag, open every screen in the real window and look:

```sh
cd crates/native
cargo build --features shots
# a copy of your data, so nothing real changes
H=$(mktemp -d); mkdir -p $H/.config $H/.local/share
cp -r ~/.config/apiferry-native $H/.config/; cp -r ~/.local/share/apiferry-native $H/.local/share/
HOME=$H APIFERRY_SHOTS=/tmp/shots \
  APIFERRY_SHOTS_CLICKS="collection-menu:170,139,r;method:488,157" \
  target/debug/apiferry-native
```

The window opens each screen and dialog, saves `/tmp/shots/*.ppm` and closes by itself (about a
minute). `APIFERRY_SHOTS_CLICKS` adds `name:x,y` clicks (`,r` for a right click) to picture menus.
Also check the title bar's minimise, maximise and close buttons on GNOME by eye: they are drawn
outside the app's own picture.
