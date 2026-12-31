"""What a Windows program is doing, seen from outside it: its windows, its threads' processor time, and where each
thread stands (the system call it waits in, the libraries on its stack)."""
import bisect, ctypes, struct, threading, time
from ctypes import wintypes as wt

k32 = ctypes.WinDLL("kernel32", use_last_error=True)
u32 = ctypes.WinDLL("user32", use_last_error=True)
psapi = ctypes.WinDLL("psapi", use_last_error=True)
H = ctypes.c_void_p
for f, res, args in (
    (k32.CreateToolhelp32Snapshot, H, [wt.DWORD, wt.DWORD]), (k32.OpenThread, H, [wt.DWORD, wt.BOOL, wt.DWORD]),
    (k32.CloseHandle, wt.BOOL, [H]), (k32.SuspendThread, wt.DWORD, [H]), (k32.ResumeThread, wt.DWORD, [H]),
    (k32.GetThreadContext, wt.BOOL, [H, H]), (k32.ReadProcessMemory, wt.BOOL, [H, H, H, ctypes.c_size_t, ctypes.POINTER(ctypes.c_size_t)]),
    (k32.GetThreadTimes, wt.BOOL, [H, H, H, H, H]), (k32.LocalFree, H, [H]),
    (psapi.EnumProcessModulesEx, wt.BOOL, [H, H, wt.DWORD, ctypes.POINTER(wt.DWORD), wt.DWORD]),
    (psapi.GetModuleInformation, wt.BOOL, [H, H, H, wt.DWORD]), (psapi.GetModuleFileNameExW, wt.DWORD, [H, H, wt.LPWSTR, wt.DWORD]),
    (u32.GetWindowThreadProcessId, wt.DWORD, [H, ctypes.POINTER(wt.DWORD)]), (u32.IsWindowVisible, wt.BOOL, [H]), (u32.IsIconic, wt.BOOL, [H]),
    (u32.GetWindowTextW, ctypes.c_int, [H, wt.LPWSTR, ctypes.c_int]), (u32.GetClassNameW, ctypes.c_int, [H, wt.LPWSTR, ctypes.c_int]),
    (u32.GetWindowRect, wt.BOOL, [H, ctypes.POINTER(wt.RECT)]), (u32.GetClientRect, wt.BOOL, [H, ctypes.POINTER(wt.RECT)]),
    (u32.ClientToScreen, wt.BOOL, [H, ctypes.POINTER(wt.POINT)]), (u32.GetWindow, H, [H, wt.UINT]), (u32.GetWindowLongPtrW, ctypes.c_ssize_t, [H, ctypes.c_int]),
    (u32.GetForegroundWindow, H, []), (u32.SetForegroundWindow, wt.BOOL, [H]), (u32.GetSystemMetrics, ctypes.c_int, [ctypes.c_int]),
    (u32.GetCursorPos, wt.BOOL, [ctypes.POINTER(wt.POINT)]),
    (u32.WindowFromPoint, H, [wt.POINT]), (u32.GetAncestor, H, [H, wt.UINT]), (u32.ShowWindow, wt.BOOL, [H, ctypes.c_int]),
    (u32.SetWindowPos, wt.BOOL, [H, H, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wt.UINT]),
    (u32.CreateWindowExW, H, [wt.DWORD, wt.LPCWSTR, wt.LPCWSTR, wt.DWORD, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, H, H, H, H]),
    (u32.DestroyWindow, wt.BOOL, [H]), (u32.PeekMessageW, wt.BOOL, [ctypes.POINTER(wt.MSG), H, wt.UINT, wt.UINT, wt.UINT]),
    (u32.TranslateMessage, wt.BOOL, [ctypes.POINTER(wt.MSG)]), (u32.DispatchMessageW, ctypes.c_ssize_t, [ctypes.POINTER(wt.MSG)]),
):
    f.restype, f.argtypes = res, args
dwm = ctypes.WinDLL("dwmapi", use_last_error=True)
dwm.DwmGetWindowAttribute.restype, dwm.DwmGetWindowAttribute.argtypes = ctypes.c_long, [H, wt.DWORD, H, wt.DWORD]

