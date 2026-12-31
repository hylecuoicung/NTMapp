"""The released editor and a test build on one Windows machine: what a panel in a window of its own costs a pass
while it is seen, while it is hidden and after it shows again, and what the test build writes to its log."""
import csv, ctypes, glob, json, os, re, secrets, socket, subprocess, sys, threading, time
import win

case, work = sys.argv[1], sys.argv[2]
HERE = os.path.dirname(os.path.abspath(__file__))
token = secrets.token_hex(32)
try: ctypes.windll.shcore.SetProcessDpiAwareness(2)
except Exception: pass
def say(*a): print("LAG", *a, flush=True)

class Link:
    def __init__(self):
        self.n = 0; self.old = False; self.connect()
        if not self.raw("auth", {"token": token}).get("ok"):
            # the protocol of older versions: the token rides on every request, one without it closes the connection
            self.s.close(); self.connect(); self.old = True
            r = self.raw("ui.inspect", {})
            if not r.get("ok"): raise RuntimeError(f"not let in: {str(r)[:200]}")
    def connect(self):
        self.s = socket.create_connection(("127.0.0.1", 9886), timeout=5); self.s.settimeout(150); self.f = self.s.makefile("rb")
    def raw(self, method, params):
        self.n += 1; req = {"id": self.n, "method": method, "params": params}
        if self.old: req["token"] = token
        t = time.perf_counter(); self.s.sendall((json.dumps(req) + "\n").encode()); line = self.f.readline()
        self.ms = (time.perf_counter() - t) * 1000
        if not line: raise ConnectionError("the app closed the connection")
        return json.loads(line)
    def __call__(self, method, **params):
        r = self.raw(method, params)
        if not r.get("ok"): raise RuntimeError(f"{method}: {str(r)[:300]}")
        return r.get("result")

def soft(link, method, **params):
    try: return link(method, **params)
    except Exception as e: say("    (", method, str(e)[:200], ")"); return None
def execute(link, command, **params):
    r = soft(link, "engine.execute", command=command, params=params); say(f"    {command} {json.dumps(params)[:120]} -> {str(r)[:120]} ({link.ms:.0f} ms)"); return r
def ps(script):
    try: return " | ".join(x.strip() for x in subprocess.run(["powershell", "-NoProfile", "-Command", script], capture_output=True, text=True, timeout=90).stdout.split("\n") if x.strip()) or "(nothing)"
    except Exception as e: return repr(e)[:200]

