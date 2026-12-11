#!/usr/bin/env python3
"""Generate the static site pages (site/*.html) from one shared header/footer.
Numbers are NOT written here: pages read them from site/assets/data.js at load time.
What is written here is the layout those numbers land in (rows, labels, and a dash where a number
goes), so every page has its final size before any script runs and still reads without JavaScript.
  python3 scripts/site-pages.py
"""
import json, os, re

REPO = "https://github.com/saikatnjm/apiferry"
REL = REPO + "/releases/latest"
SITE_URL = "https://saikatnjm.github.io/apiferry/"
SITE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "site")
LOGO = '''<svg width="24" height="24" viewBox="0 0 32 32" aria-hidden="true"><defs><linearGradient id="lg" x1="0" x2="1"><stop offset="0" stop-color="#22d3ee"/><stop offset="1" stop-color="#a78bfa"/></linearGradient></defs><rect x="12" y="7" width="9" height="6" rx="1.5" fill="url(#lg)" opacity=".75"/><path d="M3 14 H29 L25.5 22 H6.5 Z" fill="url(#lg)"/><path d="M3 26 q3.25 -2.5 6.5 0 t6.5 0 t6.5 0 t6.5 0" fill="none" stroke="url(#lg)" stroke-width="2" stroke-linecap="round"/></svg>'''
ICON = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Crect x='12' y='7' width='9' height='6' rx='1.5' fill='%2322d3ee' opacity='.75'/%3E%3Cpath d='M3 14 H29 L25.5 22 H6.5 Z' fill='%2322d3ee'/%3E%3Cpath d='M3 26 q3.25 -2.5 6.5 0 t6.5 0 t6.5 0 t6.5 0' fill='none' stroke='%2322d3ee' stroke-width='2' stroke-linecap='round'/%3E%3C/svg%3E"
NAV = [("benchmarks.html", "Benchmarks"), ("vs-postman.html", "vs Postman"), ("vs-insomnia.html", "vs Insomnia"), ("why-rust.html", "Why Rust"), ("connect.html", "Connect")]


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
        return ([(a["name"], bool(a.get("us"))) for a in d["apps"]], [(u, k) for _, u, k in d["server"]], [k for k, _ in d["breakdown"]])
    except Exception as e:  # keep generating: these are the rows of the data.js this was written against
        print(f"note: could not read the row layout from data.js ({e}); using the built-in one")
        return ([("Apiferry", True), ("Postman", False), ("Insomnia", False)],
                [("ms", "server startup"), ("MB", "server memory at idle"), ("MB", "with a 5,000-request workspace"), ("ms", "save → teammate's screen (p50)"), ("ms", "import 5,000 requests"), ("MB", "the whole server + web app, one file")],
                ["System web engine (WebKitGTK, shared with Tauri)", "Web engine network process", "Python test window (stand-in for the Tauri shell)", "Apiferry server (Rust)"])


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
    ("ok", "  ✓ ready in 12 ms · 9 MB of RAM · one 13 MB file"), None,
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
        bars = "".join(f'<div class="bar{" us" if us else ""}"><span class="n">{n}</span><span class="rail"><i class="b" data-w="{k}:{n}"></i></span><span class="v" data-v="{k}:{n}:{d}">—</span></div>' for n, us in APPS)
        cards += (f'<div class="card chart hud rv" data-k="{k}"><h3>{title}</h3><p class="hint">{hint}</p>{bars}'
                  f'<p class="x">Apiferry: <b class="grad" data-x="{k}">—×</b> {"faster" if k == "ready" else "less"} than the next best</p></div>')
    return f'<div class="charts">{cards}</div>'


