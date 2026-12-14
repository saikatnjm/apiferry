#!/usr/bin/env python3
"""Write the numbers of site/assets/data.js into the site's HTML, so crawlers and readers without JavaScript see
real values instead of the "—" placeholders. It does what assets/site.js does at load time (same values, same
formatting) and site.js keeps running afterwards, overwriting them with the same text.

Run it after changing data.js or the page generator (scripts/site-pages.py):

    python3 scripts/prerender-site.py

Idempotent: elements are found by their data-* attribute, whatever they hold now. Only the text of those elements
changes (plus the zero-CPU hosts and the sections site.js would remove); nothing else in a file is touched.
Python 3 standard library only."""
import glob, html, json, math, os, re, sys
from decimal import Decimal, ROUND_HALF_EVEN

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SITE = os.path.join(ROOT, "site")


def load_data(path):
    """data.js is a JS object literal (bare keys, comments, trailing commas); turn it into JSON, string-aware."""
    s = open(path, encoding="utf-8").read()
    s = s[s.index("{"):s.rindex("}") + 1]
    out, i, n = [], 0, len(s)
    while i < n:
        c = s[i]
        if c == '"':
            j = i + 1
            while s[j] != '"':
                j += 2 if s[j] == "\\" else 1
            out.append(s[i:j + 1]); i = j + 1
        elif s.startswith("//", i):
            while i < n and s[i] != "\n":
                i += 1
        elif s.startswith("/*", i):
            i = s.index("*/", i) + 2
        elif c.isalpha() or c == "_":
            j = i
            while j < n and (s[j].isalnum() or s[j] == "_"):
                j += 1
            word = s[i:j]
            k = j
            while k < n and s[k] in " \t\r\n":
                k += 1
            out.append(f'"{word}"' if k < n and s[k] == ":" else word); i = j
        else:
            out.append(c); i += 1
    return json.loads(re.sub(r",(\s*[}\]])", r"\1", "".join(out)))


R = load_data(os.path.join(SITE, "assets", "data.js"))
APPS = R["apps"]
US = next(a for a in APPS if a.get("us"))
OTHERS = [a for a in APPS if not a.get("us")]


def app(name):
    return next((a for a in APPS if a["name"] == name), None)


def fmt(v, d=0):
    if v is None:
        return "—"
    if isinstance(v, str):
        return v
    q = Decimal(repr(float(v))).quantize(Decimal(1).scaleb(-d), rounding=ROUND_HALF_EVEN)
    return f"{q:,.{d}f}"


def best(k):
    v = [a[k] for a in OTHERS if a.get(k) is not None]
    return min(v) if v else None


def times(k, vs=None):
    o = vs.get(k) if vs else best(k)
    return o / US[k] if US.get(k) and o else None


def xs(r):
    if r is None:
        return "—"
    return f"{math.floor(r + 0.5)}×" if r >= 9.95 else f"{r:.1f}×"


def text_for(attrs):
    """The text site.js puts in an element with these data attributes, or None if it is not one of ours."""
    if "data-vers" in attrs:
        return " · ".join(f"{a['name']} {a.get('version') or ''}".strip() for a in APPS)
    if "data-best" in attrs:
        k = attrs["data-best"]
        c = sorted((a for a in OTHERS if a.get(k) is not None), key=lambda a: a[k])
        return c[0]["name"] if c else None
    if "data-r" in attrs:
        return fmt(R.get(attrs["data-r"]))
    if "data-x" in attrs:
        k, _, n = attrs["data-x"].partition(":")
        return xs(times(k, app(n) if n else None))
    if "data-v" in attrs:
        p = (attrs["data-v"].split(":") + ["", ""])[:3]
        k, n, d = p
        a = app(n) if n else US
        return fmt(a.get(k) if a else None, int(d) if d.isdigit() else 0)
    if "data-machine" in attrs:
        return f"{R['date']} · {R['machine']} · median of {R['runs']} launches"
    return None


TOKEN = re.compile(r"""<[a-zA-Z][^\s>/]*(?:"[^"]*"|'[^']*'|[^'">])*>|</[a-zA-Z][^>]*>|<!--.*?-->|<![^>]*>""", re.S)
ATTR = re.compile(r"""([^\s=/>]+)(?:\s*=\s*("[^"]*"|'[^']*'|[^\s>]*))?""")


