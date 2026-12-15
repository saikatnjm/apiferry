#!/usr/bin/env python3
"""OUT OF DATE since 2026-12: the HTML in site/ was edited by hand after this generator; running it would undo those edits. Port the pages before using it again.
Generate the static site pages (site/*.html) from one shared header/footer.
Numbers are NOT written here: pages read them from site/assets/data.js at load time.
What is written here is the layout those numbers land in (rows, labels, and a dash where a number
goes), so every page has its final size before any script runs and still reads without JavaScript.
  python3 scripts/site-pages.py
"""
import json, os, re

REPO = "https://github.com/saikatnjm/apiferry"
REL = REPO + "/releases/latest"
SITE_URL = "https://saikatnjm.github.io/apiferry/"
UPDATED = "2026-12-12"  # sitemap <lastmod> and the blog's dateModified
SITE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "site")
LOGO = '''<svg width="24" height="24" viewBox="0 0 32 32" aria-hidden="true"><defs><linearGradient id="lg" x1="0" x2="1"><stop offset="0" stop-color="#22d3ee"/><stop offset="1" stop-color="#a78bfa"/></linearGradient></defs><rect x="12" y="7" width="9" height="6" rx="1.5" fill="url(#lg)" opacity=".75"/><path d="M3 14 H29 L25.5 22 H6.5 Z" fill="url(#lg)"/><path d="M3 26 q3.25 -2.5 6.5 0 t6.5 0 t6.5 0 t6.5 0" fill="none" stroke="url(#lg)" stroke-width="2" stroke-linecap="round"/></svg>'''
ICON = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Crect x='12' y='7' width='9' height='6' rx='1.5' fill='%2322d3ee' opacity='.75'/%3E%3Cpath d='M3 14 H29 L25.5 22 H6.5 Z' fill='%2322d3ee'/%3E%3Cpath d='M3 26 q3.25 -2.5 6.5 0 t6.5 0 t6.5 0 t6.5 0' fill='none' stroke='%2322d3ee' stroke-width='2' stroke-linecap='round'/%3E%3C/svg%3E"
NAV = [("benchmarks.html", "Benchmarks"), ("compare.html", "Compare"), ("vs-postman.html", "vs Postman"), ("vs-insomnia.html", "vs Insomnia"), ("why-rust.html", "Why Rust"), ("blog/index.html", "Blog"), ("ai.html", "AI tools"), ("connect.html", "Connect")]
# Apps the layout always has a row for, even before data.js has their numbers. site.js removes the rows
# of any app data.js doesn't list (every per-app row carries data-app), so this is safe either way.
KNOWN_APPS = [("Apiferry", True), ("Postman", False), ("Insomnia", False), ("Yaak", False)]


def shape():
    """App names and row labels from data.js, never its numbers: just enough to lay out the rows
    that assets/site.js fills in. If data.js changes shape, site.js still renders from the live data."""
    def code(line):  # the line without a trailing // comment
        quoted = False
        for i, ch in enumerate(line):
            if ch == '"':
                quoted = not quoted
            elif not quoted and line[i:i + 2] == "//":
                return line[:i]
        return line
    try:
        with open(os.path.join(SITE, "assets", "data.js"), encoding="utf-8") as f:
            s = re.sub(r"/\*.*?\*/", "", f.read(), flags=re.S)
        s = "\n".join(code(line) for line in s.splitlines())
        s = s[s.index("{"): s.rindex("}") + 1]
        s = re.sub(r"([{,]\s*)([A-Za-z_]\w*)\s*:", r'\1"\2":', s)  # quote the keys
        s = re.sub(r",(\s*[}\]])", r"\1", s)                         # drop trailing commas
        d = json.loads(s)
        apps = [(a["name"], bool(a.get("us"))) for a in d["apps"]]
        apps += [a for a in KNOWN_APPS if a[0] not in {n for n, _ in apps}]
        return (apps, [(u, k) for _, u, k in d.get("server", [])], [k for k, _ in d.get("breakdown", [])])
    except Exception as e:  # keep generating: these are the rows of the data.js this was written against
        print(f"note: could not read the row layout from data.js ({e}); using the built-in one")
        return (list(KNOWN_APPS),
                [("ms", "server startup"), ("MB", "server memory at idle"), ("MB", "with a 5,000-request workspace"), ("ms", "save → teammate's screen (p50)"), ("ms", "import 5,000 requests"), ("MB", "the whole server + web app, one file")],
                [])


APPS, SERVER, BREAKDOWN = shape()
esc = lambda s: s.replace("&", "&amp;").replace("<", "&lt;")
LED = '<i class="led"></i>'
PROMPT = '<span class="l p">❯ <span class="caret"></span></span>'

# ------------------------------------------------------------------ building blocks


def head(eyebrow, h2="", sub=""):
    """Section header: `// 02 · eyebrow` (the number is a CSS counter), heading, optional intro line."""
    return (f'<div class="sh rv"><p class="eyebrow">{eyebrow}</p>' + (f"<h2>{h2}</h2>" if h2 else "") + (f'<p class="sub">{sub}</p>' if sub else "") + "</div>")


def tty(name, lines):
    """A terminal with its whole text in the page from the start, so its size never changes.
    site.js only reveals that text, a few characters at a time. `None` is a blank line."""
    out = ["" if ln is None else f'<span class="l {ln[0]}">{esc(ln[1])}</span>' for ln in lines]
    return f'<pre class="tty" data-term="{name}">' + "\n".join(out) + "\n" + PROMPT + "</pre>"


SETUP_TTY = tty("setup", [
    ("p", "❯ ./apiferry-server"), None,
    ("", "  Apiferry server 0.1.0"),
    ("", "  local:  http://localhost:8080"),
    ("", "  team:   http://192.168.1.20:8080   <- share this"),
    ("ok", "  ✓ ready · one file, nothing else to install"), None,
    ("p", "❯ cloudflared tunnel --url http://localhost:8080"),
    ("ok", "  ✓ https://your-team.trycloudflare.com  (free HTTPS)"),
])

CHARTS = {  # metric: title, what is measured, decimals
    "idle": ("Memory at idle", "MB (PSS, whole process tree, after 30 s)", 0),
    "peak": ("Peak memory while starting", "MB (summed RSS, an upper bound)", 0),
    "disk": ("Installed size", "MB on disk", 0),
    "download": ("Download size", "MB", 0),
    "cpu": ("CPU while idle", "% of one core, window open, untouched", 1),
    "ready": ("Time to ready", "seconds, launch → window up and settled", 1),
    "procs": ("Processes", "running while idle", 0),
}


def charts(keys):
    cards = ""
    for k in keys:
        title, hint, d = CHARTS[k]
        bars = "".join(f'<div class="bar{" us" if us else ""}" data-app="{n}"><span class="n">{n}</span><span class="rail"><i class="b" data-w="{k}:{n}"></i></span><span class="v" data-v="{k}:{n}:{d}">—</span></div>' for n, us in APPS)
        cards += (f'<div class="card chart hud rv" data-k="{k}"><h3>{title}</h3><p class="hint">{hint}</p>{bars}'
                  f'<p class="x"{zero_line(k)}>Apiferry: <b class="grad" data-x="{k}">—×</b> {"faster" if k == "ready" else "less"} than the next best</p></div>')
    return f'<div class="charts">{cards}</div>'


def zero_line(k):
    """For idle CPU, where Apiferry measures 0: a ratio would be meaningless, so say it plainly."""
    return ' data-zero="Apiferry: <b class=&quot;grad&quot;>no CPU at all</b> while idle"' if k == "cpu" else ""


def board():
    """The home page's benchmark board: installed size drawn to scale (square areas), then the ratio and
    bars for memory, CPU and start-up. site.js sizes the squares (--q) and bars (--w) from data.js."""
    def sq(n, us):
        return (f'<div class="blk{" us" if us else ""}" data-app="{n}"><i data-sq="disk:{n}"></i><b>{n}</b>'
                f'<span><span data-v="disk:{n}:0">—</span> MB</span></div>')
    def vs(k, what):
        _, _, d = CHARTS[k]
        bars = "".join(f'<div class="bar{" us" if us else ""}" data-app="{n}"><span class="n">{n}</span><span class="rail"><i class="b" data-w="{k}:{n}"></i></span><span class="v" data-v="{k}:{n}:{d}">—</span></div>' for n, us in APPS)
        unit = {"idle": "MB", "cpu": "% CPU", "ready": "s"}[k]
        zero = (' data-zero=\'<p class="x grad">0<span class="pc">%</span></p><p class="k">CPU while idle: none at all<small>% of one core, lower is better</small></p>\'') if k == "cpu" else ""
        return (f'<div class="vs" data-k="{k}"><div class="vs-h"{zero}><p class="x grad" data-x="{k}" data-cu>—×</p>'
                f'<p class="k">{what}<small>{unit}, lower is better</small></p></div>{bars}</div>')
    blocks = "".join(sq(n, us) for n, us in APPS)
    return (f'<div class="board term hud rv" data-anim><i class="orbit" aria-hidden="true"></i><div class="tbar">{LED}<b>apiferry-bench --same-pc</b><span><span data-vers>Apiferry · Postman · Insomnia · Yaak</span> · real measurements</span></div>'
            f'<div class="board-grid"><div class="scale"><p class="lab">installed size · drawn to scale</p>'
            f'<p class="x grad" data-x="disk:Postman" data-cu>—×</p><p class="k">smaller than Postman'
            f'<small><span data-app="Insomnia"><b data-x="disk:Insomnia">—×</b> smaller than Insomnia</span>'
            f'<span data-app="Yaak"> · <b data-x="disk:Yaak">—×</b> smaller than Yaak</span></small></p>'
            f'<div class="blocks">{blocks}</div></div>'
            f'<div class="vs-list">{vs("idle", "less memory at idle")}{vs("cpu", "less CPU while idle")}{vs("ready", "faster to a usable window")}</div></div></div>')


def flow():
    """The home page's 'how it fits together' diagram: one Rust core with what goes in on the left and
    what it does on the right. Light pulses run along the wires (CSS only); below 760px it stacks."""
    L = [("Import anything", "Postman · Insomnia · OpenAPI · cURL"),
         ("Every HTTP API", "REST · GraphQL · gRPC"),
         ("Live connections", "WebSocket · Socket.IO · MQTT")]
    R = [("Your team, live", "self-hosted sync · roles · comments"),
         ("pm.* scripts &amp; tests", "Postman's scripting, sandboxed"),
         ("Built for AI", "MCP server · any AI tool can send requests")]
    ys = (75, 200, 325)
    wires = ""
    for i, y in enumerate(ys):
        a = f"M270 {y} C 330 {y}, 315 200, 375 200"
        b = f"M585 200 C 645 200, 630 {y}, 690 {y}"
        wires += (f'<path class="w" d="{a}"/><path class="p in" style="--i:{i}" pathLength="100" d="{a}"/>'
                  f'<path class="w" d="{b}"/><path class="p out" style="--i:{i}" pathLength="100" d="{b}"/>')
    svg = (f'<svg class="wires" viewBox="0 0 960 400" preserveAspectRatio="none" aria-hidden="true">'
           f'<defs><linearGradient id="fw" x1="0" x2="1"><stop offset="0" stop-color="#22d3ee"/><stop offset="1" stop-color="#a78bfa"/></linearGradient></defs>{wires}</svg>')

    def card(side, i, t, sub):
        return f'<div class="fc {side}" style="--i:{i};--y:{ys[i]}"><i class="dot"></i><b>{t}</b><span>{sub}</span></div>'
    cards = "".join(card("l", i, t, sub) for i, (t, sub) in enumerate(L)) + "".join(card("r", i, t, sub) for i, (t, sub) in enumerate(R))
    core = ('<div class="fcore"><span class="halo"></span>' + LOGO.replace('width="24" height="24"', 'width="64" height="64"')
            + '<b>Apiferry</b><span>Rust · egui · tokio · axum</span></div>')
    return f'<div class="flow rv" data-anim>{svg}{cards}{core}</div>'

def demo():
    """Live demo: Apiferry and Postman send the same request to one API. Sparks fly in, the server pulses,
    replies fly back and both windows show 200 OK on the same beat (the network sets that pace). Below each
    window, a RAM ring and a CPU heartbeat sized from data.js (the line's height is the measured CPU share)."""
    beat = "M0 20 H22 l4 -14 l5 26 l4 -12 H60 H82 l4 -14 l5 26 l4 -12 H120"
    def win(name, us):
        cls = " us" if us else ""
        return (f'<div class="dwin{cls}"><div class="dw-bar"><i></i><i></i><i></i><b>{name}</b></div>'
                f'<div class="dw-url"><b class="m get">GET</b><span>{{{{base_url}}}}/users</span><em class="send">Send</em></div>'
                f'<div class="dw-res"><p class="st">200 OK</p><p class="j"><span></span><span></span><span></span></p></div></div>'
                f'<div class="dgauge{cls}"><div class="ring" data-w="idle:{name}" aria-hidden="true"></div>'
                f'<p class="rv-n"><b data-v="idle:{name}:0">—</b><small>MB RAM</small></p>'
                f'<div class="beat" data-w="cpu:{name}" aria-hidden="true"><svg viewBox="0 0 120 40" preserveAspectRatio="none"><path d="{beat}"/></svg>'
                f'<svg viewBox="0 0 120 40" preserveAspectRatio="none"><path d="{beat}"/></svg></div>'
                f'<p class="rv-n"><b data-v="cpu:{name}:1">—</b><small>% CPU</small></p></div>')
    api = ('<div class="dapi"><span class="halo"></span><svg viewBox="0 0 24 24" width="30" height="30" aria-hidden="true" fill="none" '
           'stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><rect x="4" y="4" width="16" height="6" rx="1.5"/>'
           '<rect x="4" y="14" width="16" height="6" rx="1.5"/><path d="M8 7h.01M8 17h.01"/></svg><b>api.example.com</b></div>')
    return (f'<div class="demo2 rv" data-anim><div class="side">{win("Apiferry", True)}</div>'
            f'<div class="mid"><span class="lnk l"><i class="go"></i><i class="back"></i></span>{api}'
            f'<span class="lnk r"><i class="go"></i><i class="back"></i></span></div>'
            f'<div class="side">{win("Postman", False)}</div></div>'
            f'<p class="small cap center rv">Same request, same reply, same moment: the network sets that pace. Below each app: '
            f'memory and CPU while idle, measured on the same PC.</p>')

def race(caption):
    lanes = "".join(f'<div class="lane{" us" if us else ""}"><div class="n"><span data-f="n">{n}</span><small data-f="ver">—</small></div><div class="track"><i class="fill"></i><span class="flag">READY</span></div><div class="t" data-f="t">—</div></div>' for n, us in APPS)
    return (f'<div class="term race hud rv"><div class="tbar">{LED}<b>bench/results-2026-12-12.jsonl</b><button class="replay" id="replay" type="button">↻ replay</button><span class="clock" id="clock">0.00 s</span></div>'
            f'<div id="lanes">{lanes}</div><p class="small cap">{caption}</p></div>')


def stats():
    return '<div class="stats" id="stats">' + "".join(f'<div class="stat hud rv"><div class="v"><span data-f="v" data-cu>—</span><small data-f="u">{u}</small></div><p class="k" data-f="k">{k}</p></div>' for u, k in SERVER) + "</div>"


def breakdown():
    return '<div class="card hud rv" id="breakdown">' + "".join(f'<div class="bd{" us" if "Apiferry" in k else ""}"><span class="n" data-f="k">{k}</span><span class="rail"><i class="b"></i></span><span class="v"><span data-f="v">—</span> MB</span></div>' for k in BREAKDOWN) + "</div>"


def results_table():
    cols = [("version", "Version", "s"), ("window", "First window (s)", 2), ("ready", "Ready (s)", 1), ("idle", "Idle memory (MB)", 0), ("peak", "Peak (MB)", 0), ("cpu", "Idle CPU (%)", 1), ("procs", "Processes", 0), ("disk", "On disk (MB)", 0), ("download", "Download (MB)", 0)]
    rows = "".join(f'<tr class="{"us" if us else "them"}" data-app="{n}"><th scope="row">{n}</th>' + "".join(f'<td data-v="{k}:{n}:{d}">—</td>' for k, _, d in cols) + "</tr>" for n, us in APPS)
    return ('<div class="scroll rv" tabindex="0" role="region" aria-label="All results"><table class="cmp num"><tr><td></td>' + "".join(f'<th scope="col">{h}</th>' for _, h, _ in cols) + f"</tr>{rows}</table></div>")


def multi(label, key, text):
    """A readout tile: small label, the big ratio (counts up once), what it means.
    If Apiferry's value is 0 (idle CPU) a ratio means nothing, so site.js shows "0%" and `zero_text` instead."""
    k, _, other = key.partition(":")
    zero = (f' data-zero=\'<p class="lab">{LED}{label}</p><p class="x grad">0<span class="pc">%</span></p><p class="k">no CPU at all while idle<br>'
            f'{other or "the others"}: <b data-v="{k}:{other}:1">—</b>% of a core</p>\'') if k == "cpu" else ""
    return f'<div class="multi hud rv"{zero}><p class="lab">{LED}{label}</p><p class="x grad" data-x="{key}" data-cu>—×</p><p class="k">{text}</p></div>'


def v(key, app="", d=0):
    return f'<b data-v="{key}:{app}:{d}">—</b>'


def stack(us, title, layers, status, kind=None):
    rows = "".join(f"<li><span>{a}</span><i></i><span>{b}</span></li>" for a, b in layers)
    return (f'<div class="term stack{" us" if us else ""} hud rv"><div class="tbar">{LED}<h3>{title}</h3></div>'
            f'<ul class="tree">{rows}</ul><p class="sbar"><b>{kind or ("NATIVE RUST" if us else "ELECTRON")}</b>{status}</p></div>')


DL = REPO + "/releases/latest/download/"
OS_ICON = {
    "windows": '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true" fill="currentColor"><path d="M3 5.5 10.5 4.5v6.6H3zM11.5 4.4 21 3v8.1h-9.5zM3 12.1h7.5v6.5L3 17.6zM11.5 12.1H21V21l-9.5-1.3z"/></svg>',
    "mac": '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true" fill="currentColor"><path d="M16.4 12.6c0-2.3 1.9-3.4 2-3.5-1.1-1.600-2.800-1.800-3.400-1.800-1.400-.1-2.800.9-3.500.9s-1.800-.8-3-.8C6.900 7.400 5.500 8.300 4.700 9.700c-1.600 2.800-.4 6.900 1.200 9.200.8 1.100 1.700 2.300 2.900 2.300 1.200 0 1.600-.7 3-.7s1.800.7 3 .7 2-1.100 2.800-2.200c.9-1.300 1.200-2.500 1.200-2.600-.1 0-2.400-.9-2.400-3.800zM14.100 5.800c.6-.8 1.100-1.900.9-3-.9 0-2.100.6-2.700 1.400-.6.700-1.100 1.800-1 2.900 1.100.1 2.200-.5 2.800-1.300z"/></svg>',
    "linux": '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2.500"/><path d="m7 9 3 3-3 3M12.500 15H17"/></svg>',
}


