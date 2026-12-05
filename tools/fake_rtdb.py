"""Tiny stand-in for Firebase Realtime Database REST (for tests only).
Mimics: arrays stored as index-keyed objects and returned as arrays when dense, null deletes,
PUT/PATCH(with multi-path keys)/DELETE, ETag + if-match, shallow, orderBy/equalTo, .sv timestamp."""
import json, sys, time, urllib.parse
import queue, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

DB = {}
WATCHERS = []  # SSE streams: {"path", "last", "q"}

def broadcast():
    for w in WATCHERS:
        v = walk(w["path"])
        if v != w["last"]:
            w["last"] = json.loads(json.dumps(v)) if v is not None else None
            w["q"].put(out(v))

def norm(v):
    if isinstance(v, list): v = {str(i): x for i, x in enumerate(v)}
    if isinstance(v, dict):
        out = {k: norm(x) for k, x in v.items()}
        out = {k: x for k, x in out.items() if x is not None}
        return out or None
    if isinstance(v, dict) is False and v == {".sv": "timestamp"}: return v
    return v

def resolve(v):
    if isinstance(v, dict):
        if v == {".sv": "timestamp"}: return int(time.time() * 1000)
        return {k: resolve(x) for k, x in v.items()}
    return v

def out(v):
    if isinstance(v, dict):
        v = {k: out(x) for k, x in v.items()}
        if v and all(k.isdigit() for k in v):
            n = max(int(k) for k in v) + 1
            if len(v) * 2 >= n: return [v.get(str(i)) for i in range(n)]
        return v
    return v

def walk(path, create=False):
    node = DB; parts = [p for p in path.split("/") if p]
    for p in parts:
        if not isinstance(node, dict): return None
        if p not in node:
            if not create: return None
            node[p] = {}
        node = node[p]
    return node

def setp(path, val):
    parts = [p for p in path.split("/") if p]
    if not parts: DB.clear(); DB.update(val or {}); return
    parent = walk("/".join(parts[:-1]), True)
    if not isinstance(parent, dict):
        raise ValueError
    if val is None: parent.pop(parts[-1], None)
    else: parent[parts[-1]] = val
    # prune empty parents
    for i in range(len(parts) - 1, 0, -1):
        n = walk("/".join(parts[:i]))
        if n == {}: setp("/".join(parts[:i - 1]) + "/" + parts[i - 1] if False else "/".join(parts[:i]), None) if False else None

def etag(v): return "null_etag" if v is None else str(hash(json.dumps(v, sort_keys=True)))

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def handle_one_request(self):
        try: super().handle_one_request()
        except ValueError:
            self.send_response(404); self.send_header("Content-Length", "0"); self.end_headers()
    def _path(self):
        u = urllib.parse.urlparse(self.path); q = urllib.parse.parse_qs(u.query)
        if not u.path.endswith(".json"): raise ValueError("not a .json endpoint (like real Firebase)")
        return u.path[:-5].strip("/"), q
    def _send(self, code, body, headers=None):
        b = json.dumps(body).encode()
        self.send_response(code); self.send_header("Content-Type", "application/json")
        for k, v in (headers or {}).items(): self.send_header(k, v)
        self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        p, q = self._path(); v = walk(p)
        if "text/event-stream" in (self.headers.get("Accept") or ""):
            w = {"path": p, "last": json.loads(json.dumps(v)) if v is not None else None, "q": queue.Queue()}
            WATCHERS.append(w)
            self.send_response(200); self.send_header("Content-Type", "text/event-stream"); self.end_headers()
            try:
                self.wfile.write(("event: put\ndata: " + json.dumps({"path": "/", "data": out(v)}) + "\n\n").encode()); self.wfile.flush()
                while True:
                    try: val = w["q"].get(timeout=5)
                    except queue.Empty:
                        self.wfile.write(b"event: keep-alive\ndata: null\n\n"); self.wfile.flush(); continue
                    self.wfile.write(("event: put\ndata: " + json.dumps({"path": "/", "data": val}) + "\n\n").encode()); self.wfile.flush()
            except Exception:
                pass
            finally:
                WATCHERS.remove(w)
            return
        if "shallow" in q and isinstance(v, dict): return self._send(200, {k: True for k in v})
        if "orderBy" in q and json.loads(q["orderBy"][0]) == "$key":
            if not isinstance(v, dict): return self._send(200, None)
            keys = sorted(v)
            if "startAt" in q and json.loads(q["startAt"][0]) == "":
                return self._send(400, {"error": "startAt must be a non-empty string for $key"})  # like real Firebase
            if "startAt" in q: keys = [k for k in keys if k >= json.loads(q["startAt"][0])]
            if "limitToLast" in q: keys = keys[-int(q["limitToLast"][0]):]
            return self._send(200, out({k: v[k] for k in keys}))
        if "orderBy" in q and "--indexed" not in sys.argv:  # like real Firebase without .indexOn
            return self._send(400, {"error": "Index not defined, add \".indexOn\": \"status\", for path \"/rooms\", to the rules"})
        if "orderBy" in q and isinstance(v, dict):
            key = json.loads(q["orderBy"][0]); eq = json.loads(q["equalTo"][0])
            v = {k: x for k, x in v.items() if isinstance(x, dict) and x.get(key) == eq}
        h = {"ETag": etag(v)} if self.headers.get("X-Firebase-ETag") == "true" else {}
        self._send(200, out(v) if v is not None else None, h)
    def _body(self): return json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"null")
    def do_POST(self):
        p, _ = self._path(); body = self._body()
        key = "-N%014d" % int(time.time() * 1e6 % 1e14)
        setp((p + "/" + key).strip("/"), norm(resolve(body))); broadcast(); self._send(200, {"name": key})
    def do_PUT(self):
        p, _ = self._path(); body = self._body()
        im = self.headers.get("if-match")
        if im is not None and im != etag(walk(p)): return self._send(412, {"error": "precondition"})
        setp(p, norm(resolve(body))); broadcast(); self._send(200, body)
    def do_PATCH(self):
        p, _ = self._path(); body = self._body()
        for k, v in body.items(): setp((p + "/" + k).strip("/"), norm(resolve(v)))
        broadcast(); self._send(200, body)
    def do_DELETE(self):
        p, _ = self._path(); setp(p, None); broadcast(); self._send(200, None)

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
