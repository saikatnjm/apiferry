# Desktop benchmark, 2026-12-12 (Apiferry re-measured 2026-12-13)

Four API clients, measured on one PC with one script, on the same day.
The website reads these numbers from `site/assets/data.js`.

**Machine:** Intel Core i5-7400 (4 cores, 2017), 8 GB RAM, SATA SSD, Ubuntu with GNOME (apps on X11 via XWayland).

**Method:** `scripts/bench-desktop.py`. Each app was launched 3 times, one at a time. Every launch started with a fresh profile, and the app was closed fully between runs. The table shows the median of the 3 runs.
- **Window:** time from launch to the first window.
- **Ready:** time until the window is shown and the whole process tree has settled.
- **Idle memory:** PSS after 30 s idle.
- **Peak:** the largest summed RSS while the app starts.
- **Idle CPU:** percent of one core.

| App | Version | Window | Ready | Idle memory | Peak | Processes | Idle CPU | Installed | Download |
|---|---|---|---|---|---|---|---|---|---|
| **Apiferry** (native Rust, egui) | 0.2.11 | 0.24 s | 0.24 s | **80 MB** | 97 MB | 1 | 0.0 % | 18 MB | 8.4 MB |
| Yaak (Tauri) | 2026.9.1 | 0.10 s | 1.99 s | 438 MB | 613 MB | 4 | 0.6 % | 229 MB | 80 MB |
| Postman (Electron, snap) | 11.71.7 | 0.68 s | 9.29 s | 599 MB | 995 MB | 7 | 13.5 % | 653 MB | 174 MB |
| Insomnia (Electron, .deb) | 13.5.0 | 2.16 s | 7.71 s\* | 755 MB | 1,215 MB | 7 | 2.9 %\* | 1,654 MB | 463 MB |

\* **Insomnia:** in the 2026-12-12 runs its GPU process kept redrawing (vsync errors, about 87 % CPU), so it never settled. To be fair to it, the table uses Insomnia's lower ready and CPU figures from the 2026-12-07 run on the same PC (`archive-2026-12-07-webview/insomnia-2.txt`).

**Apiferry 0.2.11** was measured on 2026-12-13: same PC, script and settings (X11 via XWayland, 30 s idle, an empty profile), the installed release run from the SSD. Idle memory is 80 MB. In the same hour, the 0.2.10 release also measured 80 MB, so this release adds nothing. Idle memory is PSS, which shares out libraries such as the graphics driver among every program using them, so it moves with what else is running on the PC. An earlier 0.2.10 reading of 58 MB was taken on a quieter PC. In the 2026-12-12 pass that measured all four apps, Apiferry 0.2.1 measured 85 MB idle, 91 MB peak and 16 MB installed (`2026-12-12.txt`); today's 80 MB is the figure that compares with that pass.

**Apiferry 0.2.12** was measured on 2026-12-14 the same way, from the release download (`Apiferry-linux-x86_64.tar.gz`, `SHA256SUMS` checked): 79 MB idle, 97 MB peak, window in 0.10 s, no CPU while idle. The 0.2.11 release, measured right after it in the same hour as a control, also used 79 MB, so chat search and pins, office network switching, Vault, Trash and find and replace add no idle memory.

**Apiferry download:** the release `Apiferry-linux-x86_64.tar.gz` (8.6 MB; the `.deb` is 7.2 MB).

## Files

- `2026-12-12.txt`, `results-2026-12-12.jsonl`: every run of this pass.
- `2026-12-14-apiferry-0.2.12.txt`, `results-2026-12-14-apiferry-0.2.12.jsonl`: Apiferry 0.2.12, with the 0.2.11 release measured the same hour as a control.
- `2026-12-13-apiferry-0.2.11.txt`, `results-2026-12-13-apiferry-0.2.11.jsonl`: Apiferry 0.2.11, with the 0.2.10 release measured the same hour as a control.
- `2026-12-13-apiferry.txt`, `results-2026-12-13-apiferry.jsonl`: an earlier 0.2.10 run on a quieter PC (58 MB idle).
- `archive-2026-12-07-webview/`: the 2026-12-07 pass (`apiferry*.txt`, `insomnia*.txt`, `postman*.txt`, `results.jsonl`). Apiferry was then the older WebView build (about 261 MB idle), so those files are kept for history only. The current native app is measured in the dated files above.

## Reproduce

```sh
RUNS=3 IDLE_S=30 python3 scripts/bench-desktop.py "Apiferry" ~/.local/bin/apiferry
RUNS=3 IDLE_S=30 python3 scripts/bench-desktop.py "Postman" snap run postman
```

Run every app on the same machine, with nothing else busy.

The site's numbers are also written into its HTML, so they show without JavaScript. After updating `site/assets/data.js`, run `scripts/prerender-site.py`.