class App:
    def __init__(self, version, data, extra=("--no-recover",), more_env=None):
        self.version, self.data, self.last = version, data, None
        exe = glob.glob(f"{work}/app-{version}/**/*-editor.exe", recursive=True)[0]
        env = dict(os.environ, FILMCRAFT_CONTROL_TOKEN=token, RUST_BACKTRACE="1", **(more_env or {}))
        self.p = subprocess.Popen([exe, "--control", "9886", "--data-dir", data, *extra], env=env, stdout=open(f"{work}/out-{version}.txt", "ab"), stderr=subprocess.STDOUT)
        t = time.perf_counter(); self.link = None
        while time.perf_counter() - t < 120 and self.p.poll() is None:
            try: self.link = Link(); break
            except OSError: time.sleep(0.2)
        if not self.link:
            say(version, "never answered; exit code", self.p.poll())
            if self.p.poll() is None: self.p.kill()
            return
        say(f"{version} answered after {time.perf_counter() - t:.1f} s" + (" (older protocol)" if self.link.old else ""))
        time.sleep(2); self.hwnd = win.main_window(self.p.pid)
        self.tid = win.u32.GetWindowThreadProcessId(self.hwnd, None) if self.hwnd else None
        self.watch = win.Watch(self.p._handle, self.p.pid)
    def size(self, width=1100, height=700):
        say("   window", soft(self.link, "ui.resize", width=width, height=height)); time.sleep(0.5)
        i = soft(self.link, "ui.inspect") or {}
        say("   pixels per point", i.get("pixelsPerPoint"), "| mode", (i.get("ui") or {}).get("mode"), "| focused", i.get("input"))
        self.windows()
        return i
    def windows(self, what="windows"):
        ws = win.app_windows(self.p.pid); say(f"   {what}: {win.describe(ws)}"); return ws
    def frames(self):
        return (self.link("ui.inspect") or {}).get("frameNumber")
    def measure(self, what, moves=12, at=(220, 330), step=(9, 7), watch=False):
        out, stop, th = {}, threading.Event(), None
        if watch and self.tid:
            th = threading.Thread(target=win.watch, args=(self.watch, self.tid, stop, out)); th.start()
        times = []; a = b = None; took = 0.0; io0 = win.io(self.p._handle)
        try:
            a = self.frames(); t = time.perf_counter()
            for i in range(moves):
                self.link("ui.move", x=at[0] + i * step[0], y=at[1] + (i % 5) * step[1]); times.append(self.link.ms)
            took = time.perf_counter() - t; b = self.frames()
        finally:
            if th: stop.set(); th.join()
        ios = [y - x for x, y in zip(io0, win.io(self.p._handle))]
        times.sort(); mid = times[len(times) // 2]
        self.last = (b - a) if a is not None and b is not None and b > a else None
        per = f"{self.last} frames in {took:.2f} s = {took / self.last * 1000:.0f} ms a frame" if self.last else "this version does not count frames"
        say(f"  {self.version} {what}: an answer took {mid:.0f} ms in the middle, {times[-1]:.0f} ms at worst; {per}; requests to files and devices: {ios[0]} reads, {ios[1]} writes, {ios[2]} others" + (f" = {sum(ios) / self.last:.1f} a frame" if self.last else ""))
        if th: win.report(out, say, "meanwhile")
        return mid
    def rest(self, what, seconds=5.0):
        a = self.frames(); out, stop = {}, threading.Event(); io0 = win.io(self.p._handle)
        if self.tid:
            th = threading.Thread(target=win.watch, args=(self.watch, self.tid, stop, out, 0.05)); th.start(); time.sleep(seconds); stop.set(); th.join()
        else:
            time.sleep(seconds)
        ios = [y - x for x, y in zip(io0, win.io(self.p._handle))]; b = self.frames()
        say(f"  {self.version} {what}, left alone for {seconds:.0f} s: " + (f"{b - a} frames drawn (the two questions about it draw some themselves)" if a is not None and b is not None else "no frame count in this version") + f"; requests to files and devices: {ios[0]} reads, {ios[1]} writes, {ios[2]} others")
        win.report(out, say, "at rest")
    def stats(self):
        s = soft(self.link, "perf.stats") or {}
        for k in ("ui", "process", "gpu"): say("   stats", k, json.dumps(s.get(k))[:260])
    def stop(self):
        if self.link: soft(self.link, "app.quit")
        try: self.p.wait(25)
        except subprocess.TimeoutExpired: self.p.kill(); say("   did not close by itself")
        try: self.watch.close()
        except Exception: pass
        time.sleep(1.0)
    def log(self, only=None):
        for f in sorted(glob.glob(self.data + "/Logs/*.log")):
            print("=====", self.version, os.path.basename(f)); seen = {}
            for line in open(f, encoding="utf-8", errors="replace").read().splitlines():
                if "craft_ui_contract::runtime::commands::board" in line: continue
                if only and not any(w in line.lower() for w in only): continue
                key = line[24:110]; seen[key] = seen.get(key, 0) + 1
                if seen[key] <= 2: print(line[:300])
            for key, n in seen.items():
                if n > 2: print(f"   ({n} times) {key}")

def machine():
    try: cpu = subprocess.run(["powershell", "-NoProfile", "-Command", "(Get-CimInstance Win32_Processor).Name; (Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name + ' ' + $_.CurrentHorizontalResolution + 'x' + $_.CurrentVerticalResolution })"], capture_output=True, text=True, timeout=60).stdout.split("\n")
    except Exception as e: cpu = [repr(e)]
    say("machine:", " | ".join(x.strip() for x in cpu if x.strip()), "|", os.cpu_count(), "processors | screen", win.u32.GetSystemMetrics(0), "x", win.u32.GetSystemMetrics(1), "| pointer at", win.pointer())

def fresh(version, n=0):
    return f"{work}/data-{version}-{n}"

def state(app, what, apply, undo, moves=8, settle=1.0):
    """One way of standing: put the windows so, time the passes, put them back."""
    try:
        r = apply(); time.sleep(settle); say(f"   -- {what}" + (f" ({r})" if r not in (None, True, 1) else ""))
        app.windows("windows"); app.measure(what, moves=moves)
    except Exception as e:
        say(f"   {what}: stopped: {repr(e)[:300]}")
        try: app.link = Link()
        except Exception as e2: say("   could not reach the app again:", repr(e2)[:200])
    finally:
        try:
            undo(); time.sleep(settle)
        except Exception as e: say("   putting it back failed:", repr(e)[:200])

def find(app, word):
    return next((w for w in win.app_windows(app.p.pid) if w["hwnd"] != app.hwnd and word.lower() in w["title"].lower()), None)


def screen(version, name):
    """A picture of the whole screen as the system shows it: what a user would see, panel windows included."""
    os.makedirs(f"{work}/shots", exist_ok=True); path = f"{work}/shots/{version}-{name}.png"
    script = ("Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[System.Windows.Forms.SystemInformation]::VirtualScreen; "
              "$bmp=New-Object System.Drawing.Bitmap $b.Width,$b.Height; $g=[System.Drawing.Graphics]::FromImage($bmp); "
              "$g.CopyFromScreen($b.Left,$b.Top,0,0,$bmp.Size); $bmp.Save('" + path + "',[System.Drawing.Imaging.ImageFormat]::Png); 'saved ' + $b.Width + 'x' + $b.Height")
    say(f"   picture of the screen, {name}:", ps(script), "|", os.path.getsize(path) if os.path.exists(path) else "no file")

def menu_file(app):
    els = soft(app.link, "ui.elements", prefix="menu.") or []
    return next((e for e in els if isinstance(e, dict) and e.get("id") == "menu.File" and e.get("rect")), None)

def free(app, where, wait=0.0):
    """A test build carries an old version number and so offers the newest release in a dialog. Under a dialog the app hides
    its panel windows and its menu bar is out of reach: wait `wait` seconds for one and close it with Escape."""
    end = time.time() + wait; closed = 0
    while closed < 8:
        if menu_file(app) is None:
            soft(app.link, "ui.key", key="Escape"); closed += 1; time.sleep(0.7); continue
        if time.time() >= end: break
        time.sleep(1.0)
    if closed: say(f"   {where}: something stood over the app; Escape sent {closed} times; the menu bar is in reach again: {menu_file(app) is not None}")
    return closed

def front(app, where):
    """The user works in the app: its main window is the one in front, as after a click on it."""
    try:
        ok = None
        if win.u32.GetForegroundWindow() != app.hwnd:
            # the system lets a program put a window in front only right after a key of the keyboard: Alt, as the usual way
            i = win.INPUT(); i.type = 1; i.ki.wVk = 0x12; win.u32.SendInput(1, ctypes.byref(i), ctypes.sizeof(win.INPUT))
            ok = win.u32.SetForegroundWindow(app.hwnd)
            i = win.INPUT(); i.type = 1; i.ki.wVk = 0x12; i.ki.dwFlags = 2; win.u32.SendInput(1, ctypes.byref(i), ctypes.sizeof(win.INPUT))
            time.sleep(1.2)
        inp = (soft(app.link, "ui.inspect") or {}).get("input")
        say(f"   {where}: the app's main window is in front: {win.u32.GetForegroundWindow() == app.hwnd} (asked: {ok}); the app says", json.dumps(inp)[:200])
    except Exception as e: say(f"   {where}: putting the app in front failed:", repr(e)[:200])

def seed(version, data):
    """No offer of a newer release in this trial (a test build carries an old version number): the note of an update
    check that just found nothing, as the app writes it, for the version of this build."""
    exe = glob.glob(f"{work}/app-{version}/**/*-editor.exe", recursive=True)[0].replace("\\", "/")
    m = re.search(r"editor-(\d+\.\d+\.\d+)-windows", exe)
    running = m.group(1) if m else version
    os.makedirs(data, exist_ok=True)
    with open(os.path.join(data, "update-check.json"), "w") as f: json.dump({"at": int(time.time()), "running": running}, f)
    say(f"   {version} is build {running}; its data folder says an update check just found nothing")

def settings(app, version, where, picture=None, measure=None):
    """Settings opened by its command and closed with Escape: how many Escapes it takes, and what the panel windows do."""
    free(app, f"before Settings ({where})")
    execute(app.link, "app.settings.general"); time.sleep(1.2)
    i = soft(app.link, "ui.inspect") or {}
    say(f"   Settings open ({where}): the menu bar is out of reach: {menu_file(app) is None}; the app says", json.dumps(i.get("input"))[:160], "| docking:", json.dumps((soft(app.link, "ui.docking") or {}).get("focused"))[:80])
    app.windows(f"windows while Settings is open ({where})")
    if measure: measure()
    if picture: screen(version, picture)
    n = 0
    while n < 4:
        soft(app.link, "ui.key", key="Escape"); n += 1; time.sleep(1.0)
        if menu_file(app) is not None: break
    closed = menu_file(app) is not None
    say(f"  {version} Settings ({where}): " + (f"closed after {n} Escape" if closed else f"STILL OPEN after {n} Escape"))
    time.sleep(0.6); app.windows(f"windows after Settings closed ({where})")
    return n if closed else None

def shot(app, what):
    """A screenshot through the app, which must be served also while nothing is presented."""
    try:
        r = app.link("ui.screenshot"); took = app.link.ms
        info = ", ".join(f"{k} {str(v)[:60]}" for k, v in r.items() if k not in ("png", "data", "image")) if isinstance(r, dict) else type(r).__name__
        say(f"   screenshot {what}: {info} | {len(json.dumps(r))} characters in {took:.0f} ms")
    except Exception as e:
        say(f"   screenshot {what}: FAILED {repr(e)[:300]}")

def one(version, n):
    say(f"==== {version}")
    seed(version, fresh(version, n))
    app = App(version, fresh(version, n))
    if not app.link: return
    seen = {}
    def keep(key, what, **kw):
        app.measure(what, **kw); seen[key] = app.last
    try:
        i = app.size(); ppp = i.get("pixelsPerPoint") or 1.0
        execute(app.link, "file.newProject", name="lag", force=True); time.sleep(1.5)
        free(app, "after the start", wait=20); front(app, "before the moves")
        ws = app.windows(); main = next((w for w in ws if w["hwnd"] == app.hwnd), None); L, T = (main["rect"][0], main["rect"][1]) if main else (100, 100)
        keep("docked", "every panel docked"); app.rest("every panel docked", 4)
        seen["esc_docked"] = settings(app, version, "every panel docked")
        execute(app.link, "window.floatPanel", panel="Program", rect=[(L + 60) / ppp, (T + 140) / ppp, 420, 300]); time.sleep(1.2)
        execute(app.link, "window.floatPanel", panel="Effects", rect=[(L + 560) / ppp, (T + 140) / ppp, 360, 300]); time.sleep(1.2)
        app.windows(); prog, fx = find(app, "Program"), find(app, "Effects")
        say("   the Program window:", prog and prog["title"], "| the Effects window:", fx and fx["title"])
        keep("both", "Program and Effects are windows of their own, both seen"); app.rest("Program and Effects are windows of their own", 4)
        free(app, "before the pictures"); front(app, "with both panel windows"); time.sleep(0.8); app.windows("windows before the first picture")
        screen(version, "1-both")
        seen["esc_floated"] = settings(app, version, "two panel windows, no menu used yet"); screen(version, "1b-after-first-settings")
        # what the app hides by itself: the panel windows a menu lies over, and every one under a dialog
        f = menu_file(app); at = (f["rect"][0] + f["rect"][2] / 2, f["rect"][1] + f["rect"][3] / 2) if f else (40.0, 14.0)
        say("   the File menu's title:", f and f.get("rect"), "| opening it:", soft(app.link, "ui.click", id="menu.File") if f else soft(app.link, "ui.click", x=at[0], y=at[1])); time.sleep(1.0)
        app.windows("windows while the File menu is open"); screen(version, "2-menu")
        keep("menu", "the File menu is open", moves=8, at=(int(at[0]) + 20, int(at[1]) + 40), step=(0, 5))
        # a submenu the pointer opened takes the first Escape, the menu the next
        for _ in range(3):
            soft(app.link, "ui.key", key="Escape"); time.sleep(0.4)
        time.sleep(0.6); app.windows("windows after Escape")
        keep("after_menu", "the menu is closed again", moves=8); app.windows("windows after the moves"); screen(version, "3-after-menu")
        seen["esc_after_menu"] = settings(app, version, "after the menu", picture="4-settings", measure=lambda: keep("settings", "Settings is open", moves=8))
        keep("after_settings", "Settings is closed again", moves=8); app.windows("windows after the moves"); screen(version, "5-after-settings")
        if prog and fx:
            hp, hf = prog["hwnd"], fx["hwnd"]
            state(app, "the Program window is hidden by the system", lambda: win.u32.ShowWindow(hp, 0), lambda: win.u32.ShowWindow(hp, 8))
            state(app, "the Effects window is hidden by the system", lambda: win.u32.ShowWindow(hf, 0), lambda: win.u32.ShowWindow(hf, 8))
            def hide_both(): win.u32.ShowWindow(hp, 0); win.u32.ShowWindow(hf, 0)
            def show_both(): win.u32.ShowWindow(hp, 8); win.u32.ShowWindow(hf, 8)
            state(app, "both windows are hidden by the system", hide_both, show_both)
            keep("again", "both windows shown again"); app.rest("both windows shown again", 3); screen(version, "6-shown-again")
            state(app, "the Program window is minimized by the system", lambda: win.u32.ShowWindow(hp, 6), lambda: win.u32.ShowWindow(hp, 9))
            state(app, "the Program window is moved off the screen", lambda: win.u32.SetWindowPos(hp, None, -6000, -6000, 0, 0, 0x15), lambda: win.u32.SetWindowPos(hp, None, prog["rect"][0], prog["rect"][1], 0, 0, 0x15))
        def minimize():
            win.u32.ShowWindow(app.hwnd, 6); time.sleep(1.0); shot(app, "while the main window is minimized")
        state(app, "the main window is minimized (the app hides its panel windows itself)", minimize, lambda: win.u32.ShowWindow(app.hwnd, 9), moves=4)
        front(app, "after the main window came back"); time.sleep(1.0)
        app.windows("windows at the end"); keep("end", "at the end, both windows seen", moves=8); screen(version, "7-end")
        shot(app, "at the end")
        say(f"  {version} frames drawn for the same moves: docked {seen.get('docked')}, both seen {seen.get('both')}, menu open {seen.get('menu')}, menu closed {seen.get('after_menu')}, Settings open {seen.get('settings')}, Settings closed {seen.get('after_settings')}, shown again {seen.get('again')}, at the end {seen.get('end')}")
        say(f"  {version} Escapes it took to close Settings: every panel docked {seen.get('esc_docked')}, two panel windows {seen.get('esc_floated')}, after the menu {seen.get('esc_after_menu')}")
        app.stats()
        s = soft(app.link, "perf.stats") or {}
        ui = s.get("ui") or {}
        say("   slow frames counted:", ui.get("slowFrames"), "| the last one:", str(ui.get("lastSlowFrame"))[:700])
    except Exception as e: say("stopped:", repr(e)[:400])
    app.stop()
    for f in sorted(glob.glob(app.data + "/Logs/*.log")):
        lines = open(f, encoding="utf-8", errors="replace").read().splitlines()
        slow = [l for l in lines if "slow frame" in l]; none = [l for l in lines if "took no frame" in l or "takes frames again" in l]; paint = [l for l in lines if "slow paint" in l]
        warn = [l for l in lines if (" WARN " in l or " ERROR " in l or "panicked" in l) and "slow frame" not in l and "took no frame" not in l and "takes frames again" not in l and "slow paint" not in l]
        print(f"===== {version} {os.path.basename(f)}: {len(lines)} lines, {len(slow)} of slow frames, {len(paint)} of slow paints, {len(none)} of windows that took no frame, {len(warn)} other warnings and errors")
        # what a user's log says about the machine: the lines of the start that are no warnings
        start = [l for l in lines if " WARN " not in l and " ERROR " not in l][:30]
        for l in start: print("    start:", l[:260])
        for l in slow[:4] + slow[-2:]: print("   ", l[:900])
        for l in paint[:8] + paint[-2:]: print("   ", l[:400])
        nums = [tuple(int(x) for x in m.groups()) for m in (re.search(r"took (\d+) ms: (\d+) ms setting its surface up, (\d+) ms until the surface gave a frame, (\d+) ms handing the drawing to the graphics card, (\d+) ms presenting", l) for l in paint) if m]
        if nums:
            mid = lambda k: sorted(n[k] for n in nums)[len(nums) // 2]
            print(f"    slow paints in the middle: {mid(0)} ms in all: surface set up {mid(1)} ms, until a frame {mid(2)} ms, handing over {mid(3)} ms, presenting {mid(4)} ms; the longest wait for a frame {max(n[2] for n in nums)} ms")
            who = {}
            for l in paint:
                m = re.search(r"the window of (.+?) took", l); who[m.group(1) if m else "?"] = who.get(m.group(1) if m else "?", 0) + 1
            print("    slow paints by window:", json.dumps(who)[:400])
        for l in none[:12]: print("   ", l[:400])
        seen_w = {}
        for l in warn:
            key = l[24:120]; seen_w[key] = seen_w.get(key, 0) + 1
            if seen_w[key] <= 1: print("   ", l[:300])

machine()
for n, version in enumerate(("0.21.14", "new")):
    try: one(version, n)
    except Exception as e: say(version, "stopped:", repr(e)[:400])