def board():
    """The home page's benchmark board: installed size drawn to scale (square areas), then the ratio and
    bars for memory, CPU and start-up. site.js sizes the squares (--q) and bars (--w) from data.js."""
    def sq(n, us):
        return (f'<div class="blk{" us" if us else ""}"><i data-sq="disk:{n}"></i><b>{n}</b>'
                f'<span><span data-v="disk:{n}:0">—</span> MB</span></div>')
    def vs(k, what):
        _, _, d = CHARTS[k]
        bars = "".join(f'<div class="bar{" us" if us else ""}"><span class="n">{n}</span><span class="rail"><i class="b" data-w="{k}:{n}"></i></span><span class="v" data-v="{k}:{n}:{d}">—</span></div>' for n, us in APPS)
        unit = {"idle": "MB", "cpu": "% CPU", "ready": "s"}[k]
        return (f'<div class="vs" data-k="{k}"><div class="vs-h"><p class="x grad" data-x="{k}" data-cu>—×</p>'
                f'<p class="k">{what}<small>{unit}, lower is better</small></p></div>{bars}</div>')
    blocks = "".join(sq(n, us) for n, us in APPS)
    return (f'<div class="board term hud rv" data-anim><i class="orbit" aria-hidden="true"></i><div class="tbar">{LED}<b>apiferry-bench --same-pc</b><span>Postman 11.71.7 · Insomnia 13.5.0 · Apiferry 0.1.0 · real measurements</span></div>'
            f'<div class="board-grid"><div class="scale"><p class="lab">installed size · drawn to scale</p>'
            f'<p class="x grad" data-x="disk" data-cu>—×</p><p class="k">smaller than Postman, the lighter of the two</p>'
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
         ("Built for AI", "MCP server · Claude can send requests")]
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
            + '<b>Apiferry</b><span>Rust · tokio · axum</span></div>')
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
    return (f'<div class="term race hud rv"><div class="tbar">{LED}<b>bench/results.jsonl</b><button class="replay" id="replay" type="button">↻ replay</button><span class="clock" id="clock">0.00 s</span></div>'
            f'<div id="lanes">{lanes}</div><p class="small cap">{caption}</p></div>')


def stats():
    return '<div class="stats" id="stats">' + "".join(f'<div class="stat hud rv"><div class="v"><span data-f="v" data-cu>—</span><small data-f="u">{u}</small></div><p class="k" data-f="k">{k}</p></div>' for u, k in SERVER) + "</div>"


def breakdown():
    return '<div class="card hud rv" id="breakdown">' + "".join(f'<div class="bd{" us" if "Apiferry" in k else ""}"><span class="n" data-f="k">{k}</span><span class="rail"><i class="b"></i></span><span class="v"><span data-f="v">—</span> MB</span></div>' for k in BREAKDOWN) + "</div>"


def results_table():
    cols = [("version", "Version", "s"), ("window", "First window (s)", 2), ("ready", "Ready (s)", 1), ("idle", "Idle memory (MB)", 0), ("peak", "Peak (MB)", 0), ("cpu", "Idle CPU (%)", 1), ("procs", "Processes", 0), ("disk", "On disk (MB)", 0), ("download", "Download (MB)", 0)]
    rows = "".join(f'<tr class="{"us" if us else "them"}"><th scope="row">{n}</th>' + "".join(f'<td data-v="{k}:{n}:{d}">—</td>' for k, _, d in cols) + "</tr>" for n, us in APPS)
    return ('<div class="scroll rv" tabindex="0" role="region" aria-label="All results"><table class="cmp num"><tr><td></td>' + "".join(f'<th scope="col">{h}</th>' for _, h, _ in cols) + f"</tr>{rows}</table></div>")


def multi(label, key, text):
    """A readout tile: small label, the big ratio (counts up once), what it means."""
    return f'<div class="multi hud rv"><p class="lab">{LED}{label}</p><p class="x grad" data-x="{key}" data-cu>—×</p><p class="k">{text}</p></div>'


def v(key, app="", d=0):
    return f'<b data-v="{key}:{app}:{d}">—</b>'


def stack(us, title, layers, status):
    rows = "".join(f"<li><span>{a}</span><i></i><span>{b}</span></li>" for a, b in layers)
    return (f'<div class="term stack{" us" if us else ""} hud rv"><div class="tbar">{LED}<h3>{title}</h3></div>'
            f'<ul class="tree">{rows}</ul><p class="sbar"><b>{"RUST" if us else "ELECTRON"}</b>{status}</p></div>')


DL = REPO + "/releases/latest/download/"
OS_ICON = {
    "windows": '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true" fill="currentColor"><path d="M3 5.5 10.5 4.5v6.6H3zM11.5 4.4 21 3v8.1h-9.5zM3 12.1h7.5v6.5L3 17.6zM11.5 12.1H21V21l-9.5-1.3z"/></svg>',
    "mac": '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true" fill="currentColor"><path d="M16.4 12.6c0-2.3 1.9-3.4 2-3.5-1.1-1.600-2.800-1.800-3.400-1.800-1.400-.1-2.800.9-3.500.9s-1.800-.8-3-.8C6.900 7.400 5.500 8.300 4.700 9.700c-1.600 2.800-.4 6.900 1.200 9.200.8 1.100 1.700 2.300 2.900 2.300 1.200 0 1.600-.7 3-.7s1.800.7 3 .7 2-1.100 2.800-2.200c.9-1.300 1.200-2.500 1.200-2.600-.1 0-2.400-.9-2.400-3.800zM14.100 5.800c.6-.8 1.100-1.900.9-3-.9 0-2.100.6-2.700 1.400-.6.700-1.100 1.800-1 2.900 1.100.1 2.200-.5 2.800-1.300z"/></svg>',
    "linux": '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2.500"/><path d="m7 9 3 3-3 3M12.500 15H17"/></svg>',
}


