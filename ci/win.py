import ctypes, glob, io, json, os, subprocess, sys, time
from ctypes import wintypes
from pathlib import Path
import psutil
from PIL import Image, ImageGrab
from playwright.sync_api import sync_playwright
from server import Server, Checks, MARK, STATS, UNDER, check_report

u = ctypes.windll.user32; u.SetProcessDPIAware()
OUT = Path("proof"); OUT.mkdir(exist_ok=True)
VERSION, EXE = sys.argv[1], os.path.join(os.environ["LOCALAPPDATA"], "WhimprFlow", "whimpr-tauri.exe")
CRED = Path(os.environ["LOCALAPPDATA"]) / "publik" / "apps" / "whimprflow.json"
check, server = Checks(), Server()
os.environ.update(PUBLIK_ORIGIN=server.origin, PUBLIK_APP_TOKEN="pat_whimprflow_" + "a" * 32, PUBLIK_NO_AUTO_UPDATE="1", DO_NOT_TRACK="1", WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9222")
stats = Path(os.environ["APPDATA"]) / "WhimprFlow"; stats.mkdir(parents=True, exist_ok=True); (stats / "stats.json").write_text(json.dumps(STATS))

def pids(): return {p.pid for p in psutil.process_iter(["name"]) if p.info["name"] == "whimpr-tauri.exe"}
def windows(cls=None):
    out, mine = [], pids()
    def each(h, _):
        pid = wintypes.DWORD(); u.GetWindowThreadProcessId(h, ctypes.byref(pid))
        if pid.value in mine:
            t, c = ctypes.create_unicode_buffer(200), ctypes.create_unicode_buffer(200); u.GetWindowTextW(h, t, 200); u.GetClassNameW(h, c, 200)
            if cls is None or c.value == cls: out.append((h, t.value, c.value, bool(u.IsWindowVisible(h))))
        return True
    u.EnumWindows(ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)(each), 0); return out
def window(title, visible=True):
    return next((h for h, t, c, v in windows() if t == title and v == visible and c not in ("tray_icon_app",)), None)
def wait(what, seconds=20):
    end = time.time() + seconds
    while time.time() < end:
        try:
            got = what()
            if got: return got
        except Exception: pass
        time.sleep(.2)
def rect(h):
    r = wintypes.RECT(); ctypes.windll.dwmapi.DwmGetWindowAttribute(h, 9, ctypes.byref(r), ctypes.sizeof(r)); return r.left, r.top, r.right, r.bottom
def shot(name, h=None):
    time.sleep(.5); img = ImageGrab.grab(rect(h) if h else None); img.thumbnail((1200, 1200)); img.save(OUT / f"win-{name}.png")
def click(h, x, y, right=False):
    p = wintypes.POINT(round(x), round(y)); u.ClientToScreen(h, ctypes.byref(p)) if h else None
    u.SetCursorPos(p.x, p.y); time.sleep(.15); down, up = (8, 16) if right else (2, 4); u.mouse_event(down, 0, 0, 0, 0); time.sleep(.05); u.mouse_event(up, 0, 0, 0, 0)
def key(vk): u.keybd_event(vk, 0, 0, 0); time.sleep(.05); u.keybd_event(vk, 0, 2, 0); time.sleep(.1)
def page(part):  # a window that is new needs a new connection
    def find():
        global browser
        for c in browser.contexts:
            for q in c.pages:
                if (q.url.rstrip("/").endswith("tauri.localhost") if part == "hub" else part in q.url): return q
        browser = pw.chromium.connect_over_cdp("http://127.0.0.1:9222")
    return wait(find, 40)
OPEN = "() => !!document.querySelector('body > publik-report:not([floating])')"
def size(w, h):  # the inside of the Hub in px, in front of all other windows
    o, i = wintypes.RECT(), wintypes.RECT(); u.GetWindowRect(hub_w, ctypes.byref(o)); u.GetClientRect(hub_w, ctypes.byref(i))
    u.SetWindowPos(wintypes.HWND(hub_w), wintypes.HWND(-1), 40, 10, w + o.right - o.left - i.right, h + o.bottom - o.top - i.bottom, 0x10); time.sleep(1)
def press(h, q, sel): b = q.locator(sel).first.bounding_box(); click(h, b["x"] + b["width"] / 2, b["y"] + b["height"] / 2)
def start(*args):
    subprocess.Popen([EXE, *args], stdout=open(OUT / "app.log", "ab"), stderr=subprocess.STDOUT)