def downloads(kind="home"):
    """One-click desktop downloads. File names are stable copies made by .github/workflows/release.yml, so
    releases/latest/download/<name> always points at the newest release. site.js highlights the visitor's OS
    and points the home page's main button at that OS's file."""
    def b(os_, label, sub, file):
        return f'<a class="dl" data-os="{os_}" href="{DL}{file}" download><span class="dli">{OS_ICON[os_]}</span><span><b>{label}</b><small>{sub}</small></span></a>'
    btns = (b("windows", "Download for Windows", "64-bit · portable .exe, just run it", "Apiferry-windows-x64.exe")
            + b("mac", "Download for macOS", "Apple Silicon · .dmg", "Apiferry-macos-aarch64.dmg")
            + b("linux", "Download for Linux", "x86_64 · .deb (Ubuntu, Debian, Mint)", "Apiferry-linux-x86_64.deb"))
    more = (f'<span data-os="windows"><a href="[[ROOT]]install.html#app-one-line">One-line installer (PowerShell, adds a Start menu entry)</a></span>'
            f'<span data-os="mac"><a href="{DL}Apiferry-macos-x64.dmg" download>Intel Mac (.dmg)</a></span>'
            f'<span data-os="linux"><a href="{DL}Apiferry-linux-x86_64.tar.gz" download>.tar.gz (any distro)</a></span>')
    return (f'<div class="dls" id="downloads"><p class="dl-h">Desktop app · free · native Rust</p><div class="dlrow">{btns}</div>'
            f'<p class="small dlmore">Also: {more}<a href="{REL}">All files and checksums (latest release)</a></p></div>')


MORE = '''
  <section>
    ''' + head("go deeper", 'Compare it <span class="grad">yourself.</span>') + '''
    <div class="morelinks">
      <a class="rv" href="compare.html"><i>compare.html</i><b>Feature comparison</b><span>Postman, Insomnia, Yaak and Apiferry, feature by feature, with sources.</span></a>
      <a class="rv" href="benchmarks.html"><i>benchmarks.html</i><b>Full benchmarks</b><span>Every number, the machine, the method and the script to rerun it.</span></a>
      <a class="rv" href="vs-postman.html"><i>vs-postman.html</i><b>Apiferry vs Postman</b><span>What's the same, what's lighter, and when Postman is still the better pick.</span></a>
      <a class="rv" href="vs-insomnia.html"><i>vs-insomnia.html</i><b>Apiferry vs Insomnia</b><span>Two open-source clients, very different weights.</span></a>
      <a class="rv" href="blog/index.html"><i>blog/</i><b>Guides</b><span>Moving from Postman, self-hosting for a team, working offline, and honest comparisons.</span></a>
      <a class="rv" href="ai.html"><i>ai.html</i><b>AI integration</b><span>Use Apiferry from Claude, Gemini, Codex, Cursor and other AI tools through its built-in MCP server.</span></a>
      <a class="rv" href="why-rust.html"><i>why-rust.html</i><b>Why Rust</b><span>A native window drawn in Rust: no Electron, no WebView, no garbage collector.</span></a>
    </div>
  </section>'''

# the home page's last section also carries the downloads and the install command
GET_HOME_DL = ('''<div class="rv getdl getcard" data-anim><span class="beam" aria-hidden="true"></span>
      <div class="gc-h">''' + LOGO.replace('width="24" height="24"', 'width="56" height="56"') + '''<h3>Get Apiferry</h3>
      <p class="small">Free and open source · MIT · Windows, macOS and Linux</p></div>
      <ol class="switch"><li><b>Export</b> your collections from Postman</li><li><b>Drop</b> the file into Apiferry</li><li><b>Keep working</b>, same layout and shortcuts</li></ol>''' + downloads() + '''
      <div class="oneline"><p class="dl-h">Team server, one line</p>
      <pre class="cmd">curl -fsSL [[SITE_URL]]install.sh | sh</pre>
      <p class="small">Installs the server on Linux and macOS. <a href="install.html">Windows, macOS and Docker →</a></p></div>
    </div>
    ''')

GET = '''
  <section id="get">
    ''' + head("free. really.", 'Try it in <span class="grad">one command.</span>') + '''
    <div class="setup">
      <div class="term hud rv"><div class="tbar">''' + LED + '''<b>~/apiferry</b></div>''' + SETUP_TTY + '''</div>
      <div class="rv">
        <ul class="pts">
          <li><b>Alone?</b> Open the desktop app and pick <b>This computer</b>. The server is built in; nothing leaves your machine.</li>
          <li><b>Team?</b> Run the server on any box, even a Raspberry Pi, and invite people with a link. Teammates use the desktop app or a browser.</li>
          <li><b>On the internet?</b> Free HTTPS with Cloudflare Tunnel, Caddy or Tailscale.</li>
          <li><b>AI?</b> Create a token and connect any MCP tool: Claude, Gemini CLI, Codex, Cursor, VS Code and more.</li>
        </ul>
        <div class="cta"><a class="btn primary" href="install.html">Install guide</a><a class="btn" href="connect.html">Connect to a server</a><a class="btn" href="[[REPO]]">Star on GitHub</a><a class="btn" href="[[REPO]]/blob/main/docs/self-hosting.md">Self-hosting guide</a><a class="btn" href="[[REPO]]/blob/main/docs/single-user.md">Use it alone</a></div>
      </div>
    </div>
  </section>'''


def ostabs(group, tabs):
    """OS tabs that work without JavaScript: radio buttons pick the panel in CSS. site.js only preselects your OS.
    `tabs` is [(os, label, panel html)]. Put the result directly inside a .card."""
    radios = "".join(f'<input class="os" type="radio" name="{group}" id="{group}-{os_}" data-os="{os_}"{" checked" if i == 0 else ""}>' for i, (os_, _, _) in enumerate(tabs))
    labels = "".join(f'<label for="{group}-{os_}" data-os="{os_}">{label}</label>' for os_, label, _ in tabs)
    panels = "".join(f'\n      <div class="ospanel" data-os="{os_}">{panel}</div>' for os_, _, panel in tabs)
    return f'{radios}<div class="ostabs">{labels}</div>{panels}'


PAGES = []  # every page written, in order: the sitemap lists them
CUP = '<svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 9h12v5a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5zM16 10h2a2.500 2.500 0 0 1 0 5h-2M8 3v3M12 3v3"/></svg>'


def url_of(file):
    """The public address of a page: folders end in / (blog/index.html -> blog/)."""
    return SITE_URL + re.sub(r"(^|/)index\.html$", r"\1", file)


def nest(html, up):
    """Pages in a folder (blog/...) link to the site's root files: prefix every relative link with ../."""
    if not up:
        return html
    return re.sub(r'((?:href|src)=")(?![a-z]+:|#|/|\.\./)', lambda m: m.group(1) + up, html)


def page(file, title, desc, body, num=True, kind="website", ld=None):
    """Write one page. `ld` is a list of JSON-LD objects (schema.org) for the head."""
    PAGES.append(file)
    up = "../" * file.count("/")
    # Google Search Console ownership check (main page only)
    verify = '<meta name="google-site-verification" content="RF5trxrdZtkytEnmTEsT2Wl1QqtxB0JtmKpjnZm3wFc">\n' if file == "index.html" else ""
    canonical = f'<link rel="canonical" href="{url_of(file)}">'
    attr = lambda t: t.replace("&", "&amp;").replace('"', "&quot;")
    og = (f'\n<meta property="og:type" content="{kind}">\n<meta property="og:site_name" content="Apiferry">\n'
          f'<meta property="og:title" content="{attr(title)}">\n<meta property="og:description" content="{attr(desc)}">\n'
          f'<meta property="og:url" content="{url_of(file)}">\n<meta name="twitter:card" content="summary">')
    for obj in ld or []:
        og += '\n<script type="application/ld+json">' + json.dumps(obj, ensure_ascii=False).replace("</", "<\\/") + "</script>"
    here = lambda href: ' aria-current="page"' if href == file or (href == "blog/index.html" and file.startswith("blog/")) else ""
    links = "".join(f'<a href="{h}"{here(h)}>{t}</a>' for h, t in NAV)
    # every command gets a wrapper for its copy button (added by site.js, positioned inside the padding)
    body = re.sub(r'<pre class="cmd[^"]*">.*?</pre>', lambda m: f'<div class="cmdw">{m.group(0)}</div>', body, flags=re.S)
    body = body.replace("[[REPO]]", REPO).replace("[[REL]]", REL).replace("[[SITE_URL]]", SITE_URL).replace("[[ROOT]]", "")
    html = f'''<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<meta name="description" content="{attr(desc)}">
{verify}{canonical}{og}
<meta name="color-scheme" content="dark">
<meta name="theme-color" content="#05070d">
<link rel="icon" href="{ICON}">
<link rel="stylesheet" href="assets/site.css">
<script src="assets/data.js" defer blocking="render"></script>
<script src="assets/site.js" defer blocking="render"></script>
<noscript><style>@media (max-width:900px){{nav.top .wrap{{flex-wrap:wrap;height:auto;padding-bottom:10px}}nav.top .links{{display:flex;position:static;flex-flow:row wrap;width:100%;padding:0;border:0;background:none;gap:4px 18px}}.burger{{display:none}}}}</style></noscript>
</head>
<body>
<a class="skip" href="#main">Skip to content</a>
<div class="sky" aria-hidden="true"></div>
<nav class="top" aria-label="Main">
  <div class="wrap">
    <a class="brand" href="index.html">{LOGO}<b>Apiferry</b></a>
    <a class="gh m" href="install.html">Install</a>
    <button class="burger" type="button" aria-expanded="false" aria-controls="nav-links" aria-label="Menu"><i></i></button>
    <div class="links" id="nav-links">{links}<a href="{REPO}" target="_blank" rel="noopener">GitHub ↗</a><a class="gh" href="install.html"{here("install.html")}>Install — free</a></div>
  </div>
</nav>
<main class="wrap{" num" if num else ""}" id="main">
{body}
</main>
<footer class="wrap">
  <p class="sbar"><b>NORMAL</b><span>{file}</span><a href="compare.html">Compare</a><a href="blog/index.html">Blog</a><a href="ai.html">AI tools</a><a href="{REPO}">GitHub</a><a href="{REPO}/blob/main/docs/mcp.md">Connect AI tools (MCP)</a><a href="{REPO}/blob/main/LICENSE">MIT license</a><a class="coffee" href="https://buymeacoffee.com/njmsaikat" target="_blank" rel="noopener">{CUP} Buy me a coffee</a></p>
  <p class="legal">Apiferry is an independent, MIT-licensed project built in Rust. Not affiliated with Postman, Inc. or Kong Inc. (Insomnia); their names are trademarks of their owners and are used only to say what was measured.</p>
</footer>
</body>
</html>
'''
    os.makedirs(os.path.dirname(os.path.join(SITE, file)), exist_ok=True)
    with open(os.path.join(SITE, file), "w", encoding="utf-8") as f:
        f.write(nest(html, up))


# ------------------------------------------------------------------ feature comparison (check marks)
# One table, two sizes: the full one on compare.html and the most decisive rows on the home page.
# Every row has a note with its sources: competitors from their own docs and pricing pages (checked
# 2026-12-12), Apiferry from the code. A cell is "y" (yes), "n" (no), or a short badge such as
# "Paid" or "Limited"; "|text" adds a few words under it. A badge cell points at the row's note.
# Where another app does better, the table says so.
CHECKED = "December 2026"
FC_APPS = ["Apiferry", "Postman", "Insomnia", "Yaak"]
P_PRICE, P_PLANS = "https://www.postman.com/pricing/", "https://learning.postman.com/docs/billing/about-plans"
I_PRICE, Y_PRICE = "https://insomnia.rest/pricing", "https://yaak.app/pricing"
I_STORE, Y_GIT = "https://developer.konghq.com/insomnia/storage/", "https://yaak.app/docs/collaboration/local-directory-git-sync"
CODE = "[[REPO]]/blob/main/"
FUS = ' class="us"'


def src(*links):
    return " Sources: " + ", ".join(f'<a href="{u}" rel="noopener">{t}</a>' for t, u in links) + "."


