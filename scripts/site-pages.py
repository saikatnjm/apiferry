#!/usr/bin/env python3
"""Generate the static site pages (site/*.html) from one shared header/footer.
Numbers are NOT written here: pages read them from site/assets/data.js at load time.
  python3 scripts/site-pages.py
"""
import os

REPO = "https://github.com/saikatnjm/apiferry"
SITE_URL = "https://saikatnjm.github.io/apiferry/"
SITE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "site")
LOGO = '''<svg width="26" height="26" viewBox="0 0 32 32" aria-hidden="true"><defs><linearGradient id="lg" x1="0" x2="1"><stop offset="0" stop-color="#22d3ee"/><stop offset="1" stop-color="#a78bfa"/></linearGradient></defs><rect x="12" y="7" width="9" height="6" rx="1.5" fill="url(#lg)" opacity=".75"/><path d="M3 14 H29 L25.5 22 H6.5 Z" fill="url(#lg)"/><path d="M3 26 q3.25 -2.5 6.5 0 t6.5 0 t6.5 0 t6.5 0" fill="none" stroke="url(#lg)" stroke-width="2" stroke-linecap="round"/></svg>'''
ICON = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Crect x='12' y='7' width='9' height='6' rx='1.5' fill='%2322d3ee' opacity='.75'/%3E%3Cpath d='M3 14 H29 L25.5 22 H6.5 Z' fill='%2322d3ee'/%3E%3Cpath d='M3 26 q3.25 -2.5 6.5 0 t6.5 0 t6.5 0 t6.5 0' fill='none' stroke='%2322d3ee' stroke-width='2' stroke-linecap='round'/%3E%3C/svg%3E"


def page(file, title, desc, body, script=""):
    # Google Search Console ownership check (main page only)
    verify = '<meta name="google-site-verification" content="RF5trxrdZtkytEnmTEsT2Wl1QqtxB0JtmKpjnZm3wFc">\n' if file == "index.html" else ""
    canonical = f'<link rel="canonical" href="{SITE_URL}{"" if file == "index.html" else file}">'
    html = f'''<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<meta name="description" content="{desc}">
{verify}{canonical}
<link rel="icon" href="{ICON}">
<link rel="stylesheet" href="assets/site.css">
</head>
<body>
<div class="sky" aria-hidden="true"></div>
<nav class="top">
  <div class="wrap">
    <a href="index.html" style="display:flex;gap:10px;align-items:center;color:var(--text)">{LOGO}<b>Apiferry</b></a>
    <div class="links"><a href="benchmarks.html">Benchmarks</a><a href="vs-postman.html">vs Postman</a><a href="vs-insomnia.html">vs Insomnia</a><a href="why-rust.html">Why Rust</a><a href="{REPO}" target="_blank" rel="noopener">GitHub ↗</a><a class="gh" href="index.html#get">Get it — free</a></div>
  </div>
</nav>
{body}
<div class="wrap">
  <footer>
    <span><a href="{REPO}">GitHub</a> · <a href="{REPO}/blob/main/docs/mcp.md">Connect Claude (MCP)</a> · <a href="{REPO}/blob/main/LICENSE">MIT license</a></span>
    <span>🦀 Apiferry is an independent, MIT-licensed project built in Rust. Not affiliated with Postman, Inc. or Kong Inc. (Insomnia); their names are trademarks of their owners and are used only to say what was measured.</span>
    <a class="coffee" href="https://buymeacoffee.com/njmsaikat" target="_blank" rel="noopener">☕ Buy me a coffee</a>
  </footer>
</div>
<script src="assets/data.js"></script>
<script src="assets/site.js"></script>
{f"<script>{script}</script>" if script else ""}
</body>
</html>
'''
    with open(os.path.join(SITE, file), "w") as f:
        f.write(html)