def downloads(kind="home"):
    """One-click desktop downloads. File names are stable copies made by .github/workflows/release.yml, so
    releases/latest/download/<name> always points at the newest release. site.js highlights the visitor's OS."""
    def b(os_, name, label, sub, file):
        return f'<a class="dl" data-os="{os_}" href="{DL}{file}" download><span class="dli">{OS_ICON[os_]}</span><span><b>{label}</b><small>{sub}</small></span></a>'
    btns = (b("windows", "Windows", "Download for Windows", "64-bit · .exe installer", "Apiferry-windows-x64-setup.exe")
            + b("mac", "macOS", "Download for macOS", "Apple Silicon · .dmg", "Apiferry-macos-aarch64.dmg")
            + b("linux", "Linux", "Download for Linux", "x86_64 · .AppImage", "Apiferry-linux-x86_64.AppImage"))
    more = (f'<span data-os="windows"><a href="{DL}Apiferry-windows-x64.msi" download>.msi</a></span>'
            f'<span data-os="mac"><a href="{DL}Apiferry-macos-x64.dmg" download>Intel Mac (.dmg)</a></span>'
            f'<span data-os="linux"><a href="{DL}Apiferry-linux-x86_64.deb" download>.deb (Ubuntu, Mint, Debian)</a></span>')
    return (f'<div class="dls" id="downloads"><p class="dl-h">Desktop app · free</p><div class="dlrow">{btns}</div>'
            f'<p class="small dlmore">Also: {more}<a href="{REL}">Other downloads (all releases)</a></p></div>')


MORE = '''
  <section>
    ''' + head("go deeper", 'Compare it <span class="grad">yourself.</span>') + '''
    <div class="morelinks">
      <a class="rv" href="benchmarks.html"><i>benchmarks.html</i><b>Full benchmarks</b><span>Every number, the machine, the method and the script to rerun it.</span></a>
      <a class="rv" href="vs-postman.html"><i>vs-postman.html</i><b>Apiferry vs Postman</b><span>What's the same, what's lighter, and when Postman is still the better pick.</span></a>
      <a class="rv" href="vs-insomnia.html"><i>vs-insomnia.html</i><b>Apiferry vs Insomnia</b><span>Two open-source clients, very different weights.</span></a>
      <a class="rv" href="why-rust.html"><i>why-rust.html</i><b>Why Rust</b><span>No bundled browser, no garbage collector, one 13 MB file.</span></a>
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
          <li><b>Alone?</b> Run it on your own PC. Nothing leaves your machine.</li>
          <li><b>Team?</b> Run it on any box, even a Raspberry Pi, and invite people with a link.</li>
          <li><b>On the internet?</b> Free HTTPS with Cloudflare Tunnel, Caddy or Tailscale.</li>
          <li><b>AI?</b> Create a token and connect Claude over MCP.</li>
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


def page(file, title, desc, body, num=True):
    # Google Search Console ownership check (main page only)
    verify = '<meta name="google-site-verification" content="RF5trxrdZtkytEnmTEsT2Wl1QqtxB0JtmKpjnZm3wFc">\n' if file == "index.html" else ""
    canonical = f'<link rel="canonical" href="{SITE_URL}{"" if file == "index.html" else file}">'
    here = lambda href: ' aria-current="page"' if href == file else ""
    links = "".join(f'<a href="{h}"{here(h)}>{t}</a>' for h, t in NAV)
    # every command gets a wrapper for its copy button (added by site.js, positioned inside the padding)
    body = re.sub(r'<pre class="cmd[^"]*">.*?</pre>', lambda m: f'<div class="cmdw">{m.group(0)}</div>', body, flags=re.S)
    body = body.replace("[[REPO]]", REPO).replace("[[REL]]", REL).replace("[[SITE_URL]]", SITE_URL)
    html = f'''<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<meta name="description" content="{desc}">
{verify}{canonical}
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
  <p class="sbar"><b>NORMAL</b><span>{file}</span><a href="{REPO}">GitHub</a><a href="{REPO}/blob/main/docs/mcp.md">Connect Claude (MCP)</a><a href="{REPO}/blob/main/LICENSE">MIT license</a><a class="coffee" href="https://buymeacoffee.com/njmsaikat" target="_blank" rel="noopener">☕ Buy me a coffee</a></p>
  <p class="legal">Apiferry is an independent, MIT-licensed project built in Rust. Not affiliated with Postman, Inc. or Kong Inc. (Insomnia); their names are trademarks of their owners and are used only to say what was measured.</p>
