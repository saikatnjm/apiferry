/* Every number on this site comes from this file.
   Reproduce: scripts/bench-desktop.py (desktop apps) and scripts/bench.py (server). */
window.RESULTS = {
  date: "2026-12-07",
  machine: "Intel Core i5-7400 (4 cores, 2017), 8 GB RAM, Ubuntu with GNOME (apps on X11 via XWayland), SATA SSD",
  runs: 3,
  apps: [
    // window: launch → first window (s). ready: window shown and the whole process tree settled (s).
    // idle: memory (PSS) after 30 s idle (MB). peak: largest summed RSS while starting (MB).
    // Memory and peak: pass 1 (30 s idle). Window, ready and CPU: pass 2 on a quiet machine (15 s idle).
    // Raw per-run data: bench/results.jsonl (pass 2), bench/*.txt (both passes).
    // cpu: CPU while idle (% of one core). disk: installed size (MB). download: package size (MB).
    { name: "Apiferry", version: "0.1.0", us: true, window: 0.45, ready: 1.57, idle: 261, peak: 455, procs: 4, cpu: 0.2, disk: 13, download: 13 },
    { name: "Postman", version: "11.71.7", window: 0.59, ready: 7.55, idle: 517, peak: 879, procs: 6, cpu: 2.5, disk: 653, download: 174 },
    { name: "Insomnia", version: "13.5.0", window: 1.36, ready: 7.71, idle: 633, peak: 1159, procs: 7, cpu: 2.9, disk: 1655, download: 646 },
  ],
  // Where Apiferry's desktop memory goes (measured, MB PSS). The Python test window is temporary:
  // the real Tauri app replaces it with a small Rust shell.
  breakdown: [
    ["System web engine (WebKitGTK, shared with Tauri)", 143],
    ["Web engine network process", 21],
    ["Python test window (stand-in for the Tauri shell)", 98],
    ["Apiferry server (Rust)", 8],
  ],
  server: [
    ["12", "ms", "server startup"],
    ["9.2", "MB", "server memory at idle"],
    ["36", "MB", "with a 5,000-request workspace"],
    ["2.3", "ms", "save → teammate's screen (p50)"],
    ["158", "ms", "import 5,000 requests"],
    ["13", "MB", "the whole server + web app, one file"],
  ],
  wasmKB: 593, // web app (WebAssembly), Brotli, as the server sends it
};