MORE = '''
  <section>
    <div class="eyebrow rv">Go deeper</div>
    <h2 class="rv">Compare it <span class="grad">yourself.</span></h2>
    <div class="morelinks">
      <a class="rv" href="benchmarks.html"><b>📊 Full benchmarks</b><span>Every number, the machine, the method and the script to rerun it.</span></a>
      <a class="rv" href="vs-postman.html"><b>Apiferry vs Postman</b><span>What's the same, what's lighter, and when Postman is still the better pick.</span></a>
      <a class="rv" href="vs-insomnia.html"><b>Apiferry vs Insomnia</b><span>Two open-source clients, very different weights.</span></a>
      <a class="rv" href="why-rust.html"><b>🦀 Why Rust</b><span>No bundled browser, no garbage collector, one 13 MB file.</span></a>
    </div>
  </section>'''

GET = '''
  <section id="get">
    <div class="eyebrow rv">Free. Really.</div>
    <h2 class="rv">Try it in <span class="grad">one command.</span></h2>
    <div class="setup">
      <div class="term rv"><div class="bar3"><i></i><i></i><i></i><span>~/apiferry</span></div><pre data-term="setup"></pre></div>
      <div class="rv">
        <ul>
          <li><b>Alone?</b> Run it on your own PC. Nothing leaves your machine.</li>
          <li><b>Team?</b> Run it on any box, even a Raspberry Pi, and invite people with a link.</li>
          <li><b>On the internet?</b> Free HTTPS with Cloudflare Tunnel, Caddy or Tailscale.</li>
          <li><b>AI?</b> Create a token and connect Claude over MCP.</li>
        </ul>
        <div class="cta" style="justify-content:flex-start"><a class="btn primary" href="https://github.com/saikatnjm/apiferry">Star it on GitHub</a><a class="btn" href="https://github.com/saikatnjm/apiferry/blob/main/docs/self-hosting.md">Self-hosting guide</a><a class="btn" href="https://github.com/saikatnjm/apiferry/blob/main/docs/single-user.md">Use it alone</a></div>
      </div>
    </div>
  </section>'''

SETUP_TERM = '''window.TERMS = Object.assign(window.TERMS || {}, { setup: [
  ["p", "❯ ./apiferry-server"], ["dim", ""],
  ["", "  Apiferry server 0.1.0"],
  ["", "  local:  http://localhost:8080"],
  ["", "  team:   http://192.168.1.20:8080   <- share this"],
  ["ok", "  ✓ ready in 12 ms · 9 MB of RAM · one 13 MB file"], ["dim", ""],
  ["p", "❯ cloudflared tunnel --url http://localhost:8080"],
  ["ok", "  ✓ https://your-team.trycloudflare.com  (free HTTPS)"],
]});'''