def stop():
    for p in pids(): subprocess.run(["taskkill", "/PID", str(p), "/T", "/F"], capture_output=True)
    time.sleep(3)
def connect():
    import urllib.request
    wait(lambda: "publikgate" in urllib.request.urlopen("http://127.0.0.1:9222/json", timeout=3).read().decode() or "tauri.localhost" in urllib.request.urlopen("http://127.0.0.1:9222/json", timeout=3).read().decode(), 60)
    try: print("   pages:", [p["url"] for p in json.load(urllib.request.urlopen("http://127.0.0.1:9222/json", timeout=3))])
    except Exception as e: print("   no remote debugging:", repr(e)); shot("error-no-debugging")
    return wait(lambda: pw.chromium.connect_over_cdp("http://127.0.0.1:9222"), 40)

pw = sync_playwright().start()
try:
    start(); gate_w = wait(lambda: window("Sign in with publik"), 60); check("sign-in window is there", gate_w)
    browser = connect(); gate = page("publikgate"); gate.wait_for_selector("a.bug")
    u.SetForegroundWindow(gate_w); shot("01-sign-in-light", gate_w)
    g = json.loads(gate.evaluate(UNDER)); check("sign-in: button 36 px, 16 px from the right, covers nothing", g["w"] == 36 and g["right"] == 16 and not g["covers"], g)
    press(gate_w, gate, "a.bug"); rep_w = wait(lambda: window("WhimprFlow")); rep = page("report.html"); check("sign-in: a click opens the page in its own window", rep_w and wait(lambda: rep.evaluate(OPEN)))
    time.sleep(1); shot("02-report-before-sign-in-empty", rep_w)
    check("Send is off with no text", rep.locator("footer button").is_disabled())
    rep.locator("textarea").click(); rep.keyboard.type("I cannot sign in on Windows.")
    rep.keyboard.press("Escape"); check("Escape closes the window", wait(lambda: not window("WhimprFlow")))
    check("the sign-in window stays", window("Sign in with publik"))
    press(gate_w, gate, "a.bug"); wait(lambda: window("WhimprFlow")); wait(lambda: rep.evaluate(OPEN)); check("the text is still there", rep.locator("textarea").input_value() == "I cannot sign in on Windows.")
    rep.emulate_media(color_scheme="dark"); gate.emulate_media(color_scheme="dark"); rep.keyboard.press("Escape"); wait(lambda: not window("WhimprFlow")); press(gate_w, gate, "a.bug"); wait(lambda: window("WhimprFlow")); time.sleep(1)
    shot("03-report-before-sign-in-dark", window("WhimprFlow")); u.SetWindowPos(window("WhimprFlow"), 0, 0, 0, 0, 0, 0x13); rep.locator("footer button").click(); check("sent before the sign-in", wait(lambda: server.reports)); time.sleep(.6)
    check_report(check, server, "before the sign-in", "I cannot sign in on Windows.", "pk_ci_proof", 0, VERSION, "windows"); shot("04-sent-before-sign-in-dark", window("WhimprFlow"))
    press(window("WhimprFlow"), rep, "footer button"); check("Done closes the window", wait(lambda: not window("WhimprFlow")))
    u.SetForegroundWindow(gate_w); shot("05-sign-in-dark", gate_w)
    # The app must end with the sign-in window, also when the page's window was open before.
    u.PostMessageW(gate_w, 0x10, 0, 0); check("the app ends when the sign-in window closes", wait(lambda: not pids(), 15)); stop()

