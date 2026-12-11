#!/usr/bin/env python3
"""End-to-end test of a real Apiferry server over HTTP and WebSocket.

    python3 scripts/e2e.py [path/to/apiferry-server]      (default: target/release/apiferry-server)

It starts the server on a free port with an empty, temporary data folder, creates the admin
account with the setup code the server prints, and then walks through what teams actually do:
personal workspaces, teams, private workspaces, who can open and change what, Team updates,
accounts made by an admin, invites, live events, the MCP endpoint. Nothing outside the
temporary folder is touched. Standard library only.
"""
import base64, json, os, re, secrets, shutil, socket, struct, subprocess, sys, tempfile, time, urllib.error, urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "target", "release", "apiferry-server")
ok = fail = 0


def echo_server():
    """A local HTTP server that answers with what it received (for file upload checks)."""
    import http.server, threading
    class H(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a): pass
        def _any(self):
            n = int(self.headers.get("Content-Length") or 0)
            body = self.rfile.read(n).decode("utf-8", "replace")
            out = json.dumps({"body": body, "type": self.headers.get("Content-Type", ""), "path": self.path, "headers": dict(self.headers.items())}).encode()
            self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(out))); self.end_headers()
            self.wfile.write(out)
        do_POST = do_PUT = do_GET = _any
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{srv.server_address[1]}/echo"


SPEC = {"v": 1}


def spec_server():
    """Serves an OpenAPI document whose contents the test changes (for re-sync checks)."""
    import http.server, threading
    class H(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a): pass
        def do_GET(self):
            paths = {"/pets": {"get": {"tags": ["pets"], "summary": "List pets"}},
                     "/pets/{id}": {"get": {"tags": ["pets"], "summary": "Get a pet", "parameters": [{"name": "id", "in": "path", "required": True}]}}}
            if SPEC["v"] >= 2:
                paths["/pets"]["post"] = {"tags": ["pets"], "summary": "Add a pet", "requestBody": {"content": {"application/json": {"example": {"name": "Rex"}}}}}
                paths["/owners"] = {"get": {"tags": ["owners"], "summary": "List owners"}}
                paths["/pets"]["get"]["parameters"] = [{"name": "limit", "in": "query", "schema": {"type": "integer"}}]
                del paths["/pets/{id}"]
            doc = {"openapi": "3.0.0", "info": {"title": "Pets", "version": "1"}, "servers": [{"url": "http://pets.test/v1"}], "paths": paths}
            out = json.dumps(doc).encode()
            self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(out))); self.end_headers()
            self.wfile.write(out)
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{srv.server_address[1]}/openapi.json"


def digest_server():
    """Answers 401 with a Digest challenge, then 200 when the response hash is right (RFC 7616, MD5)."""
    import http.server, threading, hashlib, re
    md5 = lambda x: hashlib.md5(x.encode()).hexdigest()
    class H(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a): pass
        def do_GET(self):
            h = self.headers.get("Authorization", "")
            p = dict(re.findall(r'(\w+)="?([^",]*)"?', h[7:])) if h.startswith("Digest ") else {}
            if p:
                ha1, ha2 = md5("dee:lab:s3cret"), md5(f"GET:{p.get('uri')}")
                want = md5(f"{ha1}:n0nce:{p.get('nc')}:{p.get('cnonce')}:auth:{ha2}")
                if p.get("response") == want and p.get("uri") == self.path and p.get("opaque") == "op":
                    self.send_response(200); self.send_header("Content-Length", "2"); self.end_headers(); self.wfile.write(b"in"); return
            self.send_response(401)
            self.send_header("WWW-Authenticate", 'Digest realm="lab", qop="auth", nonce="n0nce", opaque="op"')
            self.send_header("Content-Length", "0"); self.end_headers()
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{srv.server_address[1]}"


def ws_frame(text, mask=True, op=1):
    data = text.encode() if isinstance(text, str) else text
    head = bytes([0x80 | op])
    n = len(data)
    m = 0x80 if mask else 0
    head += bytes([m | n]) if n < 126 else bytes([m | 126]) + struct.pack(">H", n) if n < 65536 else bytes([m | 127]) + struct.pack(">Q", n)
    if not mask:
        return head + data
    key = os.urandom(4)
    return head + key + bytes(b ^ key[i % 4] for i, b in enumerate(data))


def ws_read(sock):
    """One frame: (opcode, payload bytes)."""
    def exact(n):
        b = b""
        while len(b) < n:
            c = sock.recv(n - len(b))
            if not c:
                raise ConnectionError("closed")
            b += c
        return b
    h = exact(2)
    op, n, masked = h[0] & 15, h[1] & 127, h[1] & 128
    if n == 126: n = struct.unpack(">H", exact(2))[0]
    elif n == 127: n = struct.unpack(">Q", exact(8))[0]
    key = exact(4) if masked else None
    data = exact(n)
    if key: data = bytes(b ^ key[i % 4] for i, b in enumerate(data))
    return op, data


def ws_handshake(sock, host, path, extra=""):
    k = base64.b64encode(os.urandom(16)).decode()
    sock.sendall(f"GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {k}\r\nSec-WebSocket-Version: 13\r\n{extra}\r\n".encode())
    buf = b""
    while b"\r\n\r\n" not in buf:
        buf += sock.recv(1)
    return buf.decode()