# (id, label, [Apiferry, Postman, Insomnia, Yaak], note, on the home page?)
FEATURES = [
    ("Price &amp; licence", [
        ("free-teams", "Free for a whole team", ["y|unlimited users", "Paid|from $19/user/mo", "Limited", "Paid|for work use"],
         "Apiferry: no plans or seats, every feature for any number of people. Postman: the Free plan is one user and can't create a team (since March 2026); Team is $19 per user per month, billed yearly. Insomnia: the free Essentials plan has unlimited cloud projects, but Git Sync is for up to 3 users and roles need Pro ($12 per user per month). Yaak: free for personal use; work use needs a licence ($149 per user per year for Business)."
         + src(("Postman plans", P_PLANS), ("Postman pricing", P_PRICE), ("Insomnia pricing", I_PRICE), ("Yaak pricing", Y_PRICE)), True),
        ("open-source", "Open source", ["y|MIT", "n", "y|Apache 2.0", "y|MIT"],
         "Postman's app is proprietary (its Newman CLI and runtime library are open source). Yaak's source is MIT; the paid licence covers the prebuilt app."
         + src(("Apiferry LICENSE", "[[REPO]]/blob/main/LICENSE"), ("Kong/insomnia", "https://github.com/Kong/insomnia"), ("mountain-loop/yaak", "https://github.com/mountain-loop/yaak")), True),
        ("self-host", "Self-host the team server", ["y", "n", "Via Git", "Via Git"],
         "Apiferry's team server is one program you run yourself (Linux, macOS, Windows or Docker). Postman has no self-hosted sync server. Insomnia and Yaak have no sync server to host, but can share through a Git repository you control."
         + src(("Apiferry self-hosting", CODE + "docs/self-hosting.md"), ("Postman pricing", P_PRICE), ("Insomnia storage", I_STORE), ("Yaak Git sync", Y_GIT)), True),
        ("offline", "Works offline, no account", ["y", "Limited", "y", "y"],
         "Apiferry: pick <b>This computer</b> and the built-in server runs inside the app (crates/native/src/local.rs). Postman without signing in is the lightweight API Client: it sends requests but can't save collections or use environments. Insomnia: the local Scratch Pad and Local Vault. Yaak: no account needed."
         + src(("Postman API Client", "https://learning.postman.com/docs/getting-started/basics/using-api-client/"), ("Insomnia storage", I_STORE), ("Yaak privacy", "https://yaak.app/docs/getting-started/security-and-privacy")), True),
    ]),
    ("Footprint", [
        ("native", "Native app: no Electron, no WebView", ["y|Rust + egui", "n|Electron", "n|Electron", "Partial|Tauri, system WebView"],
         "Apiferry draws its window in Rust with egui: no web engine. Postman and Insomnia ship Electron (their own Chromium and Node.js); Postman's docs don't name it, its installed app does. Yaak is Tauri: a Rust backend with a React UI in the system's web engine."
         + src(("Kong/insomnia", "https://github.com/Kong/insomnia"), ("mountain-loop/yaak", "https://github.com/mountain-loop/yaak"), ("our method", "benchmarks.html#race")), True),
        ("weight", "Memory at idle · time to ready", ["@idle", "@idle", "@idle", "@idle"],
         "Measured on one PC with one script; lower is better. A dash means that app isn't measured yet. Every number, the machine and the method are on the <a href=\"benchmarks.html\">benchmarks page</a>.", True),
    ]),
    ("Requests", [
        ("rest", "REST / HTTP", ["y", "y", "y", "y"], "", False),
        ("graphql", "GraphQL", ["y", "y", "y", "y"], src(("Apiferry protocols", CODE + "docs/protocols.md"), ("Postman API Client", "https://learning.postman.com/docs/getting-started/basics/using-api-client/"), ("insomnia.rest", "https://insomnia.rest/"), ("Yaak docs", "https://yaak.app/docs")).strip(), False),
        ("grpc", "gRPC", ["y", "y", "y", "y"], src(("Apiferry protocols", CODE + "docs/protocols.md"), ("Postman API Client", "https://learning.postman.com/docs/getting-started/basics/using-api-client/"), ("insomnia.rest", "https://insomnia.rest/"), ("Yaak docs", "https://yaak.app/docs")).strip(), False),
        ("websocket", "WebSocket", ["y", "y", "y", "y"], src(("Apiferry protocols", CODE + "docs/protocols.md"), ("Postman API Client", "https://learning.postman.com/docs/getting-started/basics/using-api-client/"), ("insomnia.rest", "https://insomnia.rest/"), ("Yaak docs", "https://yaak.app/docs")).strip(), False),
        ("socketio", "Socket.IO", ["y", "y", "y", "n"],
         "Yaak's docs list HTTP, GraphQL, gRPC, WebSocket and SSE, not Socket.IO or MQTT. Insomnia's home page lists Socket.IO."
         + src(("Apiferry protocols", CODE + "docs/protocols.md"), ("Postman API Client", "https://learning.postman.com/docs/getting-started/basics/using-api-client/"), ("insomnia.rest", "https://insomnia.rest/"), ("Yaak docs", "https://yaak.app/docs")), False),
        ("mqtt", "MQTT", ["y", "y", "n", "n"],
         "MQTT is an open feature request for Insomnia (GitHub issue #2731)."
         + src(("Apiferry protocols", CODE + "docs/protocols.md"), ("Postman API Client", "https://learning.postman.com/docs/getting-started/basics/using-api-client/"), ("Insomnia #2731", "https://github.com/Kong/insomnia/issues/2731"), ("Yaak docs", "https://yaak.app/docs")), False),
        ("sse", "Server-Sent Events", ["y", "y", "y", "y"],
         src(("Apiferry sse.rs", CODE + "crates/native/src/proto/sse.rs"), ("Postman blog", "https://blog.postman.com/support-for-server-sent-events/"), ("insomnia.rest", "https://insomnia.rest/"), ("Yaak docs", "https://yaak.app/docs")).strip(), False),
    ]),
    ("Scripts &amp; runs", [
        ("pm-scripts", "Postman <code>pm.*</code> scripts and tests", ["y", "y", "Partial|own insomnia.* API", "n"],
         "Apiferry runs pre-request and test scripts with <code>pm.test</code>, <code>pm.expect</code>, <code>pm.sendRequest</code> and variables, sandboxed in QuickJS. Insomnia has its own Postman-like <code>insomnia.*</code> scripting; it says scripts imported from Postman should work. Yaak has no request scripting (template functions and plugins instead)."
         + src(("Apiferry scripting", CODE + "docs/scripting.md"), ("Insomnia scripts", "https://developer.konghq.com/insomnia/scripts/"), ("Yaak scripting", "https://yaak.app/docs/templating/pre-post-request-scripting")), True),
        ("runner", "Collection runner with CSV/JSON data", ["y", "y", "y", "n"],
         "Postman: collection runs are unlimited on all plans. Insomnia: unlimited runner; data files confirmed in its <code>inso</code> CLI. Yaak sends a folder's requests together or from its CLI, without data files."
         + src(("Apiferry datafile.rs", CODE + "crates/core/src/datafile.rs"), ("Postman plans", P_PLANS), ("inso run collection", "https://developer.konghq.com/inso-cli/reference/run_collection/"), ("Yaak runs", "https://yaak.app/docs/advanced/running-multiple-requests")), False),
    ]),
    ("Team", [
        ("sync", "Real-time team sync", ["y|free", "Paid", "Partial", "n|Git"],
         "Apiferry: every save reaches teammates over a live connection, and a stale save is refused, never overwritten (crates/server/src/ws.rs). Postman: shared workspaces need a paid plan. Insomnia: Cloud Sync works with commits, push and pull. Yaak: files in a folder you sync with Git or Dropbox."
         + src(("Postman Free and Solo", "https://learning.postman.com/docs/administration/free-and-solo"), ("Insomnia storage", I_STORE), ("Yaak Git sync", Y_GIT)), True),
        ("roles", "Roles &amp; permissions", ["y|free", "Paid", "Paid", "n"],
         "Apiferry: team and workspace roles, private workspaces and per-collection Editor or Viewer (crates/server/src/roles.rs). Postman: workspace roles from Team. Insomnia: access control with Pro."
         + src(("Postman pricing", P_PRICE), ("Insomnia RBAC", "https://developer.konghq.com/insomnia/rbac/")), True),
        ("comments", "Comments on requests", ["y", "Paid", "n", "n"],
         "Postman lists commenting on Free, but Free has no shared workspace to comment in. We found no comments in Insomnia's or Yaak's docs."
         + src(("Apiferry comments.rs", CODE + "crates/server/src/comments.rs"), ("Postman pricing", P_PRICE)), False),
        ("history", "Version history &amp; restore", ["y", "y", "y|commits", "y|Git"],
         "How long Postman keeps history depends on the plan (collection recovery is 90 days on Team)."
         + src(("Apiferry history.rs", CODE + "crates/server/src/history.rs"), ("Postman changelog", "https://learning.postman.com/docs/collaborating-in-postman/using-workspaces/changelog-and-restoring-collections/"), ("Insomnia storage", I_STORE), ("Yaak Git sync", Y_GIT)), False),
        ("fork", "Fork &amp; merge", ["y", "y", "y|branches", "Via Git"],
         src(("Apiferry fork.rs", CODE + "crates/server/src/fork.rs"), ("Postman pull requests", "https://learning.postman.com/docs/collaborating-in-postman/using-version-control/creating-pull-requests/"), ("Insomnia storage", I_STORE), ("Yaak Git sync", Y_GIT)).strip(), False),
        ("chat", "Team chat inside the app", ["y|channels, DMs, request cards", "n", "n", "n"],
         "Apiferry: channels and direct messages per workspace, @mentions, and a request, collection or environment attached as a card that opens it (crates/server/src/chat.rs). Viewers can chat too. We found no built-in team chat in Postman's, Insomnia's or Yaak's docs; Postman has comments on requests."
         + src(("Apiferry teams", CODE + "docs/teams.md")), True),
    ]),
    ("Tools", [
        ("mocks", "Mock servers", ["y", "y", "y", "n"],
         "Postman: mock usage is unlimited on all plans. Insomnia: cloud mocks (1,000 requests a month free) or self-hosted."
         + src(("Apiferry mock.rs", CODE + "crates/server/src/mock.rs"), ("Postman plans", P_PLANS), ("Insomnia mocks", "https://developer.konghq.com/insomnia/mock-servers/")), False),
        ("monitors", "Scheduled runs (monitors)", ["y", "Limited", "n", "n"],
         "Apiferry: your server runs a collection every 5 minutes to daily (crates/server/src/monitors.rs). Postman: 1,000 monitor requests a month on Free. Insomnia and Yaak: run from CI with their CLIs instead."
         + src(("Postman pricing", P_PRICE), ("Insomnia pricing", I_PRICE)), False),
        ("docs", "Publish API documentation", ["y", "y", "n", "n"],
         "Postman's published docs carry its branding on Free. Not in Insomnia's or Yaak's docs."
         + src(("Apiferry share.rs", CODE + "crates/server/src/share.rs"), ("Postman pricing", P_PRICE)), False),
        ("snippets", "Code snippets", ["y", "y", "y", "y"],
         "Yaak: Copy as cURL built in, 21 languages with the HTTP Snippet plugin."
         + src(("Apiferry codegen.rs", CODE + "crates/native/src/codegen.rs"), ("Insomnia requests", "https://developer.konghq.com/insomnia/requests/"), ("Yaak snippets", "https://yaak.app/docs/advanced/code-snippets")), False),
        ("cookies", "Cookie manager", ["y", "y", "y", "y"],
         src(("Apiferry cookiejar.rs", CODE + "crates/native/src/cookiejar.rs"), ("Insomnia data security", "https://developer.konghq.com/insomnia/data-security/"), ("Yaak cookies", "https://yaak.app/docs/authentication/cookies")).strip(), False),
        ("oauth", "OAuth 2.0 token helper", ["y", "y", "y", "y"],
         src(("Apiferry oauth.rs", CODE + "crates/native/src/oauth.rs"), ("Insomnia auth", "https://developer.konghq.com/insomnia/request-authentication/"), ("Yaak OAuth 2.0", "https://yaak.app/docs/authentication/oauth2")).strip(), False),
        ("secrets", "Environments &amp; secrets", ["y", "y", "y", "y"],
         "All four have environments with secret values hidden on screen. A local vault of secrets that never syncs: Postman Vault (Local Vault on Free), Insomnia's vault key and private sub-environments, Yaak's encrypted secrets in the OS keychain. Apiferry's <code>pm.vault</code> store is in its web app; in the desktop app, globals stay on the device."
         + src(("Postman variables", "https://learning.postman.com/docs/sending-requests/variables/variables/"), ("Insomnia environments", "https://developer.konghq.com/insomnia/environments/"), ("Yaak secrets", "https://yaak.app/docs/collaboration/secrets-encryption")), False),
        ("private-fields", "Keep chosen request fields only on this device", ["y|body, headers, params, auth", "Partial|variables only", "Partial|variables only", "Partial|variables only"],
         "Apiferry: lock a request's body, single header or parameter values, or its auth; the value stays on your computer, is never sent to the server, and teammates see \"Kept private by\" instead (crates/core/src/private.rs). The others keep variables private (Postman local values and Vault, Insomnia private sub-environments, Yaak encrypted secrets), not individual request fields."
         + src(("Apiferry teams", CODE + "docs/teams.md"), ("Postman variables", "https://learning.postman.com/docs/sending-requests/variables/variables/"), ("Insomnia environments", "https://developer.konghq.com/insomnia/environments/"), ("Yaak secrets", "https://yaak.app/docs/collaboration/secrets-encryption")), False),
    ]),
    ("Import", [
        ("imp-postman", "Postman &amp; Insomnia exports", ["y", "y", "y", "y"],
         src(("Apiferry importers", CODE + "crates/core/src/import/mod.rs"), ("Postman import", "https://learning.postman.com/docs/getting-started/importing-and-exporting/importing-data/"), ("Insomnia import", "https://developer.konghq.com/insomnia/import-export/"), ("Yaak import", "https://yaak.app/docs/collaboration/import-and-export-data")).strip(), False),
        ("imp-openapi", "OpenAPI / Swagger and cURL", ["y", "y", "y", "y"],
         src(("Apiferry importers", CODE + "crates/core/src/import/mod.rs"), ("Postman import", "https://learning.postman.com/docs/getting-started/importing-and-exporting/importing-data/"), ("Insomnia import", "https://developer.konghq.com/insomnia/import-export/"), ("Yaak import", "https://yaak.app/docs/collaboration/import-and-export-data")).strip(), False),
        ("imp-har", "HAR files", ["y", "y", "y", "n"],
         "No HAR importer in Yaak's docs or plugins."
         + src(("Postman blog", "https://blog.postman.com/postman-now-supports-importing-har-files/"), ("Insomnia import", "https://developer.konghq.com/insomnia/import-export/"), ("Yaak import", "https://yaak.app/docs/collaboration/import-and-export-data")), False),
    ]),
    ("AI &amp; extensions", [
        ("mcp-server", "MCP server for AI assistants", ["y|built in", "y|needs an account", "n", "Plugin"],
         "Lets Claude and other assistants read and send your requests. Apiferry's is part of its server, with the user's own permissions (crates/server/src/mcp.rs). Insomnia documents none; Yaak has an MCP server plugin."
         + src(("Apiferry MCP", CODE + "docs/mcp.md"), ("Postman MCP server", "https://learning.postman.com/docs/reference/postman-api/postman-mcp-server/overview"), ("Yaak MCP", "https://yaak.app/docs/getting-started/mcp-server")), True),
        ("mcp-client", "Test MCP servers (MCP client)", ["n", "y", "y", "n"],
         "Postman and Insomnia can connect to an MCP server and call its tools. Apiferry can't yet."
         + src(("Postman MCP requests", "https://learning.postman.com/docs/use/send-requests/protocols/mcp-requests/overview"), ("Insomnia MCP clients", "https://developer.konghq.com/insomnia/mcp-clients-in-insomnia/")), False),
        ("plugins", "Plugins", ["n", "n|integrations", "y", "y"],
         "Insomnia and Yaak have plugin systems with public directories. Postman has integrations with other services rather than app plugins. Apiferry has neither."
         + src(("Insomnia plugins", "https://developer.konghq.com/insomnia/plugins/"), ("Yaak plugins", "https://yaak.app/docs/plugin-development/plugins-quick-start")), False),
    ]),
]

YES = '<svg class="ic y" viewBox="0 0 16 16" width="16" height="16" role="img" aria-label="Yes"><path d="M3 8.5 6.5 12 13 4.5"/></svg>'
NO = '<svg class="ic n" viewBox="0 0 16 16" width="16" height="16" role="img" aria-label="No"><path d="M4.5 4.5l7 7M11.5 4.5l-7 7"/></svg>'


def fcell(spec, app, mark):
    """One cell: a check, a cross or a small badge, and maybe a few words under it."""
    if spec == "@idle":  # measured numbers from data.js (a dash until an app is measured)
        a = "" if app == "Apiferry" else app
        return f'<span class="num"><span data-v="idle:{a}:0">—</span> MB · <span data-v="ready:{a}:1">—</span> s</span>'
    kind, _, words = spec.partition("|")
    words = f"<small>{words}</small>" if words else ""
    if kind == "y":
        return YES + words
    if kind == "n":
        return NO + words
    return f'<span class="bdg">{kind}</span>{mark}{words}'


def feature_table(compact=False):
    """The comparison table. compact: only the home page's rows, notes linking to compare.html."""
    at = "compare.html" if compact else ""
    n, notes, body = 0, [], ""
    for group, rows in FEATURES:
        rows = [r for r in rows if r[4] or not compact]
        if not rows:
            continue
        body += f'<tr class="grp"><th colspan="5" scope="colgroup">{group}</th></tr>'
        for rid, label, cells, note, _ in rows:
            mark = ""
            if note:
                n += 1
                notes.append((rid, note))
                mark = f'<sup><a href="{at}#n-{rid}" aria-label="Note {n}">{n}</a></sup>'
            rid_ = "" if compact else f' id="f-{rid}"'
            body += (f'<tr{rid_}><th scope="row">{label}{mark}</th>'
                     + "".join(f'<td{FUS if app == "Apiferry" else ""}>{fcell(c, app, mark)}</td>' for app, c in zip(FC_APPS, cells)) + "</tr>")
    head_ = "<thead><tr><td></td>" + "".join(f'<th scope="col"{FUS if a == "Apiferry" else ""}>{a}</th>' for a in FC_APPS) + "</tr></thead>"
    table = (f'<div class="scroll fcmp-w rv" tabindex="0" role="region" aria-label="Feature comparison: Apiferry, Postman, Insomnia and Yaak">'
             f'<table class="cmp fcmp">{head_}<tbody>{body}</tbody></table></div>')
    key = (f'<p class="fkey small">{YES} yes · {NO} no · <span class="bdg">Paid</span> needs a paid plan or licence · '
           f'<span class="bdg">Limited</span> with limits · a small number opens the row\'s notes and sources. Checked against each app\'s own docs and pricing, {CHECKED}.</p>')
    if compact:
        return table + key
    lst = "".join(f'<li id="n-{rid}"><a class="back" href="#f-{rid}" aria-label="Back to the row">↑</a> {note}</li>' for rid, note in notes)
    return table + key + f'<ol class="fnotes small">{lst}</ol>'


FC_HOME = ('''
  <section id="compare">
    ''' + head("feature by feature", 'What each app <span class="grad">can do.</span>', "The rows that decide most switches. Where another app does better, the table says so.") + '''
    ''' + feature_table(compact=True) + '''
    <p class="rv center"><a class="btn" href="compare.html">See the full comparison: ''' + str(sum(len(r) for _, r in FEATURES)) + ''' features →</a></p>
  </section>''')


# ------------------------------------------------------------------ index
page("index.html", "Apiferry — open-source Postman alternative, written in Rust",
     "Apiferry is a free, open-source, self-hosted Postman alternative written in Rust: a native desktop app (no Electron, no WebView), a team server with a web UI, Postman-style collections, scripts and shortcuts.",
     '''
  <header class="hero3" data-anim>
    <a class="pill" href="why-rust.html">''' + LED + '''<b>Native Rust</b><span>no Electron · no WebView · no garbage collector</span><em>Why it matters →</em></a>
    <h1>The API client you already know.<br><span class="grad">Rewritten in Rust.</span></h1>
    <p class="lead">Postman's layout, shortcuts and <code>pm.*</code> scripts, in a <b><span data-v="disk::0">—</span> MB</b> app that starts before you finish blinking. Same habits. A fraction of the weight.</p>
    <div class="cta"><a class="btn primary big" id="dl-main" href="install.html">Download free</a><a class="btn big" href="#bench">See the numbers ↓</a></div>
    <p class="small">Free and open source · MIT · Windows, macOS and Linux · <a href="install.html">Self-host it for your team</a></p>
    <p class="knowit">Already use Postman? <b>There is nothing to learn.</b> Import your collections and keep working.</p>
  </header>

  <section id="bench" class="first">
    ''' + board() + '''
    <p class="small machine rv" data-machine>—</p>
  </section>

  <section id="how">
    ''' + head("how it fits together", 'One Rust core. <span class="grad">Everything plugged in.</span>') + '''
    ''' + flow() + '''
  </section>

  <section id="demo">
    ''' + head("watch it work", 'Same request. Same answer. <span class="grad">A fraction of the weight.</span>') + '''
    ''' + demo() + '''
  </section>

  <section id="race">
    ''' + head("live replay · real timings", 'Cold start, same PC, <span class="grad">side by side.</span>', "Launch until the app is up and has settled, replayed at real speed. Median of three launches each.") + '''
    ''' + race("time until the app is ready to use") + '''
  </section>

  <section>
    ''' + head("why it's this light", 'Rust all the way down. <span class="grad">No browser inside.</span>', "Postman and Insomnia ship a private copy of Chromium and Node.js in every install. Tauri apps such as Yaak borrow the web engine your system already has. The Apiferry desktop app has no web engine at all: its window is drawn natively in Rust (egui), in one process that frees memory the moment it is done with it.") + '''
    <div class="stacks">
      ''' + stack(False, "Postman &amp; Insomnia (Electron)", [("Private copy of Chromium", "in every install"), ("Node.js runtime", "GC heap per process"), ("Large JavaScript UI", "parsed on every start")], "<span>bundled browser</span><span>garbage collector</span>") + '''
      ''' + stack(False, "Yaak (Tauri)", [("System web engine (WebView)", "WebKitGTK, WebView2 or WebKit"), ("Rust backend", "no GC on the Rust side"), ("React UI", "JavaScript, GC heap in the WebView")], "<span>no bundled browser</span><span>a web engine still runs</span>", "WEBVIEW") + '''
      ''' + stack(True, "Apiferry desktop (native Rust)", [("Window drawn with egui", "GPU, no HTML, no WebView"), ("Rust all the way, no GC", "memory freed instantly"), ("One process, one file", "server built in for This computer")], "<span>no web engine</span><span>no garbage collector</span>") + '''
    </div>
    <p class="rv after small">In a browser, the same team server serves a web UI (Rust compiled to WebAssembly), so teammates can also work without installing anything. <a href="why-rust.html">Why Rust makes the difference →</a></p>
  </section>

  <section>
    ''' + head('"Postman already does all this. Why switch?"', 'Same habits. <span class="grad">None of the weight.</span>') + '''
    <div class="reasons">
      <div class="reason rv"><p class="big grad">∞</p><h3>Your whole team, free</h3><p>Unlimited members, teams and workspaces on your own server. No seats, no plans, no vendor cloud.</p></div>
      <div class="reason rv"><p class="big grad">0</p><h3>Things to relearn</h3><p>A Postman-style layout with the same names and shortcuts. Export from Postman, drop the file in, carry on.</p></div>
      <div class="reason rv"><p class="big grad">100%</p><h3>Your data stays in your network</h3><p>Collections, tokens and keys live on your own server. Works on an office LAN with no internet at all.</p></div>
      <div class="reason rv"><p class="big grad">MIT</p><h3>No lock-in, no tracking</h3><p>Open source, no telemetry. Your collections export to Postman's format any time.</p></div>
    </div>
  </section>
'''+ FC_HOME + '''

  <section id="features">
    ''' + head("everything you use daily", 'Your habits, <span class="grad">minus the busywork.</span>') + '''
    <p class="reqs rv" aria-hidden="true" data-anim><span style="--i:0"><b class="m get">GET</b>{{base_url}}/users<i class="wire"></i><em class="st">200</em></span><span style="--i:1"><b class="m post">POST</b>{{base_url}}/login<i class="wire"></i><em class="st">200</em></span><span style="--i:2"><b class="m put">PUT</b>{{base_url}}/users/{{id}}<i class="wire"></i><em class="st">200</em></span><span style="--i:3"><b class="m del">DELETE</b>{{base_url}}/users/{{id}}<i class="wire"></i><em class="st">204</em></span></p>
    <div class="features">
      <div class="feature rv"><h3>Click a value → it's a variable</h3><p>Click the token in a login response and it lands in your environment, refreshed on every send.</p></div>
      <div class="feature rv"><h3>Import from any link</h3><p>Swagger UI, Redoc or a raw spec. OpenAPI, Postman, Insomnia, Hoppscotch, HAR, cURL. You get folders, auth and a quick security check.</p></div>
      <div class="feature rv"><h3>Collections &amp; folders</h3><p>Drag and drop anywhere. Auth inherits from parents. <kbd>Ctrl</kbd>+<kbd>S</kbd>, <kbd>Ctrl</kbd>+<kbd>Enter</kbd>, <kbd>Ctrl</kbd>+<kbd>L</kbd>. Paste cURL into the URL bar.</p></div>
      <div class="feature rv"><h3>Random test data</h3><p><code>{{$randomFirstName}}</code>, <code>{{$randomEmail}}</code>, <code>{{$guid}}</code> and more, with a picker.</p></div>
      <div class="feature rv"><h3>Instant team sync</h3><p>Saves reach teammates in milliseconds. Conflicts are caught, never silently overwritten.</p></div>
      <div class="feature rv"><h3>Teams &amp; workspaces</h3><p>Organised like Postman: create a team, give it as many workspaces as it needs, keep some private to chosen people. Add a teammate by typing their email.</p></div>
      <div class="feature rv"><h3>Tell the team what changed</h3><p>Changed <code>/login</code>? Click <b>Notify team</b> on the request. Teammates get a notification and open it in one click. No separate chat channel needed.</p></div>
      <div class="feature rv"><h3>Autosave, if you want it</h3><p>Off by default, like Postman. Switch it on, pick the delay, and it still never overwrites a teammate's newer version.</p></div>
      <div class="feature rv"><h3>Built for AI</h3><p>A built-in MCP server lets your AI tool (Claude, Gemini CLI, Codex, Cursor, VS Code and others) read, document, import and send your requests, and tell the team what it changed. <a href="ai.html">How to connect your AI tool →</a></p></div>
    </div>
  </section>
''' + MORE + GET.replace('<div class="setup">', GET_HOME_DL + '<div class="setup">', 1))

