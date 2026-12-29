#!/usr/bin/env python3
"""Drives the real Hackbook program through WebKitWebDriver, each scenario on its own virtual screen.

  python3 app/tests/drive.py [happy erase ...] [--jobs 3] [--out folder] [--binary path] [--wayland]

Needs Xvfb and WebKitWebDriver. With --wayland it uses a private GNOME Shell without a screen instead of Xvfb.
That window gets no keyboard focus, so leave out --wayland for the keyboard and erase scenarios. Prints one line per check and exits with 1 if one fails."""
import argparse, base64, json, os, plistlib, shutil, signal, socket, subprocess, sys, tempfile, threading, time, traceback
import urllib.error, urllib.parse, urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import made_up_mac
import made_up_pc

BINARY = Path(__file__).resolve().parent.parent / "target/debug/hackbook"
DOWNLOADS = BINARY.parent.parent / "test-downloads"
ELEMENT = "element-6066-11e4-a52e-4f735466cecf"
KEYS = {"Return": "\ue006", "Escape": "\ue00c", "Tab": "\ue004", "Left": "\ue012", "Up": "\ue013", "Right": "\ue014", "Down": "\ue015",
        "F5": "\ue035", "Delete": "\ue017", "Shift": "\ue008", "Ctrl": "\ue009", "Alt": "\ue00a"}
HTTP = urllib.request.build_opener(urllib.request.ProxyHandler({}))
PRINT, LIVE = threading.Lock(), []
WAYLAND = False

# Helpers for every script sent to the page.
TOOLS = r"""
const $ = (css) => document.querySelector(css), $$ = (css) => [...document.querySelectorAll(css)];
const plain = (t) => t.replace(/\s+/g, " ").replace(/\u2026/g, "...").replace(/[\u201c\u201d]/g, '"').replace(/\u2019/g, "'").trim();
// A closed <details> keeps the boxes of its text, so checkVisibility has to look too.
const seen = (n) => n.getClientRects().length > 0 && n.checkVisibility() && getComputedStyle(n).visibility !== "hidden";
const sheet = () => $("#sheet.open .panel"), text = (css) => plain($(css)?.textContent ?? "");
const label = (n) => plain(n.textContent) || n.getAttribute("aria-label") || "";
const buttons = (t) => [...(sheet() ?? document).querySelectorAll("button")].filter((b) => seen(b) && label(b) === t);
const on = (t) => buttons(t).some((b) => !b.disabled), off = (t) => buttons(t).length > 0 && !on(t);
"""


class Problem(Exception):
    pass


def alive(group):
    """Is anything in a process group that we started still running? Ended ones that wait to be collected do not count."""
    for stat in Path("/proc").glob("[0-9]*/stat"):
        try:
            state, _, pgid = stat.read_text().rsplit(")", 1)[1].split()[:3]
        except (OSError, ValueError):
            continue
        if int(pgid) == group and state != "Z":
            return True
    return False


class App:
    def __init__(self, name, out, binary=BINARY, shell=True, pc=None):
        """`pc` writes a made-up system into a folder for the real check. Without it the demo starts, and "/" is this computer."""
        self.name, self.out, self.results, self.shots = name, Path(out), [], 0
        self.procs, self.session, self.closed, self.answered = [], None, False, 0
        self.home = Path(tempfile.mkdtemp(prefix=f"hackbook-{name}-"))
        LIVE.append(self)
        self.pc = {"HACKBOOK_DEMO": "ready"}
        if pc:
            (self.home / "system").mkdir()
            self.pc = {"HACKBOOK_DEMO": "", "HACKBOOK_ROOT": pc if pc == "/" else str(pc(self.home / "system"))}
        if name in STICKS:  # sticks and an Apple that are only folders. The real drives of this computer are never asked.
            (self.home / "sticks").mkdir()
            (self.home / "apple").mkdir()
            (self.home / "apple/BaseSystem.dmg").write_bytes(bytes(range(251)) * 60000)
            self.pc |= {"HACKBOOK_APPLE": str(self.home / "apple"), "HACKBOOK_APPLE_PAUSE": "40" if name == "real-stick" else "2"}
            if name != "real-by-hand":
                self.plug()
                self.pc["HACKBOOK_STICKS"] = str(self.home / "sticks/sticks.json")
        if name in DRIVES:  # the drives that can have logs are only folders too
            self.pc["HACKBOOK_DRIVES"] = os.pathsep.join(str(self.home / place) for place in DRIVES[name])
        if name == "real-settings":  # there is a newer Hackbook. Test builds never ask GitHub.
            self.pc["HACKBOOK_NEWER"] = "99.0.0"
        if name in MACS:  # macOS runs here. Its programs are only a list of answers.
            made_up_mac.write(self.home / "mac.json", **MACS[name])
            self.pc |= {"HACKBOOK_DEMO": "", "HACKBOOK_MAC": str(self.home / "mac.json")}
        if name == "real-bios":  # a folder stands in for the restart. Without it nothing can be restarted at all.
            (self.home / "bios").mkdir()
            self.pc["HACKBOOK_BIOS"] = str(self.home / "bios")
        if name in EDITS:  # a text file stands in for the person in a file dialog
            self.pc["HACKBOOK_PICK"] = str(self.home / "pick.txt")
        self.pc["HACKBOOK_BROWSER"] = str(self.home / "browser.txt")  # what would open in the browser is only written down
        self.binary, self.shell = binary, shell
        try:
            self.start(binary, shell)
        except BaseException:
            self.close()
            raise

    def again(self, first=None):
        """Closes the program and starts it again, with everything that it has saved. After a finished stick it asks
        about macOS first, and `first` = "welcome" goes past that."""
        self.stop()
        self.start(self.binary, self.shell)
        if first and self.page() == "return":
            self.click("#toolbar [aria-label=Back]")
            self.on(first)

    def plug(self, *sticks):
        """What is plugged in: (folder, name, GB, number, more). Another number means that it was taken out and put back in."""
        words = [{"folder": folder, "name": title, "sizeBytes": gb * 10**9, "pluggedIn": number, **more} for folder, title, gb, number, more in sticks]
        new = self.home / "sticks/new.json"
        new.write_text(json.dumps({"sticks": words}))
        new.rename(self.home / "sticks/sticks.json")

    def spawn(self, args, env, **more):
        self.procs.append(subprocess.Popen(args, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True, **more))

    def start(self, binary, shell):
        """`shell` = False does not wait for the interface, for a program without one."""
        env = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "WEBKIT_DISABLE_COMPOSITING_MODE", "GTK_THEME", "XAUTHORITY")}
        # Without a message bus no file dialog or second instance can reach the real desktop. Tauri's variables allow automation.
        env |= {"GDK_BACKEND": "x11", "DBUS_SESSION_BUS_ADDRESS": "disabled:", "NO_AT_BRIDGE": "1", "GSETTINGS_BACKEND": "memory", "HOME": str(self.home),
                "TAURI_AUTOMATION": "true", "TAURI_WEBVIEW_AUTOMATION": "true"} | self.pc
        for var in ("DATA_HOME", "CONFIG_HOME", "CACHE_HOME", "STATE_HOME", "RUNTIME_DIR"):
            (self.home / var).mkdir(mode=0o700, exist_ok=True)
            env[f"XDG_{var}"] = str(self.home / var)
        if self.name == "real-build":  # its downloads stay, so that every run after the first works offline
            DOWNLOADS.mkdir(parents=True, exist_ok=True)
            env["XDG_CACHE_HOME"] = str(DOWNLOADS)
        elif self.name in OFFLINE and DOWNLOADS.exists() and not (self.home / "CACHE_HOME/hackbook").exists():
            # The same downloads, but no macOS from the last run.
            shutil.copytree(DOWNLOADS / "hackbook", self.home / "CACHE_HOME/hackbook", ignore=shutil.ignore_patterns("temporary"))
        self.env = env
        if WAYLAND:
            env |= {"GDK_BACKEND": "wayland", "WAYLAND_DISPLAY": "hackbook-test"}
            env.pop("DISPLAY", None)
            shell_env = env | {"GSETTINGS_BACKEND": "memory"}
            shell_env.pop("DBUS_SESSION_BUS_ADDRESS")
            shell_env.pop("WAYLAND_DISPLAY")
            self.spawn(["dbus-run-session", "--", "gnome-shell", "--headless", "--no-x11", "--virtual-monitor", "1500x950", "--wayland-display", "hackbook-test"], shell_env)
            self.until((self.home / "RUNTIME_DIR/hackbook-test").exists, 20, "GNOME Shell")
            time.sleep(3)
        else:
            self.screen(env)
        self.drive(env, binary, shell)

    def screen(self, env):
        r, w = os.pipe()  # Xvfb picks a free display and writes its number here
        self.spawn(["/usr/bin/Xvfb", "-displayfd", str(w), "-screen", "0", "1400x900x24", "-nolisten", "tcp", "-noreset"], env, pass_fds=(w,))
        os.close(w)
        with os.fdopen(r) as pipe:
            env["DISPLAY"] = ":" + pipe.readline().strip()
        if env["DISPLAY"] == ":":
            raise Problem("Xvfb did not start")

    def drive(self, env, binary, shell):
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        self.url = f"http://127.0.0.1:{port}"
        self.spawn(["/usr/bin/WebKitWebDriver", f"--port={port}"], env)
        self.until(lambda: self.http("GET", "/status")["ready"], 10, "WebKitWebDriver")
        want = {"webkitgtk:browserOptions": {"binary": str(binary), "args": []}}
        self.session = self.http("POST", "/session", {"capabilities": {"alwaysMatch": want}})["sessionId"]
        self.js("""window.__errors = [];
            addEventListener("error", (e) => window.__errors.push(e.message || `not loaded: ${e.target.src || e.target.href}`), true);
            addEventListener("securitypolicyviolation", (e) => window.__errors.push(`blocked by the content policy: ${e.violatedDirective} ${e.blockedURI}`));
            addEventListener("unhandledrejection", (e) => window.__errors.push(`rejected: ${e.reason?.message ?? e.reason}`));""")
        if not shell:
            return
        try:
            self.wait("document.documentElement.dataset.page && $('#page .in')", 8)
        except Problem:  # errors while loading came before our listeners, so ask for the module again
            raise Problem("the interface did not start: " + self.js("return import('/js/app.js').then(() => 'app.js loads, but there is no page or no data-page', String)")) from None
        self.settle()

    def close(self):
        self.closed = True
        self.stop()
        shutil.rmtree(self.home, ignore_errors=True)

    def kill(self):
        """The program ends in the middle, as after a power cut. Only the one that this test has started."""
        for stat in Path("/proc").glob("[0-9]*/stat"):
            try:
                mine = Path(os.readlink(stat.parent / "exe")) == Path(self.binary).resolve() and f"HOME={self.home}".encode() in (stat.parent / "environ").read_bytes().split(b"\0")
            except OSError:
                continue
            if mine:
                os.kill(int(stat.parent.name), signal.SIGKILL)
        self.stop()

    def stop(self):
        """Ends the session and stops the driver's and the screen's process groups, nothing else."""
        try:
            if self.session:
                self.cmd("DELETE", "")
        except (Problem, OSError):
            pass
        for p in reversed(self.procs):
            for sig in (signal.SIGTERM, signal.SIGKILL):
                end = time.time() + 3
                if alive(p.pid):
                    os.killpg(p.pid, sig)
                while alive(p.pid) and time.time() < end:
                    time.sleep(.03)
            p.wait()
        self.procs, self.session = [], None

    # ---------------------------------------------------------------- WebDriver
    def http(self, method, path, body=None):
        data = json.dumps(body or {}).encode() if method == "POST" else None
        try:
            with HTTP.open(urllib.request.Request(self.url + path, data, {"Content-Type": "application/json"}, method=method), timeout=40) as r:
                return json.load(r)["value"]
        except urllib.error.HTTPError as e:
            raise Problem(f"{method} {path}: {e.read().decode(errors='replace')[:400]}") from None

    def cmd(self, method, path, body=None):
        return self.http(method, f"/session/{self.session}{path}", body)

    def js(self, script, *args):
        """Runs a function body in the page. A returned promise is awaited."""
        return self.cmd("POST", "/execute/sync", {"script": TOOLS + script, "args": args})

    def until(self, test, seconds, what):
        end, last = time.time() + seconds, ""
        while not self.closed:
            try:
                if value := test():
                    return value
            except (Problem, OSError) as e:
                last = f" ({e})"
            if time.time() > end:
                raise Problem(f"waited {seconds} s for: {what}{last}")
            time.sleep(.05)
        raise Problem("the program was closed")

    def wait(self, condition, seconds=5):
        return self.until(lambda: self.js(f"return ({condition})"), seconds, condition)

    def settle(self):
        """Waits for animations that end, so clicks and pictures are exact."""
        self.js("""const ends = document.getAnimations().filter((a) => a.playState === "running" && a.effect.getComputedTiming().endTime !== Infinity);
            return Promise.race([Promise.allSettled(ends.map((a) => a.finished)), new Promise((r) => setTimeout(r, 1500))]).then(() => 1);""")

    def find(self, css):
        return self.cmd("POST", "/element", {"using": "css selector", "value": css})

    def click(self, target):
        """`target` is a CSS selector or an element from js() or find()."""
        self.settle()
        if self.js("return !!sheet()"):
            self.cmd("POST", f"/element/{(self.find(target) if isinstance(target, str) else target)[ELEMENT]}/click")
            self.answered = time.time()
            return
        else:
            time.sleep(max(0, .4 - time.time() + self.answered))  # the page ignores the second click of a double click
        self.cmd("POST", f"/element/{(self.find(target) if isinstance(target, str) else target)[ELEMENT]}/click")

    def press(self, name, then=None, seconds=4):
        """Clicks the enabled button with this text, in the open sheet if there is one. `then` is the page it leads to, or "sheet"."""
        press = lambda: self.click(self.until(lambda: self.js("return buttons(arguments[0]).find((b) => !b.disabled)", name), seconds, name))
        try:
            try:
                press()
            except Problem as e:
                if "stale element" not in str(e):
                    raise
                press()  # the bar was drawn again before the click, so nothing was pressed yet
        except Problem as e:
            raise Problem(f"could not press \"{name}\" on {self.page()}: {e}. Buttons: {self.js('return $$(`button`).filter(seen).map((b) => label(b) + (b.disabled ? ` (off)` : ``))')}") from None
        if then:
            self.sheet() if then == "sheet" else self.on(then)

    def back(self, then):
        """The Back button at the bottom, not the arrow in the toolbar."""
        self.click("#foot button:first-of-type")
        self.on(then)

    def pick(self, words):
        """Clicks the label (a row, card or tick box) that contains these words."""
        self.click(self.until(lambda: self.js("return [...(sheet() ?? document).querySelectorAll('label')].find((l) => seen(l) && plain(l.textContent).includes(arguments[0]))", words), 2, f"a choice with {words}"))

    def type(self, css, text, clear=False):
        if clear:
            self.js("$(arguments[0]).focus(); $(arguments[0]).select()", css)
            self.key("Delete")
        self.cmd("POST", f"/element/{self.find(css)[ELEMENT]}/value", {"text": text})

    def key(self, name, *mods, pause=.05):
        codes = [KEYS.get(k, k) for k in (*mods, name)]
        steps = [{"type": "keyDown", "value": c} for c in codes] + [{"type": "keyUp", "value": c} for c in reversed(codes)]
        self.cmd("POST", "/actions", {"actions": [{"type": "key", "id": "keyboard", "actions": steps}]})
        self.cmd("DELETE", "/actions")
        time.sleep(pause)

    def shot(self, name):
        self.settle()
        self.shots += 1
        self.out.mkdir(parents=True, exist_ok=True)
        (self.out / f"{self.name}-{self.shots:02} {name}.png").write_bytes(base64.b64decode(self.cmd("GET", "/screenshot")))

    def size(self, width, height):
        self.cmd("POST", "/window/rect", {"width": width, "height": height})
        self.wait(f"innerWidth === {width} && innerHeight === {height}")
        self.settle()

    # ---------------------------------------------------------------- the interface
    def page(self):
        return self.js("return document.documentElement.dataset.page ?? null")

    def errors(self):
        return self.js("return window.__errors ?? ['the page was loaded again']")

    def on(self, page):
        self.until(lambda: self.page() == page, 4, f"page {page}")
        began = time.time()
        self.wait("!$('.cols:empty')")  # the text of the guide comes a moment later
        self.settle()
        time.sleep(max(0, .4 - time.time() + began))  # a new page ignores the second click of a double click

    def sheet(self, title=""):
        """Waits for a sheet with these words in its title."""
        self.until(lambda: self.js("return !!sheet() && text('.panel h2').includes(arguments[0])", title), 4, f"sheet {title}")
        self.settle()
        time.sleep(.4)  # a new sheet ignores the second click of a double click

    def check(self, what, ok, detail="", shot=None):
        self.results.append(bool(ok))
        with PRINT:
            print(f"{'ok  ' if ok else 'FAIL'} {self.name}: {what}" + ("" if ok or detail == "" else f"  [{detail}]"), flush=True)
        if shot:
            self.shot(shot)

    def expect(self, what, condition, shot=None):
        """A check written in JavaScript. A failure shows what is on screen."""
        ok = self.js(f"return !!({condition})")
        self.check(what, ok, "" if ok else f"{self.page()}: " + self.js("return sheet() ? text('.panel') : text('#page')"), shot)


# ---------------------------------------------------------------- the way through the program
def result(a):
    a.wait("$('.parts.done') && $('.check .note')", 12)
    a.settle()


def walk(a, goal, look=lambda name: None):
    """Goes on from the current page to `goal` the usual way. `look` is called for every page and stage."""
    while (page := a.page()) != goal or page == "welcome":
        look({"check": "result"}.get(page, page))
        if page == "welcome":
            a.press("Check This PC", "check")
            look("checking")
            result(a)
            continue
        if page in ("build", "write"):
            a.wait("on('Continue')", 16)
            look(page + " finished")
        elif page in ("terms", "key"):
            a.pick("I understand" if page == "terms" else "I have saved my key")
        if page == "usb":
            if not a.js("return !!$('.stick :checked')"):
                a.pick("Kingston")
            a.press("Make USB Stick...", "sheet")
            look("confirm")
        a.press("Erase and Create" if page == "usb" else "Continue")
        a.until(lambda: a.page() != page, 4, f"the page after {page}")
        a.on(a.page())
    look(goal)


def use_sample(a, words):
    """Picks another made-up PC in the Settings sheet and waits for its result."""
    walk(a, "check")
    a.press("Settings", "sheet")
    a.pick(words)
    a.press("Done")
    a.wait("!sheet() && !$('.parts.done')")
    result(a)


# ---------------------------------------------------------------- scenarios
EXPECT = {
    "checking": ("Continue is off while checking", "off('Continue')"),
    "result": ("the result says yes", "text('.head h2') === 'This PC can run macOS'"),
    "terms": ("Continue is off before the tick", "off('Continue')"),
    "choose": ("Sequoia and the empty drive are suggested", "$$('#page :checked').map((i) => i.value).join() === 'sequoia,crucial'"),
    "build": ("Continue is off while building", "off('Continue')"),
    "usb": ("no stick is chosen for the person", "$$('.stick').length === 2 && !$('.stick :checked') && off('Make USB Stick...')"),
    "confirm": ("the question names the stick and its size", "text('.panel h2') === 'Erase \"Kingston DataTraveler\", 64 GB?' && /This stick is empty/.test(text('.panel'))"),
    "write": ("Continue is off while writing", "off('Continue')"),
    "key": ("Continue is off before an answer about the key", "off('Continue')"),
    "install": ("the guide names the drive to erase", "text('.steps').includes('Erase Crucial MX500, 500 GB')"),
}


def happy(a):
    def look(name):
        if name in EXPECT:
            a.expect(*EXPECT[name])
        time.sleep({"build": 5, "write": 2.5}.get(name, 0))
        a.shot(name)

    walk(a, "after", look)
    a.press("Restart into the BIOS...", "sheet")
    a.expect("a sheet asks before the restart", "/restart/i.test(text('.panel h2')) && on('Restart')", "restart sheet")
    a.press("Restart")
    a.sheet("demo ends")
    a.expect("the demo ends with its own sheet", "on('Start Again')", "demo end sheet")
    a.press("Start Again", "welcome")


FIELD = "#sheet.open input[type=text]"


def confirm(a, word="ERASE"):
    """Ticks the box and types the word in the open sheet."""
    a.click(".saved")
    a.type(FIELD, word, clear=True)


def erase(a):
    walk(a, "usb")
    a.pick("SanDisk Ultra")
    a.press("Make USB Stick...", "sheet")
    a.expect("the sheet names files, says what is lost, and Erase and Create is off", "/Holiday.jpg.*and 211 more/.test(text('.holds')) && /permanently deleted/.test(text('.panel')) && off('Erase and Create')", "erase sheet")
    a.expect("Cancel is the button of the Return key", "text('.panel .btn.primary') === 'Cancel'")
    a.type(FIELD, "ERASE")
    time.sleep(2.2)
    a.expect("without the tick the word is not enough", "off('Erase and Create')")
    a.click(".saved")
    for word in ("ERAS", "ERASE IT", "erase", "ERASE"):
        right = word.upper() == "ERASE"
        a.type(FIELD, word, clear=True)
        time.sleep(.3)  # Rust answers whether the word is right
        a.expect(f"{word} {'turns the button on' if right else 'keeps the button off'}", f"$('{FIELD}').value === '{word}' && {'on' if right else 'off'}('Erase and Create')")
        a.key("Return", pause=.5)
        a.check(f"Return after {word} does not erase", a.page() == "usb" and a.js("return !!sheet()"), a.page())
    a.js("buttons('Erase and Create')[0].focus()")
    a.key("Return", pause=.5)
    a.check("Return on the button itself does not erase", a.page() == "usb" and a.js("return !!sheet()"), a.page())
    a.shot("ready to erase")
    a.key("Escape", pause=.5)
    a.expect("Escape closes the sheet and nothing is written", "!sheet() && document.documentElement.dataset.page === 'usb' && on('Make USB Stick...')")
    a.press("Make USB Stick...", "sheet")
    a.expect("everything must be confirmed again", f"$('{FIELD}').value === '' && !$('.saved input').checked && off('Erase and Create')")
    a.js("""$(".saved input").click(); const f = arguments[0]; $(f).value = "ERASE"; $(f).dispatchEvent(new Event("input", { bubbles: true }));""", FIELD)
    time.sleep(.5)
    a.expect("a quick answer does not turn the button on at once", "off('Erase and Create')")
    a.press("Erase and Create", "write")
    a.expect("the right stick is written", "text('.caption').includes('SanDisk Ultra')", "writing")
    walk(a, "key")


def blocked(a):
    use_sample(a, "Not supported")
    a.expect("the result says no", "text('.head h2').includes(\"can't use this graphics card\")", "blocked")
    a.expect("there is no Continue", "buttons('Continue').length === 0")
    a.expect("the graphics card is explained", "text('.check .note').includes('A different card would fix this')")
    a.expect("later steps are off", "((b) => b.length === 6 && b.every((x) => x.disabled))($$('#sidebar button').filter((b) => /Choose|Build|USB|Install|Guide/.test(b.textContent)))")
    a.check("the page fits", not (bad := a.js(LAYOUT)), "; ".join(bad))
    a.key("Return", pause=.5)
    a.check("Return does not lead on", a.page() == "check", a.page())


def onechange(a):
    use_sample(a, "One change")
    a.expect("the result says after one change", "text('.head h2').includes('after one change')", "one change")
    a.check("the result page fits", not (bad := a.js(LAYOUT)), "; ".join(bad))
    a.expect("the note warns, with the caution sign", "$('.check .note path[fill=\"#f08a00\"]') && text('.check .note').includes('Back up your files first')")
    walk(a, "settings")
    a.expect("the guide has a SATA mode row", "$$('.steps .row').some((r) => /SATA mode.*AHCI/.test(plain(r.textContent)))", "sata row")
    a.check("the longer settings page fits", not (bad := a.js(LAYOUT)), "; ".join(bad))


WORKS = {title: i for i, title in enumerate(("Picture", "Sound", "Wi-Fi and Bluetooth", "USB sockets", "Sleep", "Apple Account", "Start without the stick"), 1)}
ROWS = "$$('.checks .row').map((r) => plain((r.querySelector('.answer') ?? r.querySelector('.btn')).textContent))"
INSTALL = "$('#sidebar [data-do=\"step 4\"]')"


def works(a, title, yes, then="works"):
    """Answers one question of the list."""
    a.click(f".checks .row:nth-child({WORKS[title]})")
    a.sheet()
    if yes:
        a.press("Yes, It Works")
    else:
        a.click(".panel .buttons .btn:nth-of-type(2)")
    a.on(then)


def start_list(a, stays=False):
    """The PC tries its drive once, then every time, then not any more. The picture shows what it starts."""
    buttons = "$$('.side .told button').map((b) => b.textContent).join()"
    order = "$$('.turn-on .row').map((r) => r.querySelector('b').textContent + (r.querySelector('.when')?.textContent ?? '')).join()"
    a.expect("first the PC only tries it once", f"{buttons} === 'Try Once...' && $$('.steps-here .num').length === 2 && $$('.turn-on .row').length === 2 && /^(Windows|Ubuntu|Linux)( and Windows)?,macOS$/.test({order})")
    fits_window(a, "start list")
    a.press("Try Once...", "sheet")
    a.expect("it says what changes and what stays", "/one more entry in its start list/.test(text('.panel')) && /(Windows|Ubuntu|Linux) stays as it is/.test(text('.panel')) && /turn the PC off and on/.test(text('.panel'))")
    fits_window(a, "try once", ("usual",))
    a.press("Cancel")
    a.expect("no changes nothing", f"!sheet() && {buttons} === 'Try Once...'")
    a.press("Try Once...", "sheet")
    a.press("Try Once")
    a.sheet("Ready for one try")
    a.expect("it says what to do now", "$$('.panel .lines .num').length === 3 && /Take out the USB stick/.test(text('.panel'))")
    fits_window(a, "ready for one try", ("usual",))
    a.press("OK")
    a.wait(f"!sheet() && {buttons} === 'Every Time...,Try Again...,Take Out...'")
    a.expect("the page asks how it went", f"text('.head h2') === 'Did macOS start?' && /^macOSOnce,(Windows|Ubuntu|Linux)$/.test({order}) && /Add Boot Option/.test(text('.side .note'))")
    fits_window(a, "tried once")
    a.press("Every Time...", "sheet")
    fits_window(a, "every time", ("usual",))
    a.press("Every Time")
    a.wait(f"!sheet() && {buttons} === 'Put First...,Take Out...'")
    a.expect("the menu comes first now", f"/any more/.test(text('.head h2')) && /^Start menuFirst,macOS,(Windows|Ubuntu|Linux)/.test({order}) && text('#foot .primary') === 'It Works Now' && $$('.side .told .primary').length === 0")
    fits_window(a, "no stick needed")
    if stays:
        return
    a.press("Take Out...", "sheet")
    fits_window(a, "take out", ("usual",))
    a.press("Take Out")
    a.wait(f"!sheet() && {buttons} === 'Try Once...'")
    a.expect("all is as before", f"/^(Windows|Ubuntu|Linux)( and Windows)?,macOS$/.test({order})")


def after_installing(a):
    """The list of what works in macOS, one question after the other."""
    a.press("Check This PC", "check")
    result(a)
    a.expect("the last step is closed before there is a stick", "$('#sidebar [data-do=\"step 5\"]').disabled")
    walk(a, "settings")
    a.press("After Installing", "works")
    a.expect("nothing is tried yet", f"{ROWS}.every((t) => t === 'Not tried') && $$('.turns path').length === 7 && !$('.turns .good') && /0 of 7 work/.test(text('.stage .caption')) && /7 not tried yet/.test(text('.stage .caption'))")
    a.expect("Install has no tick before macOS runs", f"!{INSTALL}.getAttribute('aria-label')")
    fits_window(a, "nothing tried")
    a.click(".checks .row:nth-child(2)")
    a.sheet("Do you hear sound?")
    a.expect("the question says how to try it", "$$('.panel .lines .row').length === 3 && /System Settings/.test(text('.panel')) && on('No Sound') && on('Not Now')")
    fits_window(a, "question", ("usual",))
    a.press("Not Now")
    a.expect("no answer changes nothing", f"{ROWS}.every((t) => t === 'Not tried')")
    works(a, "Picture", True)
    a.expect("an answer is in the list, in the ring and in the steps", f"{ROWS}[0] === 'Works' && $$('.turns .good').length === 1 && /1 of 7/.test(text('.stage')) && {INSTALL}.getAttribute('aria-label') === 'Install, finished'")
    works(a, "Sound", False, "fix")
    a.expect("no sound leads to the next number", "text('.mend b') === 'Sound settings number 12' && $$('.tried li').length === 5 && text('.tried .silent') === 'Sound settings number 11No sound' && /ALC897/.test(text('.tried p'))")
    fits_window(a, "no sound")
    a.press("Put on the Stick...", "sheet")
    a.expect("it asks first", "/Try other sound settings/.test(text('.panel h2')) && /number 12/.test(text('.changes'))")
    a.shot("sound question")
    a.press("Put on the Stick")
    a.wait("!sheet() && /On the stick now/.test(text('.tried .now'))")
    a.expect("now it waits for the person", "!$('.mend') && on('Still No Sound') && text('#foot .primary') === 'It Works Now'")
    fits_window(a, "on the stick", ("usual",))
    a.press("Still No Sound")
    a.wait("text('.mend b') === 'Sound settings number 13'")
    a.back("works")
    a.expect("the list remembers it", f"{ROWS}[1] === 'Fix...' && /does not work/.test(text('.checks .row:nth-child(2)')) && $$('.turns .care').length === 1")
    fits_window(a, "one needs a look")
    a.press("Fix...", "fix")
    a.press("Put on the Stick...", "sheet")
    a.press("Put on the Stick")
    a.wait("!sheet() && on('Still No Sound')")
    a.press("It Works Now", "works")
    a.expect("it works after the change", f"{ROWS}[1] === 'Works'")
    for title in ("Wi-Fi and Bluetooth", "USB sockets", "Sleep", "Apple Account", "Start without the stick"):
        works(a, title, False, "fix")
        a.expect(f"{title}: something helps", "text('.head h2').length > 10 && $$('.lines .row, .side .told .row').length >= 2")
        fits_window(a, title, ("usual",))
        a.back("works")
    a.click(".checks .row:nth-child(7) .btn")
    a.on("fix")
    start_list(a)
    a.back("works")
    a.click(".checks .row:nth-child(7)")
    a.sheet("Does macOS start without the stick?")
    a.press("No, It Doesn't", "fix")
    a.back("works")
    a.expect("everything that is left has a button", f"{ROWS}.slice(2).every((t) => t === 'Fix...')")
    for at in range(5):
        a.press("Fix...", "fix")
        a.press("It Works Now", "finish" if at == 4 else "works")
    a.expect("the PC is ready", "text('.head h2') === 'Your PC is ready' && /all seven checks/.test(text('.head p')) && $$('.turns .good').length === 7 && $$('.things .row').length === 3")
    a.expect("every step has its tick", "$$('#sidebar [aria-label$=finished]').length === 6")
    a.press("Tell Others How It Went...", "sheet")
    a.expect("a sample PC is not told to anybody", "text('.panel h2') === 'This is a sample PC'")
    a.press("OK")
    fits_window(a, "ready")
    a.press("Look...", "choose")
    a.press("After Installing", "works")
    a.press("Open the Guide", "after")


def windows_drive(a):
    walk(a, "choose")
    a.pick("WD Blue SN570")
    a.pick("macOS 26")
    a.press("Continue", "sheet")
    a.expect("the drive with Windows brings a warning", "text('.panel').includes('deletes Windows')", "windows warning")
    a.expect("the safe answer is the blue button", "text('.panel .btn.primary') === 'Use Crucial MX500'")
    a.press("Use This Drive")
    a.sheet("experimental")
    a.expect("Tahoe brings its question", "text('.panel .btn.primary') === 'Use Sequoia'", "tahoe question")
    a.key("Escape", pause=.4)
    a.check("Escape stays on the page", a.page() == "choose", a.page())
    a.pick("macOS 15")
    a.press("Continue", "sheet")
    a.press("Use Crucial MX500", "build")
    a.press("Stop", "choose")
    a.expect("the blue button switched to the other drive", "$('.drives :checked').value === 'crucial'")
    a.pick("WD Blue SN570")
    a.press("Continue", "sheet")
    a.press("Use This Drive", "build")
    walk(a, "install")
    a.expect("the guide erases the chosen drive", "text('.steps').includes('Erase WD Blue SN570, 1 TB')", "install over windows")
    a.expect("the undo text does not promise Windows back", "/After you erase it, Windows is gone/.test(text('#page')) && !/start as before/.test(text('#page'))")


def memory(a):
    """What was made is remembered for each choice and each stick, and nothing is thrown away without a question."""
    walk(a, "key")
    a.press("USB Stick", "write")
    a.back("usb")
    a.expect("the finished stick is ready", "/^Ready/.test($$('.fate')[0].textContent) && on('Continue')")
    a.pick("SanDisk Ultra")
    a.expect("another stick still has to be made", "!on('Continue')")
    a.pick("Kingston")
    a.expect("the finished stick is ready again", "/^Ready/.test($$('.fate')[0].textContent) && on('Continue')")
    a.pick("SanDisk Ultra")
    a.press("Make USB Stick...", "sheet")
    confirm(a)
    a.press("Erase and Create", "write")
    time.sleep(1.5)
    a.press("Stop", "sheet")
    a.expect("Stop says that the files are gone", "text('.panel').includes('already gone')")
    a.press("Stop", "usb")
    a.expect("a stopped stick is not called full or empty", "/^Not finished/.test($$('.fate')[1].textContent)", "stopped stick")
    a.press("Choose macOS", "choose")
    later = "$$('#sidebar button').find((b) => /USB Stick/.test(b.textContent)).disabled"
    a.pick("macOS 13")
    a.expect("another version needs a new build", later)
    a.pick("macOS 15")
    a.expect("the first version still has its files", f"!{later}")
    a.press("Check", "check")
    a.press("Check Again", "sheet")
    a.expect("checking again asks first", "text('.panel .btn.primary') === 'Cancel'")
    a.press("Cancel")
    a.expect("Cancel keeps everything", "$('.parts.done') && $$('#sidebar button[aria-label$=finished]').length >= 3")
    a.press("Choose macOS", "choose")
    a.pick("WD Blue SN570")
    a.pick("macOS 26")
    a.press("Continue", "sheet")
    click = "dispatchEvent(new MouseEvent('click', { bubbles: true, detail: %d }))"
    a.js("buttons('Use This Drive')[0]." + click % 1)
    a.wait("sheet() && /experimental/.test(text('.panel h2'))")
    a.js("if (/experimental/.test(text('.panel h2'))) sheet().querySelector('.primary')." + click % 2)
    a.expect("a double click does not answer the next question", "sheet() && /experimental/.test(text('.panel h2'))")


def opened(a):
    """A saved report from another PC. The file dialog belongs to the desktop, so its answer is put in place here."""
    a.js("""return window.__TAURI__.core.invoke("sample", { name: "ready" }).then((pc) => {
        Object.assign(pc.report, { pc: "ASUSTeK COMPUTER INC. ROG STRIX B760-F GAMING WIFI", summary: "13th Gen Intel(R) Core(TM) i7-13700KF, Radeon RX 6950 XT", maker: "Nobody" });
        const real = window.fetch, answer = () => new Response(JSON.stringify(pc), { headers: { "Tauri-Response": "ok", "Content-Type": "application/json" } });
        window.__wait = () => Promise.resolve();
        window.fetch = (url, ...rest) => String(url).endsWith("/open_report") ? window.__wait().then(answer) : real(url, ...rest);
        return 1; })""")
    a.press("Open a Report...", "check")
    a.expect("the report is not called this PC", "text('.head h2') === 'That PC can run macOS' && text('#toolbar p') === 'From a saved report'", "opened report")
    bad = [b for b in a.js(LAYOUT) if not (b.startswith("cut off") and ("ASUS" in b or "13th" in b))]
    a.check("a long name does not break the page", not bad, "; ".join(bad))
    walk(a, "after")
    a.expect("no restart is offered for another PC", "!buttons('Restart into the BIOS...').length && on('Print the Guide...')")
    a.press("Check", "check")
    a.back("welcome")
    a.press("Check This PC", "sheet")
    a.press("Check Again", "check")
    result(a)
    a.expect("Check This PC checks this PC", "text('#sidebar .pc b') === 'Home PC' && text('.head h2') === 'This PC can run macOS'")
    a.js("window.__wait = () => new Promise((r) => { window.__send = r; })")
    a.back("welcome")
    a.press("Open a Report...")
    a.press("Check This PC", "check")
    a.js("window.__send()")
    time.sleep(.6)
    a.expect("a late answer of the file dialog changes nothing", "text('#sidebar .pc b') === 'Home PC' && !sheet()")


def held(a):
    """The bar is drawn again between pressing and letting go of the mouse button."""
    def mouse(kind, name=None):
        steps = [{"type": kind, "button": 0}]
        if name:
            steps.insert(0, {"type": "pointerMove", "duration": 0, "x": 0, "y": 0, "origin": a.js("return $$('#foot button').find((b) => label(b) === arguments[0])", name)})
        a.cmd("POST", "/actions", {"actions": [{"type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"}, "actions": steps}]})
    walk(a, "terms")
    a.settle()
    mouse("pointerDown", "Back")
    a.js("$('#page input').click()")
    a.expect("the tick has changed the bar", "on('Continue')")
    mouse("pointerUp")
    a.on("check")
    walk(a, "build")
    a.settle()
    mouse("pointerDown", "Stop")
    a.wait("on('Continue')", 60)
    mouse("pointerUp")
    time.sleep(.6)
    a.check("letting go after the end is no press on Back", a.page() == "build", a.page())


def keyboard(a):
    chosen, inside = "return [$('.parts :checked').value, text('.check .note')]", "sheet()?.contains(document.activeElement)"
    a.js("window.__marker = 1")
    a.key("Return")
    a.on("check")
    result(a)
    for what, focus in (("right after the check", ""), ("when the list has the focus", "$('.parts :checked').focus();")):
        before = a.js(focus + chosen)
        a.key("Up", pause=.4)
        now = a.js(chosen)
        a.check(f"arrow keys change the part and the note {what}", before[0] != now[0] and before[1] != now[1], "focus is on " + a.js("return document.activeElement.outerHTML.slice(0, 60)"))
    a.key("Return")
    a.on("terms")
    a.key("Return", pause=.4)
    a.check("Return does nothing while Continue is off", a.page() == "terms", a.page())
    a.key("Left", "Alt")
    a.on("check")
    a.expect("Alt+Left goes back to the finished check", "$('.parts.done')")
    a.press("Settings", "sheet")
    a.expect("focus is inside the open sheet", inside, "settings sheet")
    for _ in range(12):
        a.key("Tab", pause=0)
    a.expect("Tab stays inside the sheet", inside)
    a.key("Left", "Alt", pause=.4)
    a.check("Alt+Left does nothing behind a sheet", a.page() == "check" and a.js("return !!sheet()"), a.page())
    a.key("Escape", pause=.4)
    a.expect("Escape closes the sheet", "!sheet()")
    for keys in (("r", "Ctrl"), ("F5",)):
        a.key(*keys, pause=.7)
        a.expect(f"{'+'.join(keys[::-1])} does not reload", "window.__marker")


