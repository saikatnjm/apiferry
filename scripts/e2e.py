#!/usr/bin/env python3
"""End-to-end test of a real Apiferry server over HTTP and WebSocket.

    python3 scripts/e2e.py [path/to/apiferry-server]      (default: target/release/apiferry-server)

It starts the server on a free port with an empty, temporary data folder, creates the admin
account with the setup code the server prints, and then walks through what teams actually do:
personal workspaces, teams, private workspaces, who can open and change what, Team updates,
accounts made by an admin, invites, live events, the MCP endpoint. Nothing outside the
temporary folder is touched. Standard library only.
"""
import base64, json, os, re, secrets, shutil, socket, struct, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request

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


IDP = {}


def idp_server():
    """A fake OpenID Connect provider: discovery, and a token endpoint that checks PKCE and
    returns an ID token with the claims the test sets in IDP."""
    import http.server, threading, hashlib, urllib.parse
    class H(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a): pass
        def _json(self, code, v):
            out = json.dumps(v).encode()
            self.send_response(code); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(out))); self.end_headers()
            self.wfile.write(out)
        def do_GET(self):
            b = IDP["base"]
            self._json(200, {"issuer": b, "authorization_endpoint": b + "/authorize", "token_endpoint": b + "/token"})
        def do_POST(self):
            f = dict(urllib.parse.parse_qsl(self.rfile.read(int(self.headers.get("Content-Length") or 0)).decode()))
            want = base64.urlsafe_b64encode(hashlib.sha256(f.get("code_verifier", "").encode()).digest()).rstrip(b"=").decode()
            if f.get("code") != "good-code" or want != IDP.get("challenge") or f.get("client_secret") != "s3cret" or f.get("grant_type") != "authorization_code":
                return self._json(400, {"error": "invalid_grant", "error_description": "bad code, secret or PKCE"})
            enc = lambda v: base64.urlsafe_b64encode(json.dumps(v).encode()).rstrip(b"=").decode()
            self._json(200, {"access_token": "at", "token_type": "Bearer", "id_token": enc({"alg": "RS256"}) + "." + enc(IDP["claims"]) + ".sig"})
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    IDP["base"] = f"http://127.0.0.1:{srv.server_address[1]}"
    return IDP["base"]


def ldap_server():
    """A fake directory: answers a simple bind with success for one name and password."""
    import threading
    srv = socket.socket(); srv.bind(("127.0.0.1", 0)); srv.listen(8)
    def serve(c):
        with c:
            d = c.recv(4096)
            i = d.find(b"\x02\x01\x03\x04")
            n = d[i + 4]; dn = d[i + 5:i + 5 + n].decode()
            j = i + 5 + n
            pw = d[j + 2:j + 2 + d[j + 1]].decode() if d[j] == 0x80 else None
            good = dn == "uid=dora,ou=people,dc=corp,dc=test" and pw == "dir-pass-123"
            c.sendall(bytes([0x30, 0x0c, 0x02, 0x01, 0x01, 0x61, 0x07, 0x0a, 0x01, 0 if good else 49, 0x04, 0x00, 0x04, 0x00]))
    def loop():
        while True:
            c, _ = srv.accept()
            threading.Thread(target=serve, args=(c,), daemon=True).start()
    threading.Thread(target=loop, daemon=True).start()
    return f"ldap://127.0.0.1:{srv.getsockname()[1]}"


def totp_code(secret, step):
    import hmac, hashlib
    key = base64.b32decode(secret + "=" * (-len(secret) % 8))
    h = hmac.new(key, struct.pack(">Q", step), hashlib.sha1).digest()
    o = h[19] & 15
    return "%06d" % ((struct.unpack(">I", h[o:o + 4])[0] & 0x7fffffff) % 1000000)


def no_redirect(path):
    """GET without following a redirect: (status, Location)."""
    class NR(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, *a, **k): return None
    try:
        r = urllib.request.build_opener(NR).open(BASE + path, timeout=30)
        return r.status, r.headers.get("Location", "")
    except urllib.error.HTTPError as e:
        return e.code, e.headers.get("Location", "")


GRPC_FAKE = r"""
const http2 = require('http2');
const frame = b => { const h = Buffer.alloc(5); h.writeUInt32BE(b.length, 1); return Buffer.concat([h, b]); };
const unframe = b => { const out = []; let i = 0; while (i + 5 <= b.length) { const n = b.readUInt32BE(i + 1); out.push(b.subarray(i + 5, i + 5 + n)); i += 5 + n; } return out; };
const str = (f, s) => { const b = Buffer.from(s); return Buffer.concat([Buffer.from([f << 3 | 2, b.length]), b]); };
const firstString = m => m.length > 2 && m[0] === 0x0a ? m.subarray(2, 2 + m[1]).toString() : '';
const item = (id, price) => Buffer.concat([str(1, id), Buffer.from([0x10, price])]);
const srv = http2.createServer();
srv.on('stream', (st, h) => {
  const chunks = [];
  st.on('data', c => chunks.push(c));
  st.on('end', () => {
    const msgs = unframe(Buffer.concat(chunks)), path = h[':path'];
    const head = { ':status': 200, 'content-type': 'application/grpc', 'x-echo': h['x-token'] || '' };
    if (path === '/shop.v1.Shop/Get') {
      const id = firstString(msgs[0] || Buffer.alloc(0));
      if (id === 'missing') { st.respond(Object.assign(head, { 'grpc-status': '5', 'grpc-message': 'no%20such%20item' }), { endStream: true }); return; }
      st.respond(head, { waitForTrailers: true });
      st.on('wantTrailers', () => st.sendTrailers({ 'grpc-status': '0', 'x-trailer': 'yes' }));
      st.end(frame(item(id, 42)));
    } else if (path === '/shop.v1.Shop/Watch') {
      st.respond(head, { waitForTrailers: true });
      st.on('wantTrailers', () => st.sendTrailers({ 'grpc-status': '0' }));
      st.write(frame(item('a', 1))); st.write(frame(item('b', 2))); st.end(frame(item('c', 3)));
    } else if (path === '/shop.v1.Shop/Upload') {
      st.respond(head, { waitForTrailers: true });
      st.on('wantTrailers', () => st.sendTrailers({ 'grpc-status': '0' }));
      st.end(frame(str(1, 'got ' + msgs.map(firstString).join(','))));
    } else {
      st.respond(Object.assign(head, { 'grpc-status': '12', 'grpc-message': 'unknown method' }), { endStream: true });
    }
  });
});
srv.listen(0, '127.0.0.1', () => console.log(srv.address().port));
"""