# ------------------------------------------------------------------ benchmarks
page("benchmarks.html", "API client benchmarks: Apiferry vs Postman, Insomnia and Yaak",
     "Startup time, idle memory, idle CPU and install size of Apiferry, Postman, Insomnia and Yaak, measured on the same PC with a script you can rerun.",
     '''
  <header class="page-hero">
    <p class="eyebrow">benchmarks</p>
    <h1>Measured, not <span class="grad">marketed.</span></h1>
    <p class="lead">Same machine, same day, fresh profiles, nothing else open. Every number comes from <a href="[[REPO]]/blob/main/scripts/bench-desktop.py">a script in the repository</a> that you can run yourself.</p>
    <p class="small machine" data-machine>—</p>
  </header>
  <section class="first">
    ''' + head("every metric, same PC") + '''
    ''' + charts(["disk", "download", "idle", "peak", "cpu", "ready", "procs"]) + '''
  </section>
  <section id="race">
    ''' + head("cold start", 'Cold start, <span class="grad">replayed.</span>') + '''
    ''' + race("launch → ready") + '''
  </section>
  <section>
    ''' + head("raw table", "All results") + '''
    ''' + results_table() + '''
  </section>
  <section data-need="breakdown">
    ''' + head("memory breakdown", 'Where Apiferry\'s memory <span class="grad">actually goes</span>', "Idle memory split by part, as measured (MB, PSS).") + '''
    ''' + breakdown() + '''
  </section>
  <section>
    ''' + head("scripts/bench.py", "The team server", "Measured with <code>scripts/bench.py</code>.") + '''
    ''' + stats() + '''
  </section>
  <section>
    ''' + head("method", "Method") + '''
    <div class="card rv">
      <ul class="pts">
        <li><b>Ready</b>: launch until a window exists and the app's whole process tree has settled (under 10% of one core, averaged over 1.5 s). Electron apps never go fully silent, so "settled" is the fair bar.</li>
        <li><b>Idle memory</b>: PSS of every process in the app's tree after 30 s idle. PSS splits shared pages fairly, so shared libraries aren't double-counted.</li>
        <li><b>Idle CPU</b>: CPU time used by the whole tree over 15 s with the window open and untouched.</li>
        <li>Two passes: memory from the first (30 s idle); first window, ready and idle CPU from a second pass on a quiet machine (15 s idle), because background load slowed some first-pass launches. Raw numbers for every run are in <a href="[[REPO]]/tree/main/bench"><code>bench/</code></a>.</li>
        <li><b>Install size</b>: the installed app folder or program file. Apiferry's desktop app is one native program: no web engine is bundled or borrowed. Yaak, a Tauri app, uses the web engine that ships with the OS, which isn't counted in its size.</li>
        <li>Fresh profiles, signed out. The Electron apps (Postman, Insomnia) ran straight from their install folders with <code>--no-sandbox --ozone-platform=x11</code> so the script could see their windows. Yaak and Apiferry ran as installed, with no flags.</li>
      </ul>
      <pre class="code" tabindex="0">python3 scripts/bench-desktop.py Postman  /snap/postman/current/usr/share/postman/postman --no-sandbox --ozone-platform=x11
python3 scripts/bench-desktop.py Insomnia ./squashfs-root/insomnia --no-sandbox --ozone-platform=x11
python3 scripts/bench-desktop.py Apiferry ~/.local/bin/apiferry</pre>
    </div>
  </section>
''' + MORE)

# ------------------------------------------------------------------ compare (features, check marks)
CMP_FAQ = [
    ("Which is the best free Postman alternative for a team?",
     "If you want live sync, roles and unlimited users without per-seat pricing, a self-hosted server like Apiferry's fits. Insomnia's free Essentials plan also shares through its cloud, with Git Sync for up to 3 users. Yaak shares through Git and needs a licence for work use."),
    ("Does Insomnia or Yaak run Postman scripts?",
     "Insomnia has its own Postman-like insomnia.* scripting and says scripts imported from Postman should work. Yaak has no request scripting. Apiferry runs Postman's pm.* pre-request and test scripts."),
    ("What does Postman do that Apiferry doesn't?",
     "Postman can act as an MCP client to test MCP servers, has Flows, the public API Network, cloud-hosted monitors, many integrations and vendor support. Insomnia and Yaak have plugin systems, which Apiferry doesn't."),
]
page("compare.html", "Postman vs Insomnia vs Yaak vs Apiferry: feature comparison",
     f"Postman alternative comparison, feature by feature: Postman, Insomnia, Yaak and Apiferry on price, open source, self-hosting, protocols, pm.* scripts, team sync, mock servers, monitors and MCP. Sources for every row, checked {CHECKED}.",
     '''
  <header class="page-hero">
    <p class="eyebrow">feature comparison</p>
    <h1>Postman vs Insomnia vs Yaak vs Apiferry, <span class="grad">feature by feature.</span></h1>
    <p class="lead">What each API client can do, with a check mark, a cross, or the catch. Competitors are checked against their own docs and pricing pages; Apiferry against its code. Each numbered note lists its sources.</p>
    <div class="toc"><a href="#table">The table</a><a href="#short">In short</a><a href="#notes">Notes &amp; sources</a><a href="benchmarks.html">Benchmarks →</a></div>
  </header>
  <section id="short" class="first">
    ''' + head("in short", "Where each one is ahead") + '''
    <div class="features">
      <div class="feature rv"><h3>Apiferry</h3><p>Free for a whole team on your own server, with live sync, roles, comments, mock servers, monitors and published docs. Runs <code>pm.*</code> scripts. Native Rust, no web engine.</p></div>
      <div class="feature rv"><h3>Postman</h3><p>The most complete platform: an MCP client, Flows, the API Network, cloud monitors and many integrations. Teams need a paid plan.</p></div>
      <div class="feature rv"><h3>Insomnia</h3><p>Open source, with plugins, an MCP client, a design-first OpenAPI editor and Git Sync. Roles need Pro.</p></div>
      <div class="feature rv"><h3>Yaak</h3><p>Fast and tidy, with plugins and files that live in Git. No scripting, and a licence is needed for work use.</p></div>
    </div>
  </section>
  <section id="table">
    ''' + head("the full table", "Every feature, four apps", "Scroll sideways on a small screen; the feature names stay put.") + '''
    ''' + feature_table().replace('<ol class="fnotes', '<h2 id="notes" class="fn-h">Notes &amp; sources</h2><ol class="fnotes', 1) + '''
  </section>
  <section>
    ''' + head("questions", "Questions people ask") + '''
    <div class="faq rv">''' + "".join(f"<details><summary>{q}</summary><p>{a}</p></details>" for q, a in CMP_FAQ) + '''</div>
    <p class="small rv">Side by side with one app: <a href="vs-postman.html">Apiferry vs Postman</a> · <a href="vs-insomnia.html">Apiferry vs Insomnia</a> · <a href="blog/postman-vs-insomnia-vs-yaak.html">the comparison guide, with measurements</a></p>
  </section>
''' + MORE + GET, ld=[
    {"@context": "https://schema.org", "@type": "WebPage", "name": "Postman vs Insomnia vs Yaak vs Apiferry: feature comparison",
     "url": url_of("compare.html"), "dateModified": UPDATED, "inLanguage": "en",
     "about": [{"@type": "SoftwareApplication", "name": n, "applicationCategory": "DeveloperApplication"} for n in FC_APPS]},
    {"@context": "https://schema.org", "@type": "BreadcrumbList", "itemListElement": [
        {"@type": "ListItem", "position": 1, "name": "Apiferry", "item": SITE_URL},
        {"@type": "ListItem", "position": 2, "name": "Feature comparison", "item": url_of("compare.html")}]},
    {"@context": "https://schema.org", "@type": "FAQPage", "mainEntity": [
        {"@type": "Question", "name": q, "acceptedAnswer": {"@type": "Answer", "text": a}} for q, a in CMP_FAQ]}])

# ------------------------------------------------------------------ vs postman
page("vs-postman.html", "Apiferry vs Postman — an open-source Postman alternative",
     "Apiferry compared with Postman: install size, memory, idle CPU, where your data lives, and when Postman is still the better pick.",
     '''
  <header class="page-hero">
    <p class="eyebrow">the open-source Postman alternative</p>
    <h1>Everything you do in Postman daily. <span class="grad">Without the weight.</span></h1>
    <p class="lead">Apiferry is a Postman alternative with a Postman-style interface: the same kind of layout, the same names and shortcuts, and Postman's collection format, so your team switches without retraining. What changes: it's a fraction of the size, it lives on your server, and it's free for any team size.</p>
  </header>
  <div class="multis">
    ''' + multi("disk", "disk:Postman", "smaller on disk<br>" + v("disk") + " MB vs " + v("disk", "Postman") + " MB") + '''
    ''' + multi("memory", "idle:Postman", "less memory at idle<br>" + v("idle") + " MB vs " + v("idle", "Postman") + " MB") + '''
    ''' + multi("cpu", "cpu:Postman", "less CPU while idle<br>" + v("cpu", "", 1) + "% vs " + v("cpu", "Postman", 1) + "% of a core") + '''
    ''' + multi("startup", "ready:Postman", "faster to ready<br>" + v("ready", "", 1) + " s vs " + v("ready", "Postman", 1) + " s") + '''
  </div>
  <section>
    ''' + head('Apiferry <span data-v="version:Apiferry">—</span> vs Postman <span data-v="version:Postman">—</span>', "Side by side") + '''
    <div class="scroll rv" tabindex="0" role="region" aria-label="Apiferry and Postman side by side"><table class="cmp">
      <tr><td></td><th scope="col">Apiferry</th><th scope="col">Postman</th></tr>
      <tr><td class="k">Desktop app built with</td><td class="us">Native Rust (egui): no Electron, no WebView</td><td>Electron (bundled Chromium + Node.js)</td></tr>
      <tr><td class="k">Installed size</td><td class="us"><span data-v="disk::0">—</span> MB<span class="win" data-x="disk:Postman">—×</span></td><td><span data-v="disk:Postman:0">—</span> MB</td></tr>
      <tr><td class="k">Memory at idle</td><td class="us"><span data-v="idle::0">—</span> MB<span class="win" data-x="idle:Postman">—×</span></td><td><span data-v="idle:Postman:0">—</span> MB</td></tr>
      <tr><td class="k">Processes</td><td class="us"><span data-v="procs::0">—</span></td><td><span data-v="procs:Postman:0">—</span></td></tr>
      <tr><td class="k">Time to a usable window</td><td class="us"><span data-v="ready::1">—</span> s<span class="win" data-x="ready:Postman">—×</span></td><td><span data-v="ready:Postman:1">—</span> s</td></tr>
      <tr><td class="k">Account needed</td><td class="us">No. <b>This computer</b> works with no account; a team server uses its own accounts</td><td>A Postman account for collections, sync and teams</td></tr>
      <tr><td class="k">Where your collections live</td><td class="us">Your own server (or just your PC)</td><td>Postman's cloud, under a Postman account</td></tr>
      <tr><td class="k">Team size</td><td class="us">Unlimited, free</td><td>Free plan: one user; teams need a paid plan (since March 2026)</td></tr>
      <tr><td class="k">Source code</td><td class="us">Open source (MIT)</td><td>Proprietary</td></tr>
      <tr><td class="k">Save a token from a login response</td><td class="us">Click it. Or keep your <code>pm.environment.set</code> line</td><td>Write a post-response script</td></tr>
      <tr><td class="k">Import from a docs link</td><td class="us">Swagger UI / Redoc / raw spec URL, plus a security check</td><td>Spec URL import</td></tr>
      <tr><td class="k">AI assistants</td><td class="us">Built-in MCP server, works with any MCP tool</td><td>Postman's own AI features</td></tr>
      <tr><td class="k">Collections, folders, environments, shortcuts</td><td class="us">Same model, same names, Postman v2.1 import/export</td><td>The original</td></tr>
    </table></div>
  </section>
  <section>
    ''' + head("being honest", "When Postman is still the better pick") + '''
    <p class="honest rv">Being honest helps you choose. Apiferry runs <code>pm.*</code> pre-request and test scripts (<code>pm.test</code>, <code>pm.expect</code>, <code>pm.sendRequest</code>), a collection runner, mock servers and monitors on your own server. Postman still has more: Flows, the public API Network, hosted monitors that run from Postman's cloud, a long list of integrations, and vendor support with an SLA. If your team depends on those, stay. If you mostly build, send, test and share requests, you won't miss them.</p>
    <p class="small rv">With Insomnia and Yaak too, feature by feature: <a href="compare.html">the full comparison →</a></p>
  </section>
  <section>
    ''' + head("migration", "Switch in a minute") + '''
    <div class="card rv"><ol class="steps">
      <li>In Postman: collection ⋯ → <b>Export</b> (v2.1). Environments: ⋯ → Export. Or export a full data dump from Settings.</li>
      <li>In Apiferry: drop the files anywhere in the window. Folders, auth, variables and examples come across.</li>
      <li>Invite your team with a link. Done.</li>
    </ol><p class="small">Every detail, including globals and what doesn't come across: <a href="blog/migrate-from-postman.html">How to migrate from Postman, step by step →</a></p></div>
  </section>
''' + MORE + GET)

# ------------------------------------------------------------------ vs insomnia
page("vs-insomnia.html", "Apiferry vs Insomnia — two open-source clients, very different weights",
     "Apiferry compared with Insomnia: install size, memory, idle CPU and team sync.",
     '''
  <header class="page-hero">
    <p class="eyebrow">Apiferry vs Insomnia</p>
    <h1>Both open source. <span class="grad">One is <span data-x="disk:Insomnia">—×</span> smaller.</span></h1>
    <p class="lead">Insomnia is a good, open-source client, and it's built on Electron. Apiferry does the everyday work in a native Rust app with no web engine inside, and adds a self-hosted team server with a web UI for browsers.</p>
  </header>
  <div class="multis">
    ''' + multi("disk", "disk:Insomnia", "smaller on disk<br>" + v("disk") + " MB vs " + v("disk", "Insomnia") + " MB") + '''
    ''' + multi("download", "download:Insomnia", "smaller download<br>" + v("download") + " MB vs " + v("download", "Insomnia") + " MB") + '''
    ''' + multi("memory", "idle:Insomnia", "less memory at idle<br>" + v("idle") + " MB vs " + v("idle", "Insomnia") + " MB") + '''
    ''' + multi("cpu", "cpu:Insomnia", "less CPU while idle<br>" + v("cpu", "", 1) + "% vs " + v("cpu", "Insomnia", 1) + "% of a core") + '''
  </div>
  <section>
    ''' + head('Apiferry <span data-v="version:Apiferry">—</span> vs Insomnia <span data-v="version:Insomnia">—</span>', "Side by side") + '''
    <div class="scroll rv" tabindex="0" role="region" aria-label="Apiferry and Insomnia side by side"><table class="cmp">
      <tr><td></td><th scope="col">Apiferry</th><th scope="col">Insomnia</th></tr>
      <tr><td class="k">Desktop app built with</td><td class="us">Native Rust (egui): no Electron, no WebView</td><td>Electron (bundled Chromium + Node.js)</td></tr>
      <tr><td class="k">Installed size</td><td class="us"><span data-v="disk::0">—</span> MB<span class="win" data-x="disk:Insomnia">—×</span></td><td><span data-v="disk:Insomnia:0">—</span> MB</td></tr>
      <tr><td class="k">Memory at idle</td><td class="us"><span data-v="idle::0">—</span> MB<span class="win" data-x="idle:Insomnia">—×</span></td><td><span data-v="idle:Insomnia:0">—</span> MB</td></tr>
      <tr><td class="k">Peak memory while starting</td><td class="us"><span data-v="peak::0">—</span> MB<span class="win" data-x="peak:Insomnia">—×</span></td><td><span data-v="peak:Insomnia:0">—</span> MB</td></tr>
      <tr><td class="k">Processes</td><td class="us"><span data-v="procs::0">—</span></td><td><span data-v="procs:Insomnia:0">—</span></td></tr>
      <tr><td class="k">Team sync</td><td class="us">Your own server, live over WebSocket, unlimited members</td><td>Kong cloud sync, Git sync, or local only</td></tr>
      <tr><td class="k">Source code</td><td class="us">MIT</td><td>Open source (Apache 2.0)</td></tr>
      <tr><td class="k">Postman habits</td><td class="us">Postman layout, names and shortcuts; <code>pm.*.set</code> lines run</td><td>Its own layout and scripting</td></tr>
      <tr><td class="k">Import</td><td class="us">Insomnia v4 + v5, Postman, OpenAPI, Hoppscotch, HAR, cURL, docs links</td><td>Many formats</td></tr>
    </table></div>
  </section>
  <section>
    ''' + head("being honest", "When Insomnia is the better pick") + '''
    <p class="honest rv">Insomnia has a plugin ecosystem, a design-first OpenAPI editor with linting, and Git sync built in. If you need those, use it. Apiferry focuses on fast everyday REST, GraphQL, WebSocket and gRPC work for teams who keep their data on their own server, on hardware of any age.</p>
    <p class="small rv">With Postman and Yaak too, feature by feature: <a href="compare.html">the full comparison →</a></p>
  </section>
''' + MORE + GET)