def cloaked(hwnd):
    """Not 0 while the system keeps the window from showing anywhere (2: it is on another desktop)."""
    v = wt.DWORD(0)
    return v.value if dwm.DwmGetWindowAttribute(hwnd, 14, ctypes.byref(v), 4) == 0 else -1

def top_at(x, y):
    """The top-level window the screen shows at this place."""
    h = u32.WindowFromPoint(wt.POINT(int(x), int(y)))
    return u32.GetAncestor(h, 2) if h else None

class IO_COUNTERS(ctypes.Structure):
    _fields_ = [(n, ctypes.c_ulonglong) for n in ("reads", "writes", "others", "read_bytes", "written_bytes", "other_bytes")]
k32.GetProcessIoCounters.restype, k32.GetProcessIoCounters.argtypes = wt.BOOL, [H, ctypes.POINTER(IO_COUNTERS)]

def io(process_handle):
    """How many reads, writes and other requests to files and devices the process has made so far."""
    c = IO_COUNTERS(); k32.GetProcessIoCounters(H(int(process_handle)), ctypes.byref(c)); return c.reads, c.writes, c.others

class Cover:
    """A window of this program over the whole screen, in front of everything, until `close`."""
    def __init__(self):
        self.ready, self.stop, self.hwnd = threading.Event(), threading.Event(), None
        self.t = threading.Thread(target=self.run, daemon=True); self.t.start(); self.ready.wait(5)
    def run(self):
        w, h = u32.GetSystemMetrics(0), u32.GetSystemMetrics(1)
        self.hwnd = u32.CreateWindowExW(0x8 | 0x80 | 0x08000000, "STATIC", "cover", 0x80000000 | 0x10000000, 0, 0, w, h, None, None, None, None)
        self.ready.set(); msg = wt.MSG()
        while not self.stop.is_set():
            while u32.PeekMessageW(ctypes.byref(msg), None, 0, 0, 1):
                u32.TranslateMessage(ctypes.byref(msg)); u32.DispatchMessageW(ctypes.byref(msg))
            time.sleep(0.01)
        if self.hwnd: u32.DestroyWindow(self.hwnd)
    def close(self):
        self.stop.set(); self.t.join(5)

try:
    k32.GetThreadDescription.restype, k32.GetThreadDescription.argtypes = ctypes.c_long, [H, ctypes.POINTER(H)]
except AttributeError:
    pass

class THREADENTRY32(ctypes.Structure):
    _fields_ = [("dwSize", wt.DWORD), ("cntUsage", wt.DWORD), ("th32ThreadID", wt.DWORD), ("th32OwnerProcessID", wt.DWORD), ("tpBasePri", wt.LONG), ("tpDeltaPri", wt.LONG), ("dwFlags", wt.DWORD)]
k32.Thread32First.argtypes = k32.Thread32Next.argtypes = [H, ctypes.POINTER(THREADENTRY32)]

def thread_ids(pid):
    snap = k32.CreateToolhelp32Snapshot(0x4, 0); out = []; e = THREADENTRY32(); e.dwSize = ctypes.sizeof(e)
    ok = k32.Thread32First(snap, ctypes.byref(e))
    while ok:
        if e.th32OwnerProcessID == pid: out.append(e.th32ThreadID)
        ok = k32.Thread32Next(snap, ctypes.byref(e))
    k32.CloseHandle(snap); return out

def windows(pid):
    """Every top-level window of the process: handle, title, class, shown, minimized, rect, owner, topmost, tool window."""
    out = []; order = [0]
    @ctypes.WINFUNCTYPE(wt.BOOL, H, wt.LPARAM)
    def each(hwnd, _):
        order[0] += 1
        owner = wt.DWORD(); u32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value != pid: return True
        t = ctypes.create_unicode_buffer(200); u32.GetWindowTextW(hwnd, t, 200)
        c = ctypes.create_unicode_buffer(200); u32.GetClassNameW(hwnd, c, 200)
        r = wt.RECT(); u32.GetWindowRect(hwnd, ctypes.byref(r)); ex = u32.GetWindowLongPtrW(hwnd, -20)
        out.append({"hwnd": hwnd, "title": t.value, "class": c.value, "shown": bool(u32.IsWindowVisible(hwnd)), "minimized": bool(u32.IsIconic(hwnd)),
                    "rect": (r.left, r.top, r.right, r.bottom), "owned": bool(u32.GetWindow(hwnd, 4)), "topmost": bool(ex & 0x8), "tool": bool(ex & 0x80), "cloaked": cloaked(hwnd), "order": order[0]})
        return True
    u32.EnumWindows(each, 0); return out