def ws_echo_server():
    """Echoes text frames, prefixed with the X-Who header the client connected with."""
    import threading, hashlib
    srv = socket.socket(); srv.bind(("127.0.0.1", 0)); srv.listen(4)
    def serve(c):
        try:
            req = b""
            while b"\r\n\r\n" not in req:
                req += c.recv(1)
            hs = dict(l.split(": ", 1) for l in req.decode().split("\r\n")[1:] if ": " in l)
            hs = {k.lower(): v for k, v in hs.items()}
            acc = base64.b64encode(hashlib.sha1((hs["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
            c.sendall(f"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {acc}\r\nX-Echo: yes\r\n\r\n".encode())
            while True:
                op, data = ws_read(c)
                if op == 8:
                    c.sendall(ws_frame(struct.pack(">H", 1000) + b"bye", mask=False, op=8)); break
                if op == 1:
                    c.sendall(ws_frame(hs.get("x-who", "?") + ":" + data.decode(), mask=False))
        except Exception:
            pass
        finally:
            c.close()
    def loop():
        while True:
            c, _ = srv.accept()
            threading.Thread(target=serve, args=(c,), daemon=True).start()
    threading.Thread(target=loop, daemon=True).start()
    return f"ws://127.0.0.1:{srv.getsockname()[1]}/chat"


def relay(token, url, headers=(), sends=(), want=1):
    """Talk to /api/ws-relay: returns the JSON frames the server sent."""
    sock = socket.create_connection(("127.0.0.1", PORT), timeout=10)
    resp = ws_handshake(sock, f"127.0.0.1:{PORT}", "/api/ws-relay")
    assert " 101 " in resp.split("\r\n")[0], resp
    sock.sendall(ws_frame(json.dumps({"token": token, "url": url, "headers": list(headers), "protocols": []})))
    out = [json.loads(ws_read(sock)[1])]
    for m in sends:
        sock.sendall(ws_frame(json.dumps(m)))
    while len(out) < want:
        op, data = ws_read(sock)
        if op == 1:
            out.append(json.loads(data))
    sock.close()
    return out


def check(name, cond, extra=""):
    global ok, fail
    if cond:
        ok += 1
        print(f"  ok   {name}")
    else:
        fail += 1
        print(f"  FAIL {name}   {str(extra)[:300]}")


def call(method, path, body=None, tok=None, raw=False, headers=None):
    req = urllib.request.Request(BASE + path, method=method, data=None if body is None else json.dumps(body).encode())
    req.add_header("Content-Type", "application/json")
    for k, v in (headers or {}).items():
        req.add_header(k, v)
    if tok:
        req.add_header("Authorization", "Bearer " + tok)
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            d = r.read()
            return r.status, (d if raw else (json.loads(d) if d else None))
    except urllib.error.HTTPError as e:
        d = e.read()
        try:
            return e.code, json.loads(d)
        except Exception:
            return e.code, d.decode(errors="replace")


class Socket:
    """The few lines of WebSocket a test needs: connect, send the token, read JSON events."""

    def __init__(self, token):
        self.s = socket.create_connection(("127.0.0.1", PORT), timeout=5)
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall(f"GET /api/ws HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
        buf = b""
        while b"\r\n\r\n" not in buf:
            buf += self.s.recv(4096)
        head, self.buf = buf.split(b"\r\n\r\n", 1)
        assert b" 101 " in head.split(b"\r\n")[0], head
        self.send(token)

    def send(self, text):
        data, mask = text.encode(), os.urandom(4)
        n = len(data)
        head = bytes([0x81]) + (bytes([0x80 | n]) if n < 126 else bytes([0x80 | 126]) + struct.pack(">H", n))
        self.s.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    def _frame(self):
        b = self.buf
        if len(b) < 2:
            return None
        n, at = b[1] & 0x7F, 2
        if n == 126:
            if len(b) < 4:
                return None
            n, at = struct.unpack(">H", b[2:4])[0], 4
        elif n == 127:
            if len(b) < 10:
                return None
            n, at = struct.unpack(">Q", b[2:10])[0], 10
        if len(b) < at + n:
            return None
        self.buf = b[at + n:]
        return b[0] & 0x0F, b[at:at + n]

    def events(self, wait=0.6):
        """Every event that arrives within `wait` seconds of quiet."""
        out, end = [], time.time() + wait
        while True:
            f = self._frame()
            if f:
                if f[0] == 1:
                    out.append(json.loads(f[1]))
                continue
            left = end - time.time()
            if left <= 0:
                return out
            self.s.settimeout(left)
            try:
                d = self.s.recv(65536)
            except (socket.timeout, TimeoutError):
                return out
            if not d:
                return out
            self.buf += d

    def close(self):
        try:
            self.s.close()
        except OSError:
            pass


def types(events):
    return [e.get("type") for e in events]


# ---------------------------------------------------------------- start a server of our own
if not os.path.isfile(BIN):
    sys.exit(f"No server binary at {BIN}. Build it first (scripts/build-web.sh, then cargo build --release -p apiferry-server).")
with socket.socket() as s:
    s.bind(("127.0.0.1", 0))
    PORT = s.getsockname()[1]
BASE = f"http://127.0.0.1:{PORT}"
data = DATA_DIR = tempfile.mkdtemp(prefix="apiferry-e2e-")
server = subprocess.Popen([BIN, "--port", str(PORT), "--host", "127.0.0.1", "--data", data], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
code = None
try:
    t0 = time.time()
    for line in server.stdout:
        m = re.search(r"Setup code:\s*(\S+)", line)
        if m:
            code = m.group(1)
            break
        if time.time() - t0 > 20:
            break
    if not code:
        sys.exit("The server did not print a setup code.")
    for _ in range(100):
        try:
            if call("GET", "/api/info")[0] == 200:
                break
        except OSError:
            time.sleep(0.05)

    pw = lambda: secrets.token_urlsafe(12)
    PW_A, PW_B, PW_C = pw(), pw(), pw()

    print("first run")
    st, info = call("GET", "/api/info")
    check("info: needs setup, API level 2", st == 200 and info["needs_setup"] and info["api"] == 2, info)
    check("info: opened on the server PC, no setup code needed", info.get("setup_here") is True, info)
    st, info = call("GET", "/api/info", headers={"X-Forwarded-For": "10.0.0.5"})
    check("...but through a proxy it is needed", info.get("setup_here") is False, info)
    code_file = os.path.join(DATA_DIR, "setup-code.txt")
    check("the setup code is also kept in the data folder", os.path.exists(code_file) and open(code_file).read().strip() == code, code_file)
    st, r = call("POST", "/api/auth/register", {"name": "Ada Admin", "email": "ada@test.local", "password": PW_A, "setup_code": "WRONGCODE"}, headers={"X-Forwarded-For": "10.0.0.5"})
    check("first account from elsewhere needs the setup code (403)", st == 403, (st, r))
    st, r = call("POST", "/api/auth/register", {"name": "Ada Admin", "email": "Ada@Test.local", "password": PW_A, "setup_code": code.lower()})
    check("first account becomes admin", st == 200 and r["user"]["is_admin"] and r["user"]["email"] == "ada@test.local", r)
    check("...and the setup code file is removed", not os.path.exists(code_file), code_file)
    A = r["token"]
    ada = r["user"]["id"]
    st, r = call("POST", "/api/auth/register", {"name": "Stranger", "email": "x@test.local", "password": pw()})
    check("sign-up is closed after that (403)", st == 403, (st, r))
    st, me = call("GET", "/api/me", tok=A)
    check("a new account has one personal workspace and no team", st == 200 and len(me["workspaces"]) == 1 and me["workspaces"][0]["team_id"] is None and me["teams"] == [] and me["workspaces"][0]["role"] == "owner", me)
    check("team updates are off, no forced password change", me["notices"] is False and me["must_change"] is False, me)
    mine = me["workspaces"][0]["id"]

    print("personal workspace")
    pm = {"info": {"name": "E2E Postman", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
          "variable": [{"key": "base", "value": BASE}],
          "auth": {"type": "bearer", "bearer": [{"key": "token", "value": "{{tok}}"}]},
          "item": [{"name": "Folder", "item": [{"name": "Info", "request": {"method": "GET", "url": "{{base}}/api/info"}}]}]}
    st, r = call("POST", f"/api/workspaces/{mine}/import", {"text": json.dumps(pm)}, A)
    check("import Postman v2.1", st == 200 and r.get("format"), r)
    st, r = call("POST", f"/api/workspaces/{mine}/import", {"text": "curl -X POST https://example.com/x -H 'A: b' -d 'hi'"}, A)
    check("import cURL", st == 200, r)
    st, snap = call("GET", f"/api/workspaces/{mine}/snapshot", tok=A)
    check("snapshot has both collections", st == 200 and len(snap["collections"]) == 2, str(snap)[:200])
    col = next(c for c in snap["collections"] if c["name"] == "E2E Postman")
    info_item = next(i for i in snap["items"] if i["name"] == "Info")
    st, exp = call("GET", f"/api/collections/{col['id']}/export", tok=A)
    check("export keeps folder and request", st == 200 and "Info" in json.dumps(exp) and "Folder" in json.dumps(exp))
    st, r = call("PUT", f"/api/collections/{col['id']}", {"description": "one", "base_rev": col["rev"]}, A)
    check("save collection settings", st == 200 and r["rev"] == col["rev"] + 1, r)
    st, r = call("PUT", f"/api/collections/{col['id']}", {"description": "stale", "base_rev": col["rev"]}, A)
    check("a stale save is refused with the current version (409)", st == 409 and r.get("current", {}).get("description") == "one", (st, r))
    st, r = call("PUT", f"/api/collections/{col['id']}", {"pre_request_script": "pm.variables.set('a', 1)", "test_script": "pm.test('t', () => {})", "force": True}, A)
    check("collection scripts are saved", st == 200 and r["pre_request_script"].startswith("pm.variables") and r["test_script"].startswith("pm.test") and r["description"] == "one", r)
    st, exp = call("GET", f"/api/collections/{col['id']}/export", tok=A)
    check("...and exported as Postman collection events", st == 200 and [e["listen"] for e in exp.get("event", [])] == ["prerequest", "test"], exp.get("event"))
    st, imp = call("POST", f"/api/workspaces/{mine}/import", {"text": json.dumps(exp)}, A)
    st2, snap = call("GET", f"/api/workspaces/{mine}/snapshot", tok=A)
    again = [c for c in snap.get("collections", []) if c["id"] != col["id"] and c["name"] == col["name"]]
    check("...and imported back with them", st == 200 and again and again[0]["test_script"].startswith("pm.test"), (st, imp, again[:1]))
    st, env = call("POST", f"/api/workspaces/{mine}/environments", {"name": "Dev"}, A)
    check("create environment", st == 200 and env["workspace_id"] == mine, env)
    st, r = call("PUT", f"/api/environments/{env['id']}", {"variables": [{"key": "a", "value": "1", "enabled": True}, {"key": "", "value": "", "enabled": True}], "base_rev": env["rev"]}, A)
    check("empty variable rows are not stored", st == 200 and len(r["variables"]) == 1, r)
    st, r = call("PUT", f"/api/environments/{env['id']}", {"variables": [{"key": "a", "value": "1", "enabled": True, "secret": True}], "base_rev": r["rev"]}, A)
    check("a variable's secret type is kept", st == 200 and r["variables"][0].get("secret") is True, r)
    st, r = call("DELETE", f"/api/workspaces/{mine}", tok=A)
    check("the only personal workspace can't be deleted (400)", st == 400, (st, r))
    st, w2 = call("POST", "/api/workspaces", {"name": "Scratch"}, A)
    check("second personal workspace", st == 200 and w2["team_id"] is None and w2["role"] == "owner" and w2["private"] is False, w2)
    st, r = call("POST", f"/api/workspaces/{w2['id']}/members", {"email": "ada@test.local", "role": "editor"}, A)
    check("a personal workspace has no members to add (400)", st == 400, (st, r))
    st, r = call("PUT", f"/api/workspaces/{w2['id']}", {"private": True}, A)
    st, me = call("GET", "/api/me", tok=A)
    check("a personal workspace is never 'private'", next(w for w in me["workspaces"] if w["id"] == w2["id"])["private"] is False, me)

    print("team")
    st, made = call("POST", "/api/teams", {"name": "Backend"}, A)
    check("create team: team + first workspace", st == 200 and made["team"]["role"] == "owner" and made["workspace"]["team_id"] == made["team"]["id"] and made["workspace"]["private"] is False, made)
    T, W = made["team"]["id"], made["workspace"]["id"]
    st, me = call("GET", "/api/me", tok=A)
    check("me lists the team and its workspace", any(t["id"] == T for t in me["teams"]) and any(w["id"] == W and w["role"] == "owner" for w in me["workspaces"]), me)

    st, r = call("POST", f"/api/teams/{T}/members", {"email": "Bea@Test.local", "role": "editor"}, A)
    check("add by email creates the account with a temporary password", st == 200 and r["created"] and len(r.get("temp_password") or "") == 12 and r["user"]["name"] == "Bea", {k: v for k, v in r.items() if k != "temp_password"})
    temp, bea = r["temp_password"], r["user"]["id"]
    st, r = call("POST", "/api/auth/login", {"email": "bea@test.local", "password": temp})
    check("sign in with the temporary password", st == 200, r)
    B = r["token"]
    st, me_b = call("GET", "/api/me", tok=B)
    check("the new person must choose their own password", me_b["must_change"] is True, me_b)
    check("...sees the team workspace as editor and has a personal one", any(w["id"] == W and w["role"] == "editor" for w in me_b["workspaces"]) and sum(1 for w in me_b["workspaces"] if w["team_id"] is None) == 1, me_b)
    st, r = call("POST", "/api/auth/password", {"current": temp, "new": temp}, B)
    check("'my own password' can't be the one that was handed over (400)", st == 400, (st, r))
    st, r = call("POST", "/api/auth/password", {"current": temp, "new": PW_B}, B)
    check("choose own password", st == 200, r)
    st, me_b = call("GET", "/api/me", tok=B)
    check("no longer forced, same session still valid", st == 200 and me_b["must_change"] is False, (st, me_b))
    st, r = call("POST", "/api/auth/login", {"email": "bea@test.local", "password": temp})
    check("the temporary password no longer works", st == 401, st)
    st, r = call("POST", f"/api/teams/{T}/members", {"email": "bea@test.local", "role": "editor"}, A)
    check("adding an existing account creates nothing", st == 200 and r["created"] is False and r["temp_password"] is None, r)
    st, r = call("PUT", "/api/me", {"name": "Bea Builder"}, B)
    check("change own name", st == 200 and r["name"] == "Bea Builder", r)
    st, r = call("PUT", "/api/me", {"name": "   "}, B)
    check("empty name refused (400)", st == 400, (st, r))

    st, r = call("POST", "/api/admin/users", {"email": "cy@test.local", "name": "Cy Viewer", "password": PW_C}, A)
    check("admin adds a user with a chosen password (none returned)", st == 200 and r.get("temp_password") is None and r["email"] == "cy@test.local", {k: v for k, v in r.items() if k != "temp_password"})
    cy = r["id"]
    st, r = call("POST", "/api/auth/login", {"email": "cy@test.local", "password": PW_C})
    C = r["token"]
    st, me_c = call("GET", "/api/me", tok=C)
    check("...who must still choose their own", me_c["must_change"] is True and me_c["teams"] == [], me_c)
    st, r = call("GET", f"/api/workspaces/{W}/snapshot", tok=C)
    check("someone outside the team can't open its workspace (404)", st == 404, st)
    st, r = call("GET", f"/api/teams/{T}/members", tok=C)
    check("...nor list its members (404)", st == 404, st)
    st, r = call("POST", f"/api/teams/{T}/members", {"email": "cy@test.local", "role": "viewer"}, B)
    check("an editor can't add people (403)", st == 403, st)
    st, r = call("POST", f"/api/teams/{T}/members", {"email": "cy@test.local", "role": "viewer"}, A)
    check("owner adds Cy as viewer", st == 200 and r["created"] is False, r)
    st, r = call("GET", f"/api/workspaces/{W}/snapshot", tok=C)
    check("now Cy can open the team workspace", st == 200, st)
    st, r = call("POST", f"/api/workspaces/{W}/collections", {"name": "By viewer"}, C)
    check("a viewer can't create (403)", st == 403, (st, r))
    st, colb = call("POST", f"/api/workspaces/{W}/collections", {"name": "By editor"}, B)
    check("an editor can", st == 200 and colb["workspace_id"] == W, colb)
    st, itb = call("POST", f"/api/collections/{colb['id']}/items", {"name": "Ping", "data": {"kind": "request", "method": "GET", "url": "{{base}}/ping"}}, B)
    check("...and add a request", st == 200, itb)

    print("history, activity, restore")
    data = lambda url: {"kind": "request", "method": "GET", "url": url}
    st, r1 = call("PUT", f"/api/items/{itb['id']}", {"data": data("{{base}}/v2"), "base_rev": itb["rev"]}, B)
    st, r2 = call("PUT", f"/api/items/{itb['id']}", {"data": data("{{base}}/v3"), "base_rev": r1["rev"]}, B)
    st, hist = call("GET", f"/api/history/{itb['id']}", tok=B)
    check("a request's history: created, then the edits folded into one version", st == 200 and [v["action"] for v in hist] == ["update", "create"] and hist[0]["rev"] == r2["rev"], hist)
    st, r3 = call("PUT", f"/api/items/{itb['id']}", {"data": data("{{base}}/by-ada"), "base_rev": r2["rev"]}, A)
    st, hist = call("GET", f"/api/history/{itb['id']}", tok=B)
    check("another person's edit is its own version", hist[0]["by"] == "Ada Admin" and len(hist) == 3, [(v["by"], v["action"]) for v in hist])
    st, r = call("GET", f"/api/history/{itb['id']}", tok=C)
    check("viewers can read history", st == 200, st)
    st, r = call("POST", f"/api/versions/{hist[-1]['id']}/restore", tok=C)
    check("...but not restore (403)", st == 403, st)
    st, r = call("GET", f"/api/versions/{hist[-1]['id']}", tok=B)
    check("one version carries the document as it was", st == 200 and r["data"]["data"]["url"] == "{{base}}/ping", r)
    st, r = call("POST", f"/api/versions/{hist[-1]['id']}/restore", tok=B)
    st2, snap = call("GET", f"/api/workspaces/{W}/snapshot", tok=B)
    now_url = [i for i in snap["items"] if i["id"] == itb["id"]][0]["data"]["url"]
    check("restore puts the old request back", st == 200 and now_url == "{{base}}/ping", (st, r, now_url))
    st, r = call("DELETE", f"/api/items/{itb['id']}", tok=B)
    st, feed = call("GET", f"/api/workspaces/{W}/activity", tok=C)
    dele = [v for v in feed if v["doc_id"] == itb["id"] and v["action"] == "delete"]
    check("the activity feed shows the delete", st == 200 and dele and feed[0]["action"] == "delete", [(v["action"], v["name"]) for v in feed[:4]])
    st, r = call("POST", f"/api/versions/{dele[0]['id']}/restore", tok=B)
    st2, snap = call("GET", f"/api/workspaces/{W}/snapshot", tok=B)
    check("a deleted request can be restored", st == 200 and any(i["id"] == itb["id"] for i in snap["items"]), (st, r))
    st, r = call("POST", f"/api/versions/{dele[0]['id']}/restore", tok=B)
    check("...once (400 the second time)", st == 400, (st, r))
    st, r = call("GET", f"/api/workspaces/{mine}/activity", tok=C)
    check("someone else's workspace activity is hidden (404)", st == 404, st)

    # a document from before version history: its first change also keeps how it was
    import sqlite3
    db = sqlite3.connect(os.path.join(DATA_DIR, "apiferry.db"), timeout=10)
    db.execute("DELETE FROM versions WHERE doc_id=?", (itb["id"],))
    db.commit()
    db.close()
    st, cur = call("GET", f"/api/history/{itb['id']}", tok=B)
    st, snap = call("GET", f"/api/workspaces/{W}/snapshot", tok=B)
    rev = [i for i in snap["items"] if i["id"] == itb["id"]][0]["rev"]
    st, r = call("PUT", f"/api/items/{itb['id']}", {"data": data("{{base}}/after"), "base_rev": rev}, B)
    st, hist = call("GET", f"/api/history/{itb['id']}", tok=B)
    check("an older document's first change keeps its earlier state", [v["action"] for v in hist] == ["update", "base"], [v["action"] for v in hist])
    st, act = call("GET", f"/api/workspaces/{W}/activity", tok=B)
    check("...which isn't listed as activity", all(v["action"] != "base" for v in act), [v["action"] for v in act][:5])

    print("roles per collection")
    cr_cid = itb["collection_id"]
    def rev_of(i):
        return [x for x in call("GET", f"/api/workspaces/{W}/snapshot", tok=A)[1]["items"] if x["id"] == i][0]["rev"]
    def edit_as(tok, url):
        return call("PUT", f"/api/items/{itb['id']}", {"data": data(url), "base_rev": rev_of(itb["id"])}, tok)[0]
    st, cr_mem = call("GET", f"/api/workspaces/{W}/members", tok=A)
    cym = [m for m in cr_mem if m["email"] == "cy@test.local"][0]
    check("a workspace viewer can't edit a request (403)", edit_as(C, "{{base}}/cy") == 403)
    st, r = call("PUT", f"/api/collections/{cr_cid}/roles/{cym['user_id']}", {"role": "editor"}, C)
    check("...nor give themself a role on the collection (403)", st == 403, st)
    st, r = call("PUT", f"/api/collections/{cr_cid}/roles/{cym['user_id']}", {"role": "owner"}, A)
    check("a collection role is Editor or Viewer (400)", st == 400, st)
    st, r = call("PUT", f"/api/collections/{cr_cid}/roles/{cym['user_id']}", {"role": "editor"}, A)
    check("a workspace admin makes the viewer an editor of one collection", st == 200, (st, r))
    check("...who can now edit in it", edit_as(C, "{{base}}/cy") == 200)
    st, cr_other = call("POST", f"/api/workspaces/{W}/collections", {"name": "Other"}, A)
    st, r = call("PUT", f"/api/collections/{cr_other['id']}", {"name": "renamed by cy"}, C)
    check("...but not in cr_other collections (403)", st == 403, st)
    st, cr_mine = call("GET", f"/api/workspaces/{W}/my-collection-roles", tok=C)
    check("the app gets the person's own collection roles", st == 200 and cr_mine == {cr_cid: "editor"}, cr_mine)
    st, cr_lst = call("GET", f"/api/collections/{cr_cid}/roles", tok=C)
    check("everyone in the workspace sees who has a role on it", st == 200 and cr_lst and cr_lst[0]["role"] == "editor" and cr_lst[0]["name"] == "Cy Viewer", cr_lst)
    bea_role = [m for m in cr_mem if m["email"] == "bea@test.local"][0]["role"]
    if bea_role == "editor":
        st, r = call("PUT", f"/api/collections/{cr_cid}/roles/{bea}", {"role": "viewer"}, A)
        check("a workspace editor made viewer of one collection can't edit it (403)", edit_as(B, "{{base}}/bea") == 403)
        call("PUT", f"/api/collections/{cr_cid}/roles/{bea}", {"role": None}, A)
    st, r = call("PUT", f"/api/collections/{cr_cid}/roles/{cym['user_id']}", {"role": None}, A)
    check("back to the workspace role: view only again (403)", st == 200 and edit_as(C, "{{base}}/cy2") == 403)

    print("fork and merge")
    fk_src = itb["collection_id"]
    def fk_items(col):
        return [x for x in call("GET", f"/api/workspaces/{W}/snapshot", tok=A)[1]["items"] if x["collection_id"] == col]
    st, fk = call("POST", f"/api/collections/{fk_src}/fork", {"workspace_id": W}, A)
    check("fork a collection", st == 200 and fk["name"].endswith("(fork)") and len(fk_items(fk["id"])) == len(fk_items(fk_src)), (st, fk))
    st, fi = call("GET", f"/api/collections/{fk['id']}/fork", tok=A)
    check("...it knows its source", fi.get("fork") is True and fi["source_id"] == fk_src, fi)
    st, si = call("GET", f"/api/collections/{fk_src}/fork", tok=A)
    check("...and the source counts its forks", si.get("fork") is False and si["forks"] == 1, si)
    st, r = call("GET", f"/api/collections/{fk_src}/merge?dir=merge", tok=A)
    check("merge needs a fork (400)", st == 400, st)
    fping = [x for x in fk_items(fk["id"]) if x["name"] == "Ping"][0]
    st, r = call("PUT", f"/api/items/{fping['id']}", {"data": data("{{base}}/forked"), "base_rev": fping["rev"]}, A)
    st, added = call("POST", f"/api/collections/{fk['id']}/items", {"name": "New in fork", "data": {"kind": "request", "method": "GET", "url": "/new"}}, A)
    st, pv = call("GET", f"/api/collections/{fk['id']}/merge?dir=merge", tok=A)
    check("merge summary: changed and added", st == 200 and pv["changed"] == ["Ping"] and pv["added"] == ["New in fork"] and pv["removed"] == [], pv)
    st, r = call("POST", f"/api/collections/{fk['id']}/merge", {"dir": "merge"}, C)
    check("a viewer can't merge into the source (403)", st == 403, st)
    st, r = call("POST", f"/api/collections/{fk['id']}/merge", {"dir": "merge"}, A)
    src_now = {x["name"]: x for x in fk_items(fk_src)}
    check("merge writes the fork's changes into the source", st == 200 and src_now["Ping"]["data"]["url"] == "{{base}}/forked" and "New in fork" in src_now, list(src_now))
    st, pv = call("GET", f"/api/collections/{fk['id']}/merge?dir=merge", tok=A)
    check("...after which nothing is left to merge", pv["changed"] == [] and pv["added"] == [] and not pv["settings"], pv)
    st, h = call("GET", f"/api/history/{src_now['Ping']['id']}", tok=A)
    check("...and the source keeps a version to go back to", st == 200 and len(h) >= 2, len(h))
    sp = src_now["Ping"]
    st, r = call("PUT", f"/api/items/{sp['id']}", {"data": data("{{base}}/upstream"), "base_rev": sp["rev"]}, A)
    st, r = call("PUT", f"/api/collections/{fk_src}", {"description": "upstream notes"}, A)
    st, pv = call("GET", f"/api/collections/{fk['id']}/merge?dir=pull", tok=A)
    check("pull summary: the source's changes", pv["changed"] == ["Ping"] and pv["settings"] is True, pv)
    st, r = call("POST", f"/api/collections/{fk['id']}/merge", {"dir": "pull"}, A)
    fk_now = {x["name"]: x for x in fk_items(fk["id"])}
    check("pull brings them into the fork", st == 200 and fk_now["Ping"]["data"]["url"] == "{{base}}/upstream", fk_now.get("Ping"))
    st, r = call("DELETE", f"/api/items/{fk_now['New in fork']['id']}", tok=A)
    st, pv = call("GET", f"/api/collections/{fk['id']}/merge?dir=merge", tok=A)
    check("a request deleted in the fork shows as removed", pv["removed"] == ["New in fork"], pv)
    st, r = call("POST", f"/api/collections/{fk['id']}/merge", {"dir": "merge"}, A)
    check("...and merging removes it from the source", st == 200 and "New in fork" not in {x["name"] for x in fk_items(fk_src)})

    print("re-sync from a spec link")
    spec_url = spec_server()
    st, r = call("POST", f"/api/workspaces/{W}/import-url", {"url": spec_url}, A)
    check("import an OpenAPI link", st == 200 and r["format"] == "OpenAPI 3", (st, r))
    snap = call("GET", f"/api/workspaces/{W}/snapshot", tok=A)[1]
    pets = [c for c in snap["collections"] if c["name"] == "Pets"][-1]
    st, sl = call("GET", f"/api/collections/{pets['id']}/spec", tok=A)
    check("...the collection remembers its spec link", sl.get("url") == spec_url, sl)
    req = [i for i in snap["items"] if i["collection_id"] == pets["id"] and i["name"] == "Get a pet"][0]
    req["data"]["test_script"] = "pm.test('ok', () => {})"
    st, r = call("PUT", f"/api/items/{req['id']}", {"data": req["data"], "base_rev": req["rev"]}, A)
    SPEC["v"] = 2
    st, pv = call("POST", f"/api/collections/{pets['id']}/resync/preview", {}, A)
    check("re-sync summary: new endpoints, changed ones, ones gone from the spec", st == 200 and sorted(pv["added"]) == ["GET List owners", "POST Add a pet"] and pv["changed"] == ["List pets"] and pv["missing"] == ["Get a pet"], pv)
    st, r = call("POST", f"/api/collections/{pets['id']}/resync/preview", {}, C)
    check("viewers can't re-sync (403)", st == 403, st)
    st, r = call("POST", f"/api/collections/{pets['id']}/resync", {"update_changed": False}, A)
    items = [i for i in call("GET", f"/api/workspaces/{W}/snapshot", tok=A)[1]["items"] if i["collection_id"] == pets["id"]]
    by = {i["name"]: i for i in items}
    check("...adds the new endpoints, into folders named like the spec's tags", st == 200 and "Add a pet" in by and "List owners" in by and {i["id"]: i for i in items}[by["List owners"]["parent_id"]]["name"] == "owners", sorted(by))
    check("...keeps what the spec dropped", "Get a pet" in by and by["Get a pet"]["data"].get("test_script"))
    check("...and leaves changed requests alone unless asked", not by["List pets"]["data"].get("params"), by["List pets"]["data"].get("params"))
    st, r = call("POST", f"/api/collections/{pets['id']}/resync", {"update_changed": True}, A)
    by = {i["name"]: i for i in call("GET", f"/api/workspaces/{W}/snapshot", tok=A)[1]["items"] if i["collection_id"] == pets["id"]}
    check("asked to, it updates them", st == 200 and [p["key"] for p in by["List pets"]["data"]["params"]] == ["limit"] and r["added"] == [], (r, by["List pets"]["data"].get("params")))
    st, pv = call("POST", f"/api/collections/{pets['id']}/resync/preview", {}, A)
    check("...after which it is in step with the spec", pv["added"] == [] and pv["changed"] == [], pv)
    st, r = call("POST", f"/api/collections/{fk_src}/resync/preview", {}, A)
    check("a collection with no link asks for one (400)", st == 400, st)

    print("read-only share links")
    st, sec = call("POST", f"/api/collections/{pets['id']}/items", {"name": "Secret one", "data": {"kind": "request", "method": "GET", "url": "{{baseUrl}}/me",
        "headers": [{"key": "X-Api-Key", "value": "sk-live-123456"}, {"key": "Accept", "value": "application/json"}],
        "auth": {"type": "bearer", "token": "real-bearer-secret"}, "description": "Who am I <script>alert(1)</script>"}}, A)
    check("(a request with secrets)", st == 200, (st, sec))
    st, r = call("POST", f"/api/collections/{pets['id']}/share", {}, C)
    check("viewers can't share (403)", st == 403, st)
    st, sh = call("POST", f"/api/collections/{pets['id']}/share", {}, A)
    tok = sh.get("token", "")
    check("an editor makes a read-only link", st == 200 and len(tok) == 32, sh)
    st, inf = call("GET", f"/api/collections/{pets['id']}/share", tok=C)
    check("...everyone in the workspace sees it", inf.get("token") == tok, inf)
    st, html = call("GET", f"/share/{tok}", raw=True)
    html = html.decode() if isinstance(html, bytes) else html
    check("anyone opens it without signing in", st == 200 and "Pets" in html and "List owners" in html and "Secret one" in html, st)
    check("...secrets are hidden", "sk-live-123456" not in html and "real-bearer-secret" not in html and "application/json" in html, "leak")
    check("...and text is escaped", "<script>alert(1)</script>" not in html and "&lt;script&gt;" in html)
    st, pm = call("GET", f"/share/{tok}/postman.json")
    blob = json.dumps(pm)
    check("the Postman download hides them too", st == 200 and pm["info"]["name"] == "Pets" and "sk-live-123456" not in blob and "real-bearer-secret" not in blob, st)
    st, r = call("DELETE", f"/api/collections/{pets['id']}/share", tok=A)
    st, html = call("GET", f"/share/{tok}", raw=True)
    check("a revoked link stops working (404)", st == 404, st)
    st, html = call("GET", "/share/not-a-token", raw=True)
    check("made-up links: 404", st == 404, st)

    print("mock servers")
    st, mk = call("POST", f"/api/collections/{pets['id']}/items", {"name": "Get pet", "data": {"kind": "request", "method": "GET", "url": "{{baseUrl}}/pets/:id",
        "examples": [{"name": "Missing", "status": 404, "body": "{\"error\":\"nope\"}"}, {"name": "Found", "status": 200, "headers": [["X-Kind", "pet"]], "body": "{\"id\":7,\"name\":\"Rex\"}"}]}}, A)
    st, mk2 = call("POST", f"/api/collections/{pets['id']}/items", {"name": "My pet", "data": {"kind": "request", "method": "GET", "url": "https://api.example.com/pets/mine",
        "examples": [{"name": "Mine", "status": 200, "body": "mine"}]}}, A)
    st, r = call("POST", f"/api/collections/{pets['id']}/mock", {}, C)
    check("viewers can't make a mock server (403)", st == 403, st)
    st, m = call("POST", f"/api/collections/{pets['id']}/mock", {}, A)
    mt = m.get("token", "")
    check("an editor makes a mock server", st == 200 and len(mt) == 24, m)
    st, r = call("GET", f"/mock/{mt}/pets/7")
    check("the mock answers with the first 2xx example", st == 200 and r == {"id": 7, "name": "Rex"}, (st, r))
    st, r = call("GET", f"/mock/{mt}/pets/7", headers={"x-mock-response-name": "Missing"})
    check("x-mock-response-name picks an example", st == 404 and r == {"error": "nope"}, (st, r))
    st, r = call("GET", f"/mock/{mt}/pets/7", headers={"x-mock-response-code": "404"})
    check("...and so does x-mock-response-code", st == 404, (st, r))
    st, r = call("GET", f"/mock/{mt}/pets/mine", raw=True)
    check("a fixed path beats a :variable one", st == 200 and r == b"mine", (st, r))
    st, r = call("POST", f"/mock/{mt}/pets/7")
    check("no example for the method: 404 that says why", st == 404 and r.get("error", {}).get("name") == "mockRequestNotFoundError", (st, r))
    st, r = call("GET", f"/mock/{'0' * 24}/pets/7")
    check("an unknown mock: 404", st == 404, st)
    st, r = call("DELETE", f"/api/collections/{pets['id']}/mock", tok=A)
    st, r = call("GET", f"/mock/{mt}/pets/7")
    check("a deleted mock stops answering", st == 404, st)
    for it in (mk, mk2):
        call("DELETE", f"/api/items/{it['id']}", tok=A)

    st, r = call("GET", "/api/admin/audit", tok=C)
    check("non-admins can't read the audit log (403)", st == 403, (st, r))

    print("comments")
    st, cm = call("POST", f"/api/comments/{itb['id']}", {"body": "  Is v3 live yet?  "}, C)
    check("a viewer can comment", st == 200 and cm["body"] == "Is v3 live yet?" and cm["user_name"], cm)
    st, r = call("POST", f"/api/comments/{itb['id']}", {"body": "   "}, B)
    check("an empty comment is refused (400)", st == 400, st)
    st, r = call("POST", f"/api/comments/{itb['id']}", {"body": "Yes, since Monday"}, B)
    st, lst = call("GET", f"/api/comments/{itb['id']}", tok=A)
    check("comments list in order", st == 200 and [c["body"] for c in lst] == ["Is v3 live yet?", "Yes, since Monday"], lst)
    st, cnt = call("GET", f"/api/workspaces/{W}/comment-counts", tok=C)
    check("comment counts per document", st == 200 and cnt.get(itb["id"]) == 2, cnt)
    st, r = call("PUT", f"/api/comment/{cm['id']}", {"body": "edited by someone else"}, B)
    check("only the author edits a comment (403)", st == 403, st)
    st, r = call("PUT", f"/api/comment/{cm['id']}", {"body": "Is v3 live?"}, C)
    st2, lst = call("GET", f"/api/comments/{itb['id']}", tok=C)
    check("...and the author can", st == 200 and lst[0]["body"] == "Is v3 live?" and lst[0]["edited_at"] > 0, lst[0])
    st, r = call("DELETE", f"/api/comment/{lst[1]['id']}", tok=C)
    check("a viewer can't delete someone else's comment (403)", st == 403, st)
    st, r = call("DELETE", f"/api/comment/{cm['id']}", tok=A)
    check("a workspace owner can", st == 200, (st, r))
    st, r = call("GET", "/api/comments/no-such-doc", tok=A)
    check("comments on an unknown document: 404", st == 404, st)

    st, r = call("PUT", f"/api/teams/{T}/members/{ada}", {"role": "admin"}, A)
    check("the only owner can't step down (400)", st == 400, (st, r))
    st, r = call("DELETE", f"/api/teams/{T}/members/{ada}", tok=A)
    check("...or leave (400)", st == 400, (st, r))
    st, r = call("PUT", f"/api/teams/{T}/members/{bea}", {"role": "admin"}, A)
    check("owner makes Bea admin", st == 200, r)
    st, r = call("PUT", f"/api/teams/{T}/members/{ada}", {"role": "viewer"}, B)
    check("an admin can't demote the owner (403)", st == 403, (st, r))
    st, r = call("PUT", f"/api/teams/{T}/members/{cy}", {"role": "owner"}, B)
    check("an admin can't make someone owner (403)", st == 403, (st, r))
    st, r = call("DELETE", f"/api/teams/{T}/members/{ada}", tok=B)
    check("an admin can't remove the owner (403)", st == 403, (st, r))
    st, r = call("DELETE", f"/api/teams/{T}", tok=B)
    check("an admin can't delete the team (403)", st == 403, (st, r))
    st, r = call("PUT", f"/api/teams/{T}", {"name": "Backend team"}, B)
    check("an admin can rename it", st == 200, r)
    st, r = call("POST", f"/api/teams/{T}/members", {"email": "new.lead@test.local", "role": "viewer"}, B)
    listed = {x["email"] for x in call("GET", "/api/admin/users", tok=A)[1]}
    check("only a server admin makes accounts by email; a team admin sends a link (404)", st == 404 and "temp_password" not in json.dumps(r) and "new.lead@test.local" not in listed, (st, r))
    st, r = call("PUT", f"/api/teams/{T}/members/{bea}", {"role": "editor"}, A)
    check("owner makes Bea editor again", st == 200, r)

    print("workspaces in a team")
    st, r = call("POST", "/api/workspaces", {"name": "Nope", "team_id": T}, C)
    check("a viewer can't create a workspace in the team (403)", st == 403, (st, r))
    st, wp = call("POST", "/api/workspaces", {"name": "Payments (private)", "team_id": T, "private": True}, B)
    check("an editor creates a private workspace and owns it", st == 200 and wp["private"] and wp["role"] == "owner" and wp["team_id"] == T, wp)
    P = wp["id"]
    st, r = call("GET", f"/api/workspaces/{P}/snapshot", tok=C)
    check("a teammate who wasn't added can't open it (404)", st == 404, st)
    st, me_c = call("GET", "/api/me", tok=C)
    check("...and doesn't see it listed", not any(w["id"] == P for w in me_c["workspaces"]), me_c)
    st, r = call("GET", f"/api/workspaces/{P}/snapshot", tok=A)
    check("the team's owner can always open it", st == 200, st)
    st, mem = call("GET", f"/api/workspaces/{P}/members", tok=B)
    who = {m["email"]: m for m in mem}
    check("its people: the creator, and the team owner through the team", st == 200 and set(who) == {"bea@test.local", "ada@test.local"} and who["ada@test.local"].get("via_team") is True and not who["bea@test.local"].get("via_team"), mem)
    st, r = call("POST", f"/api/workspaces/{P}/members", {"email": " Cy@Test.Local ", "role": "owner"}, B)
    check("give Cy his own role in it (by email, any letter case)", st == 200, r)
    st, r = call("PUT", f"/api/workspaces/{P}/members/{cy}", {"role": "viewer"}, B)
    check("change that role", st == 200, r)
    st, r = call("GET", f"/api/workspaces/{P}/snapshot", tok=C)
    check("now Cy can open it", st == 200, st)
    st, r = call("POST", f"/api/workspaces/{P}/collections", {"name": "x"}, C)
    check("...but not change it (403)", st == 403, st)
    st, r = call("PUT", f"/api/workspaces/{P}", {"name": "Hijack"}, C)
    check("...or rename it (403)", st == 403, st)
    st, r = call("POST", "/api/admin/users", {"email": "dee@test.local"}, A)
    check("admin adds a user by email only: a temporary password comes back", st == 200 and len(r.get("temp_password") or "") == 12 and r["name"] == "Dee", {k: v for k, v in r.items() if k != "temp_password"})
    dee, temp_d = r["id"], r["temp_password"]
    st, r = call("POST", f"/api/workspaces/{P}/members", {"user_id": dee, "role": "viewer"}, B)
    check("someone outside the team can't be added to its workspace (400)", st == 400, (st, r))
    st, r = call("DELETE", f"/api/workspaces/{P}/members/{cy}", tok=B)
    check("take Cy's role away", st == 200, r)
    st, r = call("GET", f"/api/workspaces/{P}/snapshot", tok=C)
    check("...and he is out again (404)", st == 404, st)
    st, r = call("PUT", f"/api/workspaces/{P}", {"private": False}, B)
    check("open it to the team", st == 200, r)
    st, r = call("GET", f"/api/workspaces/{P}/snapshot", tok=C)
    check("...and everyone in the team can open it", st == 200, st)
    st, r = call("DELETE", f"/api/workspaces/{P}", tok=C)
    check("a viewer can't delete it (403)", st == 403, st)

    # sharing a personal workspace with the team, and taking it back
    st, r = call("PUT", f"/api/workspaces/{w2['id']}", {"team_id": T}, A)
    check("move a personal workspace into the team", st == 200, r)
    st, r = call("GET", f"/api/workspaces/{w2['id']}/snapshot", tok=B)
    check("...teammates can open it", st == 200, st)
    st, r = call("PUT", f"/api/workspaces/{mine}", {"team_id": T}, A)
    st, me = call("GET", "/api/me", tok=A)
    personal = [w for w in me["workspaces"] if w["team_id"] is None]
    check("moving the last personal one leaves a fresh 'My Workspace'", st == 200 and len(personal) == 1 and personal[0]["id"] != mine and personal[0]["name"] == "My Workspace", me)
    st, snap = call("GET", f"/api/workspaces/{mine}/snapshot", tok=C)
    check("its collections came along", st == 200 and any(c["name"] == "E2E Postman" for c in snap["collections"]), st)
    st, r = call("PUT", f"/api/workspaces/{mine}", {"team_id": None}, B)
    check("an editor can't take the owner's workspace out of the team (403)", st == 403, (st, r))
    st, r = call("PUT", f"/api/workspaces/{mine}", {"team_id": None}, A)
    check("the owner makes it personal again", st == 200, r)
    st, r = call("GET", f"/api/workspaces/{mine}/snapshot", tok=B)
    check("...and teammates lose it (404)", st == 404, st)
    st, r = call("PUT", f"/api/workspaces/{W}", {"team_id": "no-such-team"}, A)
    check("moving to a team that doesn't exist fails (404)", st == 404, (st, r))

    print("live events")
    sa, sb, sc = Socket(A), Socket(B), Socket(C)
    check("sockets are ready", all("ready" in types(s.events(1.0)) for s in (sa, sb, sc)))
    st, r = call("PUT", f"/api/workspaces/{P}", {"private": True}, B)
    check("Cy is told when a workspace closes to him", "teams_changed" in types(sc.events()), None)
    sa.events(), sb.events()
    st, secret = call("POST", f"/api/workspaces/{P}/collections", {"name": "Secret plans"}, B)
    ea, eb, ec = sa.events(), sb.events(), sc.events()
    check("a change in a private workspace reaches the people in it", "collection_upserted" in types(ea) and "collection_upserted" in types(eb), (types(ea), types(eb)))
    check("...and nobody else", "collection_upserted" not in types(ec) and "Secret plans" not in json.dumps(ec), ec)
    st, r = call("POST", f"/api/workspaces/{mine}/collections", {"name": "Only mine"}, A)
    ea, eb = sa.events(), sb.events()
    check("a change in a personal workspace reaches only its owner", "collection_upserted" in types(ea) and eb == [], (types(ea), eb))

    print("team updates")
    st, r = call("POST", f"/api/workspaces/{W}/notices", {"body": "hello"}, A)
    check("off until an admin switches them on (403)", st == 403, (st, r))
    st, r = call("GET", "/api/notices/unread", tok=A)
    check("...unread is empty", st == 200 and r == {}, r)
    st, r = call("PUT", "/api/admin/settings", {"notices": True}, B)
    check("only a server admin can switch them on (403)", st == 403, st)
    st, r = call("PUT", "/api/admin/settings", {"notices": True}, A)
    check("admin switches them on", st == 200 and r["notices"] is True, r)
    check("everyone hears the switch", all("server_settings" in types(s.events()) for s in (sa, sb, sc)))
    st, n1 = call("POST", f"/api/workspaces/{W}/notices", {"body": "  Login now returns a refresh_token too  "}, A)
    check("post an update", st == 200 and n1["body"] == "Login now returns a refresh_token too" and n1["user_name"] == "Ada Admin" and n1.get("item_id") is None, n1)
    ea, eb, ec = sa.events(), sb.events(), sc.events()
    check("the team gets it live", all("notice_posted" in types(e) for e in (ea, eb, ec)), (types(ea), types(eb), types(ec)))
    st, r = call("GET", "/api/notices/unread", tok=B)
    check("a teammate has one unread", r == {W: 1}, r)
    st, r = call("GET", "/api/notices/unread", tok=A)
    check("your own post is never unread", r == {}, r)
    st, n2 = call("POST", f"/api/workspaces/{W}/notices", {"item_id": itb["id"]}, B)
    check("'Notify team' about a request, no text needed", st == 200 and n2.get("item_label") == "GET Ping" and n2.get("item_id") == itb["id"] and n2["body"] == "", n2)
    st, r = call("POST", f"/api/workspaces/{W}/notices", {"body": "x", "item_id": info_item["id"]}, B)
    check("a request from another workspace can't be attached (400)", st == 400, (st, r))
    st, r = call("POST", f"/api/workspaces/{W}/notices", {"body": "   "}, B)
    check("an empty post is refused (400)", st == 400, (st, r))
    st, r = call("POST", f"/api/workspaces/{W}/notices", {"body": "é" * 4001}, B)
    check("4,001 characters is too long (400)", st == 400, st)
    st, r = call("POST", f"/api/workspaces/{W}/notices", {"body": "é" * 4000}, B)
    check("4,000 (non-ASCII) characters fit", st == 200, st)
    n3 = r
    st, feed = call("GET", f"/api/workspaces/{W}/notices", tok=C)
    check("the feed, oldest first, with the read marker", st == 200 and [n["id"] for n in feed["notices"]] == [n1["id"], n2["id"], n3["id"]] and feed["last_read"] == 0 and feed["more"] is False, {k: v for k, v in feed.items() if k != "notices"})
    st, r = call("GET", "/api/notices/unread", tok=C)
    check("three unread for Cy", r == {W: 3}, r)
    st, r = call("POST", f"/api/workspaces/{W}/notices/read", {"last_id": n2["id"]}, C)
    st, r = call("GET", "/api/notices/unread", tok=C)
    check("read up to the second: one left", r == {W: 1}, r)
    st, r = call("POST", f"/api/workspaces/{W}/notices/read", {"last_id": n1["id"]}, C)
    st, r = call("GET", "/api/notices/unread", tok=C)
    check("the read marker never moves back", r == {W: 1}, r)
    st, r = call("GET", f"/api/workspaces/{W}/notices?before={n2['id']}", tok=C)
    check("paging: posts before an id", st == 200 and [n["id"] for n in r["notices"]] == [n1["id"]], r)
    st, r = call("DELETE", f"/api/notices/{n1['id']}", tok=C)
    check("a viewer can't delete someone else's post (403)", st == 403, st)
    st, r = call("DELETE", f"/api/notices/{n3['id']}", tok=A)
    check("the workspace's owner can", st == 200, r)
    check("...and the team sees it go", "notice_deleted" in types(sc.events()))
    st, r = call("DELETE", f"/api/notices/{n2['id']}", tok=B)
    check("the author deletes their own", st == 200, r)
    st, r = call("GET", "/api/notices/unread", tok=C)
    check("deleted posts no longer count as unread", r == {}, r)
    st, r = call("POST", f"/api/workspaces/{P}/notices", {"body": "private talk"}, B)
    ec = sc.events()
    check("a post in a private workspace stays in it", st == 200 and "notice_posted" not in types(ec), ec)
    st, r = call("GET", f"/api/workspaces/{P}/notices", tok=C)
    check("...its feed is closed to others (404)", st == 404, st)
    st, r = call("GET", "/api/notices/unread", tok=C)
    check("...and it adds no unread count for them", r == {}, r)
    codes = [call("POST", f"/api/workspaces/{W}/notices", {"body": f"spam {i}"}, C)[0] for i in range(21)]
    check("20 posts a minute per person, then 429", codes[:20] == [200] * 20 and codes[20] == 429, codes)
    st, r = call("PUT", "/api/admin/settings", {"notices": False}, A)
    st2, r2 = call("GET", f"/api/workspaces/{W}/notices", tok=B)
    check("switched off again: the feed is closed (403)", st == 200 and st2 == 403, (st, st2))
    st, _ = call("DELETE", f"/api/notices/{n1['id']}", tok=A)
    st2, _ = call("POST", f"/api/workspaces/{W}/notices/read", {"last_id": n1["id"]}, B)
    check("...for deleting and read markers too (403)", st == 403 and st2 == 403, (st, st2))
    call("PUT", "/api/admin/settings", {"notices": True}, A)

    print("leaving and removing")
    for s in (sa, sb, sc):
        s.events()
    st, r = call("DELETE", f"/api/teams/{T}/members/{cy}", tok=A)
    check("owner removes Cy from the team", st == 200, r)
    ea, ec = sa.events(), sc.events()
    check("Cy is told", "teams_changed" in types(ec))
    told = lambda events: [e.get("user_ids") for e in events if e.get("type") == "teams_changed"]
    check("...and nobody is told who else was affected", told(ec) == [[cy]] and told(ea) == [[ada]], (told(ea), told(ec)))
    st, r = call("GET", f"/api/workspaces/{W}/snapshot", tok=C)
    check("...and loses its workspaces (404)", st == 404, st)
    call("POST", f"/api/workspaces/{W}/collections", {"name": "After Cy left"}, A)
    check("...and hears nothing more from them", sc.events() == [])
    st, me_c = call("GET", "/api/me", tok=C)
    check("...keeping only his personal workspace", [w["team_id"] for w in me_c["workspaces"]] == [None] and me_c["teams"] == [], me_c)
    st, r = call("PUT", f"/api/admin/users/{cy}", {"password": pw()}, A)
    check("admin resets Cy's password", st == 200, r)
    st, r = call("GET", "/api/me", tok=C)
    check("...which signs him out everywhere (401)", st == 401, st)
    st, r = call("DELETE", f"/api/teams/{T}/members/{bea}", tok=B)
    check("Bea leaves the team herself", st == 200, r)
    st, r = call("GET", f"/api/workspaces/{P}/snapshot", tok=B)
    check("...and loses even the workspace she created (404)", st == 404, st)
    st, r = call("GET", f"/api/workspaces/{P}/snapshot", tok=A)
    check("...which the team keeps (its owner can open it)", st == 200 and any(c["name"] == "Secret plans" for c in r["collections"]), st)
    for s in (sa, sb, sc):
        s.close()

    print("invites")
    st, inv = call("POST", f"/api/teams/{T}/invites", {"role": "editor"}, A)
    check("create invite link", st == 200 and inv.get("token"), inv)
    st, r = call("GET", f"/api/invite/{inv['token']}")
    check("invite info without signing in", st == 200 and r.get("team") == "Backend team", r)
    pw_e = pw()
    st, r = call("POST", f"/api/invite/{inv['token']}", {"name": "Eve Invited", "email": "eve@test.local", "password": pw_e})
    check("accept with a new account: lands in the team's workspace", st == 200 and r.get("team_id") == T and r.get("workspace_id") in (W, P, w2["id"]) and r.get("token"), {k: v for k, v in r.items() if k != "token"})
    E = r["token"]
    st, me_e = call("GET", "/api/me", tok=E)
    check("...as editor, with her own password (no forced change)", any(t["id"] == T and t["role"] == "editor" for t in me_e["teams"]) and me_e["must_change"] is False, me_e)
    st, r = call("GET", f"/api/workspaces/{P}/snapshot", tok=E)
    check("...but not into private workspaces (404)", st == 404, st)
    st, r = call("POST", f"/api/teams/{T}/invites", {"role": "owner"}, A)
    check("no invite link for the owner role (400)", st == 400, (st, r))
    emails = lambda: {u["email"] for u in call("GET", "/api/admin/users", tok=A)[1]}
    uses = lambda: {i["id"]: i["uses"] for i in call("GET", f"/api/teams/{T}/invites", tok=A)[1]}
    st, r = call("POST", f"/api/invite/{inv['token']}", {}, B)
    check("someone who left can't come back with a link (403)", st == 403, (st, r))
    st, r = call("POST", f"/api/teams/{T}/members", {"email": "bea@test.local", "role": "admin"}, A)
    check("...the owner adds her again, as admin", st == 200 and r["created"] is False, r)
    st, adm = call("POST", f"/api/teams/{T}/invites", {"role": "admin"}, B)
    check("an admin makes an admin link", st == 200 and adm.get("token"), adm)
    st, r = call("POST", f"/api/invite/{adm['token']}", {}, E)
    st2, me_e = call("GET", "/api/me", tok=E)
    check("a link never changes the role of someone already in the team", st == 200 and r.get("role") == "editor" and r.get("token") is None and any(t["id"] == T and t["role"] == "editor" for t in me_e["teams"]), (st, r))
    check("...and none of its uses is spent", uses() == {inv["id"]: 1, adm["id"]: 0}, uses())
    st, r = call("POST", f"/api/invite/{adm['token']}", {"name": "Eve Again", "email": "EVE@test.local", "password": pw()})
    check("an email that already has an account is refused (409), no use spent", st == 409 and uses()[adm["id"]] == 0, (st, r))
    st, r = call("PUT", f"/api/teams/{T}/members/{bea}", {"role": "editor"}, A)
    st2, r2 = call("GET", f"/api/invite/{adm['token']}")
    check("when its maker stops being an admin, the link stops working (404)", st == 200 and st2 == 404 and adm["id"] not in uses(), (st, st2, r2))
    st, r = call("POST", f"/api/invite/{adm['token']}", {"name": "Mallory", "email": "mal@test.local", "password": pw()})
    check("...for joining too, and no account is made", st == 404 and "mal@test.local" not in emails(), (st, r))
    call("PUT", f"/api/teams/{T}/members/{bea}", {"role": "admin"}, A)
    st, one = call("POST", f"/api/teams/{T}/invites", {"role": "viewer", "max_uses": 1}, B)
    check("a link for one person only", st == 200 and one.get("max_uses") == 1, one)
    st, r = call("POST", f"/api/invite/{one['token']}", {"name": "Fay First", "email": "fay@test.local", "password": pw()})
    check("...the first one joins", st == 200 and r.get("role") == "viewer" and r.get("token"), {k: v for k, v in r.items() if k != "token"} if isinstance(r, dict) else r)
    st, r = call("POST", f"/api/invite/{one['token']}", {"name": "Gus Second", "email": "gus@test.local", "password": pw()})
    check("...the second is too late (404) and gets no account", st == 404 and "gus@test.local" not in emails() and "fay@test.local" in emails(), (st, r))
    st, last = call("POST", f"/api/teams/{T}/invites", {"role": "editor"}, B)
    st, r = call("DELETE", f"/api/teams/{T}/members/{bea}", tok=B)
    st2, r2 = call("GET", f"/api/invite/{last['token']}")
    check("when its maker leaves the team, the link stops working (404)", st == 200 and st2 == 404, (st, st2, r2))
    check("...the owner's own link still works", call("GET", f"/api/invite/{inv['token']}")[0] == 200)

    print("MCP and tokens")
    st, t = call("POST", "/api/tokens", {"name": "e2e"}, A)
    check("create API token", st == 200 and str(t.get("token", "")).startswith("af_"), {k: v for k, v in t.items() if k != "token"})
    TK = t["token"]
    rpc = lambda i, method, params=None, tok=TK: call("POST", "/mcp", {"jsonrpc": "2.0", "id": i, "method": method, **({"params": params} if params else {})}, tok)
    st, r = rpc(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "1"}})
    check("MCP initialize", st == 200 and r.get("result", {}).get("serverInfo"), r)
    st, r = rpc(2, "tools/list")
    names = [t["name"] for t in r.get("result", {}).get("tools", [])]
    check(f"MCP lists its tools ({len(names)}), with notify_team", st == 200 and len(names) >= 15 and "notify_team" in names and "list_workspaces" in names, names)
    st, r = rpc(3, "tools/call", {"name": "list_workspaces", "arguments": {}})
    check("MCP list_workspaces", st == 200 and "Backend" in json.dumps(r), str(r)[:200])
    st, r = rpc(4, "tools/call", {"name": "notify_team", "arguments": {"workspace_id": W, "message": "Deployed v2 of /login", "request_id": itb["id"]}})
    check("MCP notify_team posts an update", st == 200 and not r.get("result", {}).get("isError"), str(r)[:300])
    st, feed = call("GET", f"/api/workspaces/{W}/notices", tok=E)
    check("...which teammates see", any(n["body"] == "Deployed v2 of /login" and n.get("item_label") == "GET Ping" for n in feed["notices"]), str(feed)[:300])
    st, r = rpc(5, "tools/call", {"name": "send_request", "arguments": {"method": "GET", "url": BASE + "/api/info"}})
    check("MCP send_request", st == 200 and "Apiferry" in json.dumps(r), str(r)[:200])
    st, r = rpc(6, "tools/list", tok=None)
    check("MCP without a token (401)", st == 401, st)
    st, r = call("POST", "/api/auth/login", {"email": "dee@test.local", "password": temp_d})
    D = r["token"]
    st, r = call("POST", "/api/tokens", {"name": "too early"}, D)
    check("no API token while the password is still a temporary one (403)", st == 403, (st, r))
    call("POST", "/api/auth/password", {"current": temp_d, "new": pw()}, D)
    st, td = call("POST", "/api/tokens", {"name": "dee"}, D)
    check("...with her own password she can make one", st == 200 and str(td.get("token", "")).startswith("af_"), st)
    st, r = rpc(7, "tools/list", tok=td["token"])
    check("...and it works", st == 200, st)
    st, r = call("PUT", f"/api/admin/users/{dee}", {"password": pw()}, A)
    st2, r2 = rpc(8, "tools/list", tok=td["token"])
    st3, r3 = call("GET", "/api/me", tok=D)
    check("an admin's password reset ends the account's API tokens and sessions (401)", st == 200 and st2 == 401 and st3 == 401, (st, st2, st3))

    print("WebSocket requests")
    wurl = ws_echo_server()
    fr = relay(A, wurl, [["X-Who", "ann"]], [{"t": "msg", "text": "hello"}, {"t": "close"}], want=3)
    check("the relay connects and reports the handshake", fr[0].get("t") == "open" and fr[0].get("status") == 101 and ["x-echo", "yes"] in fr[0].get("headers", []), fr[:1])
    check("...sends with the request's headers and passes replies back", fr[1] == {"t": "msg", "text": "ann:hello"}, fr)
    check("...and reports the close", fr[2].get("t") == "close" and fr[2].get("code") == 1000 and fr[2].get("reason") == "bye", fr)
    fr = relay("not-a-token", wurl)
    check("signed-out sockets are refused", fr[0].get("t") == "error", fr)
    fr = relay(A, "ws://127.0.0.1:1/x")
    check("an unreachable target is an error message", fr[0].get("t") == "error" and "Could not connect" in fr[0].get("msg", ""), fr)
    fr = relay(A, "http://x")
    check("...and so is a non-WebSocket URL", fr[0].get("t") == "error", fr)

    print("sending, sessions, admin")
    st, r = call("POST", "/api/send", {"method": "GET", "url": BASE + "/api/info", "headers": [], "body": {"kind": "none"}}, A)
    check("send through the server", st == 200 and r.get("ok", {}).get("status") == 200, str(r)[:200])
    echo = echo_server()
    data = base64.b64encode(b"hello file").decode()
    st, r = call("POST", "/api/send", {"method": "POST", "url": echo, "headers": [], "body": {"kind": "multipart", "data": [["note", "hi"]]},
                                       "files": [{"field": "upload", "file_name": "a.txt", "data": data}]}, A)
    got = json.loads(r.get("ok", {}).get("body", "{}") or "{}")
    check("form-data file fields are sent as multipart file parts", 'name="upload"; filename="a.txt"' in got.get("body", "") and "hello file" in got.get("body", "") and 'name="note"' in got.get("body", ""), str(r)[:300])
    st, r = call("POST", "/api/send", {"method": "PUT", "url": echo, "headers": [["Content-Type", "text/plain"]], "body": {"kind": "none"},
                                       "files": [{"field": None, "file_name": "a.txt", "data": data}]}, A)
    got = json.loads(r.get("ok", {}).get("body", "{}") or "{}")
    check("a binary body sends the file's bytes", got.get("body") == "hello file" and got.get("type") == "text/plain", got)
    proxy = echo.rsplit("/", 1)[0]
    st, r = call("POST", "/api/send", {"method": "GET", "url": "http://api.example.invalid/via-proxy", "headers": [], "body": {"kind": "none"}, "net": {"proxy": proxy}}, A)
    got = json.loads(r.get("ok", {}).get("body", "{}") or "{}")
    check("a custom proxy carries the request", got.get("path") == "http://api.example.invalid/via-proxy", r)
    dg = digest_server()
    st, r = call("POST", "/api/send", {"method": "GET", "url": dg + "/secret?x=1", "headers": [], "body": {"kind": "none"}, "sign": {"type": "digest", "username": "dee", "password": "s3cret"}}, A)
    check("Digest auth answers the server's challenge", r.get("ok", {}).get("status") == 200, r)
    st, r = call("POST", "/api/send", {"method": "GET", "url": dg + "/secret", "headers": [], "body": {"kind": "none"}, "sign": {"type": "digest", "username": "dee", "password": "wrong"}}, A)
    check("...and a wrong password stays 401", r.get("ok", {}).get("status") == 401, r)
    st, r = call("POST", "/api/send", {"method": "POST", "url": echo, "headers": [["Content-Type", "application/json"]], "body": {"kind": "text", "data": "{}"},
        "sign": {"type": "aws", "access_key": "AKIDEXAMPLE", "secret_key": "abc", "session_token": "", "region": "eu-west-1", "service": "execute-api"}}, A)
    got = json.loads(r.get("ok", {}).get("body", "{}") or "{}")
    hs = {k.lower(): v for k, v in (got.get("headers") or {}).items()} if isinstance(got.get("headers"), dict) else {k.lower(): v for k, v in (got.get("headers") or [])}
    check("AWS Signature signs the request", hs.get("authorization", "").startswith("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/") and "/eu-west-1/execute-api/aws4_request" in hs.get("authorization", "") and "x-amz-date" in hs, got)
    st, r = call("POST", "/api/send", {"method": "GET", "url": echo, "headers": [], "body": {"kind": "none"}}, A)
    t = r.get("ok", {}).get("timings") or {}
    check("the response time is broken down", all(k in t for k in ("dns_ms", "wait_ms", "download_ms")), r.get("ok", {}).get("timings"))
    st, r = call("POST", "/api/send", {"method": "GET", "url": echo, "headers": [], "body": {"kind": "none"}, "net": {"client_cert": "not a pem", "client_key": "x"}}, A)
    check("a bad client certificate is reported clearly", "client certificate" in str(r.get("error", "")), r)
    st, r = call("POST", "/api/send", {"method": "GET", "url": "http://127.0.0.1:1/", "headers": [], "body": {"kind": "none"}, "timeout_ms": 3000}, A)
    check("a failed send is reported, not a crash", st == 200 and "error" in r, r)
    st, r = call("GET", "/api/admin/users", tok=E)
    check("non-admins are kept out of the admin API (403)", st == 403, st)
    st, r = call("DELETE", f"/api/admin/users/{ada}", tok=A)
    check("an admin can't delete their own account (400)", st == 400, (st, r))
    st, r = call("PUT", f"/api/admin/users/{ada}", {"name": "Not Ada", "is_admin": False}, A)
    st2, me = call("GET", "/api/me", tok=A)
    check("giving up one's own admin rights is refused, and nothing is changed (400)", st == 400 and me["user"]["name"] == "Ada Admin" and me["user"]["is_admin"], (st, me["user"]))
    st, r = call("PUT", f"/api/admin/users/{ada}", {"password": pw()}, A)
    st2, _ = call("GET", "/api/me", tok=A)
    check("an admin who resets their own password stays signed in here", st == 200 and st2 == 200, (st, st2))
    st, r = call("DELETE", f"/api/admin/users/{bea}", tok=A)
    check("admin deletes a user", st == 200, r)
    st, r = call("GET", "/api/me", tok=B)
    check("...whose sessions end (401)", st == 401, st)
    st, r = call("DELETE", f"/api/workspaces/{w2['id']}", tok=E)
    check("an editor can't delete the owner's workspace (403)", st == 403, st)
    st, made2 = call("POST", "/api/teams", {"name": "Eve's own"}, E)
    check("anyone can start a team of their own", st == 200 and made2["team"]["role"] == "owner", made2)
    T2 = made2["team"]["id"]
    st, r = call("DELETE", f"/api/teams/{T2}", tok=A)
    check("a server admin can't delete a team they are not in (404)", st == 404, (st, r))
    call("POST", f"/api/teams/{T2}/members", {"email": "ada@test.local", "role": "admin"}, E)
    st, r = call("DELETE", f"/api/teams/{T2}", tok=A)
    check("...nor one they only help to run (403)", st == 403, (st, r))
    st, r = call("DELETE", f"/api/teams/{T2}", tok=E)
    check("its owner can", st == 200, r)
    st, r = call("DELETE", f"/api/teams/{T}", tok=A)
    check("owner deletes the team", st == 200, r)
    st, me = call("GET", "/api/me", tok=A)
    check("...and its workspaces go with it; personal ones stay", me["teams"] == [] and {w["id"] for w in me["workspaces"]} == {mine, personal[0]["id"]}, me)
    st, me_e = call("GET", "/api/me", tok=E)
    check("...members keep their personal workspace", [w["team_id"] for w in me_e["workspaces"]] == [None], me_e)
    call("POST", "/api/auth/logout", tok=E)
    st, _ = call("GET", "/api/me", tok=E)
    check("signing out ends the session (401)", st == 401, st)
    codes = [call("POST", "/api/auth/login", {"email": "nobody@test.local", "password": "wrong-pass-123"})[0] for _ in range(11)]
    check("10 failed sign-ins, then 429", codes[:10] == [401] * 10 and codes[10] == 429, codes)

    print("audit log")
    time.sleep(0.3)  # written in the background
    st, log = call("GET", "/api/admin/audit", tok=A)
    acts = [r["action"] for r in log] if st == 200 else []
    check("admins read the audit log", st == 200 and len(log) > 5, (st, str(log)[:200]))
    check("...with failed and blocked sign-ins", "signin.failed" in acts and "signin.blocked" in acts, acts[:12])
    check("...members added, invites and the server's setup", all(a in acts for a in ["member.add", "invite.create", "server.setup"]), sorted(set(acts)))
    fail_row = next((r for r in log if r["action"] == "signin.failed"), {})
    check("...failed sign-ins carry the address", fail_row.get("ip") == "127.0.0.1", fail_row)
    add = next((r for r in log if r["action"] == "member.add"), {})
    check("...ids are shown as names", "team:" not in add.get("target", "team:") and '"' in add.get("target", ""), add)
    st, only = call("GET", "/api/admin/audit?action=signin.failed&q=nobody", tok=A)
    check("filter by kind and text", st == 200 and only and all(r["action"] == "signin.failed" and "nobody" in r["actor"] for r in only), only[:2])
    st, html = call("GET", "/", raw=True)
    check("the web app is served", st == 200 and b"<html" in html.lower() and b"afNotify" in html)
    check("...with the pm script sandbox inlined (scripts run in a Worker)", b"af-sandbox" in html and b"@@SANDBOX@@" not in html and b"sendRequest" in html, len(html))
finally:
    server.terminate()
    try:
        server.wait(timeout=5)
    except subprocess.TimeoutExpired:
        server.kill()
    shutil.rmtree(DATA_DIR, ignore_errors=True)

# ---------- "This computer": the desktop app's built-in server (--local) ----------
print("\nstandalone (--local)")
ldata = tempfile.mkdtemp(prefix="apiferry-local-")
def local_run():
    p = subprocess.Popen([BIN, "--local", "--data", ldata], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    url = tok = None
    for _ in range(40):
        line = p.stdout.readline()
        if line.strip().startswith("api:"):
            url = line.split()[1]
        if line.strip().startswith("token:"):
            tok = line.split()[1]
            break
    return p, url, tok
def lcall(url, method, path, body=None, tok=None):
    global BASE
    keep, BASE = BASE, url
    try:
        return call(method, path, body, tok)
    finally:
        BASE = keep
lp, lurl, ltok = local_run()
try:
    check("starts on 127.0.0.1 with a session", bool(lurl) and lurl.startswith("http://127.0.0.1:") and bool(ltok), lurl)
    st, me = lcall(lurl, "GET", "/api/me", tok=ltok)
    check("signed in to the built-in account, with a personal workspace", st == 200 and len(me["workspaces"]) == 1, (st, me))
    ws = me["workspaces"][0]["id"]
    st, col = lcall(lurl, "POST", f"/api/workspaces/{ws}/collections", {"name": "Kept locally"}, ltok)
    check("saves a collection", st == 200, (st, col))
    check("no token: 401", lcall(lurl, "GET", "/api/me")[0] == 401)
    check("password sign-in to it is refused", lcall(lurl, "POST", "/api/auth/login", {"email": "me@this.computer", "password": "anything-123"})[0] == 401)
    check("sign-up is closed", lcall(lurl, "POST", "/api/auth/register", {"name": "x", "email": "x@test.local", "password": "abcdefgh12", "setup_code": ""})[0] in (400, 403))
    if os.name == "posix":
        check("data folder readable only by this user", (os.stat(ldata).st_mode & 0o077) == 0, oct(os.stat(ldata).st_mode))
finally:
    lp.terminate(); lp.wait(timeout=5)
lp, lurl2, ltok2 = local_run()
try:
    check("next start: a new session, the old one is gone", ltok2 != ltok and lcall(lurl2, "GET", "/api/me", tok=ltok)[0] == 401)
    st, snap = lcall(lurl2, "GET", f"/api/workspaces/{ws}/snapshot", tok=ltok2)
    check("...and the saved collection is still there", st == 200 and any(c["name"] == "Kept locally" for c in snap["collections"]), (st, snap if st != 200 else [c["name"] for c in snap["collections"]]))
finally:
    lp.terminate(); lp.wait(timeout=5)
    shutil.rmtree(ldata, ignore_errors=True)

print(f"\n{ok} passed, {fail} failed")
sys.exit(1 if fail else 0)