# ------------------------------------------------------------------ why rust
page("why-rust.html", "Why Rust: how the Apiferry API client stays this light",
     "No Electron, no WebView, no garbage collector: the Apiferry desktop app is drawn natively in Rust with egui, and the team server is one Rust binary with SQLite inside.",
     '''
  <header class="page-hero">
    <p class="eyebrow">Rust, end to end</p>
    <h1>Fast isn't a feature we added. <span class="grad">It's what it's made of.</span></h1>
    <p class="lead">The desktop app, the server, the sync engine, the importers and the browser UI are all written in Rust. Here's what that buys you.</p>
  </header>
  <section class="first">
    ''' + head("what Rust buys you") + '''
    <div class="features">
      <div class="feature rv"><h3>No garbage collector</h3><p>Rust frees memory the moment it's no longer used. No GC heaps growing in the background, no pauses while you type.</p></div>
      <div class="feature rv"><h3>No web engine at all</h3><p>The desktop app draws its own window with egui, on the GPU: no Electron, no WebView, no HTML. Electron apps ship their own Chromium; Tauri apps borrow the system's web engine. Apiferry needs neither.</p></div>
      <div class="feature rv"><h3>Idle means idle</h3><p>The window repaints only on input, network events or a running animation. No timers, no polling, so it sits at 0% CPU while you read a response.</p></div>
      <div class="feature rv"><h3>A web UI for browsers too</h3><p>The team server also serves the interface as Rust compiled to WebAssembly (Leptos), <span data-r="wasmKB">—</span> KB compressed, so teammates can work from any browser.</p></div>
      <div class="feature rv"><h3>One file, server included</h3><p>The server, the web app and the database engine (SQLite) are one binary. No Node, no PostgreSQL, no Docker required. The desktop app carries the same server inside for <b>This computer</b>.</p></div>
      <div class="feature rv"><h3>Async all the way</h3><p>Tokio and Axum handle thousands of connections on a couple of threads. A save reaches teammates over WebSocket in milliseconds.</p></div>
      <div class="feature rv"><h3>Memory safe</h3><p>Whole classes of crashes and security bugs (use-after-free, data races) are ruled out by the compiler before the app ever runs.</p></div>
    </div>
  </section>
  <section>
    ''' + head("the stack", "What you're running") + '''
    <div class="stacks">
      ''' + stack(False, "Electron client", [("Bundled Chromium", "per app"), ("Node.js main process", "GC"), ("Renderer + GPU + utility processes", "GC each"), ("Large JS bundle", "parsed at start")], '<span>Postman: <span data-v="disk:Postman:0">—</span> MB · Insomnia: <span data-v="disk:Insomnia:0">—</span> MB on disk</span>') + '''
      ''' + stack(True, "Apiferry desktop", [("Native UI (egui)", "drawn on the GPU, no WebView"), ("Rust core: tokio, reqwest, rustls", "no GC"), ("pm.* scripts in QuickJS", "started only when a script runs"), ("Embedded server + SQLite", "for This computer")], '<span>Apiferry: <span data-v="disk::0">—</span> MB on disk</span>') + '''
    </div>
  </section>
  <section>
    ''' + head("crates/server/src/api.rs", "A taste of the code", "Saving a request: check the revision, write, broadcast. No framework magic.") + '''
    <div class="term hud rv"><div class="tbar">''' + LED + '''<b>crates/server/src/api.rs</b><span>update_item (trimmed)</span></div><pre class="code" tabindex="0"><span class="cm">// crates/server/src/api.rs: update_item (trimmed). A stale save is refused,
// never silently overwritten, and the change is pushed to everyone in the workspace.</span>
<span class="kw">if</span> !b.force &amp;&amp; b.base_rev.is_some_and(|r| r != cur.rev) {
    <span class="kw">return</span> <span class="ty">Err</span>(<span class="ty">ApiError</span>::conflict(json!(cur)));   <span class="cm">// "Use theirs / Keep mine"</span>
}
next.rev = cur.rev + <span class="st">1</span>;
db::save_item(&amp;c, &amp;next)?;
st.emit(<span class="ty">Event</span>::ItemUpserted { workspace_id, item: next.clone() });  <span class="cm">// WebSocket broadcast</span>
<span class="ty">Ok</span>(<span class="ty">Json</span>(next))</pre></div>
  </section>
  <section data-need="breakdown">
    ''' + head("memory breakdown", "Where the desktop memory goes", "Idle memory split by part, as measured (MB, PSS).") + '''
    ''' + breakdown() + '''
  </section>
''' + MORE + GET)

# ------------------------------------------------------------------ install
page("install.html", "Install Apiferry: desktop app for Windows, macOS, Linux and the team server",
     "Install the Apiferry Postman alternative: one-click downloads or a one-line installer for the native desktop app on Windows, macOS and Linux, and the self-hosted team server in one command or with Docker.",
     '''
  <header class="page-hero">
    <p class="eyebrow">install</p>
    <h1>Up and running in <span class="grad">two minutes.</span></h1>
    <p class="lead">Apiferry has two parts. The <b>desktop app</b> is what you work in: a native Rust program that also works on its own. The <b>team server</b> stores shared collections, syncs your team and serves the same app to browsers. Everything is free.</p>
    <div class="toc"><a href="#which">Which do I need?</a><a href="#client">1 · Desktop app</a><a href="#server">2 · Team server</a><a href="#update">Update &amp; uninstall</a><a href="connect.html">Connect to a server →</a></div>
  </header>

  <section id="which" class="first">
    ''' + head("before you start", "Which do I need?") + '''
    <div class="guide-grid">
      <div class="card rv"><h3>Just me</h3><p class="small">Install the <b>desktop app</b> and pick <b>This computer</b>. The server is built in: no account, no setup, nothing leaves your PC.</p></div>
      <div class="card rv"><h3>My team, office network</h3><p class="small">One person installs the <b>team server</b> on a PC or box everyone can reach. Everyone else installs the <b>desktop app</b> (or uses a browser) and connects to it.</p></div>
      <div class="card rv"><h3>My team, over the internet</h3><p class="small">Same as above, then put the server behind free HTTPS. See <a href="connect.html#internet">Connect → over the internet</a>.</p></div>
    </div>
    <p class="note rv"><b>My team already has a server.</b> Install the desktop app below, choose <b>Team server</b> and enter the address your admin gave you.</p>
  </section>

  <section id="client">
    ''' + head("step 1", 'Get the <span class="grad">desktop app</span>', "Native Rust: no Electron, no WebView, one program. Click your system to download it, or install it with one line.") + '''
    <div class="card rv">
      ''' + downloads() + '''
    </div>
    <div class="card rv gap" id="app-one-line">
      <h3>Or one line, with a menu entry and updates</h3>
      <p class="small">The installer picks the right file for your system, checks it against the release's <code>SHA256SUMS</code>, and installs it without admin rights. Run the same line again to update.</p>
      ''' + ostabs("app", [
         ("linux", "Linux", '''<pre class="cmd">curl -fsSL [[SITE_URL]]app.sh | sh</pre>
        <p class="small">Works on any distro. Installs <code>~/.local/bin/apiferry</code> with a menu entry and icon.</p>
        <dl class="paths small">
          <dt>Ubuntu, Mint, Debian</dt><dd>Or download the <code>.deb</code> and double-click it, or: <code>sudo apt install ./Apiferry-linux-x86_64.deb</code></dd>
          <dt>Fedora, Arch, others</dt><dd>Use the line above, or unpack the <code>.tar.gz</code> and run <code>./apiferry</code></dd>
        </dl>
        <p class="small muted">Needs a desktop session (X11 or Wayland), which every desktop Linux has.</p>'''),
         ("mac", "macOS", '''<pre class="cmd">curl -fsSL [[SITE_URL]]app.sh | sh</pre>
        <p class="small">Installs <code>Apiferry.app</code> into <code>/Applications</code>, for Apple Silicon or Intel.</p>
        <p class="small"><b>Using the .dmg instead?</b> Drag Apiferry to Applications. The first time, <b>right-click → Open</b> (the app isn't notarized yet). If macOS says it's damaged:</p>
        <pre class="cmd">xattr -dr com.apple.quarantine /Applications/Apiferry.app</pre>'''),
         ("windows", "Windows", '''<pre class="cmd ps">irm [[SITE_URL]]app.ps1 | iex</pre>
        <p class="small">Paste it in <b>PowerShell</b>, no admin needed. It adds Apiferry to the Start menu and desktop.</p>
        <p class="small"><b>Downloaded the .exe instead?</b> It's the same program: just run it. It adds itself to the Start menu and desktop the first time.</p>
        <p class="small muted">"Windows protected your PC"? Click <b>More info → Run anyway</b> (the app isn't code-signed yet). The one-line installer avoids this.</p>''')]) + '''
    </div>
    <div class="guide-grid gap">
      <div class="card rv"><h3>Open it</h3><p class="small">Start <b>Apiferry</b> from your app menu. Pick <b>This computer</b> to work alone, or <b>Team server</b>, paste the address and click <b>Connect</b>. <a href="connect.html#app">Details →</a></p></div>
      <div class="card rv"><h3>Or just a browser</h3><p class="small">Every team server also serves Apiferry's web UI: open its address in Chrome, Edge, Firefox or Safari. Nothing to install.</p>
        <p class="note"><b>Note:</b> in the browser, requests are sent <b>by the server</b>, so <code>localhost</code> means the server's machine. The desktop app sends from your own PC, so <code>localhost</code> and office-network APIs just work.</p></div>
    </div>
  </section>

  <section id="server">
    ''' + head("step 2 · teams only", 'Install the <span class="grad">team server</span>', "Only needed to share collections with a team. One program with the web app built in. No database server, no Node, no admin rights needed.") + '''
    <div class="card rv">
      ''' + ostabs("srv", [
         ("linux", "Linux", '''<ol class="steps">
        <li><h3>Install</h3><p>Downloads the right build for your CPU (Intel/AMD or ARM, including a Raspberry Pi with a 64-bit OS), checks its SHA-256, and puts it in <code>~/.local/bin</code>. Works on any distro, old or new.</p>
          <pre class="cmd">curl -fsSL [[SITE_URL]]install.sh | sh</pre>
          <p>Want it running in the background and starting by itself after a reboot? Add <code>--service</code> (needs systemd, which Ubuntu, Mint, Debian and Fedora have):</p>
          <pre class="cmd">curl -fsSL [[SITE_URL]]install.sh | sh -s -- --service</pre></li>
        <li><h3>Start it</h3><pre class="cmd">apiferry-server</pre><p>It prints a local address, a <b>team address</b> to share, and a one-time <b>setup code</b>.</p></li>
        <li><h3>Create the admin account</h3><p>On the server PC, open <code>http://localhost:8080</code> and fill in <b>Create the admin account</b>. That account is the admin.</p>
          <p class="small">From another computer it also asks for the <b>setup code</b>. To see it on the server PC:</p>
          <pre class="cmd">apiferry-server --setup-code</pre>
          <p class="small muted">It asks you to sign in instead? This server already has accounts (kept from an earlier install). Sign in with that admin, or see <a href="#first-signin">First sign-in</a>.</p></li>
      </ol>'''),
         ("mac", "macOS", '''<ol class="steps">
        <li><h3>Install</h3><p>Works on Apple Silicon and Intel Macs.</p><pre class="cmd">curl -fsSL [[SITE_URL]]install.sh | sh</pre></li>
        <li><h3>Start it</h3><pre class="cmd">apiferry-server</pre><p>If macOS asks whether to accept incoming connections, click <b>Allow</b> so teammates can reach it.</p></li>
        <li><h3>Create the admin account</h3><p>Open the address it prints and use the <b>setup code</b> it shows.</p></li>
      </ol>'''),
         ("windows", "Windows", '''<ol class="steps">
        <li><h3>Install</h3><p>In <b>PowerShell</b> (no admin needed):</p><pre class="cmd ps">irm [[SITE_URL]]install.ps1 | iex</pre>
          <p>Or download <code>apiferry-server-x86_64-pc-windows-msvc.exe</code> from <a href="[[REL]]">the latest release</a> and run it.</p></li>
        <li><h3>Start it</h3><p>Open a <b>new</b> terminal (so it sees the updated PATH):</p><pre class="cmd ps">apiferry-server</pre></li>
        <li><h3>Let teammates in</h3><p>Only if other PCs will connect. Run once in an <b>admin</b> PowerShell:</p>
          <pre class="cmd ps">New-NetFirewallRule -DisplayName Apiferry -Direction Inbound -Protocol TCP -LocalPort 8080 -Action Allow</pre></li>
        <li><h3>Create the admin account</h3><p>Open the address it prints and use the <b>setup code</b> it shows.</p></li>
      </ol>'''),
         ("docker", "Docker", '''<ol class="steps">
        <li><h3>Run it</h3><p>The image runs on x86_64 and ARM (Raspberry Pi 4/5) alike:</p>
          <pre class="cmd">docker run -d --name apiferry --restart unless-stopped -p 8080:8080 -v apiferry-data:/data ghcr.io/saikatnjm/apiferry</pre>
          <p class="small">Or with Docker Compose, in an empty folder:</p>
          <pre class="cmd">curl -fsSLO [[SITE_URL]]docker-compose.yml &amp;&amp; docker compose up -d</pre></li>
        <li><h3>Get the address and setup code</h3><pre class="cmd">docker logs apiferry</pre><p>It is also in <code>setup-code.txt</code> in the data volume until the admin account exists.</p></li>
        <li><h3>Create the admin account</h3><p>Open <code>http://&lt;server&gt;:8080</code>. Your data lives in the volume <code>apiferry-data</code>.</p></li>
      </ol>''')]) + '''
    </div>
    <div class="card rv after"><h3>Options</h3>
      <dl class="paths small">
        <dt><code>--port 8080</code></dt><dd>The port to listen on.</dd>
        <dt><code>--host 127.0.0.1</code></dt><dd>Only this PC can connect (use it behind a tunnel or proxy).</dd>
        <dt><code>--data &lt;folder&gt;</code></dt><dd>Where the data is kept.</dd>
        <dt><code>--allow-signup</code></dt><dd>Let people make their own accounts.</dd>
      </dl>
      <p class="small">Running it as a service, backups and HTTPS: the <a href="[[REPO]]/blob/main/docs/self-hosting.md">self-hosting guide</a>, or the walk-through <a href="blog/self-hosted-postman-alternative.html">Self-host an API client for your team</a>.</p></div>
  </section>

  <section id="update">
    ''' + head("later", "Update &amp; uninstall") + '''
    <div class="guide-grid wide">
      <div class="card rv" id="first-signin"><h3>First sign-in</h3>
        <p class="small">The first account is the admin. <b>Create the admin account</b> asks for the setup code the server printed when it started. Running it as a service? Find the code with:</p>
        <pre class="cmd">journalctl --user -u apiferry | grep "Setup code"</pre>
        <p class="small">Then add your team: <b>Workspaces → + Create team</b>, then <b>Members &amp; invites</b>. Add people by email (you see a temporary password once, to pass on) or send an invite link.</p>
        <p class="small muted">Locked out of a test server? Stop it, move <code>apiferry.db*</code> out of the data folder and start it again.</p></div>
      <div class="card rv" id="forgot"><h3>Forgot a password?</h3>
        <ol class="do">
          <li>On the sign-in screen: <b>Forgot password? → Ask my admins</b>.</li>
          <li>An admin opens <b>Server admin → Requests</b>, checks it's you and clicks <b>Approve</b>.</li>
          <li>They tell you a one-time code like <code>K7M-P2X</code> (works once, for 15 minutes). Enter it with a new password.</li>
        </ol>
        <p class="small">No email server needed. The only admin? On the server PC:</p>
        <pre class="cmd">apiferry-server --reset-password you@example.com</pre>
        <p class="small"><a href="[[REPO]]/blob/main/docs/teams.md#forgot-your-password">How it works</a></p></div>
      <div class="card rv"><h3>Update</h3>
        <p class="small"><b>Desktop app:</b> run the one-line installer again, or download the new file and open it.</p>
        <p class="small"><b>Server:</b> run its install command again. With <code>--service</code> it restarts by itself.</p>
        <p class="small"><b>Docker Compose:</b></p>
        <pre class="cmd">docker compose pull &amp;&amp; docker compose up -d</pre>
        <p class="small muted">Your data stays where it is.</p></div>
      <div class="card rv"><h3>Back up</h3>
        <p class="small">A server's data is one file, <code>apiferry.db</code>, in its data folder (the server prints it as <code>data:</code> at start). Copy it while the server is stopped.</p>
        <dl class="paths small">
          <dt>Linux</dt><dd><code>~/.local/share/apiferry</code></dd>
          <dt>macOS</dt><dd><code>~/Library/Application Support/Apiferry</code></dd>
          <dt>Windows</dt><dd><code>%LOCALAPPDATA%\\Apiferry</code></dd>
        </dl></div>
      <div class="card rv"><h3>Uninstall</h3>
        <p class="small"><b>Desktop app</b> (Linux, macOS):</p>
        <pre class="cmd">curl -fsSL [[SITE_URL]]app.sh | sh -s -- --uninstall</pre>
        <p class="small muted">Windows: delete <code>Apiferry.exe</code> from <code>%LOCALAPPDATA%\\Programs\\Apiferry</code> and its Start menu and desktop shortcuts.</p>
        <p class="small"><b>Server</b> installed with <code>--service</code>, stop it first:</p>
        <pre class="cmd">systemctl --user disable --now apiferry &amp;&amp; rm ~/.config/systemd/user/apiferry.service</pre>
        <p class="small">Then delete <code>apiferry-server</code> (in <code>~/.local/bin</code>, or <code>%LOCALAPPDATA%\\Programs\\Apiferry</code> on Windows) and the data folder.</p></div>
    </div>
  </section>
''' + GET.replace('id="get"', 'id="get-more"'), num=False)

# ------------------------------------------------------------------ ai (MCP)
# Setup lines are copied from docs/mcp.md; only HOST and af_TOKEN are placeholders.
AI_FAQ = [
    ("Does Apiferry send my data to an AI company?",
     "No. Apiferry only answers when your AI tool asks, and only with what that tool requests through your token. What your AI tool then does with it is up to that tool and its provider."),
    ("Does it cost anything, or need an AI key?",
     "No. Apiferry stores no AI key and pays for no AI. Your AI tool uses its own subscription or model."),
    ("Does it work with local models?",
     "Yes, through an MCP client. Any AI tool that speaks MCP can connect, whichever model it runs: Claude, GPT, Gemini or a local model. LM Studio is one example. Ollama runs models but is not an MCP client itself, so use it through LM Studio, Cline or Open WebUI."),
    ("Can I use it from ChatGPT?",
     "Not yet. ChatGPT connects to custom MCP servers only with OAuth sign-in, and only to servers reachable from the internet over HTTPS. Apiferry does not offer OAuth sign-in for MCP yet, so use one of the tools in the table."),
    ("What can the assistant see and change?",
     "What you can. The token acts as you: it sees your workspaces and has your roles. Editing needs the Editor role. Revoke the token and access stops."),
    ("Does it work on my office network?",
     "Yes. A plain http:// address works for tools on your own network. Claude.ai connects from the internet, so it needs a server reachable over HTTPS."),
]
AI_TOOLS = [
    ("Claude Code", "terminal", "cmd", 'claude mcp add --transport http apiferry https://HOST/mcp --header "Authorization: Bearer af_TOKEN"'),
    ("Claude.ai, Claude Desktop", "Settings → Connectors → Add custom connector", "text", "URL <code>https://HOST/mcp</code>, sign-in <b>API key</b> sent as <code>Authorization: Bearer</code>, the token. Needs a server reachable from the internet over HTTPS"),
    ("Gemini CLI", "terminal", "cmd", 'gemini mcp add --transport http --header "Authorization: Bearer af_TOKEN" apiferry https://HOST/mcp'),
    ("OpenAI Codex CLI", "<code>~/.codex/config.toml</code>", "cmd", '[mcp_servers.apiferry]\nurl = "https://HOST/mcp"\nhttp_headers = { "Authorization" = "Bearer af_TOKEN" }'),
    ("Cursor", "<code>~/.cursor/mcp.json</code>", "cmd", '{"mcpServers":{"apiferry":{"url":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}}'),
    ("VS Code (Copilot)", "<code>.vscode/mcp.json</code>", "cmd", '{"servers":{"apiferry":{"type":"http","url":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}}'),
    ("Windsurf", "<code>~/.codeium/windsurf/mcp_config.json</code>", "cmd", '{"mcpServers":{"apiferry":{"serverUrl":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}}'),
    ("Cline", "MCP Servers → Configure", "cmd", '{"mcpServers":{"apiferry":{"type":"streamableHttp","url":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}}'),
    ("Zed", "settings file", "cmd", '"context_servers": {"apiferry": {"url":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}'),
    ("LM Studio (local models)", "Program → Install → Edit mcp.json", "cmd", '{"mcpServers":{"apiferry":{"url":"https://HOST/mcp","headers":{"Authorization":"Bearer af_TOKEN"}}}}'),
    ("Tools without header support (JetBrains AI Assistant, older clients)", "their MCP settings, as a command", "cmd", 'npx -y mcp-remote https://HOST/mcp --header "Authorization:Bearer af_TOKEN"'),
]