# ------------------------------------------------------------------ index
page("index.html", "Apiferry — open-source Postman alternative, written in Rust",
     "Apiferry is a free, open-source, self-hosted Postman alternative with a Postman-style interface, written in Rust. 50x smaller and 13x less idle CPU than Postman, measured on the same PC.",
     '''
<header class="wrap hero2">
  <div>
    <span class="crab rv">🦀 Open-source Postman alternative · written in Rust · free</span>
    <h1 class="rv">The API client you already know.<br><span class="grad">Rewritten in Rust.</span></h1>
    <p class="lead rv">A Postman-style interface you already know how to use: collections, folders, environments, <code>{{variables}}</code> and the same shortcuts. Your Postman habits work on day one. It just weighs <b data-x="disk">—</b> less on disk and starts before you finish blinking.</p>
    <div class="cta rv"><a class="btn primary" href="#get">Get it free</a><a class="btn" href="benchmarks.html">See every number →</a></div>
  </div>
  <div class="term big rv"><div class="bar3"><i></i><i></i><i></i><span>same PC · real measurements</span></div><pre data-term="hero"></pre></div>
</header>

<main class="wrap">
  <div class="multis">
    <div class="multi rv"><div class="x" data-x="disk">—</div><div class="k">smaller install<br><b data-v="disk::0"></b> MB vs <b data-v="disk:Postman:0"></b> MB (Postman)</div></div>
    <div class="multi rv"><div class="x" data-x="idle">—</div><div class="k">less memory at idle<br><b data-v="idle::0"></b> MB vs <b data-v="idle:Postman:0"></b> MB (Postman)</div></div>
    <div class="multi rv"><div class="x" data-x="cpu">—</div><div class="k">less CPU while idle<br>easier on fans and laptop batteries</div></div>
    <div class="multi rv"><div class="x" data-x="ready">—</div><div class="k">faster to a usable window<br><b data-v="ready::1"></b> s vs <b data-v="ready:Postman:1"></b> s (Postman)</div></div>
  </div>

  <section id="race">
    <div class="eyebrow rv">Live replay · real timings</div>
    <h2 class="rv">Cold start, same PC, <span class="grad">side by side.</span></h2>
    <p class="sub rv">Launch until the app is up and has settled, replayed at real speed. Median of three launches each.</p>
    <div class="card rv">
      <div class="race-head"><button class="replay" id="replay">↻ Replay</button><span class="small">time until the app is ready to use</span><span class="clock" id="clock">0.00 s</span></div>
      <div id="lanes"></div>
    </div>
  </section>

  <section>
    <div class="eyebrow rv">"Postman already does all this. Why switch?"</div>
    <h2 class="rv">Same habits. <span class="grad">None of the weight.</span></h2>
    <div class="reasons">
      <div class="reason rv"><div class="big grad" data-x="idle">—</div><h3>Leave it open all day</h3><p>Less memory, near-zero CPU at idle. No fans spinning because an API client is open in the background.</p></div>
      <div class="reason rv"><div class="big grad">∞</div><h3>Your whole team, free</h3><p>Unlimited members on your own server. Invite with a link. No seats, no plans, no vendor cloud.</p></div>
      <div class="reason rv"><div class="big grad">0</div><h3>Lines of script for the usual stuff</h3><p>Click a token in the response and it becomes a variable. Import any API docs link. Your old <code>pm.environment.set</code> lines still work.</p></div>
      <div class="reason rv"><div class="big grad">0</div><h3>Things to relearn</h3><p>A Postman-style layout with the same names and shortcuts. Export from Postman, drop the file in, carry on.</p></div>
      <div class="reason rv"><div class="big grad"><span data-v="disk::0">13</span> MB</div><h3>Runs on any PC</h3><p>Old office laptops included. The team server is happy on a Raspberry Pi or the smallest VPS. Teammates can even use it from a browser tab, with nothing to install.</p></div>
      <div class="reason rv"><div class="big grad">100%</div><h3>Your data stays in your network</h3><p>Collections, tokens and API keys live on your own server. No vendor account, and it works on an office LAN with no internet at all.</p></div>
      <div class="reason rv"><div class="big grad">0</div><h3>Tracking</h3><p>No analytics, no telemetry, no ads. It only talks to your own server and the APIs you call. Check the source: it's all open.</p></div>
      <div class="reason rv"><div class="big grad">MIT</div><h3>No lock-in</h3><p>Open source and free forever. Your collections export to Postman's format any time, so you can always leave.</p></div>
    </div>
  </section>

  <section>
    <div class="eyebrow rv">Memory · disk · CPU · time</div>
    <h2 class="rv">The difference, <span class="grad">at a glance.</span></h2>
    <div class="charts" data-metrics="disk,idle,cpu,ready"></div>
    <p class="small rv" data-machine></p>
  </section>

  <section>
    <div class="eyebrow rv">Why it's this light</div>
    <h2 class="rv">No bundled browser. <span class="grad">No garbage collector.</span></h2>
    <div class="stacks">
      <div class="card stack rv"><h3>Postman &amp; Insomnia (Electron)</h3>
        <div class="layer">Private copy of Chromium <span>in every install</span></div>
        <div class="layer">Node.js runtime <span>GC heap per process</span></div>
        <div class="layer">Large JavaScript UI <span>parsed on every start</span></div>
      </div>
      <div class="card stack us rv"><h3 class="grad">Apiferry (Rust)</h3>
        <div class="layer">System web engine (Tauri) <span>already on your OS</span></div>
        <div class="layer">Native Rust, no GC <span>memory freed instantly</span></div>
        <div class="layer">UI compiled to WebAssembly <span>0.5 MB gzipped</span></div>
      </div>
    </div>
    <p class="rv" style="margin-top:18px"><a href="why-rust.html">Why Rust makes the difference →</a></p>
  </section>

  <section id="features">
    <div class="eyebrow rv">Everything you use daily</div>
    <h2 class="rv">Your habits, <span class="grad">minus the busywork.</span></h2>
    <div class="features">
      <div class="feature rv"><div class="ic">🖱️</div><h3>Click a value → it's a variable</h3><p>Click the token in a login response and it lands in your environment, refreshed on every send.</p></div>
      <div class="feature rv"><div class="ic">🔗</div><h3>Import from any link</h3><p>Swagger UI, Redoc or a raw spec. OpenAPI, Postman, Insomnia, Hoppscotch, HAR, cURL. You get folders, auth and a quick security check.</p></div>
      <div class="feature rv"><div class="ic">📂</div><h3>Collections &amp; folders</h3><p>Drag and drop anywhere. Auth inherits from parents. Ctrl+S, Ctrl+Enter, Ctrl+L. Paste cURL into the URL bar.</p></div>
      <div class="feature rv"><div class="ic">🎲</div><h3>Random test data</h3><p><code>{{$randomFirstName}}</code>, <code>{{$randomEmail}}</code>, <code>{{$guid}}</code> and more, with a picker.</p></div>
      <div class="feature rv"><div class="ic">⚡</div><h3>Instant team sync</h3><p>Saves reach teammates in milliseconds. Conflicts are caught, never silently overwritten.</p></div>
      <div class="feature rv"><div class="ic">🤖</div><h3>Built for AI</h3><p>A built-in MCP server lets Claude read, document, import and send your requests.</p></div>
    </div>
  </section>
''' + MORE + GET + "\n</main>",
     SETUP_TERM + '''
(function () {
  const { R, app, x, times, bar } = AF;
  const rows = (k, unit, d) => { const max = Math.max(...R.apps.map((a) => a[k] || 0)); return R.apps.filter((a) => a[k] != null).map((a) => [a.us ? "t-us" : "t-them", `  ${a.name.toLowerCase().padEnd(9)} ${(a[k].toFixed(d) + " " + unit).padStart(8)}  ${bar(a[k], max)}`]); };
  const lines = [["p", "❯ apiferry-bench --same-pc"], ["dim", "  Postman 11.71.7 · Insomnia 13.5.0 · Apiferry 0.1.0"], ["dim", ""],
    ["t-hl", "  installed size"], ...rows("disk", "MB", 0), ["dim", ""],
    ["t-hl", "  memory at idle"], ...rows("idle", "MB", 0), ["dim", ""]];
  if (R.apps.every((a) => a.cpu != null)) lines.push(["t-hl", "  CPU while idle"], ...rows("cpu", "%", 1), ["dim", ""]);
  lines.push(["ok", `  ✓ ${x(times("disk"))} smaller · ${x(times("idle"))} lighter` + (times("ready") ? ` · ${x(times("ready"))} faster to ready` : "")]);
  window.TERMS.hero = lines;
})();''')