SHOP_PROTO = """syntax = "proto3";
package shop.v1;
message Item { string id = 1; int64 price_cents = 2; }
message GetItem { string id = 1; }
service Shop {
  rpc Get (GetItem) returns (Item);
  rpc Watch (GetItem) returns (stream Item);
  rpc Upload (stream Item) returns (GetItem);
}
"""


def mqtt_broker():
    """A tiny MQTT 3.1.1 broker: one client at a time is enough for the test. Accepts the user
    "u" with password "p", answers subscriptions, and delivers what is published to subscribers
    of the exact topic (and of "#")."""
    import threading
    srv = socket.socket(); srv.bind(("127.0.0.1", 0)); srv.listen(4)
    def read_packet(c):
        h = c.recv(1)
        if not h: return None, None
        n, mul = 0, 1
        while True:
            b = c.recv(1)[0]; n += (b & 127) * mul; mul *= 128
            if b < 128: break
        body = b""
        while len(body) < n: body += c.recv(n - len(body))
        return h[0], body
    def pkt(kind, body):
        n, out = len(body), b""
        while True:
            b = n % 128; n //= 128
            out += bytes([b | (128 if n else 0)])
            if not n: break
        return bytes([kind]) + out + body
    def serve(c):
        subs = []
        with c:
            h, body = read_packet(c)
            # CONNECT: "MQTT", level, flags, keepalive, client id, user, pass
            flags = body[7]; i = 10
            def s():
                nonlocal i
                n = int.from_bytes(body[i:i + 2], "big"); v = body[i + 2:i + 2 + n].decode(); i += 2 + n; return v
            s()
            user = s() if flags & 0x80 else None
            pw = s() if flags & 0x40 else None
            c.sendall(bytes([0x20, 2, 0, 0 if (user, pw) == ("u", "p") else 4]))
            if (user, pw) != ("u", "p"): return
            while True:
                h, body = read_packet(c)
                if h is None: return
                kind = h >> 4
                if kind == 8:
                    pid = body[:2]; n = int.from_bytes(body[2:4], "big"); topic = body[4:4 + n].decode(); subs.append(topic)
                    c.sendall(pkt(0x90, pid + bytes([body[4 + n]])))
                    if topic == "greet": c.sendall(pkt(0x31, b"\x00\x05greet" + b"hello, retained"))
                elif kind == 3:
                    qos = (h >> 1) & 3
                    n = int.from_bytes(body[:2], "big"); topic = body[2:2 + n].decode(); at = 2 + n
                    if qos: c.sendall(bytes([0x40, 2]) + body[at:at + 2]); at += 2
                    if topic in subs or "#" in subs:
                        c.sendall(pkt(0x30, body[:2 + n] + body[at:]))
                elif kind == 12: c.sendall(bytes([0xd0, 0]))
                elif kind == 14: return
    def loop():
        while True:
            c, _ = srv.accept()
            threading.Thread(target=serve, args=(c,), daemon=True).start()
    threading.Thread(target=loop, daemon=True).start()
    return f"mqtt://127.0.0.1:{srv.getsockname()[1]}"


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