def ai_tools():
    from html import escape
    rows = ""
    for name, where, kind, what in AI_TOOLS:
        cell = f'<pre class="cmd">{escape(what, quote=False)}</pre>' if kind == "cmd" else f"<p>{what}</p>"
        extra = ' <span class="small">(needs Node.js)</span>' if name.startswith("Tools without") else ""
        rows += f'<tr><td class="k">{name}</td><td>{where}</td><td>{cell}{extra}</td></tr>\n'
    return ('<div class="scroll rv" tabindex="0" role="region" aria-label="Setup for each AI tool"><table class="cmp">'
            '<tr><td></td><th scope="col">Where</th><th scope="col">What to add</th></tr>\n' + rows + '</table></div>')


page("ai.html", "AI integration: use Apiferry from Claude, Gemini, Cursor, Copilot and more",
     "Apiferry has a built-in MCP server. Connect Claude, Gemini CLI, Codex, Cursor, VS Code, Windsurf, Cline, Zed or LM Studio with one token: no plugin, no AI key, no AI cost from Apiferry.",
     '''
  <header class="page-hero">
    <p class="eyebrow">ai integration</p>
    <h1>Use Apiferry from <span class="grad">your AI tool.</span></h1>
    <p class="lead">Apiferry has a built-in MCP server. Connect Claude, Gemini, Codex, Cursor and other AI tools to it. They can read your collections, write docs, create requests, import specs and call your APIs, with your permissions.</p>
    <div class="toc"><a href="#what">What it is</a><a href="#can">What it can do</a><a href="#steps">Set it up</a><a href="#tools">Your tool</a><a href="#safe">Security</a><a href="#faq">Questions</a></div>
  </header>

  <section id="what" class="first">
    ''' + head("what it is", "A built-in MCP server") + '''
    <div class="features">
      <div class="feature rv"><h3>It lives in your server</h3><p>The address is <code>https://&lt;your server&gt;/mcp</code>. MCP is an open standard AI tools use to talk to other software.</p></div>
      <div class="feature rv"><h3>No plugin, no install</h3><p>Nothing extra to download. If you run Apiferry, the MCP server is already there.</p></div>
      <div class="feature rv"><h3>No AI key in Apiferry</h3><p>Apiferry stores no AI key and pays for no AI. Your AI tool uses its own subscription.</p></div>
      <div class="feature rv"><h3>Any model</h3><p>Claude, GPT, Gemini or a local model. Any tool that speaks MCP can connect.</p></div>
    </div>
  </section>

  <section id="can">
    ''' + head("what it can do", "What your assistant can do", "All of it with your own permissions. Editing needs the Editor role.") + '''
    <div class="features">
      <div class="feature rv"><h3>Read</h3><p>Your workspaces, collections and request trees. Environments too.</p></div>
      <div class="feature rv"><h3>Organise and edit</h3><p>Create and update collections, folders and requests. Move and delete items.</p></div>
      <div class="feature rv"><h3>Import</h3><p>From a link (any API docs page) or pasted text: OpenAPI, Swagger, Postman, Insomnia, Hoppscotch, HAR, cURL.</p></div>
      <div class="feature rv"><h3>Export</h3><p>Any collection as Postman v2.1 JSON.</p></div>
      <div class="feature rv"><h3>Environments</h3><p>List and create environments. Set their variables.</p></div>
      <div class="feature rv"><h3>Call your APIs</h3><p>Send a saved or ad-hoc request, with variables and inherited auth resolved.</p></div>
      <div class="feature rv"><h3>Tell the team</h3><p>Post a note to a workspace's Team updates, linked to the request it is about. Teammates get a notification. The admin must have switched Team updates on.</p></div>
    </div>
    <p class="rv after">Try prompts like these:</p>
    <ul class="rv">
      <li>"Import https://petstore3.swagger.io into a new collection and write a description for every request."</li>
      <li>"Log in with the Auth/Login request and store the token in the Dev environment."</li>
      <li>"Send every GET request in Orders and tell me which ones fail."</li>
      <li>"Add the new refresh_token field to the Login request's docs and tell the team what changed."</li>
    </ul>
  </section>

  <section id="steps">
    ''' + head("set it up", "Three steps") + '''
    <div class="card rv"><ol class="steps">
      <li><h3>Create an API token</h3><p>Web app: <b>Settings → AI / MCP · API tokens → Create</b>. Desktop app: the account menu in the top bar, then <b>API tokens</b>. Copy the token. It starts with <code>af_</code> and is shown once.</p></li>
      <li><h3>Pick your tool</h3><p>Every tool needs the same two things: the URL <code>https://&lt;your server&gt;/mcp</code> and the header <code>Authorization: Bearer af_...</code>. In the desktop app, pick your tool under <b>Copy setup for</b> and it fills both in.</p></li>
      <li><h3>Paste it</h3><p>Paste the setup into your tool, using the table below. Then ask it about your collections.</p></li>
    </ol></div>
  </section>

  <section id="tools">
    ''' + head("your tool", "Setup for each AI tool", "Formats checked against each tool's own docs on 2026-12-12. Replace <code>HOST</code> and <code>af_TOKEN</code>.") + '''
    ''' + ai_tools() + '''
    <p class="rv after">Ollama runs models but isn't an MCP client itself. Use it through a tool above that supports it, for example LM Studio, Cline or Open WebUI.</p>
    <p class="note rv"><b>ChatGPT:</b> it connects to custom MCP servers only by signing in with OAuth, and only to servers reachable from the internet over HTTPS. Apiferry doesn't offer OAuth sign-in for MCP yet, so use one of the tools above.</p>
    <p class="note rv"><b>HTTP or HTTPS:</b> a plain <code>http://</code> address works for tools on your own network (all of them except Claude.ai, which connects from the internet). To put a server on the internet with free HTTPS, see <a href="connect.html#internet">Connect → over the internet</a>.</p>
  </section>

  <section id="safe">
    ''' + head("security", "The token acts as you") + '''
    <div class="features">
      <div class="feature rv"><h3>Your permissions</h3><p>The token sees your workspaces and has your roles. It can't do what you can't.</p></div>
      <div class="feature rv"><h3>Revoke any time</h3><p>Delete the token in your account and the AI tool loses access at once.</p></div>
      <div class="feature rv"><h3>Use HTTPS</h3><p>Over the internet, always use HTTPS so the token isn't sent in the clear. Keep the token as private as a password.</p></div>
    </div>
  </section>

  <section id="faq">
    ''' + head("questions", "Questions people ask") + '''
    <div class="faq rv">''' + "".join(f"<details><summary>{q}</summary><p>{a}</p></details>" for q, a in AI_FAQ) + '''</div>
    <p class="small rv">Full reference: <a href="[[REPO]]/blob/main/docs/mcp.md">the MCP guide on GitHub</a>.</p>
  </section>
''' + MORE + GET, ld=[
    {"@context": "https://schema.org", "@type": "WebPage", "name": "AI integration: use Apiferry from Claude, Gemini, Cursor and more",
     "url": url_of("ai.html"), "dateModified": UPDATED, "inLanguage": "en"},
    {"@context": "https://schema.org", "@type": "FAQPage", "mainEntity": [
        {"@type": "Question", "name": q, "acceptedAnswer": {"@type": "Answer", "text": a}} for q, a in AI_FAQ]}])

# ------------------------------------------------------------------ connect
page("connect.html", "Connect to an Apiferry server — office network, internet, invites",
     "How to connect the Apiferry desktop app or a browser to your team's server: finding the address, invite links, firewalls, HTTPS over the internet, and fixing common problems.",
     '''
  <header class="page-hero">
    <p class="eyebrow">connect</p>
    <h1>Connect to <span class="grad">your team's server.</span></h1>
    <p class="lead">Everything you need to get from "the server is running" to "the whole team is in": the address, invites, firewalls, the internet, and what to do when it doesn't connect.</p>
    <div class="toc"><a href="#address">The address</a><a href="#app">Desktop app</a><a href="#browser">Browser</a><a href="#invite">Invite your team</a><a href="#lan">Office network</a><a href="#internet">Over the internet</a><a href="#ai">Claude / AI</a><a href="#trouble">Troubleshooting</a></div>
  </header>

  <section id="address" class="first">
    ''' + head("the address", "1 · Find the server address", "When the server starts, it prints two addresses:") + '''
    <div class="term hud rv"><div class="tbar">''' + LED + '''<b>server console</b></div><pre class="tty">  Apiferry server 0.1.0
  data:   /home/you/.local/share/apiferry
  local:  <span class="t-us">http://localhost:8080</span>
  team:   <span class="ok">http://192.168.1.20:8080</span>   <span class="dim">&lt;- share this with your team</span>

  First run: open the link above and create the admin account.
  Setup code: K7MPQ2XR   <span class="dim">(asked for once, so nobody else can claim this server)</span></pre></div>
    <p class="rv after">The <b>team</b> address is the server PC's address on your network. If it changes after a reboot, ask your network admin to give that PC a fixed (reserved) address, or use one of the <a href="#internet">internet options</a>, which give you a name that never changes.</p>
  </section>

  <section id="app">
    ''' + head("desktop app", "2 · Connect the desktop app") + '''
    <div class="card rv"><ol class="steps">
      <li><h3>Enter the server address</h3><p>On first start, the app's welcome screen offers <b>This computer</b> (work alone, no server) and <b>Team server</b>. Under <b>Team server</b>, paste the team address into <b>Server address</b>, e.g. <code>http://192.168.1.20:8080</code> or <code>https://api.yourcompany.com</code>, and click <b>Connect</b>. The app remembers it under <b>Saved team servers</b>.</p></li>
      <li><h3>Sign in, or create the first account</h3><p>On a brand-new server you'll see <b>Create the admin account</b>. On the server PC itself no code is needed; from another computer, enter the <b>setup code</b> (on the server PC: <code>apiferry-server --setup-code</code>). Otherwise, sign in with the account your admin created or the one you made from an invite link.</p></li>
      <li><h3>Work</h3><p>Requests are sent <b>from your own PC</b>, so <code>localhost</code> and internal APIs work.</p></li>
    </ol>
    <p class="small">Switching servers: user menu → <b>Sign out</b>, then enter the new URL.</p></div>
  </section>

  <section id="browser">
    ''' + head("browser", "3 · Or use a browser") + '''
    <div class="card rv"><p>Open the team address in any browser and sign in. Nothing to install.</p>
    <p class="note"><b>Good to know:</b> from the browser, requests are sent <b>by the server</b> ("Requests sent via server" in the status bar). So <code>http://localhost:3000</code> means port 3000 <b>on the server machine</b>. To test an API running on your own PC, use the desktop app, or your PC's network address instead of <code>localhost</code>.</p></div>
  </section>

  <section id="invite">
    ''' + head("invite your team", "4 · Invite your team") + '''
    <div class="card rv"><ol class="steps">
      <li><h3>Create a team</h3><p><b>Workspaces → + Create team</b>. The team gets its first workspace, and you can add more, open to the whole team or private to chosen people. Your personal "My Workspace" stays yours alone.</p></li>
      <li><h3>Add people by email</h3><p>In the team, click <b>Invite</b>. Type a teammate's email and pick a role (Viewer, Editor or Admin). No account yet? As the server's admin you get one made, and you are shown a <b>temporary password once</b> to pass on. They choose their own at first sign-in.</p></li>
      <li><h3>Or send an invite link</h3><p>In the same dialog, pick a role and click <b>Create invite link</b>. It's copied for you, and works for 7 days and up to 25 people. Teammates open it in a browser, sign in or create their account right there with their own password, and they're in. Desktop users then sign in from the app with that account. Team owners who are not the server's admin invite this way.</p></li>
      <li><h3>Manage</h3><p>Revoke a link any time. Change roles from the team dialog. The server's admin can also add accounts directly: user menu → <b>Users (admin)</b>. Everyone changes their own name and password under <b>Account</b>.</p></li>
    </ol>
    <p class="small">Roles: <b>Viewer</b> can read and send, <b>Editor</b> can change requests, <b>Admin</b> manages members and opens every workspace of the team, <b>Owner</b> owns the team.</p>
    <p class="small"><b>Team updates:</b> a "what I changed" feed with notifications, per workspace. It is off until the server's admin switches it on in Settings.</p></div>
  </section>

  <section id="lan">
    ''' + head("office network", "5 · Same office network", "Teammates on the same Wi-Fi or LAN connect straight to the team address. If they can't, the server PC's firewall is usually blocking port 8080. Allow it once:") + '''
    <div class="card rv">
      ''' + ostabs("fw", [
         ("windows", "Windows", '''<p>In an <b>admin</b> PowerShell on the server PC:</p><pre class="cmd ps">New-NetFirewallRule -DisplayName Apiferry -Direction Inbound -Protocol TCP -LocalPort 8080 -Action Allow</pre><p class="small">Also make sure the network is set to <b>Private</b>, not Public, in Windows settings.</p>'''),
         ("linux", "Ubuntu / Mint", '''<p>Only needed if the firewall (ufw) is on:</p><pre class="cmd">sudo ufw allow 8080/tcp</pre>'''),
         ("mac", "macOS", '''<p>Click <b>Allow</b> when macOS asks about incoming connections. If you missed it: System Settings → Network → Firewall → Options, and allow <code>apiferry-server</code>.</p>''')]) + '''
    </div>
  </section>

  <section id="internet">
    ''' + head("over the internet", "6 · Over the internet, with HTTPS (free)", "For teammates outside the office. Pick one. All three are free and give you HTTPS. Once you have one, start the server with <code>--host 127.0.0.1</code> so it's only reachable through it.") + '''
    <div class="guide-grid">
      <div class="card rv"><h3>Cloudflare Tunnel</h3><p class="small">No open ports and no public IP needed. Works from an office PC behind a router.</p><pre class="cmd">cloudflared tunnel --url http://localhost:8080</pre><p class="small">That gives a quick test address. For a permanent one on your own domain, see the <a href="[[REPO]]/blob/main/docs/self-hosting.md#a-cloudflare-tunnel-no-open-ports-no-public-ip-needed">guide</a>.</p></div>
      <div class="card rv"><h3>Tailscale (private)</h3><p class="small">Team-only, nothing exposed to the public internet. Install Tailscale on the server and on each teammate's PC (free for small teams), then connect to <code>http://&lt;server-name&gt;:8080</code>.</p><pre class="cmd">tailscale serve --bg 8080</pre><p class="small">That adds HTTPS inside your tailnet.</p></div>
      <div class="card rv"><h3>Caddy (own server)</h3><p class="small">On a VPS with a domain pointing at it, Caddy gets and renews the certificate by itself. Two lines in the Caddyfile:</p><pre class="cmd file">api.example.com {
    reverse_proxy 127.0.0.1:8080
}</pre></div>
    </div>
    <p class="note rv"><b>Public server checklist:</b> keep <code>--allow-signup</code> off and use invite links; always use HTTPS; listen on <code>127.0.0.1</code> behind the tunnel or proxy. Login throttling and hashed passwords and tokens are built in.</p>
  </section>

  <section id="ai">
    ''' + head("AI tools", "7 · Connect Claude, Gemini, Codex, Cursor and other AI tools") + '''
    <div class="card rv"><p>Create a token under your account's <b>API tokens</b> (desktop app: user menu → <b>Account and API tokens</b>; web UI: <b>Settings → AI / MCP · API tokens</b>). pick your tool under <b>Copy setup for</b> and paste. For Claude Code, for example:</p>
      <pre class="cmd">claude mcp add --transport http apiferry https://your-server/mcp --header "Authorization: Bearer af_…"</pre>
      <p class="small">Any tool that speaks MCP works the same way: the address <code>/mcp</code> and the token as an <code>Authorization</code> header. Setups for each tool: <a href="ai.html">AI integration</a>.</p></div>
  </section>

  <section id="trouble" class="faq">
    ''' + head("when it doesn't connect", "Troubleshooting") + '''
    <details class="rv"><summary>"Can't reach the server" in the app</summary><ul>
      <li>Check the URL starts with <code>http://</code> or <code>https://</code> and includes the port (<code>:8080</code>).</li>
      <li>Open the same URL in a browser on that PC. If that fails too, it's the network, not the app.</li>
      <li>Is the server running? Was it started with <code>--host 127.0.0.1</code>? That only accepts connections from the server PC itself.</li>
      <li>Firewall on the server PC: see <a href="#lan">Office network</a>.</li></ul></details>
    <details class="rv"><summary>It works on the server PC but not from other PCs</summary><p>Almost always the firewall, or the server PC's network set to "Public" on Windows. Also check that both PCs are on the same network (guest Wi-Fi is often isolated).</p></details>
    <details class="rv"><summary>The team address changed after a reboot</summary><p>Reserve a fixed IP for the server PC in your router, or use Tailscale or Cloudflare Tunnel, which give a name that never changes.</p></details>
    <details class="rv"><summary>My request to <code>localhost</code> fails in the browser</summary><p>In the browser, requests are sent by the server, so <code>localhost</code> is the server PC. Use the desktop app, or your PC's IP address.</p></details>
    <details class="rv"><summary>I lost the setup code</summary><p>On the server PC, run <code>apiferry-server --setup-code</code>, or open <code>setup-code.txt</code> in the server's data folder. Easier still: open Apiferry on the server PC as <code>http://localhost:8080</code>, where no code is needed. The code stays the same until the admin account exists.</p></details>
    <details class="rv"><summary>An empty server after starting it from another folder</summary><p>Older versions kept data in <code>apiferry-data</code> inside whichever folder you started from. Now there's one fixed folder per user (see the <code>data:</code> line). If <code>./apiferry-data</code> exists where you start it, that's still used. Or pass <code>--data</code> with the folder you want.</p></details>
    <details class="rv"><summary>It asks me to sign in, but I never made an account</summary><p>This server already has accounts (an earlier install or a test; updating keeps the data), so it doesn't offer <b>Create the admin account</b>. Ask whoever set it up, or, if it is yours and holds nothing you need: stop the server, move <code>apiferry.db*</code> out of its data folder, start it again and use the new setup code. <a href="install.html#first-signin">First sign-in →</a></p></details>
    <details class="rv"><summary>I forgot my password</summary><p>An admin can reset it from <b>Users (admin)</b>. Signed in already? User menu (your initial, top right) → <b>Account</b>; changing it also signs out your other devices.</p></details>
    <details class="rv"><summary>"Too many attempts"</summary><p>After 10 failed sign-ins in 15 minutes, that email is paused for a while, to stop password guessing. Wait 15 minutes.</p></details>
  </section>
''' + MORE, num=False)