LAYOUT = r"""
const bad = [], page = $("#page"), name = (n) => `${n.tagName.toLowerCase()}.${n.className} "${plain(n.textContent).slice(0, 40)}"`;
if (page.scrollHeight > page.clientHeight + 1 && !$(".in.editor")) bad.push(`#page scrolls: ${page.scrollHeight} > ${page.clientHeight}`);
for (const n of $$("#window *").filter((n) => seen(n) && !n.closest("svg, .hidden, .stage :not(.caption, .caption *), .badge img, .meter"))) {
  // Long names of devices and sockets end in dots.
  if (!n.matches("#sidebar .pc b, .name, .socket small span") && /hidden|clip|auto/.test(getComputedStyle(n).overflowX) && n.scrollWidth > n.clientWidth + 1 && !n.matches(".stage, .badge")) bad.push(`cut off: ${name(n)} ${n.scrollWidth} > ${n.clientWidth}`);
  const box = n.parentElement.closest(".group, .note, .version, .stick, .stage, .panel, #sidebar, #toolbar, #foot"), r = n.getBoundingClientRect(), b = box?.getBoundingClientRect();
  const long = box && /auto/.test(getComputedStyle(box).overflowY);   // a list that scrolls by itself
  if (b && (r.left < b.left - 1 || r.right > b.right + 1 || !long && (r.top < b.top - 1 || r.bottom > b.bottom + 1))) bad.push(`sticks out of ${box.id || box.className}: ${name(n)}`);
}
for (const n of $$("#window .btn").filter(seen)) {   // a button that is squeezed has its words at the edge
  const words = document.createRange(), r = n.getBoundingClientRect(); words.selectNodeContents(n);
  const w = words.getBoundingClientRect(), room = Math.min(w.left - r.left, r.right - w.right);
  if (w.width && room < 9) bad.push(`squeezed: ${name(n)}, ${room.toFixed(1)} px at the side`);
}
// The text in a drawn screen is a part of the picture, and is cut off at its edge.
const lines = [], walk = document.createTreeWalker($("#window"), NodeFilter.SHOW_TEXT), range = document.createRange();
// What an element with its own scroll bar, or one that ends a long name in dots, does not show, can't be in the way.
const shown = (t, r) => {
  let [left, top, right, bottom] = [r.left, r.top, r.right, r.bottom];
  for (let n = t.parentElement; n && n.id !== "body"; n = n.parentElement) if (/auto|hidden/.test(getComputedStyle(n).overflowY) && !n.matches("#sidebar *")) {
    const b = n.getBoundingClientRect();
    [left, top, right, bottom] = [Math.max(left, b.left), Math.max(top, b.top), Math.min(right, b.right), Math.min(bottom, b.bottom)];
  }
  return right > left && bottom > top && new DOMRect(left, top, right - left, bottom - top);
};
const above = (t) => !!t.parentElement.closest(".picks, .hint");    // a menu lies above the page
for (let t; (t = walk.nextNode());) if (t.data.trim() && seen(t.parentElement) && !t.parentElement.closest("svg") && !!t.parentElement.closest("#sheet") === !!sheet()) {
  range.selectNodeContents(t);
  for (const r of range.getClientRects()) if (shown(t, r)) lines.push([t, shown(t, r)]);
}
lines.forEach(([t, r], i) => lines.slice(i + 1).forEach(([u, s]) => {
  if (t !== u && above(t) === above(u) && Math.min(r.right, s.right) - Math.max(r.left, s.left) > 2 && Math.min(r.bottom, s.bottom) - Math.max(r.top, s.top) > 4) bad.push(`text overlaps: "${plain(t.data).slice(0, 30)}" and "${plain(u.data).slice(0, 30)}"`);
}));
for (const s of $$("#window b + small").filter(seen)) if (s.previousElementSibling.getBoundingClientRect().bottom > s.getBoundingClientRect().top + 6) bad.push(`a title and its line are in one row: ${name(s)}`);
for (const i of document.images) if (!i.complete || !i.naturalWidth) bad.push(`image not loaded: ${i.getAttribute("src")}`);
if (![...document.fonts].some((f) => f.status === "loaded")) bad.push("the Inter font is not loaded");
return [...new Set(bad)];
"""


# ---------------------------------------------------------------- the real check
SIZES = {"smallest": (1040, 660), "large": (1400, 900), "usual": (1120, 660)}   # the last one stays


def fits_window(a, name, sizes=("smallest", "large", "usual"), scrolls=False):
    """`scrolls`: a list that is as long as the PC needs it. It may go on below the edge, but nowhere else."""
    for size in sizes:
        a.size(*SIZES[size])
        for theme in ("light", "dark"):
            a.js("document.documentElement.dataset.theme = arguments[0]", theme)
            a.settle()
            bad = [b for b in a.js(LAYOUT) if not (scrolls and size != "large" and b.startswith("#page scrolls"))]
            a.check(f"{name} fits, {size}, {theme}", not bad, "; ".join(bad), f"{name} {size} {theme}")


def real_desktop(a):
    fits_window(a, "first page")
    a.expect("the stick is a part of the way from the start", "!$('.welcome .note') && /Have a USB stick/.test(text('#page')) && /makes a USB stick/.test(text('#page'))")
    a.expect("nothing is called checked before the check", "text('#sidebar .pc b') === 'This PC'")
    a.press("Check This PC", "check")
    result(a)
    fits_window(a, "result")
    a.expect("the result is careful", "text('.head h2') === 'This PC should be able to run macOS' && /prediction/.test(text('.head p'))")
    a.expect("the headline does not promise what the drives can't keep", "/drives need attention/.test(text('.head p')) && !/Every part/.test(text('.head p')) && /DrivesEXAMPLE SSD 500 and EXAMPLE DATA 1TB ?Not sure/.test(text('.parts'))")
    a.expect("nothing is offered from before the first build", "!buttons('Open Last Files').length && !buttons('Enter Cores...').length")
    a.expect("the parts are the real ones", "/i7-8700K/.test(text('.parts')) && /RX 6600/.test(text('.parts')) && /ALC1220/.test(text('.parts'))")
    a.expect("nothing claims to be tested", "!/\\btested\\b|\\bWorks\\b/.test(text('#page'))")
    a.expect("the guide stays closed for a real PC", "$$('#sidebar button').find((b) => /Guide/.test(b.textContent)).disabled")
    a.press("Settings", "sheet")
    a.expect("no sample PCs in the settings", "!$('#sheet [name=sample]')")
    a.press("Done")
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    fits_window(a, "choose")
    a.expect("each drive with a warning has a mark", "$$('.drives .warned').length === 2")
    a.expect("before a drive is chosen, the version speaks of the drives", "/installer may not show your drive/.test(text('.remarks .note'))")
    a.expect("no drive is chosen for the person", "!$('.drives :checked') && !on('Continue')")
    a.expect("the running system and Windows are named", "/Erases this system/.test(text('.drives')) && /Erases Windows/.test(text('.drives'))")
    a.pick("EXAMPLE SSD 500")
    a.press("Continue", "sheet")
    a.expect("the running system brings its own warning", "/system you are using now/.test(text('.panel h2')) && text('.panel .btn.primary') === 'Cancel'", "running system")
    a.press("Cancel")
    a.pick("EXAMPLE DATA 1TB")
    a.expect("the warning speaks of the chosen drive", "/SATA port of EXAMPLE DATA 1TB/.test(text('.remarks')) && !/SSD 500/.test(text('.remarks')) && !buttons('1 More...').length")
    a.pick("macOS 26")
    a.expect("the version has its own notes", "/still have problems in Tahoe/.test(text('.remarks')) && on('2 More...')")
    fits_window(a, "notes of a version")
    a.press("2 More...", "sheet")
    a.expect("all notes are in one list", "$$('.panel details').length === 3 && /EXAMPLE DATA/.test(text('.panel'))", "all notes")
    a.press("Done")
    a.press("Continue", "sheet")
    a.expect("the drive with Windows brings a warning", "text('.panel').includes('deletes Windows')")
    a.press("Use This Drive")
    a.sheet("experimental")
    a.expect("the engine asks about the experiment", "text('.panel .btn.primary') === 'Cancel'", "experimental")
    a.press("Cancel")
    a.pick("macOS 15")
    a.press("Continue", "sheet")
    a.press("Use This Drive")
    a.sheet("usual way")
    a.press("Yes, It Did")
    a.sheet("Build the startup files")
    a.expect("the person learns what happens before anything happens", "/password/.test(text('.panel')) && /tested/.test(text('.panel')) && !$('.panel .note')", "before the build")
    a.press("Cancel")
    a.check("nothing is built without a yes", a.page() == "choose", a.page())
    a.press("Check", "check")
    a.press("Check Again", "check")
    # The old result is still there for a moment.
    a.wait("!$('.parts.done')", 5)
    result(a)
    a.expect("Check Again gives the same answer", "text('.head h2') === 'This PC should be able to run macOS'")


def to_build(a):
    """From the first page to the last question before the build."""
    a.press("Check This PC", "check")
    result(a)
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.pick("macOS 15")
    a.pick("EXAMPLE DATA 1TB")
    ask_build(a)


def ask_build(a):
    a.press("Continue", "sheet")
    a.press("Use This Drive")
    a.sheet()
    if a.js("return /usual way/.test(text('.panel h2'))"):
        a.press("Yes, It Did")
    a.sheet("Build the startup files")


def built(a, what):
    a.on("build")
    a.wait("!$('.head h2').textContent.includes('Building') || $('.panel')", 90)
    a.expect(f"{what} ends without an error", "!$('.panel') && text('.head h2') === 'Your startup files are ready' && on('Continue')")


def stop_early(a, name, then):
    """Presses the button that starts a build, and Stop as soon as the page takes it. Everything is on this computer
    already, so a build can be finished before a press from outside arrives."""
    a.js("""window.__stopped = false; const again = setInterval(() => {
        const stop = document.documentElement.dataset.page === 'build' && !sheet() && buttons('Stop').find((b) => !b.disabled);
        if (window.__stopped && document.documentElement.dataset.page !== 'build') return clearInterval(again);
        if (stop) { window.__stopped = true; stop.click(); }
      }, 25);""")
    a.press(name)
    a.wait("window.__stopped")
    a.on(then)


def failing_build(a):
    """The next build ends without internet, and the one after it is real. The page can't tell the difference."""
    a.js("""const real = window.fetch;
        window.fetch = (url, ...rest) => {
          if (!String(url).endsWith("/build")) return real(url, ...rest);
          window.fetch = real;
          const id = Number(JSON.parse(rest[0].body).events.split(":")[1]), send = (index, message) => window.__TAURI_INTERNALS__.runCallback(id, { index, message });
          setTimeout(() => {
            send(0, { kind: "tasks", data: [{ title: "Read", ms: 0, steps: [] }] });
            send(1, { kind: "failed", data: { kind: "no_internet", title: "There is no internet", body: "Check the connection.", stopped: false } });
          }, 200);
          return Promise.resolve(new Response("null", { headers: { "Tauri-Response": "ok", "Content-Type": "application/json" } }));
        };""")


def tries_page(a):
    a.press("If it does not start")
    a.wait("$('.seg [aria-current]').textContent === 'If it does not start'")


def new_files(a, what):
    a.sheet("Make new files")
    a.press("Make New Files", "build")
    built(a, what)
    a.press("Continue", "files")
    tries_page(a)


def real_build(a):
    """Builds real startup files for the made-up desktop. The first time it downloads OpenCore and the drivers."""
    folders = lambda: [p.parent.parent for p in (a.home / "DATA_HOME/hackbook/builds").glob("*/EFI/OC")]
    used = lambda *titles: f"$$('.used b').map((n) => n.textContent).join() === '{','.join(titles)}'"
    of = lambda symptom, i=0: a.js("return $$('.fold details').find((d) => d.textContent.includes(arguments[0])).querySelectorAll('.try button')[arguments[1]]", symptom, i)

    def opened(symptom):
        if not a.js("return $$('.fold details').find((d) => d.textContent.includes(arguments[0])).open", symptom):
            a.click(a.js("return $$('.fold details').find((d) => d.textContent.includes(arguments[0])).querySelector('summary')", symptom))

    to_build(a)
    a.expect("the first build says nothing about earlier changes", "!on('Start Fresh') && !/last time/.test(text('.panel'))")
    failing_build(a)
    a.press("Build", "build")
    a.sheet("There is no internet")
    a.expect("without internet the person can try again", "text('.panel .primary') === 'Try Again' && on('Cancel')", "no internet")
    a.js("window.__said = ''; new MutationObserver(() => { window.__said += text('.caption') + '|' + text('#live') + '|'; }).observe(document.body, { subtree: true, childList: true, characterData: true })")
    a.press("Try Again")
    a.wait("!sheet()")
    built(a, "the build")
    a.expect("the size of the download is told", "/[1-9][0-9.]* MB to download|Everything is here from the last time/.test(window.__said)")
    fits_window(a, "ready")
    a.expect("nothing claims to be tested", "/Nobody has tested/.test(text('.head p'))")
    made = folders()
    a.check("there is one finished folder", len(made) == 1, made)
    names = {str(p.relative_to(made[0])) for p in made[0].rglob("*")} if made else set()
    for name in ("EFI/BOOT/BOOTx64.efi", "EFI/OC/OpenCore.efi", "EFI/OC/config.plist", "EFI/OC/Kexts/Lilu.kext", "EFI/OC/Kexts/WhateverGreen.kext", "START HERE.html"):
        a.check(f"it has {name}", name in names)
    a.check("it has the driver for the Wi-Fi card", any("itlwm" in name.lower() for name in names))
    if made:
        misc = plistlib.loads((made[0] / "EFI/OC/config.plist").read_bytes())["Misc"]
        pictures = {name for name in names if name.startswith("EFI/OC/Resources/Image/Hackbook/") and name.endswith(".icns")}
        a.check("the start menu has all its pictures", misc["Boot"]["PickerMode"] == "External" and misc["Boot"]["PickerVariant"] == "Hackbook" and len(pictures) == 72 and "EFI/OC/Drivers/OpenCanopy.efi" in names, sorted(pictures))
        a.check("the start logs are on", misc["Debug"]["Target"] == 67 and b"DBG-" in (made[0] / "EFI/OC/OpenCore.efi").read_bytes(), misc["Debug"])
    if made:
        shutil.copytree(made[0], a.out / f"startup files {int(time.time())}")

    a.press("Continue", "files")
    a.expect("the page says what to do next", "text('#toolbar h1') === 'Your Startup Files' && /Make the USB stick next/.test(text('.lines')) && /Keep the folder/.test(text('.lines'))")
    a.expect("the stick is next, and the guide can be read", "text('#foot .primary') === 'Continue' && on('Show Files') && $$('#sidebar button').filter((b) => /USB|Install|Guide/.test(b.textContent)).map((b) => b.disabled).join() === 'false,true,true,false'")
    fits_window(a, "files next")
    a.expect("three notes are enough at once", "$$('.fold details').length === 3")
    a.click("[data-more]")
    a.sheet("Good to know")
    a.expect("the button opens all of them, and the first one is open", "$$('.panel details').length === 3 + parseInt(text('[data-more]')) && $('.panel details').open && /Wi-Fi/.test(text('.panel'))", "all notes")
    a.expect("it says once that nobody has tested the files", "$$('.panel summary').filter((s) => /Nobody has tested/.test(s.textContent)).length === 1")
    a.press("Done")
    a.js("$('.seg button').focus()")
    a.key("Tab")
    a.key("Return", pause=.3)
    a.expect("the keyboard opens the next tab and stays on it", "text('.seg [aria-current]') === 'PC settings' && document.activeElement === $('.seg [aria-current]') && /BIOS/.test(text('.head h2'))")
    a.wait("/BIOS/.test(text('#live'))")
    a.expect("only settings that need a look are listed", "/Above 4G Decoding/.test(text('.lines')) && !/Secure Boot/.test(text('#page')) && /Save and exit/.test(text('.files aside'))")
    fits_window(a, "files bios")
    tries_page(a)
    a.expect("the same thing to see is there once, with its changes in order", "$$('.fold details').length === 6 && /USB socket/.test($$('.fold summary').at(-1).textContent) && !!$('[data-find]') && $$('.fold details')[0].querySelectorAll('.try').length === 2 && !/In your files now/.test(text('#page'))")
    a.js("$$('.fold summary').at(-3).focus()")
    a.key("Return", pause=.3)
    a.expect("the keyboard opens one symptom and closes the other", "$$('.fold details[open]').length === 1 && $$('.fold details').at(-3).open && /sound/.test(text('.fold details[open] summary'))")
    a.expect("each button says what it is for", "$$('.try button').every((b) => document.getElementById(b.getAttribute('aria-describedby')).textContent.length > 10)")
    fits_window(a, "files tries")
    a.js("window.print = () => { window.__printed = text('#print'); }")
    a.key("p", "Ctrl", pause=.3)
    a.expect("everything goes on paper", "/What to do next.*Good to know.*Above 4G Decoding: Set to On.*Save and exit.*there is no sound.*Sound settings number 2: Uses/.test(window.__printed) && /choose Check This PC, then Open Last Files/.test(window.__printed) && !/in your files now/.test(window.__printed)")

    a.click(of("no sound"))
    a.sheet("Make new files with this change")
    a.expect("the first try asks nothing about an earlier one and says what it changes", "/Sound settings number 2/.test(text('.panel')) && /new folder/.test(text('.panel')) && !/stays? in the files/.test(text('.panel'))", "before a try")
    a.press("Cancel")
    a.check("Cancel changes nothing", a.page() == "files" and len(folders()) == 1, a.page())
    a.click(of("no sound"))
    new_files(a, "the build with a change")
    a.check("the new files are in a new folder", len(folders()) == 2, folders())
    a.expect("the page names the change that is in the files, and what it is for", used("Sound settings number 2") + " && /Against missing sound/.test(text('.used')) && !/there is no sound/.test(text('.used'))")
    opened("no sound")
    fits_window(a, "files after a try")
    a.key("p", "Ctrl", pause=.3)
    a.expect("paper names the change too", "/Sound settings number 2 \\(in your files now\\) ?Against missing sound/.test(window.__printed)")

    a.click(of("after a few seconds") if a.js("return $$('.fold details')[0].open") else "#page .fold summary")
    if not a.js("return !!sheet()"):
        a.click(of("after a few seconds"))
    a.sheet("Did the last change help?")
    a.expect("before another try, the last one is in question", "/Sound settings number 2/.test(text('.panel')) && !$('.panel .primary')", "did it help")
    a.press("Cancel")
    a.expect("Cancel stays on the page", "!sheet() && document.documentElement.dataset.page === 'files'")
    a.click(of("after a few seconds"))
    a.sheet("Did the last change help?")
    a.press("Yes, Keep It")
    a.sheet("Make new files")
    a.expect("a change that helped stays", "/Sound settings number 2 stays in the files/.test(text('.panel'))")
    new_files(a, "the build with two changes")
    both = ("Sound settings number 2", "Other startup settings")
    a.expect("both changes are in the files", used(*both) + " && on('Start Fresh...')")
    opened("no sound")
    fits_window(a, "files with two changes")
    a.click(of("no sound"))
    a.sheet("Did the last change help?")
    a.expect("only the last change is in question", "/Other startup settings/.test(text('.panel'))")
    a.press("No, Leave It Out")
    new_files(a, "the build without the change that did not help")
    a.expect("a change that did not help is gone, and one for the same thing is replaced", used("Sound settings number 3") + " && !buttons('Start Fresh...').length")

    opened("after a few seconds")
    a.click(of("after a few seconds"))
    a.sheet("Did the last change help?")
    a.press("Yes, Keep It")
    a.sheet("Make new files")
    count = len(folders())
    stop_early(a, "Make New Files", "files")
    tries_page(a)
    a.expect("after Stop the finished files are still there", used("Sound settings number 3") + " && on('Show Files')")
    a.check("a stopped build leaves nothing behind", len(folders()) == count, folders())

    # Another version. Stopping it changes nothing about the first one.
    a.press("Choose macOS", "choose")
    a.pick("macOS 14")
    a.expect("Wi-Fi that works only after installing is told before the build", "/Wi-FiAfter installing/.test(text('.facts'))")
    fits_window(a, "choose with Wi-Fi")
    a.press("Continue", "sheet")
    a.press("Use This Drive")
    a.sheet("Build the startup files")
    stop_early(a, "Build", "choose")
    a.pick("macOS 15")
    a.press("Build", "files")
    tries_page(a)
    a.expect("a stopped build for another version keeps the finished files", used("Sound settings number 3") + " && on('Show Files')")
    a.press("Choose macOS", "choose")
    a.pick("macOS 14")
    ask_build(a)
    a.press("Build", "build")
    built(a, "the build for another version")
    a.press("Continue", "files")
    a.expect("its files are the newest", "/Sonoma/.test(text('#toolbar p')) && on('Show Files')")
    a.press("Choose macOS", "choose")
    a.pick("macOS 15")
    a.press("Build", "files")
    a.expect("the page of the first version is still there, with its own files", "/Sequoia/.test(text('#toolbar p')) && on('Show Files') && !/newer/i.test(text('#foot'))")
    a.press("Check", "check")
    a.wait("on('Open Last Files')")
    a.expect("the check page offers the newest files", "/macOS Sonoma less than an hour ago/.test(text('#foot p'))")

    a.again("welcome")
    a.press("Check This PC", "check")
    result(a)
    a.wait("on('Open Last Files')")
    a.expect("after a restart the last files are offered", "/macOS Sonoma less than an hour ago/.test(text('#foot p')) && text('#foot .primary') === 'Continue'")
    fits_window(a, "last files offered")
    a.press("Open Last Files", "files")
    a.expect("their page is there without a new build", "/Sonoma/.test(text('#toolbar p')) && /Keep the folder/.test(text('.lines')) && on('Show Files')")
    tries_page(a)
    a.back("choose")
    a.press("Build", "files")
    tries_page(a)
    opened("no sound")
    a.click(of("no sound"))
    a.sheet("Make new files")
    a.press("Make New Files")
    a.sheet("usual way")
    a.press("Yes, It Did", "build")
    built(a, "a try after a restart")
    a.press("Continue", "files")
    tries_page(a)
    a.expect("the change is in the new files", used("Sound settings number 2"))
    a.click(a.js("return $('.used button')"))
    a.sheet("without this change")
    a.expect("one change can be taken out", "/Sound settings number 2 is left out/.test(text('.panel'))", "remove a change")
    new_files(a, "the build without the change")
    a.expect("nothing of the change is left", "!$('.used')")

    memory = sorted((a.home / "DATA_HOME").rglob("*.tries"), key=lambda p: p.stat().st_mtime)
    a.check("the changes are remembered for each version", len(memory) == 2, memory)
    a.press("Choose macOS", "choose")
    a.pick("macOS 15")
    ask_build(a)
    a.expect("the last change for this version is kept, and the sheet says so", "/keep the change that you used last time/.test(text('.panel')) && on('Start Fresh') && text('.panel .primary') === 'Build'", "change from last time")
    a.press("Cancel")
    for file in memory:
        file.write_text('{"format":1,"tries":["secondScreenA"]}')
    ask_build(a)
    a.press("Build", "build")
    a.sheet("no longer fits")
    a.expect("a change that no longer fits brings a way on", "text('.panel .primary') === 'Start Fresh'", "no longer fits")
    a.press("Start Fresh")
    built(a, "the build without it")
    for link in (a.home / "system/sys").rglob("sdb*"):
        if link.is_symlink():
            link.unlink()
    a.again("welcome")
    a.press("Check This PC", "check")
    result(a)
    a.press("Open Last Files", "files")
    tries_page(a)
    a.click(a.js("return $('.fold details[open] .try button')"))
    a.sheet("Choose a drive first")
    a.press("Choose macOS", "choose")
    a.expect("without the drive of the last files another one is chosen first", "!/EXAMPLE DATA/.test(text('.drives')) && !$('.drives :checked')")

    for folder in folders():
        (folder / "START HERE.html").write_text("changed")
    a.again("welcome")
    a.press("Check This PC", "check")
    result(a)
    time.sleep(1.5)
    a.expect("files that somebody has changed are not offered", "!buttons('Open Last Files').length && on('Continue')")


# ---------------------------------------------------------------- the real stick
def said(a):
    """Remembers everything that a running job shows."""
    a.js("""window.__seen = []; const note = () => { const now = [...$$('.under span').map((n) => plain(n.textContent)), text('.caption'), off('Stop') ? 'no stop' : 'stop', text('#foot p')].join('|');
        if (window.__seen.at(-1) !== now) window.__seen.push(now); };
        new MutationObserver(note).observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ["disabled"] });""")


def to_way(a, then="sheet", words="With internet"):
    """From the finished files to macOS. The person chooses how to install, and `then` comes the licence or a page."""
    a.press("Continue", "sheet")
    a.sheet("How do you want to install macOS?")
    a.pick(words)
    a.press("Continue")
    if then == "sheet":
        a.sheet("Please read this first")
    else:
        a.on(then)


def to_macos(a):
    """Startup files are finished, and the person has agreed to the download."""
    to_build(a)
    a.press("Build", "build")
    built(a, "the build")
    a.press("Continue", "files")
    to_way(a)
    a.press("I understand, download from Apple", "macos")


def to_sticks(a):
    to_macos(a)
    a.wait("on('Continue')", 30)
    a.press("Continue", "usb")
    a.wait("$('.stage.empty') && /Waiting/.test(text('.stage.empty'))")


STICK = ("stick", "SanDisk Ultra", 32)
READY = "$('.stick [name=stick]')"


def begin(a, number, **more):
    """Plugs the stick in, chooses it and begins to write."""
    a.plug()
    a.wait("$('.stage.empty')")
    a.plug((*STICK, number, more))
    a.wait(READY)
    a.click(".stick")
    a.press("Make USB Stick...", "sheet")
    if a.js("return buttons('Erase It Instead...').length"):
        a.press("Erase It Instead...")
        a.sheet("Erase")
    if a.js("return !!$('.saved')"):
        confirm(a)
    a.press("Erase and Create", "write")


def on_stick(a, name):
    file = a.home / "sticks/stick" / name
    return file.read_bytes() if file.is_file() else None


def real_stick(a):
    """The whole way of a real PC, from the finished files to the guide. The stick is a folder."""
    holiday = a.home / "sticks/stick/Holiday.jpg"
    holiday.parent.mkdir()
    holiday.write_text("x")
    to_build(a)
    a.press("Build", "build")
    built(a, "the build")
    a.press("Continue", "files")
    fits_window(a, "files")
    to_way(a)
    a.expect("before the download, the person reads about Apple's licence and the size", "/Apple-branded computers/.test(text('.panel')) && /about [0-9]+ MB/.test(text('.panel')) && $$('.panel .btn').length === 2 && !$('.panel .primary')", "licence")
    a.key("Return", pause=.5)
    a.check("Return does not agree", a.page() == "files" and a.js("return !sheet()"), a.page())
    to_way(a)
    said_yes = "I understand, download from Apple"
    a.press(said_yes, "macos")
    said(a)
    fits_window(a, "macos", ("usual",))
    a.wait("/ of 15.1 MB/.test(text('.under'))", 10)
    a.press("Stop", "files")
    to_way(a, "macos")
    a.expect("the notice comes only once, and the stopped download goes on", "!sheet()")
    a.wait("on('Continue')", 40)
    a.expect("the progress has real numbers", "window.__seen.some((s) => /^[1-9][0-9]*% complete.[0-9.]+ of 15.1 MB/.test(s))")
    a.expect("macOS is ready, and Apple's other image is told", "/macOS is ready/.test(text('.head h2')) && text('.under') === '100% completeFinished' && $('.extra .note')")
    fits_window(a, "macos finished")
    a.press("Continue", "usb")

    a.wait("$('.stage.empty') && /Waiting for a USB stick/.test(text('.stage.empty'))")
    a.expect("without a stick the page says what to plug in", "/4 GB or more/.test(text('.head')) && /take it out and put it back in/.test(text('.head')) && off('Make USB Stick...')")
    fits_window(a, "no stick")
    a.plug((*STICK, 1, {"pauseMillis": 25}))
    a.wait(READY)
    a.expect("one stick is never chosen for the person", "!$('.stick :checked') && off('Make USB Stick...') && /SanDisk Ultra.*32 GB/.test(text('.stick'))")
    a.wait("/SanDisk Ultra/.test(text('#live'))")
    fits_window(a, "one stick")
    a.click(".stick")
    a.press("Make USB Stick...", "sheet")
    a.expect("the sheet names the stick, its size and its files", "text('.panel h2') === 'Erase \"SanDisk Ultra\", 32 GB?' && /Holiday.jpg/.test(text('.holds')) && off('Erase and Create')", "erase real stick")
    confirm(a, "erase")
    a.wait("on('Erase and Create')")
    a.plug()
    a.sheet("The connection to the stick was lost")
    a.expect("a stick that is pulled out takes its question along", "/Nothing on it was changed/.test(text('.panel'))", "pulled out")
    a.press("OK")
    a.wait("$('.stage.empty')")
    a.check("the file is still on it", holiday.exists())
    a.plug((*STICK, 2, {"pauseMillis": 25}))
    a.wait(READY)
    a.expect("the choice does not come back by itself", "!$('.stick :checked')")
    a.click(".stick")
    a.press("Make USB Stick...", "sheet")
    confirm(a)
    said(a)
    a.press("Erase and Create", "write")
    a.wait("/ of [0-9.]+ MB/.test(text('.under')) && /Copying macOS/.test(text('.caption'))", 20)
    a.shot("copying")
    a.expect("nothing else can be opened meanwhile", "$$('#sidebar button').filter((b) => /Check|Choose|Build|Guide/.test(b.textContent)).every((b) => b.disabled)")
    a.wait("on('Continue')", 60)
    a.expect("while it erases, Stop is off and the page says why", "window.__seen.some((s) => /Erasing the stick.*no stop.*can't be stopped/.test(s)) && window.__seen.some((s) => /Copying macOS.*.stop./.test(s))")
    a.expect("the end is told, with what to do about the stick", "/Your USB stick is ready/.test(text('.head h2')) && $('.extra .note')")
    fits_window(a, "stick finished")
    a.check("the files are on the stick, and the old ones are gone", not holiday.exists() and on_stick(a, "EFI/OC/OpenCore.efi") and on_stick(a, "START HERE.html") and len(on_stick(a, "com.apple.recovery.boot/BaseSystem.dmg") or b"") == 251 * 60000)

    a.press("Continue", "key")
    a.expect("the Windows key is asked, because there is a Windows", "off('Continue') && $$('[name=key]').length === 2")
    fits_window(a, "key")
    a.pick("I have saved my key")
    a.press("Continue", "settings")
    a.expect("there is no made-up code for a phone", "!$('.code') && /START HERE.html/.test(text('.guide aside'))")
    fits_window(a, "settings", scrolls=True)
    a.press("Continue", "install")
    a.expect("the drive to erase is named", "/EXAMPLE DATA 1TB, 1 TB/.test(text('.only')) && /Do not erase.*EXAMPLE SSD 500/.test(text('.only'))")
    fits_window(a, "install")
    a.js("$$('.numbered summary').at(-1).focus()")
    a.key("Return", pause=.3)
    a.expect("the keyboard opens another step", "$$('.numbered details[open]').length === 1 && $$('.numbered details').at(-1).open")
    step = "$$('.numbered details').find((d) => /^[0-9]%s/.test(plain(d.textContent)))"
    a.expect("the right drive comes before the button that erases it", f"/stop\\./.test(plain({step % 'Find'}.textContent)) && {step % 'Find'}.nextElementSibling === {step % 'Erase'}")
    for name in ("Find", "Erase"):
        a.click(a.js(f"return {step % name}.querySelector('summary')"))
        fits_window(a, f"install {name.lower()} step")
    a.press("Continue", "after")
    fits_window(a, "after", scrolls=True)
    a.expect("Hackbook does not offer to restart a real PC", "!buttons('Restart into the BIOS...').length && on('How to Restart...')")
    a.press("How to Restart...", "sheet")
    a.expect("it says how to do it by hand", "/Tap Delete/.test(text('.panel')) && /leave the USB stick plugged in/.test(text('.panel')) && !buttons('Restart').length", "how to restart")
    a.press("Done")
    a.js("window.print = () => { window.__printed = text('#print'); }")
    a.key("p", "Ctrl", pause=.5)
    a.expect("the whole guide goes on paper", "/Erase only this drive: EXAMPLE DATA 1TB.*recovery key.*Settings to change in the BIOS|Erase only this drive: EXAMPLE DATA 1TB.*Settings to change in the BIOS.*recovery key.*Install macOS.*Reinstall macOS Sequoia.*After macOS is installed.*If something goes wrong/.test(window.__printed)")

    a.press("USB Stick", "write")
    a.expect("the finished stick is still told", "/Your USB stick is ready/.test(text('.head h2')) && $$('.tasks .past').length === 5")
    a.back("usb")
    a.expect("the page knows that a stick is ready", "on('Continue') && /ready/.test(text('#foot p')) && off('Make Another Stick...')")
    a.plug((*STICK, 3, {}))
    a.wait(READY)
    a.click(".stick")
    a.press("Make Another Stick...", "sheet")
    a.expect("a stick of ours can get new files without losing anything", "/Hackbook made this stick/.test(text('.panel')) && text('.panel .primary') === 'Replace Startup Files' && on('Erase It Instead...')", "our stick")
    a.press("Erase It Instead...")
    a.sheet("Erase")
    a.expect("erasing it needs the tick and the word too", "!!$('.saved') && !!$('.panel input[type=text]')", "erase our stick")
    a.press("Cancel")
    a.press("Make Another Stick...", "sheet")
    a.press("Replace Startup Files", "write")
    a.wait("on('Continue')", 30)
    a.expect("an update has its own steps and words", "/up to date/.test(text('.head h2')) && $$('.tasks .past').length === 3", "updated")

    a.press("Guide", "settings")
    a.expect("the guide opens from the sidebar", "text('#toolbar h1') === 'Guide' && on('Continue')")
    a.press("Continue", "install")
    a.press("Continue", "after")
    a.press("Done", "write")


def real_offline(a):
    """All of macOS goes on the stick, so that the PC needs no internet for the installation."""
    to_build(a)
    a.press("Build", "build")
    built(a, "the build")
    a.press("Continue", "files")
    a.press("Continue", "sheet")
    a.expect("both ways are told with what they need", "text('.panel h2') === 'How do you want to install macOS?' && /With internet on this PC.*About [0-9]+ MB now.*network/.test(text('.panel')) && /Without internet.*All of macOS now, about 16.[56] GB.*32 GB/.test(text('.panel')) && $$('[name=way]:checked').length === 1", "two ways")
    fits_window(a, "two ways")
    a.pick("Without internet")
    a.press("Cancel")
    a.check("Cancel goes nowhere", a.page() == "files", a.page())
    to_way(a, words="Without internet")
    a.expect("the licence comes with the size of this way", "/Apple-branded computers/.test(text('.panel')) && /about 16.[56] GB/.test(text('.panel')) && /free space/.test(text('.panel'))", "licence for all of it")
    a.js("window.__all = []; new MutationObserver(() => window.__all.push(text('.under'))).observe($('#page'), { subtree: true, childList: true, characterData: true })")
    a.press("I understand, download from Apple", "macos")
    a.expect("the page says that it takes long", "/hours/.test(text('.extra')) && $$('.tasks .row').length === 3")
    fits_window(a, "all of macOS", ("usual", "smallest"))
    a.wait("on('Continue')", 60)
    a.expect("both parts count as one download from the start", "window.__all.some((s) => /[0-9.]+ of about 1[56].[0-9] GB/.test(s)) && !window.__all.some((s) => /[0-9] of 15.1 MB/.test(s))", "")
    a.expect("all of it is here", "/needs no internet/.test(text('.head p')) && $$('.tasks .past').length === 3")
    a.press("Continue", "usb")
    begin(a, 2)
    a.wait("on('Continue')", 90)
    area = a.home / "sticks/stick.area"
    a.expect("the stick is finished, and the page does not ask for internet", "/Your USB stick is ready/.test(text('.head h2')) && !/You need internet/.test(text('#page'))")
    a.check("the second part is on it", area.is_file() and b"InstallAssistant_springboard" in area.read_bytes())
    a.press("Continue", "key")
    a.pick("I have saved my key")
    a.press("Continue", "settings")
    a.press("Continue", "install")
    line = "text('#page').includes('Type /Volumes/Hackbook/go') && !/Choose Reinstall/.test(text('#page')) && !/downloads macOS/.test(text('#page'))"
    a.expect("the guide has the line to type, and not the button that needs internet", line)
    fits_window(a, "install without internet")
    a.click(a.js("return $$('.numbered details').find((d) => d.textContent.includes('/Volumes/')).querySelector('summary')"))
    fits_window(a, "the line to type")

    # The other way: such a stick also works with internet.
    a.press("Build", "files")
    a.press("Continue", "sheet")
    a.expect("the last choice is remembered", "$('[name=way]:checked').value === 'true'")
    a.press("Cancel")
    to_way(a, "macos")
    a.wait("on('Continue')", 30)
    a.press("Continue", "usb")
    a.expect("the stick from before is still known", "on('Continue')")


def real_stick_choice(a):
    """What the page shows while sticks and drives come and go."""
    old = ("old", "Kingston DataTraveler", 64)
    a.plug((*old, 1, {}), ("disk", "Backup Drive", 2000, 1, {"removable": False}))
    to_macos(a)
    a.wait("on('Continue')", 30)
    a.press("Continue", "usb")
    a.wait("$('.stick')")
    a.expect("a stick that was there before has to be plugged in again", "/Take it out and put it back in/.test(text('.stick.off')) && !$('.stick input') && off('Make USB Stick...')")
    a.expect("a drive that is no stick is only counted", "/1 other drive is hidden/.test(text('.know')) && !/Backup Drive/.test(text('#page'))")
    fits_window(a, "plug in again")
    a.press("Show Them...", "sheet")
    a.expect("the reason is told without a name", "/They often hold backups/.test(text('.panel')) && !/Backup Drive/.test(text('.panel'))", "why hidden")
    a.press("Cancel")
    a.plug((*old, 2, {}), ("disk", "Backup Drive", 2000, 1, {"removable": False}), ("locked", "Verbatim Store", 16, 2, {"readOnly": True}))
    a.wait("$$('.stick').length === 2 && $$('.stick input').length === 1")
    a.expect("a locked stick is shown with its reason and can't be chosen", "/This stick is locked.*small switch/.test(text('.stick.off')) && !$('.stick.off input, label.stick.off')")
    fits_window(a, "one good and one locked")
    a.click(".stick.off")
    a.expect("a click on it chooses nothing", "!$('.stick :checked') && off('Make USB Stick...')")
    a.pick("Kingston")
    a.plug((*old, 2, {}), ("disk", "Backup Drive", 2000, 1, {"removable": False}), ("safe", "Private Stick", 32, 3, {"encrypted": True}), ("small", "Tiny Stick", 1, 3, {}), ("large", "Large Stick", 1000, 3, {}))
    a.wait("$$('.stick').length === 4")
    a.expect("the choice stays when others come", "/Kingston/.test(plain($('.stick :checked').closest('.stick').textContent)) && on('Make USB Stick...')")
    a.expect("each blocked stick has its own reason", "['has a password', 'too small', 'very large'].every((t) => $$('.stick.off').some((s) => s.textContent.includes(t)))")
    fits_window(a, "many sticks")
    a.press("Make USB Stick...", "sheet")
    a.expect("an empty stick needs no word", "/This stick is empty/.test(text('.holds')) && !$('.saved') && off('Erase and Create') && text('.panel .primary') === 'Cancel'", "erase empty stick")
    a.key("Return", pause=.5)
    a.expect("Return cancels", "!sheet()")
    a.plug((*old, 3, {}))
    a.wait("$$('.stick').length === 1")
    a.expect("plugged in again it is a new stick, so nothing is chosen", "!$('.stick :checked') && off('Make USB Stick...')")
    a.press("Build", "files")
    to_way(a, "usb")
    a.wait("$('.stick.off')")
    a.expect("after the page was closed the stick has to come again", "/put it back in/.test(text('.stick.off'))")