</footer>
</body>
</html>
'''
    with open(os.path.join(SITE, file), "w", encoding="utf-8") as f:
        f.write(html)


# ------------------------------------------------------------------ index
page("index.html", "Apiferry — open-source Postman alternative, written in Rust",
     "Apiferry is a free, open-source, self-hosted Postman alternative with a Postman-style interface, written in Rust. 50x smaller and 13x less idle CPU than Postman, measured on the same PC.",
     '''
  <header class="hero3" data-anim>
    <a class="pill" href="why-rust.html">''' + LED + '''<b>100% Rust</b><span>no Electron · no bundled Chromium · no garbage collector</span><em>Why it matters →</em></a>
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
    ''' + head("why it's this light", 'Rust all the way down. <span class="grad">No browser inside.</span>', "Postman and Insomnia ship a private copy of Chromium and Node.js in every install. Apiferry is native Rust: it uses the web engine your system already has and frees memory the moment it is done with it.") + '''
    <div class="stacks">
      ''' + stack(False, "Postman &amp; Insomnia (Electron)", [("Private copy of Chromium", "in every install"), ("Node.js runtime", "GC heap per process"), ("Large JavaScript UI", "parsed on every start")], "<span>bundled browser</span><span>garbage collector</span>") + '''
      ''' + stack(True, "Apiferry (Rust)", [("System web engine (Tauri)", "already on your OS"), ("Native Rust, no GC", "memory freed instantly"), ("UI compiled to WebAssembly", "under 0.6 MB compressed")], "<span>no bundled browser</span><span>no garbage collector</span>") + '''
    </div>
    <p class="rv after"><a href="why-rust.html">Why Rust makes the difference →</a></p>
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
      <div class="feature rv"><h3>Built for AI</h3><p>A built-in MCP server lets Claude read, document, import and send your requests, and tell the team what it changed.</p></div>
    </div>
  </section>
''' + MORE + GET.replace('<div class="setup">', GET_HOME_DL + '<div class="setup">', 1))

# ------------------------------------------------------------------ benchmarks
page("benchmarks.html", "Apiferry benchmarks — measured against Postman and Insomnia",
     "Startup, memory, idle CPU and install size of Apiferry, Postman and Insomnia, measured on the same PC.",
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
  <section>
    ''' + head("memory breakdown", 'Where Apiferry\'s memory <span class="grad">actually goes</span>', "The desktop app couldn't be compiled on the test PC, so we measured the exact same pieces: the Apiferry server plus a WebKitGTK window, the engine Tauri uses on Linux. That test window is a Python script, which costs more than Tauri's small Rust shell will. We counted it anyway.") + '''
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
        <li><b>Install size</b>: the unpacked app folder (Postman snap, Insomnia AppImage unpacked, Apiferry binary). Apiferry uses the web engine that ships with the OS.</li>
        <li>Fresh profiles, signed out. Postman and Insomnia ran straight from their install folders with <code>--no-sandbox --ozone-platform=x11</code> so the script could see their windows.</li>
      </ul>
      <pre class="code" tabindex="0">python3 scripts/bench-desktop.py Postman  /snap/postman/current/usr/share/postman/postman --no-sandbox --ozone-platform=x11
python3 scripts/bench-desktop.py Insomnia ./squashfs-root/insomnia --no-sandbox --ozone-platform=x11
python3 scripts/bench-desktop.py Apiferry python3 scripts/webview-shell.py</pre>
    </div>
  </section>
''' + MORE)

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
    ''' + head("Apiferry 0.1 vs Postman 11.71", "Side by side") + '''
    <div class="scroll rv" tabindex="0" role="region" aria-label="Apiferry and Postman side by side"><table class="cmp">
      <tr><td></td><th scope="col">Apiferry 0.1</th><th scope="col">Postman 11.71</th></tr>
      <tr><td class="k">Built with</td><td class="us">Rust + the OS web engine (Tauri)</td><td>Electron (bundled Chromium + Node.js)</td></tr>
      <tr><td class="k">Installed size</td><td class="us"><span data-v="disk::0">—</span> MB<span class="win" data-x="disk:Postman">—×</span></td><td><span data-v="disk:Postman:0">—</span> MB</td></tr>
      <tr><td class="k">Memory at idle</td><td class="us"><span data-v="idle::0">—</span> MB<span class="win" data-x="idle:Postman">—×</span></td><td><span data-v="idle:Postman:0">—</span> MB</td></tr>
      <tr><td class="k">Processes</td><td class="us"><span data-v="procs::0">—</span></td><td><span data-v="procs:Postman:0">—</span></td></tr>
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
    ''' + head("being honest", "When Postman is still the better pick") + '''
    <p class="honest rv">Being honest helps you choose. Postman runs full JavaScript test scripts, and it has mock servers, monitors, Flows, a public API network and a large ecosystem. If your team depends on those, stay. Apiferry runs the common <code>pm.*.set</code> lines and has no-code captures today. Full scripting is on the roadmap.</p>
  </section>
  <section>
    ''' + head("migration", "Switch in a minute") + '''
    <div class="card rv"><ol class="steps">
      <li>In Postman: collection ⋯ → <b>Export</b> (v2.1). Environments: ⋯ → Export. Or export a full data dump from Settings.</li>
      <li>In Apiferry: drop the files anywhere in the window. Folders, auth, variables and examples come across.</li>
      <li>Invite your team with a link. Done.</li>
    </ol></div>
  </section>
