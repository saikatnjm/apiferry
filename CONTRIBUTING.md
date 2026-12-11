# Contributing to Apiferry

Thanks for helping. Apiferry is an MIT-licensed API client written in Rust: a server (`crates/server`),
a web UI compiled to WebAssembly (`crates/web`), a native desktop app (`crates/native`, egui) and a
shared core (`crates/core`: data model, importers, variables, the HTTP engine).

## Before you start

- For a bug, open an issue with steps to reproduce (the template asks for what we need).
- For a feature, open an issue first so we can agree on the shape before you write code.
- Small fixes (typos, docs, an obvious bug) can go straight to a pull request.

## Build and test

```bash
cargo build --release -p apiferry-server     # the server (also serves the web UI)
scripts/build-web.sh                         # the web UI (needs wasm32-unknown-unknown + wasm-bindgen-cli)
cargo test                                   # core + server unit tests
python3 scripts/e2e.py                       # end-to-end tests against a throwaway server
```

The native desktop app (`crates/native`) is its own Cargo workspace, so run its commands from that folder:

```bash
cd crates/native
cargo run --release                          # build and start the app
cargo test                                   # its unit tests
cargo fmt --check && cargo clippy --all-targets -- -D warnings
```

It needs Rust (stable) and a C compiler (it builds SQLite and QuickJS). On Linux it needs no extra `-dev`
packages to build: the window libraries (X11 or Wayland, OpenGL, xkbcommon) are loaded when it starts, and
every desktop Linux has them. A release build takes a while (whole-program optimisation); use
`cargo build` for day-to-day work. The release must stay under 15 MB (CI checks it); see
`docs/native-ui.md` for how size and memory are measured.

## Code style

- `cargo fmt` and `cargo clippy --all-targets -- -D warnings` must pass for the crate you touch
  (`crates/native` is formatted with `rustfmt`; the older crates keep their existing style).
- Every file starts with a `//!` comment saying what it is for; public items get `///` docs.
- No `unwrap`/`expect` on paths a user can reach. Show errors in plain words.
- Keep it light. Apiferry's whole point is low memory, CPU and disk use:
  - no new dependency (or crate feature) without a reason in the PR;
  - nothing may run while the app is idle (no timers, polling or repaint loops);
  - the web bundle must stay under the CI size budget.
- UI text: everyday words, no jargon, no emoji (use the icon set).
- Add tests with the change: unit tests next to the code, an e2e case for server behaviour.

## Docs

- The docs live in `docs/`, listed in [docs/README.md](docs/README.md). Add a new page to that list.
- Write for someone in a hurry: plain everyday words, short sentences, the command or click first and the
  explanation after. No emoji.
- Describe what the app really does. If you change a menu name, a shortcut or a default, change the docs in
  the same pull request.
- Say "works like Postman" or "a Postman alternative". Never use another product's name as Apiferry's name.

## Releases

Pushing a `v*` tag runs `.github/workflows/release.yml`. It builds the server for Linux, Windows and macOS,
the desktop app (`.deb`, `.tar.gz`, `.exe`, `.dmg` and `.app.tar.gz`), one `SHA256SUMS` for every file, and the
Docker image `ghcr.io/saikatnjm/apiferry`, into a draft release that you publish by hand. The file names stay
the same from release to release: the one-line installers (`scripts/install.*` for the desktop app,
`site/install.*` for the server) download them by name, so keep them in step.

## Pull requests

- One topic per PR, with a description of what changed and why, and how you tested it.
- Note any change to memory use, startup time or binary/bundle size.
- By contributing you agree your work is released under the MIT license.

## Trademarks

Apiferry is independent. Don't add other products' logos, names-as-branding or brand colours to the UI.
Comparisons in docs are fine when they are factual and measured.
