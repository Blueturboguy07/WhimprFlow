import json, os, socket, subprocess, sys, time
from pathlib import Path
import Quartz
from server import Server, Checks, MARK, STATS, UNDER, check_report

OUT = Path("proof"); OUT.mkdir(exist_ok=True)
VERSION, APP = sys.argv[1], sys.argv[2]
check, server = Checks(), Server(); PORT = 9377
env = {**os.environ, "PUBLIK_ORIGIN": server.origin, "PUBLIK_APP_TOKEN": "pat_whimprflow_" + "a" * 32, "PUBLIK_NO_AUTO_UPDATE": "1", "PUBLIK_NO_MOVE_PROMPT": "1", "DO_NOT_TRACK": "1", "CI_DRIVER_PORT": str(PORT)}
stats = Path.home() / "Library/Application Support/WhimprFlow"; stats.mkdir(parents=True, exist_ok=True); (stats / "stats.json").write_text(json.dumps(STATS))
def ask(**q):
    with socket.create_connection(("127.0.0.1", PORT), 5) as s: s.settimeout(15); s.sendall((json.dumps(q) + "\n").encode()); return json.loads(s.makefile().readline())
def js(label, code):
    r = ask(label=label, js=code); return json.loads(r) if isinstance(r, str) and r[:1] in "[{" else r
def windows(): return ask()
def wait(what, seconds=20):
    end = time.time() + seconds
    while time.time() < end:
        try:
            got = what()
            if got: return got
        except Exception: pass
        time.sleep(.2)