def real_settings(a):
    """External drives for the installer, the downloads and the serial number, all from the Settings sheet.
    Everything is in the test's own home folder, also the copy of the downloads."""
    data, kept = a.home / "DATA_HOME/hackbook", a.home / "CACHE_HOME/hackbook/downloads/cache"

    def numbers():
        found = set()
        for p in (data / "builds").glob("*/EFI/OC/config.plist"):
            found.add(plistlib.loads(p.read_bytes())["PlatformInfo"]["Generic"]["SystemSerialNumber"])
        return found

    def row(words):
        return f"$$('.settings .row').find((r) => r.textContent.includes('{words}')).querySelector('button')"

    disk = ("disk", "Backup Drive", 2000)
    a.wait("/Hackbook 99.0.0 is available/.test(text('.edit')) && on('Get It...')")
    a.expect("the last question is kept, so that a day passes before the next", "Date.now() - Number(localStorage.getItem('asked')) < 60000 && localStorage.getItem('newest') === '99.0.0'")
    fits_window(a, "news")
    a.js("""const real = window.fetch;
        window.fetch = (url, ...rest) => String(url).endsWith("/show_newer_version") ? (window.__shown = true, Promise.resolve(new Response("null", { headers: { "Tauri-Response": "ok", "Content-Type": "application/json" } }))) : real(url, ...rest);""")
    a.click(".edit button")
    a.expect("the button opens the page of the new version", "window.__shown === true && !$('.panel')")
    a.press("Check This PC", "check")
    result(a)
    a.expect("the newer Hackbook is told on every page", "/Hackbook 99.0.0/.test(text('#sidebar .newer')) && !$('#sidebar .newer').disabled")
    fits_window(a, "news in the sidebar")
    a.js("window.__shown = false")
    a.click("#sidebar .newer")
    a.expect("its card opens the page of the new version", "window.__shown === true && !$('.panel')")
    a.press("Settings", "sheet")
    a.expect("without files there is no folder to open", f"{row('Startup files')}.disabled && !{row('Serial number')}.disabled")
    a.expect("external drives are hidden at first", "$('[data-act=external]').getAttribute('aria-checked') === 'false'")
    a.expect("pictures and logs are on at first", "$$('[data-act=pictures], [data-act=logs]').every((b) => b.getAttribute('aria-checked') === 'true')")
    a.click("[data-act=news]")
    a.expect("the question for new versions can be switched off", "$('[data-act=news]').getAttribute('aria-checked') === 'false' && localStorage.getItem('news') === 'off'")
    a.click("[data-act=news]")
    fits_window(a, "settings")
    a.expect("only one part of the settings is in view", "$('#part-general').checkVisibility({ visibilityProperty: true }) && !$('#part-files').checkVisibility({ visibilityProperty: true })")
    a.click("#tab-files")
    a.expect("the other part opens in the same place", "$('#tab-files').getAttribute('aria-selected') === 'true' && !$('#part-general').checkVisibility({ visibilityProperty: true })")
    fits_window(a, "settings files")
    a.click("[data-act=logs]")
    a.expect("the start logs can be switched off", "$('[data-act=logs]').getAttribute('aria-checked') === 'false' && localStorage.getItem('logs') === 'off'")
    a.click("[data-act=logs]")
    a.js("$('#tab-files').focus()")
    a.key("Left", pause=.2)
    a.expect("the arrow keys change the part", "document.activeElement.id === 'tab-general' && $('#tab-general').getAttribute('aria-selected') === 'true'")
    a.press("Set Up...")
    a.sheet("Connect an AI Agent")
    cli = Path(a.binary).with_name("hackbook-cli")
    if cli.is_file():
        a.expect("the command for Claude Code names the program", f"$('.command code').textContent === 'claude mcp add --scope user hackbook -- {cli} mcp'")
        a.expect("the text for other agents is right", f"JSON.parse($$('.command code')[1].textContent).mcpServers.hackbook.command === '{cli}'")
        a.wait("$$('.agents label').length === 4 && $$('.agents img').length === 2 && $$('.agents img').every((i) => i.complete && i.naturalWidth > 0)")
        fits_window(a, "agent")
        a.click(".command [data-copy]")
        a.expect("it can be copied", "$('.command [data-copy]').textContent === 'Copied' && getSelection().toString().startsWith('claude mcp add')")
        a.click(".agents label:nth-child(2)")
        a.expect("ChatGPT has its own steps", f"!$('#how-claude').checkVisibility({{ visibilityProperty: true }}) && $('#how-chatgpt').checkVisibility({{ visibilityProperty: true }}) && $$('#how-chatgpt code')[0].textContent === '{cli} mcp' && $$('#how-chatgpt code')[1].textContent === 'codex mcp add hackbook -- {cli} mcp'")
        fits_window(a, "agent ChatGPT")
        a.click(".agents label:nth-child(3)")
        a.expect("OpenCode has its own steps", f"$('#how-opencode').checkVisibility({{ visibilityProperty: true }}) && !$('#how-chatgpt').checkVisibility({{ visibilityProperty: true }}) && $$('#how-opencode code')[0].textContent === 'opencode mcp add hackbook --global -- {cli} mcp' && JSON.parse($$('#how-opencode code')[1].textContent).mcp.servers.hackbook.command[0] === '{cli}'")
        fits_window(a, "agent OpenCode")
        a.click(".agents label:nth-child(4)")
        a.expect("every other agent has a general guide", f"$('#how-others').checkVisibility({{ visibilityProperty: true }}) && !$('#how-opencode').checkVisibility({{ visibilityProperty: true }}) && $$('#how-others code')[0].textContent === '{cli} mcp' && JSON.parse($$('#how-others code')[1].textContent).mcpServers.hackbook.args[0] === 'mcp'")
        fits_window(a, "agent others")
    else:
        a.expect("without the program it says so", "/program for agents is missing/.test(text('.panel'))", "agent missing")
    a.press("Done")
    a.sheet("Settings")
    a.press("Done")
    a.press("Back", "welcome")
    to_macos(a)
    a.wait("on('Continue')", 30)
    a.press("Continue", "usb")
    a.plug((*disk, 1, {"removable": False}))
    a.wait("/hidden/.test(text('.know'))")
    a.expect("the page tells why it is hidden and how to show it", "/often hold backups/.test(text('.know')) && on('Show Them...') && !$('.stick')")
    fits_window(a, "external hidden")
    a.press("Show Them...", "sheet")
    a.expect("it says what can be lost", "/everything on it is erased, on all its partitions/.test(text('.panel')) && /inside this PC stay hidden/.test(text('.panel'))", "show external")
    a.press("Cancel")
    a.expect("Cancel changes nothing", "on('Show Them...') && !$('.stick')")
    a.press("Show Them...", "sheet")
    a.press("Show Them")
    a.wait("$('.stick')")
    a.expect("it does not look like a stick", "/Backup Drive/.test(text('.stick')) && !!$('.stick img[src*=hdd]')")
    fits_window(a, "external shown")
    a.plug((*disk, 2, {"removable": False}))
    a.wait("$('.stick [name=stick]')")
    a.expect("its card says that all of it is erased", "/All of it is erased/.test(text('.stick'))")
    fits_window(a, "external ready")
    a.expect("it is never chosen for the person", "!$('.stick :checked') && off('Make USB Stick...')")
    a.click(".stick")
    a.press("Make USB Stick...", "sheet")
    a.expect("even an empty external drive needs the tick and the word", "!!$('.saved') && off('Erase and Create') && /Backup Drive.*2 TB/.test(text('.panel h2')) && !!$('.panel .pic img[src*=hdd]')", "erase external")
    a.press("Cancel")
    a.press("Settings", "sheet")
    a.expect("the switch is on", "$('[data-act=external]').getAttribute('aria-checked') === 'true'", "settings on")
    a.click("[data-act=external]")
    a.expect("it goes off at once", "$('[data-act=external]').getAttribute('aria-checked') === 'false'")
    a.press("Done")
    a.wait("!$('.stick') && /hidden/.test(text('.know'))")
    a.press("Settings", "sheet")
    a.click("[data-act=external]")
    a.sheet("Show external")
    a.press("Show Them")
    a.sheet("Settings")
    a.expect("it is on again", "$('[data-act=external]').getAttribute('aria-checked') === 'true'")
    a.press("Done")
    a.wait("$('.stick')")
    a.plug((*disk, 3, {"removable": False, "pauseMillis": 40}))
    a.wait("$('.stick [name=stick]')")
    a.click(".stick")
    a.press("Make USB Stick...", "sheet")
    confirm(a)
    a.press("Erase and Create", "write")
    a.expect("the page speaks of a drive", "/Making the external drive/.test(text('.head h2')) && !/stick/i.test(text('.tasks')) && !!$('.stage img[src*=hdd]')")
    a.press("Settings", "sheet")
    a.expect("nothing can be changed while the drive is written", f"$('[data-act=external]').disabled && {row('Downloads')}.disabled && {row('Serial number')}.disabled")
    a.press("Done")
    a.wait("on('Continue')", 60)
    a.expect("and it is ready", "/Your external drive is ready/.test(text('.head h2')) && !/stick/i.test(text('.side') + text('#foot'))", "external finished")
    a.check("the external drive has the startup files", (a.home / "sticks/disk/EFI/OC/config.plist").is_file())

    first = numbers()
    a.check("the files have one serial number", len(first) == 1, len(first))
    a.press("Settings", "sheet")
    a.expect("the size of the downloads is shown", "/Downloads, [0-9]+ MB/.test(text('.panel'))")
    a.js(f"{row('Downloads')}.click()")
    a.sheet("Delete the downloads")
    a.press("Delete Downloads")
    a.sheet("Settings")
    a.expect("nothing is left to delete", f"/There are none to delete/.test(text('.panel')) && {row('Downloads')}.disabled")
    a.check("no download is left on the disk", not list(kept.glob("blobs/*/*")) and not list(kept.glob("recovery/*")))
    a.js(f"{row('Serial number')}.click()")
    a.sheet("Make a new serial number")
    a.expect("Return would cancel", "text('.panel .btn.primary') === 'Cancel'", "new serial number")
    a.press("Make New Number")
    a.sheet("The next files get a new number")
    a.press("Later")
    a.sheet("Settings")
    a.press("Done")
    a.check("the finished files keep their number", numbers() == first)
    a.check("the old number is kept under another name", sum(".old-" in p.name for p in (data / "identities").iterdir()) == 1)
    a.again("welcome")
    a.press("Check This PC", "check")
    result(a)
    a.press("Settings", "sheet")
    a.expect("the choice for external drives is kept", "$('[data-act=external]').getAttribute('aria-checked') === 'true'")
    a.press("Done")
    a.press("Back", "welcome")
    # The downloads come back, here from the folder of the other tests and not from the internet.
    shutil.copytree(DOWNLOADS / "hackbook", a.home / "CACHE_HOME/hackbook", ignore=shutil.ignore_patterns("temporary", ".lock"), dirs_exist_ok=True)
    to_build(a)
    a.press("Build", "build")
    built(a, "the build after everything was deleted")
    second = numbers()
    a.check("the new files have a new serial number", len(second - first) == 1, len(second))


def fault(a, number, kind, title, state, then="OK", **more):
    begin(a, number, fault=kind, **more)
    a.until(lambda: a.js("return !!sheet()"), 40, f"the end with {kind}")
    a.sheet()
    a.expect(f"{kind}: the text says what happened and what the stick is good for", f"/{title}/.test(text('.panel')) && /{state}/.test(text('.panel'))", f"fault {kind}")
    a.press(then, "usb")


def real_stick_faults(a):
    to_sticks(a)
    fault(a, 1, "busy", "The stick is in use", "Nothing on your computer or USB stick was changed")
    fault(a, 2, "format", "could not prepare the stick", "What was on the stick is gone")
    a.expect("nothing is called ready after a failure", "!on('Continue') && $$('#sidebar button').find((b) => /Install/.test(b.textContent)).disabled")
    fault(a, 3, "write", "could not write to the stick", "Do not start a PC with it")
    fault(a, 4, "damaged", "Some files on the stick are wrong", "Do not start a PC with it")
    a.wait(READY)
    a.click(".stick")
    a.plug((*STICK, 40, {}))
    a.js("buttons('Make USB Stick...')[0].click()")
    time.sleep(1.5)  # either the sheet comes, or the list was quicker and there is nothing to press
    if a.js("return !!sheet()"):
        a.expect("a stick that was changed meanwhile is not taken", "/The stick has changed/.test(text('.panel'))")
        a.press("OK")
    a.expect("the page can be used again", "!$('.stick :checked') && off('Make USB Stick...') && on('Back')")
    begin(a, 5, pauseMillis=60)
    a.wait("/Copying macOS/.test(text('.caption'))", 20)
    a.press("Stop", "sheet")
    a.plug()
    a.sheet("The connection to the stick was lost")
    a.expect("a stick that is pulled out while copying is told, and the other question is gone", "/Do not start a PC with it/.test(text('.panel')) && !buttons('Keep Going').length", "removed")
    a.press("OK", "usb")
    a.wait("$('.stage.empty')")
    begin(a, 6, fault="refused")
    a.on("usb")
    a.expect("where the system does not allow it, there is the way by hand", "/Not allowed/.test(text('.head h2')) && $$('.lines .row').length === 4 && on('Show macOS') && on('Show Files')")
    fits_window(a, "not allowed")
    a.press("Look Again")
    a.wait(READY)


def real_stick_stops(a):
    """Stop at each stage, closing the window, and an end in the middle."""
    to_sticks(a)
    begin(a, 1, pauseMillis=60)
    a.wait("/Copying macOS/.test(text('.caption'))", 20)
    a.press("Stop", "sheet")
    a.expect("Stop says what is lost", "/already gone/.test(text('.panel')) && text('.panel .primary') === 'Keep Going'", "stop copying")
    a.press("Keep Going")
    a.expect("Keep Going goes on", "document.documentElement.dataset.page === 'write' && !sheet()")
    a.press("Stop", "sheet")
    a.press("Stop")
    a.sheet("Stopped")
    a.expect("afterwards the state of the stick is told", "/Do not start a PC with it/.test(text('.panel'))", "stopped")
    a.press("OK", "usb")
    begin(a, 2, pauseMillis=3000)
    a.wait("off('Stop')", 15)
    a.expect("while it erases, Stop is off and says why", "/can't be stopped/.test(text('#foot p')) && /Erasing the stick/.test(text('.caption'))", "erasing")
    a.js("$('#lights button').click()")
    a.sheet("Stop making the stick?")
    a.press("Stop")
    a.sheet("can't be stopped right now")
    a.press("OK")
    a.check("closing the window while it erases changes nothing", a.page() == "write", a.page())
    a.plug()
    a.sheet("The connection to the stick was lost")
    a.press("OK", "usb")

    # The window is drawn again in the middle. The new page hears how the stick goes on.
    begin(a, 3, pauseMillis=40)
    a.wait("/Copying macOS/.test(text('.caption'))", 20)
    a.js("""const real = window.fetch;
        window.fetch = (url, ...rest) => String(url).endsWith("/redrawn") ? Promise.resolve(new Response("true", { headers: { "Tauri-Response": "ok", "Content-Type": "application/json" } })) : real(url, ...rest);
        document.body.replaceWith(document.body.cloneNode(true));
        return import(`/js/app.js?${Math.random()}`).then(() => 1);""")
    a.sheet("still being made")
    a.wait("/ of [0-9.]+ MB/.test(text('.panel .under'))")
    a.key("Escape", pause=.4)
    a.expect("the page tells how the stick goes on, and can't be closed yet", "off('OK') && Number($('.panel .meter').getAttribute('aria-valuenow')) > 0", "after a redraw")
    a.wait("on('OK')", 60)
    a.expect("and how it ended", "text('.panel h2') === 'Your USB stick is ready' && !$('.panel .meter')", "ready after a redraw")
    a.press("OK")

    # The program ends in the middle.
    a.again("welcome")
    a.press("Check This PC", "check")
    result(a)
    a.press("Open Last Files", "files")
    to_way(a, "macos")
    a.expect("macOS that is here needs no new yes", "!sheet()")
    a.wait("on('Continue')", 30)
    a.press("Continue", "usb")
    begin(a, 4, pauseMillis=60)
    a.wait("/Copying macOS/.test(text('.caption'))", 20)
    a.kill()
    a.start(a.binary, a.shell)
    a.sheet("last stick was not finished")
    a.expect("the next start says that the stick is not ready", "/not ready to use/.test(text('.panel'))", "interrupted")
    a.press("OK")
    a.again()
    time.sleep(.8)
    a.expect("it says so only once", "!sheet()")


def real_by_hand(a):
    """No UDisks2: a made-up PC without made-up sticks."""
    to_macos(a)
    a.wait("on('Continue')", 30)
    a.press("Continue", "usb")
    a.wait("$$('.lines .row').length === 4")
    a.expect("without the drive service there are four steps by hand", "/cannot see your USB sticks/.test(text('.head h2')) && /FAT32/.test(text('.lines')) && /com.apple.recovery.boot/.test(text('.lines')) && on('Show Files') && on('Show macOS')")
    fits_window(a, "by hand")
    a.press("Look Again")
    a.wait("$$('.lines .row').length === 4")
    a.press("Continue", "sheet")
    a.expect("Hackbook does not say that it has checked the stick", "/can't check a stick/.test(text('.panel'))", "made by hand")
    a.press("It Is Ready", "key")
    a.pick("Encryption is off")
    a.press("Continue", "settings")
    a.press("USB Stick", "usb")
    a.wait("$$('.lines .row').length === 4")


def real_gone(a):
    """The folder with the files is deleted while the program is open."""
    folders = lambda: [p.parent.parent for p in (a.home / "DATA_HOME/hackbook/builds").glob("*/EFI/OC")]
    to_macos(a)
    a.wait("on('Continue')", 30)
    a.press("Build", "files")
    folders()[0].rename(a.home / "moved")
    a.press("Show Files", "sheet")
    a.expect("files that are gone are offered again", "/not there any more/.test(text('.panel')) && text('.panel .primary') === 'Make the Files Again' && on('Not Now')", "gone")
    a.press("Not Now", "choose")
    a.expect("what is gone is not called finished", "$$('#sidebar button').find((b) => /Build/.test(b.textContent)).disabled")
    ask_build(a)
    a.press("Build", "build")
    built(a, "the build")
    a.press("Continue", "files")
    a.press("Choose macOS", "choose")
    folders()[0].rename(a.home / "moved too")
    a.press("Continue", "sheet")
    a.press("Use This Drive")
    a.sheet("Make the startup files again?")
    a.press("Make the Files Again", "build")
    built(a, "the build once more")
    a.press("Continue", "files")
    (folders()[0] / "EFI/OC/config.plist").write_text("changed")
    to_way(a, "usb")
    a.wait("on('Make the Files Again')")
    a.expect("changed files never go on a stick", "!$('.stick, .stage.empty') && /moved, deleted or changed/.test(text('.head'))", "files changed")
    a.press("Make the Files Again", "build")
    built(a, "the build after a change")


def real_cores(a):
    """Nobody could count the cores, and the files depend on their number."""
    a.press("Check This PC", "sheet")
    a.expect("the cores are asked, with where to find them", "text('.panel h2') === 'How many cores does the processor have?' && /Threads are another number/.test(text('.panel')) && /Ryzen 7 5800X/.test(text('.panel .note')) && off('Continue')", "cores")
    a.expect("the field has the focus", "document.activeElement.id === 'core-count'")
    for wrong in ("abc", "0", "-4", "1.5"):
        a.type("#core-count", wrong, clear=True)
        a.expect(f"{wrong} is no number of cores", "off('Continue')")
    a.press("Cancel")
    a.expect("Cancel leaves everything as it was", "!sheet() && $('html').dataset.page === 'welcome' && text('#sidebar .pc b') === 'This PC'")
    a.press("Check This PC", "sheet")
    a.press("I Don't Know", "check")
    result(a)
    fits_window(a, "cores not known")
    a.expect("without the number the result is honest", "/could not count the cores/.test(text('.head p')) && /won't guess/.test(text('.head p')) && !buttons('Continue').length")
    a.press("Enter Cores...", "sheet")
    a.type("#core-count", "999")
    a.key("Return", pause=.6)
    a.sheet("How many cores")
    a.expect("an impossible number is asked again, with the reason", "/can't have that many cores/.test(text('.panel')) && on(\"I Don't Know\") && $('#core-count').value === ''", "cores again")
    a.type("#core-count", "8")
    a.press("Continue")
    a.wait("on('Continue') && !sheet()")
    a.expect("with the number Hackbook can go on", "!buttons('Enter Cores...').length && /should be able|can run|may/.test(text('.head h2'))")
    signs = "$$('.parts .answer [role=img]').length"
    a.expect("the number stays visible, as an answer of the person", f"/5800X.*, 8 cores, as you told us/.test(text('.parts')) && on('Change Cores...') && {signs} === 0")
    fits_window(a, "cores told")
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.pick("EXAMPLE DATA 1TB")
    a.press("Check", "check")
    a.press("Change Cores...", "sheet")
    a.expect("the sheet names the number so far", "/You told Hackbook that it has 8/.test(text('.panel')) && !buttons(\"I Don't Know\").length", "change cores")
    a.type("#core-count", "16")
    a.press("Continue")
    a.sheet("Is 16 the number of cores?")
    a.expect("the number of threads brings a question", "/The name of this processor says 8 cores/.test(text('.panel')) && text('.panel .primary') === 'Enter Another Number'", "sixteen cores")
    a.press("Enter Another Number")
    a.sheet("How many cores")
    a.expect("the number is asked again", "$('#core-count').value === '' && off('Continue')")
    a.type("#core-count", "16")
    a.press("Continue")
    a.sheet("Is 16 the number of cores?")
    a.press("Yes, Use 16")
    a.wait("!sheet() && /16 cores, as you told us/.test(text('.parts'))")
    a.expect("a doubtful number has the caution sign", f"{signs} === 1")
    fits_window(a, "doubtful cores")
    a.press("Choose macOS", "terms")
    a.expect("everything is decided again, because the files depend on the number", "off('Continue') && !$('.agree input').checked")
    a.press("Check", "check")
    a.press("Change Cores...", "sheet")
    a.type("#core-count", "8")
    a.press("Continue")
    a.wait("!sheet() && /, 8 cores, as you told us/.test(text('.parts'))")
    a.expect("the right number takes the sign away", f"{signs} === 0")


def real_blocked(a):
    a.press("Check This PC", "check")
    result(a)
    fits_window(a, "blocked")
    a.expect("there is no Continue", "buttons('Continue').length === 0")
    a.expect("the part in the way is selected and marked in the picture", "/RX 7600/.test(plain($('.parts :checked').closest('.row').textContent)) && $$('.marks i').length === 1 && parseFloat($('.marks i').style.width) > 150")
    a.expect("the graphics are named as the reason", "/graphics/.test(text('.head h2')) && /RX 7600/.test(text('#page'))")


def real_other_chip(a):
    """The longest headlines of a PC that is refused."""
    a.press("Check This PC", "check")
    result(a)
    a.expect("the card is named as the reason", "/RX 580/.test(text('.head')) && !buttons('Continue').length && $$('.marks i').length === 1")
    fits_window(a, "other chip")


def real_radeon_test(a):
    """A card that Apple left out runs with our own test driver, in one version of macOS."""
    a.press("Check This PC", "check")
    result(a)
    a.expect("it is an experiment, and one can go on", "/experiment/.test(text('.head h2')) && buttons('Continue').length === 1")
    a.expect("the card says what is not proven", "/RX 6700/.test(text('#page')) && /Nobody has reported a picture on a real card yet/.test(text('#page'))")
    fits_window(a, "test driver")
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.expect("only Sequoia can be chosen", "$$('[name=version]').length === 1 && $('[name=version]:checked').value === 'sequoia' && /Experimental/.test(text('.cards5'))")
    a.expect("the caution is beside it", "/test driver/.test(text('.remarks'))")
    fits_window(a, "test driver, versions")


def real_opencore(a):
    a.press("Check This PC", "check")
    result(a)
    a.expect("the page says that this PC was started through OpenCore", "/OpenCore/.test(text('.head')) && !buttons('Continue').length")
    fits_window(a, "started through OpenCore")


def real_later(a):
    """macOS might run, but Hackbook can't make the files for any version."""
    a.press("Check This PC", "check")
    result(a)
    fits_window(a, "later")
    a.expect("the problem is on our side", "text('.head h2') === \"Hackbook can't set up this PC yet\" && /on our side/.test(text('.head p'))")
    a.expect("there is no Continue", "buttons('Continue').length === 0")


def real_not_yet(a):
    """An old card works by itself in the older versions, and with extra steps in the newer ones. It also has a note about the whole PC."""
    a.press("Check This PC", "check")
    result(a)
    a.press("Continue", "sheet")
    a.expect("a note about the PC comes before the first decision", "text('.panel p').length > 40", "note about the pc")
    a.press("Back")
    a.check("Back stays on the result", a.page() == "check", a.page())
    a.press("Choose macOS", "sheet")
    a.press("Continue", "terms")
    a.back("check")
    a.press("Continue", "terms")
    a.check("the notes come only once", a.page() == "terms", a.page())
    a.pick("I understand")
    a.press("Continue", "choose")
    a.expect("all nine versions can be chosen, and the newer ones say what they ask for", "$$('[name=version]').length === 9 && !$('.others') && /Sequoia.{0,20}Needs extra steps/.test(text('.cards5')) && /Tahoe.{0,20}Experimental/.test(text('.cards5'))")
    a.expect("one that needs nothing more is chosen", "['big-sur', 'catalina', 'mojave', 'high-sierra'].includes($('[name=version]:checked').value)")
    a.pick("EXAMPLE DATA 1TB")
    signs = "$$('.drives .warned').length"
    a.pick("Big Sur")
    a.expect("Big Sur may not show the drives", f"{signs} === 2 && /do not know the SATA port/.test(text('.remarks')) && /should see it/.test(text('.remarks'))")
    a.pick("Mojave")
    a.expect("the caution is gone with a version that it is not about", f"{signs} === 0 && !/do not know the SATA port/.test(text('.remarks'))")
    a.pick("Big Sur")
    fits_window(a, "not yet")


def real_bluetooth(a):
    """Bluetooth that is an experiment is told before the first decision."""
    a.press("Check This PC", "check")
    result(a)
    a.press("Continue", "sheet")
    a.expect("a note about the PC says it, and what to have ready", "/Bluetooth with .* is an experiment.*a mouse and a keyboard with a cable/.test(text('.panel'))", "note about bluetooth")
    fits_window(a, "note about bluetooth")
    a.press("Continue", "terms")


def real_many(a):
    """Six versions need two rows, and the warning about the drive still fits."""
    a.press("Check This PC", "check")
    result(a)
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.pick("EXAMPLE DATA 1TB")
    a.expect("the older versions stand beside the others, with the reason", "$$('[name=version]').length === 6 && /Not possible on this PC.*Mojave.*no working driver/.test(text('.cards5 .others')) && $('.remarks .note')")
    fits_window(a, "many")


def real_three(a):
    """Three drives, with a warning about each, still fit."""
    a.press("Check This PC", "check")
    result(a)
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.expect("three drives and a note are shown", "$$('[name=drive]').length === 3 && $('.remarks .note')")
    fits_window(a, "three drives")
    a.pick("EXAMPLE SSD 500")
    fits_window(a, "three drives chosen")


def real_missing(a):
    """Bluetooth and a fingerprint reader without a driver."""
    a.press("Check This PC", "check")
    result(a)
    row = "$$('.parts .row').at(-1)"
    a.expect("the headline tells the parts that will not work", "/Bluetooth and the fingerprint reader will not work/.test(text('.head p')) && !/Every part/.test(text('.head p'))")
    a.expect("the last row says what will not work", f"plain({row}.textContent) === 'Other partsBluetooth and the fingerprint reader Will not work'")
    a.wait("/fingerprint reader will not work/.test(text('#live'))")
    a.pick("Other parts")
    a.expect("its note explains it", "/What will not work.*Nothing changes in the system you use now/.test(text('.check .note'))")
    fits_window(a, "missing")
    a.pick("Drives")
    a.expect("the drives have their warning", "/do not know the SATA port/.test(text('.check .note'))")
    fits_window(a, "warning about a drive", ("usual",))


def no_check(a):
    """A system on which Hackbook can't check a PC, and one on which it can't make files."""
    show = """const real = window.__fetch ??= window.fetch, here = arguments[0];
        window.fetch = (url, ...rest) => String(url).endsWith("/system") ? Promise.resolve(new Response(JSON.stringify(here), { headers: { "Tauri-Response": "ok", "Content-Type": "application/json" } }))
          : String(url).endsWith("/open_report") ? (window.__asked = true, Promise.resolve(new Response("null", { headers: { "Tauri-Response": "ok", "Content-Type": "application/json" } }))) : real(url, ...rest);
        document.body.replaceWith(document.body.cloneNode(true));
        return import(`/js/app.js?${Math.random()}`).then(() => 1);"""
    a.js(show, {"check": True, "build": False, "note": {"title": "Hackbook can only check your PC here", "body": "It can't make the startup files on this system yet. For that, open Hackbook in Linux on this PC."}})
    fits_window(a, "only check")
    a.expect("a system without a build says so before the start", "/only check/.test(text('.welcome .note')) && on('Check This PC')")
    a.press("Check This PC", "check")
    result(a)
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.pick("EXAMPLE DATA 1TB")
    a.press("Continue", "sheet")
    a.press("Use This Drive")
    a.sheet("only check")
    a.press("OK")
    a.check("nothing is built there", a.page() == "choose", a.page())
    a.js(show, {"check": False, "build": False, "note": {"title": "Hackbook can't check this PC yet", "body": "The check works only in Linux and Windows for now. Open Hackbook in one of them on the PC that should run macOS."}})
    fits_window(a, "no check")
    a.expect("a system without a check says so before the start", "/can't check this PC/.test(text('.welcome .note')) && !buttons('Check This PC').length && !/Checking changes nothing/.test(text('#page'))")
    a.press("Open a Report...")
    a.wait("window.__asked")


def real_raid(a):
    a.press("Check This PC", "check")
    result(a)
    fits_window(a, "raid")
    a.expect("the drive mode is the one change", "/after one change/.test(text('.head h2')) && /VMD or RAID/.test(text('.check .note'))")


def real_questions(a):
    """A case that says nothing about its kind, and a PC that starts in the old mode."""
    a.press("Check This PC", "sheet")
    a.expect("the kind of PC is asked before the result", "text('.panel h2') === 'What kind of PC is this?' && off('Continue') && $('html').dataset.page === 'welcome'", "kind of pc")
    a.press("Cancel")
    a.expect("Cancel leaves everything as it was", "!sheet() && $('html').dataset.page === 'welcome' && text('#sidebar .pc b') === 'This PC'")
    a.press("Check This PC", "sheet")
    a.pick("Desktop PC")
    a.press("Continue", "check")
    result(a)
    a.expect("the old start mode is explained, with what to do", "text('.head h2') === 'Your PC starts in the old way' && /BIOS/.test(text('.head p')) && !buttons('Continue').length && on('Check Again')")
    fits_window(a, "old start mode")


def this_pc(a):
    """This computer. Its answer is not fixed, so only the pages are checked."""
    a.press("Check This PC", "check")
    result(a)
    fits_window(a, "this pc")
    if a.js("return on('Continue')"):
        a.press("Continue")
        a.settle()
        if a.js("return !!sheet()"):
            time.sleep(.4)
            a.shot("this pc notes")
            a.press("Continue", "terms")
        a.on("terms")
        a.pick("I understand")
        a.press("Continue", "choose")
        fits_window(a, "this pc choose")


def to_ports(a):
    a.press("Check This PC", "check")
    result(a)
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.pick("macOS 15")
    a.pick("EXAMPLE DATA 1TB")
    a.press("Continue", "sheet")
    a.press("Use This Drive")
    a.on("ports")


# ---------------------------------------------------------------- the editor
ROW = "$$('#page [data-path]').find((r) => plain(r.querySelector('b').firstChild.textContent) === "


def row(a, title, part=""):
    """A row of the editor, or a part of it."""
    return a.until(lambda: a.js(f"const r = {ROW}arguments[0]); return arguments[1] ? r?.querySelector(arguments[1]) : r", title, part), 4, f"the row {title} {part}")


def section(a, name):
    a.click(a.js("return $$('#sidebar button').find((b) => b.textContent.startsWith(arguments[0]))", name))
    a.wait(f"text('#toolbar h1') === '{name}'")
    a.settle()


def config(folder):
    return plistlib.loads((folder / "EFI/OC/config.plist").read_bytes())


def write_in(a, title, text):
    a.click(row(a, title, "input"))
    a.js("document.activeElement.select()")
    a.cmd("POST", f"/element/{row(a, title, 'input')[ELEMENT]}/value", {"text": text})


def private(a, what, *folders):
    """Serial numbers are on the screen only after a press."""
    numbers = {config(f)["PlatformInfo"]["Generic"][k] for f in folders for k in ("SystemSerialNumber", "MLB", "SystemUUID")}
    seen = a.js("return document.documentElement.innerHTML + $$('input').map((n) => n.value).join()")
    a.check(what, not any(n and n in seen for n in numbers))


def real_again(a):
    """Files whose drive is gone, old files that are made anew, and the marks in the sidebar for another macOS."""
    builds = a.home / "DATA_HOME/hackbook/builds"
    to_build(a)
    a.press("Build", "build")
    built(a, "the build")

    def last(then=None):
        a.again("welcome")
        a.press("Check This PC", "check")
        result(a)
        a.press("Open Last Files", then)

    # The drive that they were made for is not in the PC any more.
    disk = a.home / "system/sys/block/sdb"
    to = os.readlink(disk)
    disk.unlink()
    last("files")
    a.expect("the last files are there without their drive", "on('Edit...') && !sheet()")
    a.press("Edit...", "editor")
    a.expect("they can be changed all the same", "!sheet() && /macOS Sequoia/.test(text('#sidebar .file')) && !/invalid args/i.test(document.body.textContent)", "files without their drive")
    a.press("Close the Editor", "files")
    disk.symlink_to(to)

    # They are from an older Hackbook. The question comes once, and not again for the new ones.
    manifest, = builds.glob("*/build-manifest.json")
    manifest.write_text(json.dumps(json.loads(manifest.read_text()) | {"appVersion": "1.3.0", "opencoreVersion": "1.0.7"}))
    last()
    a.sheet("Build new startup files?")
    a.expect("it says what this PC gains", "/with Hackbook 1.3.0/.test(text('.panel')) && /OpenCore 1.0.8/.test(text('.panel .what'))", "build again")
    a.press("Build Again...")
    a.until(lambda: a.js("return !!sheet() && !/Build new startup files/.test(text('.panel h2'))"), 20, "the questions before the build")
    a.sheet()
    to_question(a)
    a.press("Build", "build")
    built(a, "the new build")
    a.press("Continue", "files")
    to_way(a)
    a.press("I understand, download from Apple", "macos")
    a.wait("on('Continue')", 40)
    a.press("Continue", "usb")
    a.wait("$('.stage.empty') && /Waiting/.test(text('.stage.empty'))")
    begin(a, 1)
    a.wait("on('Continue')", 60)
    a.press("After Installing", "works")
    time.sleep(1)
    a.expect("new files are not offered again", "!sheet()", "after new files")

    # macOS runs, and then the person looks at another one. What is finished belongs only to the first.
    marks = "$$('#sidebar button').filter((b) => /^step [234]$/.test(b.dataset.do))"
    a.again()
    a.on("return")
    a.click("[data-way=yes]")
    a.on("works")
    a.expect("everything before is finished", f"{marks}.length === 3 && {marks}.every((b) => !b.disabled && /finished/.test(b.getAttribute('aria-label')))")
    step(a, "Choose macOS")
    a.on("choose")
    a.pick("macOS 14")
    a.settle()
    a.expect("nothing is finished for another macOS", f"{marks}.every((b) => b.disabled && !b.getAttribute('aria-label'))", "another macOS")
    a.pick("macOS 15")
    a.pick("EXAMPLE DATA 1TB")
    a.settle()
    a.expect("the old choice brings everything back", f"{marks}.every((b) => !b.disabled && /finished/.test(b.getAttribute('aria-label')))", "the old choice again")


