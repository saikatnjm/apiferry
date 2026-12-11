# Native UI prototype (egui): measurements

`crates/native` draws the desktop UI with [egui](https://github.com/emilk/egui) instead of a WebView. It reuses
`apiferry-core` for everything that isn't drawing: importers, variables, auth, the HTTP engine and the no-code
captures (a sign-in's token is saved automatically). It is a prototype: no team sync, saving or scripts yet.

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

## Try it

```bash
cd crates/native && cargo build --release
./target/release/apiferry-native ../../examples/demo-collection.json ../../examples/demo-environment.json
```

`APIFERRY_BENCH_ROUNDS=3 APIFERRY_BENCH_OUT=/tmp/out.txt` makes it send every request 3 times by itself (for
measuring memory while in use).