# ------------------------------------------------------------------ benchmarks
page("benchmarks.html", "Apiferry benchmarks — measured against Postman and Insomnia",
     "Startup, memory, idle CPU and install size of Apiferry, Postman and Insomnia, measured on the same PC.",
     '''
<main class="wrap">
  <header class="page-hero">
    <div class="eyebrow rv">Benchmarks</div>
    <h1 class="rv">Measured, not <span class="grad">marketed.</span></h1>
    <p class="lead rv">Same machine, same day, fresh profiles, nothing else open. Every number comes from <a href="https://github.com/saikatnjm/apiferry/blob/main/scripts/bench-desktop.py">a script in the repository</a> that you can run yourself.</p>
    <p class="small rv" data-machine></p>
  </header>
  <section style="padding-top:40px">
    <div class="charts" data-metrics="disk,download,idle,peak,cpu,ready,procs"></div>
  </section>
  <section id="race">
    <h2 class="rv">Cold start, <span class="grad">replayed.</span></h2>
    <div class="card rv"><div class="race-head"><button class="replay" id="replay">↻ Replay</button><span class="small">launch → ready</span><span class="clock" id="clock">0.00 s</span></div><div id="lanes"></div></div>
  </section>
  <section>
    <h2 class="rv">All results</h2>
    <div class="rv" id="method-table"></div>
  </section>
  <section>
    <h2 class="rv">Where Apiferry's memory <span class="grad">actually goes</span></h2>
    <p class="sub rv">The desktop app couldn't be compiled on the test PC, so we measured the exact same pieces: the Apiferry server plus a WebKitGTK window, the engine Tauri uses on Linux. That test window is a Python script, which costs more than Tauri's small Rust shell will. We counted it anyway.</p>
    <div class="card rv" id="breakdown"></div>
  </section>
  <section>
    <h2 class="rv">The team server</h2>
    <p class="sub rv">Measured with <code>scripts/bench.py</code>.</p>
    <div class="stats" id="stats"></div>
  </section>
  <section>
    <h2 class="rv">Method</h2>
    <div class="card rv">
      <ul>
        <li><b>Ready</b>: launch until a window exists and the app's whole process tree has settled (under 10% of one core, averaged over 1.5 s). Electron apps never go fully silent, so "settled" is the fair bar.</li>
        <li><b>Idle memory</b>: PSS of every process in the app's tree after 30 s idle. PSS splits shared pages fairly, so shared libraries aren't double-counted.</li>
        <li><b>Idle CPU</b>: CPU time used by the whole tree over 15 s with the window open and untouched.</li>
        <li>Two passes: memory from the first (30 s idle); first window, ready and idle CPU from a second pass on a quiet machine (15 s idle), because background load slowed some first-pass launches. Raw numbers for every run are in <a href="https://github.com/saikatnjm/apiferry/tree/main/bench"><code>bench/</code></a>.</li>
        <li><b>Install size</b>: the unpacked app folder (Postman snap, Insomnia AppImage unpacked, Apiferry binary). Apiferry uses the web engine that ships with the OS.</li>
        <li>Fresh profiles, signed out. Postman and Insomnia ran straight from their install folders with <code>--no-sandbox --ozone-platform=x11</code> so the script could see their windows.</li>
      </ul>
      <pre class="code">python3 scripts/bench-desktop.py Postman  /snap/postman/current/usr/share/postman/postman --no-sandbox --ozone-platform=x11
python3 scripts/bench-desktop.py Insomnia ./squashfs-root/insomnia --no-sandbox --ozone-platform=x11
python3 scripts/bench-desktop.py Apiferry python3 scripts/webview-shell.py</pre>
    </div>
  </section>
''' + MORE + "\n</main>")

