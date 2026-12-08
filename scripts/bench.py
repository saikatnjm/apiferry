#!/usr/bin/env python3
"""Quick benchmark of a release apiferry-server (Linux).

  python3 scripts/bench.py [path/to/apiferry-server]

Measures: startup time, idle memory, importing a 5,000-request collection, loading the
workspace snapshot, the save -> other client latency over WebSocket, and memory under that load.
Uses only the Python standard library (WebSocket client is minimal and local-only).
"""
import base64, json, os, re, shutil, socket, subprocess, sys, tempfile, time, urllib.request

BIN = sys.argv[1] if len(sys.argv) > 1 else "target/release/apiferry-server"
PORT = 18555
BASE = f"http://127.0.0.1:{PORT}/api"


def req(method, path, body=None, token=None):
    data = json.dumps(body).encode() if body is not None else None
    r = urllib.request.Request(BASE + path, data=data, method=method)
    r.add_header("Content-Type", "application/json")
    if token:
        r.add_header("Authorization", "Bearer " + token)
    with urllib.request.urlopen(r) as resp:
        return json.loads(resp.read() or b"null")


def rss_mb(pid):
    with open(f"/proc/{pid}/status") as f:
        for line in f:
            if line.startswith("VmRSS"):
                return int(line.split()[1]) / 1024
    return 0


class WS:
    """Minimal WebSocket client (text frames only)."""

    def __init__(self, token):
        self.s = socket.create_connection(("127.0.0.1", PORT))
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall(
            f"GET /api/ws HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode()
        )
        buf = b""
        while b"\r\n\r\n" not in buf:
            buf += self.s.recv(4096)
        self.buf = buf.split(b"\r\n\r\n", 1)[1]
        self.send(token)
        assert json.loads(self.recv())["type"] == "ready"

    def send(self, text):
        p = text.encode()
        mask = os.urandom(4)
        hdr = bytes([0x81])
        if len(p) < 126:
            hdr += bytes([0x80 | len(p)])
        else:
            hdr += bytes([0x80 | 126]) + len(p).to_bytes(2, "big")
        self.s.sendall(hdr + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(p)))

    def _read(self, n):
        while len(self.buf) < n:
            chunk = self.s.recv(65536)
            if not chunk:
                raise EOFError
            self.buf += chunk
        out, self.buf = self.buf[:n], self.buf[n:]
        return out

    def recv(self):
        while True:
            h = self._read(2)
            op, ln = h[0] & 0x0F, h[1] & 0x7F
            if ln == 126:
                ln = int.from_bytes(self._read(2), "big")
            elif ln == 127:
                ln = int.from_bytes(self._read(8), "big")
            data = self._read(ln)
            if op == 1:
                return data.decode()


def main():
    data = tempfile.mkdtemp(prefix="af-bench-")
    log = open(os.path.join(data, "server.log"), "w+")
    t0 = time.perf_counter()
    proc = subprocess.Popen([BIN, "--port", str(PORT), "--host", "127.0.0.1", "--data", data], stdout=log, stderr=subprocess.STDOUT)
    while True:
        try:
            req("GET", "/info")
            break
        except Exception:
            time.sleep(0.005)
    startup = (time.perf_counter() - t0) * 1000
    try:
        idle = rss_mb(proc.pid)
        # the first account needs the setup code the server prints
        code = None
        for _ in range(200):
            log.seek(0)
            m = re.search(r"Setup code:\s*(\S+)", log.read())
            if m:
                code = m.group(1)
                break
            time.sleep(0.01)
        a = req("POST", "/auth/register", {"name": "A", "email": "a@bench.test", "password": "benchpass1", "setup_code": code})["token"]
        wid = req("GET", "/me", token=a)["workspaces"][0]["id"]

        # 5,000 requests in 50 folders
        folders = [{"name": f"Folder {f}", "item": [
            {"name": f"Request {f}-{i}", "request": {"method": "POST", "url": "{{base}}/items/" + str(i),
             "header": [{"key": "X-Trace", "value": "abc"}],
             "body": {"mode": "raw", "raw": json.dumps({"id": i, "name": "x" * 40}), "options": {"raw": {"language": "json"}}}}}
            for i in range(100)]} for f in range(50)]
        col = {"info": {"name": "Big", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"}, "item": folders}
        t = time.perf_counter()
        req("POST", f"/workspaces/{wid}/import", {"text": json.dumps(col)}, a)
        imp = (time.perf_counter() - t) * 1000

        t = time.perf_counter()
        snap = req("GET", f"/workspaces/{wid}/snapshot", token=a)
        snap_ms = (time.perf_counter() - t) * 1000
        n_items = len(snap["items"])

        # save -> another connected client sees it
        ws = WS(a)
        item = next(i for i in snap["items"] if i["data"]["kind"] == "request")
        lat = []
        rev = item["rev"]
        for k in range(50):
            item["data"]["url"] = f"{{{{base}}}}/v{k}"
            t = time.perf_counter()
            out = req("PUT", f"/items/{item['id']}", {"data": item["data"], "base_rev": rev}, a)
            while True:
                ev = json.loads(ws.recv())
                if ev.get("type") == "item_upserted" and ev["item"]["rev"] == out["rev"]:
                    break
            lat.append((time.perf_counter() - t) * 1000)
            rev = out["rev"]
        lat.sort()
        loaded = rss_mb(proc.pid)

        print(f"binary size        {os.path.getsize(BIN) / 1e6:.1f} MB (web app included)")
        print(f"startup            {startup:.0f} ms")
        print(f"memory idle        {idle:.1f} MB")
        print(f"import 5,000 reqs  {imp:.0f} ms")
        print(f"snapshot {n_items} items  {snap_ms:.0f} ms")
        print(f"save -> teammate   p50 {lat[len(lat)//2]:.1f} ms, p95 {lat[int(len(lat)*0.95)]:.1f} ms")
        print(f"memory after load  {loaded:.1f} MB")
    finally:
        proc.terminate()
        proc.wait()
        log.close()
        shutil.rmtree(data, ignore_errors=True)


if __name__ == "__main__":
    main()