def real_editor(a):
    """Changes files that Hackbook has just made."""
    builds = a.home / "DATA_HOME/hackbook/builds"
    made = lambda: [p.parent.parent for p in builds.glob("*/EFI/OC")]
    to_build(a)
    a.press("Build", "build")
    built(a, "the build")
    a.press("Continue", "files")
    first, = made()
    before = {p: p.read_bytes() for p in first.rglob("*") if p.is_file()}
    a.press("Edit...", "editor")
    a.expect("our own files have no mistakes", "text('.head h2') === 'No mistakes found' && !$('.found') && /OpenCore 1.0.8/.test(text('#toolbar'))")
    a.expect("nothing can be saved or taken back yet", "off('Review and Save...') && off('Undo') && off('Redo') && /macOS Sequoia/.test(text('#sidebar .file'))")
    private(a, "the numbers are hidden", first)
    fits_window(a, "editor overview")

    section(a, "Start Options")
    place = a.js("return $$('#page [data-path]').indexOf(arguments[0])", row(a, "Show text while starting"))
    a.click(row(a, "Show text while starting", ".switch"))
    a.wait("text('#foot p') === '1 change is not saved yet.'")
    a.expect("a change is marked, and can be taken back", "on('Undo') && on('Review and Save...') && $$('#page em').length >= 1")
    a.click("#toolbar [data-do='undo']")
    a.wait("text('#foot p') === 'Nothing is changed until you save.' && on('Redo')")
    a.js("$('#page').focus()")
    a.key("z", "Ctrl", "Shift", pause=.3)
    a.expect("the keyboard brings it back", "/1 change/.test(text('#foot p')) && on('Undo') && off('Redo')")
    a.check("the row stays where it was", a.js("return $$('#page [data-path]').indexOf(arguments[0])", row(a, "Show text while starting")) == place)
    write_in(a, "Sound layout", "11")
    a.expect("a text that is being typed can be saved", "on('Review and Save...')")
    a.key("Return", pause=.3)
    a.expect("Return ends the typing and does not save", "!sheet() && /2 changes|1 change/.test(text('#foot p'))")
    count = a.js("return text('#foot p')")
    a.js("arguments[0].focus()", row(a, "Sound layout", "input"))
    a.key("z", "Ctrl", pause=.6)
    a.check("Ctrl+Z in a field is for the text and not for the last change", a.js("return text('#foot p')") == count, a.js("return text('#foot p')"))
    fits_window(a, "editor options")

    section(a, "Drivers")
    a.expect("each driver says what it does and which version it is", "$$('#page .rows')[0].querySelectorAll('[data-path]').length > 6 && /LiluVersion 1.7.2/.test(text('#page')) && /Makes the sound work/.test(text('#page'))")
    fits_window(a, "editor drivers")
    a.click("#toolbar [data-do='plus']")
    a.sheet("Add a driver")
    a.shot("add a driver")
    a.type(".filter", "nvmefix")
    a.expect("the search in the list works", "$$('.offers label').filter(seen).length === 1 && off('Add')")
    a.pick("NVMeFix")
    a.press("Add")
    a.wait("!sheet() && /NVMeFix/.test(text('#page .rows'))", 20)
    time.sleep(.4)
    a.check("nothing is written before it is saved", before == {p: p.read_bytes() for p in first.rglob("*") if p.is_file()} and made() == [first])
    a.click(row(a, "NVMeFix", "[data-go]"))
    a.wait("text('.head h2') === 'NVMeFix'")
    a.expect("the page of a driver leads back, and moves it", "/Drivers/.test(text('.up')) && on('Move Up') && off('Move Down') && on('Remove...')")
    a.press("Move Up")
    a.wait("on('Move Down')")
    fits_window(a, "editor driver")
    a.click("[data-up]")
    a.wait("text('.head h2') === 'Drivers'")
    a.expect("it is one place higher", "plain([...$$('#page .rows')[0].querySelectorAll('[data-path] b')].at(-2).firstChild.textContent) === 'NVMeFix'")

    a.type("#sidebar .search input", "boot menu")
    a.type("#sidebar .search input", "timeout", clear=True)
    a.wait("/Results for/.test(text('.head h2')) && /Wait in the start menu/.test(text('#page'))")
    a.expect("the search says where a setting is", "/OpenCore itself › Start menu/.test(text('#page'))")
    fits_window(a, "editor search")
    write_in(a, "Wait in the start menu", "many")
    a.key("Return")
    a.sheet("can't be changed")
    a.press("OK")
    a.expect("a wrong number is refused, and the old one is there again", "$$('#page .field.number').every((n) => /^-?[0-9]+$/.test(n.value))")
    write_in(a, "Wait in the start menu", "9")
    a.press("Review and Save...")
    a.wait("sheet()", 40)
    a.sheet("Save ")
    a.shot("review")
    a.expect("every change is listed, with what it was", "/Wait in the start menu/.test(text('.changes')) && /→is now9|→ ?9/.test(text('.changes')) && /NVMeFix/.test(text('.changes'))")
    a.expect("OpenCore's own check was asked", "/own check found no mistakes/.test(text('.panel'))")
    a.press("Keep Editing")
    a.expect("nothing is lost by that", "on('Review and Save...') && !sheet()")

    a.press("Close the Editor")
    a.sheet("Close without saving")
    a.press("Cancel")
    a.press("Review and Save...")
    a.wait("sheet()", 40)
    a.sheet("Save ")
    a.press("Save")
    a.sheet("Saved")
    a.expect("it says that a stick has to be made again", "/make it again/.test(text('.panel'))")
    a.press("OK")
    second, = [f for f in made() if f != first]
    new = config(second)
    a.check("the old files are as before", before == {p: p.read_bytes() for p in first.rglob("*") if p.is_file()})
    a.check("the new files have the changes", new["Misc"]["Boot"]["Timeout"] == 9 and any(k["BundlePath"] == "NVMeFix.kext" and k["Enabled"] for k in new["Kernel"]["Add"]) and (second / "EFI/OC/Kexts/NVMeFix.kext/Contents/Info.plist").exists())
    line = new["NVRAM"]["Add"]["7C436110-AB2A-4BBB-A880-FE41995C9F82"]["boot-args"].split()
    a.check("the start options are right", "-v" not in line and "alcid=11" in line, line)
    a.expect("everything is saved", "off('Review and Save...') && off('Undo')")

    a.press("Close the Editor", "files")
    a.press("Edit...", "editor")
    section(a, "Start Menu")
    a.expect("the other pages use the new files", "$$('#page .field.number')[0].value === '9'")
    section(a, "Overview")
    a.press("Show...")
    a.sheet("Go back")
    a.pick("The files before the first change")
    a.press("Go Back")
    a.sheet("The earlier files are back")
    a.press("OK")
    section(a, "Start Menu")
    a.expect("the first files are in use again", "$$('#page .field.number')[0].value !== '9'")
    a.press("Close the Editor", "files")
    a.press("Edit...", "editor")
    section(a, "Start Menu")
    a.expect("the other pages use them too", "$$('#page .field.number')[0].value !== '9'")
    section(a, "Overview")
    a.press("Show...")
    a.sheet("Go back")
    a.pick("From ")
    a.press("Go Back")
    a.sheet("The earlier files are back")
    a.press("OK")
    a.press("Close the Editor", "files")
    tries_page(a)
    a.click(a.js("return $$('.fold summary').at(-1)"))
    a.expect("the last tab has a way in too", "on('Edit...')")
    a.shot("way in")
    a.click(a.js("return $$('.fold summary')[0]"))
    a.click(a.js("return $$('.try button').find(seen)"))
    a.sheet("Make new files")
    a.expect("it warns that new files don't have the changes", "/changed yourself in the editor is not in the new files/.test(text('.panel'))")
    a.press("Cancel")
    a.again()
    a.expect("the first page has a way in", "on('Edit Startup Files...')")
    a.press("Edit Startup Files...", "sheet")
    a.expect("one set of files is offered, not every version of it", "$$('.offers label').length === 1 && /Sequoia.*in use/.test(text('.offers')) && /Changed/.test(text('.offers'))", "which files")
    a.press("Open", "editor")
    a.press("Close the Editor", "welcome")


def other_files(a):
    """Startup files that somebody else has made: OpenCore's own sample, with mistakes in it."""
    import zipfile
    archive = next(p for p in (DOWNLOADS / "hackbook/downloads/cache/blobs").rglob("*") if p.is_file() and 9e6 < p.stat().st_size < 12e6 and zipfile.is_zipfile(p) and "Docs/Sample.plist" in zipfile.ZipFile(p).namelist())
    stick = a.home / "My Stick"
    with zipfile.ZipFile(archive) as z:
        for name in ("BOOT/BOOTx64.efi", "OC/OpenCore.efi", "OC/Drivers/OpenRuntime.efi", "OC/Drivers/OpenHfsPlus.efi", "OC/Tools/OpenShell.efi"):
            file = stick / "EFI" / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(z.read(f"X64/EFI/{name}"))
        c = plistlib.loads(z.read("Docs/Sample.plist"))
    kext = stick / "EFI/OC/Kexts/Lilu.kext/Contents"
    (kext / "MacOS").mkdir(parents=True)
    (kext / "MacOS/Lilu").write_bytes(b"old")
    (kext / "Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier": "as.vit9696.Lilu", "CFBundleVersion": "1.6.0", "CFBundleExecutable": "Lilu"}))
    (stick / "EFI/OC/ACPI").mkdir()
    entry = lambda name: {"Arch": "x86_64", "BundlePath": f"{name}.kext", "Comment": "", "Enabled": True, "ExecutablePath": f"Contents/MacOS/{name}", "MaxKernel": "", "MinKernel": "", "PlistPath": "Contents/Info.plist"}
    c = {k: v for k, v in c.items() if not k.startswith("#")}
    c["Kernel"]["Add"] = [entry("WhateverGreen"), entry("Lilu")]
    c["ACPI"]["Add"], c["ACPI"]["Delete"], c["ACPI"]["Patch"] = [], [], []
    for d in c["UEFI"]["Drivers"]:
        d["Enabled"] = d["Path"] in ("OpenRuntime.efi", "OpenHfsPlus.efi")
    for d in c["Misc"]["Tools"]:
        d["Enabled"] = False
    c["Misc"]["Security"]["Vault"], c["DeviceProperties"]["Add"] = "Optional", {}
    (stick / "EFI/OC/config.plist").write_bytes(plistlib.dumps(c))
    (stick / "holiday.txt").write_text("mine")
    return stick


def real_editor_stick(a):
    """The files are changed between the build and the stick, so the stick has the changes. The editor opens it too."""
    to_build(a)
    a.press("Build", "build")
    built(a, "the build")
    a.press("Continue", "files")
    a.press("Edit...", "editor")
    section(a, "Start Menu")
    write_in(a, "Wait in the start menu", "7")
    a.key("Return", pause=.3)
    a.click("[aria-label='Close']")
    a.sheet("Close without saving")
    a.shot("close the window")
    a.press("Review and Save...")
    a.wait("sheet() && /^Save /.test(text('.panel h2'))", 40)
    a.sheet("Save ")
    a.press("Save")
    a.sheet("Saved")
    a.press("OK")
    a.press("Close the Editor", "files")
    to_way(a)
    a.press("I understand, download from Apple", "macos")
    a.wait("on('Continue')", 40)
    a.press("Continue", "usb")
    a.wait("$('.stage.empty') && /Waiting/.test(text('.stage.empty'))")
    begin(a, 1)
    a.wait("$('.panel') || !/Making|Writing/.test(text('.head h2'))", 60)
    a.until(lambda: on_stick(a, "EFI/OC/config.plist"), 40, "the files on the stick")
    a.wait("on('Continue') || on('Open the Guide') || $('.panel')", 60)
    a.shot("stick")
    a.check("the stick has the changed files", plistlib.loads(on_stick(a, "EFI/OC/config.plist"))["Misc"]["Boot"]["Timeout"] == 7)


def real_editor_care(a):
    """What could lose or change something unseen: quick hands, keys in the middle of typing, Stop, and damaged settings."""
    pick, stick = a.home / "pick.txt", other_files(a)
    file = stick / "EFI/OC/config.plist"
    c = plistlib.loads(file.read_bytes())
    del c["Misc"]["Boot"]["PickerVariant"]
    c["Kernel"]["Add"].reverse()                   # Lilu is first, as it should be
    apple = "7C436110-AB2A-4BBB-A880-FE41995C9F82"
    c["NVRAM"]["Delete"][apple] = ["one", "two", "three", "four"]
    file.write_bytes(plistlib.dumps(c))
    before = file.read_bytes()
    twice = lambda at: a.js("for (const detail of [1, 2]) arguments[0].dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail }))", at)

    def open_stick():
        pick.write_text(str(stick))
        a.press("Edit Startup Files...", "sheet")
        a.press("Choose Folder...")

    open_stick()
    a.wait("document.documentElement.dataset.page === 'editor'")
    a.press("Get It")
    a.wait("!sheet() && !/WhateverGreen is missing/.test(text('#page'))", 20)
    time.sleep(.4)
    a.expect("a file that is only added is a change", "text('#foot p') === '1 change is not saved yet.' && on('Review and Save...')")
    a.press("Close the Editor")
    a.sheet("Close without saving 1 change")
    a.press("Cancel")
    a.press("Review and Save...")
    a.wait("sheet()", 40)
    a.sheet("Save 1 change")
    a.expect("the review names it", "/WhateverGreen.*File added/.test(text('.changes'))", "file added")
    a.press("Keep Editing")

    # Stop with the Escape key, at any moment.
    a.press("Update")
    a.key("Escape", pause=.1)
    a.wait("!sheet() && !$('#page').inert", 20)
    time.sleep(.5)
    stopped = a.js("return /newer version/.test(text('#page'))")
    changes = a.js("return text('#foot p')")
    a.check("after Stop the page shows what is there", changes.startswith("1 change is" if stopped else "2 changes are"), changes)
    time.sleep(1.5)
    a.check("nothing comes later", a.js("return text('#foot p')") == changes)
    if stopped:
        a.press("Update")
        a.wait("!sheet() && !/newer version/.test(text('#page'))", 20)
        time.sleep(.4)

    # Keys while something is being typed.
    section(a, "Start Menu")
    a.expect("a setting that is not in the file shows no value", "/Icon setPickerVariant/.test(text('#page')) && $$('#page .fixed').some((n) => n.textContent === 'Not set')", "not set")
    a.click(row(a, "Icon set", "[data-usual]"))
    a.wait("!$$('#page .fixed').some((n) => n.textContent === 'Not set')")
    write_in(a, "Wait in the start menu", "8")
    a.key("s", "Ctrl")
    a.wait("sheet()", 40)
    a.sheet("Save ")
    a.expect("the review has the value that was being typed", "/Wait in the start menu.*8/.test(text('.changes'))")
    a.press("Keep Editing")
    write_in(a, "Wait in the start menu", "many")
    a.key("w", "Ctrl")
    a.sheet("can't be changed")
    a.press("OK")
    a.expect("a wrong value keeps the window open", "document.documentElement.dataset.page === 'editor' && !sheet()")

    # Double clicks.
    section(a, "All Settings")
    twice(row(a, "Saved settings"))
    a.wait("text('.head h2') === 'Saved settings'")
    time.sleep(.5)
    a.expect("a double click opens only one place", "text('.up') === 'All Settings'")
    a.click(row(a, "Values to clear first"))
    a.wait("/Values for macOS/.test(text('#page'))")
    a.click(row(a, "Values for macOS"))
    a.wait("/three/.test(text('#page'))")
    a.shot("a list of words")
    twice(a.js("return $$('#page [data-remove]')[1]"))
    time.sleep(.6)
    a.check("a double click removes one line", a.js("return $$('#page .field').map((n) => n.value)") == ["one", "three", "four"], a.js("return $$('#page .field').map((n) => n.value)"))
    a.press("Add Line...")
    a.sheet("Add a line")
    a.type("#name", "five")
    a.press("Add")
    a.wait("!sheet() && $$('#page .field').some((n) => n.value === 'five')")

    a.press("Review and Save...")
    a.wait("sheet()", 40)
    a.sheet("Save ")
    a.press("Save" if a.js("return on('Save')") else "Save Anyway")
    a.sheet("Saved")
    a.press("OK")
    a.check("it is saved as it was shown", config(stick)["NVRAM"]["Delete"][apple] == ["one", "three", "four", "five"] and config(stick)["Misc"]["Boot"]["Timeout"] == 8)
    section(a, "Start Menu")
    a.expect("nothing asks for a second save", "off('Review and Save...')")

    # The very first change is still in the field when the window is closed.
    write_in(a, "Wait in the start menu", "3")
    a.key("w", "Ctrl")
    a.sheet("Close without saving 1 change")
    a.check("no errors before the window closes", not a.errors(), a.errors())
    a.press("Don't Save")
    end, gone = time.time() + 5, False
    while time.time() < end and not gone:
        try:
            a.js("return 1")
            time.sleep(.2)
        except (Problem, OSError):
            gone = True
    a.closed = gone
    a.check("the window closes after the answer", gone)


def real_editor_damaged(a):
    """Settings that nobody can read any more: an earlier version comes back."""
    pick, stick = a.home / "pick.txt", other_files(a)
    file = stick / "EFI/OC/config.plist"
    first = file.read_bytes()
    pick.write_text(str(stick))
    a.press("Edit Startup Files...", "sheet")
    a.press("Choose Folder...", "editor")
    section(a, "Start Menu")
    write_in(a, "Wait in the start menu", "8")
    a.press("Review and Save...")
    a.wait("sheet()", 40)
    a.sheet("Save 1 change")
    a.press("Save" if a.js("return on('Save')") else "Save Anyway")
    a.sheet("Saved")
    a.press("OK")
    a.press("Close the Editor", "welcome")
    file.write_bytes(b"broken")
    a.press("Edit Startup Files...", "sheet")
    a.press("Choose Folder...")
    a.sheet("The settings can't be read")
    a.expect("earlier versions are offered", "$$('.offers label').length === 1 && /The files before the first change/.test(text('.offers')) && off('Go Back')", "damaged")
    a.press("Cancel")
    a.check("Cancel changes nothing", file.read_bytes() == b"broken" and a.page() == "welcome")
    a.press("Edit Startup Files...", "sheet")
    a.press("Choose Folder...")
    a.sheet("The settings can't be read")
    a.pick("before the first change")
    a.press("Go Back", "editor")
    a.check("the settings are back", file.read_bytes() == first)
    a.press("Close the Editor", "welcome")


def real_editor_folder(a):
    """Changes files from elsewhere, where they are."""
    pick, stick = a.home / "pick.txt", other_files(a)
    state = lambda: {str(p.relative_to(stick)): p.read_bytes() for p in stick.rglob("*") if p.is_file()}
    before = state()
    a.press("Edit Startup Files...", "sheet")
    a.expect("without files of our own only a folder is offered", "!$('.offers') && text('.panel .primary') === 'Choose Folder...'")
    pick.write_text(str(a.home / "system"))
    a.press("Choose Folder...")
    a.sheet("No startup files here")
    a.shot("wrong folder")
    a.press("OK")
    pick.write_text(str(stick))
    a.press("Edit Startup Files...", "sheet")
    a.press("Choose Folder...", "editor")
    a.expect("the mistakes are found", "/things? needs? a look/.test(text('.head h2')) && /WhateverGreen is missing/.test(text('.found')) && $('#sidebar .many')")
    a.expect("newer drivers are offered", "/1 driver has a newer version/.test(text('#page'))")
    fits_window(a, "editor mistakes")

    section(a, "Mac Model")
    a.expect("there are no serial numbers", "/None yet/.test(text('#page'))|| /Hidden/.test(text('#page'))")
    a.click(a.js("return $('#page select')"))
    a.key("Escape")
    a.js("const s = $('#page select'); s.value = 'iMac20,1'; s.dispatchEvent(new Event('change', { bubbles: true }))")
    a.wait("$('#page select').value === 'iMac20,1' && on('Undo')")
    a.press("Make New Numbers...")
    a.sheet("Make new serial numbers")
    a.press("Make New Numbers")
    a.wait("!sheet() && $$('#page .fixed').filter((n) => n.textContent === 'Hidden').length === 4")
    fits_window(a, "editor mac")
    a.press("Show Numbers")
    a.wait("$$('#page .field.bytes').length === 4 && $$('#page .field.bytes')[0].value.length === 12")
    a.press("Hide Numbers")
    a.wait("!$('#page .field.bytes')")

    section(a, "Overview")
    a.press("Get It")
    a.wait("!sheet() && !/WhateverGreen is missing/.test(text('#page'))", 20)
    time.sleep(.4)
    a.press("Update")
    a.wait("!sheet() && !/newer version/.test(text('#page'))", 20)
    time.sleep(.4)
    for _ in range(12):
        if not a.js("return !!$('[data-fix]')"):
            break
        left = a.js("return $$('.found .row').length")
        adds = a.js("return $('[data-fix]').dataset.fix.startsWith('extra:')")
        a.click("[data-fix]")
        if adds:   # the list opens, because the new entry is off
            a.wait("$$('#page [data-path] .switch').at(-1)?.getAttribute('aria-checked') === 'false'")
            section(a, "Overview")
        a.wait(f"$$('.found .row').length < {left}")
    a.expect("one button each repairs them", "text('.head h2') === 'No mistakes found'", "repaired")

    section(a, "Hardware Tables")
    (a.home / "SSDT-MINE.aml").write_bytes(b"SSDT" + (44).to_bytes(4, "little") + bytes(36))
    pick.write_text(str(a.home / "holiday.txt"))
    a.click("#toolbar [data-do='plus']")
    a.wait("sheet()")
    a.sheet()
    a.press("OK")
    pick.write_text(str(a.home / "SSDT-MINE.aml"))
    a.click("#toolbar [data-do='plus']")
    a.wait("/SSDT-MINE/.test(text('#page'))")

    section(a, "Devices")
    fits_window(a, "editor devices")
    a.press("Add Device...")
    a.sheet("Add a device")
    a.type("#name", "PciRoot(0x0)/Pci(0x1f,0x3)")
    a.press("Add")
    a.wait("!sheet() && $$('.over h3').some((h) => h.textContent === 'Sound')")
    a.click(a.js("return $$('.rows').find((g) => g.getAttribute('aria-label') === 'Sound').querySelector('[data-add]')"))
    a.sheet("Add a value")
    a.type("#name", "layout-id")
    a.press("Bytes")
    a.shot("add a value")
    a.press("Add")
    a.wait("!sheet() && /layout-id/.test(text('#page'))")
    write_in(a, "Sound layout", "0B 00 00 00")
    a.key("Return", pause=.3)

    section(a, "Start Menu")
    a.click(row(a, "Where to look for systems", "[data-bits]"))
    a.sheet("Where to look")
    a.shot("bits")
    a.press("Cancel")
    fits_window(a, "editor menu")
    section(a, "All Settings")
    fits_window(a, "editor all")
    a.click(row(a, "Start system"))
    a.wait("text('.head h2') === 'Start system'")
    a.key("Left", "Alt", pause=.4)
    a.expect("the whole row opens, and the keyboard leads back", "text('.head h2') === 'All Settings'")

    a.check("nothing is written before it is saved", state() == before)
    a.press("Review and Save...")
    a.wait("sheet()", 40)
    a.sheet("Save ")
    a.shot("review")
    a.expect("OpenCore's own check agrees that they are repaired", "/own check found no mistakes/.test(text('.panel'))")
    a.press("Save" if a.js("return on('Save')") else "Save Anyway")
    a.sheet("Saved")
    a.press("OK")
    c, now = config(stick), state()
    a.check("the settings are changed where they are", c["PlatformInfo"]["Generic"]["SystemProductName"] == "iMac20,1" and c["ACPI"]["Add"][0]["Path"] == "SSDT-MINE.aml" and c["DeviceProperties"]["Add"]["PciRoot(0x0)/Pci(0x1f,0x3)"]["layout-id"] == b"\x0b\0\0\0")
    a.check("the new files are there, and other files are as before", "EFI/OC/ACPI/SSDT-MINE.aml" in now and now["EFI/OC/Kexts/Lilu.kext/Contents/MacOS/Lilu"] != b"old" and now["holiday.txt"] == b"mine" and now["EFI/OC/OpenCore.efi"] == before["EFI/OC/OpenCore.efi"])
    a.check("nothing is left over", not [n for n in now if "hackbook" in n.lower()], list(now))
    private(a, "the numbers are not on the page", stick)
    section(a, "Overview")
    a.press("Show...")
    a.sheet("Go back")
    a.shot("earlier versions")
    a.pick("before the first change")
    a.press("Go Back")
    a.sheet("The earlier files are back")
    a.press("OK")
    a.check("every file is as it was", state() == before)
    (stick / "EFI/OC/config.plist").write_bytes(before["EFI/OC/config.plist"] + b"\n")
    section(a, "Start Options")
    a.click(row(a, "Show text while starting", ".switch"))
    a.wait("on('Review and Save...')")
    a.press("Review and Save...")
    a.wait("sheet()", 40)
    a.sheet("Save ")
    a.press("Save" if a.js("return on('Save')") else "Save Anyway")
    a.until(lambda: a.js("return !!sheet() && text('.panel .primary') === 'OK'"), 10, "the answer")
    a.sheet()
    a.expect("files that another program has changed are not overwritten", "!/^Saved/.test(text('.panel h2'))", "changed by another program")
    a.press("OK")
    a.check("the change of the other program is still there", (stick / "EFI/OC/config.plist").read_bytes() == before["EFI/OC/config.plist"] + b"\n")
    a.press("Close the Editor")
    a.sheet("Close without saving")
    a.press("Don't Save", "welcome")
    logs = b"".join(p.read_bytes() for p in a.home.rglob("*.log"))
    a.check("no serial number is in a log", c["PlatformInfo"]["Generic"]["SystemSerialNumber"].encode() not in logs)

    # A file that is not in the list. Nobody knows if this PC needs it, so it is added switched off.
    (stick / "EFI/OC/ACPI/SSDT-OTHER.aml").write_bytes(b"SSDT" + (44).to_bytes(4, "little") + bytes(36))
    pick.write_text(str(stick))
    a.press("Edit Startup Files...", "sheet")
    a.press("Choose Folder...", "editor")
    a.expect("a file that is not in the list is told", "/SSDT-OTHER.aml is not in the list/.test(text('#page')) && !!$('[data-fix=\"extra:ACPI\"]')")
    a.click("[data-fix='extra:ACPI']")
    a.wait("/SSDT-OTHER.aml/.test(text('#page')) && !$('.found')")
    a.expect("the list opens, and the new entry is off", "$$('#page [data-path] .switch').at(-1).getAttribute('aria-checked') === 'false' && on('Undo')", "added to the list")
    a.press("Close the Editor")
    a.sheet("Close without saving")
    a.press("Don't Save", "welcome")


def old_opencore(kind, version):
    """A program that writes its version into REL-XXX-YYYY-MM-DD, as OpenCore does. It holds nothing else."""
    file = bytearray(0x400)
    file[:2], file[0x3c], file[0x46] = b"MZ", 0x40, 1
    for at, number in ((0x58 + 12, 0x1000), (0x58 + 16, 0x200), (0x58 + 20, 0x200)):
        file[at:at + 4] = number.to_bytes(4, "little")
    a, b, c = version.replace(".", "").encode()
    file[0x300:0x313] = kind + b"-XXX-YYYY-MM-DD\0"
    file[0x210:0x219] = bytes([0x66, 0xc7, 5, 0x304 - 0x219, 0, 0, 0, a, b])
    file[0x220:0x222] = bytes([0xb0, c])
    file[0x230:0x236] = bytes([0x88, 5, 0x306 - 0x236, 0, 0, 0])
    return bytes(file)


def real_editor_update(a):
    """Files with an older OpenCore on a stick get the newest one, and the old ones come back."""
    stick = a.home / DRIVES["real-editor-update"][0]
    made = other_files(a)
    stick.parent.mkdir(parents=True, exist_ok=True)
    made.rename(stick)
    (stick / "EFI/OC/OpenCore.efi").write_bytes(old_opencore(b"DBG", "1.0.7"))
    (stick / "EFI/BOOT").mkdir(exist_ok=True)
    (stick / "EFI/BOOT/BOOTx64.efi").write_bytes(b"MZ" + "EFI\\OC\\OpenCore.efi".encode("utf-16le"))
    settings = config(stick)
    settings["Kernel"]["Quirks"].pop("DisableIoMapperMapping", None)
    settings["Misc"]["Boot"]["Timeout"] = 9
    missing = [driver for driver in settings["Kernel"]["Add"] if driver["BundlePath"] == "WhateverGreen.kext"]
    settings["Kernel"]["Add"].remove(missing[0])
    (stick / "EFI/OC/config.plist").write_bytes(plistlib.dumps(settings))
    before = files_of(stick)
    (a.home / "pick.txt").write_text(str(stick))
    a.press("Edit Startup Files...", "sheet")
    a.press("Choose Folder...", "editor")
    a.expect("the newer OpenCore is offered", "/OpenCore 1.0.8 is ready/.test(text('.fresh')) && /They have 1.0.7/.test(text('.fresh')) && /OpenCore 1.0.7/.test(text('#toolbar p'))")
    fits_window(a, "newer")
    # With another change that is not saved it waits.
    section(a, "Start Menu")
    write_in(a, "Wait in the start menu", "4")
    section(a, "Overview")
    a.press("Update...", "sheet")
    a.expect("other changes come first", "/Save your changes first/.test(text('.panel h2'))")
    a.press("OK")
    a.click("#toolbar [aria-label=Undo]")
    a.wait("off('Review and Save...')")
    a.press("Update...", "sheet")
    a.expect("the question says what happens", "text('.panel h2') === 'Update OpenCore to 1.0.8?' && /on the USB stick/.test(text('.panel p')) && /OpenCore 1.0.7 becomes 1.0.8/.test(text('.what')) && /version from before is kept/.test(text('.kept'))")
    fits_window(a, "question", ("usual",))
    a.press("Cancel")
    a.check("Cancel changes nothing", files_of(stick) == before)
    a.press("Update...", "sheet")
    a.press("Update")
    ended = "document.documentElement.dataset.page === 'updated' || (!!sheet() && on('OK'))"
    a.until(lambda: a.js(f"return {ended}"), 60, "the end of the update")
    a.on("updated")
    a.expect("files from elsewhere have no program that copies them", "/update the drive too/.test(text('.lines')) && !/Start without the stick/.test(text('.lines'))")
    a.expect("the stick is tried first", "text('.head h2') === 'Try it from the stick first' && $$('.lines .row').length === 3 && /SanDisk Ultra/.test(text('.stage')) && on('Undo the Update...')")
    fits_window(a, "updated")
    now = files_of(stick)
    a.check("OpenCore and the start program are new", all(len(now[name]) > 10000 for name in ("EFI/OC/OpenCore.efi", "EFI/BOOT/BOOTx64.efi")))
    a.check("the settings stay, and the missing one is there", config(stick)["Misc"]["Boot"]["Timeout"] == 9 and config(stick)["Kernel"]["Quirks"].get("DisableIoMapperMapping") is False)
    a.press("How to Restart...", "sheet")
    a.expect("it says how to start from the stick", "/SanDisk Ultra/.test(text('.panel'))")
    a.press("Done")
    a.click("#toolbar [aria-label=Back]")
    a.on("editor")
    a.expect("nothing newer is offered now", "!$('.fresh') && /OpenCore 1.0.8/.test(text('#toolbar p'))")
    a.press("Show...", "sheet")
    a.pick("before the first change")
    a.press("Go Back")
    a.sheet("The earlier files are back")
    a.press("OK")
    a.check("the files from before are back", files_of(stick) == before)
    a.wait("!!$('.fresh')")
    a.press("Update...", "sheet")
    a.press("Update")
    a.until(lambda: a.page() == "updated", 60, "the end of the update")
    a.on("updated")
    a.press("Undo the Update...", "sheet")
    a.press("Go Back")
    a.sheet("The earlier files are back")
    a.press("OK")
    a.check("undo brings the files back", files_of(stick) == before and a.page() == "editor", a.page())
    a.press("Close the Editor", "welcome")

    # A driver is missing, so macOS would not start: nothing is saved before the person has seen that.
    settings["Kernel"]["Add"] += missing
    (stick / "EFI/OC/config.plist").write_bytes(plistlib.dumps(settings))
    before = files_of(stick)
    a.press("Edit Startup Files...", "sheet")
    a.press("Choose Folder...", "editor")
    a.press("Update...", "sheet")
    a.press("Update")
    a.until(lambda: a.js("return !!sheet() && on('OK')"), 60, "the end of the update")
    a.sheet("Look at the changes first")
    a.check("nothing is saved with a mistake in the files", files_of(stick) == before)
    a.press("OK")
    a.wait("!!sheet() && on('Keep Editing')", 40)
    a.sheet("Save ")
    a.press("Keep Editing")
    a.expect("the update waits in the editor", "/OpenCore 1.0.8/.test(text('#toolbar p')) && on('Review and Save...')")
    a.press("Close the Editor", "sheet")
    a.press("Don't Save", "welcome")
    a.check("closing without saving leaves the files", files_of(stick) == before)


def real_graphics(a):
    """A card that needs one more step in macOS: what it means, the steps, and the way around it. Before that, files
    from an earlier Hackbook are offered again, because this PC gains something."""
    a.press("Check This PC", "check")
    result(a)
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.pick("macOS 15")
    a.pick("EXAMPLE DATA 1TB")
    a.press("Continue", "sheet")
    for _ in range(6):  # this card asks for more than one yes
        if a.js("return /Build the startup files/.test(text('.panel h2'))"):
            break
        a.press(next(b for b in ("Use This Drive", "Continue Anyway", "Yes, It Did") if a.js("return !!buttons(arguments[0]).length", b)))
        time.sleep(.6)
        a.wait("!!sheet()", 10)
        a.settle()
    a.sheet("Build the startup files")
    a.press("Build", "build")
    built(a, "a build for a card that Apple has dropped")
    made = next((a.home / "DATA_HOME/hackbook/builds").glob("*/build-manifest.json"))
    a.check("the stick gets the file for the graphics", bool(list(made.parent.glob("Set up the graphics*"))))

    # As if an earlier Hackbook had made them.
    said = json.loads(made.read_text())
    said["appVersion"], said["components"]["lilu"] = "1.0.0", "1.6.0"
    said["components"].pop("intelmausi")
    made.write_text(json.dumps(said))
    a.again()
    a.press("Check This PC", "check")
    result(a)
    a.wait("on('Open Last Files')")
    a.press("Open Last Files", "files")
    a.sheet("Build new startup files?")
    a.expect("only what this PC gains is told", "/with Hackbook 1.0.0/.test(text('.panel p')) && /two things/.test(text('.panel p')) && /A new driver, IntelMausi/.test(text('.what')) && /A newer version of Lilu/.test(text('.what')) && $$('.what .row').length === 2")
    fits_window(a, "build again")
    a.press("Keep Mine")
    a.press("After Installing", "works")
    time.sleep(.6)
    a.expect("the question comes only once", "!sheet()")

    a.expect("the picture needs one more step", "/One more step/.test(text('.checks .row:nth-child(1)'))")
    fits_window(a, "list", ("usual",))
    a.click(".checks .row:nth-child(1)")
    a.on("graphics")
    a.expect("it says why, and what it means", "text('.head h2') === 'Your graphics need one more step' && /GeForce GTX 770/.test(text('.head p')) && /OpenCore Legacy Patcher/.test(text('.head p')) && $$('.things .row').length === 3 && /is [0-9]{2,4} MB/.test(text('.things'))")
    a.expect("there is a macOS that needs none of it", "/still has the driver for this card/.test(text('.note')) && !!buttons('Use Big Sur Instead...').length")
    fits_window(a, "one more step")
    a.press("Show the Steps", "patch")
    a.expect("the steps name the file and the buttons", "['Set up the graphics', 'Post-Install Root Patch', 'Start Root Patching', 'Ignore', 'yes'].every((name) => $$('.lines .click').some((n) => n.textContent === name)) && /Build and Install OpenCore/.test(text('.never'))")
    fits_window(a, "steps")
    a.press("Done")
    a.on("works")
    a.sheet("Is the picture sharp and smooth?")
    a.press("No, It Isn't", "fix")
    a.expect("then other things help, and the steps stay near", "/graphics driver away/.test(text('.head p')) && on('Show the Steps')")
    fits_window(a, "after the steps", ("usual",))
    a.press("It Works Now", "works")
    a.again()
    a.press("Check This PC", "check")
    result(a)
    a.wait("on('Open Last Files')")
    a.press("Open Last Files", "files")
    time.sleep(.6)
    a.expect("after a restart it is not asked again", "!sheet()")
    a.press("After Installing", "works")
    a.expect("the answer is kept", f"{ROWS}[0] === 'Works'")
    a.click(".checks .row:nth-child(1)")
    a.sheet("Is the picture sharp and smooth?")
    a.press("No, It Isn't", "fix")
    a.press("Show the Steps", "patch")
    a.press("Back", "fix")
    a.back("works")

    # The start list of a real PC. The app knows that this one is made up, and asks nobody for a password.
    works(a, "Start without the stick", False, "fix")
    start_list(a, stays=True)
    a.again()
    a.press("Check This PC", "check")
    result(a)
    a.wait("on('Open Last Files')")
    a.press("Open Last Files", "files")
    a.press("After Installing", "works")
    a.expect("it has to be tried again after a change", f"{ROWS}[6] === 'Not tried'")
    works(a, "Start without the stick", False, "fix")
    a.expect("what was done is remembered", "on('Put First...') && on('Take Out...')")


def real_ports(a):
    """Somebody tries one USB socket after the other. The sockets are files in the made-up system."""
    pc = a.home / "system"
    rows = lambda: a.js("return $$('.sockets .row').map((r) => plain(r.querySelector('b').textContent) + ': ' + plain(r.querySelector('small').textContent))")
    live = lambda title: a.wait(f"text('.caption b') === {json.dumps(title)}", 6)
    saved = lambda: list((a.home / "DATA_HOME/hackbook").rglob("*.ports"))

    def move(old, new):
        if old:
            made_up_pc.unplug(pc, *old)
        if new:
            made_up_pc.plug(pc, *new)

    to_ports(a)
    a.expect("the page explains why, in plain words", "text('.head h2') === 'Try your USB sockets' && /15 ports of a USB controller, and this PC has one with 16/.test(text('.head p'))")
    a.check("it shows what to look for, and what is built in", rows() == ["5 more sockets: At the back, at the front or inside the PC.", "1 built-in device: Such as a camera or Bluetooth. Hackbook keeps them too."], rows())
    a.expect("nobody can go on with nothing, but can skip it", "off('Continue') && on('Skip') && on('Back') && $$('.pills i').length === 5 && !$('.pills .on')")
    fits_window(a, "ports empty")

    move(None, (2, 1))
    live("Found socket 1")
    a.expect("the first socket is found by itself", "on('Continue') && $$('.pills .on').length === 1")
    a.check("it says which one is in use", rows()[0] == "Socket 1: USB 3, Made Up Stick is plugged in", rows())
    a.wait("/Found socket 1/.test(text('#live'))")
    fits_window(a, "ports one")
    move((2, 1), (1, 4))
    live("Found socket 2")
    move((1, 4), (2, 1))
    live("This is socket 1")
    a.expect("the same socket again does not count twice", "$$('.pills .on').length === 2 && /tried it already/.test(text('.caption'))")

    a.press("Continue", "sheet")
    a.sheet("Did you try every socket?")
    a.expect("missing sockets are told, and going on is allowed", "/3 more/.test(text('.panel')) && on('Go On') && text('.panel .primary') === 'Keep Trying'", "ports missing")
    a.press("Keep Trying")
    a.check("nothing is saved yet", not saved(), saved())
    a.press("Back", "choose")
    move((2, 1), (2, 2))
    a.press("Continue", "sheet")
    a.press("Use This Drive")
    a.on("ports")
    live("Found socket 3")
    a.expect("the way back does not lose the sockets", "$$('.pills .on').length === 3")
    move((2, 2), (1, 3))
    live("Found socket 4")
    move((1, 3), (1, 5))
    live("All 5 sockets found")
    a.expect("everything fits, and the last place is asked for", "/9 of 15 ports are used. Everything fits/.test(text('#foot')) && /Is there another one/.test(text('.caption'))")
    fits_window(a, "ports all")

    a.press("Continue", "sheet")
    a.sheet("Did this PC start")
    a.check("the result is saved, without a name", len(saved()) == 1 and "Made Up" not in saved()[0].read_text(), saved())
    a.press("Yes, It Did")
    a.sheet("Build the startup files")
    a.press("Cancel")
    a.expect("after Cancel the sockets are known", "text('.head h2') === 'Your USB sockets are known' && on('Check Again') && on('Continue') && !buttons('Skip').length")
    fits_window(a, "ports known")
    a.press("Continue", "sheet")
    a.press("Build", "build")
    built(a, "the build with the sockets")
    made = lambda: sorted((a.home / "DATA_HOME/hackbook/builds").glob("*/EFI/OC/Kexts"), key=lambda p: p.stat().st_mtime)
    maps = lambda: [(p / "HackbookUSB.kext").is_dir() for p in made()]
    a.check("the map is in the files, and the general set-up is not", maps() == [True] and not (made()[0] / "UTBDefault.kext").exists(), maps())
    a.check("nothing in the map names a device", "Made Up" not in (made()[0] / "HackbookUSB.kext/Contents/Info.plist").read_text())

    a.press("Continue", "files")
    a.expect("the page of the files does not ask for a check any more", "!/USB ports may not work/.test(text('#page'))")
    a.press("Back", "build")
    a.press("Back", "ports")
    a.press("Continue", "files")
    a.check("the same result needs no new build", len(made()) == 1, made())

    move((1, 5), None)
    a.again("welcome")
    a.press("Check This PC", "check")
    result(a)
    a.press("Open Last Files", "files")
    tries_page(a)
    a.js("$$('.fold summary').at(-1).click()")
    a.press("Check or Choose USB Ports...", "ports")
    a.expect("the sockets are known after a restart", "text('.head h2') === 'Your USB sockets are known' && $$('.sockets .row').length === 6")
    a.press("Check Again")
    live("Waiting for the first socket")
    a.press("Skip", "sheet")
    if a.js("return /usual way/.test(text('.panel h2'))"):
        a.press("Yes, It Did")
    a.sheet("Build the startup files")
    a.check("Skip forgets the result", not saved(), saved())
    a.press("Build", "build")
    built(a, "the build without the sockets")
    a.check("the files have what the firmware says", maps() == [True, True] and not (made()[1] / "UTBDefault.kext").exists(), maps())