def app_windows(pid):
    """The windows the app draws in: not the helper windows of the system."""
    return [w for w in windows(pid) if w["rect"][2] - w["rect"][0] > 40 and w["rect"][3] - w["rect"][1] > 40 and not w["class"].startswith(("IME", "MSCTF", "CicMarshal", "Default IME"))]

def describe(ws):
    return "; ".join(f"{w['title'] or '(no title)'} [{'shown' if w['shown'] else 'HIDDEN'}{', minimized' if w['minimized'] else ''}{', topmost' if w['topmost'] else ''}{', tool' if w['tool'] else ''}{', owned' if w['owned'] else ''}{', CLOAKED ' + str(w['cloaked']) if w.get('cloaked') else ''}, place {w.get('order')} from the front] {w['rect'][2] - w['rect'][0]}x{w['rect'][3] - w['rect'][1]} at {w['rect'][0]},{w['rect'][1]}" for w in ws)

def main_window(pid):
    ws = [w for w in app_windows(pid) if w["shown"] and not w["owned"]] or app_windows(pid)
    return max(ws, key=lambda w: (w["rect"][2] - w["rect"][0]) * (w["rect"][3] - w["rect"][1]))["hwnd"] if ws else None

def client_origin(hwnd):
    p = wt.POINT(0, 0); u32.ClientToScreen(hwnd, ctypes.byref(p)); r = wt.RECT(); u32.GetClientRect(hwnd, ctypes.byref(r)); return p.x, p.y, r.right, r.bottom

class Exports:
    """The exported names of a library file, to name the place a thread stands at."""
    def __init__(self, path):
        self.rvas, self.names = [], []
        try:
            d = open(path, "rb").read(); pe = struct.unpack_from("<I", d, 0x3C)[0]; nsec = struct.unpack_from("<H", d, pe + 6)[0]; optsize = struct.unpack_from("<H", d, pe + 20)[0]
            opt = pe + 24; magic = struct.unpack_from("<H", d, opt)[0]; dirs = opt + (112 if magic == 0x20B else 96)
            erva, esize = struct.unpack_from("<II", d, dirs); secs = []
            for i in range(nsec):
                s = opt + optsize + 40 * i; vsize, va, rsize, raw = struct.unpack_from("<IIII", d, s + 8); secs.append((va, max(vsize, rsize), raw))
            def off(rva):
                for va, size, raw in secs:
                    if va <= rva < va + size: return rva - va + raw
                raise ValueError
            if not erva: return
            e = off(erva); nfun, nnames, afun, anames, aord = struct.unpack_from("<IIIII", d, e + 20)
            funs = struct.unpack_from(f"<{nfun}I", d, off(afun)); names = struct.unpack_from(f"<{nnames}I", d, off(anames)); ords = struct.unpack_from(f"<{nnames}H", d, off(aord))
            pairs = []
            for n, o in zip(names, ords):
                p = off(n); pairs.append((funs[o], d[p:d.index(b"\0", p)].decode("ascii", "replace")))
            pairs.sort(); self.rvas = [p[0] for p in pairs]; self.names = [p[1] for p in pairs]
        except Exception:
            pass
    def name(self, rva):
        i = bisect.bisect_right(self.rvas, rva) - 1
        return self.names[i] if i >= 0 and rva - self.rvas[i] < 0x200 else None