# ------------------------------------------------------------------ blog
# Search-driven guides. Each answers one thing people search for around switching API clients.
# Measured numbers are never written here: N() and X() leave a hook that site.js fills from data.js.
PUBLISHED = "2026-12-12"


def N(key, app="", d=0):
    """A measured value from data.js (e.g. idle memory of Postman)."""
    return f'<b data-v="{key}:{app}:{d}">—</b>'


def X(key, app=""):
    """How many times better Apiferry is than `app` (or than the best of the others) on `key`."""
    return f'<b class="grad" data-x="{key}{":" + app if app else ""}">—×</b>'


def measured(keys, caption):
    """A table of measured values, one column per app (a column of an app data.js lacks is removed)."""
    names = {"idle": ("Memory at idle", "MB", 0), "ready": ("Time to ready", "s", 1), "window": ("First window", "s", 2),
             "cpu": ("CPU while idle", "% of a core", 1), "disk": ("Installed size", "MB", 0), "procs": ("Processes", "", 0),
             "download": ("Download size", "MB", 0), "peak": ("Peak memory while starting", "MB", 0)}
    head_ = "".join(f'<th scope="col" data-app="{n}">{n}</th>' for n, _ in APPS)
    rows = ""
    for k in keys:
        label, unit, d = names[k]
        rows += (f'<tr><td class="k">{label}{" (" + unit + ")" if unit else ""}</td>'
                 + "".join(f'<td data-app="{n}"{US if us else ""}><span data-v="{k}:{n}:{d}">—</span></td>' for n, us in APPS) + "</tr>")
    return (f'<div class="scroll" tabindex="0" role="region" aria-label="{caption}"><table class="cmp num">'
            f'<tr><td></td>{head_}</tr>{rows}</table></div><p class="small machine" data-machine>—</p>')


US = ' class="us"'


def words(html):
    return len(re.sub(r"<[^>]+>", " ", html).split())


POSTS = []


def post(slug, title, h1, desc, eyebrow, lead, body, faq=(), related=()):
    POSTS.append(dict(slug=slug, title=title, h1=h1, desc=desc, eyebrow=eyebrow, lead=lead, body=body, faq=faq, related=related))


# ---- 1. migrate from Postman
post("migrate-from-postman", "How to migrate from Postman: a step-by-step guide",
     'How to migrate from Postman, <span class="grad">step by step.</span>',
     "Move your Postman collections, environments and globals to a free, open-source API client: what to export, how to import it, what comes across, and what to check afterwards.",
     "migration guide",
     "Moving off Postman is mostly two exports and one import. This guide covers each step, the bulk export, the one thing Postman leaves out of it, and how to check that everything arrived.",
     '''
<h2 id="before">Before you start</h2>
<p>Make a short list of what your team actually uses: which collections, which environments, and whether any scripts read <code>pm.globals</code>. That list is your checklist at the end. If you are on a Postman team, note that the bulk data export is only available to team <b>Admins</b> and <b>Super Admins</b>; everyone can export single collections and environments.</p>

<h2 id="export-collections">Step 1: export your collections</h2>
<ol>
  <li>In Postman, hover over the collection in the sidebar and open its <b>⋯</b> menu.</li>
  <li>Choose <b>Export</b>, keep <b>Collection v2.1</b> (the recommended format) and save the <code>.json</code> file.</li>
  <li>Repeat for every collection you need. Folders, requests, auth settings, saved examples and pre-request and test scripts are all inside that file.</li>
</ol>

<h2 id="export-environments">Step 2: export your environments</h2>
<p>Open <b>Environments</b> in Postman's sidebar, open an environment's <b>⋯</b> menu and choose <b>Export</b>. Each environment becomes its own <code>.json</code> file. Do this for every environment (local, staging, production and so on).</p>
<p><b>Secrets:</b> an export contains the values you put in. If an environment holds real tokens or passwords, keep those files somewhere private and delete them once the import is done.</p>

<h2 id="export-globals">Step 3: export globals (easy to miss)</h2>
<p>Postman's bulk export does <b>not</b> include global variables. If your requests or scripts use globals, open <b>Environments → Globals</b> and export them separately. The file has the same format as an environment.</p>

<h2 id="bulk">Or: export everything at once</h2>
<p>In Postman, <b>Settings → Data → Export data</b> lets you pick collections, environments or both. Postman emails a link to a ZIP file. Unzip it: inside are folders with one JSON file per collection and per environment. You import those files exactly like single exports. Globals are still not in it: export them as in step 3.</p>

<h2 id="install">Step 4: install Apiferry</h2>
<p>Download the desktop app for your system from the <a href="install.html#client">install page</a>, or use the one-line installer. When it opens, pick <b>This computer</b> to try the import on your own machine first. You can move everything to a team server later, or connect to one straight away.</p>

<h2 id="import">Step 5: import</h2>
<ol>
  <li>Press <kbd>Ctrl</kbd>+<kbd>O</kbd> (the same shortcut as in Postman), or drop a file anywhere on the window.</li>
  <li>Apiferry recognises the format by itself and shows what it found: collections, folders, requests and environments.</li>
  <li>Click <b>Import</b>. Repeat for each file.</li>
</ol>
<p>The importer also reads Postman v2.0 files, the older single-file Postman data dump, Insomnia, Hoppscotch, OpenAPI and Swagger, HAR files and pasted cURL commands, so other tools' exports work the same way.</p>

<h2 id="check">Step 6: check that everything arrived</h2>
<ul>
  <li><b>Variables.</b> Pick an environment in the top right and open a request. <code>{{variables}}</code> in the URL turn green when they resolve and red when they don't, so a missing variable is obvious.</li>
  <li><b>Auth.</b> Open a folder or the collection and check its Authorization tab. Requests set to <b>Inherit auth from parent</b> keep inheriting, as in Postman.</li>
  <li><b>Scripts.</b> Send a request that has tests. Pre-request and test scripts run in a sandbox with <code>pm.environment</code>, <code>pm.variables</code>, <code>pm.test</code>, <code>pm.expect</code> and <code>pm.sendRequest</code>. Scripts that depend on Postman-only cloud features (for example Flows) need another approach.</li>
  <li><b>Globals.</b> Your globals file arrives as an environment. If scripts use <code>pm.globals</code>, copy those variables into <b>Globals</b>.</li>
  <li><b>gRPC and WebSocket requests.</b> Postman doesn't put these in collection exports, so recreate them (Apiferry has both, under <b>New</b>).</li>
</ul>

<h2 id="team">Step 7: bring your team</h2>
<p>To share collections, one person runs the <a href="blog/self-hosted-postman-alternative.html">team server</a> and invites everyone with a link or by email. Teammates install the desktop app and connect, or just open the server's address in a browser. If you started on <b>This computer</b>, export your collections there and import them on the server.</p>

<h2 id="back">Can I go back?</h2>
<p>Yes. Apiferry exports collections as Postman v2.1, so the same files open in Postman again. Nothing is locked in.</p>
''',
     faq=[("Does Apiferry import Postman collections with scripts and tests?",
           "Yes. A Postman v2.1 export keeps pre-request and test scripts, and Apiferry runs them with the common pm API: pm.environment, pm.variables, pm.globals, pm.test, pm.expect and pm.sendRequest."),
          ("Why are my Postman global variables missing after a bulk export?",
           "Postman's bulk data export does not include global variables. Export them separately from Environments, Globals, then import that file."),
          ("Can I import Postman's ZIP data export?",
           "Unzip it first. It holds one JSON file per collection and per environment; import those files one by one, like single exports."),
          ("Can I move back to Postman later?",
           "Yes. Apiferry exports collections in Postman's v2.1 format, so they open in Postman again.")],
     related=["postman-alternative-free-for-teams", "self-hosted-postman-alternative"])

# ---- 2. free for teams
post("postman-alternative-free-for-teams", "Free Postman alternative for teams: unlimited users, self-hosted",
     'A free Postman alternative for teams, <span class="grad">with no seat limit.</span>',
     "Postman's Free plan is now one user. How to give a whole team shared collections, environments, roles and live sync for free with Apiferry, a self-hosted, open-source API client.",
     "for teams",
     "Since March 2026, Postman's Free plan is for one person. If your team shared a free workspace, you now either pay per seat or move. Here is what a team actually needs, and how to get it for free on your own server.",
     '''
<h2 id="what-changed">What changed in Postman's plans</h2>
<p>According to <a href="https://learning.postman.com/docs/billing/about-plans" rel="noopener">Postman's own plan documentation</a>, the Free plan used to let you create a team and invite up to three users. Under the plans introduced in March 2026, the Free plan is limited to one user and can't create a team; collaborating needs a paid plan. Teams on a legacy plan keep it until their renewal. Prices change, so check Postman's pricing page for current figures.</p>
<p>For a solo developer that changes little. For a small team that relied on a shared free workspace, it is a new bill per person, every year.</p>

<h2 id="needs">What a team really needs from an API client</h2>
<ul>
  <li><b>Shared collections</b> that everyone sees the moment someone saves.</li>
  <li><b>Environments</b> for local, staging and production, with secrets that don't leak to everyone.</li>
  <li><b>Roles</b>, so a new teammate can read and send without changing anything.</li>
  <li><b>A way to say "I changed this"</b> without a separate chat thread.</li>
  <li><b>An easy way in</b>: import from Postman, invite by link, no retraining.</li>
</ul>

<h2 id="how">How Apiferry covers that, for free</h2>
<p>Apiferry is an open-source (MIT) API client with a Postman-style interface. The team part is a server you run yourself: one program, or one Docker container. There is no paid tier and no seat count:</p>
<ul>
  <li><b>Unlimited users, teams and workspaces.</b> A team can have as many workspaces as it needs, open to the whole team or private to chosen people. Everyone also keeps a personal workspace.</li>
  <li><b>Roles:</b> Owner, Admin, Editor and Viewer.</li>
  <li><b>Invites:</b> add a teammate by email, or send an invite link that works for 7 days and up to 25 people.</li>
  <li><b>Live sync:</b> a save reaches everyone in the workspace over WebSocket. If two people edit the same request, the second save is caught and gets a "Use theirs / Keep mine" choice instead of silently overwriting.</li>
  <li><b>Team updates:</b> click <b>Notify team</b> on a request you changed; teammates get a notification and open it in one click.</li>
  <li><b>Current values stay on your device</b>, as in Postman, so personal tokens don't sync to the team.</li>
  <li><b>Any client:</b> the native desktop app, or any browser, because the server also serves Apiferry's web UI.</li>
</ul>

<h2 id="cost">What it costs instead</h2>
<p>Honestly: a machine and a little care. The server runs on almost anything, from an old office PC to a Raspberry Pi or a small VPS. You are responsible for backups, which is one file (<code>apiferry.db</code>), and for HTTPS if people connect over the internet, which free tools like Cloudflare Tunnel, Tailscale or Caddy handle. The <a href="blog/self-hosted-postman-alternative.html">self-hosting walk-through</a> covers both.</p>
<p>The desktop app is light enough for older laptops too: on our test PC it used ''' + N("idle") + ''' MB of memory at idle, against ''' + N("idle", "Postman") + ''' MB for Postman. <a href="benchmarks.html">All measurements →</a></p>

<h2 id="start">Get your team on it in three steps</h2>
<div class="card"><ol class="steps">
  <li><h3>Run the server</h3><p>On a machine everyone can reach: <code>docker run -d --name apiferry -p 8080:8080 -v apiferry-data:/data ghcr.io/saikatnjm/apiferry</code>, or the one-line installer on the <a href="install.html#server">install page</a>.</p></li>
  <li><h3>Import from Postman</h3><p>Export your collections and environments from Postman and import them. <a href="blog/migrate-from-postman.html">Step-by-step migration guide →</a></p></li>
  <li><h3>Invite the team</h3><p><b>Workspaces → + Create team</b>, then <b>Invite</b>: add people by email or share a link.</p></li>
</ol></div>

<h2 id="when-not">When paying for Postman still makes sense</h2>
<p>If your team depends on Postman Flows, the public API Network, monitors that run from Postman's cloud, or a vendor support contract, a paid Postman plan buys you those. If you mostly build, send, test and share requests, you are paying for seats, not features.</p>
''',
     faq=[("Is Apiferry really free for teams?",
           "Yes. It is open source under the MIT license, with no paid tier and no limit on users, teams or workspaces. You run the server yourself."),
          ("Do teammates need an account with a vendor?",
           "No. Accounts live on your own server. The first person creates the admin account and invites everyone else by email or invite link."),
          ("Can my team keep using our Postman collections?",
           "Yes. Apiferry imports Postman v2.0 and v2.1 collections, environments and globals, and exports collections back to Postman v2.1."),
          ("Can teammates use it without installing anything?",
           "Yes. The team server also serves the Apiferry web UI, so a browser is enough. The desktop app is recommended for calling APIs on your own PC or office network.")],
     related=["self-hosted-postman-alternative", "migrate-from-postman"])

# ---- 3. self-hosted
post("self-hosted-postman-alternative", "Self-hosted Postman alternative: run it on your own server",
     "Self-host your team's API client <span class=\"grad\">in ten minutes.</span>",
     "Step by step: run the Apiferry team server on a PC, a Raspberry Pi or a VPS with Docker or one command, add free HTTPS, invite your team, and back it up. Free and open source.",
     "self-hosting guide",
     "A self-hosted API client keeps your collections, environments and tokens on a machine you control, works on an office network with no internet at all, and has no per-seat bill. This is the whole setup, from nothing to a team that syncs.",
     '''
<h2 id="why">Why self-host an API client?</h2>
<ul>
  <li><b>Your data stays in your network.</b> Collections often contain internal hostnames, example payloads and tokens. On your own server they never touch a vendor's cloud.</li>
  <li><b>It works offline.</b> An office LAN, a lab or an air-gapped network is enough.</li>
  <li><b>No seats.</b> Add the whole company, contractors included.</li>
  <li><b>No lock-in.</b> Apiferry is MIT-licensed and exports to Postman's collection format.</li>
</ul>

<h2 id="what">What you need</h2>
<p>Any always-on machine your teammates can reach: a spare office PC, a Raspberry Pi 4 or 5 with a 64-bit OS, a NAS that runs Docker, or a small cloud VPS. The server is one program with SQLite built in: no database server, no Node, no Redis.</p>

<h2 id="docker">Option A: Docker</h2>
<pre class="cmd">docker run -d --name apiferry --restart unless-stopped -p 8080:8080 -v apiferry-data:/data ghcr.io/saikatnjm/apiferry</pre>
<p>The image is built for x86_64 and ARM. Then read the address to share and the one-time setup code:</p>
<pre class="cmd">docker logs apiferry</pre>

<h2 id="binary">Option B: one command, no Docker</h2>
<p>On Linux (any distro) or macOS:</p>
<pre class="cmd">curl -fsSL [[SITE_URL]]install.sh | sh -s -- --service</pre>
<p>This downloads the right build, checks its SHA-256 and, with <code>--service</code>, starts it in the background and again after every reboot (systemd). On Windows, in PowerShell: <code>irm [[SITE_URL]]install.ps1 | iex</code>, then run <code>apiferry-server</code>. More options are on the <a href="install.html#server">install page</a>.</p>

<h2 id="admin">Create the admin account</h2>
<p>Open the address the server printed. A new server shows <b>Create the admin account</b>. On the server machine itself no code is needed; from another computer it asks for the <b>setup code</b>, so a stranger on the network can't claim your server first. Lost it? Run <code>apiferry-server --setup-code</code> on the server.</p>

<h2 id="invite">Invite your team</h2>
<p><b>Workspaces → + Create team</b>, then <b>Invite</b>. Add people by email with a role (Viewer, Editor or Admin), or create an invite link. Teammates either install the <a href="install.html#client">desktop app</a> and choose <b>Team server</b>, or open the address in a browser. Full details: <a href="connect.html#invite">Connect → invite your team</a>.</p>

<h2 id="https">Reach it from outside the office, with HTTPS</h2>
<p>Three free ways, pick one. Start the server with <code>--host 127.0.0.1</code> afterwards so it's only reachable through it.</p>
<ul>
  <li><b>Cloudflare Tunnel:</b> no open ports, no public IP. <code>cloudflared tunnel --url http://localhost:8080</code> gives a test address; a named tunnel gives your own domain.</li>
  <li><b>Tailscale:</b> private to your tailnet, nothing exposed to the public internet. <code>tailscale serve --bg 8080</code> adds HTTPS.</li>
  <li><b>Caddy</b> on a VPS with a domain: two lines of config, certificates renewed for you.</li>
</ul>
<p>Step-by-step commands are on the <a href="connect.html#internet">Connect page</a>.</p>

<h2 id="backup">Back it up</h2>
<p>Everything lives in one file, <code>apiferry.db</code>, in the data folder (the server prints it as <code>data:</code>; in Docker it's the <code>apiferry-data</code> volume). Stop the server, copy the file, start it again. A nightly cron job that does exactly that is a complete backup plan.</p>

<h2 id="update">Keep it updated</h2>
<p>Run the install command again and restart, or with Docker: <code>docker pull ghcr.io/saikatnjm/apiferry</code> and recreate the container. Data is kept.</p>

<h2 id="security">A short security checklist</h2>
<ul>
  <li>Leave <code>--allow-signup</code> off; use invite links.</li>
  <li>Always use HTTPS outside a trusted network.</li>
  <li>Bind to <code>127.0.0.1</code> behind a tunnel or reverse proxy.</li>
  <li>Passwords and tokens are stored hashed, sign-in attempts are throttled, and two-step sign-in is available per account.</li>
</ul>
''',
     faq=[("What is the best self-hosted Postman alternative?",
           "It depends on what you need. Apiferry is a good fit if you want a Postman-style interface, live team sync with roles, and a server that is one small program with SQLite built in. Hoppscotch is a popular browser-first option that also self-hosts."),
          ("Can I self-host Apiferry on a Raspberry Pi?",
           "Yes. The server has ARM builds and a multi-architecture Docker image, so a Raspberry Pi 4 or 5 with a 64-bit OS works."),
          ("Does a self-hosted Apiferry server need internet access?",
           "No. It works on an office network with no internet at all. Internet access is only needed if teammates connect from outside."),
          ("How do I back up the server?",
           "Stop the server and copy the apiferry.db file from its data folder. That single file holds all collections, environments and accounts.")],
     related=["postman-alternative-free-for-teams", "postman-offline-without-login"])