def real_ports_known(a):
    """The firmware names the sockets. Nobody has to try one, and the map is made by itself."""
    to_build(a)
    a.expect("the build comes right after the choice", "document.documentElement.dataset.page === 'choose'")
    a.press("Build", "build")
    built(a, "the build")
    made = lambda: sorted((a.home / "DATA_HOME/hackbook/builds").glob("*/EFI/OC/Kexts"), key=lambda p: p.stat().st_mtime)
    map_of = lambda at: plistlib.loads((made()[at] / "HackbookUSB.kext/Contents/Info.plist").read_bytes())["IOKitPersonalities"]["Controller 1"]
    numbers = lambda at: sorted(p["usb-port-number"][0] for p in map_of(at)["IOProviderMergeProperties"]["ports"].values())
    a.check("the driver of macOS reads the map", map_of(0)["IOClass"] == "AppleUSBHostMergeProperties" and not (made()[0] / "USBToolBox.kext").exists(), map_of(0))
    settings = plistlib.loads((made()[0].parent / "config.plist").read_bytes())
    a.check("and it is for the Mac model of the settings", map_of(0)["model"] == settings["PlatformInfo"]["Generic"]["SystemProductName"], map_of(0)["model"])
    a.check("with every socket and the camera, and never more than 15", len(numbers(0)) == 15 and {1, 2, 3, 4, 5, 6, 11, 12, 13} <= set(numbers(0)), numbers(0))
    a.press("Continue", "files")
    tries_page(a)
    a.js("$$('.fold summary').at(-1).click()")
    a.press("Check or Choose USB Ports...", "ports")
    a.expect("the page tells what was found", "text('.head h2') === 'Your USB sockets are known' && /found them by itself/.test(text('.head p')) && text('.caption b') === '5 sockets found'")
    rows = a.js("return $$('.sockets .row').map((r) => plain(r.querySelector('b').textContent) + ': ' + plain(r.querySelector('small').textContent))")
    a.check("in groups", rows == ["3 sockets: USB 3", "2 sockets: USB 2", "1 built-in device: Such as a camera or Bluetooth. Hackbook keeps them too."], rows)
    fits_window(a, "ports by itself")
    a.press("Continue", "files")
    a.check("the same files need no new build", len(made()) == 1, made())
    tries_page(a)
    a.js("$$('.fold summary').at(-1).click()")
    a.press("Check or Choose USB Ports...", "ports")
    a.press("Try Them")
    a.wait("text('.head h2') === 'Try your USB sockets' && off('Continue') && on('Skip')")
    made_up_pc.plug(a.home / "system", 2, 1)
    a.wait("text('.caption b') === 'Found socket 1'", 12)
    a.press("Continue", "sheet")
    a.press("Go On")
    a.sheet("Build the startup files")
    a.press("Build", "build")
    built(a, "the build with the tried socket")
    a.check("it is in new files", len(made()) == 2 and 11 in numbers(1), len(made()))


def real_ports_many(a):
    """Eight fast sockets and a camera are 17 ports. All of them work, two are slower, and the ones in use are fast."""
    pc = a.home / "system"
    files = lambda: list((a.home / "DATA_HOME/hackbook").rglob("*.sockets"))
    to_ports(a)
    a.expect("the page says once that some are slower", "text('.head h2') === 'Your USB sockets are known' && /Every socket works/.test(text('.head p')) && on('Continue') && on('Try Them') && /2 sockets are slower/.test(text('#foot'))")
    rows = a.js("return $$('.sockets .row').map((r) => plain(r.querySelector('b').textContent) + ': ' + plain(r.querySelector('small').textContent))")
    a.check("it tells how many", rows == ["6 sockets: USB 3", "2 sockets: USB 3. No room for the fast half, so they are slower in macOS.", "1 built-in device: Such as a camera or Bluetooth. Hackbook keeps them too."], rows)
    a.expect("and what gives more room", "/USB hub/.test(text('.note')) && /15 ports/.test(text('.note'))")
    fits_window(a, "ports some slower")
    a.press("Back", "choose")

    # Nobody is on the page. The stick goes in and out again.
    made_up_pc.plug(pc, 2, 8)
    until = time.time() + 25
    while time.time() < until and not any('"number":17' in f.read_text().replace(" ", "") for f in files()):
        time.sleep(.5)
    made_up_pc.unplug(pc, 2, 8)
    a.check("a socket in use is remembered by itself, without a name", len(files()) == 1 and '"number":17' in files()[0].read_text().replace(" ", "") and "Made Up" not in files()[0].read_text(), [f.read_text() for f in files()])

    a.press("Continue", "sheet")
    a.press("Use This Drive", "ports")
    a.press("Continue", "sheet")
    if a.js("return /usual way|Did this PC/.test(text('.panel h2'))"):
        a.press("Yes, It Did")
    a.sheet("Build the startup files")
    a.press("Build", "build")
    built(a, "the build")
    made = next((a.home / "DATA_HOME/hackbook/builds").glob("*/EFI/OC/Kexts/HackbookUSB.kext/Contents/Info.plist"))
    ports = plistlib.loads(made.read_bytes())["IOKitPersonalities"]["Controller 1"]["IOProviderMergeProperties"]["ports"]
    numbers = sorted(p["usb-port-number"][0] for p in ports.values())
    a.check("every socket is in the map, and the one that was used is fast", len(numbers) == 15 and set(range(1, 10)) <= set(numbers) and 17 in numbers, numbers)


def by_hand_pc(root):
    """Eight sockets, one of them USB-C and one only for USB 2, a camera, and ten ports that the BIOS calls unused. 26 in all."""
    return made_up_pc.sockets(made_up_pc.desktop(root, skylake=True, wifi="8086:2723"), pairs=[(1, 1), (2, 2), (3, 3), (4, 4), (5, 5), (6, None), (7, 6), (8, 7)], count=(16, 10), type_c=(3,))


def three_controllers(root):
    """All ports of the first controller but one are unused, a card has two sockets, and nobody can tell the ports of another card apart."""
    made_up_pc.sockets(made_up_pc.desktop(root, skylake=True, wifi="8086:2723"), pairs=[], count=(10, 6))
    made_up_pc.sockets(root, where=made_up_pc.usb_card(root, 0), buses=(3, 4), pairs=[(1, 1), (2, 2)], count=(2, 2), built_in=False, type_c=(2,))
    return made_up_pc.sockets(root, where=made_up_pc.usb_card(root, 1, "1106:3483"), buses=(5, 6), pairs=[(1, 1), (2, 2)], count=(2, 2), built_in=False, numbers=False)


PORTS = """const cell = (r, half) => { const b = r.querySelector(`[data-half=${half}]`); return b ? (b.getAttribute("aria-checked") === "true" ? "on" : "off") + (b.ariaDisabled === "true" ? ", locked" : "") : "-"; };
    return $$(".socket").map((r) => [r.querySelector(".name").value, plain(r.querySelector("small").textContent), plain(r.querySelector(".plug").textContent), cell(r, "usb2"), cell(r, "usb3")]);"""


def table(a):
    """The rows of the open table by their names: what is in it, plug, USB 2, USB 3."""
    return {name: rest for name, *rest in a.js(PORTS)}


def of_port(a, name, css):
    """A part of the row with this name."""
    return a.until(lambda: a.js("return $$('.socket').find((r) => r.querySelector('.name').value === arguments[0])?.querySelector(arguments[1])", name, css), 4, f"{css} of {name}")


def flip(a, name, half="usb2"):
    before = a.js("return arguments[0].ariaChecked", of_port(a, name, f"[data-half={half}]"))
    a.click(of_port(a, name, f"[data-half={half}]"))
    a.until(lambda: a.js("return arguments[0].ariaChecked", of_port(a, name, f"[data-half={half}]")) != before, 4, f"{half} of {name}")


def is_lit(a, name, seconds=6):
    a.until(lambda: a.js("return $('.socket.lit .name')?.value ?? null") == name, seconds, f"the light in the row {name}")
    a.settle()


def at_keys(a):
    """What has the keyboard: its label, and its text if it is a field."""
    return a.js("const at = document.activeElement; return [at.ariaLabel ?? label(at), at.value ?? '']")


CONTRAST = """const at = document.createElement("canvas").getContext("2d", { willReadFrequently: true }), row = $(".socket.lit");
    const paint = (...colors) => { for (const color of colors) { at.fillStyle = color; at.fillRect(0, 0, 1, 1); } return [...at.getImageData(0, 0, 1, 1).data].slice(0, 3); };
    const glow = (color) => color.map((v) => v / 255).map((v) => (v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4)).reduce((sum, v, i) => sum + v * [.2126, .7152, .0722][i], 0);
    const back = [getComputedStyle(document.getElementById("window")).backgroundColor, getComputedStyle(row.closest(".group")).backgroundColor, getComputedStyle(row, "::after").backgroundColor];
    return [...row.querySelectorAll("small, small span, .name, .plug")].filter((one) => plain(one.textContent || one.value)).map((one) => {
      const [a, b] = [glow(paint(...back)), glow(paint(...back, getComputedStyle(one).color))].sort((x, y) => y - x);
      return [plain(one.textContent || one.value), Math.round((a + .05) / (b + .05) * 100) / 100];
    });"""


def easy_to_read(a, name):
    """The words in the row that is lit, on its blue ground."""
    for theme in ("light", "dark"):
        a.js("document.documentElement.dataset.theme = arguments[0]", theme)
        a.settle()
        words = a.js(CONTRAST)
        a.check(f"{name} can be read, {theme}", len(words) > 2 and min(ratio for _, ratio in words) >= 4.5, words)


def ask_to_close(a, title):
    """The window's own button to close it, and then Cancel."""
    a.click("[aria-label='Close']")
    a.sheet(title)
    a.expect("the safe answer keeps the window open", "text('.panel .primary') === 'Cancel'")
    a.press("Cancel")
    a.wait("!sheet()")
    time.sleep(.4)  # the second click of a double click would be ignored


def picture(a):
    return a.js("return text('.taken > b') + ', ' + $$('.places .on').length")


def real_ports_by_hand(a):
    """The person chooses the ports in a table, with the mouse and with the keyboard. The sticks are files in the made-up system."""
    pc = a.home / "system"
    saved = lambda: list((a.home / "DATA_HOME/hackbook").rglob("*.ports"))
    made = lambda: sorted((a.home / "DATA_HOME/hackbook/builds").glob("*/EFI/OC/Kexts/HackbookUSB.kext/Contents/Info.plist"), key=lambda p: p.stat().st_mtime)
    numbers = lambda at: {p["usb-port-number"][0]: p["usb-port-type"] for p in plistlib.loads(made()[at].read_bytes())["IOKitPersonalities"]["Controller 1"]["IOProviderMergeProperties"]["ports"].values()}

    to_ports(a)
    a.expect("the page offers both ways", "$$('#foot button').map(label).join() === 'Back,Try Them,Choose Yourself...,Continue'")
    a.press("Choose Yourself...")
    a.wait("$('.by-hand')")
    rows = table(a)
    a.check("every socket has a row", list(rows) == [f"Port {n}" for n in range(1, 10)], rows)
    a.check("with its plug and its halves", rows["Port 3"][1:] == ["USB-C", "on", "on"] and rows["Port 6"][1:] == ["USB-A", "on", "-"] and rows["Port 9"][:3] == ["Camera, built in", "Built in", "on"], rows)
    a.check("it begins with what fits", picture(a) == "15 of 15, 15" and rows["Port 8"][2:] == ["on", "off, locked"], rows)
    a.expect("there is no Skip, and what the BIOS calls unused is closed", "$$('#foot button').map(label).join() === 'Back,Use Automatic,Continue' && /^10 ports that the BIOS calls unused/.test(text('.fold-row')) && $$('.socket').length === 9")
    fits_window(a, "by hand")

    # No room, and then room.
    a.click(of_port(a, "Port 8", "[data-half=usb3]"))
    a.wait("$('.hint')")
    a.expect("a switch without room says why, also to a screen reader", "/^All 15 ports are taken ?Turn off another one first/.test(text('.hint'))")
    a.wait("/^All 15 ports are taken/.test(text('#live'))")
    fits_window(a, "by hand no room", ("usual",))
    a.key("Escape")
    a.check("and nothing has changed", a.js("return !$('.hint')") and picture(a) == "15 of 15, 15")
    flip(a, "Port 1")
    a.check("without USB 2 the whole socket is off", table(a)["Port 1"][2:] == ["off", "off"] and picture(a) == "13 of 15, 13", table(a)["Port 1"])
    flip(a, "Port 8", "usb3")
    a.check("now there is room for the fast half", picture(a) == "14 of 15, 14")
    a.expect("the place that is left is told", "/although there is room/.test(text('#foot'))")

    # A stick in a socket that is off.
    made_up_pc.plug(pc, 2, 1, "Red Stick")
    is_lit(a, "Port 1")
    a.expect("the row says that the socket is off", "text('.caption b') === 'This is Port 1' && /off in macOS/.test(text('.caption')) && /Red Stick, now/.test(text('.socket.lit'))")
    a.wait("/^This is Port 1/.test(text('#live'))")
    fits_window(a, "by hand off")
    a.click(of_port(a, "Port 1", "[data-offer]"))
    a.wait("$('.socket.lit [data-half=usb2]').ariaChecked === 'true'")
    a.check("Turn On takes what fits", table(a)["Port 1"][2:] == ["on", "off, locked"] and "Slower in macOS." in table(a)["Port 1"][0] and picture(a) == "15 of 15, 15", table(a)["Port 1"])
    a.check("and the keyboard goes on in the same row", at_keys(a)[0] == "USB 2, Port 1", at_keys(a))
    made_up_pc.unplug(pc, 2, 1)
    a.wait("/Used before/.test(text('.socket'))", 6)

    # A name, while a stick goes in.
    field = of_port(a, "Port 2", ".name")
    a.click(field)
    a.check("a click on a name takes all of it", a.js("return getSelection().toString() || arguments[0].value.slice(arguments[0].selectionStart, arguments[0].selectionEnd)", field) == "Port 2")
    for letter in "Front le":
        a.key(letter, pause=0)
    made_up_pc.plug(pc, 2, 6, "Blue Stick")
    a.until(lambda: a.js("return $('.socket.lit .name').value") == "Port 7", 6, "the light in the row Port 7")
    a.check("what is typed stays while another row lights up", at_keys(a) == ["Name of port 2", "Front le"], at_keys(a))
    for letter in "ft":
        a.key(letter, pause=0)
    a.key("Return")
    a.until(lambda: a.js("return $$('.name')[1].getAttribute('value')") == "Front left", 4, "the new name")
    a.check("Return keeps the name and does not leave the page", a.page() == "ports" and at_keys(a) == ["Name of port 2", "Front left"], at_keys(a))
    a.key("x")
    a.key("Escape")
    a.check("Escape brings the last name back", at_keys(a) == ["Name of port 2", "Front left"], at_keys(a))

    # A name in the closed part, and a stick right there.
    a.click("[data-unused]")
    a.wait("$$('.socket').length === 19")
    fits_window(a, "by hand all ports")
    a.click(of_port(a, "Port 12", ".name"))
    for letter in "In":
        a.key(letter, pause=0)
    made_up_pc.plug(pc, 1, 12, "Green Stick")
    a.until(lambda: a.js("return $('.socket.lit')?.dataset.place.includes('12')"), 6, "the light in the row Port 12")
    a.expect("the row has moved up into the list", "$$('.socket').indexOf($('.socket.lit')) === 9 && /^9 ports/.test(text('.fold-row'))")
    a.check("and its name is still being typed", at_keys(a) == ["Name of port 12", "In"], at_keys(a))
    for letter in "side":
        a.key(letter, pause=0)
    a.key("Tab")
    a.until(lambda: "Inside" in table(a), 4, "the name Inside")
    a.check("Tab keeps the name and goes on in the row", at_keys(a)[0] == "Plug of Inside: USB-A", at_keys(a))
    made_up_pc.unplug(pc, 1, 12)
    a.click("[data-unused]")
    a.wait("$$('.socket').length === 10")

    # A menu, while a stick goes in. All of it with the keyboard.
    a.js("arguments[0].focus()", of_port(a, "Port 4", ".plug"))
    a.key("Down")
    a.wait("$('.picks')")
    a.expect("the menu begins at the plug that is set", "document.activeElement.ariaChecked === 'true' && /^USB-A/.test(text('.picks :focus')) && $$('.picks button').length === 3")
    fits_window(a, "by hand menu", ("usual",))
    made_up_pc.unplug(pc, 2, 6)
    made_up_pc.plug(pc, 2, 2, "White Stick")
    time.sleep(2)
    a.expect("an open menu stays as it is", "$$('.picks button').length === 3 && /^USB-A/.test(text('.picks :focus'))")
    a.key("Down")
    a.key("Return")
    a.until(lambda: table(a)["Port 4"][1] == "USB-C", 4, "the new plug")
    a.check("the choice counts, and the keyboard is where it was", a.js("return !$('.picks')") and at_keys(a)[0] == "Plug of Port 4: USB-C", at_keys(a))
    is_lit(a, "Front left")
    a.key("Tab")
    a.check("Tab leads to the switches", at_keys(a)[0] == "USB 2, Port 4", at_keys(a))
    a.key(" ")
    a.until(lambda: table(a)["Port 4"][2:] == ["off", "off"], 4, "USB 2 of Port 4 off")
    a.key("Tab")
    a.key(" ")
    a.until(lambda: table(a)["Port 4"][2:] == ["on", "on"], 4, "USB 3 of Port 4 on, with USB 2")
    a.key("Tab", "Shift")
    a.key("Tab", "Shift")
    a.key("Return")
    a.wait("$('.picks')")
    a.key("Escape")
    a.check("Escape closes the menu and changes nothing", a.js("return !$('.picks')") and table(a)["Port 4"][1] == "USB-C" and at_keys(a)[0] == "Plug of Port 4: USB-C", at_keys(a))

    # Long names.
    a.click(of_port(a, "Port 5", ".name"))
    for letter in "WWWW MMMM WWWW MMMM WWWW MMMM WWWW":
        a.key(letter, pause=0)
    a.key("Return")
    a.until(lambda: a.js("return $$('.name')[4].getAttribute('value').length") == 29, 4, "a name with 30 letters")
    made_up_pc.unplug(pc, 2, 2)
    made_up_pc.plug(pc, 2, 5, "A Stick With a Very Long Name That Nobody Can Read in One Line")
    is_lit(a, a.js("return $$('.name')[4].value"))
    flip(a, a.js("return $$('.name')[4].value"))
    a.wait("$('[data-offer]')")
    flip(a, "Inside")
    fits_window(a, "by hand long names")

    # The question at Continue.
    a.press("Continue", "sheet")
    a.sheet("Turn these off in macOS?")
    a.expect("what is in use and off is asked for", "$$('.turned-off .row').length === 1 && /is in it/.test(text('.turned-off')) && /installer stick/.test(text('.panel .aside')) && text('.panel .primary') === 'Go Back'")
    fits_window(a, "by hand question")
    a.key("Return")
    a.wait("!sheet()")
    time.sleep(.4)  # the second click of a double click would be ignored
    a.check("the Return key goes back, and nothing is saved", a.js("return !!$('.by-hand')") and not saved(), saved())
    a.press("Back", "choose")
    ask_to_close(a, "Close without saving your USB ports")
    a.press("Continue", "sheet")
    a.press("Use This Drive", "ports")
    a.check("the way back does not lose the choice", {"Front left", "Inside"} <= set(table(a)), table(a))
    a.press("Continue", "sheet")
    a.press("Turn Off", "sheet")
    if a.js("return /usual way|Did this PC/.test(text('.panel h2'))"):
        a.press("Yes, It Did")
    a.sheet("Build the startup files")
    file = saved()[0].read_text() if len(saved()) == 1 else ""
    a.check("the choice is saved with its names, and names no device", "Front left" in file and "Inside" in file and "Stick" not in file, file)
    a.press("Cancel")
    a.expect("after Cancel the choice is shown", "text('.head h2') === 'You chose the USB ports yourself' && /Front left/.test(text('.sockets')) && $$('#foot button').map(label).join() === 'Back,Use Automatic,Choose Yourself...,Continue'")
    fits_window(a, "by hand saved")
    a.press("Continue", "sheet")
    a.press("Build", "build")
    built(a, "the build with the choice")
    ports = numbers(0)
    a.check("exactly the sockets of the table are in the map", 5 not in ports and 21 not in ports and {1, 2, 3, 4, 6, 7, 8, 9, 12} <= set(ports), ports)
    a.check("with their plugs", (ports[1], ports[2], ports[4], ports[9]) == (3, 3, 9, 255), ports)
    a.check("the map says that a person has made it, and has no names", b"HackbookPortsByHand" in made()[0].read_bytes() and b"Front left" not in made()[0].read_bytes() and b"Stick" not in made()[0].read_bytes())
    a.press("Continue", "files")
    a.js("$$('#page button').find((b) => /More/.test(label(b)))?.click()")
    a.wait("sheet()")
    a.expect("the files say what to do if a socket is dead", "/You chose the USB ports yourself/.test(text('.panel')) && /Use Automatic/.test($('.panel').textContent)", "by hand files")
    a.key("Escape")
    a.wait("!sheet()")
    time.sleep(.4)  # the second click of a double click would be ignored

    # It is opened again, also after a restart.
    a.press("Back", "build")
    a.press("Back", "ports")
    a.press("Choose Yourself...")
    a.wait("$('.by-hand')")
    a.press("Continue", "files")
    a.check("nothing was changed, so no new files are made", len(made()) == 1, made())
    a.again("welcome")
    a.press("Check This PC", "check")
    result(a)
    a.press("Open Last Files", "files")
    tries_page(a)
    a.js("$$('.fold summary').at(-1).click()")
    a.press("Check or Choose USB Ports...", "ports")
    a.press("Choose Yourself...")
    a.wait("$('.by-hand')")
    a.check("switches, plugs and names are there again", {"Front left", "Inside"} <= set(table(a)) and table(a)["Port 4"][1] == "USB-C", table(a))
    a.expect("a socket that the person knows about gets no caution sign", "!$('.socket .care')")

    # New files, although the table is not finished. The way back leads to the files.
    flip(a, "Port 7")
    a.back("files")
    a.press("Try This...", "sheet")
    a.sheet("Build without your USB choice?")
    fits_window(a, "by hand not finished", ("usual",))
    a.press("Open USB Ports", "ports")
    a.check("the table is as it was", table(a)["Port 7"][2:] == ["off", "off"], table(a))
    flip(a, "Port 7")

    # Another choice, Cancel, and the way on: the old files must not come back without a word.
    flip(a, "Port 7")
    a.press("Continue", "sheet")
    if a.js("return /Turn these off/.test(text('.panel h2'))"):
        a.press("Turn Off", "sheet")
    a.press("Cancel")
    old_files(a)
    a.again("welcome")
    a.press("Check This PC", "check")
    result(a)
    a.press("Open Last Files", "files")
    old_files(a)
    fits_window(a, "by hand old files", ("smallest", "usual"))

    # A keyboard in a socket that is off.
    made_up_pc.plug(pc, 2, 6, "Desk Keyboard", "03 01 01")
    tries_page(a)
    a.js("$$('.fold summary').at(-1).click()")
    a.press("Check or Choose USB Ports...", "ports")
    a.expect("the page of the choice says that the keyboard is dead", "text('.head h2') === 'You chose the USB ports yourself' && $$('.sockets .row.care').some((r) => /^Port 7 ?Desk Keyboard is in it, but it is off in macOS/.test(plain(r.textContent))) && /off in macOS/.test(text('#foot'))")
    fits_window(a, "by hand keyboard off")

    a.press("Use Automatic", "sheet")
    a.sheet("Go back to the automatic map?")
    a.press("Cancel")
    a.wait("!sheet()")
    a.check("Cancel changes nothing, and opens no table", len(saved()) == 1 and a.js("return !$('.by-hand') && text('.head h2') === 'You chose the USB ports yourself'"), saved())
    a.press("Choose Yourself...")
    a.wait("$('.by-hand')")
    a.expect("so does the table", "/^Port 7 is off in macOS/.test(text('.caption b')) && /Off in macOS/.test(text('.socket:has(.care)'))")
    fits_window(a, "by hand keyboard in the table")
    a.press("Continue", "sheet")
    a.sheet("Leave these off in macOS?")
    a.press("Leave Off", "sheet")
    a.press("Cancel")
    a.press("Choose Yourself...")
    a.wait("$('.by-hand')")
    a.expect("nobody asks twice", "!$('.socket .care')")
    made_up_pc.unplug(pc, 2, 6)

    # An update of the BIOS takes the numbers of the ports away. The choice is not used, and the person hears it.
    numbered = list((pc / "sys/devices").rglob("firmware_node/adr"))
    for file in numbered:
        file.rename(file.with_name("adr.away"))
    a.again("welcome")
    a.press("Check This PC", "check")
    result(a)
    a.press("Open Last Files", "files")
    tries_page(a)
    a.js("$$('.fold summary').at(-1).click()")
    a.press("Check or Choose USB Ports...", "ports")
    a.expect("without numbers the page says what became of the choice", "/^Your own USB choice does not fit any more/.test(text('.hints .note')) && /Your choice is kept/.test(text('.hints')) && $$('#foot button').map(label).join() === 'Back,Continue'")
    a.check("and the choice is still there", len(saved()) == 1 and "Front left" in saved()[0].read_text(), saved())
    fits_window(a, "by hand no numbers")
    for file in numbered:
        file.with_name("adr.away").rename(file)
    a.back("files")
    a.js("$$('.fold summary').at(-1).click()")
    a.press("Check or Choose USB Ports...", "ports")
    a.wait("text('.head h2') === 'You chose the USB ports yourself'")
    a.press("Choose Yourself...")
    a.wait("$('.by-hand')")
    a.press("Use Automatic", "sheet")
    a.press("Use Automatic")
    a.wait("text('.head h2') === 'Your USB sockets are known'")
    a.check("Use Automatic forgets the choice", not saved() and a.js("return on('Choose Yourself...')"), saved())
    a.press("Continue", "sheet")
    if a.js("return /usual way|Did this PC/.test(text('.panel h2'))"):
        a.press("Yes, It Did")
    a.sheet("Build the startup files")
    a.press("Build", "build")
    built(a, "the automatic build")
    a.check("the new files have the automatic map", len(made()) == 2 and b"HackbookPortsByHand" not in made()[1].read_bytes() and len(numbers(1)) == 15, len(made()))


def old_files(a):
    """The files are from before the last choice. No way goes on with them without a question."""
    if a.page() == "ports":
        a.back("files")
    a.press("What to do next")
    a.expect("the page of the files says that they are old", "/USB ports have changed since/.test(text('.head'))")
    a.press("Continue", "sheet")
    a.sheet("Use files without your last USB choice?")
    a.expect("new files are the first answer", "text('.panel .primary') === 'Make New Files' && on('Use These Files')")
    a.press("Cancel")
    a.wait("!sheet()")
    time.sleep(.4)  # the second click of a double click would be ignored


def usb_maps(a):
    """The USB map of all finished files, the newest last: the numbers of its ports on the first controller, and whether the
    person has chosen them. None for files without one."""
    folders = sorted((a.home / "DATA_HOME/hackbook/builds").glob("*/EFI/OC/Kexts"), key=lambda p: p.stat().st_mtime)

    def read(info):
        if not info.is_file():
            return None
        info = plistlib.loads(info.read_bytes())
        ports = info["IOKitPersonalities"]["Controller 1"]["IOProviderMergeProperties"]["ports"].values()
        return sorted(p["usb-port-number"][0] for p in ports), "HackbookPortsByHand" in info
    return [read(folder / "HackbookUSB.kext/Contents/Info.plist") for folder in folders]


def kept_choice(a):
    """What Hackbook has saved about the USB ports, or nothing."""
    return next((f.read_text() for f in (a.home / "DATA_HOME/hackbook").rglob("*.ports")), None)


def files_page(a):
    """The files page, from another page of the same step or a later one."""
    if a.page() != "files":
        step(a, "Build")
        a.on("files")


def usb_ports(a):
    """From the finished files to the page USB Ports."""
    files_page(a)
    tries_page(a)
    a.js("$$('.fold summary').at(-1).click()")
    a.press("Check or Choose USB Ports...", "ports")


def open_table(a):
    usb_ports(a)
    if a.js("return !$('.by-hand')"):
        a.press("Choose Yourself...")
        a.wait("$('.by-hand')")


def choose_and_cancel(a, *names):
    """Turns these sockets off and saves that. The finished files stay as they are."""
    open_table(a)
    for name in names:
        flip(a, name)
    a.press("Continue", "sheet")
    if a.js("return /usual way|Did this PC/.test(text('.panel h2'))"):
        a.press("Yes, It Did")
    a.sheet("Build the startup files")
    a.press("Cancel")
    a.wait("!sheet()")
    time.sleep(.4)  # the second click of a double click would be ignored


def cancel(a):
    a.press("Cancel")
    a.wait("!sheet()")
    time.sleep(.4)  # the second click of a double click would be ignored


def last_opened(a):
    """The program starts again, and the person opens the last files."""
    a.again("welcome")
    a.press("Check This PC", "check")
    result(a)
    a.press("Open Last Files", "files")


OLD_FILES = "Use files without your last USB choice?"


def real_ports_old_files(a):
    """The person chooses the USB ports after the files were made. Every way to the stick asks, and every answer is kept."""
    pc = a.home / "system"
    # The BIOS does not number the ports yet, so there is no map in the files.
    numbered = list((pc / "sys/devices").rglob("firmware_node/adr"))
    for file in numbered:
        file.rename(file.with_name("adr.away"))
    to_build(a)
    a.press("Build", "build")
    built(a, "the build without numbers")
    a.check("there is no map in these files", usb_maps(a) == [None], usb_maps(a))
    a.press("Continue", "files")
    to_way(a)
    a.press("I understand, download from Apple", "macos")
    a.wait("on('Continue')", 40)
    a.press("Continue", "usb")
    for file in numbered:
        file.with_name("adr.away").rename(file)

    # The arrow in the toolbar.
    choose_and_cancel(a, "Port 1")
    choice = kept_choice(a)
    a.click("#toolbar [data-do=back]")
    a.on("files")
    a.click("#toolbar [data-do=back]")
    a.until(lambda: a.page() != "files", 4, "the page before the files")
    a.check("the arrow does not lead old files to the stick", a.page() not in ("usb", "macos"), a.page())
    files_page(a)

    # After a restart the program knows it too, although the files have no map to compare.
    last_opened(a)
    old_files(a)

    # Use These Files.
    a.press("Continue", "sheet")
    a.sheet(OLD_FILES)
    a.press("Use These Files", "sheet")
    a.sheet("How do you want to install macOS?")
    cancel(a)
    a.expect("the page of the files does not ask any more either", "!/USB ports|Continue asks/.test(text('.head'))", "use these files")
    a.check("the files and the choice are as they were", usb_maps(a) == [None] and kept_choice(a) == choice, usb_maps(a))
    step(a, "Choose macOS")
    a.on("choose")
    a.press("Continue", "sheet")
    a.press("Use This Drive", "files")
    a.press("Continue", "sheet")
    a.sheet("How do you want to install macOS?")
    a.pick("With internet")
    a.press("Continue")
    a.until(lambda: a.page() in ("macos", "usb"), 10, "the way to the stick")
    if a.page() == "macos":
        a.wait("on('Continue')", 40)
        a.press("Continue", "usb")

    # The step in the sidebar. Another choice makes the answer from before void.
    choose_and_cancel(a, "Port 2")
    choice = kept_choice(a)
    step(a, "USB Stick")
    a.sheet(OLD_FILES)
    cancel(a)
    a.check("Cancel stays on the page", a.page() == "ports", a.page())
    step(a, "USB Stick")
    a.sheet(OLD_FILES)
    a.press("Use These Files", "usb")
    a.check("the step goes on with the same files", usb_maps(a) == [None] and kept_choice(a) == choice, usb_maps(a))
    choose_and_cancel(a, "Port 3")
    step(a, "USB Stick")
    a.sheet(OLD_FILES)
    a.press("Make New Files", "sheet")
    a.sheet("Build the startup files")
    a.expect("the choice is used, so there is no word about it", "!/does not fit/.test(text('.panel'))")
    a.press("Build", "build")
    built(a, "the build with the choice")
    numbers, by_hand = usb_maps(a)[-1]
    a.check("new files have exactly the last choice", by_hand and len(usb_maps(a)) == 2 and not {1, 2, 3} & set(numbers) and {4, 5, 6, 7, 8, 9} <= set(numbers), numbers)
    a.press("Continue", "files")
    a.press("Continue", "sheet")
    a.sheet("How do you want to install macOS?")
    cancel(a)

    # An agent makes the new files while the window is open.
    choose_and_cancel(a, "Port 4")
    files_page(a)
    a.press("What to do next")
    a.expect("the files are old again", "/USB ports have changed since/.test(text('.head'))")
    line = lambda *words: json.loads(subprocess.run([Path(a.binary).parent / "hackbook-cli", *words, "--json"], env=a.env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=200).stdout)
    drive = next(d["id"] for d in line("check-pc")["drives"] if "EXAMPLE DATA" in d["name"])
    order = ("build-files", "--release", "sequoia", "--drive", drive, "--started-directly", "yes")
    made = line(*order, "--confirm", line(*order)["confirm"])
    a.check("the agent has made new files with the choice", made.get("built") and len(usb_maps(a)) == 3 and usb_maps(a)[-1][1] and 4 not in usb_maps(a)[-1][0], made)
    a.js("dispatchEvent(new Event('focus'))")
    a.wait("!/USB ports have changed since/.test(text('.head'))")
    a.press("Continue", "sheet")
    a.expect("nobody asks about files that have the choice", "text('.panel h2') === 'How do you want to install macOS?'")
    a.pick("With internet")
    a.press("Continue", "usb")

    # A new card, while the person is on the page with the sticks. The choice does not fit any more.
    made_up_pc.sockets(pc, where=made_up_pc.usb_card(pc, 0), buses=(3, 4), pairs=[(1, 1), (2, 2)], count=(2, 2), built_in=False)
    choice = kept_choice(a)
    a.wait("$('.stage.empty')")
    a.plug((*STICK, 1, {}))
    a.wait(READY)
    a.click(".stick")
    a.press("Make USB Stick...", "sheet")
    a.sheet("Your own USB choice does not fit any more")
    a.expect("before the erase it says why, and leads to the ports", "text('.panel .primary') === 'Open USB Ports' && on('Use These Files') && !buttons('Make New Files').length")
    cancel(a)
    a.check("nothing was written", not on_stick(a, "EFI/OC/config.plist"))
    last_opened(a)
    a.expect("after a restart the page says it too", "/your own choice in these files does not fit any more/.test(text('.head'))")
    fits_window(a, "choice does not fit", ("smallest", "usual"))
    a.press("Continue", "sheet")
    a.sheet("Your own USB choice does not fit any more")
    fits_window(a, "choice does not fit question", ("smallest", "usual"))
    a.press("Open USB Ports", "ports")
    a.expect("there the person can choose again", "/does not fit any more/.test(text('.hints .note')) && on('Choose Yourself...')")
    a.press("Continue", "sheet")
    if a.js("return /usual way|Did this PC/.test(text('.panel h2'))"):
        a.press("Yes, It Did")
    a.sheet("Build the startup files")
    a.expect("the last question says that the choice is not used", "/Your own USB choice does not fit any more/.test(text('.panel .note')) && /Your choice is kept/.test(text('.panel .note'))")
    fits_window(a, "build without the choice", ("smallest", "usual"))
    a.press("Build", "build")
    built(a, "the build after the card")
    a.check("these files have the automatic map, and the choice is kept", not usb_maps(a)[-1][1] and 1 in usb_maps(a)[-1][0] and kept_choice(a) == choice, usb_maps(a)[-1])
    a.press("Continue", "files")
    a.expect("the files say it too", "/Your own USB choice does not fit any more/.test(text('#page aside'))")
    a.press("Continue", "sheet")
    a.sheet("How do you want to install macOS?")


def close_from_outside(a):
    """What the taskbar does: it asks the window to close."""
    a.js("window.__TAURI_INTERNALS__.invoke('plugin:window|close', { label: 'main' }).catch(() => {}); return 1")


