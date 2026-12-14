/* Every number on this site comes from this file.
   Reproduce: scripts/bench-desktop.py (desktop apps) and scripts/bench.py (server). */
window.RESULTS = {
  date: "2026-12-12 (Apiferry 0.2.12: 2026-12-14)",
  machine: "Intel Core i5-7400 (4 cores, 2017), 8 GB RAM, Ubuntu with GNOME (apps on X11 via XWayland), SATA SSD",
  runs: 3,
  apps: [
    // One quiet pass on 2026-12-12: each app launched 3 times with a fresh profile, one at a time,
    // fully closed between runs; the median is shown. Raw runs: bench/results-2026-12-12.jsonl, bench/2026-12-12.txt.
    // window: launch → first window (s). ready: window shown and the whole process tree settled (s).
    // idle: memory (PSS) after 30 s idle (MB). peak: largest summed RSS while starting (MB).
    // cpu: CPU while idle (% of one core). disk: installed size (MB). download: package size (MB).
    // Insomnia: on 2026-12-12 its GPU process kept redrawing on this PC (about 87% CPU, never settled),
    // so ready and cpu are its lower figures from 2026-12-07 on the same PC (bench/archive-2026-12-07-webview/insomnia-2.txt), to be fair to it.
    // Apiferry 0.2.12 measured on 2026-12-14, same PC, script and settings: the release .tar.gz,
    // bench/2026-12-14-apiferry-0.2.12.txt. The 0.2.11 release measured the same 79 MB in the same hour
    // (idle PSS moves with what else runs on the PC). In the 2026-12-12 pass with the other apps, 0.2.1 was 85 MB.
    { name: "Apiferry", version: "0.2.12", us: true, window: 0.10, ready: 0.10, idle: 79, peak: 97, procs: 1, cpu: 0.0, disk: 18, download: 8.6 },
    { name: "Postman", version: "11.71.7", window: 0.68, ready: 9.29, idle: 599, peak: 995, procs: 7, cpu: 13.5, disk: 653, download: 174 },
    { name: "Insomnia", version: "13.5.0", window: 2.16, ready: 7.71, idle: 755, peak: 1215, procs: 7, cpu: 2.9, disk: 1654, download: 463 },
    { name: "Yaak", version: "2026.9.1", window: 0.10, ready: 1.99, idle: 438, peak: 613, procs: 4, cpu: 0.6, disk: 229, download: 80 },
  ],
  server: [
    ["12", "ms", "server startup"],
    ["9.2", "MB", "server memory at idle"],
    ["36", "MB", "with a 5,000-request workspace"],
    ["2.3", "ms", "save → teammate's screen (p50)"],
    ["158", "ms", "import 5,000 requests"],
    ["13", "MB", "the whole server + web app, one file"],
  ],
  wasmKB: 585, // web app (WebAssembly), Brotli, as the server sends it
};