except Exception as e: import traceback; traceback.print_exc(); check('part 1 runs to its end', False, repr(e)[:200]); shot('error-part-1')
try:
    server.reports.clear(); start(); wait(lambda: window("Sign in with publik"), 60); browser = connect(); gate = page("publikgate"); time.sleep(1)
    press(window("Sign in with publik"), gate, "a.bug"); wait(lambda: page("report.html").evaluate(OPEN)); page("report.html").keyboard.press("Escape"); wait(lambda: not window("WhimprFlow"))
    server.claimed = True; hub_w = wait(lambda: window("WhimprFlow"), 40); check("signed in: the Hub comes, the sign-in window goes", hub_w and wait(lambda: not window("Sign in with publik")))
    hub = page("hub")
    check("the hidden window of the page is gone", wait(lambda: len([w for w in windows() if w[1] == "WhimprFlow" and w[2] != "tray_icon_app"]) == 1), windows())
    time.sleep(3); shot("10-hub-first", hub_w); print("   first words of the Hub:", hub.locator("body").inner_text()[:200].replace("\n", " | "))
    if hub.get_by_text("Set up WhimprFlow").count():
        print("   setup:", hub.evaluate(UNDER)); hub.get_by_text("Skip for now").or_(hub.get_by_text("Enter WhimprFlow")).first.click()
    size(720, 480); check("the Hub is 720 x 480, its smallest size", hub.evaluate("[innerWidth, innerHeight]") == [720, 480]); print("   smallest window:", rect(hub_w), hub.evaluate("[innerWidth, innerHeight]"))
    check("the marker is in the history on Home", wait(lambda: MARK in hub.locator("body").inner_text(), 10))
    nav = [t for t in ("Home", "Insights", "Dictionary", "Settings", "Help")]
    for i, name in enumerate(nav):
        hub.get_by_role("button", name=name).first.click(); time.sleep(.8)
        top = json.loads(hub.evaluate(UNDER)); hub.evaluate("document.querySelector('main').scrollTop = 1e6"); low = json.loads(hub.evaluate(UNDER)); hub.evaluate("document.querySelector('main').scrollTop = 0")
        check(f"{name}: button at the top right, covers nothing (top and scrolled)", top["right"] == 16 and top["w"] == 32 and not top["covers"] and not low["covers"], [top, low["covers"]]); shot(f"11-{i}-{name.lower()}-smallest", hub_w)
    hub.locator("main").evaluate("e => e.scrollTop = 300"); shot("12-help-scrolled", hub_w)
    # With the keyboard only
    hub.evaluate("document.activeElement.blur()")
    for _ in range(30):
        hub.keyboard.press("Tab")
        if hub.evaluate("document.activeElement.localName") == "publik-report": break
    check("Tab reaches the button", hub.evaluate("document.activeElement.localName") == "publik-report"); shot("13-button-focus", hub_w); hub.keyboard.press("Enter"); check("Enter opens the page", wait(lambda: hub.evaluate(OPEN)))
    time.sleep(.5); shot("14-page-empty-smallest", hub_w); check("the open page does not make the window scroll", json.loads(hub.evaluate(UNDER))["scrolls"] is False)
    TEXT = "The pill shows recording, but nothing is typed.\nI expected the words in Notepad."; hub.keyboard.type(TEXT); hub.keyboard.press("Escape"); check("Escape closes the page", wait(lambda: not hub.evaluate(OPEN)))
    b = hub.locator("publik-report button.bug").bounding_box(); click(hub_w, b["x"] + 16, b["y"] + 16); check("a real mouse click opens the page, the text is still there", wait(lambda: hub.evaluate(OPEN)) and hub.locator("textarea").input_value() == TEXT)
    # A picture through the real file window of Windows
    big = Path.cwd() / "big.png"; Image.effect_noise((2400, 1500), 90).convert("RGB").save(big)
    b = hub.locator(".add").bounding_box(); click(hub_w, b["x"] + 20, b["y"] + 20); dlg = wait(lambda: next(h for h, t, c, v in windows() if c == "#32770" and v), 15); check("the file window of Windows opens", dlg)
    time.sleep(1.5); shot("15-file-window")
    import pywinauto.keyboard as kb
    kb.send_keys(str(big).replace(" ", "{SPACE}"), pause=.02); kb.send_keys("{ENTER}"); check("the picture is on the page", wait(lambda: hub.locator(".pics canvas").count() == 1, 15), hub.locator(".pics canvas").evaluate_all("c => c.map(x => [x.width, x.height])"))
    hub.locator("input[type=email]").fill("tester@example.com"); size(904, 640); shot("16-page-full", hub_w)
    print("   also sent:", hub.locator("small").all_inner_texts())
    # Failures keep the text
    server.mode = "sentence"; hub.locator("footer button").click(); wait(lambda: hub.locator("footer p").inner_text()); t = hub.locator("footer p").inner_text(); check("failure: the sentence of the server", t.startswith("Too many reports from this address."), t); shot("17-failure", hub_w)
    server.mode = "broken"; hub.locator("footer button").click(); wait(lambda: "not sent" in hub.locator("footer p").inner_text()); t = hub.locator("footer p").inner_text(); check("failure: no answer in JSON", "The report was not sent." in t, t)
    check("failure: text, picture and email are still there", hub.locator("textarea").input_value() == TEXT and hub.locator(".pics canvas").count() == 1 and hub.locator("input[type=email]").input_value() == "tester@example.com")
    server.mode = "ok"; hub.locator("footer button").click(); check("sent", wait(lambda: hub.locator("h2").inner_text() == "Report sent", 15)); time.sleep(.5); shot("18-sent", hub_w)
    check_report(check, server, "from the Hub", TEXT, "pk_ci_proof", 1, VERSION, "windows"); im = Image.open(io.BytesIO(server.reports[-1]["files"][0]["data"])) if server.reports[-1]["files"] else None; check("the picture is at most 1600 px long", im and max(im.size) == 1600, im and im.size)
    hub.locator("footer button").click(); wait(lambda: not hub.evaluate(OPEN))