# ------------------------------------------------------------------ vs postman
page("vs-postman.html", "Apiferry vs Postman — an open-source Postman alternative",
     "Apiferry compared with Postman: install size, memory, idle CPU, where your data lives, and when Postman is still the better pick.",
     '''
<main class="wrap">
  <header class="page-hero">
    <div class="eyebrow rv">The open-source Postman alternative</div>
    <h1 class="rv">Everything you do in Postman daily. <span class="grad">Without the weight.</span></h1>
    <p class="lead rv">Apiferry is a Postman alternative with a Postman-style interface: the same kind of layout, the same names and shortcuts, and Postman's collection format, so your team switches without retraining. What changes: it's a fraction of the size, it lives on your server, and it's free for any team size.</p>
  </header>
  <div class="multis" style="margin-top:40px">
    <div class="multi rv"><div class="x" data-x="disk:Postman">—</div><div class="k">smaller on disk<br><b data-v="disk::0"></b> MB vs <b data-v="disk:Postman:0"></b> MB</div></div>
    <div class="multi rv"><div class="x" data-x="idle:Postman">—</div><div class="k">less memory at idle<br><b data-v="idle::0"></b> MB vs <b data-v="idle:Postman:0"></b> MB</div></div>
    <div class="multi rv"><div class="x" data-x="cpu:Postman">—</div><div class="k">less CPU while idle<br><b data-v="cpu::1"></b>% vs <b data-v="cpu:Postman:1"></b>% of a core</div></div>
    <div class="multi rv"><div class="x" data-x="ready:Postman">—</div><div class="k">faster to ready<br><b data-v="ready::1"></b> s vs <b data-v="ready:Postman:1"></b> s</div></div>
  </div>
  <section>
    <h2 class="rv">Side by side</h2>
    <div class="scroll rv"><table class="cmp">
      <tr><th></th><th>Apiferry 0.1</th><th>Postman 11.71</th></tr>
      <tr><td class="k">Built with</td><td class="us">Rust + the OS web engine (Tauri)</td><td>Electron (bundled Chromium + Node.js)</td></tr>
      <tr><td class="k">Installed size</td><td class="us"><span data-v="disk::0"></span> MB<span class="win" data-x="disk:Postman"></span></td><td><span data-v="disk:Postman:0"></span> MB</td></tr>
      <tr><td class="k">Memory at idle</td><td class="us"><span data-v="idle::0"></span> MB<span class="win" data-x="idle:Postman"></span></td><td><span data-v="idle:Postman:0"></span> MB</td></tr>
      <tr><td class="k">Processes</td><td class="us"><span data-v="procs::0"></span></td><td><span data-v="procs:Postman:0"></span></td></tr>
      <tr><td class="k">Where your collections live</td><td class="us">Your own server (or just your PC)</td><td>Postman's cloud, under a Postman account</td></tr>
      <tr><td class="k">Team size</td><td class="us">Unlimited, free</td><td>Depends on your Postman plan</td></tr>
      <tr><td class="k">Source code</td><td class="us">Open source (MIT)</td><td>Proprietary</td></tr>
      <tr><td class="k">Save a token from a login response</td><td class="us">Click it. Or keep your <code>pm.environment.set</code> line</td><td>Write a post-response script</td></tr>
      <tr><td class="k">Import from a docs link</td><td class="us">Swagger UI / Redoc / raw spec URL, plus a security check</td><td>Spec URL import</td></tr>
      <tr><td class="k">AI assistants</td><td class="us">Built-in MCP server, works with Claude</td><td>Postman's own AI features</td></tr>
      <tr><td class="k">Collections, folders, environments, shortcuts</td><td class="us">Same model, same names, Postman v2.1 import/export</td><td>The original</td></tr>
    </table></div>
  </section>
  <section>
    <h2 class="rv">When Postman is still the better pick</h2>
    <div class="honest rv">Being honest helps you choose. Postman runs full JavaScript test scripts, and it has mock servers, monitors, Flows, a public API network and a large ecosystem. If your team depends on those, stay. Apiferry runs the common <code>pm.*.set</code> lines and has no-code captures today. Full scripting is on the roadmap.</div>
  </section>
  <section>
    <h2 class="rv">Switch in a minute</h2>
    <div class="card rv"><ol>
      <li>In Postman: collection ⋯ → <b>Export</b> (v2.1). Environments: ⋯ → Export. Or export a full data dump from Settings.</li>
      <li>In Apiferry: drop the files anywhere in the window. Folders, auth, variables and examples come across.</li>
      <li>Invite your team with a link. Done.</li>
    </ol></div>
  </section>
''' + MORE + GET + "\n</main>", SETUP_TERM)