# ---- 4. offline, no login
post("postman-offline-without-login", "Work offline without login: a Postman-style API client, no account",
     'An API client that works offline, <span class="grad">with no account.</span>',
     "Postman's Scratch Pad is gone. How to keep collections, environments and scripts fully offline with no sign-in, using Apiferry's This computer mode, and how to run a team on a network with no internet.",
     "offline &amp; no login",
     "Postman used to have a Scratch Pad for working offline without an account. It has been retired. If you want collections and environments on your own machine with no sign-in, here is how that works in Apiferry.",
     '''
<h2 id="postman">What happened to Postman's offline mode</h2>
<p>Postman's documentation lists the <b>Scratch Pad</b> as deprecated and no longer supported, and it is gone from recent versions. Its replacement, the <b>lightweight API Client</b>, lets you send requests while signed out and keeps that work on your machine, but Postman's workspaces, shared collections and team features are tied to signing in to a Postman account.</p>
<p>Some people pin an old Postman version that still has Scratch Pad. That works for a while, but an old desktop app gets no security fixes, which matters for a tool that holds API keys.</p>

<h2 id="this-computer">This computer: Apiferry with no account</h2>
<p>The Apiferry desktop app's first screen offers two choices. Pick <b>This computer</b>:</p>
<ul>
  <li><b>No account, no sign-in, no email.</b> You go straight to your workspace.</li>
  <li><b>Everything stays on your PC.</b> The same server the team version uses runs inside the app, on <code>127.0.0.1</code> only, and saves to your own data folder.</li>
  <li><b>Full collections</b>, folders, environments, globals, history, saved examples, <code>pm.*</code> scripts and tests, and the collection runner. It is not a cut-down mode.</li>
  <li><b>No network needed</b> except for the APIs you call. Requests go straight from your PC, so <code>localhost</code> and internal addresses work.</li>
  <li><b>No telemetry.</b> The app doesn't phone home.</li>
</ul>

<h2 id="setup">Set it up</h2>
<ol>
  <li><a href="install.html#client">Download the desktop app</a> for Windows, macOS or Linux. It is one native program.</li>
  <li>Open it and click <b>Work on this computer</b>.</li>
  <li>Import your Postman exports with <kbd>Ctrl</kbd>+<kbd>O</kbd>. <a href="blog/migrate-from-postman.html">How to export from Postman →</a></li>
</ol>

<h2 id="air-gapped">A team on a network with no internet</h2>
<p>Need to share collections in a lab or a locked-down office? Run the <a href="blog/self-hosted-postman-alternative.html">team server</a> on one machine inside that network. Teammates connect to its local address, accounts live on that server, and nothing ever needs to reach the internet. Packages can be copied in on a USB stick: the desktop app and the server are each one file.</p>

<h2 id="later">Later: share without starting over</h2>
<p>If you start alone and your team joins later, export your collections from <b>This computer</b> and import them on the team server. The desktop app remembers both, so you can keep personal work local and team work on the server.</p>
''',
     faq=[("Can I use Apiferry without creating an account?",
           "Yes. Choose This computer when the desktop app starts. There is no sign-in; collections are saved in your own data folder."),
          ("Does Apiferry work fully offline?",
           "Yes. This computer mode needs no internet connection; only the APIs you call need to be reachable. A team server also works on a network with no internet."),
          ("Is Postman's Scratch Pad still available?",
           "No. Postman's documentation lists the Scratch Pad as deprecated and no longer supported; its lightweight API Client sends requests while signed out, while workspaces and team features need a Postman account."),
          ("Does Apiferry collect usage data?",
           "No. Apiferry has no telemetry.")],
     related=["lightweight-postman-alternative", "migrate-from-postman"])

# ---- 5. lightweight, native Rust
post("lightweight-postman-alternative", "Lightweight Postman alternative: native Rust, no Electron",
     'A lightweight Postman alternative, <span class="grad">drawn natively in Rust.</span>',
     "Why Electron API clients feel heavy, what a native Rust app does differently, and measured memory, start-up time, CPU and size of Apiferry, Postman, Insomnia and Yaak on the same PC, for Windows, macOS and Linux.",
     "lightweight &amp; native",
     "Most desktop API clients are a web page inside a browser engine. That is why they can take seconds to open and hundreds of megabytes to sit idle. Apiferry's desktop app takes a different route: no web engine at all.",
     '''
<h2 id="weight">Where the weight comes from</h2>
<ul>
  <li><b>Electron apps</b> (Postman, Insomnia, Bruno) ship a private copy of Chromium and Node.js in every install, and run several processes: a main process, renderers, a GPU process, utilities. Each JavaScript heap has a garbage collector that keeps memory around.</li>
  <li><b>Tauri apps</b> (Yaak, for example) borrow the web engine your system already has (WebView2, WebKit or WebKitGTK). The download is much smaller, but a web engine still runs the interface.</li>
  <li><b>A native app</b> draws its own window. Apiferry uses <b>egui</b>, a Rust GUI library that paints on the GPU: no HTML, no CSS engine, no JavaScript runtime for the interface. It runs as one process.</li>
</ul>

<h2 id="numbers">Measured on the same PC</h2>
<p>Same machine, same day, fresh profiles, median of several launches, with a script anyone can rerun. Lower is better everywhere.</p>
''' + measured(["idle", "ready", "cpu", "disk", "procs"], "Measured results") + '''
<p>Against Postman, Apiferry uses ''' + X("idle", "Postman") + ''' less memory at idle and is ''' + X("ready", "Postman") + ''' faster to a usable window. <a href="benchmarks.html">Method, raw data and the script →</a></p>

<h2 id="idle">Idle really means idle</h2>
<p>An API client spends most of its life waiting while you read a response. Apiferry's window repaints only on input, a network event or a running animation: no timers, no polling. On our test PC it used ''' + N("cpu", "", 1) + '''% of one core while idle; Postman used ''' + N("cpu", "Postman", 1) + '''%. On a laptop that is battery; on a shared remote desktop it is everyone's CPU.</p>

<h2 id="not-less">Light, not limited</h2>
<p>Being small isn't the same as doing less. The desktop app has collections and folders with inherited auth, environments and globals, <code>pm.*</code> pre-request and test scripts (run in QuickJS, started only when a script exists), a collection runner, REST, GraphQL, WebSocket, Socket.IO, gRPC and MQTT, cookies, code snippets, a command palette, and every common Postman shortcut. The <b>This computer</b> mode even carries the whole server inside the same program.</p>

<h2 id="linux">On Linux, and on old hardware</h2>
<p>Linux gets the same app as Windows and macOS: a <code>.deb</code> for Ubuntu, Debian and Mint, a <code>.tar.gz</code> for any x86_64 distro, and a one-line installer that adds a menu entry. It runs on X11 and Wayland and links only the C library at build time, loading the window system's libraries when it starts. Our test machine is a 2017 quad-core desktop with 8 GB of RAM, exactly the kind of PC where Electron clients feel slow.</p>

<h2 id="why-rust">Why Rust in particular</h2>
<p>No garbage collector means memory is freed the moment it's no longer used, instead of piling up between collections. Memory safety rules out whole classes of crashes. And the same language runs the desktop app, the team server and the browser UI (compiled to WebAssembly), so a fix lands everywhere at once. <a href="why-rust.html">More on why Rust →</a></p>
''',
     faq=[("What is the most lightweight Postman alternative?",
           "Look for an app that doesn't bundle a browser engine. Apiferry's desktop app is drawn natively in Rust with egui, with no Electron and no WebView, and runs as a single process. The benchmarks page has measured numbers next to Postman, Insomnia and Yaak."),
          ("Is Apiferry an Electron app?",
           "No. The desktop app is native Rust (egui). It does not use Electron or a WebView."),
          ("Does Apiferry run on Linux?",
           "Yes. There is a .deb for Ubuntu, Debian and Mint, a .tar.gz for other x86_64 distributions, and a one-line installer. It works on X11 and Wayland."),
          ("Is there a browser version?",
           "Yes. The team server serves Apiferry's web UI, written in Rust and compiled to WebAssembly, so teammates can work from any browser.")],
     related=["postman-vs-insomnia-vs-yaak", "postman-offline-without-login"])

# ---- 6. comparison
post("postman-vs-insomnia-vs-yaak", "Postman vs Insomnia vs Yaak vs Apiferry: compared and measured",
     'Postman vs Insomnia vs Yaak vs Apiferry, <span class="grad">measured.</span>',
     "A factual comparison of four desktop API clients: what each is built with, licence, where your data lives and how teams share, plus idle memory, start-up time, CPU and install size measured on the same PC.",
     "comparison",
     "Four desktop API clients, compared on facts rather than adjectives: how they're built, what they cost a team, where your collections live, and how heavy each one is, measured on one PC with one script.",
     '''
<h2 id="facts">At a glance</h2>
<div class="scroll" tabindex="0" role="region" aria-label="Facts"><table class="cmp">
  <tr><td></td><th scope="col">Postman</th><th scope="col">Insomnia</th><th scope="col">Yaak</th><th scope="col">Apiferry</th></tr>
  <tr><td class="k">Built with</td><td>Electron</td><td>Electron</td><td>Tauri (Rust + React in the system WebView)</td><td class="us">Native Rust (egui), no WebView</td></tr>
  <tr><td class="k">Source</td><td>Proprietary</td><td>Open source (Apache 2.0)</td><td>Open source (MIT); the prebuilt app needs a paid licence for commercial use</td><td class="us">Open source (MIT), free for any use</td></tr>
  <tr><td class="k">Where collections live</td><td>Postman's cloud</td><td>Local, Git, or Kong's cloud</td><td>Local files, Git-friendly</td><td class="us">Your own server, or just your PC</td></tr>
  <tr><td class="k">Team sharing</td><td>Paid plans (Free is one user)</td><td>Cloud or Git sync; limits depend on the plan</td><td>Through Git or shared folders</td><td class="us">Self-hosted server, live sync, roles, unlimited users</td></tr>
  <tr><td class="k">Account needed</td><td>For collections and teams</td><td>For cloud and Git sync</td><td>No</td><td class="us">No (This computer); team server has its own accounts</td></tr>
  <tr><td class="k">Browser access</td><td>Postman web app</td><td>No</td><td>No</td><td class="us">Web UI served by your team server</td></tr>
  <tr><td class="k">Postman-style <code>pm.*</code> scripts</td><td>The original</td><td>Pre-request and after-response scripts with a Postman-like API</td><td>Template functions and plugins</td><td class="us"><code>pm.*</code> pre-request and test scripts</td></tr>
</table></div>
<p>Every feature with a check mark, from protocols and scripts to mock servers and MCP, with a source for each row: <a href="compare.html">the full feature comparison</a>.</p>
<p class="small">Licences and plans change; check each vendor's pricing page before deciding. Yaak's licence terms are on <a href="https://yaak.app/pricing" rel="noopener">yaak.app/pricing</a>, Insomnia's on <a href="https://insomnia.rest/pricing" rel="noopener">insomnia.rest/pricing</a>.</p>

<h2 id="measured">Measured on the same PC</h2>
<p>Same machine, fresh profiles, signed out, median of several launches, measured with <a href="[[REPO]]/blob/main/scripts/bench-desktop.py">a script in the repository</a>. Lower is better.</p>
''' + measured(["idle", "peak", "ready", "cpu", "disk", "download", "procs"], "Measured results, all four apps") + '''
<p>Charts, the method and the raw data for every run: <a href="benchmarks.html">benchmarks</a>.</p>

<h2 id="pick">Which one should you pick?</h2>
<h3>Postman</h3>
<p>The most complete platform: Flows, the public API Network, cloud monitors, a large integration list and enterprise support. Pick it if your organisation uses those and is happy to pay per seat.</p>
<h3>Insomnia</h3>
<p>A capable open-source client from Kong, with a design-first OpenAPI editor, plugins, and Git sync. Pick it if you design specs first or already use Kong.</p>
<h3>Yaak</h3>
<p>A polished, fast-feeling client from Insomnia's original author, built with Tauri, that stores data as files that fit in Git. Pick it if you work alone or share through a Git repository, and buy a licence if you use it at work.</p>
<h3>Apiferry</h3>
<p>A Postman-style client drawn natively in Rust, with a self-hosted team server. Pick it if you want Postman's habits without its weight or its seat pricing, and want your team's collections on a server you control. <a href="vs-postman.html">Apiferry vs Postman</a> · <a href="vs-insomnia.html">Apiferry vs Insomnia</a></p>

<h2 id="bruno">And Bruno?</h2>
<p>Bruno is a popular open-source client that stores every request as a plain-text file in your repository, so a team shares collections through Git reviews rather than a sync server. It is built on Electron. We haven't measured it on our test PC, so it isn't in the table. If your team wants requests reviewed in pull requests, Bruno's model is a good fit; if you want live sync and roles without Git, a sync server like Apiferry's suits better.</p>
''',
     faq=[("Which API client is the lightest?",
           "The benchmarks page has the numbers for all four, measured on one PC. As a rule, a native app needs less than a Tauri app, which borrows the system web engine, and a Tauri app needs less than an Electron app, which bundles its own browser."),
          ("Is Yaak free?",
           "Yaak's source code is MIT-licensed. According to Yaak's pricing page, commercial use of the prebuilt app needs a paid licence."),
          ("Which Postman alternative is best for teams?",
           "If you want live sync, roles and unlimited users without per-seat pricing, a self-hosted server like Apiferry's fits. If your team prefers to share requests through Git reviews, Bruno or Yaak fit that workflow."),
          ("Is Bruno an Electron app?",
           "Yes. Bruno is built on Electron and stores collections as plain-text files meant for Git.")],
     related=["lightweight-postman-alternative", "postman-alternative-free-for-teams"])


def render_post(p):
    file = f"blog/{p['slug']}.html"
    mins = max(2, round((words(p["body"]) + sum(words(a) for _, a in p["faq"])) / 220))
    faq = ""
    if p["faq"]:
        faq = ('<h2 id="faq">Questions people ask</h2><div class="faq">'
               + "".join(f"<details><summary>{q}</summary><p>{a}</p></details>" for q, a in p["faq"]) + "</div>")
    rel = [q for q in POSTS if q["slug"] in p["related"]]
    related = ('<section class="related">' + head("read next", "Keep reading") + '<div class="morelinks">'
               + "".join(f'<a class="rv" href="blog/{q["slug"]}.html"><i>blog/{q["slug"]}</i><b>{re.sub("<[^>]+>", "", q["h1"])}</b><span>{q["desc"]}</span></a>' for q in rel)
               + '<a class="rv" href="benchmarks.html"><i>benchmarks.html</i><b>Full benchmarks</b><span>Every number, the machine, the method and the script to rerun it.</span></a>'
               + '<a class="rv" href="install.html"><i>install.html</i><b>Install Apiferry</b><span>Desktop app for Windows, macOS and Linux, and the team server.</span></a>'
               + "</div></section>")
    url = url_of(file)
    plain_h1 = re.sub("<[^>]+>", "", p["h1"])
    ld = [{"@context": "https://schema.org", "@type": "BlogPosting", "headline": p["title"], "description": p["desc"],
           "datePublished": PUBLISHED, "dateModified": UPDATED, "url": url, "mainEntityOfPage": url, "inLanguage": "en",
           "author": {"@type": "Organization", "name": "Apiferry", "url": SITE_URL},
           "publisher": {"@type": "Organization", "name": "Apiferry", "url": SITE_URL},
           "isPartOf": {"@type": "Blog", "name": "Apiferry guides", "url": url_of("blog/index.html")}},
          {"@context": "https://schema.org", "@type": "BreadcrumbList", "itemListElement": [
              {"@type": "ListItem", "position": 1, "name": "Apiferry", "item": SITE_URL},
              {"@type": "ListItem", "position": 2, "name": "Guides", "item": url_of("blog/index.html")},
              {"@type": "ListItem", "position": 3, "name": plain_h1, "item": url}]}]
    if p["faq"]:
        ld.append({"@context": "https://schema.org", "@type": "FAQPage", "mainEntity": [
            {"@type": "Question", "name": q, "acceptedAnswer": {"@type": "Answer", "text": a}} for q, a in p["faq"]]})
    body = (f'''
  <header class="page-hero post">
    <p class="eyebrow"><a href="blog/index.html">guides</a> · {p["eyebrow"]}</p>
    <h1>{p["h1"]}</h1>
    <p class="lead">{p["lead"]}</p>
    <p class="meta"><time datetime="{PUBLISHED}">{PUBLISHED}</time> · {mins} min read</p>
  </header>
  <article class="prose">
{p["body"]}
{faq}
  </article>
''' + related + GET)
    page(file, p["title"], p["desc"], body, num=False, kind="article", ld=ld)


for p in POSTS:
    render_post(p)

page("blog/index.html", "Apiferry guides: Postman alternatives, migration and self-hosting",
     "Guides for developers switching API clients: migrating from Postman, a free Postman alternative for teams, self-hosting, working offline without an account, and measured comparisons of Postman, Insomnia, Yaak and Apiferry.",
     '''
  <header class="page-hero">
    <p class="eyebrow">guides</p>
    <h1>Switching API clients, <span class="grad">without the guesswork.</span></h1>
    <p class="lead">Practical guides for the questions developers search for when Postman stops fitting: how to move, how to share with a team for free, how to self-host, how to work offline, and how the clients really compare.</p>
  </header>
  <section class="first">
    <div class="morelinks">''' + "".join(
        f'<a class="rv" href="blog/{p["slug"]}.html"><i>{p["eyebrow"]}</i><b>{re.sub("<[^>]+>", "", p["h1"])}</b><span>{p["desc"]}</span></a>' for p in POSTS) + '''
    </div>
  </section>
''' + MORE + GET, num=False, ld=[{"@context": "https://schema.org", "@type": "Blog", "name": "Apiferry guides", "url": url_of("blog/index.html"),
     "description": "Guides for developers switching API clients.",
     "blogPost": [{"@type": "BlogPosting", "headline": p["title"], "url": url_of(f"blog/{p['slug']}.html"), "datePublished": PUBLISHED} for p in POSTS]}])


with open(os.path.join(SITE, "sitemap.xml"), "w", encoding="utf-8") as f:
    f.write('<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n')
    for p in PAGES:
        f.write(f"  <url><loc>{url_of(p)}</loc><lastmod>{UPDATED}</lastmod></url>\n")
    f.write("</urlset>\n")
with open(os.path.join(SITE, "robots.txt"), "w", encoding="utf-8") as f:
    f.write(f"User-agent: *\nAllow: /\n\nSitemap: {SITE_URL}sitemap.xml\n")
print("site pages written")