def real_ports_closing(a):
    """The table of the USB ports has changes that are not saved. The window asks once, whatever is going on, and nothing holds it."""
    pc = a.home / "system"
    title = "Close without saving your USB ports"
    x = lambda: a.click("[aria-label='Close']")
    to_ports(a)
    a.press("Continue", "sheet")
    if a.js("return /usual way|Did this PC/.test(text('.panel h2'))"):
        a.press("Yes, It Did")
    a.sheet("Build the startup files")
    a.press("Build", "build")
    built(a, "the build")
    a.press("Continue", "files")

    # A stick that does not answer. The switches work all the same, and so does closing.
    open_table(a)
    flip(a, "Port 1")
    made_up_pc.plug(pc, 2, 6, "Slow Stick")
    silent = made_up_pc.hub_of(pc, 2) / "2-6/product"
    silent.unlink()
    os.mkfifo(silent)
    time.sleep(2)
    flip(a, "Port 3")
    a.check("a switch works while a device does not answer", table(a)["Port 3"][2:] == ["off", "off"], table(a)["Port 3"])
    ask_to_close(a, title)
    close_from_outside(a)
    a.sheet(title)
    cancel(a)
    waiting = silent.rename(silent.with_name("silent"))
    silent.write_text("Slow Stick\n")
    waiting.write_text("Slow Stick\n")  # for the look that has begun
    is_lit(a, "Port 7", 12)
    flip(a, "Port 3")

    # The answer to a change does not come at all for a while.
    a.js("""const real = window.fetch;
        window.fetch = (url, ...rest) => {
          if (!String(url).endsWith("/choose_ports")) return real(url, ...rest);
          window.fetch = real;
          return new Promise((r) => setTimeout(r, 8000)).then(() => real(url, ...rest));
        };""")
    before = time.time()
    a.click(of_port(a, "Port 4", "[data-half=usb2]"))
    x()
    a.sheet(title)
    a.check("the window does not wait for the answer", time.time() - before < 6, time.time() - before)
    cancel(a)
    a.until(lambda: table(a)["Port 4"][2:] == ["off", "off"], 15, "the late answer")

    # Another question is open. It makes room for the one about closing.
    a.back("files")
    a.press("Try This...", "sheet")
    a.sheet("Build without your USB choice?")
    for ask in (x, lambda: close_from_outside(a)):
        ask()
        a.sheet(title)
        cancel(a)
        a.press("Try This...", "sheet")
        a.sheet("Build without your USB choice?")

    # Build Without It. It is not asked again until the table is on the screen.
    fits_window(a, "build without the table", ("smallest", "usual"))
    a.press("Build Without It", "sheet")
    a.sheet("Make new files with this change?")
    cancel(a)
    a.press("Try This...", "sheet")
    a.sheet("Make new files with this change?")
    a.press("Make New Files", "build")
    built(a, "the build without the table")
    a.check("the new files have the automatic map, and no choice is saved", len(usb_maps(a)) == 2 and not usb_maps(a)[1][1] and {1, 4} <= set(usb_maps(a)[1][0]) and not kept_choice(a), usb_maps(a))
    a.press("Continue", "files")
    open_table(a)
    a.check("the table still has its changes", [table(a)[name][2] for name in ("Port 1", "Port 3", "Port 4")] == ["off", "on", "off"], table(a))
    ask_to_close(a, title)

    # Don't Save keeps the choice from before.
    a.press("Continue", "sheet")
    if a.js("return /Turn these off/.test(text('.panel h2'))"):
        a.press("Turn Off", "sheet")
    if a.js("return /usual way|Did this PC/.test(text('.panel h2'))"):
        a.press("Yes, It Did")
    a.sheet("Build the startup files")
    cancel(a)
    choice = kept_choice(a)
    a.check("the choice is saved", choice and '"by_hand":[' in choice.replace(" ", ""), choice)
    open_table(a)
    flip(a, "Port 5")
    a.check("no errors before the window closes", not a.errors(), a.errors())
    x()
    a.sheet(title)
    a.press("Don't Save")
    end, gone = time.time() + 5, False
    while time.time() < end and not gone:
        try:
            a.js("return 1")
            time.sleep(.2)
        except (Problem, OSError):
            gone = True
    a.check("Don't Save closes the window", gone)
    a.check("and the choice from before is unchanged", kept_choice(a) == choice, kept_choice(a))
    last_opened(a)
    open_table(a)
    a.check("so the table begins with it", [table(a)[name][2] for name in ("Port 1", "Port 4", "Port 5")] == ["off", "off", "on"], table(a))


def real_ports_two_controllers(a):
    """Three USB controllers. Each has its own ports, and in one of them nobody can choose."""
    pc = a.home / "system"
    to_ports(a)
    a.expect("the sockets can also be tried", "text('.head h2') === 'Try your USB sockets' && on('Skip')")
    a.press("Choose Yourself...")
    a.wait("$('.by-hand.several')")
    a.expect("each controller has its own count", "$$('.controllers section').map((s) => text.call(null, '#' + (s.id = 'c' + s.dataset.same.slice(-1)) + ' .over')).join('; ') === 'USB controller 11 of 15 ports; USB controller 24 of 15 ports; USB controller 3macOS decides here'")
    a.expect("the last one says why nobody can choose there", "/Its ports can't be told apart/.test(text('.closed')) && !$('.closed button')")
    a.expect("Select counts for all of them", "$$('[data-select]').length === 1")
    fits_window(a, "controllers")

    made_up_pc.plug(pc, 3, 2, "USB2.0 Hub", "09", behind=["Red Stick"])
    is_lit(a, "Port 2")
    a.expect("what is in a hub is told", "text('.socket.lit small') === 'USB hub: Red Stick, now'")
    a.check("the picture shows the controller of the row", a.js("return text('.taken > b + span')") == "ports of controller 2" and picture(a) == "4 of 15, 4", picture(a))
    fits_window(a, "controllers lit")
    easy_to_read(a, "the row that is lit")
    a.check("a screen reader hears which Port 2 it is", a.js("return $('.socket.lit [data-half=usb2]').ariaLabel") == "USB 2, Port 2, USB controller 2" and a.js("return $('.socket.lit .name').ariaLabel") == "Name of port 2, USB controller 2", a.js("return $('.socket.lit').innerHTML"))
    a.check("the scroll bar does not cover the numbers", a.js("const list = $('.several .controllers'); return $$('.controllers .over').every((one) => one.getBoundingClientRect().right <= list.getBoundingClientRect().right - 12)"))
    made_up_pc.unplug(pc, 3, 2)

    flip(a, "Port 2")
    a.click("#page [data-place*='06:00.0'] [data-half=usb3]")
    a.until(lambda: picture(a) == "1 of 15, 1", 4, "only one port on the card")
    a.click("#page [data-place*='06:00.0'] [data-half=usb2]")
    a.wait("$('.hint')")
    a.expect("the last port of a controller stays on", "/^One port has to stay on/.test(text('.hint'))", "last port")
    a.check("and it is still on", picture(a) == "1 of 15, 1", picture(a))

    a.click("[data-select]")
    a.press("All That Fit")
    a.until(lambda: picture(a) == "4 of 15, 4", 4, "all ports of the card")
    a.click("[data-select]")
    a.press("Only Sockets That Were Used...", "sheet")
    a.sheet("Keep only the sockets that you have used?")
    a.expect("it says how many turn off, and Cancel is the safe answer", "/sockets? turns? off/.test(text('.panel')) && text('.panel .primary') === 'Cancel'")
    fits_window(a, "only used", ("usual",))
    a.press("Turn Them Off")
    a.until(lambda: picture(a) == "2 of 15, 2", 4, "only the socket that was used")
    on_card = lambda port: f"#page [data-same$='06:00.0 {port}'] [data-half=usb2]"
    a.click(on_card(1))
    a.until(lambda: picture(a) != "2 of 15, 2", 4, "the other socket of the card")
    a.click(on_card(2))
    a.wait(f"$(\"{on_card(2)}\").ariaChecked === 'false'")
    a.press("Continue", "sheet")
    a.sheet("Turn these off in macOS?")
    a.expect("the question names the controller too", "/^Port 2, controller 2/.test(text('.turned-off .row'))")
    a.press("Go Back")
    a.wait("!sheet()")
    time.sleep(.4)  # the second click of a double click would be ignored
    a.press("Use Automatic", "sheet")
    a.press("Use Automatic")
    a.wait("text('.head h2') === 'Try your USB sockets'")
    a.press("Choose Yourself...")
    a.wait("$('.by-hand')")
    a.press("Use Automatic")
    a.wait("text('.head h2') === 'Try your USB sockets'")
    a.check("without a change there is no question", a.js("return !sheet()"))


def real_ports_unknown(a):
    """The firmware does not number the ports, so there is nothing to check and nothing in the way."""
    to_build(a)
    a.expect("the build comes right after the choice", "document.documentElement.dataset.page === 'choose'")
    a.press("Cancel")


def double_click(a, name, gap=60):
    """A real double click with the mouse on a button."""
    a.settle()
    button = a.js("return buttons(arguments[0]).find((b) => !b.disabled)", name)
    steps = [{"type": "pointerMove", "duration": 0, "x": 0, "y": 0, "origin": button}]
    for pause in (0, gap):
        steps += [{"type": "pause", "duration": pause}, {"type": "pointerDown", "button": 0}, {"type": "pointerUp", "button": 0}]
    a.cmd("POST", "/actions", {"actions": [{"type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"}, "actions": steps}]})


def step(a, name):
    """Clicks a step in the sidebar."""
    a.click(a.js("return $$('#sidebar button').find((b) => label(b).startsWith(arguments[0]))", name))


def slow(a, command, millis):
    """From now on this command of the core takes longer, as on a slow PC."""
    a.js("""const real = window.fetch, [command, millis] = arguments;
        window.fetch = (url, ...rest) => (String(url).endsWith("/" + command) ? new Promise((r) => setTimeout(r, millis)).then(() => real(url, ...rest)) : real(url, ...rest));""", command, millis)


def to_question(a):
    """Answers every question up to the last one before the build."""
    for _ in range(6):
        if a.js("return /Build the startup files/.test(text('.panel h2'))"):
            return
        a.press(next(b for b in ("Use This Drive", "Yes, It Did", "Continue Anyway") if a.js("return on(arguments[0])", b)))
        a.sheet()


def guide_install(a):
    """From the guide, the step Install leads back to the installation."""
    walk(a, "after")
    step(a, "Guide")
    a.wait("text('#toolbar h1') === 'Guide'")
    a.settle()
    step(a, "Install")
    time.sleep(1)
    a.expect("the step Install works in the guide", "text('#toolbar h1') === 'Install' && /Install/.test($$('#sidebar [aria-current]').map(label).join())")


def real_no_way_around(a):
    """No way leads to a build without the questions about the drive and the build itself."""
    def made():
        return list((a.home / "DATA_HOME/hackbook/builds").glob("*/EFI"))

    to_ports(a)
    step(a, "Build")
    time.sleep(1)
    a.check("a click on the step where the person is starts nothing", a.page() == "ports" and not made(), a.page())
    a.press("Skip", "sheet")
    a.press("Yes, It Did")
    a.sheet("Build the startup files")
    a.press("Cancel")
    step(a, "Build")
    time.sleep(2)
    a.check("and not after a cancelled question", a.page() == "ports" and not made(), a.page())
    a.press("Back", "choose")
    a.expect("Forward leads to the same choice again", "!$('#toolbar [data-do=next]').disabled")
    a.pick("EXAMPLE SSD 500")
    a.expect("Forward does not lead past the questions about another drive", "$('#toolbar [data-do=next]').disabled")
    a.press("Continue", "sheet")
    a.expect("the drive of the running system has its question", "/system you are using now/.test(text('.panel h2'))")
    a.press("Cancel")
    a.pick("EXAMPLE DATA 1TB")
    a.press("Continue", "sheet")
    a.press("Use This Drive")
    a.on("ports")

    # Sockets that were found after the files were made.
    a.press("Skip", "sheet")
    a.press("Build", "build")
    built(a, "the build without sockets")
    a.press("Continue", "files")
    tries_page(a)
    a.js("$$('.fold summary').at(-1).click()")
    a.press("Check or Choose USB Ports...", "ports")
    made_up_pc.plug(a.home / "system", 2, 1)
    a.wait("text('.caption b') === 'Found socket 1'", 12)
    a.press("Continue", "sheet")
    a.press("Go On")
    a.sheet("Build the startup files")
    a.press("Cancel")
    a.again("welcome")
    a.press("Check This PC", "check")
    result(a)
    a.press("Open Last Files", "files")
    a.expect("nothing claims that the stick is still to come", "!/still to come/.test(text('.head'))")
    tries_page(a)
    a.js("$$('.fold summary').at(-1).click()")
    a.press("Check or Choose USB Ports...", "ports")
    a.expect("the sockets are known", "/are known/.test(text('.head h2'))")
    a.press("Continue", "sheet")
    to_question(a)
    a.press("Build", "build")
    built(a, "the build with the sockets")
    a.check("the known sockets are in the new files", len(made()) == 2 and all((p / "OC/Kexts/HackbookUSB.kext").is_dir() for p in made()), len(made()))


def real_quick_hands(a):
    """Double clicks, clicks while something is read, and a PC that is slow."""
    slow(a, "check", 2500)
    a.press("Check This PC")
    a.expect("a slow first check shows that something happens", "/Checking/.test(text('#page'))")
    a.until(lambda: a.page() == "check", 8, "the end of the slow check")
    result(a)
    a.press("Check Again")
    a.expect("during another check nothing else can be pressed", "/Checking this PC/.test(text('#foot p')) && off('Continue') && $$('#sidebar [data-do^=step]').filter((b) => !b.getAttribute('aria-current')).every((b) => b.disabled)", "checking again")
    a.wait("on('Continue')", 8)
    a.expect("and then everything works again", "!/Checking/.test(text('#foot p')) && !$('#page').inert")
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.pick("macOS 15")
    a.pick("EXAMPLE DATA 1TB")
    ask_build(a)
    a.press("Build", "build")
    built(a, "the build")
    a.press("Continue", "files")
    chosen = "return [$('[name=version]:checked')?.value, plain($('[name=drive]:checked')?.closest('label').textContent)].join()"
    for gap in (60, 160):
        a.press("Choose macOS", "choose")
        time.sleep(.5)
        was = a.js(chosen)
        a.press("Continue", "sheet")
        double_click(a, "Use This Drive", gap)
        a.on("files")
        a.expect(f"a double click with {gap} ms leads to the finished files", "!sheet() && /What to do next/.test(text('.head h2'))")
        a.press("Choose macOS", "choose")
        a.check("the second click has chosen nothing behind the sheet", a.js(chosen) == was, a.js(chosen))
        step(a, "Build")
        a.on("files")
    a.press("Choose macOS", "choose")
    slow(a, "guide", 600)
    a.press("Continue", "sheet")
    a.js("""buttons('Use This Drive')[0].click();
        const other = $$('[name=version]').find((i) => !i.checked).closest('label').getBoundingClientRect();
        setTimeout(() => document.elementFromPoint(other.x + other.width / 2, other.y + other.height / 2)?.click(), 150);""")
    a.until(lambda: a.page() == "files", 6, "the files")
    a.expect("a click while the files are read changes nothing", "!sheet() && /macOS Sequoia/.test(text('#toolbar p'))")

    a.press("Choose macOS", "choose")
    step(a, "Guide")
    a.on("settings")
    a.click("#toolbar [data-do=back]")
    a.on("choose")
    a.expect("Forward leads to the guide of these files", "!$('#toolbar [data-do=next]').disabled")
    a.pick("macOS 14")
    a.expect("but not to one for files that do not exist", "$('#toolbar [data-do=next]').disabled")


def real_two_sticks(a):
    """What Hackbook calls ready is on the stick, also with two versions and with a stick that failed."""
    install = "$$('#sidebar button').find((b) => label(b).startsWith('Install'))"

    def second(number, fault, title):
        a.plug((*STICK, 1, {}), ("other", "Kingston DataTraveler", 64, number, {"fault": fault}))
        time.sleep(1)  # the list has it, and an older choice of the same stick is gone
        a.wait("$$('.stick [name=stick]').length === 2 && $$('.stick').some((s) => /Kingston/.test(s.textContent) && !s.querySelector(':checked'))")
        a.pick("Kingston")
        a.press("Make Another Stick...", "sheet")
        if a.js("return !!$('.saved')"):
            confirm(a)
        a.press("Erase and Create", "write")
        a.sheet(title)
        a.press("OK", "usb")

    to_sticks(a)
    begin(a, 1)
    a.wait("on('Continue')", 60)
    a.back("usb")
    a.expect("the first stick is ready", "on('Continue')")
    (a.home / "sticks/other").mkdir()
    second(5, "busy", "The stick is in use")
    a.expect("a second stick on which nothing was changed takes nothing away from the first", f"on('Continue') && !{install}.disabled")
    second(6, "write", "could not write")
    a.expect("after a stick that was erased and failed, nothing is called ready", f"!on('Continue') && {install}.disabled")
    begin(a, 7)
    a.wait("on('Continue')", 60)

    a.press("Choose macOS", "choose")
    a.pick("macOS 14")
    a.pick("EXAMPLE DATA 1TB")
    a.press("Continue", "sheet")
    to_question(a)
    a.press("Build", "build")
    built(a, "the build for Sonoma")
    a.press("Continue", "files")
    a.press("Continue", "sheet")
    a.press("Continue")
    a.until(lambda: a.js("return !!sheet() && !$('.panel [name=way]')") or a.page() == "macos", 5, "macOS")
    if a.js("return !!sheet()"):
        a.sheet()
        a.press("I understand, download from Apple", "macos")
    a.wait("on('Continue')", 40)
    a.press("Continue", "usb")
    begin(a, 8)
    a.wait("on('Continue')", 60)
    a.press("Choose macOS", "choose")
    a.expect("the version on the stick is ready", f"!{install}.disabled")
    a.pick("macOS 15")
    a.expect("the version that was on it before is not", f"{install}.disabled")


STICKS = ("real-return", "real-again", "real-stick", "real-offline", "real-editor-stick", "real-stick-choice", "real-settings", "real-two-sticks", "real-stick-faults", "real-stick-stops", "real-by-hand", "real-gone", "real-bios", "real-ports-old-files")
DRIVES = {"real-tell": ["drives/SanDisk Ultra"], "real-return": ["sticks/stick"], "real-bios": ["sticks/stick"], "real-why": ["drives/SanDisk Ultra", "drives/Kingston"], "real-seen": ["drives/SanDisk Ultra"], "real-editor-update": ["drives/SanDisk Ultra"], "mac-files": ["drives/SanDisk Ultra"], "mac-repairs": ["drives/SanDisk Ultra"]}
EDITS = ("mac-files", "mac-repairs", "real-why", "real-seen", "real-editor-update", "real-laptop", "real-tower", "real-editor", "real-editor-care", "real-editor-damaged", "real-editor-stick", "real-editor-folder", "real-report")
MACS = {"tell": {}, "mac": {}, "mac-files": {}, "mac-repairs": {}, "mac-sleep": {}, "mac-agent": {}}   # macOS runs already: what is different there
OFFLINE = (*STICKS, *EDITS, "real-ports", "real-ports-known", "real-ports-many", "real-ports-by-hand", "real-ports-two-controllers", "real-ports-closing", "real-no-way-around", "real-quick-hands")   # they build with the downloads that real-build has left
REAL = {**{name: lambda root: made_up_pc.desktop(root, skylake=True, wifi="8086:2723") for name in STICKS}, "real-desktop": made_up_pc.desktop, "real-build": lambda root: made_up_pc.desktop(root, skylake=True, wifi="8086:2723"), "real-raid": lambda root: made_up_pc.desktop(root, raid=True), "this-pc": "/",
        "real-questions": lambda root: made_up_pc.desktop(root, chassis=2, uefi=False),
        "real-cores": lambda root: made_up_pc.desktop(root, amd=True, count=False),
        "real-blocked": lambda root: made_up_pc.desktop(root, "1002:7480", "Navi 33 [Radeon RX 7600]"),
        "real-later": lambda root: made_up_pc.desktop(root, "1002:6986", "Polaris 12 [Radeon Example]"),
        "real-graphics": lambda root: made_up_pc.desktop(root, "10de:1184", "GK104 [GeForce GTX 770]", skylake=True),
        "real-not-yet": lambda root: made_up_pc.desktop(root, "10de:11c0", "GK106 [GeForce GTX 660]"),
        "real-other-chip": lambda root: made_up_pc.desktop(root, "1002:6fdf", "Polaris 20 XL [Radeon RX 580 2048SP]"),
        "real-radeon-test": lambda root: made_up_pc.desktop(root, "1002:73df", "Navi 22 [Radeon RX 6700/6700 XT/6750 XT / 6800M/6850M XT]"),
        "real-opencore": lambda root: made_up_pc.desktop(root, seller="Acidanthera"),
        "real-three": lambda root: made_up_pc.desktop(root, "1002:73a5", "Navi 21 [Radeon RX 6950 XT]", third=True),
        "real-many": lambda root: made_up_pc.desktop(root, "1002:73a5", "Navi 21 [Radeon RX 6950 XT]"),
        "real-bluetooth": lambda root: made_up_pc.desktop(root, usb=[("0bda:c822", "Example Bluetooth Radio")]),
        "real-missing": lambda root: made_up_pc.desktop(root, usb=[("06cb:00bd", "Example Fingerprint Sensor"), ("0cf3:3004", "Example Bluetooth Radio")]),
        "real-ports": lambda root: made_up_pc.sockets(made_up_pc.desktop(root, skylake=True, wifi="8086:2723"), sure=False),
        "real-ports-known": lambda root: made_up_pc.sockets(made_up_pc.desktop(root, skylake=True, wifi="8086:2723")),
        "real-ports-many": lambda root: made_up_pc.sockets(made_up_pc.desktop(root, skylake=True, wifi="8086:2723"), pairs=[(n, n) for n in range(1, 9)], count=(9, 8)),
        "real-ports-by-hand": by_hand_pc,
        "real-ports-old-files": by_hand_pc,
        "real-ports-closing": by_hand_pc,
        "real-ports-two-controllers": three_controllers,
        "real-ports-unknown": lambda root: made_up_pc.sockets(made_up_pc.desktop(root), numbers=False),
        "real-no-way-around": lambda root: made_up_pc.sockets(made_up_pc.desktop(root, skylake=True, wifi="8086:2723"), sure=False),
        "real-editor": lambda root: made_up_pc.desktop(root, skylake=True, wifi="8086:2723"),
        "real-tell": lambda root: made_up_pc.desktop(root, skylake=True, wifi="8086:2723"),
        "real-seen": lambda root: made_up_pc.desktop(root, skylake=True, wifi="8086:2723"),
        "real-why": lambda root: made_up_pc.desktop(root, skylake=True, wifi="8086:2723"),
        "real-tower": lambda root: made_up_pc.desktop(root, skylake=True, wifi="8086:2723"),
        "real-laptop": lambda root: made_up_pc.desktop(root, "8086:1916", "Skylake GT2 [HD Graphics 520]", laptop=True, skylake=True, wifi="8086:2723"),
        "real-light-sleep": lambda root: made_up_pc.desktop(root, "8086:1916", "Skylake GT2 [HD Graphics 520]", laptop=True, skylake=True, wifi="8086:2723", sleep="[s2idle]"),
        "real-laptop-new": lambda root: made_up_pc.desktop(root, "8086:a7a8", "Raptor Lake-P [UHD Graphics]", laptop=True, new=True, wifi="8086:51f1"),
        "real-two-chips": lambda root: made_up_pc.desktop(root, "10de:2503", "GA106 [GeForce RTX 3060]", inside=("8086:3e92", "CoffeeLake-S GT2 [UHD Graphics 630]")),
        "real-laptop-screen": lambda root: made_up_pc.desktop(root, chassis=10, skylake=True, wifi="8086:2723"),
        "real-editor-folder": made_up_pc.desktop, "real-editor-update": made_up_pc.desktop,
        "real-report": made_up_pc.desktop,
        "real-editor-care": made_up_pc.desktop,
        "real-editor-damaged": made_up_pc.desktop,
        "real-quick-hands": lambda root: made_up_pc.desktop(root, skylake=True, wifi="8086:2723"),
        "no-check": made_up_pc.desktop}


# ---------------------------------------------------------------- after a start from the installer drive
START = """00:000 00:000 OC: Starting OpenCore...
00:010 00:010 OC: Loaded configuration of 39184 bytes
00:012 00:002 OC: OpenCore DBG-108-2025-12-01 is loading in Optional mode (0/0)...
00:050 00:038 OC: Got 3 drivers
"""
MISSING = "00:060 00:010 OC: Driver HfsPlus.efi at 1 cannot be found!\n"
MENU = "00:100 00:040 OCB: Showing menu...\n"
MACOS = """05:000 04:900 OCB: Should boot from 1. Install macOS Sequoia (T:2|F:0|G:0|E:1|DEF:0)
05:500 00:500 AAPL: #[EB|LOG:INIT] 2026-12-23T10:15:05
07:000 01:500 OC: Prelinked status - Success
08:000 01:000 AAPL: [EB|#LOG:EXITBS:START] 2026-12-23T10:15:08
"""


def write_log(drive, minute, *parts, kind="opencore"):
    """A start or a crash, some minutes ago in world time."""
    stamp = time.strftime("%Y-%m-%d-%H%M%S", time.gmtime(time.time() - 3600 + minute * 60))
    (drive / f"{kind}-{stamp}.txt").write_bytes("".join(parts).encode().ljust(1 << 16, b"\0"))


def files_of(drive):
    return {str(p.relative_to(drive)): p.read_bytes() for p in (drive / "EFI").rglob("*") if p.is_file()}


def quirks(drive):
    return plistlib.loads((drive / "EFI/OC/config.plist").read_bytes())["Booter"]["Quirks"]


def apply_change(a, button, title, yes, ask=None):
    a.click(a.js("return $$('#page button').find((b) => label(b) === arguments[0])", button))
    if ask is None:
        a.until(lambda: a.js("return !!sheet() && text('.panel h2') === arguments[0]", title), 30, title)
        a.sheet(title)
    if ask is not None:
        a.sheet("Did macOS come further than before?")
        a.press(ask)
        a.until(lambda: a.js("return !!sheet() && text('.panel h2') === arguments[0]", title), 30, title)
        a.sheet(title)
    a.expect(f"{title} says what stays", "/The installer on it stays, and the drives inside this PC are not touched/.test(text('.panel')) && /The version from before is kept/.test(text('.panel'))")
    a.press(yes, "again")


def real_why(a):
    """Every way in which a start can fail, on two drives that are only folders."""
    drive, other = (a.home / place for place in DRIVES["real-why"])
    away = a.home / "away"
    # Nothing is plugged in, and this PC was not checked.
    a.click("[data-why]")
    a.on("plug")
    a.expect("without a drive the page waits for it", "/Waiting for the drive/.test(text('.stage')) && $('.stage .spin') && !$('.found').children.length && $$('#sidebar button').filter((b) => /Check|Choose|Build|USB/.test(label(b))).every((b) => b.disabled)")
    fits_window(a, "waiting")
    a.click("#sidebar [aria-current]")
    a.check("the current step leads nowhere without a check", a.page() == "plug")
    a.back("welcome")

    to_build(a)
    a.press("Build", "build")
    built(a, "the build")
    made = next((a.home / "DATA_HOME/hackbook/builds").glob("*/EFI")).parent
    away.mkdir()
    shutil.copytree(made / "EFI", away / "EFI")
    a.press("Continue", "files")
    tries_page(a)
    fits_window(a, "find out why", ("usual",))
    a.press("Find Out Why...", "plug")

    # A file is missing. The drive appears while the page waits.
    first = files_of(away)
    hfs = next(p for p in (away / "EFI/OC/Drivers").iterdir() if p.name.lower().endswith("hfsplus.efi"))
    hfs.unlink()
    write_log(away, 0, START, MISSING.replace("HfsPlus.efi", hfs.name), MENU)
    drive.parent.mkdir(parents=True, exist_ok=True)
    broken = files_of(away)
    away.rename(drive)
    a.on("why")
    a.expect("the missing file is found in the log", f"text('.pill') === 'Found in the log' && text('.head h2') === 'A file is missing on the drive' && text('.head p').includes('{hfs.name}')")
    a.expect("the way shows where it stopped", "$$('.journey .past').length === 3 && text('.journey .now') === 'Choosing macOSIt stopped here' && /^Start of (today|yesterday), [0-9:]{5}, from SanDisk Ultra$/.test(text('.journey > p'))")
    a.check("reading changes nothing", files_of(drive) == broken)
    fits_window(a, "why")
    a.press("Show Log", "sheet")
    a.expect("the log is shown with its last lines", "/Showing menu/.test(text('.log')) && $('.log').scrollTop + $('.log').clientHeight >= $('.log').scrollHeight - 2")
    fits_window(a, "log", ("usual",))
    a.press("Done")
    a.press("Connect...", "sheet")
    a.press("Done")
    a.click("[data-change=repair]")
    a.until(lambda: a.js("return !!sheet() && /Repair the installer/.test(text('.panel h2'))"), 30, "the question")
    a.expect("the question names the file", f"text('.panel .changes').includes('{hfs.name.removesuffix('.efi')}')")
    fits_window(a, "repair question", ("usual",))
    a.press("Cancel")
    a.check("Cancel changes nothing", files_of(drive) == broken)
    apply_change(a, "Repair...", "Repair the installer drive?", "Repair")
    a.check("the file is back, the same as before", files_of(drive).get(str(hfs.relative_to(away))) == first[str(hfs.relative_to(away))])
    a.expect("the page says what to do now", "/Repaired/.test(text('.head h2')) && $$('.lines .row').length === 3 && /SanDisk Ultra/.test(text('.stage'))")
    fits_window(a, "repaired")
    a.press("How to Restart...", "sheet")
    a.expect("it says how to start from the drive", "/leave the drive plugged in/i.test(text('.panel')) && /SanDisk Ultra/.test(text('.panel'))")
    a.press("Done")
    a.press("Undo Repair...", "sheet")
    a.press("Go Back", "why")
    a.check("undo brings the files back", files_of(drive) == broken, sorted(set(files_of(drive).items()) ^ set(broken.items()))[:1])
    a.expect("after undo the reason is there again", "text('.head h2') === 'A file is missing on the drive' && !$('.compared')")
    apply_change(a, "Repair...", "Repair the installer drive?", "Repair")

    # No start since then.
    a.click("#toolbar [aria-label=Back]")
    a.on("files")
    a.press("Find Out Why...", "why")
    a.expect("the old log is not explained twice", "/no new start/.test(text('.head h2')) && text('.journey .now') === 'OpenCoreNo new start yet' && !$('[data-change]') && on('How to Restart...')")
    fits_window(a, "no new start", ("usual",))

    # It goes further now, and nobody knows why it stops. The program was closed in between.
    write_log(drive, 5, START, MENU, MACOS)
    a.again()
    a.on("welcome")
    a.click("[data-why]")
    a.on("why")
    a.expect("the new start is compared with the one before", "text('.pill') === 'Not certain' && /further/.test(text('.compared')) && $$('.options .row').length >= 2 && !$('.options .primary') && $$('#page .primary').map(label).join() === 'Choose...'")
    fits_window(a, "not certain")
    before = quirks(drive)
    apply_change(a, "Try This...", "Try this change?", "Try This")
    after = quirks(drive)
    a.check("the first try changes only the memory settings", {k for k in before if before[k] != after[k]} <= {"EnableWriteUnprotector", "RebuildAppleMemoryMap", "SyncRuntimePermissions"} and before != after, after)
    write_log(drive, 10, START, MENU, MACOS)
    a.click("#toolbar [aria-label=Back]")
    a.on("welcome")
    a.click("[data-why]")
    a.on("why")
    a.expect("a try that did not help is not offered again", "/Only the screen shows/.test(text('.compared')) && !/Other startup settings/.test(text('.options'))")
    fits_window(a, "second try", ("usual",))
    apply_change(a, "Try This...", "Try this change?", "Try This", ask="No, the Same")
    a.check("the next try takes the place of the last one", {k: v for k, v in quirks(drive).items() if v != before[k]} == {"SetupVirtualMap": not before["SetupVirtualMap"]}, quirks(drive))

    # This time the person has seen more on the screen, so the last change stays.
    write_log(drive, 15, START, MENU, MACOS)
    a.click("#toolbar [aria-label=Back]")
    a.on("welcome")
    a.click("[data-why]")
    a.on("why")
    kept = quirks(drive)
    # Somebody starts from the drive while its page is open.
    write_log(drive, 16, START, MENU, MACOS)
    a.click("[data-change]")
    a.sheet("Did macOS come further than before?")
    a.press("Yes, Further")
    a.sheet("The drive has changed")
    a.press("OK")
    a.back("welcome")
    a.click("[data-why]")
    a.on("why")
    apply_change(a, "Try This...", "Try this change?", "Try This", ask="Yes, Further")
    options = plistlib.loads((drive / "EFI/OC/config.plist").read_bytes())["NVRAM"]["Add"]["7C436110-AB2A-4BBB-A880-FE41995C9F82"]["boot-args"]
    a.check("a change that has helped stays beside the next one", quirks(drive) == kept and "npci=0x2000" in options, options)

    # No log at all, then a second drive, then damaged settings.
    for log in drive.glob("*.txt"):
        log.unlink()
    a.again()
    a.click("[data-why]")
    a.on("why")
    a.expect("without a log the PC went past the drive", "$$('.lines .row').length === 3 && on('How to Restart...')")
    fits_window(a, "no log")
    a.back("welcome")
    shutil.copytree(drive / "EFI", other / "EFI")
    config = other / "EFI/OC/config.plist"
    config.write_text("nothing")
    write_log(other, 20, START.split("00:010")[0], "00:010 00:010 OC: Failed to parse configuration!\n")
    a.click("[data-why]")
    a.on("plug")
    a.wait("$$('.found .way').length === 2")
    a.expect("with two drives the person chooses", "/Which one is it/.test(text('.found'))")
    fits_window(a, "two drives")
    a.click(a.js("return $$('.found .way').find((b) => /Kingston/.test(b.textContent))"))
    a.on("why")
    a.expect("damaged settings are named", "text('.head h2') === \"OpenCore can't read its settings\"")
    fits_window(a, "damaged settings", ("usual",))
    a.expect("and a new drive is offered, because there is no version from before", "on('Make the Drive Again...')")
    a.back("plug")
    a.wait("$$('.found .way').length === 2")
    shutil.rmtree(other)
    a.wait("$$('.found .way').length === 1", 8)
    time.sleep(1.2)
    a.check("a drive that was left is not opened again by itself", a.page() == "plug")
    a.click(".found .way")
    a.on("why")
    # The drive is pulled out while its page is open.
    write_log(drive, 25, START, MENU, MACOS)
    a.back("plug")
    a.wait("$('.found .way')")
    a.click(".found .way")
    a.on("why")
    a.expect("when every try is used up, the page says so and promises nothing", "/What the screen showed last can tell more/.test(text('.head p')) && !$('[data-change]') && !$('h3.or') && on('Choose...') && !/Try one/.test(text('#foot p'))")
    fits_window(a, "nothing left", ("usual",))
    (drive / hfs.relative_to(away)).unlink()
    write_log(drive, 26, START, MISSING.replace("HfsPlus.efi", hfs.name), MENU)
    a.back("plug")
    a.wait("$('.found .way')")
    a.click(".found .way")
    a.on("why")
    a.wait("$('[data-change]')")
    drive.rename(away)
    a.click("[data-change]")
    a.sheet("The drive is gone")
    a.press("OK")
    a.check("the page stays", a.page() == "why")
    # Somebody points to a folder.
    a.back("plug")
    pick = a.home / "pick.txt"
    pick.write_text(str(a.home / "system"))
    a.press("Choose Folder...", "sheet")
    a.sheet("There is nothing from OpenCore here")
    a.press("OK")
    pick.write_text(str(away / "EFI/OC"))
    a.press("Choose Folder...", "why")
    a.expect("a folder in the drive counts as the drive", "$$('.journey li').length === 6 && /away/.test(text('.journey > p'))")
    # The files on this PC are not the ones of a drive that Hackbook has made, so they come first.
    shutil.copytree(away / "EFI", other / "EFI")
    (other / "EFI/OC/config.plist").write_text("nothing")
    write_log(other, 30, START.split("00:010")[0], "00:010 00:010 OC: Failed to parse configuration!\n")
    a.back("plug")
    a.wait("$('.found .way')")
    a.click(".found .way")
    a.on("why")
    a.press("Make the Drive Again...")
    a.until(lambda: a.js("return !!sheet()"), 20, "what comes first")
    a.sheet("Make the startup files first")
    a.press("OK")
    a.check("the checked PC is open", a.page() == "check" and a.js("return on('Open Last Files')"), a.page())