class Watch:
    """Samples the threads of one process."""
    def __init__(self, process_handle, pid):
        self.h, self.pid, self.exports, self.mods, self.bases = H(process_handle), pid, {}, [], []
        raw = ctypes.create_string_buffer(1232 + 32); self.ctx = (ctypes.addressof(raw) + 15) & ~15; self._raw = raw
        self.stack = ctypes.create_string_buffer(16384); self.handles = {}
    def modules(self):
        arr = (H * 2048)(); need = wt.DWORD()
        if not psapi.EnumProcessModulesEx(self.h, arr, ctypes.sizeof(arr), ctypes.byref(need), 3): return
        mods = []
        for i in range(min(2048, need.value // ctypes.sizeof(H))):
            info = (ctypes.c_void_p * 3)(); psapi.GetModuleInformation(self.h, arr[i], info, ctypes.sizeof(info))
            size = ctypes.c_uint32.from_address(ctypes.addressof(info) + ctypes.sizeof(H)).value
            path = ctypes.create_unicode_buffer(520); psapi.GetModuleFileNameExW(self.h, arr[i], path, 520)
            mods.append((arr[i] or 0, size, path.value))
        mods.sort(); self.mods = mods; self.bases = [m[0] for m in mods]
    def where(self, addr, named=True):
        i = bisect.bisect_right(self.bases, addr) - 1
        if i < 0 or addr >= self.mods[i][0] + self.mods[i][1]: return None
        base, _, path = self.mods[i]; short = path.replace("/", "\\").rsplit("\\", 1)[-1]
        if short.lower().endswith(".exe"): return "APP"
        if not named: return short
        if path not in self.exports: self.exports[path] = Exports(path)
        n = self.exports[path].name(addr - base); return f"{short}!{n}" if n else short
    def handle(self, tid):
        if tid not in self.handles: self.handles[tid] = k32.OpenThread(0x4A, False, tid)
        return self.handles[tid]
    def cpu(self, tid):
        h = self.handle(tid)
        if not h: return 0.0
        a = (ctypes.c_uint64 * 4)(); p = ctypes.addressof(a)
        if not k32.GetThreadTimes(h, p, p + 8, p + 16, p + 24): return 0.0
        return (a[2] + a[3]) / 1e7
    def name(self, tid):
        h = self.handle(tid); out = H()
        try:
            if h and k32.GetThreadDescription(h, ctypes.byref(out)) >= 0 and out.value:
                s = ctypes.wstring_at(out.value); k32.LocalFree(out); return s
        except Exception:
            pass
        return ""
    def stand(self, tid, deep):
        """Where the thread stands now: the named place, and (deep) the libraries its stack goes through."""
        h = self.handle(tid)
        if not h or k32.SuspendThread(h) == 0xFFFFFFFF: return None
        stack = b""
        try:
            ctypes.memset(self.ctx, 0, 1232); ctypes.c_uint32.from_address(self.ctx + 0x30).value = 0x100003
            if not k32.GetThreadContext(h, self.ctx): return None
            rip = ctypes.c_uint64.from_address(self.ctx + 0xF8).value; rsp = ctypes.c_uint64.from_address(self.ctx + 0x98).value
            if deep:
                got = ctypes.c_size_t(0)
                for size in (16384, 4096, 1024):
                    if k32.ReadProcessMemory(self.h, rsp, self.stack, size, ctypes.byref(got)) and got.value: break
                stack = self.stack.raw[: got.value & ~7]
        finally:
            k32.ResumeThread(h)
        top = self.where(rip) or "?"; chain = []
        for (v,) in struct.iter_unpack("<Q", stack):
            if v < 0x10000: continue
            m = self.where(v, named=False)
            if m and (not chain or chain[-1] != m): chain.append(m)
            if len(chain) >= 9: break
        return top, " < ".join(chain)
    def close(self):
        for h in self.handles.values():
            if h: k32.CloseHandle(h)
        self.handles = {}

def watch(w, main_tid, stop, out, every=0.02):
    """Runs in a thread of its own until `stop` is set; fills `out`."""
    w.modules(); tids = thread_ids(w.pid); before = {t: w.cpu(t) for t in tids}; t0 = time.perf_counter()
    tops, chains, others, n = {}, {}, {}, 0
    while not stop.is_set():
        s = w.stand(main_tid, True)
        if s:
            tops[s[0]] = tops.get(s[0], 0) + 1; chains[s[1]] = chains.get(s[1], 0) + 1
        n += 1
        if n % 5 == 0:
            for t in tids:
                if t == main_tid: continue
                s = w.stand(t, False)
                if s: others.setdefault(t, {}); others[t][s[0]] = others[t].get(s[0], 0) + 1
        time.sleep(every)
    took = time.perf_counter() - t0; after = {t: w.cpu(t) for t in thread_ids(w.pid)}
    out.update(took=took, n=n, tops=tops, chains=chains, others=others, cpu={t: after[t] - before.get(t, 0.0) for t in after}, names={t: w.name(t) for t in after}, main=main_tid)

def report(out, say, label):
    if not out.get("n"): say(f"    ({label}: nothing sampled)"); return
    took, cpu, main = out["took"], out["cpu"], out["main"]; total = sum(cpu.values())
    say(f"    {label}: {took:.1f} s watched; the program used {total:.1f} s of processor time ({total / took * 100:.0f} % of one core): its window thread {cpu.get(main, 0):.2f} s, the others {total - cpu.get(main, 0):.2f} s")
    seen = sum(out["tops"].values()) or 1
    say("      the window thread stood at: " + "; ".join(f"{k} {v * 100 // seen} %" for k, v in sorted(out["tops"].items(), key=lambda kv: -kv[1])[:7]))
    say("      its stack went through: " + " | ".join(f"[{v * 100 // seen} %] {k}" for k, v in sorted(out["chains"].items(), key=lambda kv: -kv[1])[:5]))
    busy = sorted(((c, t) for t, c in cpu.items() if t != main and c > 0.03 * took), reverse=True)[:8]
    for c, t in busy:
        o = out["others"].get(t, {}); k = sum(o.values()) or 1
        say(f"      thread {out['names'].get(t) or t}: {c:.2f} s; stood at " + "; ".join(f"{a} {b * 100 // k} %" for a, b in sorted(o.items(), key=lambda kv: -kv[1])[:4]))

class MOUSEINPUT(ctypes.Structure):
    _fields_ = [("dx", wt.LONG), ("dy", wt.LONG), ("mouseData", wt.DWORD), ("dwFlags", wt.DWORD), ("time", wt.DWORD), ("dwExtraInfo", ctypes.c_size_t)]
class KEYBDINPUT(ctypes.Structure):
    _fields_ = [("wVk", wt.WORD), ("wScan", wt.WORD), ("dwFlags", wt.DWORD), ("time", wt.DWORD), ("dwExtraInfo", ctypes.c_size_t)]
class INPUT(ctypes.Structure):
    class _U(ctypes.Union):
        _fields_ = [("mi", MOUSEINPUT), ("ki", KEYBDINPUT), ("pad", ctypes.c_byte * 32)]
    _anonymous_ = ("u",); _fields_ = [("type", wt.DWORD), ("u", _U)]
u32.SendInput.restype, u32.SendInput.argtypes = wt.UINT, [wt.UINT, ctypes.POINTER(INPUT), ctypes.c_int]

def hand(flags, x=None, y=None):
    """One event of the real mouse, as the system gets it from a hand: 0x2 press, 0x4 release, with x and y a move."""
    i = INPUT(); i.type = 0
    if x is not None:
        vx, vy, vw, vh = (u32.GetSystemMetrics(m) for m in (76, 77, 78, 79))
        i.mi.dx = int((x - vx) * 65535 / max(1, vw - 1)); i.mi.dy = int((y - vy) * 65535 / max(1, vh - 1)); flags |= 0x1 | 0x8000 | 0x4000
    i.mi.dwFlags = flags
    return u32.SendInput(1, ctypes.byref(i), ctypes.sizeof(INPUT))

def pointer():
    p = wt.POINT(); u32.GetCursorPos(ctypes.byref(p)); return p.x, p.y

def keys(*vks):
    """The keys of the real keyboard pressed one after the other and let go in reverse, as a hand does a shortcut."""
    sent = 0
    for vk, flags in [(vk, 0) for vk in vks] + [(vk, 2) for vk in reversed(vks)]:
        i = INPUT(); i.type = 1; i.ki.wVk = vk; i.ki.dwFlags = flags | (1 if vk == 0x5B else 0)
        sent += u32.SendInput(1, ctypes.byref(i), ctypes.sizeof(INPUT)); time.sleep(0.05)
    return sent
