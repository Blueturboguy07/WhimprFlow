"""A stand-in for publikhq.com on 127.0.0.1: sign-in, wallet and /api/report. The real server is never called."""
import json, re, threading, uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

class Server:
    def __init__(self):
        self.claimed, self.mode, self.reports, self.log = False, "ok", [], []
        me = self
        class H(BaseHTTPRequestHandler):
            def answer(self, code, body):
                data = json.dumps(body).encode()
                self.send_response(code); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(data))); self.end_headers(); self.wfile.write(data)
            def go(self):
                body = self.rfile.read(int(self.headers.get("Content-Length") or 0)) if self.headers.get("Transfer-Encoding") != "chunked" else self.chunks()
                path = self.path.split("?")[0]; me.log.append(f"{self.command} {path}")
                if path == "/api/v1/wallet":
                    return self.answer(200, {"claim_state": "claimed" if me.claimed else "anonymous", "balance_micros": 0, "plan": {"kind": "plan" if me.claimed else "none", "label": "CI plan"}, "account": {"handle": "ci"}, "claim_url": me.origin + "/claim"})
                if path == "/api/v1/installs":
                    return self.answer(201, {"key": "pk_ci_proof", "base_url": me.origin + "/api/v1", "install_id": str(uuid.uuid4()), "claim_url": me.origin + "/claim"})
                if path == "/api/report" and self.command == "POST":
                    if me.mode == "sentence": return self.answer(429, {"ok": False, "error": "Too many reports from this address. Try again in an hour."})
                    if me.mode == "broken": self.send_response(502); self.send_header("Content-Length", "11"); self.end_headers(); self.wfile.write(b"Bad Gateway"); return
                    me.reports.append(parse(self.headers, body)); return self.answer(200, {"ok": True, "statusPath": "/reports/test"})
                self.answer(404, {"error": {"message": "no such route"}})
            def chunks(self):
                out = b""
                while True:
                    n = int(self.rfile.readline().strip() or b"0", 16)
                    out += self.rfile.read(n); self.rfile.readline()
                    if n == 0: return out
            do_GET = do_POST = do_HEAD = do_PUT = go
            def log_message(self, *a): pass
        self.http = ThreadingHTTPServer(("127.0.0.1", 0), H)
        self.origin = f"http://127.0.0.1:{self.http.server_port}"
        threading.Thread(target=self.http.serve_forever, daemon=True).start()

def parse(headers, body):
    mark = re.search(r"boundary=\"?([^\";]+)", headers["Content-Type"]).group(1).encode()
    got = {"authorization": headers.get("Authorization"), "cookie": headers.get("Cookie"), "bytes": len(body), "fields": {}, "files": [], "raw": body}
    for part in body.split(b"--" + mark)[1:-1]:
        head, data = part[2:-2].split(b"\r\n\r\n", 1)
        name = re.search(rb'name="([^"]+)"', head).group(1).decode()
        if b"filename=" in head: got["files"].append({"field": name, "name": re.search(rb'filename="([^"]+)"', head).group(1).decode(), "type": re.search(rb"(?i)content-type: (\S+)", head).group(1).decode(), "data": data})
        else: got["fields"][name] = data.decode()
    return got

class Checks:
    def __init__(self): self.bad = 0
    def __call__(self, name, ok, more=""):
        print(("PASS  " if ok else "FAIL  ") + name + (f"  [{more}]" if more != "" else ""), flush=True); self.bad += not ok; return ok

MARK = "ZEBRAQUARTZ the secret words that I dictated"
STATS = {"sessions": [{"ts_unix": 1766800000, "words": 7, "duration_ms": 2000, "chars": 40, "text": MARK, "app": "Notes"}]}

# What lies under the button: 49 points on it. Only the containers around it may be there.
UNDER = """(() => { const host = document.querySelector('publik-report[floating], div > publik-report') ?? document.querySelector('a.bug');
  const b = (host.shadowRoot?.querySelector('.bug') ?? host).getBoundingClientRect(), bad = new Set();
  for (let i = 0; i < 49; i++) { const x = b.x + b.width * ((i % 7) + .5) / 7, y = b.y + b.height * ((i / 7 | 0) + .5) / 7;
    for (const e of document.elementsFromPoint(x, y)) if (!host.contains(e) && !e.contains(host) && (e.matches('button,a,input,select,textarea,img,svg,svg *') || [...e.childNodes].some(n => n.nodeType === 3 && n.data.trim()))) bad.add(e.localName + ':' + e.textContent.slice(0, 30)) }
  return JSON.stringify({ x: b.x, y: b.y, w: b.width, h: b.height, right: innerWidth - b.right, inner: [innerWidth, innerHeight], scrolls: document.documentElement.scrollHeight > innerHeight, covers: [...bad] }) })()"""

def check_report(check, server, name, text, key, pictures, version, os_name, never=(MARK, "ZEBRAQUARTZ")):
    r = server.reports[-1]; f = r["fields"]
    print("   fields:", json.dumps(f, ensure_ascii=False), "files:", [(x["field"], x["name"], x["type"], len(x["data"])) for x in r["files"]], "bytes:", r["bytes"])
    check(name + ": slug, surface, version, platform", (f.get("appSlug"), f.get("surface"), f.get("appVersion"), f.get("platform")) == ("whimprflow", "in_app", version, os_name))
    check(name + ": the text, an empty line, the details", f["description"].replace("\r\n", "\n").startswith(text + "\n\nWhimprFlow " + version + " on "))
    check(name + ": the install key goes with it, no cookie", r["authorization"] == (f"Bearer {key}" if key else None) and r["cookie"] is None)
    check(name + f": {pictures} picture(s), JPEG", len(r["files"]) == pictures and all(x["field"] == "screenshots" and x["type"] == "image/jpeg" and x["data"][:3] == b"\xff\xd8\xff" for x in r["files"]))
    check(name + ": no dictated text", not any(n.encode() in r["raw"] for n in never))