''' + MORE + GET)

# ------------------------------------------------------------------ vs insomnia
page("vs-insomnia.html", "Apiferry vs Insomnia — two open-source clients, very different weights",
     "Apiferry compared with Insomnia: install size, memory, idle CPU and team sync.",
     '''
  <header class="page-hero">
    <p class="eyebrow">Apiferry vs Insomnia</p>
    <h1>Both open source. <span class="grad">One is <span data-x="disk:Insomnia">—×</span> smaller.</span></h1>
    <p class="lead">Insomnia is a good, open-source client, and it's built on Electron. Apiferry does the everyday work with native Rust and the web engine your OS already has, and adds a self-hosted team server.</p>
  </header>
  <div class="multis">
    ''' + multi("disk", "disk:Insomnia", "smaller on disk<br>" + v("disk") + " MB vs " + v("disk", "Insomnia") + " MB") + '''
    ''' + multi("download", "download:Insomnia", "smaller download<br>" + v("download") + " MB vs " + v("download", "Insomnia") + " MB") + '''
    ''' + multi("memory", "idle:Insomnia", "less memory at idle<br>" + v("idle") + " MB vs " + v("idle", "Insomnia") + " MB") + '''
    ''' + multi("cpu", "cpu:Insomnia", "less CPU while idle<br>" + v("cpu", "", 1) + "% vs " + v("cpu", "Insomnia", 1) + "% of a core") + '''
  </div>
  <section>
    ''' + head("Apiferry 0.1 vs Insomnia 13.5", "Side by side") + '''
    <div class="scroll rv" tabindex="0" role="region" aria-label="Apiferry and Insomnia side by side"><table class="cmp">
      <tr><td></td><th scope="col">Apiferry 0.1</th><th scope="col">Insomnia 13.5</th></tr>
      <tr><td class="k">Built with</td><td class="us">Rust + the OS web engine (Tauri)</td><td>Electron (bundled Chromium + Node.js)</td></tr>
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
    <p class="honest rv">Insomnia has gRPC, plugins and a design-first spec editor. If you need those, use it. Apiferry focuses on fast everyday REST and GraphQL work for teams, on hardware of any age.</p>
  </section>