# ------------------------------------------------------------------ vs insomnia
page("vs-insomnia.html", "Apiferry vs Insomnia — two open-source clients, very different weights",
     "Apiferry compared with Insomnia: install size, memory, idle CPU and team sync.",
     '''
<main class="wrap">
  <header class="page-hero">
    <div class="eyebrow rv">Apiferry vs Insomnia</div>
    <h1 class="rv">Both open source. <span class="grad">One is <span data-x="disk:Insomnia">—</span> smaller.</span></h1>
    <p class="lead rv">Insomnia is a good, open-source client, and it's built on Electron. Apiferry does the everyday work with native Rust and the web engine your OS already has, and adds a self-hosted team server.</p>
  </header>
  <div class="multis" style="margin-top:40px">
    <div class="multi rv"><div class="x" data-x="disk:Insomnia">—</div><div class="k">smaller on disk<br><b data-v="disk::0"></b> MB vs <b data-v="disk:Insomnia:0"></b> MB</div></div>
    <div class="multi rv"><div class="x" data-x="download:Insomnia">—</div><div class="k">smaller download<br><b data-v="download::0"></b> MB vs <b data-v="download:Insomnia:0"></b> MB</div></div>
    <div class="multi rv"><div class="x" data-x="idle:Insomnia">—</div><div class="k">less memory at idle<br><b data-v="idle::0"></b> MB vs <b data-v="idle:Insomnia:0"></b> MB</div></div>
    <div class="multi rv"><div class="x" data-x="cpu:Insomnia">—</div><div class="k">less CPU while idle<br><b data-v="cpu::1"></b>% vs <b data-v="cpu:Insomnia:1"></b>% of a core</div></div>
  </div>
  <section>
    <h2 class="rv">Side by side</h2>
    <div class="scroll rv"><table class="cmp">
      <tr><th></th><th>Apiferry 0.1</th><th>Insomnia 13.5</th></tr>
      <tr><td class="k">Built with</td><td class="us">Rust + the OS web engine (Tauri)</td><td>Electron (bundled Chromium + Node.js)</td></tr>
      <tr><td class="k">Installed size</td><td class="us"><span data-v="disk::0"></span> MB<span class="win" data-x="disk:Insomnia"></span></td><td><span data-v="disk:Insomnia:0"></span> MB</td></tr>
      <tr><td class="k">Memory at idle</td><td class="us"><span data-v="idle::0"></span> MB<span class="win" data-x="idle:Insomnia"></span></td><td><span data-v="idle:Insomnia:0"></span> MB</td></tr>
      <tr><td class="k">Peak memory while starting</td><td class="us"><span data-v="peak::0"></span> MB<span class="win" data-x="peak:Insomnia"></span></td><td><span data-v="peak:Insomnia:0"></span> MB</td></tr>
      <tr><td class="k">Processes</td><td class="us"><span data-v="procs::0"></span></td><td><span data-v="procs:Insomnia:0"></span></td></tr>
      <tr><td class="k">Team sync</td><td class="us">Your own server, live over WebSocket, unlimited members</td><td>Kong cloud sync, Git sync, or local only</td></tr>
      <tr><td class="k">Source code</td><td class="us">MIT</td><td>Open source (Apache 2.0)</td></tr>
      <tr><td class="k">Postman habits</td><td class="us">Postman layout, names and shortcuts; <code>pm.*.set</code> lines run</td><td>Its own layout and scripting</td></tr>
      <tr><td class="k">Import</td><td class="us">Insomnia v4 + v5, Postman, OpenAPI, Hoppscotch, HAR, cURL, docs links</td><td>Many formats</td></tr>
    </table></div>
  </section>
  <section>
    <h2 class="rv">When Insomnia is the better pick</h2>
    <div class="honest rv">Insomnia has gRPC, plugins and a design-first spec editor. If you need those, use it. Apiferry focuses on fast everyday REST and GraphQL work for teams, on hardware of any age.</div>
  </section>
''' + MORE + GET + "\n</main>", SETUP_TERM)

