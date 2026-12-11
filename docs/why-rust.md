# Why Apiferry is light: Rust end to end

Postman and Insomnia are Electron apps: each one ships its own copy of Chromium plus Node.js,
and the UI is a large JavaScript bundle. That is several hundred MB on disk and hundreds of MB
of RAM before you open a single request.

Apiferry makes different choices:

| | Apiferry | Electron clients |
|---|---|---|
| Desktop app | Native Rust (egui): no WebView, no browser engine, one process | Bundles its own Chromium and Node.js |
| Web UI | Rust compiled to WebAssembly (Leptos), under 0.6 MB compressed | Hundreds of MB of JavaScript |
| Backend | One native Rust binary, about 13 MB | Node.js runtime |
| Memory | No garbage collector; data freed exactly when unused | GC heaps in several processes |
| Storage | Embedded SQLite | Varies, often cloud-first |
| Sync | WebSocket push of only what changed | Cloud round trips |

What this means day to day: it opens instantly, stays small when idle, handles thousands of
requests in one collection, and the server runs happily on a Raspberry Pi or the smallest VPS.

Measured numbers, with the exact versions, machine and script, are on the [benchmarks page](../site/index.html).