''' + MORE + GET)

# ------------------------------------------------------------------ why rust
page("why-rust.html", "Why Rust — how Apiferry stays this light",
     "No bundled browser, no garbage collector, one 13 MB binary. How Rust makes Apiferry fast and light.",
     '''
  <header class="page-hero">
    <p class="eyebrow">Rust, end to end</p>
    <h1>Fast isn't a feature we added. <span class="grad">It's what it's made of.</span></h1>
    <p class="lead">The server, the sync engine, the importers and the user interface are all written in Rust. Here's what that buys you.</p>
  </header>
  <section class="first">
    ''' + head("what Rust buys you") + '''
    <div class="features">
      <div class="feature rv"><h3>No garbage collector</h3><p>Rust frees memory the moment it's no longer used. No GC heaps growing in the background, no pauses while you type.</p></div>
      <div class="feature rv"><h3>No bundled browser</h3><p>The desktop app uses the web engine already on your OS (Tauri). Electron apps ship their own Chromium in every install.</p></div>
      <div class="feature rv"><h3>UI in WebAssembly</h3><p>The interface is Rust compiled to WebAssembly (Leptos): under 0.6 MB compressed, with fine-grained updates instead of re-rendering whole screens.</p></div>
      <div class="feature rv"><h3>One 13 MB file</h3><p>The server, the web app and the database engine (SQLite) are one binary. No Node, no PostgreSQL, no Docker required.</p></div>
      <div class="feature rv"><h3>Async all the way</h3><p>Tokio and Axum handle thousands of connections on a couple of threads. Saves reach teammates in about 2 ms.</p></div>
      <div class="feature rv"><h3>Memory safe</h3><p>Whole classes of crashes and security bugs (use-after-free, data races) are ruled out by the compiler before the app ever runs.</p></div>
    </div>
  </section>
  <section>
    ''' + head("the stack", "What you're running") + '''
    <div class="stacks">
      ''' + stack(False, "Electron client", [("Bundled Chromium", "per app"), ("Node.js main process", "GC"), ("Renderer + GPU + utility processes", "GC each"), ("Large JS bundle", "parsed at start")], '<span>Postman: <span data-v="disk:Postman:0">—</span> MB · Insomnia: <span data-v="disk:Insomnia:0">—</span> MB on disk</span>') + '''
      ''' + stack(True, "Apiferry", [("OS web engine", "shared, already installed"), ("Rust core", "no GC"), ("WebAssembly UI", "under 0.6 MB compressed"), ("Embedded SQLite", "no DB server")], '<span>Apiferry: <span data-v="disk::0">—</span> MB on disk</span>') + '''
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
  <section>
    ''' + head("memory breakdown", "Where the desktop memory goes", "Most of it is the operating system's own web engine. Apiferry itself is a few megabytes.") + '''
    ''' + breakdown() + '''
  </section>