# ------------------------------------------------------------------ why rust
page("why-rust.html", "Why Rust — how Apiferry stays this light",
     "No bundled browser, no garbage collector, one 13 MB binary. How Rust makes Apiferry fast and light.",
     '''
<main class="wrap">
  <header class="page-hero">
    <span class="crab rv">🦀 Rust, end to end</span>
    <h1 class="rv">Fast isn't a feature we added. <span class="grad">It's what it's made of.</span></h1>
    <p class="lead rv">The server, the sync engine, the importers and the user interface are all written in Rust. Here's what that buys you.</p>
  </header>
  <section style="padding-top:50px">
    <div class="features">
      <div class="feature rv"><div class="ic">🧹</div><h3>No garbage collector</h3><p>Rust frees memory the moment it's no longer used. No GC heaps growing in the background, no pauses while you type.</p></div>
      <div class="feature rv"><div class="ic">🖥️</div><h3>No bundled browser</h3><p>The desktop app uses the web engine already on your OS (Tauri). Electron apps ship their own Chromium in every install.</p></div>
      <div class="feature rv"><div class="ic">🧩</div><h3>UI in WebAssembly</h3><p>The interface is Rust compiled to WebAssembly (Leptos): about 0.5 MB gzipped, with fine-grained updates instead of re-rendering whole screens.</p></div>
      <div class="feature rv"><div class="ic">📦</div><h3>One 13 MB file</h3><p>The server, the web app and the database engine (SQLite) are one binary. No Node, no PostgreSQL, no Docker required.</p></div>
      <div class="feature rv"><div class="ic">⚙️</div><h3>Async all the way</h3><p>Tokio and Axum handle thousands of connections on a couple of threads. Saves reach teammates in about 2 ms.</p></div>
      <div class="feature rv"><div class="ic">🛡️</div><h3>Memory safe</h3><p>Whole classes of crashes and security bugs (use-after-free, data races) are ruled out by the compiler before the app ever runs.</p></div>
    </div>
  </section>
  <section>
    <h2 class="rv">What you're running</h2>
    <div class="stacks">
      <div class="card stack rv"><h3>Electron client</h3>
        <div class="layer">Bundled Chromium <span>per app</span></div>
        <div class="layer">Node.js main process <span>GC</span></div>
        <div class="layer">Renderer + GPU + utility processes <span>GC each</span></div>
        <div class="layer">Large JS bundle <span>parsed at start</span></div>
        <div class="total">Postman: <span data-v="disk:Postman:0"></span> MB · Insomnia: <span data-v="disk:Insomnia:0"></span> MB on disk</div>
      </div>
      <div class="card stack us rv"><h3 class="grad">Apiferry</h3>
        <div class="layer">OS web engine <span>shared, already installed</span></div>
        <div class="layer">Rust core <span>no GC</span></div>
        <div class="layer">WebAssembly UI <span>0.5 MB gz</span></div>
        <div class="layer">Embedded SQLite <span>no DB server</span></div>
        <div class="total grad">Apiferry: <span data-v="disk::0"></span> MB on disk</div>
      </div>
    </div>
  </section>
  <section>
    <h2 class="rv">A taste of the code</h2>
    <p class="sub rv">Saving a request: check the revision, write, broadcast. No framework magic.</p>
<pre class="code rv"><span class="cm">// crates/server/src/api.rs: update_item (trimmed). A stale save is refused,
// never silently overwritten, and the change is pushed to the whole team.</span>
<span class="kw">if</span> !b.force &amp;&amp; b.base_rev.is_some_and(|r| r != cur.rev) {
    <span class="kw">return</span> <span class="ty">Err</span>(<span class="ty">ApiError</span>::conflict(json!(cur)));   <span class="cm">// "Use theirs / Keep mine"</span>
}
next.rev = cur.rev + <span class="st">1</span>;
db::save_item(&amp;c, &amp;next)?;
st.emit(<span class="ty">Event</span>::ItemUpserted { team_id, item: next.clone() });  <span class="cm">// WebSocket broadcast</span>
<span class="ty">Ok</span>(<span class="ty">Json</span>(next))</pre>
  </section>
  <section>
    <h2 class="rv">Where the desktop memory goes</h2>
    <p class="sub rv">Most of it is the operating system's own web engine. Apiferry itself is a few megabytes.</p>
    <div class="card rv" id="breakdown"></div>
  </section>
''' + MORE + GET + "\n</main>", SETUP_TERM)
PAGES = ["index.html", "benchmarks.html", "vs-postman.html", "vs-insomnia.html", "why-rust.html"]
with open(os.path.join(SITE, "sitemap.xml"), "w") as f:
    f.write('<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n')
    for p in PAGES:
        f.write(f"  <url><loc>{SITE_URL}{'' if p == 'index.html' else p}</loc></url>\n")
    f.write("</urlset>\n")
print("site pages written")