def tokenize(s):
    toks, pos = [], 0
    for m in TOKEN.finditer(s):
        if m.start() > pos:
            toks.append(s[pos:m.start()])
        toks.append(m.group()); pos = m.end()
    if pos < len(s):
        toks.append(s[pos:])
    return toks


def is_start(t):
    return t.startswith("<") and t[1:2].isalpha()


def tag_name(t):
    return re.match(r"</?([^\s>/]+)", t).group(1).lower()


def attrs_of(tag):
    body = tag[1 + len(tag_name(tag)):]
    d = {}
    for m in ATTR.finditer(body.rstrip(">").rstrip("/")):
        v = m.group(2) or ""
        d[m.group(1).lower()] = html.unescape(v[1:-1] if v[:1] in "\"'" else v)
    return d


def end_of(toks, i):
    """Index of the close tag matching the start tag at toks[i]."""
    name, depth = tag_name(toks[i]), 0
    for j in range(i, len(toks)):
        t = toks[j]
        if t.startswith("<") and t[1:2] in ("/",) and tag_name(t) == name:
            depth -= 1
            if depth == 0:
                return j
        elif is_start(t) and tag_name(t) == name and not t.endswith("/>"):
            depth += 1
    return None


def esc(s):
    return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


def set_text(toks, i, new):
    """Leaf element at toks[i]: <tag ..>text</tag>. Keeps the file's own bytes when it already says the same."""
    if i + 2 < len(toks) + 0 and not is_start(toks[i + 1]) and not toks[i + 1].startswith("<") and toks[i + 2].startswith("</"):
        if html.unescape(toks[i + 1]) != new:
            toks[i + 1] = esc(new)
        return True
    return False


def zero_hosts(toks):
    """site.js: a data-x on a metric Apiferry measured as 0 replaces its data-zero host's content with that text."""
    i = 0
    while i < len(toks):
        t = toks[i]
        if is_start(t):
            a = attrs_of(t)
            if "data-zero" in a:
                j = end_of(toks, i)
                if j is not None:
                    hit = any(is_start(u) and "data-x" in (b := attrs_of(u)) and US.get(b["data-x"].split(":")[0]) == 0
                              for u in toks[i + 1:j])
                    if hit:
                        toks[i + 1:j] = tokenize(a["data-zero"])
        i += 1


def lists(toks, ident, rows):
    """#stats / #lanes: the Nth child takes the Nth row; its three data-f fields are filled in order."""
    for i, t in enumerate(toks):
        if is_start(t) and attrs_of(t).get("id") == ident:
            j = end_of(toks, i)
            fields = [k for k in range(i + 1, j) if is_start(toks[k]) and "data-f" in attrs_of(toks[k])]
            if len(fields) != 3 * len(rows):
                print(f"  note: #{ident} has {len(fields)} fields for {len(rows)} rows; left alone", file=sys.stderr)
                return
            for n, k in enumerate(fields):
                set_text(toks, k, rows[n // 3][n % 3])
            return


def render(src):
    toks = tokenize(src)
    zero_hosts(toks)
    # site.js drops sections whose data isn't there (data-need="breakdown")
    i = 0
    while i < len(toks):
        if is_start(toks[i]) and "data-need" in attrs_of(toks[i]) and not R.get(attrs_of(toks[i])["data-need"]):
            j = end_of(toks, i)
            k = i
            if i > 0 and toks[i - 1].strip() == "" and toks[i - 1].startswith("\n"):
                k = i - 1
            del toks[k:j + 1]
            i = k
            continue
        i += 1
    for i, t in enumerate(toks):
        if is_start(t) and "data-" in t:
            txt = text_for(attrs_of(t))
            if txt is not None:
                set_text(toks, i, txt)
    if R.get("server"):
        lists(toks, "stats", [[str(v), u, k] for v, u, k in R["server"]])
    lanes = sorted((a for a in APPS if a.get("ready") is not None), key=lambda a: a["ready"])
    if lanes:
        lists(toks, "lanes", [[a["name"], a.get("version", ""), f"{fmt(a['ready'], 1)} s"] for a in lanes])
    return "".join(toks)


def main():
    for p in sorted(glob.glob(os.path.join(SITE, "**", "*.html"), recursive=True)):
        old = open(p, encoding="utf-8").read()
        new = render(old)
        if new != old:
            open(p, "w", encoding="utf-8").write(new)
        print(f"{'updated' if new != old else 'same   '} {os.path.relpath(p, ROOT)}")


if __name__ == "__main__":
    main()