''' + MORE + GET)

# ------------------------------------------------------------------ install
page("install.html", "Install Apiferry — desktop app, browser and server",
     "How to install the Apiferry Postman alternative on Windows, macOS and Linux: desktop app, browser, and the self-hosted team server in one command.",
     '''
  <header class="page-hero">
    <p class="eyebrow">install</p>
    <h1>Up and running in <span class="grad">two minutes.</span></h1>
    <p class="lead">Apiferry has two parts. The <b>server</b> stores your collections and syncs your team. The <b>client</b> is the app you work in: a desktop app, or simply your browser. Everything is free.</p>
    <div class="toc"><a href="#which">Which do I need?</a><a href="#server">1 · Server</a><a href="#client">2 · Client</a><a href="#update">Update &amp; uninstall</a><a href="connect.html">Connect to a server →</a></div>
  </header>

  <section id="which" class="first">
    ''' + head("before you start", "Which do I need?") + '''
    <div class="guide-grid">
      <div class="card rv"><h3>Just me</h3><p class="small">Install the <b>server</b> on your own PC and open it in your browser. Nothing leaves your machine. Add the desktop app if you like.</p></div>
      <div class="card rv"><h3>My team, office network</h3><p class="small">One person installs the <b>server</b> on a PC or box everyone can reach. Everyone else installs only the <b>desktop app</b> (or uses a browser) and connects to it.</p></div>
      <div class="card rv"><h3>My team, over the internet</h3><p class="small">Same as above, then put the server behind free HTTPS. See <a href="connect.html#internet">Connect → over the internet</a>.</p></div>
    </div>
    <p class="note rv"><b>My team already has a server.</b> Skip to <a href="#client">step 2</a>: install the desktop app and enter the address your admin gave you.</p>
  </section>

  <section id="server">
    ''' + head("step 1", 'Install the <span class="grad">server</span>', "One 13 MB program with the web app built in. No database server, no Node, no admin rights needed.") + '''
    <div class="card rv">
      ''' + ostabs("srv", [
         ("linux", "Linux", '''<ol class="steps">
        <li><h3>Install</h3><p>Downloads the right build for your CPU (Intel/AMD or ARM, including a Raspberry Pi with a 64-bit OS), checks its SHA-256, and puts it in <code>~/.local/bin</code>. Works on any distro, old or new.</p>
          <pre class="cmd">curl -fsSL [[SITE_URL]]install.sh | sh</pre>
          <p>Want it running in the background and starting by itself after a reboot? Add <code>--service</code> (needs systemd, which Ubuntu, Mint, Debian and Fedora have):</p>
          <pre class="cmd">curl -fsSL [[SITE_URL]]install.sh | sh -s -- --service</pre></li>
        <li><h3>Start it</h3><pre class="cmd">apiferry-server</pre><p>It prints a local address, a <b>team address</b> to share, and a one-time <b>setup code</b>.</p></li>
        <li><h3>Create the admin account</h3><p>On the server PC, open <code>http://localhost:8080</code>. A new server shows <b>Create the admin account</b>: enter your name, email and a password. That account is the admin. No setup code is needed on the server PC itself. Creating it from another computer asks for the <b>setup code</b>; to see it on the server PC, run:</p>
          <pre class="cmd">apiferry-server --setup-code</pre>
          <p class="small">It asks you to <b>sign in</b> instead? Then this server already has accounts, for example from an earlier install, whose data is kept on update. Sign in with that admin account, or see <a href="#first-signin">First sign-in</a>.</p></li>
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
        <li><h3>Build and run</h3><p>From a clone of the repository:</p>
          <pre class="cmd">git clone [[REPO]].git &amp;&amp; cd apiferry &amp;&amp; docker compose up -d</pre></li>
        <li><h3>Get the setup code</h3><pre class="cmd">docker compose exec apiferry apiferry-server --setup-code</pre><p>It is also in <code>setup-code.txt</code> in the data folder until the admin account exists.</p></li>
        <li><h3>Create the admin account</h3><p>Open <code>http://&lt;server&gt;:8080</code>. Data lives in the Docker volume <code>apiferry_apiferry-data</code>.</p></li>
      </ol>''')]) + '''
    </div>
    <p class="small rv after">Options: <code>--port 8080</code>, <code>--host 127.0.0.1</code> (only this PC), <code>--data &lt;folder&gt;</code>, <code>--allow-signup</code>. Running it as a system service, backups and HTTPS: <a href="[[REPO]]/blob/main/docs/self-hosting.md">self-hosting guide</a>.</p>
  </section>

  <section id="client">
    ''' + head("step 2", 'Get the <span class="grad">client</span>', "Use either. Both look and work the same.") + '''
    <div class="guide-grid">
      <div class="card rv"><h3>Browser: nothing to install</h3>
        <p class="small">Open the server's address in Chrome, Edge, Firefox or Safari. Good for trying it out and for occasional users.</p>
        <p class="note"><b>Note:</b> in the browser, requests are sent <b>by the server</b>. So <code>localhost</code> means the server's machine, not yours. To call APIs running on your own PC, use the desktop app.</p></div>
      <div class="card rv"><h3>Desktop app: recommended</h3>
        <p class="small">Requests go straight from your PC, so <code>localhost</code> and office-network APIs just work. Small, because it uses your OS's built-in web engine.</p>
        <p><a class="btn primary" href="[[REL]]">Download the latest release</a></p></div>
    </div>
    <div class="card rv gap">
      ''' + downloads() + '''
      ''' + ostabs("app", [
         ("windows", "Windows", '''<ol class="steps">
        <li><h3>Download</h3><p>From <a href="[[REL]]">the latest release</a>: <code>Apiferry_…_x64-setup.exe</code> (or the <code>.msi</code>).</p></li>
        <li><h3>Install</h3><p>If SmartScreen says "Windows protected your PC", click <b>More info → Run anyway</b>. The app isn't code-signed yet; it's built in public by GitHub from this repository.</p></li>
        <li><h3>Connect</h3><p>Open Apiferry, enter your <b>server URL</b>, click <b>Connect</b> and sign in. <a href="connect.html">Details →</a></p></li>
      </ol>'''),
         ("mac", "macOS", '''<ol class="steps">
        <li><h3>Download</h3><p>From <a href="[[REL]]">the latest release</a>: <code>Apiferry_…_aarch64.dmg</code> for Apple Silicon (M1–M4), <code>Apiferry_…_x64.dmg</code> for Intel.</p></li>
        <li><h3>Install</h3><p>Open the <code>.dmg</code> and drag Apiferry to Applications. The app isn't notarized yet, so the first time, <b>right-click → Open</b>. If macOS says it's damaged, run:</p>
          <pre class="cmd">xattr -dr com.apple.quarantine /Applications/Apiferry.app</pre></li>
        <li><h3>Connect</h3><p>Enter your <b>server URL</b>, click <b>Connect</b>, sign in. <a href="connect.html">Details →</a></p></li>
      </ol>'''),
         ("linux", "Linux", '''<ol class="steps">
        <li><h3>Download</h3><p>From <a href="[[REL]]">the latest release</a>: <code>.deb</code> for Ubuntu, Mint and Debian, or the <code>.AppImage</code> for any distro.</p></li>
        <li><h3>Install</h3><pre class="cmd">sudo apt install ./Apiferry_*_amd64.deb</pre><p>Or for the AppImage: <code>chmod +x Apiferry*.AppImage</code> and run it.</p></li>
        <li><h3>Connect</h3><p>Enter your <b>server URL</b>, click <b>Connect</b>, sign in. <a href="connect.html">Details →</a></p></li>
      </ol>''')]) + '''
    </div>
  </section>

  <section id="update">
    ''' + head("later", "Update &amp; uninstall") + '''
    <div class="guide-grid">
      <div class="card rv" id="first-signin"><h3>First sign-in</h3><p class="small"><b>Create the admin account</b> appears only while the server has no accounts; it needs the setup code the server prints at start (<code>journalctl --user -u apiferry | grep "Setup code"</code> with <code>--service</code>). Then everyone else gets in through you: <b>Workspaces → + Create team</b>, then add them by email in <b>Members &amp; invites</b> (you are shown a temporary password once to pass on), or send an invite link. Already accounts there that you can't sign in to, from testing? Stop the server, move <code>apiferry.db*</code> out of the data folder, start it again, and you're back at <b>Create the admin account</b>.</p></div>
      <div class="card rv"><h3>Update the server</h3><p class="small">Run the install command again, then restart the server (with <code>--service</code> it restarts by itself). Your data stays where it is. Docker: <code>git pull &amp;&amp; docker compose up -d --build</code>.</p></div>
      <div class="card rv"><h3>Back up</h3><p class="small">Everything is one file, <code>apiferry.db</code>, in the data folder (the server prints it as <code>data:</code>): Linux <code>~/.local/share/apiferry</code>, macOS <code>~/Library/Application Support/Apiferry</code>, Windows <code>%LOCALAPPDATA%\\Apiferry</code>. Copy it while the server is stopped.</p></div>
      <div class="card rv"><h3>Uninstall</h3><p class="small">With <code>--service</code>, first: <code>systemctl --user disable --now apiferry &amp;&amp; rm ~/.config/systemd/user/apiferry.service</code>. Then delete <code>apiferry-server</code> (Linux/macOS: <code>~/.local/bin</code>, Windows: <code>%LOCALAPPDATA%\\Programs\\Apiferry</code>) and the data folder.</p></div>
    </div>
  </section>