def upload(path, data, tok, mime="application/octet-stream"):
    req = urllib.request.Request(BASE + path, method="POST", data=data)
    req.add_header("Content-Type", mime)
    req.add_header("Authorization", "Bearer " + tok)
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.status, json.loads(r.read())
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
    print("published API documentation")
    check("...descriptions are Markdown, still escaped", "&lt;script&gt;" in html and "<script>alert" not in html)
    check("...each request has code samples", 'data-lang="curl"' in html and 'data-lang="python"' in html and "Bearer &lt;token&gt;" in html, "samples")
    st, denv = call("POST", f"/api/workspaces/{W}/environments", {"name": "Docs env", "variables": [
        {"key": "baseUrl", "value": "https://api.pets.test/v1", "enabled": True},
        {"key": "token", "value": "env-secret-777", "enabled": True},
        {"key": "otherUrl", "value": "https://hidden.pets.test", "enabled": True, "secret": True}]}, A)
    st, sh2 = call("POST", f"/api/collections/{pets['id']}/share", {"environment_id": denv["id"]}, A)
    check("publishing with an environment keeps the same link", st == 200 and sh2.get("token") == tok and sh2.get("environment_id") == denv["id"], sh2)
    st, inf = call("GET", f"/api/collections/{pets['id']}/share", tok=C)
    check("...and says which environment", inf.get("environment_id") == denv["id"], inf)
    st, html = call("GET", f"/share/{tok}", raw=True)
    html = html.decode() if isinstance(html, bytes) else html
    check("...its web addresses fill in {{baseUrl}}", "https://api.pets.test/v1/me" in html, "no baseUrl")
    check("...other values and secret ones never show", "env-secret-777" not in html and "hidden.pets.test" not in html, "leak")
    st, other_env = call("POST", f"/api/workspaces/{mine}/environments", {"name": "Elsewhere"}, A)
    st, r = call("POST", f"/api/collections/{pets['id']}/share", {"environment_id": other_env["id"]}, A)
    check("an environment from another workspace is refused (400)", st == 400, (st, r))
    st, ak = call("POST", f"/api/collections/{pets['id']}/items", {"name": "Key auth", "data": {"kind": "request", "method": "GET", "url": "{{baseUrl}}/k",
        "auth": {"type": "apikey", "key": "X-Pets-Key", "value": "pk-999", "in": "header"}, "description": "## Notes\n\n**Needs** a key."}}, A)
    st, html = call("GET", f"/share/{tok}", raw=True)
    html = html.decode() if isinstance(html, bytes) else html
    check("API-key auth shows its header name, not its value", "X-Pets-Key" in html and "&lt;api key&gt;" in html and "pk-999" not in html, "apikey")
    check("...and Markdown becomes headings and bold", "<h5>Notes</h5>" in html and "<strong>Needs</strong>" in html, "md")
    st, pm = call("GET", f"/share/{tok}/postman.json")
    blob = json.dumps(pm)
    check("the Postman download hides them too", st == 200 and pm["info"]["name"] == "Pets" and "sk-live-123456" not in blob and "real-bearer-secret" not in blob and "pk-999" not in blob, st)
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

    print("team chat")
    for s_ in (sa, sb, sc):
        s_.events(0.2)
    st, r = call("GET", "/api/chat/unread", tok=C)
    check("no chat yet: nothing unread", st == 200 and r == {}, r)
    st, chat = call("GET", f"/api/workspaces/{W}/chat", tok=C)
    gen = next((c for c in chat.get("channels", []) if c["name"] == "general"), None) if st == 200 else None
    check("opening chat makes #general, viewers included", gen is not None and any(p["id"] == bea for p in chat["people"]), chat)
    st, r = call("POST", f"/api/workspaces/{W}/chat", {"name": "Release Notes"}, C)
    check("a viewer can't make a channel (403)", st == 403, (st, r))
    st, rel = call("POST", f"/api/workspaces/{W}/chat", {"name": "  #Release Notes "}, B)
    check("an editor can, the name tidied", st == 200 and rel["name"] == "release-notes", rel)
    check("...and the workspace hears of it", "chat" in types(sc.events()), None)
    st, r = call("POST", f"/api/workspaces/{W}/chat", {"name": "release notes"}, A)
    check("the same name twice is refused (409)", st == 409, (st, r))
    st, m1 = call("POST", f"/api/chat/{gen['id']}/messages", {"body": "  Changed the login request @Cy  ", "card": {"kind": "request", "id": itb["id"]}, "mentions": [cy, "nobody"]}, B)
    check("post with a card and a mention", st == 200 and m1["body"] == "Changed the login request @Cy" and m1["card"]["name"] == "Ping" and m1["card"]["method"] == "GET" and m1["mentions"] == [cy], m1)
    ea, ec = sa.events(), sc.events()
    check("the team gets it live over the same socket", any(e.get("type") == "chat" and e.get("message", {}).get("id") == m1["id"] for e in ec) and "chat" in types(ea), (types(ea), types(ec)))
    st, r = call("POST", f"/api/chat/{gen['id']}/messages", {"body": "x", "card": {"kind": "request", "id": info_item["id"]}}, B)
    check("a card from another workspace is refused (400)", st == 400, (st, r))
    st, r = call("GET", "/api/chat/unread", tok=C)
    # team chat: the count shows in every workspace of the team he can open
    check("Cy: one unread, one mention", r.get(W) == [1, 1] and all(v == [1, 1] for v in r.values()), r)
    st, m2 = call("POST", f"/api/chat/{gen['id']}/messages", {"body": "viewers can chat"}, C)
    check("a viewer can chat", st == 200, (st, m2))
    st, r = call("GET", "/api/chat/unread", tok=C)
    check("...and writing marks the channel read for him", r == {}, r)
    st, r = call("GET", "/api/chat/unread", tok=B)
    check("Bea: Cy's message is unread", r.get(W) == [1, 0] and all(v == [1, 0] for v in r.values()), r)
    st, r = call("POST", f"/api/chat/{gen['id']}/read", {"last_id": m2["id"]}, B)
    st, r = call("GET", "/api/chat/unread", tok=B)
    check("read marker clears it", st == 200 and r == {}, r)
    st, page = call("GET", f"/api/chat/{gen['id']}/messages", tok=A)
    check("history, oldest first", st == 200 and [m["id"] for m in page["messages"]] == [m1["id"], m2["id"]] and page["more"] is False, page)
    st, page = call("GET", f"/api/chat/{gen['id']}/messages?before={m2['id']}", tok=A)
    check("load older: before an id", [m["id"] for m in page["messages"]] == [m1["id"]], page)
    st, r = call("PUT", f"/api/chat/messages/{m1['id']}", {"body": "edited"}, C)
    check("only the author edits (403)", st == 403, st)
    st, r = call("PUT", f"/api/chat/messages/{m1['id']}", {"body": "edited"}, B)
    check("the author edits", st == 200 and r["body"] == "edited" and r["edited_at"] > 0, r)
    st, r = call("DELETE", f"/api/chat/messages/{m1['id']}", tok=C)
    check("a viewer can't delete someone else's (403)", st == 403, st)
    st, r = call("DELETE", f"/api/chat/messages/{m2['id']}", tok=A)
    check("an admin can", st == 200, r)
    for s_ in (sa, sb, sc):
        s_.events(0.2)
    st, dm = call("POST", f"/api/workspaces/{W}/chat", {"user_id": bea}, C)
    check("a direct message with a teammate", st == 200 and sorted(dm["members"]) == sorted([bea, cy]) and dm["name"] == "", dm)
    st, dm2 = call("POST", f"/api/workspaces/{W}/chat", {"user_id": cy}, B)
    check("...is the same one from either side", st == 200 and dm2["id"] == dm["id"], dm2)
    st, jm = call("POST", f"/api/chat/{dm['id']}/messages", {"body": "just us"}, C)
    ea, eb = sa.events(), sb.events()
    check("a direct message reaches only its two people", "chat" in types(eb) and "just us" not in json.dumps(ea), (types(ea), types(eb)))
    st, r = call("GET", f"/api/chat/{dm['id']}/messages", tok=A)
    check("...and nobody else can read it (404)", st == 404, st)
    st, chat = call("GET", f"/api/workspaces/{W}/chat", tok=A)
    check("...or see it in their list", all(c["id"] != dm["id"] for c in chat["channels"]), chat["channels"])
    mid = jm["id"]
    st, chat = call("GET", f"/api/workspaces/{W}/chat", tok=B)
    d = next((c for c in chat["channels"] if c["id"] == dm["id"]), {})
    check("the list previews the newest message", d.get("last_body") == "just us" and d.get("last_user") and d.get("last_at", 0) > 0, d)
    for s_ in (sa, sb, sc):
        s_.events(0.2)
    st, r = call("POST", f"/api/chat/{dm['id']}/read", {"last_id": mid}, B)
    ea, ec = sa.events(), sc.events()
    check("reading a direct message tells the other person live (read_by, read_to)", any(e.get("type") == "chat" and e.get("read_by") == bea and e.get("read_to") == mid and e.get("channel_id") == dm["id"] for e in ec) and "chat" not in types(ea), (ec, types(ea)))
    st, chat = call("GET", f"/api/workspaces/{W}/chat", tok=C)
    d = next((c for c in chat["channels"] if c["id"] == dm["id"]), {})
    check("...and peer_read is the other person's marker", d.get("peer_read") == mid, d)
    sc.events(0.2)
    call("POST", f"/api/chat/{dm['id']}/read", {"last_id": mid}, B)
    check("a marker that did not move says nothing", "chat" not in types(sc.events(0.3)), None)
    data = os.urandom(5000)
    st, f = upload(f"/api/chat/{dm['id']}/files?name=" + urllib.parse.quote("../my report.pdf"), data, C, "application/pdf")
    check("upload a file", st == 200 and f["size"] == 5000 and f["mime"] == "application/pdf" and "/" not in f["name"] and f["name"].endswith("my report.pdf"), (st, f))
    st, fm = call("POST", f"/api/chat/{dm['id']}/messages", {"body": "", "card": {"kind": "file", "id": f["id"]}}, C)
    check("post it as a file card", st == 200 and fm["card"]["kind"] == "file" and fm["card"]["size"] == 5000 and fm["card"]["mime"] == "application/pdf", (st, fm))
    st, other = upload(f"/api/chat/{dm['id']}/files?name=x", b"x", C)
    st, r = call("POST", f"/api/chat/{dm['id']}/messages", {"body": "", "card": {"kind": "file", "id": other["id"]}}, B)
    check("someone else's upload can't be posted (400)", st == 400, (st, r))
    st, chat = call("GET", f"/api/workspaces/{W}/chat", tok=B)
    d = next((c for c in chat["channels"] if c["id"] == dm["id"]), {})
    check("a file shows its name in the preview", d.get("last_body") == f["name"], d)
    st, got = call("GET", f"/api/chat/files/{f['id']}", tok=B, raw=True)
    check("the other person downloads the same bytes", st == 200 and got == data, st)
    st, r = call("GET", f"/api/chat/files/{f['id']}", tok=A)
    check("a non-member gets 404", st == 404, st)
    st, r = upload(f"/api/chat/{dm['id']}/files?name=big", b"0" * (10 * 1024 * 1024 + 1), C)
    check("over 10 MB is refused (413)", st == 413 and "10 MB" in json.dumps(r), (st, r))
    st, r = upload(f"/api/chat/{dm['id']}/files?name=none", b"", C)
    check("an empty file is refused (400)", st == 400, (st, r))
    st, r = upload(f"/api/chat/{dm['id']}/files?name=x", b"x", A)
    check("a non-member can't upload (404)", st == 404, (st, r))
    call("DELETE", f"/api/chat/messages/{fm['id']}", tok=C)
    st, r = call("GET", f"/api/chat/files/{f['id']}", tok=B)
    check("deleting the message deletes the file (404)", st == 404, st)
    st, sn = call("POST", "/api/snippets", {"channel_id": dm["id"], "title": " My\x00 payload ", "lang": "JSON", "body": '{"a":1}\n{"b":2}\n'}, C)
    check("create a snippet", st == 200 and sn["title"] == "My payload" and sn["lang"] == "json" and sn["lines"] == 2 and sn["user_name"] and sn["channel_id"] == dm["id"], (st, sn))
    st, sm = call("POST", f"/api/chat/{dm['id']}/messages", {"body": "", "card": {"kind": "snippet", "id": sn["id"]}}, C)
    check("post it as a snippet card", st == 200 and sm["card"] == {"kind": "snippet", "id": sn["id"], "name": "My payload", "method": "", "mime": "json", "size": 2}, (st, sm))
    st, chat = call("GET", f"/api/workspaces/{W}/chat", tok=B)
    d = next((c for c in chat["channels"] if c["id"] == dm["id"]), {})
    check("a snippet shows its title in the preview", d.get("last_body") == "My payload", d)
    st, got = call("GET", f"/api/snippets/{sn['id']}", tok=B)
    check("the other person reads the body", st == 200 and got["body"] == '{"a":1}\n{"b":2}\n' and got["user_name"], (st, got))
    st, r = call("GET", f"/api/snippets/{sn['id']}", tok=A)
    check("a non-member gets 404 on the snippet", st == 404, (st, r))
    st, r = call("GET", "/api/snippets/nope", tok=B)
    check("an unknown snippet is 404", st == 404, (st, r))
    st, r = call("POST", "/api/snippets", {"channel_id": dm["id"], "body": "x"}, A)
    check("a non-member can't create a snippet (403/404)", st in (403, 404), (st, r))
    st, r = call("POST", "/api/snippets", {"channel_id": dm["id"], "body": " \n "}, C)
    check("an empty snippet is refused (400)", st == 400 and "empty" in json.dumps(r), (st, r))
    st, r = call("POST", "/api/snippets", {"channel_id": dm["id"], "body": "0" * (256 * 1024 + 1)}, C)
    check("over 256 KB is refused (413)", st == 413 and "256 KB" in json.dumps(r), (st, r))
    st, d2 = call("POST", "/api/snippets", {"channel_id": dm["id"], "body": "x"}, C)
    check("title and language default", st == 200 and d2["title"] == "snippet" and d2["lang"] == "text", (st, d2))
    st, r = call("POST", f"/api/chat/{dm['id']}/messages", {"body": "", "card": {"kind": "snippet", "id": d2["id"]}}, B)
    check("someone else's snippet can't be posted (400)", st == 400, (st, r))
    call("DELETE", f"/api/chat/messages/{sm['id']}", tok=C)
    st, r = call("GET", f"/api/snippets/{sn['id']}", tok=B)
    check("deleting the message deletes the snippet (404)", st == 404, st)
    st, r = call("PUT", f"/api/chat/{gen['id']}", {"archived": True}, A)
    check("#general can't be archived (403)", st == 403, st)
    st, r = call("PUT", f"/api/chat/{rel['id']}", {"archived": True}, C)
    check("a viewer can't archive (403)", st == 403, st)
    st, r = call("PUT", f"/api/chat/{rel['id']}", {"name": "changes", "archived": True}, B)
    check("whoever made it renames and archives it", st == 200 and r["name"] == "changes" and r["archived"] is True, r)
    st, r = call("POST", f"/api/chat/{rel['id']}/messages", {"body": "late"}, B)
    check("an archived channel takes no messages (400)", st == 400, st)
    st, r = call("GET", f"/api/workspaces/{P}/chat", tok=C)
    check("chat of a workspace you can't open (404)", st == 404, st)

    print("only on this device")
    secret_req = {"kind": "request", "method": "GET", "url": "{{base}}/ping?key=k123", "params": [{"key": "key", "value": "k123"}],
                  "headers": [{"key": "X-Api-Key", "value": "h456"}], "auth": {"type": "bearer", "token": "t789"},
                  "settings": {"private": {"auth": True, "headers": ["x-api-key"], "params": ["key"], "by": "Bea"}}}
    st, r = call("PUT", f"/api/items/{itb['id']}", {"data": secret_req, "force": True}, B)
    text = json.dumps(r)
    check("kept-back values are never stored, the marker is", st == 200 and not any(x in text for x in ("k123", "h456", "t789")) and r["data"]["settings"]["private"]["auth"] is True, text[:300])
    st, snap = call("GET", f"/api/workspaces/{W}/snapshot", tok=C)
    check("...teammates get the marker and empty values", not any(x in json.dumps(snap) for x in ("k123", "h456", "t789")), None)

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
    tool = lambda i, name, args: rpc(i, "tools/call", {"name": name, "arguments": args})[1]["result"]
    out = lambda res: json.loads(res["content"][0]["text"])
    save = 'pm.environment.set("TOKEN", pm.response.json().access);'
    col = out(tool(20, "create_collection", {"workspace_id": W, "name": "MCP scripts", "test_script": save}))
    check("MCP create_collection keeps its script", col.get("test_script") == save, col)
    col = out(tool(21, "update_collection", {"collection_id": col["id"], "pre_request_script": "pm.variables.set('a', 1);"}))
    check("...update_collection changes a script and keeps the other", col.get("pre_request_script") == "pm.variables.set('a', 1);" and col.get("test_script") == save, col)
    fo = out(tool(22, "create_folder", {"collection_id": col["id"], "name": "F", "test_script": "pm.test('ok', () => {});"}))
    check("MCP create_folder keeps its script", fo["data"].get("test_script") == "pm.test('ok', () => {});", fo)
    rq = out(tool(23, "create_request", {"collection_id": col["id"], "parent_id": fo["id"], "name": "Login", "method": "POST", "url": "{{AWS}}/login/",
                                         "test_script": save, "captures": [{"var": "TOKEN", "from": "body.access"}]}))
    it = out(tool(24, "get_item", {"id": rq["id"]}))["data"]
    check("MCP create_request keeps its test script and captures", it.get("test_script") == save and it.get("captures") == [{"var": "TOKEN", "from": "body.access", "enabled": True}], it)
    out(tool(25, "update_request", {"id": rq["id"], "pre_request_script": "1;", "captures": []}))
    it = out(tool(26, "get_item", {"id": rq["id"]}))["data"]
    check("...update_request changes them and leaves the rest", it.get("pre_request_script") == "1;" and it.get("captures", []) == [] and it.get("test_script") == save, it)
    res = tool(27, "delete_item", {"id": col["id"]})
    check("MCP delete_item on a collection id points to delete_collection", res.get("isError") and "delete_collection" in res["content"][0]["text"], res)
    res = tool(28, "delete_collection", {"collection_id": col["id"]})
    cols = out(tool(29, "list_collections", {"workspace_id": W}))["collections"]
    check("MCP delete_collection removes it", not res.get("isError") and all(c["id"] != col["id"] for c in cols), (res, cols))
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


    print("sign-in methods: single sign-on, directory, two-step")
    import urllib.parse
    call("PUT", f"/api/admin/users/{ada}", {"password": PW_A}, A)
    PW_F = pw()
    st, r = call("POST", "/api/admin/users", {"email": "hal@test.local", "name": "Hal Member", "password": PW_F}, A)
    fay = r["id"]
    F = call("POST", "/api/auth/login", {"email": "hal@test.local", "password": PW_F})[1]["token"]
    idp = idp_server()
    sso_cfg = {"enabled": True, "name": "TestIdP", "issuer": idp, "client_id": "apiferry", "client_secret": "s3cret", "domains": "corp.test",
               "auto_create": True, "allow_password": True, "public_url": BASE}
    st, r = call("PUT", "/api/admin/signin", {"sso": sso_cfg}, A)
    check("an admin turns single sign-on on", st == 200, (st, r))
    st, r = call("PUT", "/api/admin/signin", {"sso": sso_cfg}, F)
    check("...members can't (403)", st == 403, st)
    st, info = call("GET", "/api/info")
    check("the sign-in screen offers the button", info.get("signin", {}).get("sso") == "TestIdP" and info["signin"]["password_login"] is True, info.get("signin"))
    st, cfg = call("GET", "/api/admin/signin", tok=A)
    check("the client secret is never sent back; the redirect URI is shown", cfg["sso"]["client_secret"] == "********" and cfg["redirect_uri"] == BASE + "/api/sso/callback", cfg)
    call("PUT", "/api/admin/signin", {"sso": cfg["sso"]}, A)  # saving the masked form keeps the secret

    def sso_round(claims, code="good-code"):
        st, loc = no_redirect("/api/sso/start")
        q = dict(urllib.parse.parse_qsl(urllib.parse.urlparse(loc).query))
        IDP["challenge"] = q.get("code_challenge")
        IDP["claims"] = dict({"iss": idp, "aud": "apiferry", "exp": int(time.time()) + 300, "nonce": q.get("nonce"), "email_verified": True}, **claims)
        st2, back = no_redirect(f"/api/sso/callback?code={code}&state={q.get('state')}")
        return st, loc, q, st2, back

    st, loc, q, st2, back = sso_round({"email": "New.Person@corp.test", "name": "New Person"})
    check("start: off to the provider with PKCE (S256), state and nonce", st in (302, 303, 307) and loc.startswith(idp + "/authorize?") and q.get("code_challenge_method") == "S256" and q.get("redirect_uri") == BASE + "/api/sso/callback" and q.get("client_id") == "apiferry", loc)
    check("callback: back to the app with a one-time code in the fragment", back.startswith(BASE + "/#sso="), back)
    once = back.split("#sso=")[-1]
    st, r = call("POST", "/api/sso/exchange", {"code": once})
    check("the code becomes a session; the account is made on first sign-in", st == 200 and r["user"]["email"] == "new.person@corp.test" and r["user"]["name"] == "New Person" and not r["user"]["is_admin"], (st, r))
    SSO_T = r.get("token")
    st, me = call("GET", "/api/me", tok=SSO_T)
    check("...and works", st == 200 and me["user"]["email"] == "new.person@corp.test", st)
    st, r = call("POST", "/api/sso/exchange", {"code": once})
    check("a one-time code works once (401)", st == 401, st)
    st, back2 = no_redirect(f"/api/sso/callback?code=good-code&state={q.get('state')}")
    check("a used state is refused", "sso_error=" in back2, back2)
    _, _, _, _, back = sso_round({"email": "someone@other.test"})
    check("another email domain is refused", "sso_error=" in back and "other.test" in urllib.parse.unquote(back), back)
    _, _, _, _, back = sso_round({"email": "a@corp.test", "nonce": "forged"})
    check("a token for another sign-in (nonce) is refused", "sso_error=" in back, back)
    _, _, _, _, back = sso_round({"email": "a@corp.test", "aud": "other-app"})
    check("a token for another app is refused", "sso_error=" in back, back)
    _, _, _, _, back = sso_round({"email": "a@corp.test"}, code="stolen")
    check("a wrong code at the provider is refused", "sso_error=" in back, back)
    _, _, _, _, back = sso_round({"email": "a@corp.test", "email_verified": False})
    check("an unverified email is refused", "sso_error=" in back, back)
    st, r = call("PUT", "/api/admin/signin", {"sso": dict(sso_cfg, auto_create=False)}, A)
    _, _, _, _, back = sso_round({"email": "stranger@corp.test"})
    check("with account making off, only people already added get in", "sso_error=" in back and "no account" in urllib.parse.unquote(back), back)
    _, _, _, _, back = sso_round({"email": "new.person@corp.test"})
    check("...people already added still do", "#sso=" in back, back)
    call("PUT", "/api/admin/signin", {"sso": dict(sso_cfg, allow_password=False)}, A)
    st, r = call("POST", "/api/auth/login", {"email": "hal@test.local", "password": PW_F})
    check("single sign-on only: members can't use a password (403)", st == 403 and "TestIdP" in r.get("error", ""), (st, r))
    st, r = call("POST", "/api/auth/login", {"email": "ada@test.local", "password": PW_A})
    check("...admins still can (no lock-out)", st == 200, (st, r))
    call("PUT", "/api/admin/signin", {"sso": dict(sso_cfg, enabled=False)}, A)
    st, info = call("GET", "/api/info")
    check("turned off: no button", info["signin"]["sso"] is None and info["signin"]["password_login"] is True, info["signin"])

    ldap_url = ldap_server()
    st, r = call("PUT", "/api/admin/signin", {"ldap": {"enabled": True, "url": ldap_url, "bind_dn": "uid=,ou=people", "domain": "corp.test", "auto_create": True}}, A)
    check("directory: a bind name without {user} is refused", st == 400, (st, r))
    st, r = call("PUT", "/api/admin/signin", {"ldap": {"enabled": True, "url": ldap_url, "bind_dn": "uid={user},ou=people,dc=corp,dc=test", "domain": "corp.test", "auto_create": True}}, A)
    check("directory sign-in on", st == 200, (st, r))
    st, r = call("POST", "/api/auth/login", {"email": "dora", "password": "dir-pass-123"})
    check("a directory username and password sign in; the account is made", st == 200 and r["user"]["email"] == "dora@corp.test", (st, r))
    st, r = call("POST", "/api/auth/login", {"email": "dora@corp.test", "password": "dir-pass-123"})
    check("...the email works too", st == 200 and r["user"]["email"] == "dora@corp.test", (st, r))
    st, r = call("POST", "/api/auth/login", {"email": "dora", "password": "wrong-pass-1"})
    check("a wrong directory password is refused (401)", st == 401, (st, r))
    st, r = call("POST", "/api/auth/login", {"email": "ada@test.local", "password": PW_A})
    check("local passwords still work next to it", st == 200, (st, r))
    call("PUT", "/api/admin/signin", {"ldap": {"enabled": False}}, A)

    st, r = call("POST", "/api/auth/login", {"email": "hal@test.local", "password": PW_F})
    C2 = r["token"]
    st, r = call("POST", "/api/me/2fa/setup", tok=C2)
    secret = r.get("secret", "")
    check("two-step: setup gives a key for the authenticator app", st == 200 and len(secret) == 32 and r["uri"].startswith("otpauth://totp/Apiferry:"), r)
    step = int(time.time()) // 30
    st, r = call("POST", "/api/me/2fa/enable", {"code": "000000" if totp_code(secret, step) != "000000" else "111111"}, C2)
    check("...a wrong first code doesn't turn it on", st == 400, (st, r))
    st, r = call("POST", "/api/me/2fa/enable", {"code": totp_code(secret, step)}, C2)
    check("...the app's code turns it on", st == 200 and r["enabled"] is True, (st, r))
    st, r = call("POST", "/api/auth/login", {"email": "hal@test.local", "password": PW_F})
    check("the password alone now asks for the code", st == 401 and r.get("need_code") is True, (st, r))
    st, r = call("POST", "/api/auth/login", {"email": "hal@test.local", "password": PW_F, "code": totp_code(secret, step)})
    check("a code can't be used twice", st == 401 and r.get("need_code") is True, (st, r))
    st, r = call("POST", "/api/auth/login", {"email": "hal@test.local", "password": PW_F, "code": totp_code(secret, step + 1)})
    check("the next code signs in", st == 200, (st, r))
    st, r = call("POST", "/api/auth/login", {"email": "hal@test.local", "password": "wrong-pass-123", "code": totp_code(secret, step + 1)})
    check("a code doesn't help a wrong password", st == 401 and not r.get("need_code"), (st, r))
    st, r = call("DELETE", f"/api/admin/users/{fay}/2fa", tok=A)
    check("an admin can turn it off for someone who lost their phone", st == 200, (st, r))
    st, r = call("POST", "/api/auth/login", {"email": "hal@test.local", "password": PW_F})
    check("...then the password is enough again", st == 200, (st, r))



    print("packages (pm.require)")
    st, r = call("PUT", f"/api/workspaces/{mine}/packages/utils", {"code": "module.exports = { twice: x => x * 2 }"}, A)
    check("an editor saves a package", st == 200, (st, r))
    st, r = call("PUT", f"/api/workspaces/{mine}/packages/bad%20name", {"code": "x"}, A)
    check("...with a plain name only (400)", st == 400, (st, r))
    st, r = call("GET", f"/api/workspaces/{mine}/packages", tok=A)
    check("packages are listed with their code", st == 200 and r[0]["name"] == "utils" and "twice" in r[0]["code"], r)
    st, r = call("GET", f"/api/workspaces/{mine}/packages", tok=F)
    check("...only to the workspace's people (404)", st == 404, st)
    st, r = call("DELETE", f"/api/workspaces/{mine}/packages/utils", tok=A)
    st, r2 = call("GET", f"/api/workspaces/{mine}/packages", tok=A)
    check("a package can be deleted", st == 200 and r2 == [], r2)

    print("gRPC")
    node = shutil.which("node")
    if not node:
        print("  (skipped: needs node for the test service)")
    else:
        gp = subprocess.Popen([node, "-e", GRPC_FAKE], stdout=subprocess.PIPE, text=True)
        try:
            gurl = f"127.0.0.1:{gp.stdout.readline().strip()}"
            base_call = {"url": gurl, "protos": [SHOP_PROTO]}
            st, r = call("POST", "/api/grpc/methods", base_call, A)
            names = [m["name"] for m in r.get("methods", [])]
            check("the .proto lists the methods, with their kind and an example", names == ["shop.v1.Shop/Get", "shop.v1.Shop/Watch", "shop.v1.Shop/Upload"] and r["methods"][1]["server_streaming"] and r["methods"][0]["example"] == {"id": "text"}, r)
            st, r = call("POST", "/api/grpc/methods", {"url": gurl, "protos": ["message A { Nope n = 1; }"]}, A)
            check("a broken .proto is explained", "Nope" in r.get("error", ""), r)
            st, r = call("POST", "/api/grpc/call", dict(base_call, method="shop.v1.Shop/Get", message={"id": "a1"}, metadata=[["x-token", "t0k"]]), A)
            check("unary call: JSON in, JSON out", r.get("status") == 0 and r.get("messages") == [{"id": "a1", "price_cents": "42"}], r)
            check("...metadata sent; headers and trailers shown", ["x-echo", "t0k"] in r.get("headers", []) and ["x-trailer", "yes"] in r.get("trailers", []), r)
            st, r = call("POST", "/api/grpc/call", dict(base_call, method="shop.v1.Shop/Get", message={"id": "missing"}), A)
            check("an error status and its message", r.get("status") == 5 and r.get("status_name") == "NOT_FOUND" and r.get("message") == "no such item", r)
            st, r = call("POST", "/api/grpc/call", dict(base_call, method="shop.v1.Shop/Watch", message={"id": "x"}), A)
            check("server streaming: every message", [m["id"] for m in r.get("messages", [])] == ["a", "b", "c"] and r.get("streaming"), r)
            st, r = call("POST", "/api/grpc/call", dict(base_call, method="shop.v1.Shop/Upload", message=[{"id": "p"}, {"id": "q"}]), A)
            check("client streaming: a JSON array is sent as messages", r.get("messages") == [{"id": "got p,q"}], r)
            st, r = call("POST", "/api/grpc/call", dict(base_call, method="shop.v1.Shop/Get", message={"idd": 1}), A)
            check("a field the message doesn't have is named", "idd" in r.get("error", ""), r)
            st, r = call("POST", "/api/grpc/call", {"url": gurl, "method": "shop.v1.Shop/Get", "message": {}}, A)
            check("no .proto and no reflection: told to add the .proto", "reflection" in r.get("error", ""), r)
            st, r = call("POST", "/api/grpc/call", dict(base_call, url="127.0.0.1:1", method="shop.v1.Shop/Get"), A)
            check("a server that isn't there is reported", "connect" in r.get("error", ""), r)
            st, r = call("POST", "/api/grpc/call", dict(base_call, method="shop.v1.Shop/Get"))
            check("signed-out calls are refused (401)", st == 401, st)
        finally:
            gp.terminate()

    print("MQTT")
    broker = mqtt_broker()
    def mqtt(sends, want, **hello):
        sock = socket.create_connection(("127.0.0.1", PORT), timeout=10)
        ws_handshake(sock, f"127.0.0.1:{PORT}", "/api/ws-relay")
        sock.sendall(ws_frame(json.dumps(dict({"token": A, "url": broker, "headers": [], "protocols": []}, **hello))))
        out = [json.loads(ws_read(sock)[1])]
        if out[0]["t"] == "open":
            for m in sends:
                sock.sendall(ws_frame(json.dumps(m)))
                time.sleep(0.1)
            while len(out) < want:
                op, data = ws_read(sock)
                if op == 1: out.append(json.loads(data))
        sock.close()
        return out
    r = mqtt([], 1, username="u", password="wrong")
    check("a wrong broker password is explained", r[0]["t"] == "error" and "username or password" in r[0]["msg"], r)
    r = mqtt([{"t": "sub", "topic": "greet", "qos": 1}, {"t": "sub", "topic": "room/1"}, {"t": "msg", "topic": "room/1", "text": "hi there", "qos": 1}, {"t": "msg", "topic": "room/+", "text": "x"}], 6, username="u", password="p", client_id="e2e")
    kinds = [(m["t"], m.get("topic", m.get("msg", ""))) for m in r]
    check("connect with a username and password", r[0]["t"] == "open" and ["client id", "e2e"] in r[0]["headers"], r[0])
    check("subscribing is confirmed", ("info", "Subscribed to greet (QoS 1)") in kinds and ("info", "Subscribed to room/1 (QoS 0)") in kinds, kinds)
    check("messages on subscribed topics arrive", any(m["t"] == "msg" and m["topic"] == "greet" and m["text"] == "hello, retained" for m in r), r)
    check("what is published comes back to a subscriber", any(m["t"] == "msg" and m["topic"] == "room/1" and m["text"] == "hi there" for m in r), r)
    check("publishing to a wildcard is refused", any(m["t"] == "info" and "wildcards" in m["msg"] for m in r), r)


    print("monitors and the command-line runner")
    mon = {"info": {"name": "Monitored", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
           "variable": [{"key": "echo", "value": echo}],
           "item": [{"name": "Ping", "request": {"method": "POST", "url": "{{echo}}?who={{who}}", "body": {"mode": "raw", "raw": "{\"n\": 1}"}},
                     "event": [{"listen": "test", "script": {"exec": [
                         "pm.test('status is 200', () => pm.response.to.have.status(200));",
                         "pm.test('who came through', () => pm.expect(pm.response.json().path).to.include('who=' + pm.environment.get('who')));",
                         "pm.test('package works', () => pm.expect(pm.require('math').add(2, 3)).to.equal(5));"]}}]},
                    {"name": "Fails", "request": {"method": "GET", "url": "{{echo}}"},
                     "event": [{"listen": "test", "script": {"exec": ["pm.test('wrong on purpose', () => pm.expect(1).to.equal(2));"]}}]}]}
    call("POST", f"/api/workspaces/{mine}/import", {"text": json.dumps(mon)}, A)
    call("PUT", f"/api/workspaces/{mine}/packages/math", {"code": "module.exports = { add: (a, b) => a + b }"}, A)
    st, snap = call("GET", f"/api/workspaces/{mine}/snapshot", tok=A)
    mcol = next(c for c in snap["collections"] if c["name"] == "Monitored")["id"]
    st, env = call("POST", f"/api/workspaces/{mine}/environments", {"name": "Mon env", "variables": [{"key": "who", "value": "monitor", "enabled": True}]}, A)
    st, r = call("PUT", f"/api/collections/{mcol}/monitor", {"every_min": 7, "environment_id": env.get("id", ""), "enabled": True}, A)
    check("a monitor runs on the offered intervals only (400)", st == 400, (st, r))
    st, r = call("PUT", f"/api/collections/{mcol}/monitor", {"every_min": 60, "environment_id": env.get("id", ""), "enabled": True}, A)
    check("an editor sets up a monitor", st == 200 and r["every_min"] == 60 and r["enabled"] and r["last_run"] == 0, (st, r))
    st, r = call("POST", f"/api/collections/{mcol}/monitor/run", {}, A)
    rep = r.get("report") or {}
    check("Run now runs it on the server and keeps the result", st == 200 and r["last_run"] > 0 and rep.get("requests") == 2, (st, str(r)[:300]))
    if node:
        check("...scripts ran (Node), with the environment and packages", rep.get("tests_passed") == 3 and rep.get("tests_failed") == 1 and not r["last_ok"], rep)
    st, r = call("GET", f"/api/collections/{mcol}/monitor", tok=F)
    check("...only the workspace's people see it (404)", st == 404, st)
    st, r = call("DELETE", f"/api/collections/{mcol}/monitor", tok=A)
    st, r = call("GET", f"/api/collections/{mcol}/monitor", tok=A)
    check("a monitor can be deleted", r is None, r)

    cli_dir = tempfile.mkdtemp(prefix="apiferry-cli-")
    try:
        cf, ef, pdir = os.path.join(cli_dir, "c.json"), os.path.join(cli_dir, "e.json"), os.path.join(cli_dir, "pkgs")
        os.mkdir(pdir)
        open(os.path.join(pdir, "math.js"), "w").write("module.exports = { add: (a, b) => a + b }")
        open(cf, "w").write(json.dumps(mon))
        open(ef, "w").write(json.dumps({"name": "E", "values": [{"key": "who", "value": "cli", "enabled": True}], "_postman_variable_scope": "environment"}))
        rj = os.path.join(cli_dir, "out.json")
        p = subprocess.run([BIN, "run", cf, "-e", ef, "--packages", pdir, "--reporter-json", rj], capture_output=True, text=True, timeout=60)
        check("`apiferry-server run` runs a Postman collection", "Ping" in p.stdout and "2 requests" in p.stdout, p.stdout[-500:] + p.stderr[-300:])
        check("...a failing test gives exit code 1", p.returncode == 1, p.returncode)
        out = json.load(open(rj)) if os.path.exists(rj) else {}
        if node:
            check("...tests ran in Node with the environment and packages", out.get("tests_passed") == 3 and out.get("tests_failed") == 1 and "✓ who came through" in p.stdout, (out.get("tests_passed"), out.get("tests_failed"), p.stdout[-600:]))
        p = subprocess.run([BIN, "run", cf, "-e", ef, "--packages", pdir, "--folder", "nope"], capture_output=True, text=True, timeout=60)
        check("...a folder that isn't there is an error (exit 2)", p.returncode == 2 and "nope" in p.stderr, (p.returncode, p.stderr))
        ok_col = dict(mon, item=[mon["item"][0]])
        open(cf, "w").write(json.dumps(ok_col))
        p = subprocess.run([BIN, "run", cf, "--env-var", "who=x", "--packages", pdir, "-n", "2", "-s"], capture_output=True, text=True, timeout=60)
        check("...all passing: exit code 0, iterations, --env-var", p.returncode == 0 and "2 iterations" in p.stdout, (p.returncode, p.stdout[-300:]))
    finally:
        shutil.rmtree(cli_dir, ignore_errors=True)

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