def real_seen(a):
    """The question what the screen showed last, and one change after the other."""
    drive = a.home / DRIVES["real-seen"][0]
    main = "$$('#foot .primary, #page .primary').map(label).join()"
    to_build(a)
    a.press("Build", "build")
    built(a, "the build")
    made = next((a.home / "DATA_HOME/hackbook/builds").glob("*/EFI")).parent
    drive.mkdir(parents=True)
    shutil.copytree(made / "EFI", drive / "EFI")
    write_log(drive, 0, START, MENU, MACOS)
    a.press("Continue", "files")
    tries_page(a)
    a.press("Find Out Why...", "why")
    a.expect("the page asks for the screen first", f"{main} === 'Choose...' && text('h3.or') === 'Or try a change right away' && $$('.options .row').length >= 2 && /Try one change/.test(text('#foot p'))")
    fits_window(a, "the way in")

    # The question.
    a.press("Choose...", "shown")
    a.expect("there are eight pictures, and nothing is chosen for the person", "$$('.shot').length === 8 && !$('.shot :checked') && $$('.shot .screen').every((s) => s.getBoundingClientRect().height > 90) && off('Continue') && on('None of These')")
    fits_window(a, "what the screen showed")
    a.pick("It stopped at EXITBS")
    a.expect("one is chosen", "$$('.shot :checked').length === 1 && on('Continue')")
    fits_window(a, "one is chosen")

    # None of these.
    a.press("None of These", "none")
    a.expect("four other ways", "$$('.ways .way').length === 4 && $$('.journey li').length === 6")
    fits_window(a, "none of these")
    a.click("[data-way=missed]")
    a.sheet("Restart when you are ready")
    a.expect("it says how to start once more", "/SanDisk Ultra/.test(text('.panel')) && /photo/.test(text('.panel'))")
    a.press("Done")
    a.click("[data-way=usual]")
    a.on("reason")
    a.expect("the PC went past the drive", "text('.head h2') === 'The PC did not start from the drive' && on('How to Restart...')")
    fits_window(a, "went past the drive", ("usual",))
    a.back("none")
    a.back("shown")
    a.expect("the choice is still there", "$('.shot :checked').value === 'exitbs' && on('Continue')")

    # The first change, and its way back.
    before = quirks(drive)
    a.press("Continue", "answer")
    a.expect("the answer has one change", f"text('.pill') === 'Not certain' && text('.mend b') === 'Other startup settings' && {main} === 'Try This...' && /It stopped at EXITBS/.test(text('.stage')) && /You typed no line/.test(text('.stage'))")
    a.check("an answer changes nothing", quirks(drive) == before)
    fits_window(a, "stopped at exitbs")
    apply_change(a, "Try This...", "Try this change?", "Try This")
    first = quirks(drive)
    a.check("the memory settings are changed", first != before, first)

    # Hackbook was closed. The same picture again means that it did not help.
    write_log(drive, 5, START, MENU, MACOS)
    a.again()
    a.click("[data-why]")
    a.on("why")
    a.press("Choose...", "shown")
    a.pick("It stopped at EXITBS")
    a.press("Continue", "answer")
    a.expect("the next change says what did not help", "/^Other startup settings did not help/.test(text('.compared')) && text('.mend b') !== 'Other startup settings'")
    fits_window(a, "the next change", scrolls=True)

    # Another picture can be further or not, so the person is asked. Then the change goes back before a step by hand.
    a.back("shown")
    a.pick("Black screen")
    a.press("Continue", "sheet")
    a.sheet("Did macOS come further than before?")
    a.press("Cancel")
    a.check("Cancel stays with the question", a.page() == "shown")
    a.pick("Waiting for root")
    line = "Still waiting for root device <b>"
    a.type("#last-line", line)
    a.press("Continue")
    a.until(lambda: a.page() == "answer" or a.js("return !!sheet()"), 5, "the answer")
    if a.js("return !!sheet()"):
        a.press("No, the Same", "answer")
        a.expect("the last change goes back first", f"text('.mend b') === 'Take the last change back' && {main} === 'Take It Back...'")
        fits_window(a, "take it back")
        a.press("Take It Back...", "sheet")
        a.press("Take It Back")
        a.wait("/USB socket/.test(text('.mend b'))")
        a.check("the files are as before", quirks(drive) == before, quirks(drive))
    a.expect("the typed line is shown as it is", "text('.stage .line') === 'You typed: Still waiting for root device <b>' && !$('.stage .line b')")
    a.expect("a step by hand", f"/USB socket/.test(text('.mend b')) && {main} === 'How to Restart...' && on('It Did Not Help')")
    fits_window(a, "root device")
    a.expect("what the person has done can have helped, and there is a way to say so", "/It shows something else now/.test(text('.follows')) && !!$('.follows [data-act=other]')")
    a.js("const b = buttons('It Did Not Help')[0]; b.click(); b.click(); (buttons('It Did Not Help')[0] ?? b).click()")
    a.wait("/XHCI/.test(text('.mend b'))")
    time.sleep(1)
    a.expect("a second press does not count for the next card", "/XHCI/.test(text('.mend b'))")
    a.expect("without a way to restart into the BIOS the keys are there", "$$('.caps kbd').length === 2 && !buttons('Restart into the BIOS...').length")
    fits_window(a, "a setting of the bios", scrolls=True)

    # It goes on there after a new start of Hackbook.
    a.again()
    a.click("[data-why]")
    a.on("answer")
    a.expect("what was tried is remembered", "/XHCI/.test(text('.mend b')) && /Another USB socket did not help/.test(text('.compared'))")
    a.back("why")
    a.press("Choose...", "shown")
    a.expect("the answer is still in the question", "$('.shot :checked').value === 'root' && /root device/.test($('#last-line').value)")

    # Above 4G Decoding, for a BIOS that does not have it.
    a.pick("The text stopped")
    a.type("#last-line", "[ PCI configuration begin ]", clear=True)
    a.press("Continue", "answer")
    a.expect("the line decides", "text('.mend b') === 'Turn on Above 4G Decoding' && on(\"My BIOS Doesn't Have It\")")
    fits_window(a, "above 4g", scrolls=True)
    a.press("My BIOS Doesn't Have It")
    a.wait("/doesn't have Above 4G Decoding/.test(text('.compared'))")
    a.expect("Hackbook does its work in the files", f"{main} === 'Try This...'")
    time.sleep(.5)  # a new page ignores the second click of a double click
    a.back("shown")

    # The other pictures.
    for words, name in (("A circle with a line", "circle"), ("The bar stands still", "bar"), ("Black screen", "black"), ("It restarted by itself", "restarted"), ('Text with "panic', "panic")):
        a.pick(words)
        a.type("#last-line", " ", clear=True)
        a.press("Continue", "answer")
        a.expect(f"{name}: one thing to try", "$$('.mend').length === 1 && $('.stage .screen') && $$('.follows .row, .mend').length >= 1 && !/tested/.test(text('#page'))")
        fits_window(a, name, ("smallest", "usual"), scrolls=True)
        a.back("shown")

    # A good start leaves the same log as one that stopped. The person can say so, and nothing is changed.
    kept = files_of(drive)
    a.press("None of These", "none")
    a.click("[data-way=good]")
    a.sheet("This start was good")
    a.expect("a good start is not a mistake", "/change nothing/.test(text('.panel'))")
    a.shot("the installer appeared")
    a.press("Close")
    a.check("a good start changes nothing", files_of(drive) == kept)
    a.back("shown")
    a.back("why")
    write_log(drive, 30, START, MENU, MACOS)
    a.again()
    a.click("[data-why]")
    a.on("why")
    a.expect("the log of a start that went well is not told as a failure", "text('.head h2') === 'macOS took over' && /The log ends here/.test(text('.journey .now')) && !/It stopped here/.test(text('#page')) && on('The Installer Appeared')")
    a.expect("nor does it get a warning sign", "!!$('.journey .now > .ring') && !$('.journey .now > .i') && getComputedStyle($('.journey .now small')).color === getComputedStyle($('.journey > p')).color")
    fits_window(a, "macos took over")
    a.press("The Installer Appeared", "sheet")
    a.sheet("This start was good")
    a.press("Close")

    # A crash, with and without a line that Hackbook does not know.
    unknown = "panic(cpu 0 caller 0x1): something new"

    def crashed(line, card, name):
        a.pick('Text with "panic')
        a.type("#last-line", line, clear=True)
        a.press("Continue", "answer")
        a.expect(name, f"text('.mend b') === '{card}' && $$('.follows .row').length === 3 && !!$('.compared') === {json.dumps(line == unknown)}")
        fits_window(a, name)

    a.press("Choose...", "shown")
    crashed(" ", "Get the reason onto the drive", "the report of a crash")
    a.back("shown")
    crashed(unknown, "Get the reason onto the drive", "the report after a line")

    # Files from an older Hackbook: OpenCore can't save the report with them.
    config = drive / "EFI/OC/config.plist"
    settings = plistlib.loads(config.read_bytes())
    settings["Kernel"]["Quirks"]["PanicNoKextDump"] = True
    config.write_bytes(plistlib.dumps(settings))
    a.again()
    a.click("[data-why]")
    a.on("answer")
    a.back("why")
    a.press("Choose...", "shown")
    crashed(unknown, "Let OpenCore save the reason", "older files after a line")
    a.back("shown")
    crashed(" ", "Let OpenCore save the reason", "older files")
    apply_change(a, "Try This...", "Try this change?", "Try This")
    a.check("OpenCore can save the report now", plistlib.loads(config.read_bytes())["Kernel"]["Quirks"]["PanicNoKextDump"] is False)
    a.expect("the first step says how to start from the drive", "/Tap F[^.]* when the screen goes dark. Choose SanDisk Ultra. Let macOS crash once more/.test(text('.lines .row'))")
    a.expect("nobody is told to come back after the first crash", "/second start/.test(text('.note')) && !/Come back/.test(text('#page'))")
    fits_window(a, "let it crash once more")


def sound_numbers(folder):
    """The numbers of the sound settings in the startup files of a folder."""
    config = plistlib.loads((folder / "EFI/OC/config.plist").read_bytes())
    return {int.from_bytes(d["layout-id"], "little") for d in config["DeviceProperties"]["Add"].values() if "layout-id" in d}


def real_return(a):
    """The stick is made, the PC restarts, and the person comes back."""
    to_build(a)
    a.press("Build", "build")
    built(a, "the build")
    a.press("Continue", "files")
    to_way(a)
    a.press("I understand, download from Apple", "macos")
    a.wait("on('Continue')", 40)
    a.press("Continue", "usb")
    a.wait("$('.stage.empty') && /Waiting/.test(text('.stage.empty'))")
    begin(a, 1)
    a.wait("on('Continue')", 60)
    memory = (a.home / "DATA_HOME").rglob("starts.json")
    note = next(memory, None)
    a.check("the note about the drive has no path", note and str(a.home) not in note.read_text(), note)
    a.again()
    a.on("return")
    a.expect("Hackbook asks how it went", "text('.head h2') === 'Did macOS start?' && $$('.ways .way').length === 3 && /Installer on SanDisk Ultra, [0-9]+ GB/.test(text('.stage')) && /You made the installer drive/.test(text('#foot p')) && $$('#sidebar [aria-label$=finished]').length === 4")
    fits_window(a, "return")
    a.key("Tab")
    a.shot("keyboard")
    a.click("[data-way=later]")
    a.until(lambda: a.page() in ("settings", "key"), 20, "the guide")
    a.shot("guide after a restart")
    a.again()
    a.on("return")
    a.click("[data-way=no]")
    a.on("why")
    a.expect("a drive without a log says so", "/did not start from the drive/.test(text('.head h2')) && /The files on the drive are in order/.test(text('#foot p'))")
    a.back("return")
    # The installer is damaged, so the drive has to be made again and does not count as finished.
    stick = a.home / DRIVES["real-return"][0]
    write_log(stick, 5, START, MENU, "00:200 00:100 OCB: Missing DMG signature, aborting\n")
    a.click("[data-way=no]")
    a.on("why")
    a.expect("the damaged installer is named", "text('.head h2') === 'The macOS installer is damaged'")
    fits_window(a, "damaged installer", ("usual",))
    a.press("Make the Drive Again...")
    a.until(lambda: a.js("return !!sheet()"), 20, "the two ways")
    a.sheet("How do you want to install macOS?")
    a.press("Continue")
    a.until(lambda: a.page() in ("macos", "usb"), 20, "the way to a new drive")
    a.shot("make again")
    a.expect("the USB step is not finished any more", "!$$('#sidebar button').some((b) => /USB Stick/.test(b.textContent) && /finished/.test(b.innerHTML))")
    next(iter(stick.glob("opencore-*.txt"))).unlink()
    a.again()
    a.on("return")
    a.press("Start Over...", "sheet")
    a.press("Cancel")
    a.click("[data-way=yes]")
    a.on("works")
    a.expect("the list of what works comes after the installation", f"{ROWS}.every((t) => t === 'Not tried') && $('#sidebar [aria-current]').dataset.do === 'step 5'")
    fits_window(a, "macOS runs", ("usual",))
    # The sound does not work. The number changes on the stick and in the finished files on this PC, and nothing else does.
    made = next((a.home / "DATA_HOME/hackbook/builds").glob("*/EFI")).parent
    before, first = files_of(stick), sound_numbers(stick)
    works(a, "Sound", False, "fix")
    a.expect("the sound chip is named", "/ALC1220/.test(text('.tried p')) && $$('.tried li.silent').length === 1 && !!$('.mend')")
    fits_window(a, "real sound", ("usual",))
    number = a.js("return +text('.mend b').match(/[0-9]+/)[0]")
    a.press("Put on the Stick...")
    a.until(lambda: a.js("return !!sheet() && /sound settings/.test(text('.panel h2'))"), 20, "the question")
    a.sheet("sound settings")
    a.press("Cancel")
    a.check("Cancel leaves the stick alone", files_of(stick) == before)
    a.press("Put on the Stick...")
    a.until(lambda: a.js("return !!sheet() && /sound settings/.test(text('.panel h2'))"), 20, "the question")
    a.sheet("sound settings")
    a.press("Put on the Stick")
    a.until(lambda: a.js("return !sheet() && on('Still No Sound')"), 30, "the new files")
    a.check("the stick has the new number", first != {number} and sound_numbers(stick) == {number}, (first, number, sound_numbers(stick)))
    sets = [sound_numbers(place.parent) for place in made.parent.glob("*/EFI")]
    a.check("a new set of finished files on this PC has it too, and the one from before is kept", {number} in sets and first in sets, sets)
    now = files_of(stick)
    changed = {name for name in before.keys() | now.keys() if before.get(name) != now.get(name)}
    a.check("the installer and the drivers on the stick are the same as before", all(name.endswith("config.plist") or "hackbook" in name.lower() for name in changed), sorted(changed)[:6])
    a.again()
    a.on("welcome")
    a.press("Check This PC", "check")
    result(a)
    a.press("Open Last Files", "files")
    a.press("After Installing", "works")
    a.expect("the answers are kept for the next time", f"{ROWS}.filter((t) => t === 'Not tried').length === 7")
    a.click(".checks .row:nth-child(2)")
    a.sheet()
    a.click(".panel .buttons .btn:nth-of-type(2)")
    a.on("fix")
    a.expect("both numbers are known as silent", f"text('.tried li.silent').includes('number {number}') && !text('.mend b').includes('number {number}')")
    a.back("works")
    a.press("Open the Guide", "after")
    a.again()
    a.check("nobody is asked again", a.page() == "welcome", a.page())


def secure_boot(a, on):
    """Whether Secure Boot is on in the made-up PC. None: it does not tell."""
    file = a.home / "system/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"
    file.unlink(missing_ok=True) if on is None else file.write_bytes(bytes([6, 0, 0, 0, on]))


def real_bios(a):
    """The restart into the BIOS and the way back. Everything about it is a folder: this computer is never restarted."""
    pc = a.home / "bios"
    calls = lambda: (pc / "calls").read_text().splitlines() if (pc / "calls").exists() else []
    blue = "[...document.querySelectorAll('#foot .primary, #page .primary')].map((b) => b.textContent).join()"

    def into():
        """The person says yes, and the PC goes down."""
        (pc / "calls").unlink(missing_ok=True)
        (pc / "up").write_text("9000")  # it has been running for a while since the last one
        a.press("Restart into the BIOS...", "sheet")
        a.press("Restart")
        a.until(lambda: calls()[-1:] == ["restart"], 5, "the restart")
        a.wait("/Restarting/.test(text('#foot p')) && off('Continue')")

    def back():
        a.again()
        a.until(lambda: a.page() == "settings", 30, "the guide after the BIOS")
        a.on("settings")

    secure_boot(a, True)
    (pc / "answer").write_text("stuck")
    to_build(a)
    a.press("Build", "build")
    built(a, "the build")
    a.press("Continue", "files")
    to_way(a)
    a.press("I understand, download from Apple", "macos")
    a.wait("on('Continue')", 40)
    a.press("Continue", "usb")
    a.wait("$('.stage.empty') && /Waiting/.test(text('.stage.empty'))")
    begin(a, 1)
    a.wait("on('Continue')", 60)
    a.press("Continue", "key")
    a.pick("I have saved my key")
    a.press("Continue", "settings")
    a.expect("the page says how the PC is now, and where the switch is", "/^Must change.*Secure Boot.*It is on now.*Look under Boot or Security.*choose Other OS.*Set to Off/.test(text('.guide .cols > div').replace(/^Take a photo.*?Enabled\\.\\s*/, '')) && /Secure Boot is on/.test(text('#foot p'))")
    a.expect("the only blue button is the one in the card", f"{blue} === 'Restart into the BIOS...' && on('Continue')")
    a.expect("the keys are those of the maker", "$$('.caps kbd').map((k) => k.textContent).join() === 'Delete,F2' && /Tap Delete again and again/.test(text('.into'))")
    fits_window(a, "bios settings", scrolls=True)
    a.press("Restart into the BIOS...", "sheet")
    a.expect("the sheet says what happens and names the Windows key", "text('.panel h2') === 'Restart into the BIOS?' && /Save your work first/.test(text('.panel')) && /This window closes/.test(text('.then')) && /aka.ms.myrecoverykey/.test(text('.tell')) && !/password/.test(text('.panel'))")
    fits_window(a, "restart sheet", scrolls=True)
    a.press("Not Now")
    a.check("without a yes nothing is asked of the PC", calls() == [], calls())
    a.js("window.print = () => { window.__printed = text('#print'); }")
    a.press("Restart into the BIOS...", "sheet")
    a.press("Print the Guide...")
    a.sheet("Restart into the BIOS?")
    a.expect("the paper has the words for the way back", "/Take a photo of each setting first/.test(window.__printed) && /exit without saving/.test(window.__printed) && /If a start menu with macOS appears/.test(window.__printed)")
    a.press("Restart")
    a.wait("/did not let Hackbook/.test(text('.guide aside'))")
    a.check("a refused restart is taken back", calls() == ["aim at the BIOS", "restart", "take it back"] and (pc / "next").read_text() == "system", calls())
    a.expect("then only the keys are left", "!buttons('Restart into the BIOS...').length && $$('.caps kbd').length === 2 && on('Continue')")
    fits_window(a, "the pc refused", scrolls=True)
    a.again()
    a.check("without a restart, Hackbook opens as always", a.page() == "return", a.page())

    # The system wants a password first. Then the PC restarts, and nothing was changed in the BIOS.
    (pc / "answer").write_text("asks")
    a.click("[data-way=later]")
    a.until(lambda: a.page() in ("settings", "key"), 20, "the guide")
    if a.page() == "key":
        a.pick("I have saved my key")
        a.press("Continue", "settings")
    a.press("Restart into the BIOS...", "sheet")
    a.expect("the sheet announces the question of the system", "/may ask for your password/.test(text('.then'))", "asks for a password")
    a.press("Not Now")
    into()
    back()
    a.expect("Secure Boot is still on, and the steps to it come first", f"text('.lines.now b') === 'Secure Boot is still on' && /Where the switch is.*Advanced Mode, Boot, Secure Boot.*If the switch is gray/.test(text('.guide .cols > div')) && {blue} === 'Restart into the BIOS...'")
    fits_window(a, "still on")
    a.click(".trouble summary")
    a.expect("on this board, Other OS is the right one", "/OS Type.*Set to Other OS/.test(text('.trouble')) && !/Set to Windows UEFI/.test(text('.trouble'))", "the other settings")

    into()
    secure_boot(a, False)
    back()
    a.expect("Secure Boot is off now", f"text('.lines.now b') === 'Secure Boot is off now' && !/It is on now/.test(text('#page')) && {blue} === 'Continue' && on('Restart into the BIOS...')")
    a.expect("somebody who has started from the stick already can say that it stopped", "on('macOS Stopped...')")
    fits_window(a, "off now", scrolls=True)

    into()
    secure_boot(a, None)
    back()
    a.expect("what nobody can see is not told", "!$('.lines.now') && !/Secure Boot is/.test(text('#page') + text('#foot'))", "nobody can tell")
    a.press("macOS Stopped...")
    a.on("why")
    a.again()
    a.check("the note counts only once", a.page() == "return", a.page())

    # macOS has stopped, and one setting of the BIOS is next. The way back is the question how it went, not the guide.
    def answer(picture, line=""):
        a.press("Choose...", "shown")
        a.expect("nothing is chosen for the person", "!$('.shot :checked')")
        a.pick(picture)
        if line:
            a.type("#last-line", line)
        a.press("Continue", "answer")

    stick, above = a.home / DRIVES["real-bios"][0], "text('.mend b') === 'Turn on Above 4G Decoding'"
    write_log(stick, 0, START, MENU, MACOS)
    a.click("[data-way=no]")
    a.on("why")
    answer("The text stopped", "[ PCI configuration begin ]")
    a.expect("Hackbook can open the BIOS for it", f"{above} && {blue} === 'Restart into the BIOS...'")
    fits_window(a, "one setting of the bios")
    (pc / "calls").unlink()
    (pc / "answer").write_text("closed")
    a.press("Restart into the BIOS...", "sheet")
    a.expect("the sheet names the one setting, and not the guide", "/In the BIOS, turn on Above 4G Decoding, save, and start from the USB stick/.test(text('.then')) && !/guide|settings list/.test(text('.panel'))")
    fits_window(a, "restart sheet for one setting")
    a.press("Restart")
    a.sheet("Your PC was not restarted")
    a.expect("a question that was closed is no refusal of the PC", "/needs your permission/.test(text('.panel'))", "not allowed")
    a.press("OK")
    a.expect("the button stays", f"{blue} === 'Restart into the BIOS...'")
    (pc / "answer").write_text("busy")
    a.press("Restart into the BIOS...", "sheet")
    a.press("Restart")
    a.sheet("Not now")
    a.expect("an update is not cut off", "/an update/.test(text('.panel'))", "an update is going on")
    a.press("OK")
    a.check("while an update runs, nothing is asked of the PC", calls() == ["aim at the BIOS", "take it back"], calls())
    (pc / "answer").write_text("yes")
    a.press("Restart into the BIOS...", "sheet")
    a.press("Restart")
    a.until(lambda: calls()[-1:] == ["restart"], 5, "the restart")
    a.again()
    a.check("Hackbook asks how it went", a.page() == "return", a.page())
    a.click("[data-way=no]")
    a.on("answer")
    a.expect("nothing was started from the stick, so the same setting is there", above)
    write_log(stick, 5, START, MENU, MACOS)
    a.again()
    a.click("[data-way=no]")
    a.on("why")
    a.expect("after a new start the screen can have shown something else", "/What did the screen show last/.test(text('.group.asks'))")
    answer("The text stopped", "[ PCI configuration begin ]")
    a.expect("the setting is still the next one, because nobody has said that it did not help", above)
    a.click("[data-act=other]")
    a.on("shown")
    a.expect("the question is empty again", "!$('.shot :checked') && !$('#last-line').value")
    a.pick("Waiting for root")
    a.press("Continue", "answer")
    a.expect("it came further", "/USB socket/.test(text('.mend b')) && !/did not help/.test(text('#page .compared') ?? '')")


def watch_picture(a):
    """Notes every place of the outline, every angle of the fans, and how far the middle of a fan moves."""
    a.js("""window.__marks = new Set(); window.__turned = new Set(); window.__middle = {}; window.__shaken = 0; window.__pairs = {};
        window.__watch = setInterval(() => { const box = $('.marks'); if (!box) return;
          const at = [...box.children].map((n) => n.style.left + n.style.top).join(), said = text('.caption');
          if (at) window.__marks.add(at);
          if (/For (the|Wi)/.test(said)) (window.__pairs[said.slice(said.indexOf('For '))] ??= new Set()).add(at);
          $$('.tower.busy .fan').forEach((fan, i) => { window.__turned.add(`${i} ${getComputedStyle(fan).transform}`);
            const r = fan.getBoundingClientRect(), at = [r.x + r.width / 2, r.y + r.height / 2], key = `${i} ${$('.tower').getBoundingClientRect().x}`;
            const was = window.__middle[key] ??= at; window.__shaken = Math.max(window.__shaken, Math.abs(was[0] - at[0]), Math.abs(was[1] - at[1])); }); }, 40);""")


def real_tower(a):
    """The picture of a desktop PC shows what is going on, in the check and in a real build."""
    watch_picture(a)
    a.press("Check This PC", "check")
    result(a)
    a.expect("the check goes from part to part, and the fans turn", "$('.tower').dataset.kind !== 'laptop' && window.__marks.size >= 5 && window.__turned.size >= 10")
    a.expect("in the end every part is lit and the fans stand still", "!$('.tower img.lit:not(.on)') && !$('.tower.busy')")
    a.js("window.__marks.clear(); window.__turned.clear()")
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.pick("macOS 15")
    a.pick("EXAMPLE DATA 1TB")
    ask_build(a)
    a.press("Build", "build")
    a.wait("$('.tower.busy .marks i') || !$('.tower.busy')", 30)
    a.shot("building")
    a.wait("window.__marks.size >= 2 || !$('.tower.busy')", 30)
    a.shot("building goes on")
    built(a, "the build")
    moved = a.js("return [window.__marks.size, window.__turned.size]")
    # Everything is already downloaded here, so the build is short: how many parts get their turn depends on how busy this PC is.
    a.check("the build points at one part after the other, and the fans turn", moved[0] >= 2 and moved[1] >= 5, f"{moved[0]} places, {moved[1]} angles")
    pairs = a.js("return Object.entries(window.__pairs).map(([said, places]) => [said, ...places])")
    a.check("the words and the outline are always about the same part", pairs and all(len(pair) == 2 for pair in pairs), pairs)
    a.expect("at the end nothing is outlined and the fans stand still", "!$('.marks i') && !$('.tower.busy')")
    a.check("each fan turns around its own middle", a.js("return window.__shaken") < 1, a.js("return window.__shaken"))
    # Stop in the middle leaves no outline and no turning fan.
    a.press("Back", "choose")
    a.pick("macOS 14")
    ask_build(a) if not a.js("return !!sheet()") else None
    a.press("Build", "build")
    a.press("Stop")
    a.until(lambda: not a.js("return !!$('.tower.busy')"), 20, "the end")
    a.expect("after Stop nothing moves", "!$('.tower.busy') && !$('.marks i')")
    a.shot("stopped")


def real_laptop(a):
    """A laptop has its own picture, and the picture shows what is going on."""
    a.press("Check This PC", "check")
    watch_picture(a)
    time.sleep(.9)
    a.shot("checking")
    a.expect("while it checks, the parts light up one after the other", "$('.tower.busy') && $$('.tower img.lit:not(.on)').length > 0")
    result(a)
    a.expect("the picture is a laptop everywhere", "$('.tower').dataset.kind === 'laptop' && $$('.tower img').every((i) => /laptop/.test(i.getAttribute('src'))) && /laptop-small/.test($('#sidebar img').getAttribute('src'))")
    a.expect("the outline has gone from part to part, and the fan turned", "window.__marks.size >= 5 && window.__turned.size >= 10")
    a.expect("in the end every part is lit and the fan stands still", "!$('.tower img.lit:not(.on)') && !$('.tower.busy')")
    a.expect("the outlines are inside the laptop", """$$('.marks i').length && $$('.parts [name=part]').every((input) => { input.click(); return [...$('.marks').children].every((m) => { const k = 0.7; return parseFloat(m.style.top) > 90 * k && parseFloat(m.style.top) + parseFloat(m.style.height) < 410 * k && parseFloat(m.style.left) >= 0; }); })""")
    fits_window(a, "result")
    a.expect("this laptop can run macOS", "/can run macOS|able to run macOS/.test(text('.head h2'))")
    a.js("window.__marks.clear(); window.__turned.clear()")
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.pick("macOS 12")
    a.pick("EXAMPLE DATA 1TB")
    a.press("Continue", "sheet")
    a.press("Use This Drive")
    a.sheet("Use a macOS without security updates?")
    a.press("Continue Anyway")
    a.sheet("Did this PC start in its usual way?")
    a.press("Yes, It Did")
    a.sheet("Build the startup files")
    a.press("Build", "build")
    a.expect("the build has the same laptop", "$('.tower').dataset.kind === 'laptop'")
    a.wait("$('.tower.busy .marks i') || !$('.tower.busy')", 30)
    a.shot("building")
    built(a, "the build")
    moved = a.js("return [window.__marks.size, window.__turned.size]")
    # Everything is already downloaded here. An outline stays for a moment, so in a build of two seconds (an angle every 40 ms) one part can be all.
    a.check("the picture has pointed at one part after the other, and the fan turned", moved[0] >= (2 if moved[1] > 75 else 1) and moved[1] >= 5, f"{moved[0]} places, {moved[1]} angles")
    a.expect("at the end nothing is outlined and the fan stands still", "!$('.marks i') && !$('.tower.busy')")
    a.check("the fan turns around its own middle", a.js("return window.__shaken") < 1, a.js("return window.__shaken"))
    fits_window(a, "ready", ("usual",))


def real_light_sleep(a):
    """A laptop without deep sleep is told before anything is made. That stops nothing."""
    a.press("Check This PC", "check")
    result(a)
    labels = lambda: a.js("return $$('.parts [name=part]').map((i) => i.getAttribute('aria-label'))")
    a.check("sleep has a row of its own, the last one", labels()[-1] == "Sleep, No deep sleep found, With limits", labels())
    a.js("[...$$('.parts [name=part]')].pop().click()")
    a.expect("it says what to do, and nothing in the picture is marked", "/This laptop may not sleep in macOS/.test(text('#page')) && /Shut it down instead of closing the lid/.test(text('#page')) && !$('.marks i')")
    a.expect("it stops nothing", "/able to run macOS/.test(text('.head h2')) && on('Continue')")
    fits_window(a, "no deep sleep")


def real_laptop_new(a):
    """A gaming laptop of 2023: no Mac has its graphics, its card stays off, and one of its drives can crash macOS."""
    a.press("Check This PC", "check")
    result(a)
    a.expect("it is an experiment and not a no", "/would be an experiment/.test(text('.head h2'))")
    row = lambda name: a.js("return [...$$('[name=part]')].map((i) => i.getAttribute('aria-label') || i.closest('label')?.textContent || '').find((t) => t.trim().startsWith(arguments[0])) || ''", name)
    a.check("one bad drive does not speak for the others", "One stays hidden" in row("Drives"), row("Drives"))
    a.check("the graphics are an experiment", "Experimental" in row("Graphics"), row("Graphics"))
    fits_window(a, "result")
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.expect("the good drives are offered and the bad one is not", "/SN580/.test(document.body.innerText) && !/2200S/.test(text('#page'))")
    a.shot("choose")


def real_two_chips(a):
    """An NVIDIA card beside Intel graphics that simply work. macOS takes the Intel ones, and the person can choose the card."""
    a.press("Check This PC", "check")
    result(a)
    a.pick("Other parts")
    a.expect("the card is not called broken", "/What stays off.*RTX 3060 stays off in macOS.*Choose Graphics/.test(text('.check .note')) && /Stays off/.test($$('.parts .row').at(-1).textContent)")
    fits_window(a, "card off")
    a.press("Choose Graphics...", "sheet")
    a.expect("both are offered with their versions, and the present one is chosen", "$$('[name=display]').length === 2 && $$('.pick small').every((s) => /^For macOS /.test(s.textContent)) && /UHD/.test($('[name=display]:checked').closest('.row').textContent) && !on('Use It')")
    fits_window(a, "graphics")
    a.pick("RTX 3060")
    a.press("Use It")
    # The PC is judged again, and the page can't be used until that is done.
    a.wait("!sheet() && $('.parts') && /RTX 3060/.test($$('.parts .row').find((r) => /Graphics/.test(r.textContent)).textContent)", 20)
    a.settle()
    a.expect("the list is about the card now", "!/Stays off/.test(text('.parts'))")
    fits_window(a, "card chosen")
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.pick("macOS 12")
    a.expect("a version without a driver for the card says what it uses", "/Uses the Intel UHD/.test(text('.facts'))")
    fits_window(a, "older version")


SNIFFER = {
    "Motherboard": {"Name": "Example Board Z390", "Chipset": "Intel Z390"},
    "BIOS": {"Firmware Type": "UEFI", "System Type": "x64-based PC"},
    "CPU": {"Manufacturer": "Intel", "Processor Name": "Intel Core i7-8700K", "Codename": "Coffee Lake-S", "Core Count": "6", "CPU Count": "1", "SIMD Features": "SSE4.2, AVX2"},
    "GPU": {"Intel UHD Graphics 630": {"Manufacturer": "Intel", "Codename": "Coffee Lake", "Device ID": "8086-3E92", "Device Type": "Integrated GPU"}},
    "Network": {"Example Ethernet": {"Bus Type": "PCI", "Device ID": "8086-15BC"}},
    "Storage Controllers": {"Example SSD 990": {"Bus Type": "PCI", "Device ID": "144D-A80C", "Disk Drives": ["Example SSD 990"]}},
}


def real_report(a):
    """The report that Hardware Sniffer made on another PC, and files that are none."""
    def choose(text):
        (a.home / "report.json").write_text(text)
        (a.home / "pick.txt").write_text(str(a.home / "report.json"))
        a.press("Open a Report...")

    choose("not a report")
    a.sheet()
    a.expect("another file is refused with a reason", "/not a report from Hackbook or Hardware Sniffer/.test(text('.panel'))")
    a.press("OK")
    a.wait("!sheet()")
    choose(json.dumps({"CPU": SNIFFER["CPU"]}))
    a.sheet()
    a.expect("half a report is refused with what to do", "/not complete/.test(text('.panel')) && /Hardware Sniffer/.test(text('.panel'))")
    a.press("OK")
    a.wait("!sheet()")
    # Without a drive there is much to say, and all of it is about the other PC.
    choose(json.dumps({**SNIFFER, "Motherboard": {**SNIFFER["Motherboard"], "Platform": "Desktop"}, "Storage Controllers": {}}))
    a.on("check")
    result(a)
    a.expect("the advice is about that PC", "/check that PC again/.test(text('#page')) && !/this PC/i.test(text('#page'))")
    a.back("welcome")
    choose(json.dumps(SNIFFER))
    a.sheet("What kind of PC is in the report?")
    a.expect("the question is about the other PC", "!/this PC/i.test(text('.panel'))")
    a.pick("Desktop PC")
    a.press("Continue", "check")
    result(a)
    a.expect("the result is about that PC", "/that PC/i.test(text('.head h2')) && !/this PC/i.test(text('.head')) && text('#toolbar p') === 'From a saved report'")
    fits_window(a, "report")
    a.press("Continue", "terms")
    a.pick("I understand")
    a.press("Continue", "choose")
    a.pick("macOS 14")
    a.expect("the version is about that PC", "/on that PC/.test(text('#page'))")
    fits_window(a, "choose")
    a.pick("Example SSD 990")
    a.press("Continue", "sheet")
    a.expect("it says why the files are made on that PC", "/Build the files on that PC/.test(text('.panel'))")


def real_laptop_screen(a):
    """The screen hangs on the graphics card. Nobody has tried this, and the person hears it before the first decision."""
    a.press("Check This PC", "check")
    result(a)
    a.expect("the laptop is shown, and it can go on", "$('.tower').dataset.kind === 'laptop' && on('Continue')")
    a.js("$$('.parts [name=part]').at(-1).click()")
    fits_window(a, "result")
    a.press("Continue", "sheet")
    a.expect("it says that this is an experiment", "/screen hangs on the graphics card/.test(text('.panel')) && /experiment/.test(text('.panel'))", "note about the laptop")


def layout(a):
    a.expect("the window is 1120 x 660", "$('#window').offsetWidth === 1120 && $('#window').offsetHeight === 660")

    def look(name):
        a.wait("[...document.images].every((i) => i.complete)")
        # A running job goes on while the window changes, so its page keeps one size.
        fits_window(a, name, ("usual",) if name in ("checking", "build", "write") else tuple(SIZES))
        # A small screen with large text has less room. Then the page scrolls, and the buttons stay in view.
        a.size(1040, 560)
        a.expect(f"{name}: the buttons are in view in a low window", "$('#foot').getBoundingClientRect().bottom <= innerHeight + 1 && ($('#page').scrollHeight <= $('#page').clientHeight + 1 || /auto|scroll/.test(getComputedStyle($('#page')).overflowY)) && $('#page').scrollTop === 0 && $('#page h2').getBoundingClientRect().top >= $('#page').getBoundingClientRect().top", f"{name} low")
        a.size(*SIZES["usual"])

    walk(a, "after", look)


def setup_window(a):
    """The setup for Windows. Test builds show it on every system, and nothing is installed."""
    def begin(word):
        a.stop()
        a.pc["HACKBOOK_SETUP"] = word
        a.start(a.binary, False)
        # the page is drawn first, then the window appears and gets its size
        a.wait("innerWidth > 0 && document.visibilityState === 'visible' && $('#page h2') && $('.stage img') && [...document.images].every((i) => i.complete)")

    def dark(on):
        a.js("document.documentElement.dataset.theme = arguments[0] ? 'dark' : 'light'", on)

    fits = "[...document.querySelectorAll('#page *, #foot *')].every((n) => { const r = n.getBoundingClientRect(), w = $('#window').getBoundingClientRect(); return r.right <= w.right && r.bottom <= w.bottom; }) && $('#page').scrollHeight <= $('#page').clientHeight + 1"
    begin("new")
    a.expect("the window is 680 x 440", "$('#window').offsetWidth === 680 && $('#window').offsetHeight === 440")
    a.expect("it asks before anything happens", "/Set up Hackbook/.test(text('#page')) && on('Install') && on('Cancel') && $('#page input').checked")
    a.expect("everything fits", fits, "first")
    dark(True)
    a.shot("first dark")
    dark(False)
    a.click("#page label")
    a.press("Install")
    a.wait("$('.meter.wait')")
    a.expect("nobody can stop it in the middle", "off('Cancel')", "installing")
    a.wait("on('Open Hackbook')")
    a.expect("it says what is installed, and that there is no shortcut", f"/is installed/.test(text('#page')) && /not on the desktop/.test(text('#page')) && {fits}", "ready")
    begin("0.0.9")
    a.expect("an older version is updated, and nothing is asked about a shortcut", f"/This PC has version 0.0.9/.test(text('#page')) && on('Update') && !$('#page input') && {fits}", "update")
    begin("99.0.0")
    a.expect("a newer version is not replaced by accident", f"$('#foot .primary').textContent === 'Close' && on('Install Older Version') && {fits}", "older")
    begin("running")
    a.press("Install")
    a.wait("on('Try Again')")
    a.expect("Hackbook has to be closed first", f"/still open/.test(text('#page')) && {fits}", "still open")
    a.check("the page has no errors", not a.errors(), a.errors())


def mac(a):
    """Hackbook in macOS: it looks by itself, and the person answers the rest."""
    a.on("overview")
    a.wait("on('Continue')", 20)
    a.expect("the first page asks before it looks", "text('.head h2') === 'Your hackintosh is running' && on('Look and Copy...') && /RX 6600/.test(text('.mine')) && !$('.turns')")
    fits_window(a, "first page")
    a.press("Continue")
    a.wait("$('.turns') && on('Check Again')", 20)
    rows = lambda: a.js("return $$('.checks .row').map((r) => plain(r.querySelector('b').textContent) + ': ' + plain(r.querySelector('small').textContent))")
    a.check("every part has its words", rows() == [
        "Picture: The graphics driver is running.", "Sound: The driver is running. Do you hear it?", "Wi-Fi and Bluetooth: Both are on.", "USB sockets: macOS leaves none of them out.",
        "Sleep: It woke up by itself three times last night.", "Apple Account: Only you can see if messages arrive.", "Start without the stick: macOS started from WD Blue SN570."], rows())
    a.expect("one thing needs a look", "text('.head h2') === 'One thing needs a look' && text('.caption b') === '4 of 7 work' && $$('.turns path.good').length === 4 && $$('.turns path.care').length === 1")
    a.expect("nothing here sets up a PC", "!/Choose macOS|USB Stick|PC Report/.test(text('#sidebar')) && /Your Hackintosh/.test(text('#sidebar')) && /Core i5-10400, Radeon RX 6600/.test(text('#sidebar .pc'))")
    a.expect("the macOS is named", "text('#toolbar p') === 'macOS Sequoia 15.8.4'")
    fits_window(a, "overview")
    a.press("Play a Sound")
    a.sheet("Do you hear the music?")
    a.expect("it says where the sound goes", "text('.playing b') === 'Headphones'", "the music")
    a.press("Play Again")
    a.sheet("Do you hear the music?")
    a.press("Yes, I Do")
    a.wait("text('.caption b') === '5 of 7 work'")
    a.expect("the sound was heard today", "/You heard it today/.test(text('.checks'))")
    a.click("[data-ask=account]")
    a.sheet("Do messages arrive?")
    a.press("Not Now")
    a.settle()
    a.expect("no answer changes nothing", "text('.caption b') === '5 of 7 work'")
    a.click("[data-ask=account]")
    a.sheet("Do messages arrive?")
    a.press("Yes, They Do")
    a.wait("text('.caption b') === '6 of 7 work'")
    # macOS was updated, and this card needs a driver that every update takes away. The answers are still there after a restart.
    made_up_mac.write(a.home / "mac.json", macos="15.8.5", driver=False, wakes=())
    a.again()
    a.on("overview")
    a.wait("on('Check Again')", 20)
    a.expect("the update took the driver away", "text('.head h2') === 'The picture needs its driver again' && /The update took the graphics driver away/.test(text('.checks')) && /updated from 15.8.4/.test(text('#foot p')) && text('.caption b') === '6 of 7 work'", "after an update")
    made_up_mac.write(a.home / "mac.json", macos="15.8.5", wakes=())
    a.press("Check Again")
    a.wait("text('.caption b') === '7 of 7 work'", 20)
    a.expect("everything works", "text('.head h2') === 'Everything works' && $$('.turns path.good').length === 7", "everything works")


