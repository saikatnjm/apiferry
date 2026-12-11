#!/usr/bin/env python3
"""A small demo API to try Apiferry against: a shop with sign-in, products and a few test helpers.
Python standard library only; everything lives in memory and resets when it stops.

  python3 scripts/demo-api.py            # http://127.0.0.1:4010
  python3 scripts/demo-api.py 5000       # another port

Pair it with examples/demo-collection.json and examples/demo-environment.json (see docs/try-locally.md).

  POST   /login                 {"username": "demo", "password": "demo123"} -> {"token": ...}
  GET    /me                    who the token belongs to (Bearer token)
  GET    /products?limit=&q=    list, search
  GET    /products/{id}
  POST   /products              create (Bearer token)   {"name": ..., "price": ...}
  PUT    /products/{id}         change (Bearer token)
  DELETE /products/{id}         remove (Bearer token)
  GET    /echo                  your request back: method, path, query, headers, body (any method)
  GET    /status/{code}         answers with that status
  GET    /slow?ms=1500          answers after a delay (try Cancel, timeouts)
  GET    /health
"""
import json, secrets, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

USERS = {"demo": "demo123"}
TOKENS = {}
LOCK = threading.Lock()
PRODUCTS = {
    1: {"id": 1, "name": "Mechanical keyboard", "price": 89.0, "stock": 12},
    2: {"id": 2, "name": "USB-C cable", "price": 9.5, "stock": 140},
    3: {"id": 3, "name": "27-inch monitor", "price": 229.0, "stock": 4},
    4: {"id": 4, "name": "Laptop stand", "price": 34.9, "stock": 0},
}
NEXT = [5]


class Api(BaseHTTPRequestHandler):
    server_version = "demo-api/1"

    def log_message(self, fmt, *args):
        sys.stderr.write(f"  {self.command:6} {self.path}  -> {args[1] if len(args) > 1 else ''}\n")

    # ---------------------------------------------------------------- helpers
    def send(self, status, body=None, headers=None):
        data = b"" if body is None else json.dumps(body, indent=2).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Access-Control-Allow-Origin", "*")
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(data)

    def body(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n) if n else b""
        try:
            return raw.decode(), (json.loads(raw) if raw else {})
        except ValueError:
            return raw.decode(errors="replace"), None

    def user(self):
        auth = self.headers.get("Authorization", "")
        if not auth.startswith("Bearer "):
            return None
        return TOKENS.get(auth[7:].strip())

    def need_user(self):
        u = self.user()
        if not u:
            self.send(401, {"error": "Sign in first: POST /login, then send the token as 'Authorization: Bearer <token>'"})
        return u

    # ---------------------------------------------------------------- routes
    def route(self):
        url = urlparse(self.path)
        parts = [p for p in url.path.split("/") if p]
        q = {k: v[-1] for k, v in parse_qs(url.query).items()}
        m = self.command

        if parts[:1] == ["echo"]:
            raw, js = self.body()
            return self.send(200, {"method": m, "path": url.path, "query": q, "headers": dict(self.headers), "body": js if js is not None else raw})
        if m == "OPTIONS":
            return self.send(204, None, {"Access-Control-Allow-Methods": "GET, POST, PUT, PATCH, DELETE", "Access-Control-Allow-Headers": "*"})
        if parts == ["health"]:
            return self.send(200, {"ok": True, "time": int(time.time())})
        if parts[:1] == ["status"] and len(parts) == 2 and parts[1].isdigit():
            code = int(parts[1])
            return self.send(code, None if code in (204, 304) else {"status": code})
        if parts == ["slow"]:
            ms = min(int(q.get("ms", "1500") or 0), 30000)
            time.sleep(ms / 1000)
            return self.send(200, {"waited_ms": ms})

        if parts == ["login"] and m == "POST":
            _, js = self.body()
            js = js or {}
            if USERS.get(js.get("username")) != js.get("password"):
                return self.send(401, {"error": "Wrong username or password (try demo / demo123)"})
            token = secrets.token_hex(16)
            TOKENS[token] = js["username"]
            return self.send(200, {"token": token, "expires_in": 3600, "user": js["username"]})
        if parts == ["me"]:
            u = self.need_user()
            return u and self.send(200, {"username": u, "role": "admin"})

        if parts[:1] == ["products"]:
            with LOCK:
                if len(parts) == 1 and m == "GET":
                    items = list(PRODUCTS.values())
                    if q.get("q"):
                        items = [p for p in items if q["q"].lower() in p["name"].lower()]
                    limit = int(q.get("limit", "0") or 0)
                    return self.send(200, {"total": len(items), "items": items[:limit] if limit > 0 else items})
                if len(parts) == 1 and m == "POST":
                    if not self.need_user():
                        return
                    _, js = self.body()
                    if not isinstance(js, dict) or not js.get("name") or not isinstance(js.get("price"), (int, float)):
                        return self.send(422, {"error": "Send JSON with a name and a numeric price"})
                    p = {"id": NEXT[0], "name": js["name"], "price": float(js["price"]), "stock": int(js.get("stock", 0))}
                    PRODUCTS[p["id"]] = p
                    NEXT[0] += 1
                    return self.send(201, p, {"Location": f"/products/{p['id']}"})
                if len(parts) == 2 and parts[1].isdigit():
                    pid = int(parts[1])
                    p = PRODUCTS.get(pid)
                    if not p:
                        return self.send(404, {"error": f"No product {pid}"})
                    if m == "GET":
                        return self.send(200, p)
                    if not self.need_user():
                        return
                    if m in ("PUT", "PATCH"):
                        _, js = self.body()
                        if not isinstance(js, dict):
                            return self.send(422, {"error": "Send a JSON object"})
                        p.update({k: v for k, v in js.items() if k in ("name", "price", "stock")})
                        return self.send(200, p)
                    if m == "DELETE":
                        del PRODUCTS[pid]
                        return self.send(204)
        self.send(404, {"error": f"No route for {m} {url.path}"})

    do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = do_OPTIONS = route


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 4010
    print(f"Demo API on http://127.0.0.1:{port}  (sign in with demo / demo123; Ctrl+C to stop)", flush=True)
    ThreadingHTTPServer(("127.0.0.1", port), Api).serve_forever()