def osa(*lines, wait_for=True):
    a = ["osascript"] + [x for l in lines for x in ("-e", l)]
    if not wait_for: return subprocess.Popen(a, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    r = subprocess.run(a, capture_output=True, text=True, timeout=40); return r.stdout.strip() if r.returncode == 0 else "ERROR " + r.stderr.strip()
def ax(*lines): return osa('tell application "System Events"', f"tell (first process whose unix id is {proc.pid})", *lines, "end tell", "end tell")
def frames():  # the app's windows on the screen: (id, title, x, y, w, h, layer)
    out = []
    for w in Quartz.CGWindowListCopyWindowInfo(Quartz.kCGWindowListOptionOnScreenOnly, 0):
        if w["kCGWindowOwnerPID"] == proc.pid: b = w["kCGWindowBounds"]; out.append((w["kCGWindowNumber"], w.get("kCGWindowName", ""), b["X"], b["Y"], b["Width"], b["Height"], w["kCGWindowLayer"]))
    return out
def frame(width_not=None, width=None): return next((f for f in frames() if f[6] == 0 and f[5] > 100 and (width is None or f[4] == width)), None)
def shot(name, f=None):
    time.sleep(.6); p = str(OUT / f"mac-{name}.png"); subprocess.run(["screencapture", "-x", *(["-o", f"-l{f[0]}"] if f else []), p]); subprocess.run(["sips", "-Z", "1200", p], capture_output=True)
def click(x, y, right=False):
    d, up, b = (Quartz.kCGEventRightMouseDown, Quartz.kCGEventRightMouseUp, 1) if right else (Quartz.kCGEventLeftMouseDown, Quartz.kCGEventLeftMouseUp, 0)
    for t in (Quartz.kCGEventMouseMoved, d, up): Quartz.CGEventPost(Quartz.kCGHIDEventTap, Quartz.CGEventCreateMouseEvent(None, t, (x, y), b)); time.sleep(.12)
def press(f, label, find):  # a real mouse click on an element of a window
    b = js(label, f"(() => {{ const b = ({find}).getBoundingClientRect(); return JSON.stringify([b.x + b.width / 2, b.y + b.height / 2, innerHeight]) }})()"); click(f[2] + b[0], f[3] + (f[5] - b[2]) + b[1])
def keys(text): osa('tell application "System Events" to keystroke ' + json.dumps(text)); time.sleep(.4)
def esc(): osa('tell application "System Events" to key code 53'); time.sleep(.4)
OPEN = "!!document.querySelector('body > publik-report:not([floating])')"
IN = "document.querySelector('body > publik-report:not([floating])').shadowRoot.querySelector('%s')"
BUG = "document.querySelector('div > publik-report').shadowRoot.querySelector('.bug')"
PASTE = "(async () => { const c = Object.assign(document.createElement('canvas'), { width: 2400, height: 1500 }), g = c.getContext('2d'); g.fillStyle = '#2a7'; g.fillRect(0, 0, 2400, 1500); g.fillStyle = '#fff'; g.font = '200px serif'; g.fillText('picture', 200, 700); const b = await new Promise(r => c.toBlob(r)); const d = new DataTransfer(); d.items.add(new File([b], 'secret-name.png', { type: 'image/png' })); const i = " + IN % "input[type=file]" + "; i.files = d.files; i.dispatchEvent(new Event('change')) })(); 1"
def start():
    global proc; proc = subprocess.Popen([APP + "/Contents/MacOS/whimpr-tauri"], env=env, stdout=open(OUT / "app.log", "ab"), stderr=subprocess.STDOUT); wait(windows, 60)
def front(): ax("set frontmost to true"); time.sleep(.5)

# ---- 1. Before the sign-in ----
start(); check("sign-in window is there", wait(lambda: windows().get("publik-gate"), 40)); time.sleep(3); front(); shot("00-screen")
gate = wait(lambda: frame(width=460)); g = js("publik-gate", UNDER); check("sign-in: button 36 px, 16 px from the right, covers nothing", g["w"] == 36 and g["right"] == 16 and not g["covers"], g); shot("01-sign-in-light", gate)
press(gate, "publik-gate", "document.querySelector('a.bug')"); check("sign-in: a click opens the page in its own window", wait(lambda: windows().get("report") and js("report", OPEN), 15), windows()); time.sleep(1)
rep = frame(width=480); shot("02-report-before-sign-in-empty", rep); keys("I cannot sign in on my Mac."); check("the keys go into the text", wait(lambda: js("report", IN % "textarea" + ".value") == "I cannot sign in on my Mac.", 8), js("report", IN % "textarea" + ".value"))
esc(); check("Escape closes the window, the sign-in window stays", wait(lambda: windows().get("report") is False and windows().get("publik-gate")), windows())
print("   Help menu:", ax('get name of menu items of menu 1 of menu bar item "Help" of menu bar 1')); r = ax('click menu item "Report a Bug" of menu 1 of menu bar item "Help" of menu bar 1'); check("Help menu before the sign-in: the page, the text is still there", wait(lambda: windows().get("report") and js("report", IN % "textarea" + ".value") == "I cannot sign in on my Mac.", 10), r)
esc(); osa('tell application "System Events" to tell appearance preferences to set dark mode to true'); time.sleep(2); shot("03-sign-in-dark", frame(width=460)); ax('click menu item "Report a Bug" of menu 1 of menu bar item "Help" of menu bar 1'); wait(lambda: windows().get("report")); time.sleep(1); shot("04-report-before-sign-in-dark", frame(width=480))
press(frame(width=480), "report", IN % "footer button"); check("sent before the sign-in", wait(lambda: server.reports, 15)); time.sleep(.8); shot("05-sent-dark", frame(width=480))
if server.reports: check_report(check, server, "before the sign-in", "I cannot sign in on my Mac.", "pk_ci_proof", 0, VERSION, "macos")
esc(); osa('tell application "System Events" to tell appearance preferences to set dark mode to false'); time.sleep(1)
ax('click (first button of window 1 whose subrole is "AXCloseButton")'); ended = wait(lambda: proc.poll() is not None, 10); check("the app ends when the sign-in window closes", ended, proc.poll())
if not ended: proc.terminate(); proc.wait(10)

# ---- 2. The Hub ----
server.claimed = True; server.reports.clear(); start(); check("signed in: the Hub comes", wait(lambda: windows().get("main"), 40)); time.sleep(5); front(); shot("10-screen"); hub = lambda: frame()
setup = js("main", "document.body.innerText.includes('Set up WhimprFlow')"); print("   setup screen:", setup)
def smallest():
    ax("set position of window 1 to {60, 60}", "set size of window 1 to {300, 300}"); time.sleep(.8); return js("main", "JSON.stringify([innerWidth, innerHeight])")
print("   smallest window:", smallest(), hub())
if setup:
    g = js("main", UNDER); check("setup screen: button at the top right, covers nothing", g["right"] == 16 and g["w"] == 32 and not g["covers"], g); shot("11-setup-smallest", hub())
    js("main", "(e => e.scrollTop = 1e6)([...document.querySelectorAll('div')].find(e => e.scrollHeight > e.clientHeight + 5 && getComputedStyle(e).overflowY === 'auto') ?? {}); 1"); g = js("main", UNDER); check("setup screen scrolled: covers nothing", not g["covers"], g["covers"]); shot("12-setup-scrolled", hub())
    js("main", "[...document.querySelectorAll('button')].find(b => b.textContent.startsWith('Skip for now')).click(); 1"); time.sleep(1)
check("the marker is in the history on Home", wait(lambda: js("main", f"document.body.innerText.includes({json.dumps(MARK)})"), 10))
for i, name in enumerate(("Home", "Insights", "Dictionary", "Settings", "Help")):
    js("main", f"[...document.querySelectorAll('button')].find(b => b.textContent.trim().endsWith('{name}')).click(); 1"); time.sleep(.8); top = js("main", UNDER); js("main", "document.querySelector('main').scrollTop = 1e6; 1"); low = js("main", UNDER); js("main", "document.querySelector('main').scrollTop = 0; 1")
    check(f"{name}: button at the top right, covers nothing (top and scrolled)", top["right"] == 16 and top["w"] == 32 and not top["covers"] and not low["covers"], [top, low["covers"]]); shot(f"13-{i}-{name.lower()}-smallest", hub())
press(hub(), "main", BUG); check("a click opens the page", wait(lambda: js("main", OPEN))); time.sleep(.6); check("the page does not make the window scroll", js("main", UNDER)["scrolls"] is False); shot("14-page-empty-smallest", hub())
TEXT = "The pill shows recording, but nothing is typed."; keys(TEXT); wait(lambda: js("main", IN % "textarea" + ".value") == TEXT, 8); check("the open page does not make the window scroll", js("main", UNDER)["scrolls"] is False); esc(); check("Escape closes the page", wait(lambda: not js("main", OPEN))); press(hub(), "main", BUG); check("the text is still there", wait(lambda: js("main", IN % "textarea" + ".value") == TEXT), js("main", IN % "textarea" + ".value"))
js("main", PASTE); check("a picture is on the page", wait(lambda: js("main", IN % ".pics canvas" + ".width") == 1600))
ax("set size of window 1 to {920, 668}"); time.sleep(.8); shot("15-page-full", hub()); print("   also sent:", js("main", IN % "small:nth-of-type(2)" + ".textContent"))
press(hub(), "main", IN % ".add"); time.sleep(3); shot("16-file-window"); print("   sheets:", ax("get count of sheets of window 1"), frames()); esc(); time.sleep(1)
if not js("main", OPEN): press(hub(), "main", BUG); time.sleep(.6)
P = IN % "footer p" + ".textContent"
server.mode = "sentence"; press(hub(), "main", IN % "footer button"); check("failure: the sentence of the server", wait(lambda: js("main", P).startswith("Too many reports from this address.")), js("main", P)); shot("17-failure", hub())
server.mode = "broken"; press(hub(), "main", IN % "footer button"); check("failure: no answer in JSON", wait(lambda: "The report was not sent." in js("main", P)), js("main", P)); check("failure: text and picture are still there", js("main", IN % "textarea" + ".value") == TEXT and js("main", IN % ".pics canvas" + ".width") == 1600)
server.mode = "ok"; press(hub(), "main", IN % "footer button"); check("sent", wait(lambda: js("main", IN % "h2" + ".textContent") == "Report sent", 15)); shot("18-sent", hub())
if server.reports: check_report(check, server, "from the Hub", TEXT, "pk_ci_proof", 1, VERSION, "macos", never=(MARK, "ZEBRAQUARTZ", "secret-name")); (OUT / "mac-sent-picture.jpg").write_bytes(server.reports[-1]["files"][0]["data"]) if server.reports[-1]["files"] else None
esc()
# ---- 3. The app's icon, with the Hub closed ----
def close_hub(): front(); ax('click (first button of window 1 whose subrole is "AXCloseButton")'); return wait(lambda: windows().get("main") is False, 5)
def opened(name, note=""): check(name + ": the Hub comes back with the page", wait(lambda: windows().get("main") and js("main", OPEN), 10), note); time.sleep(.8); shot("2-" + name.replace(" ", "-")); front(); esc(); wait(lambda: not js("main", OPEN), 5)
check("the Hub closes", close_hub()); r = ax('click menu item "Report a Bug" of menu 1 of menu bar item "Help" of menu bar 1'); opened("Help menu", r)
close_hub(); at = ax("get {position, size} of menu bar item 1 of menu bar 2"); print("   tray icon at:", at); n = [int(v) for v in at.split(",")]; click(n[0] + n[2] / 2, n[1] + n[3] / 2); time.sleep(1.5); shot("20-tray-menu"); osa('tell application "System Events" to keystroke "r"'); time.sleep(.3); osa('tell application "System Events" to key code 36'); opened("tray item")
close_hub(); DOCK = 'tell application "System Events" to tell process "Dock"'; print("   Dock:", osa(DOCK + " to get name of UI elements of list 1")); r = osa(DOCK, 'perform action "AXShowMenu" of (first UI element of list 1 whose name contains "WhimprFlow" or name contains "whimpr")', "delay 1.5", "end tell"); shot("21-dock-menu"); print("   Dock menu:", r, osa(DOCK + ' to get name of menu items of menu 1 of (first UI element of list 1 whose name contains "WhimprFlow" or name contains "whimpr")'))
r = osa(DOCK + ' to click menu item "Report a Bug" of menu 1 of (first UI element of list 1 whose name contains "WhimprFlow" or name contains "whimpr")'); opened("Dock menu", r)
# ---- 4. The set-up screen: started by the system, the app has no permissions of its own yet ----
js("main", "localStorage.clear(); 1"); time.sleep(1); proc.terminate(); proc.wait(10); time.sleep(2)
subprocess.run(["open", "-n", "-a", os.path.abspath(APP)] + [x for k in ("PUBLIK_ORIGIN", "PUBLIK_APP_TOKEN", "PUBLIK_NO_AUTO_UPDATE", "PUBLIK_NO_MOVE_PROMPT", "DO_NOT_TRACK", "CI_DRIVER_PORT") for x in ("--env", f"{k}={env[k]}")]); wait(lambda: windows().get("main"), 60); time.sleep(5)
class Found: pid = int(subprocess.run(["pgrep", "-n", "whimpr-tauri"], capture_output=True, text=True).stdout)
proc = Found; shot("30-banner", hub()); js("main", "localStorage.clear(); location.reload(); 1"); time.sleep(4); shot("30-screen"); setup = js("main", "document.body.innerText.includes('Set up WhimprFlow')"); check("the set-up screen shows", setup, js("main", "document.body.innerText.slice(0, 120)"))
print("   smallest window:", smallest()); g = js("main", UNDER); check("set-up screen: button at the top right, covers nothing", g["right"] == 16 and g["w"] == 32 and not g["covers"] and not g["scrolls"], g); shot("31-setup-smallest", hub())
js("main", "[...document.querySelectorAll('div')].filter(e => getComputedStyle(e).overflowY === 'auto').forEach(e => { e.scrollTop = 1e6 }); 1"); g = js("main", UNDER); check("set-up screen scrolled: covers nothing", not g["covers"], g["covers"]); shot("32-setup-scrolled", hub())
js("main", BUG + ".click(); 1"); check("set-up screen: the page opens", wait(lambda: js("main", OPEN))); time.sleep(.6); shot("33-setup-page", hub())
subprocess.run(["pkill", "whimpr-tauri"]); print("calls to the stand-in:", sorted(set(server.log))); print("FAILED:", check.bad); sys.exit(1 if check.bad else 0)