def installed(a):
    """Startup files on the drive with macOS and on a stick, and what tells how macOS was started."""
    efi, stick = a.home / "efi", a.home / "drives/SanDisk Ultra"
    other_files(a).rename(efi)
    stick.parent.mkdir(parents=True, exist_ok=True)
    started = lambda booted, there=True, more={}, **files: made_up_mac.write(a.home / "mac.json", files={"efi": str(efi), "stick": str(stick) if there else None, "booted": booted, **files}, **more)
    return efi, stick, started


def to_problem(a, problem):
    a.click("#sidebar [data-do='area repairs']")
    a.on("repairs")
    a.wait("$$('.tile-card').length === 8", 20)
    a.click(f"[data-problem={problem}]")
    a.on("repair")


def mac_files(a):
    """Updates, Startup, Repairs and Backups, with startup files that macOS opens after its password."""
    efi, stick, started = installed(a)
    (efi / "EFI/OC/OpenCore.efi").write_bytes(old_opencore(b"DBG", "1.0.7"))
    (efi / "EFI/BOOT/BOOTx64.efi").write_bytes(b"MZ" + "EFI\\OC\\OpenCore.efi".encode("utf-16le"))
    settings = config(efi)
    settings["Kernel"]["Add"] = [driver for driver in settings["Kernel"]["Add"] if driver["BundlePath"] != "WhateverGreen.kext"]
    settings["Misc"]["Boot"]["Timeout"] = 5
    (efi / "EFI/OC/config.plist").write_bytes(plistlib.dumps(settings))
    # The look that Hackbook used up to 1.3.1 is there, but not in use.
    names = "Cursor Selected Selector SetDefault Left Right ShutDown Restart BtnFocus Password Dot Enter Lock HardDrive ExtHardDrive".split()
    for name in [f"Image/Blackosx/BsxM1/{name}.icns" for name in names] + [f"Font/Font_{name}" for name in ("1x.bin", "1x.png", "2x.bin", "2x.png")]:
        (efi / "EFI/OC/Resources" / name).parent.mkdir(parents=True, exist_ok=True)
        (efi / "EFI/OC/Resources" / name).write_bytes(b"old look")
    shutil.copytree(efi, stick)
    before, began = files_of(efi), int(time.time())
    started(began - 9000)
    a.again()
    a.on("overview")
    a.wait("on('Look and Copy...')", 20)

    # The password is needed only once, and nothing is changed by looking.
    a.click("#sidebar [data-do='area backups']")
    a.on("backups")
    a.expect("a page asks before the password", "/May Hackbook look/.test(text('.look')) && !$('.copies')")
    a.press("Look and Copy...")
    a.wait("$('.copies')", 20)
    a.expect("there is a copy of the first files", "$$('.copies .row').length === 2 && /The first files/.test(text('.copies')) && $$('.copies .dot.good').length === 2 && /fit the ones on the drive/.test(text('.caption')) && off('Update the Stick...')", "backups at first")
    a.check("looking changes nothing", files_of(efi) == before)

    a.click("#sidebar [data-do='area updates']")
    a.on("updates")
    a.wait("$('.renew')", 20)
    a.expect("OpenCore comes first", "text('.head h2') === 'Two updates fit this PC' && /^OpenCore 1.0.8/.test(text('.renew .row b')) && $$('.renew .btn').length === 2 && on('Get Ready...')")
    fits_window(a, "updates")
    a.press("Get Ready...", "sheet")
    a.expect("it says what is still missing", "$$('.ready .dot.care').length === 2 && $$('.ready .dot.good').length === 1 && off('Open System Settings')", "before an update of macOS")
    a.click(".ready .tick")
    a.wait("on('Open System Settings')")
    a.press("Not Now")
    a.settle()
    a.js("$$('.renew button.row')[0].click()")
    a.sheet("macOS Tahoe 26")
    a.press("OK")
    a.settle()
    a.press("Update...", "sheet")
    a.expect("the question is about the drive", "text('.panel h2') === 'Update OpenCore to 1.0.8?' && /on a drive of this PC/.test(text('.panel p'))")
    a.press("Cancel")
    a.settle()
    a.js("$$('.renew button.row')[0].click()")
    a.sheet("macOS Tahoe 26")
    a.press("OK")
    a.expect("after Cancel the list is still there, and its buttons work", "$$('.renew .btn').length === 2 && on('Update...') && document.documentElement.dataset.page === 'updates'")

    def update():
        a.press("Update...", "sheet")
        a.press("Update")
        a.until(lambda: a.js("return document.documentElement.dataset.page === 'updated' || (!!sheet() && on('OK'))"), 60, "the end of the update")
        a.on("updated")

    update()
    a.click("#sidebar [data-do='area updates']")
    a.on("updates")
    a.wait("$('.renew')", 20)
    a.expect("the update is not offered twice", "!buttons('Update...').length", "updates after the update")
    a.click("#toolbar [aria-label=Back]")
    a.on("updated")
    a.press("Undo the Update...", "sheet")
    a.press("Go Back")
    a.sheet("The earlier files are back")
    a.press("OK")
    a.on("updates")
    a.wait("$('.renew')", 20)
    a.expect("after going back the update is offered again", "/^OpenCore 1.0.8/.test(text('.renew .row b')) && on('Update...')", "updates after going back")
    a.check("the files from before are back", files_of(efi) == before)
    update()
    a.expect("the page belongs to this area", "text('#toolbar h1') === 'Updates' && /WD Blue SN570/.test(text('.stage')) && /choose Backups/.test(text('.lines')) && !!$('#sidebar [aria-current=page]')", "after the update")
    a.check("OpenCore is new and the settings stay", len(files_of(efi)["EFI/OC/OpenCore.efi"]) > 10000 and config(efi)["Misc"]["Boot"]["Timeout"] == 5)
    a.check("the stick keeps the old one", files_of(stick) == before)

    a.click("#sidebar [data-do='area startup']")
    a.on("startup")
    a.wait("$('.starts select')", 20)
    fits_window(a, "startup")
    a.expect("the page shows the settings", "$('[data-choose=wait]').value === '5' && $('[data-choose=look]').selectedOptions[0].text === 'Only words' && [...$('[data-choose=look]').options].map((o) => o.text).join() === 'Hackbook,BsxM1,Only words' && $('.menu.text') && off('Review and Save...')")
    a.js("const s = $('[data-choose=wait]'); s.value = '10'; s.dispatchEvent(new Event('change', { bubbles: true }))")
    a.wait("on('Review and Save...')")
    a.click("[data-toggle=text]")
    a.wait("/2 changes are not saved/.test(text('#foot p'))")
    a.click("#lights button[aria-label=Close]")
    a.sheet("Close without saving 2 changes?")
    a.press("Cancel")
    a.settle()
    a.click("#sidebar [data-do='area repairs']")
    a.on("repairs")
    a.click("#lights button[aria-label=Close]")
    a.sheet("Close without saving 2 changes?")
    a.press("Cancel")
    a.settle()
    a.click("#sidebar [data-do='area startup']")
    a.on("startup")
    a.wait("$('.starts select') && /2 changes are not saved/.test(text('#foot p'))", 20)
    a.js("const s = $('[data-choose=look]'); s.value = [...s.options][1].value; s.dispatchEvent(new Event('change', { bubbles: true }))")
    a.wait("$('.menu ul')", 40)
    a.expect("the look that was in the files can be used", "/Starts in 10 seconds/.test(text('.menu')) && /BsxM1/.test(text('.caption')) && !$('.menu.own')", "startup with another look")
    a.js("const s = $('[data-choose=look]'); s.value = 'Hackbook'; s.dispatchEvent(new Event('change', { bubbles: true }))")
    a.wait("$('.menu.own')", 40)
    a.wait("$$('.menu.own img').every((i) => i.naturalWidth === 192)")
    a.expect("the picture follows", "/Starts in 10 seconds/.test(text('.menu')) && /Hackbook/.test(text('.caption')) && $$('.menu.own img').length === 2", "startup with our look")
    fits_window(a, "startup with our look")
    a.press("Review and Save...", "sheet")
    a.shot("review")
    a.click(".panel .btn.primary") if a.js("return on('Save')") else a.press("Save Anyway")
    a.sheet("Saved")
    a.press("OK")
    a.wait("off('Review and Save...')")
    boot = config(efi)["Misc"]["Boot"]
    a.check("the settings are on the drive", boot["Timeout"] == 10 and boot["PickerMode"] == "External" and boot["PickerVariant"] == "Hackbook" and "-v" not in config(efi)["NVRAM"]["Add"]["7C436110-AB2A-4BBB-A880-FE41995C9F82"]["boot-args"].split(), str(boot))
    a.press("More in the Editor...", "editor")
    a.press("Close the Editor", "startup")
    a.wait("$('.starts select')", 20)

    # One repair, first on the stick, and after a start from it on the drive.
    now = files_of(efi)
    a.click("#sidebar [data-do='area repairs']")
    a.on("repairs")
    a.wait("$$('.tile-card').length === 8", 20)
    a.expect("it knows about the night", "$$('.tile-card.found').length === 1 && /woke up by itself last night/.test(text('.tile-card.found'))")
    fits_window(a, "repairs")
    a.click("[data-problem=sleep]")
    a.on("repair")
    a.expect("the reason is there", "text('.head h2') === 'Something on USB wakes this PC' && $$('.night li').length === 8 && $$('.night li.care').length === 3 && on('Put on the Stick...') && !on('It Works Now')")
    fits_window(a, "sleep")
    a.press("Put on the Stick...", "sheet")
    a.shot("the question before the repair")
    a.press("Put on the Stick")
    a.wait("text('.head h2') === 'The change is ready. Start with it'", 20)
    patches = lambda place: [p["Find"] for p in config(place)["ACPI"]["Patch"]]
    a.check("only the stick has the change", patches(stick) and any(name.startswith("EFI/OC/ACPI/SSDT") for name in files_of(stick)) and files_of(efi) == now, str(patches(stick)))
    time.sleep(1.1)
    started(int(time.time()), from_stick=True)
    time.sleep(1.1)
    a.again()
    a.on("overview")
    a.wait("on('Check Again') || on('Continue')", 20)
    a.click("#sidebar [data-do='area repairs']")
    a.wait("$$('.tile-card').length === 8", 20)
    a.click("[data-problem=sleep]")
    a.on("repair")
    a.expect("now it asks", "text('.head h2') === 'Did it help?' && on('It Works Now') && on('It Did Not Help') && on('Change the Drive...')", "did it help")
    a.press("It Works Now", "sheet")
    a.press("Change the Drive")
    a.sheet("The drive has the change too")
    a.press("OK")
    a.on("repairs")
    a.check("the drive has it too, once", len(patches(efi)) == len(patches(stick)) == 1)

    # A change that did not help goes back. OpenCore puts the drive in front that it was started from, so this one is never made on the stick.
    before_first, on_stick_first = files_of(efi), files_of(stick)
    started(int(time.time()) - 1, from_stick=True)
    time.sleep(1.1)
    a.wait("$$('.tile-card').length === 8", 20)
    a.click("[data-problem=windows]")
    a.on("repair")
    fits_window(a, "windows")
    a.press("Change the Files...", "sheet")
    a.expect("the question names the drive", "/It goes on WD Blue SN570/.test(text('.panel'))", "the question before a change of the drive")
    a.press("Change the Files")
    a.wait("text('.head h2') === 'The change is ready. Start with it'", 20)
    a.check("OpenCore puts itself in front, on the drive", config(efi)["Misc"]["Boot"]["LauncherOption"] == "Full" and config(efi)["UEFI"]["Quirks"]["RequestBootVarRouting"] is True and files_of(stick) == on_stick_first)
    a.press("It Did Not Help")
    a.wait("text('.head h2') === 'Windows has put itself in front'", 20)
    a.check("the change is gone again", files_of(efi) == before_first)
    a.press("Back", "repairs")

    # Every problem has a page that fits.
    for problem in ("sound", "internet", "picture", "usb", "account", "clock"):
        a.wait("$$('.tile-card').length === 8", 20)
        a.click(f"[data-problem={problem}]")
        a.on("repair")
        fits_window(a, problem, ("smallest", "usual"))
        a.press("Back", "repairs")

    # Back to the first files, and the stick gets what works.
    a.click("#sidebar [data-do='area backups']")
    a.on("backups")
    a.wait("$('.copies') || on('Look and Copy...')", 20)
    if a.js("return on('Look and Copy...')"):
        a.press("Look and Copy...")
    a.wait("$$('.copies .row').length >= 5", 20)
    a.expect("each copy says what came after it", "/Before OpenCore 1.0.8/.test(text('.copies')) && /Before the change for sleep/.test(text('.copies')) && on('Update the Stick...')")
    fits_window(a, "backups")
    a.press("Update the Stick...")
    a.sheet("Restart first")
    a.press("Update Anyway...")
    a.sheet("Put the files of WD Blue SN570 on SanDisk Ultra?")
    a.press("Update the Stick")
    a.wait("/fit the ones on the drive/.test(text('.caption'))", 30)
    def oc(place):
        """The files, without the two settings that are right for a stick and wrong for a drive, or the other way round."""
        all_of = {name: data for name, data in files_of(place).items() if name.startswith("EFI/")}
        settings = plistlib.loads(all_of["EFI/OC/config.plist"])
        kept.append((settings["Misc"]["Boot"].pop("Timeout"), settings["Misc"]["Debug"].pop("Target")))
        return {**all_of, "EFI/OC/config.plist": settings}
    kept = []
    a.check("both have the same files now", oc(stick) == oc(efi))
    a.js("$$('[data-back]').at(-1).click()")
    a.sheet("Go back to the files from")
    a.shot("go back")
    a.press("Go Back")
    a.sheet("The files are back")
    a.press("OK")
    a.check("the first files are back", files_of(efi) == before)
    out = a.home / "copy"
    out.mkdir()
    (a.home / "pick.txt").write_text(str(out))
    a.press("Save a Copy Elsewhere...", "sheet")
    a.press("Choose a Folder...")
    a.sheet("The copy is saved")
    a.press("OK")
    a.check("the copy is complete", oc(out) == oc(efi))

    # Nobody knows yet if macOS starts with the new files of the stick. After a start from it, they can go on the drive.
    a.expect("files that macOS has not started with stay on the stick", "!buttons('Copy to the Drive...').length && /not the same/.test(text('.caption'))")
    time.sleep(1.1)
    started(int(time.time()) + 60, from_stick=True)
    a.again()
    a.on("overview")
    a.wait("on('Check Again') || on('Continue')", 20)
    a.click("#sidebar [data-do='area backups']")
    a.on("backups")
    def to_drive():
        a.wait("on('Copy to the Drive...')", 20)
        a.press("Copy to the Drive...", "sheet")
        a.expect("the question names both", "text('.panel h2') === 'Put the files of SanDisk Ultra on WD Blue SN570?' && /files from before are kept/.test(text('.panel'))", "to the drive")
        a.press("Copy to the Drive")
        a.sheet("The drive has the files of the stick now")
        a.press("OK")
        a.wait("/fit the ones on the drive/.test(text('.caption')) && !buttons('Copy to the Drive...').length", 20)
        a.check("the drive has the files of the stick", oc(efi) == oc(stick))
        a.check("the menu of the drive goes on by itself, and nothing writes a log there", kept[-2][0] != 0 and kept[-2][1] != 67, kept[-2:])
        a.expect("the way back is in the list", "/Before the files of the stick/.test(text('.copies'))")

    a.press("Copy to the Drive...", "sheet")
    a.press("Cancel")
    a.check("Cancel changes nothing on the drive", files_of(efi) == before)
    to_drive()
    # A change that did not help, and the drive was changed after it. The question must end all the same.
    to_problem(a, "windows")
    a.press("Change the Files...", "sheet")
    a.press("Change the Files")
    a.wait("text('.head h2') === 'The change is ready. Start with it'", 20)
    a.click("#sidebar [data-do='area backups']")
    a.on("backups")
    a.wait("$('.copies')", 20)
    a.expect("OpenCore in front of Windows is a matter of the drive, so the stick still fits", "/fit the ones on the drive/.test(text('.caption')) && !buttons('Copy to the Drive...').length")
    a.click("#sidebar [data-do='area startup']")
    a.on("startup")
    a.wait("$('.starts select')", 20)
    a.js("const s = $('[data-choose=wait]'); s.value = '15'; s.dispatchEvent(new Event('change', { bubbles: true }))")
    a.press("Review and Save...", "sheet")
    a.press("Save" if a.js("return on('Save')") else "Save Anyway")
    a.sheet("Saved")
    a.press("OK")
    to_problem(a, "windows")
    a.press("It Did Not Help")
    a.sheet("The change is still in the files")
    a.shot("changed again since then")
    a.press("OK")
    a.wait("!sheet() && text('.head h2') === 'Windows has put itself in front'", 20)
    # Without the stick.
    started(int(time.time()), there=False)
    a.click("#sidebar [data-do='area overview']")
    a.on("overview")
    a.click("#sidebar [data-do='area backups']")
    a.wait("/Plug it in/.test(text('.caption')) && off('Update the Stick...')", 20)
    a.shot("without the stick")
    a.check("the page has no errors", not a.errors(), a.errors())


def mac_sleep(a):
    """A laptop that does not wake up. The settings of macOS change only after a question, and come back exactly as they were."""
    laptop = "MacBookPro16,1"

    def now(log=None, booted=None, typed=True, **more):
        booted = {"sysctl -n kern.boottime": f"{{ sec = {booted}, usec = 1 }} Thu"} if booted else {}
        made_up_mac.write(a.home / "mac.json", model=laptop, log=log, also=made_up_mac.sleeps(typed=typed) | booted, **more)

    def look():
        a.again()
        a.on("overview")
        a.wait("on('Check Again') || on('Continue')", 20)
        if a.js("return on('Continue')"):
            a.press("Continue")
            a.wait("on('Check Again')", 20)

    # macOS never says why, so the page does not say it either. The person does.
    now(made_up_mac.no_waking(), int(time.time()) - 600, typed=False)
    look()
    to_problem(a, "sleep")
    a.expect("it says only what macOS wrote down", "text('.head h2') === 'macOS wrote down no waking' && $$('.night li').length === 2 && /Did not wake up/.test(text('.night')) && on('It Does Not Wake Up') && !$('[data-card]')")
    fits_window(a, "no waking")
    a.press("It Does Not Wake Up")
    a.wait("on('Change Sleep Settings...')", 20)
    a.expect("the page says that it can be the reason", "text('.head h2') === 'Hibernation can be the reason' && /changes three settings of macOS, not the startup files/.test(text('.mend')) && /If the battery runs empty, unsaved work is lost/.test(text('.mend'))")
    fits_window(a, "sleep without hibernating")
    a.press("Change Sleep Settings...", "sheet")
    a.expect("the question names every setting", "text('.panel h2') === 'Sleep without hibernating?' && $$('.asked .row').length === 3 && text('.named') === 'In macOS: hibernatemode, standby, autopoweroff'")
    fits_window(a, "the question before")
    a.press("Cancel")
    a.expect("Cancel changes nothing", "on('Change Sleep Settings...')")
    a.press("Change Sleep Settings...", "sheet")
    a.press("Change Settings")
    a.sheet("The sleep settings were not changed")
    a.shot("the password was not typed")
    a.press("OK")
    a.expect("the change is still offered", "on('Change Sleep Settings...')")

    now(made_up_mac.no_waking(), int(time.time()) - 600)
    a.press("Change Sleep Settings...", "sheet")
    a.press("Change Settings")
    a.wait("text('.head h2') === 'Let it sleep for a night'", 20)
    a.expect("Undo and what to do now are there", "/macOS sleeps without hibernating/.test(text('.mend')) && on('Undo...') && on('Done')")
    fits_window(a, "changed, with Undo")

    # The PC started anew after the change, and no log tells of a sleep.
    now(made_up_mac.no_waking(), int(time.time()) + 200)
    look()
    a.expect("the overview asks too", "/Did the change for sleep help/.test(text('.checks'))")
    to_problem(a, "sleep")
    a.expect("it asks if it helped", "text('.head h2') === 'Did it help?' && on('It Did Not Help') && on('It Works Now')")
    a.shot("a start after the change")

    # The same thing again: only one answer is possible.
    now(made_up_mac.no_waking(ahead=2), int(time.time()) + 36000)
    look()
    to_problem(a, "sleep")
    a.expect("a night without a waking can't be a yes", "text('.head h2') === 'Did it help?' && $('.night') && !on('It Works Now')")
    fits_window(a, "did it help")
    a.press("It Did Not Help")
    a.wait("text('.head h2') === 'Something else keeps it from waking up'", 20)
    a.expect("the settings are back, and other ways come first", "$('.lines') && on('Change Sleep Settings...') && !buttons('Undo...').length")
    fits_window(a, "it did not help")

    # Once more, and the PC wakes up. Undo stays on the page.
    now(None, int(time.time()) - 600, wakes=())
    look()
    to_problem(a, "sleep")
    a.press("It Does Not Wake Up")
    a.wait("on('Change Sleep Settings...')", 20)
    a.press("Change Sleep Settings...", "sheet")
    a.press("Change Settings")
    a.wait("text('.head h2') === 'Let it sleep for a night'", 20)
    now(None, int(time.time()) + 200, wakes=())
    look()
    to_problem(a, "sleep")
    a.press("It Works Now")
    a.sheet("Good")
    a.press("OK")
    to_problem(a, "sleep")
    a.wait("on('Undo...')", 20)
    a.press("Undo...", "sheet")
    a.shot("the question before Undo")
    a.press("Undo")
    a.wait("!buttons('Undo...').length", 20)
    kept = json.loads(next(a.home.rglob("installed.json")).read_text())
    a.check("nothing is left of the change", kept["no_hibernation"] is None, kept["no_hibernation"])


def mac_agent(a):
    """In macOS too, a person finds how to connect an AI agent, and what it can do there."""
    built = Path(a.binary)

    def place(folder):
        """The program runs from another folder, as an app in macOS does."""
        folder.mkdir(parents=True)
        shutil.copy(built, folder / "hackbook")
        shutil.copy(built.with_name("hackbook-cli"), folder / "hackbook-cli")
        a.binary = folder / "hackbook"
        a.again()
        a.on("overview")
        a.wait("on('Check Again') || on('Continue')", 20)

    def to_agent():
        a.click("#sidebar [data-do='area repairs']")
        a.on("repairs")
        a.wait("$$('.tile-card').length === 8", 20)

    # The way to the app has a space in it.
    app = a.home / "My Apps/Hackbook.app/Contents/MacOS"
    place(app)
    a.press("Continue")
    a.wait("on('Check Again')", 20)
    to_agent()
    a.expect("Repairs has a way to an agent", "on('Connect an AI Agent...') && on('Open the Editor...')")
    fits_window(a, "repairs with the agent")
    a.press("Connect an AI Agent...")
    a.sheet("Connect an AI Agent")
    a.expect("it says what an agent can do here", "/look at this hackintosh/.test(text('.panel')) && !/build or repair startup files/.test(text('.panel')) && /your serial numbers or your password/.test(text('.safe'))")
    a.expect("a path with a space is one word in the terminal", f"$('.command code').textContent === `claude mcp add --scope user hackbook -- '{app}/hackbook-cli' mcp`")
    a.expect("the settings file has the plain path", f"JSON.parse($$('.command code')[1].textContent).mcpServers.hackbook.command === '{app}/hackbook-cli'")
    fits_window(a, "agent in macOS")
    a.press("Done")
    a.on("repairs")
    a.press("Settings", "sheet")
    a.expect("the settings say it too", "/find out what does not work here/.test(text('.panel'))")
    a.press("Set Up...")
    a.sheet("Connect an AI Agent")
    a.press("Done")
    a.sheet("Settings")
    a.press("Done")

    # macOS runs an app that was only downloaded from a folder that is gone later.
    place(a.home / "AppTranslocation/6E1C/d/Hackbook.app/Contents/MacOS")
    to_agent()
    a.press("Connect an AI Agent...")
    a.sheet("Connect an AI Agent")
    a.expect("a path that is gone later is not given", "/Move Hackbook to Applications first/.test(text('.panel')) && !$('.command')")
    fits_window(a, "agent before Applications")
    a.press("Done")
    a.on("repairs")


def mac_repairs(a):
    """Repairs that go another way than usual: a stick that comes at the wrong moment, a no that becomes a yes, and an
    OpenCore that does not say where it was started from."""
    efi, stick, started = installed(a)
    settings = config(efi)
    options = settings["NVRAM"]["Add"]["7C436110-AB2A-4BBB-A880-FE41995C9F82"]
    options["boot-args"] += " alcid=99"
    (efi / "EFI/OC/config.plist").write_bytes(plistlib.dumps(settings))
    shutil.copytree(efi, stick)
    first = files_of(efi)
    sound = lambda place: config(place)["NVRAM"]["Add"]["7C436110-AB2A-4BBB-A880-FE41995C9F82"]["boot-args"].split()

    def restart(ahead=0, **more):
        """`ahead`: two starts in the same minute count as one, so a later one can be some seconds in the future."""
        time.sleep(1.1)
        started(int(time.time()) + ahead, **more)
        time.sleep(1.1)
        a.again()
        a.on("overview")
        a.wait("on('Check Again') || on('Continue') || on('Look and Copy...')", 20)

    # Backups is left before its list is there, and the stick comes after that.
    restart(there=False)
    a.click("#sidebar [data-do='area backups']")
    a.on("backups")
    a.press("Look and Copy...")
    a.wait("$('.copies') && /Plug it in/.test(text('.caption'))", 20)
    a.click("#sidebar [data-do='area repairs']")
    a.on("repairs")
    slow(a, "home_backups", 2000)
    a.click("#sidebar [data-do='area backups']")
    a.on("backups")
    a.click("#sidebar [data-do='area repairs']")
    a.on("repairs")
    time.sleep(2.5)
    started(int(time.time()) - 60)
    a.click("#sidebar [data-do='area backups']")
    a.wait("/SanDisk Ultra/.test(text('.caption'))", 20)
    a.expect("a stick that came later is seen", "/fit the ones on the drive/.test(text('.caption')) && !buttons('Copy to the Drive...').length", "the stick came later")

    # The page names the drive, and then there is a stick.
    started(int(time.time()) - 60, there=False)
    to_problem(a, "sleep")
    a.press("Change the Files...", "sheet")
    started(int(time.time()) - 60)
    a.press("Change the Files")
    a.sheet("There is a USB stick now")
    a.shot("a stick at the wrong moment")
    a.press("OK")
    a.wait("on('Put on the Stick...')")
    a.check("nothing was changed", files_of(efi) == files_of(stick) == first)

    # No sound, and then it was only turned down.
    a.click("#sidebar [data-do='area overview']")
    a.on("overview")
    if a.js("return on('Continue')"):
        a.press("Continue")
    a.wait("on('Play a Sound')", 20)
    a.press("Play a Sound")
    a.sheet("Do you hear the music?")
    a.press("No Sound")
    a.wait("$('[data-row=sound][data-act=look]')")
    a.click("[data-row=sound]")
    a.on("repair")
    a.expect("a no can be taken back", "text('.head h2') === 'Try other settings for the sound' && on('It Works Now') && !buttons('It Did Not Help').length", "after a no")
    a.press("It Works Now")
    a.sheet("Good")
    a.press("OK")
    a.on("repairs")
    a.click("#sidebar [data-do='area overview']")
    a.on("overview")
    a.expect("the overview knows it", "/You heard it today/.test(text('.checks'))")

    # The settings on the stick did not help, and then they did after all. They have to go on the drive.
    to_problem(a, "sound")
    number = a.js("return text('.mend b, .options b').match(/[0-9]+/)[0]")
    a.press("Put on the Stick...", "sheet")
    a.press("Put on the Stick")
    a.wait("text('.head h2') === 'The change is ready. Start with it'", 20)
    a.check("only the stick has the new number", f"alcid={number}" in sound(stick) and "alcid=99" in sound(efi), (sound(stick), sound(efi)))
    restart(from_stick=True)
    to_problem(a, "sound")
    a.expect("it asks after a start from the stick", "text('.head h2') === 'Did it help?' && on('It Did Not Help')")
    a.press("It Did Not Help")
    a.wait("/^Try the next settings|^You have tried all/.test(text('.head h2'))", 20)
    a.press("It Works Now", "sheet")
    a.expect("a late yes leads to the drive too", "text('.panel h2') === 'Make the same change on the drive?'", "a late yes")
    a.press("Change the Drive")
    a.sheet("The drive has the change too")
    a.press("OK")
    a.check("the drive has the number", f"alcid={number}" in sound(efi) and "alcid=99" not in sound(efi), sound(efi))

    # Nobody knows where macOS was started from.
    to_problem(a, "sleep")
    a.press("Put on the Stick...", "sheet")
    a.press("Put on the Stick")
    a.wait("text('.head h2') === 'The change is ready. Start with it'", 20)
    restart(200, from_stick=True, tells=False)
    to_problem(a, "sleep")
    a.expect("Hackbook says that it does not know, and asks", "text('.head h2') === 'Did it help?' && /does not say where it was started from/.test(text('.head p')) && on('Change the Drive...')")
    fits_window(a, "nobody knows the start")
    a.click("#sidebar [data-do='area backups']")
    a.on("backups")
    a.wait("$('.copies') && on('Update the Stick...')", 20)
    a.expect("no copy is called not started, and the files of the stick are not offered", "!/Not started with yet|Restart to try them/.test(text('.copies')) && !buttons('Copy to the Drive...').length")
    a.press("Update the Stick...")
    a.sheet("Has macOS started with these files?")
    a.press("Cancel")

    # More sockets than macOS can use: the longest list of steps.
    started(int(time.time()) - 60, more={"sockets": 16})
    a.click("#sidebar [data-do='area overview']")
    a.on("overview")
    a.press("Check Again")
    a.wait("$('[data-row=usb]') && on('Check Again')", 20)
    to_problem(a, "usb")
    a.expect("too many sockets are told", "text('.head h2') === 'There are more sockets than macOS can use' && /Copy to the Drive/.test(text('.lines')) && /Yes, macOS is running/.test(text('.lines'))")
    fits_window(a, "too many sockets")
    a.check("the page has no errors", not a.errors(), a.errors())


def told(a):
    """The lines on the sheet: {label: value}. What can be typed or chosen counts as it is."""
    return a.js("""return Object.fromEntries($$('.public .row').map((r) => {
        const field = r.querySelector('input, select');
        return [plain(r.firstElementChild.firstChild.textContent), plain(!field ? r.querySelector('b').textContent : field.value && (field.selectedOptions?.[0].textContent ?? field.value))];
    }))""")


def opened_page(a):
    """What would be in the browser now: {field: text}."""
    file = a.home / "browser.txt"
    a.until(file.exists, 5, "the address")
    address = file.read_text()
    file.unlink()
    a.check("only the form of Hackbook is opened", address.startswith("https://github.com/aalmamunsikder/hackbook/issues/new?template=real-pc.yml&") and len(address) <= 2000, address)
    return dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(address).query))


def tell(a):
    """What others can read about this PC, in macOS. The person sees every line first."""
    a.on("overview")
    a.wait("on('Continue')", 20)
    a.expect("the first page does not ask for a report", "!on('Tell Others How It Went...')")
    a.press("Continue")
    a.wait("on('Check Again')", 20)
    fits_window(a, "overview with the button")
    a.press("Tell Others How It Went...")
    a.sheet("Tell others how it went")
    lines = told(a)
    a.check("every line is known, and the PC is empty because macOS says it is a Mac", {name: text for name, text in lines.items() if name != "Hackbook"} == {
        "Maker and model": "", "Processor": "Intel Core i5-10400", "Graphics": "AMD Radeon RX 6600", "macOS": "Sequoia 15.8.4", "How far it came": "macOS is installed and runs",
        "Works": "Picture, Wi-Fi and Bluetooth, USB sockets, start without the stick", "Needs a look": "Sleep: it wakes up by itself", "Not tried or not sure": "Sound, Apple Account"}, lines)
    a.expect("it says what is never sent", "/Never sent: serial numbers, your name/.test(text('.never-sent')) && /nothing is public until you send it there/.test(text('.never-sent'))")
    a.type(".public input", "MSI MAG B460 TOMAHAWK")
    fits_window(a, "tell others")
    a.press("Copy Text")
    a.expect("copying keeps the sheet open", "sheet() && on('Copied')", "copied")
    a.wait("on('Copy Text')", 4)
    a.check("nothing is opened before the person wants it", not (a.home / "browser.txt").exists())
    a.press("Open on GitHub...")
    form = opened_page(a)
    a.check("the form has the same lines", form.get("pc") == "MSI MAG B460 TOMAHAWK" and form.get("how-far") == lines["How far it came"] and form.get("works") == lines["Works"] and form.get("look") == lines["Needs a look"], form)
    a.check("no drive is named", "WD Blue" not in json.dumps(form) and "iMac" not in json.dumps(form), form)
    a.settle()
    a.click("#sidebar [data-do=help]")
    a.sheet("Get Help")
    fits_window(a, "help with the button", ("usual",))
    a.press("Tell Others How It Went...")
    a.sheet("Tell others how it went")
    a.press("Cancel")
    a.settle()
    a.check("Cancel opens nothing", not (a.home / "browser.txt").exists() and not a.js("return !!sheet()"))


def real_tell(a):
    """After a start that stopped, and without any start."""
    a.press("Check This PC", "check")
    result(a)
    a.click("#sidebar [data-do=help]")
    a.sheet("Get Help")
    a.press("Tell Others How It Went...")
    a.sheet("Tell others how it went")
    lines = told(a)
    a.check("what Hackbook does not know is asked", lines.get("How far it came") == "" and lines.get("Processor") == "Intel Core i7-6700K" and "macOS" not in lines, lines)
    fits_window(a, "tell others, nothing known")
    a.js("const s = $('.public select'); s.value = 'installer'; s.dispatchEvent(new Event('change', { bubbles: true }))")
    a.press("Open on GitHub...")
    form = opened_page(a)
    a.check("the choice of the person is in the form", form.get("how-far") == "The installer started", form)

    drive = a.home / DRIVES["real-tell"][0]
    drive.parent.mkdir(parents=True, exist_ok=True)
    other_files(a).rename(drive)
    write_log(drive, 0, START, MENU, MACOS)
    a.again()
    a.on("welcome")
    a.click("[data-why]")
    a.on("why")
    a.press("Choose...", "shown")
    a.pick("Waiting for root")
    a.type("#last-line", "Still waiting for root device")
    a.press("Continue", "answer")
    a.press("It Did Not Help")
    a.wait("on('Tell Others How It Went...')", 20)
    time.sleep(.5)  # a new page ignores the second click of a double click
    a.press("Tell Others How It Went...")
    a.until(lambda: a.js("return !!sheet()"), 20, "the look at this PC")
    a.sheet("Tell others how it went")
    lines = told(a)
    a.check("after a stop there is the last line and what was tried", lines.get("How far it came") == "It stopped while text was running" and lines.get("Last on the screen") == "Still waiting for root device" and lines.get("Tried so far") == "Another USB socket" and "Works" not in lines, lines)
    a.check("the parts are there although nobody has checked this PC since the start", lines.get("Processor") == "Intel Core i7-6700K" and lines.get("Graphics") == "AMD Radeon RX 6600", lines)
    fits_window(a, "tell others after a stop", scrolls=True)
    a.js("const f = $('.public [data-line=last]'); f.value = 'en0 00:11:22:33:44:55 <b>&title=x'; f.dispatchEvent(new Event('input', { bubbles: true }))")
    a.press("Open on GitHub...")
    form = opened_page(a)
    a.check("a network address is taken out, and nothing else can be put into the address", form.get("last") == "en0 [taken out] <b>&title=x" and form.get("title", "").startswith("[PC] "), form)


SCENARIOS = {f.__name__.replace("_", "-"): f for f in (tell, real_tell, mac, mac_files, mac_repairs, mac_sleep, mac_agent, real_light_sleep, happy, layout, after_installing, erase, windows_drive, onechange, held, keyboard, blocked, memory, opened, real_desktop, real_build, real_ports, real_ports_known, real_ports_many, real_ports_by_hand, real_ports_old_files, real_ports_closing, real_ports_two_controllers, real_ports_unknown, real_blocked, real_other_chip, real_radeon_test, real_opencore, real_later, real_not_yet, real_many, real_three, real_bluetooth, real_missing, real_raid, real_questions, real_cores, real_stick, real_offline, real_stick_choice, real_settings, real_two_sticks, real_no_way_around, real_quick_hands, real_editor, real_editor_stick, real_editor_care, real_editor_damaged, real_editor_folder, real_editor_update, real_graphics, guide_install, real_stick_faults, real_stick_stops, real_by_hand, real_gone, no_check, this_pc, real_why, real_seen, real_return, real_again, real_bios, real_tower, real_laptop, real_laptop_new, real_two_chips, real_report, real_laptop_screen, setup_window)}


def run(name, out, binary):
    a, began, results = None, time.time(), []
    try:
        a = App(name, out, binary, pc=REAL.get(name))
        results = a.results
        SCENARIOS[name](a)
        if not a.closed:  # a scenario that closes the window looks before that
            a.check("no errors in the page", not a.errors(), a.errors())
    except Exception as e:
        results.append(False)
        with PRINT:
            print(f"FAIL {name}: stopped: {e if isinstance(e, Problem) else traceback.format_exc()}", flush=True)
        try:
            a.shot("where it stopped")
            print(f"     {name}: page errors: {a.errors()}", flush=True)
        except Exception:
            pass
    finally:
        if a:
            a.close()
    return name, results.count(True), results.count(False), time.time() - began


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("scenarios", nargs="*", metavar="scenario", help=", ".join(SCENARIOS) + " (all when left out)")
    p.add_argument("--jobs", type=int, default=3)
    p.add_argument("--out", default=str(Path(tempfile.gettempdir()) / "hackbook-shots"))
    p.add_argument("--binary", default=str(BINARY))
    p.add_argument("--wayland", action="store_true")
    o = p.parse_args()
    global WAYLAND
    WAYLAND = o.wayland
    if unknown := set(o.scenarios) - set(SCENARIOS):
        p.error(f"no scenario called {', '.join(sorted(unknown))}. There are: {', '.join(SCENARIOS)}")
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    began, pool = time.time(), ThreadPoolExecutor(o.jobs)
    try:
        done = list(pool.map(lambda n: run(n, o.out, o.binary), o.scenarios or SCENARIOS))
    finally:
        pool.shutdown(wait=False, cancel_futures=True)
        for a in LIVE:
            a.closed or a.close()
    for name, good, bad, seconds in done:
        print(f"{name:14} {good:3} passed {bad:3} failed {seconds:6.1f} s")
    failed = sum(d[2] for d in done)
    print(f"{sum(d[1] for d in done)} passed, {failed} failed, {time.time() - began:.0f} s. Pictures: {o.out}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