except Exception as e: import traceback; traceback.print_exc(); check('part 2 runs to its end', False, repr(e)[:200]); shot('error-part-2')
try:
    def close_hub(): u.PostMessageW(hub_w, 0x10, 0, 0); return wait(lambda: not u.IsWindowVisible(hub_w), 5)
    def opened(name): ok = wait(lambda: u.IsWindowVisible(hub_w) and hub.evaluate(OPEN), 8); check(name + ": the Hub comes back with the page", ok); time.sleep(.6); shot("2-" + name.replace(" ", "-")); hub.keyboard.press("Escape"); wait(lambda: not hub.evaluate(OPEN))
    check("the Hub closes to the tray", close_hub()); hint = wait(lambda: window("WhimprFlow is still running"), 6); print("   hint box:", hint); u.PostMessageW(hint, 0x10, 0, 0) if hint else None; time.sleep(1); tray = windows("tray_icon_app")[0][0]; u.SetCursorPos(500, 420); u.PostMessageW(tray, 6002, 0, 0x205); time.sleep(1.5); shot("20-tray-menu"); key(0x52); opened("tray item")
    close_hub(); start("--report-a-bug"); opened("second start with --report-a-bug"); check("still one process", len(pids()) == 1)
    d = list((Path(os.environ["APPDATA"]) / r"Microsoft\Windows\Recent\CustomDestinations").glob("*.customDestinations-ms")); check("Windows holds a taskbar menu with the entry", any("--report-a-bug".encode("utf-16-le") in x.read_bytes() for x in d), len(d))
    try:
        from pywinauto import Desktop
        bar = Desktop(backend="uia").window(class_name="Shell_TrayWnd"); btn = next(b for b in bar.descendants(control_type="Button") if "WhimprFlow" in (b.window_text() or "") and "Taskbar" in str(b.element_info.class_name + b.element_info.automation_id) or "WhimprFlow -" in (b.window_text() or ""))
        print("   taskbar button:", btn.window_text()); r = btn.rectangle(); close = close_hub; click(None, (r.left + r.right) / 2, (r.top + r.bottom) / 2, right=True); time.sleep(2.5); shot("22-taskbar-menu")
        item = next(i for w in Desktop(backend="uia").windows() for i in w.descendants() if (i.window_text() or "") == "Report a Bug" and i.element_info.control_type in ("ListItem", "MenuItem", "Button")); r = item.rectangle(); u.ShowWindow(hub_w, 6); click(None, (r.left + r.right) / 2, (r.top + r.bottom) / 2); opened("taskbar menu")
    except Exception as e: check("taskbar menu by mouse", False, repr(e)); shot("22-taskbar-error")
except Exception as e: import traceback; traceback.print_exc(); check('part 3 runs to its end', False, repr(e)[:200]); shot('error-part-3')
try:
    stop(); start("--report-a-bug"); hub_w = wait(lambda: window("WhimprFlow"), 60); browser = connect(); hub = page("hub"); opened("cold start with --report-a-bug")
except Exception as e: import traceback; traceback.print_exc(); check('part 4 runs to its end', False, repr(e)[:200]); shot('error-part-4')
stop(); print("calls to the stand-in:", sorted(set(server.log))); print("FAILED:", check.bad); pw.stop(); sys.exit(1 if check.bad else 0)