''' + GET.replace('id="get"', 'id="get-more"'), num=False)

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
      <li><h3>Enter the server URL</h3><p>On first start, the app asks for the <b>Server URL</b>. Paste the team address, e.g. <code>http://192.168.1.20:8080</code> or <code>https://api.yourcompany.com</code>, and click <b>Connect</b>.</p></li>
      <li><h3>Sign in, or create the first account</h3><p>On a brand-new server you'll see <b>Create the admin account</b>. On the server PC itself no code is needed; from another computer, enter the <b>setup code</b> (on the server PC: <code>apiferry-server --setup-code</code>). Otherwise, sign in with the account your admin created or the one you made from an invite link.</p></li>
      <li><h3>Work</h3><p>Requests are sent <b>from your own PC</b>, so <code>localhost</code> and internal APIs work. The status bar shows "Requests sent from this PC".</p></li>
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
    <p class="small"><b>Team updates:</b> a "what I changed" feed with notifications, per workspace. It is off until the server's admin switches it on in ⚙ Settings.</p></div>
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
    ''' + head("Claude / AI", "7 · Connect Claude and other AI tools") + '''
    <div class="card rv"><p>Create a token in <b>⚙ Settings → AI / MCP · API tokens</b>. Apiferry shows the exact command, for example:</p>
      <pre class="cmd">claude mcp add --transport http apiferry https://your-server/mcp --header "Authorization: Bearer af_…"</pre>
      <p class="small">More: <a href="[[REPO]]/blob/main/docs/mcp.md">MCP guide</a>.</p></div>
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

PAGES = ["index.html", "install.html", "connect.html", "benchmarks.html", "vs-postman.html", "vs-insomnia.html", "why-rust.html"]
with open(os.path.join(SITE, "sitemap.xml"), "w", encoding="utf-8") as f:
    f.write('<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n')
    for p in PAGES:
        f.write(f"  <url><loc>{SITE_URL}{'' if p == 'index.html' else p}</loc></url>\n")
    f.write("</urlset>\n")
print("site pages written")
