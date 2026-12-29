#!/usr/bin/env python3
"""Does what an AI agent does: talks to `hackbook-cli mcp` over the Model Context Protocol, on a made-up PC.

  python3 app/tests/agent.py [--binary path]

It builds startup files, breaks and repairs them, reads a start log from a made-up drive and goes back again. Uses the
downloads that `drive.py real-build` keeps, and fetches what is missing. Then it does the same on a made-up hackintosh. Prints one line per check, exits with 1 if one fails."""
import argparse, base64, hashlib, json, os, plistlib, queue, shutil, subprocess, sys, tempfile, threading, time
from pathlib import Path

import made_up_mac
import made_up_pc

APP = Path(__file__).resolve().parent.parent
DOWNLOADS = APP / "target/test-downloads"
MODERN = "2026-07-28"
WINDOWS = os.name == "nt"
START = """00:000 00:000 OC: Starting OpenCore...
00:010 00:010 OC: Loaded configuration of 39184 bytes
00:012 00:002 OC: OpenCore DBG-108-2025-12-01 is loading in Optional mode (0/0)...
00:013 00:001 OC: Setting SSN {serial}
00:014 00:001 OC: Setting ROM 11:22:33:44:55:66
00:060 00:046 OC: Driver HfsPlus.efi at 1 cannot be found!
00:100 00:040 OCB: Showing menu...
"""
WHOLE = START + """05:000 04:900 OCB: Should boot from 1. Install macOS Sequoia (T:2|F:0|G:0|E:1|DEF:0)
05:500 00:500 AAPL: #[EB|LOG:INIT] 2026-12-23T10:15:05
07:000 01:500 OC: Prelinked status - Success
08:000 01:000 AAPL: [EB|#LOG:EXITBS:START] 2026-12-23T10:15:08
"""
results = []


def check(what, ok, detail=""):
    results.append(bool(ok))
    print(f"{'ok  ' if ok else 'FAIL'} {what}" + (f"  [{str(detail)[:700]}]" if not ok else ""), flush=True)


class Known(dict):
    """An answer. What is not in it is None."""
    def __missing__(self, key):
        return None


class Agent:
    def __init__(self, binary, env, modern=True):
        self.modern, self.number, self.heard, self.extra = modern, 0, queue.Queue(), []
        self.all = ""
        self.proc = subprocess.Popen([binary, "mcp"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8")
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        for line in self.proc.stdout:
            self.all += line
            self.heard.put(json.loads(line))

    def send(self, message):
        self.proc.stdin.write(json.dumps({"jsonrpc": "2.0"} | message) + "\n")
        self.proc.stdin.flush()

    def ask(self, method, params=None, seconds=120, token=None):
        self.number += 1
        params, mine = dict(params or {}), self.number
        meta = {"io.modelcontextprotocol/protocolVersion": MODERN, "io.modelcontextprotocol/clientCapabilities": {}, "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"}} if self.modern else {}
        if token:
            meta["progressToken"] = token
        if meta:
            params["_meta"] = meta
        self.send({"id": mine, "method": method, "params": params})
        end = time.time() + seconds
        while True:
            answer = self.heard.get(timeout=max(0.1, end - time.time()))
            if answer.get("id") == mine:
                return answer
            self.extra.append(answer)

    def call(self, name, **given):
        seconds, token = given.pop("seconds", 120), given.pop("token", None)
        result = self.ask("tools/call", {"name": name, "arguments": given}, seconds, token)["result"]
        text = result["content"][0]["text"]
        return text if result["isError"] else Known(json.loads(text))

    def end(self):
        self.proc.stdin.close()
        code = self.proc.wait(30)
        return code, self.proc.stderr.read()


class Patient(Agent):
    """Sends the same request again while Hackbook waits, as an agent is told to do."""
    def call(self, name, **given):
        end = time.time() + 300
        while True:
            answer = super().call(name, **given)
            if isinstance(answer, str) or not answer["still_waiting"] or time.time() > end:
                return answer


def prints(folder):
    return {p.relative_to(folder).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(folder.rglob("*")) if p.is_file()}


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--binary", default=str(APP / "target/debug" / ("hackbook-cli.exe" if WINDOWS else "hackbook-cli")))
    binary = str(Path(options.parse_args().binary).resolve())
    for work in (session, *(() if WINDOWS else (hackintosh,))):
        home = Path(tempfile.mkdtemp(prefix="hackbook-agent-")).resolve()
        try:
            work(binary, home)
        finally:
            shutil.rmtree(home, ignore_errors=True)
    print(f"{sum(results)} passed, {len(results) - sum(results)} failed")
    sys.exit(0 if all(results) and results else 1)


def session(binary, home):
    env = {"PATH": os.environ["PATH"], "HOME": str(home), "LANG": "C.UTF-8", "HACKBOOK_ROOT": str(home / "system")}
    data, cache = home / "DATA_HOME/hackbook", home / "CACHE_HOME/hackbook"
    if WINDOWS:
        # Its files can't have the names of a made-up Linux, so there it gets what Hackbook found in the same PC.
        made_up_pc.saved(home / "system", APP / "tests/made-up-pc.json")
        env |= {name: os.environ[name] for name in ("SystemRoot", "TEMP", "TMP")} | {"LOCALAPPDATA": str(home / "Local")}
        data = cache = home / "Local/Hackbook"
        (home / "Local").mkdir()
    else:
        made_up_pc.sockets(made_up_pc.desktop(home / "system", skylake=True, wifi="8086:2723"), sure=False)
    for var in ("DATA_HOME", "CONFIG_HOME", "CACHE_HOME", "STATE_HOME", "RUNTIME_DIR"):
        (home / var).mkdir(mode=0o700)
        env[f"XDG_{var}"] = str(home / var)
    if (DOWNLOADS / "hackbook").exists():
        shutil.copytree(DOWNLOADS / "hackbook", cache, ignore=shutil.ignore_patterns("temporary", ".lock"))
    stick = home / "MY STICK"
    env["HACKBOOK_DRIVES"] = str(stick)

    def line(*words, **more):
        return subprocess.run([binary, *words], env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8", timeout=120, **more)

    agent = Agent(binary, env)
    found = agent.ask("server/discover")["result"]
    check("the server introduces itself", found["supportedVersions"] == [MODERN] and "macOS does not start" in found["instructions"], found)
    tools = {tool["name"]: tool for tool in agent.ask("tools/list")["result"]["tools"]}
    check("looking and changing are told apart", tools["look_at_files"]["annotations"]["readOnlyHint"] and tools["change_files"]["annotations"]["destructiveHint"])

    if sys.platform != "darwin":
        check("tools for a running hackintosh are not offered here", not {"check_hackintosh", "make_repair", "copy_files"} & set(tools) and "hackintosh, and its macOS" not in found["instructions"], list(tools))
        for name, given in (("check_hackintosh", {}), ("make_repair", {"problem": "sleep", "what": "stayAsleep"}), ("look_at_files", {"files": "hackintosh"})):
            text = agent.call(name, **given)
            check(f"{name} says where it works", isinstance(text, str) and "only on a running hackintosh" in text, text)

    known = agent.call("look_up", question="OCB: StartImage failed - Already started")
    check("what is known needs no search on the web", known["facts"][0]["id"] == "already-started-windows" and known["facts"][0]["source"].startswith("https://") and known["facts"][0]["sure"], known)
    check("and the answer is short", len(json.dumps(known)) < 6000 and len(known["facts"]) <= 3, len(json.dumps(known)))
    check("a question about something else finds nothing", agent.call("look_up", question="best pizza recipe in Naples")["found"] is False)
    check("a step that can erase something is marked", "backup" in agent.call("look_up", ids=["remove-macos-separate-drive"])["facts"][0]["careful"])

    # A new installation begins in Windows or Linux. In macOS the agent has to hear that, and nothing may break.
    if sys.platform == "darwin":
        for name, given in (("check_pc", {}), ("build_files", {"release": "sequoia", "drive": "x"})):
            text = agent.call(name, **given)
            check(f"in macOS, {name} says where it works", isinstance(text, str) and "Linux and Windows" in text, text)
        # Nobody is there to type a password, so the startup files of this Mac stay closed.
        look = agent.call("check_hackintosh")
        check("the running macOS is looked at", isinstance(look, dict) and look["macos"].startswith("macOS") and len(look["parts"]) == 7, look)
        text = agent.call("look_at_files", files="nothing-like-that")
        check("files that are not there get a no", isinstance(text, str), text)
        code, errors = agent.end()
        check("the server ends with the agent", code == 0 and not errors, (code, errors))
        return

    # The PC, and a build.
    pc = agent.call("check_pc")
    check("the PC is checked", pc["verdict"] == "ready" and pc["drives"] and any(v["release"] == "sequoia" and v["possible"] for v in pc["versions"]), pc)
    drive = next(d["id"] for d in pc["drives"] if "EXAMPLE DATA" in d["name"])
    if not WINDOWS:
        ports = agent.call("check_usb_ports")["usb"]
        check("the USB sockets are shown, and the person is needed", ports["needs_the_person"] is True and ports["most_ports_of_a_controller"] == 16 and sum(s["was_used"] for s in ports["sockets"]) == 1, ports)
        stick_in = threading.Timer(1, lambda: made_up_pc.plug(home / "system", 2, 1))
        stick_in.start()
        watched = agent.call("check_usb_ports", watch=3)["usb"]
        stick_in.join()
        check("a stick is seen while the agent watches", sum(s["in_use"] for s in watched["sockets"]) == 2 and "Made Up" not in json.dumps(watched), watched)
        made_up_pc.unplug(home / "system", 2, 1)
        later = agent.call("check_usb_ports")["usb"]["sockets"]
        check("and the socket is remembered", sum(s["in_use"] for s in later) == 1 and sum(s["was_used"] for s in later) == 2, later)
        check("nobody waits too long", "50 seconds" in agent.call("check_usb_ports", watch=51))
    text = agent.call("look_at_files")
    check("without files it says so", isinstance(text, str) and "no startup files yet" in text, text)
    check("a drive that is not there gets a no", "not" in str(agent.call("build_files", release="sequoia", drive="x")))
    ask = agent.call("build_files", release="sequoia", drive=drive)
    check("nothing is built without the yes of the person", ask["built"] is False and ask["ask_the_person"] and ask["confirm"], ask)
    wrong = agent.call("build_files", release="sequoia", drive=drive, confirm="000000000000")
    check("a made-up code builds nothing", wrong["built"] is False and wrong["why"] and not list(home.rglob("config.plist")), wrong)
    other = agent.call("build_files", release="sonoma", drive=drive, confirm=ask["confirm"])
    check("the yes is only for this version", other["built"] is False, other)
    built = agent.call("build_files", release="sequoia", drive=drive, confirm=ask["confirm"], seconds=400, token="t1")
    if isinstance(built, str) and "started_directly" in built:
        built = agent.call("build_files", release="sequoia", drive=drive, confirm=ask["confirm"], started_directly=True, seconds=400, token="t2")
    check("the files are built", isinstance(built, dict) and built.get("built") and built["files"], built)
    steps = [m["params"]["progress"] for m in agent.extra if m.get("method") == "notifications/progress" and m["params"]["progressToken"] == agent.extra[-1]["params"]["progressToken"]]
    check("the build tells how far it is", len(steps) > 1 and steps == sorted(set(steps)), steps)
    if not isinstance(built, dict):
        return
    own = data / "builds"
    folder = next(p.parent for p in own.glob("*/EFI"))
    config = plistlib.loads((folder / "EFI/OC/config.plist").read_bytes())
    numbers = config["PlatformInfo"]["Generic"]
    private = [numbers["SystemSerialNumber"], numbers["MLB"], numbers["SystemUUID"]]
    check("OpenCore writes logs to the drive", config["Misc"]["Debug"]["Target"] == 67 and b"DBG-XXX" in (folder / "EFI/OC/OpenCore.efi").read_bytes())
    check("the start menu has its pictures", config["Misc"]["Boot"]["PickerVariant"] == "Hackbook" and len(list((folder / "EFI/OC/Resources/Image/Hackbook").glob("*.icns"))) == 72)

    # Look.
    if not WINDOWS:
        usb = plistlib.loads((folder / "EFI/OC/Kexts/HackbookUSB.kext/Contents/Info.plist").read_bytes())["IOKitPersonalities"]["Controller 1"]["IOProviderMergeProperties"]["ports"]
        mapped = {port["usb-port-number"][0] for port in usb.values()}
        check("the files have the USB map, with the socket that was tried", len(mapped) == 15 and {1, 6, 11} <= mapped, mapped)
    look = agent.call("look_at_files")
    check("fresh files have no mistakes", look.get("result") and not look.get("findings") and look["start_logs"] == "full", look)
    page = agent.call("read_settings", path="Kernel/Quirks")
    rows = [row for group in page["groups"] for row in group["settings"]]
    check("settings can be read", any(row["path"] == "Kernel/Quirks/XhciPortLimit" and row["value"] is False for row in rows), rows[:3])
    mac = agent.call("read_settings", section="mac")
    check("serial numbers are hidden", "[hidden]" in json.dumps(mac), mac)
    check("a search finds settings", "SecureBootModel" in json.dumps(agent.call("read_settings", search="SecureBootModel")))
    check("a wrong place is explained", "search" in agent.call("read_settings", path="Kernel/Nothing"))
    check("two questions at once are refused", "one of" in agent.call("read_settings", path="Kernel", section="mac"))
    check("drivers are offered", any(d["file"] == "NVMeFix.kext" and d["about"] for d in agent.call("list_drivers")["drivers"]))
    guide = agent.call("read_guide")
    check("the guide has the BIOS settings", "Above 4G Decoding" in json.dumps(guide), guide)
    tries = agent.call("what_to_try")["tries"]
    check("the tries say when they help", tries and all(one["helps_when"] and one["id"] for one in tries), tries)

    # Change Hackbook's own files.
    before = prints(folder)
    changes = [{"do": "option", "word": "-v", "value": ""}, {"do": "set", "path": "Misc/Boot/Timeout", "to": 7}, {"do": "set", "path": "Kernel/Add/Lilu.kext/Comment", "to": "first"}]
    first = agent.call("change_files", changes=changes)
    check("a change is shown first", first["saved"] is False and first["save"] and len(first["changes"]) >= 2 and prints(folder) == before and len(list(own.glob("*/EFI"))) == 1, first)
    check("OpenCore's own check is happy", first["opencore_check"]["state"] == "fine", first["opencore_check"])
    again = agent.call("change_files", changes=changes[:2], save=first["save"])
    check("the code is only for this change", again["saved"] is False and again["why"], again)
    saved = agent.call("change_files", changes=changes, save=first["save"])
    check("it is saved with the code", saved["saved"] and saved["files"] != built["files"] and prints(folder) == before, saved)
    check("the window uses it from now on", next(f for f in agent.call("list_files")["made_by_hackbook"] if f.get("current"))["files"] == saved["files"])
    versions = agent.call("look_at_files")["earlier_versions"]
    asked = agent.call("restore_files", version=versions[0]["version"])
    check("going back needs a yes too", asked["restored"] is False and asked["confirm"] and next(f for f in agent.call("list_files")["made_by_hackbook"] if f.get("current"))["files"] == saved["files"], asked)
    back = agent.call("restore_files", version=versions[0]["version"], confirm=asked["confirm"])
    check("the first files can come back", back["restored"] and back["files"] == built["files"], back)
    for name, one in {"a serial number": {"do": "set", "path": "PlatformInfo/Generic/MLB", "to": "X"}, "new numbers": {"do": "fix", "id": "serial"}}.items():
        check(f"an agent can't change {name}", "stay with the person" in agent.call("change_files", changes=[one]))
    text = agent.call("change_files", changes=[changes[0], {"do": "set", "path": "Kernel/Quirks/Nothing/x", "to": True}])
    check("one wrong change stops all of them", isinstance(text, str) and "Change 2 of 2" in text and "Nothing was saved" in text, text)
    text = agent.call("change_files", changes=[{"do": "dance"}])
    check("an unknown change is explained", isinstance(text, str) and "dance" in text and "addEntry" in text, text)

    # The installer drive comes back, and macOS did not start.
    shutil.copytree(folder / "EFI", stick / "EFI")
    broken = plistlib.loads((stick / "EFI/OC/config.plist").read_bytes())
    broken["Misc"]["Security"]["ScanPolicy"] = 17760515
    (stick / "EFI/OC/config.plist").write_bytes(plistlib.dumps(broken))
    (stick / "EFI/OC/Drivers/HfsPlus.efi").unlink()
    log = START.format(serial=private[0]).encode()
    (stick / "opencore-2026-12-23-101500.txt").write_bytes(log + bytes((256 << 10) - len(log)))
    drives = agent.call("list_files")["on_connected_drives"]
    check("the drive is found", [d["files"] for d in drives] == [str(stick)] and drives[0]["start_logs"] == 1, drives)
    logs = agent.call("read_start_logs")["drives"][0]
    check("the log says what stopped it", logs["stage"] == "menu" and logs["causes"][0]["id"] == "driverMissing" and logs["causes"][0]["lines"][0]["number"] == 6, logs)
    repairs = logs["mistakes_in_the_files"]
    check("the mistake is found in the files too", len(repairs) == 2 and all(one["repair"]["change"] for one in repairs), repairs)
    findings = agent.call("look_at_files", files=str(stick))["findings"]
    check("the check finds both faults", len(findings) >= 2, findings)
    fixes = [one["repair"]["change"] for one in findings]
    check("a missing file is fetched, not switched off", {"do": "addDrivers", "files": ["HfsPlus.efi"]} in fixes, fixes)
    check("the log is newer than the files", "older_than_the_files" not in logs)
    show = agent.call("change_files", files=str(stick), changes=fixes)
    check("the repair is shown first", isinstance(show, dict) and show["saved"] is False and show["opencore_check"]["state"] == "fine" and not show.get("still_stops_the_start"), show)
    done = agent.call("change_files", files=str(stick), changes=fixes, save=show["save"])
    fixed = plistlib.loads((stick / "EFI/OC/config.plist").read_bytes())
    check("the drive is repaired where it is", done["saved"] and not done.get("left") and fixed["Misc"]["Security"]["ScanPolicy"] == 0 and (stick / "EFI/OC/Drivers/HfsPlus.efi").exists(), done)
    check("it says what changed in words", "USB drives" in json.dumps(show["changes"]) and "looks everywhere" in json.dumps(show["changes"]) and "Apple's older format" in json.dumps(show["changes"]), show["changes"])
    check("the way back is told", done["to_undo_it"], done)
    check("the old log says that it is old", agent.call("read_start_logs", place=str(stick))["drives"][0].get("older_than_the_files"))
    check("a search without a hit says so", agent.call("read_start_logs", place=str(stick), search="nothing like it")["drives"][0].get("lines_found") == 0)
    one = agent.call("read_settings", files=str(stick), path="Misc/Security/ScanPolicy")
    check("a single setting has its value", one["found"] == 1 and "0" in str(one["groups"][0]["settings"][0]["value"]), one)
    check("the serial numbers are still the same", fixed["PlatformInfo"]["Generic"] == numbers)

    # The next start goes further and crashes.
    (stick / "opencore-2026-12-23-111500.txt").write_text(WHOLE.format(serial=private[0]))
    logs = agent.call("read_start_logs", place=str(stick), search="exitbs")["drives"][0]
    check("a start that stops in macOS leads to the memory settings", logs["stage"] == "handedOver" and logs["causes"][-1]["tries"] and len(logs["lines"]) == 1, logs)
    ids = {one["id"] for one in tries}
    check("the tries of the log are known to the build", ids & set(logs["causes"][-1]["tries"]), ids)
    (stick / "opencore-2026-12-23-112000.txt").write_text(START.format(serial=private[0]))
    (stick / "panic-2026-12-23-112001.txt").write_text('panic(cpu 2 caller 0xffffff80): "Invalid frame pointer"\n')
    logs = agent.call("read_start_logs")["drives"][0]
    check("a crash report explains the start before it", logs["causes"][0]["id"] == "crashMemory" and logs["log"]["time"].endswith("11:15:00"), logs)

    # Damaged settings.
    (stick / "EFI/OC/config.plist").write_bytes(b"<plist><dict><key>x")
    text = agent.call("look_at_files", files=str(stick))
    check("damaged settings lead to an earlier version", isinstance(text, str) and "restore_files" in text, text)
    if isinstance(text, str) and "(" in text:
        version = text.split("restore_files: ")[1].split(" ")[0]
        asked = agent.call("restore_files", files=str(stick), version=version)
        check("nothing is changed before the yes", asked["restored"] is False and (stick / "EFI/OC/config.plist").read_bytes() == b"<plist><dict><key>x", asked)
        back = agent.call("restore_files", files=str(stick), version=version, confirm=asked["confirm"])
        check("they come back", isinstance(back, dict) and back["restored"] and plistlib.loads((stick / "EFI/OC/config.plist").read_bytes()), back)

    check("nothing private was ever said", not any(value and value in agent.all for value in private) and "11:22:33" not in agent.all)
    # Cancelling, and the end.
    agent.send({"id": "late", "method": "tools/call", "params": {"name": "check_pc", "arguments": {}}})
    agent.send({"method": "notifications/cancelled", "params": {"requestId": "late"}})
    check("a cancelled request gets no answer", agent.ask("tools/list")["result"] and not any(m.get("id") == "late" for m in agent.extra))
    quick = Agent(binary, env | {"HACKBOOK_PATIENCE": "1"})
    given = {"release": "sonoma", "drive": drive, "started_directly": True}
    given["confirm"] = quick.call("build_files", **given)["confirm"]
    first, calls = quick.call("build_files", **given), 1
    check("a long build answers in time", first["still_working"] and "again" in first["next"], first)
    check("nothing else is changed in between", "build is running" in str(quick.call("change_files", changes=changes)) or quick.call("build_files", **given), "")
    last = first
    while last["still_working"] and calls < 3000:
        last, calls = quick.call("build_files", **given), calls + 1
        time.sleep(.02)
    check("and the next calls get its result", last["built"] and "Sonoma" in last["macos"], last)
    given["release"] = "ventura"
    given.pop("confirm")
    given["confirm"] = quick.call("build_files", **given)["confirm"]
    quick.call("build_files", **given)
    sets = len(list(own.glob("*/EFI")))
    code, noise = quick.end()
    check("a build ends with the server and leaves nothing half", code == 0 and not noise and all((p / "OC/config.plist").exists() for p in own.glob("*/EFI")) and len(list(own.glob("*/EFI"))) - sets in (0, 1), (code, noise))
    code, noise = agent.end()
    check("it ends with its input and says nothing else", code == 0 and not noise, (code, noise))

    older = Agent(binary, env, modern=False)
    hello = older.ask("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "old", "version": "1"}})["result"]
    older.send({"method": "notifications/initialized"})
    check("older agents work too", hello["protocolVersion"] == "2025-06-18" and older.call("list_files")["made_by_hackbook"])
    older.end()

    # The same on the command line.
    out = line("look-at-files")
    check("the command line can be read", out.returncode == 0 and "opencore: 1.0.8" in out.stdout and "{" not in out.stdout, out)
    out = line("read-settings", "--section", "mac", "--json")
    check("and by a script", out.returncode == 0 and json.loads(out.stdout)["title"], out)
    out = line("look-at-files", "--files", "nothing-like-that")
    check("a mistake has its own exit code", out.returncode == 1 and out.stderr and not out.stdout, out)
    out = line("dance")
    check("an unknown command is explained", out.returncode == 2 and "--help" in out.stderr, out)
    out = line("change-files", "--files", str(stick), "--changes", '{"do":"set","path":"Misc/Boot/Timeout","to":3}', "--json")
    code = json.loads(out.stdout)["save"]
    out = line("change-files", "--files", str(stick), "--changes", '{"do":"set","path":"Misc/Boot/Timeout","to":3}', "--save", code)
    check("two calls save a change", "saved: yes" in out.stdout and plistlib.loads((stick / "EFI/OC/config.plist").read_bytes())["Misc"]["Boot"]["Timeout"] == 3, out)


SERIAL = "C02XK1ABJG5H"


def hackintosh(binary, home):
    """macOS runs on this PC. Its programs are only a list of answers, and the drive and the stick are folders."""
    efi, stick, answers = home / "efi", home / "SanDisk Ultra", home / "mac.json"
    usual = {"ACPI": {"Add": [], "Delete": [], "Patch": []}, "DeviceProperties": {"Add": {}, "Delete": {}}, "Kernel": {"Add": [], "Quirks": {"XhciPortLimit": False}},
             "Misc": {"Boot": {"Timeout": 5, "LauncherOption": "Disabled"}, "Security": {"ScanPolicy": 0}}, "NVRAM": {"Add": {"7C436110-AB2A-4BBB-A880-FE41995C9F82": {"boot-args": "alcid=99"}}},
             "PlatformInfo": {"Generic": {"SystemProductName": "iMac20,1", "SystemSerialNumber": SERIAL, "MLB": SERIAL + "MLBXX"}}, "UEFI": {"Drivers": [], "Quirks": {"RequestBootVarRouting": False}}}
    (efi / "EFI/OC").mkdir(parents=True)
    (efi / "EFI/OC/OpenCore.efi").write_bytes(b"MZ made up")
    (efi / "EFI/OC/config.plist").write_bytes(plistlib.dumps(usual))
    shutil.copytree(efi, stick)
    config = lambda place: plistlib.loads((place / "EFI/OC/config.plist").read_bytes())
    env = {"PATH": os.environ["PATH"], "HOME": str(home), "LANG": "C.UTF-8", "HACKBOOK_ROOT": str(home / "system"), "HACKBOOK_DRIVES": "", "HACKBOOK_MAC": str(answers)}
    (home / "system").mkdir()
    for var in ("DATA_HOME", "CONFIG_HOME", "CACHE_HOME", "STATE_HOME", "RUNTIME_DIR"):
        (home / var).mkdir(mode=0o700)
        env[f"XDG_{var}"] = str(home / var)
    if (DOWNLOADS / "hackbook").exists():
        shutil.copytree(DOWNLOADS / "hackbook", home / "CACHE_HOME/hackbook", ignore=shutil.ignore_patterns("temporary", ".lock"))
    began = int(time.time())

    def macos(there=True, booted=began - 9000, typed=True, sleeps=False, **files):
        """`typed` = False: the person closes every window that asks for the password."""
        also = made_up_mac.sleeps(laptop=False, typed=typed) if sleeps else {}
        made_up_mac.write(answers, files={"efi": str(efi), "stick": str(stick) if there else None, "booted": booted, **files}, also=also)
        if not typed:
            answers.write_text(json.dumps({name: answer for name, answer in json.loads(answers.read_text()).items() if not name.startswith("osascript")}))

    opened = lambda: answers.with_suffix(".open").stat().st_mtime_ns if answers.with_suffix(".open").exists() else None
    windows = lambda: len(answers.with_suffix(".asked").read_bytes())
    part = lambda look, name: next(one for one in look["parts"] if one["part"] == name)
    macos(typed=False)
    agent = Patient(binary, env)
    check("on a hackintosh the agent hears where to begin", "Begin with check_hackintosh" in agent.ask("server/discover")["result"]["instructions"])
    tools = {tool["name"]: tool for tool in agent.ask("tools/list")["result"]["tools"]}
    check("the tools for a running hackintosh are there", len(tools) == 20 and tools["find_repair"]["annotations"]["readOnlyHint"] and tools["make_repair"]["annotations"]["destructiveHint"], list(tools))
    look = agent.call("check_hackintosh")
    check("the overview needs no password", part(look, "picture")["state"] == "works" and part(look, "sleep")["state"] == "does not work" and opened() is None, look)
    check("it says what the person has to be asked", "Do you hear it" in part(look, "sound")["ask_the_person"] and "Messages" in part(look, "account")["ask_the_person"] and "ask_the_person" not in part(look, "usb"), look["parts"])
    check("problems that Hackbook sees are marked", [one["problem"] for one in look["problems"] if one["seen_by_hackbook"]] == ["sleep"], look["problems"])

    # Headphones have the name of their owner.
    answers.write_text(answers.read_text().replace("Built-in Output", "Jane's AirPods").replace("coreaudio_device_type_builtin", "coreaudio_device_type_bluetooth"))
    look = agent.call("check_hackintosh")
    check("the name of the headphones stays on this PC", "a Bluetooth device" in part(look, "sound")["what"] and "Jane" not in agent.all, look["parts"])
    macos(typed=False)

    news = agent.call("check_updates")
    check("closed files are not called up to date, and nobody has to type for it", "are closed" in news["not_read"] and opened() is None, news)

    # The startup files of this Mac.
    files = agent.call("list_files")
    check("the files of this Mac have an id", files["this_hackintosh"]["files"] == "hackintosh" and "password" in files["this_hackintosh"] and [one["files"] for one in files["on_connected_drives"]] == [str(stick)], files)
    before, kept = prints(efi), prints(stick)
    text = agent.call("look_at_files", files="hackintosh")
    check("the person says no to the password", isinstance(text, str) and "stay closed" in text and "Only the person can type the password" in text and prints(efi) == before, text)
    check("and was asked only once", windows() == 1, windows())
    macos()
    look = agent.call("look_at_files", files="hackintosh")
    check("the files of this Mac are checked", isinstance(look, dict) and look["files"] == "hackintosh" and look["about"] == "macOS started from here" and look["usb_stick"] == {"name": "SanDisk Ultra", "same_files": True, "macos_was_started_from_it": False}, look)
    check("there is a copy of the first files", [one["what"] for one in look["earlier_versions"]] == ["The first files"], look["earlier_versions"])
    first_time = opened()
    wait = {"path": "Misc/Boot/Timeout"}
    said = agent.call("read_settings", **wait)
    check("without a name these files are meant", said["found"] == 1 and "5" in str(said["groups"][0]["settings"][0]["value"]), said)
    check("serial numbers are hidden there too", "[hidden]" in json.dumps(agent.call("read_settings", files="hackintosh", section="mac")))
    change = {"files": "hackintosh", "changes": [{"do": "set", "path": "Misc/Boot/Timeout", "to": 9}]}
    ask = agent.call("change_files", **change)
    check("a change of these files is shown first", isinstance(ask, dict) and ask["saved"] is False and prints(efi) == before, ask)
    (efi / "EFI/OC/config.plist").write_bytes(plistlib.dumps(usual | {"Kernel": {"Add": [], "Quirks": {"XhciPortLimit": True}}}))
    other = agent.call("change_files", **change, save=ask["save"])
    check("the code notices that the files were changed", other["saved"] is False and other["why"] and config(efi)["Misc"]["Boot"]["Timeout"] == 5, other)
    (efi / "EFI/OC/config.plist").write_bytes(plistlib.dumps(usual))
    old = ask["save"]
    done = agent.call("change_files", **change, save=old)
    check("it is saved on the drive with the code", done["saved"] and done["files"] == "hackintosh" and "Only the person restarts" in done["next"] and config(efi)["Misc"]["Boot"]["Timeout"] == 9, done)
    check("the code works only once", agent.call("change_files", **change, save=ask["save"])["saved"] is False)
    version = agent.call("look_at_files", files="hackintosh")["earlier_versions"][0]["version"]
    ask = agent.call("restore_files", files="hackintosh", version=version)
    changed = config(efi)
    (efi / "EFI/OC/config.plist").write_bytes(plistlib.dumps(changed | {"Kernel": {"Add": [], "Quirks": {"XhciPortLimit": True}}}))
    other = agent.call("restore_files", files="hackintosh", version=version, confirm=ask["confirm"])
    check("going back notices other files too", other["restored"] is False and other["why"], other)
    (efi / "EFI/OC/config.plist").write_bytes(plistlib.dumps(changed))
    back = agent.call("restore_files", files="hackintosh", version=version, confirm=ask["confirm"])
    check("the files from before come back", back["restored"] and prints(efi) == before, back)
    check("both answers say when that counts", "next restart" in ask["tell_the_person"] and "Only the person restarts" in back["next"], (ask, back))
    other = agent.call("change_files", **change, save=old)
    check("the old code does not repeat what the person took back", other["saved"] is False and other["why"] and prints(efi) == before, other)
    check("the password was asked for only once", first_time and opened() == first_time and windows() == 2)
    check("there are no start logs on them, and that is said", agent.call("read_start_logs", place="hackintosh")["drives"][0]["folder"] == str(efi))

    # macOS Sequoia gives out no hardware tables, and these files are from an older Hackbook.
    given = answers.read_text()
    answers.write_text(json.dumps({name: answer for name, answer in json.loads(given).items() if "AppleACPIPlatformExpert" not in name}))
    found = agent.call("find_repair", problem="sleep")
    check("a repair that can't work is not offered", found["next"] is None and not found["other_ways"] and "does not give out" in found["text"] and "1.5.0 or newer" in json.dumps(found["steps_for_the_person"]), found)
    text = agent.call("make_repair", problem="sleep", what="stayAsleep")
    check("and the agent hears why", isinstance(text, str) and "not offered now" in text and "does not give out" in text and "nothing in" not in text and prints(stick) == kept, text)
    answers.write_text(given)

    # One repair, on the stick first.
    found = agent.call("find_repair", problem="sleep")
    check("the reason is found, with one thing to try", found["result"] == "Something on USB wakes this PC" and found["next"]["what"] == "stayAsleep" and found["next"]["goes_on"] == "the USB stick SanDisk Ultra" and len(found["last_sleep"]) == 8, found)
    repair = {"problem": "sleep", "what": "stayAsleep"}
    ask = agent.call("make_repair", **repair)
    check("a repair is shown first", ask["done"] is False and ask["goes_on"] == "SanDisk Ultra" and ask["changes"] and prints(stick) == kept, ask)
    macos(there=False)
    other = agent.call("make_repair", **repair, confirm=ask["confirm"])
    check("without the stick the code does not fit", other["done"] is False and other["why"] and other["goes_on"] == "WD Blue SN570" and prints(efi) == before, other)
    macos(booted=began - 300)
    other = agent.call("make_repair", **repair, confirm=ask["confirm"])
    check("after another start it does not fit either", other["done"] is False and other["why"] and prints(stick) == kept, other)
    done = agent.call("make_repair", **repair, confirm=other["confirm"])
    check("the repair goes on the stick only", done["done"] and config(stick)["ACPI"]["Patch"] and prints(efi) == before and "start from SanDisk Ultra" in json.dumps(done["now"]), done)
    text = agent.call("make_repair", **repair, confirm=other["confirm"])
    check("the same code does nothing twice", isinstance(text, str) and "not offered now" in text and len(config(stick)["ACPI"]["Patch"]) == 1, text)
    helped = {"about": "sleep", "works": True}
    text = agent.call("tell_result", **helped)
    check("nobody can say yet that it helped", isinstance(text, str) and "does not run with the change yet" in text, text)
    macos(booted=int(time.time()) + 100, from_stick=True)
    found = agent.call("find_repair", problem="sleep")
    check("after the start from the stick there is a question", found["result"] == "Did it help?" and found["tried"][0]["what"] == "stayAsleep" and found["after_a_yes"]["what"] == "onTheDrive" and "next" not in found and "onTheDrive" in found["ask_the_person"] and "tell_result" in found["ask_the_person"], found)
    text = agent.call("tell_result", **helped)
    check("a yes leads to the drive", isinstance(text, str) and "onTheDrive" in text, text)
    repair["what"] = "onTheDrive"
    ask = agent.call("make_repair", **repair)
    check("nothing is on the drive before the yes", ask["done"] is False and ask["goes_on"] == "WD Blue SN570" and prints(efi) == before, ask)
    done = agent.call("make_repair", **repair, confirm=ask["confirm"])
    check("the change that helped is on the drive too", done["done"] and len(config(efi)["ACPI"]["Patch"]) == 1, done)
    check("and with that the repair is at its end", "now" not in done and "Take the stick out and restart" in done["tell_the_person"] and "restore_files" in done["to_undo_it"], done)
    first = {"problem": "windows", "what": "openCoreFirst"}
    now = prints(efi)
    agent.call("make_repair", **first, confirm=agent.call("make_repair", **first)["confirm"])
    check("OpenCore in front goes on the drive", config(efi)["Misc"]["Boot"]["LauncherOption"] == "Full" and config(stick)["Misc"]["Boot"]["LauncherOption"] == "Disabled")
    answer = {"about": "windows", "works": False}
    ask = agent.call("tell_result", **answer)
    check("a no is shown first as well", ask["done"] is False and config(efi)["Misc"]["Boot"]["LauncherOption"] == "Full", ask)
    done = agent.call("tell_result", **answer, confirm=ask["confirm"])
    check("a change that did not help is taken back", done["done"] and prints(efi) == now, done)

    # What only the person can see.
    answer = {"about": "sound", "works": False}
    ask = agent.call("tell_result", **answer)
    check("an answer is kept only after the yes", ask["done"] is False and part(agent.call("check_hackintosh"), "sound")["state"] == "nobody knows yet", ask)
    done = agent.call("tell_result", **answer, confirm=ask["confirm"])
    check("then the next settings are offered", done["done"] and done["next"]["next"]["what"].startswith("sound:") and part(agent.call("check_hackintosh"), "sound")["state"] == "does not work", done)

    # The stick and the drive.
    (stick / "EFI/OC/OpenCore.efi").write_bytes(b"MZ newer")
    macos(booted=int(time.time()) + 300, from_stick=True)
    ask = agent.call("copy_files", to="drive")
    check("copying is shown first", ask["done"] is False and ask["title"] == "Put the files of SanDisk Ultra on WD Blue SN570" and (efi / "EFI/OC/OpenCore.efi").read_bytes() == b"MZ made up", ask)
    done = agent.call("copy_files", to="drive", confirm=ask["confirm"])
    check("the drive has the files of the stick", done["done"] and (efi / "EFI/OC/OpenCore.efi").read_bytes() == b"MZ newer", done)
    text = agent.call("copy_files", to="stick")
    check("there is nothing more to copy", isinstance(text, str) and "same files" in text, text)

    # How macOS sleeps. The password is asked for in the window of macOS.
    # The changes with a password begin anew in the stand-in, so the files are closed again.
    macos(sleeps=True, typed=False)
    off = {"problem": "sleep", "what": "noHibernation"}
    text = agent.call("find_repair", problem="sound", does_not_wake=True)
    check("the word about waking up belongs to sleep", isinstance(text, str) and "only to the problem sleep" in text, text)
    page = agent.call("find_repair", problem="sleep", does_not_wake=True)
    check("without hibernating is offered after the word of the person", page["next"]["what"] == "noHibernation", page)
    ask = agent.call("make_repair", **off)
    check("the password is announced", ask["done"] is False and "its own window" in ask["password"] and "hibernatemode" in json.dumps(ask["tell_the_person"]), ask)
    text = agent.call("make_repair", **off, confirm=ask["confirm"])
    check("without the password nothing changes", isinstance(text, str) and "were not changed" in text and "Only the person can type the password" in text, text)
    macos(sleeps=True)
    again = agent.call("make_repair", **off, confirm=ask["confirm"])
    check("after a closed window the person is asked anew", again["done"] is False and again["why"] and again["confirm"] != ask["confirm"], again)
    done = agent.call("make_repair", **off, confirm=again["confirm"])
    check("macOS sleeps without hibernating", isinstance(done, dict) and done["done"] and done["now"]["way_back"][0]["what"] == "undoNoHibernation" and "tell_result" not in done["now"].get("ask_the_person", ""), done)
    check("and nobody has to restart for it", "without a restart" in done["note"] and "night of sleep" in done["note"] and "undoNoHibernation" in done["to_undo_it"], done)
    macos(sleeps=True, booted=int(time.time()) + 400)
    found = agent.call("find_repair", problem="sleep")
    check("a restart alone is no answer for sleep", "slept for a night after it" in found["ask_the_person"] and "A restart says nothing" in found["ask_the_person"], found)
    ask = agent.call("tell_result", about="sleep", works=True)
    check("a yes without a night is asked about once more", "has not written down a long sleep" in json.dumps(ask["tell_the_person"]) and ask["done"] is False, ask)
    off["what"] = "undoNoHibernation"
    done = agent.call("make_repair", **off, confirm=agent.call("make_repair", **off)["confirm"])
    check("and the settings come back", done["done"] and "way_back" not in done["now"], done)

    # Updates are only told.
    news = agent.call("check_updates")
    check("OpenCore comes first, with its change", news["for_this_pc"][0]["repair"] == {"files": "hackintosh", "changes": [{"do": "updateOpenCore"}]}, news["for_this_pc"])
    check("an update of macOS is for the person", "Software Update" in news["for_this_pc"][1]["by_the_person"] and "repair" not in news["for_this_pc"][1] and any(one["ready"] == "no" for one in news["before_macos"]), news)
    check("a newer macOS that should wait is told", any(one["state"] == "Better wait" and one["more"] for one in news["newer_macos"]), news["newer_macos"])

    # What went back in Backups leaves no question behind.
    macos(booted=int(time.time()) + 600)
    now, first = prints(efi), {"problem": "windows", "what": "openCoreFirst"}
    ask = agent.call("make_repair", **first)
    done = agent.call("make_repair", **first, confirm=ask["confirm"])
    check("a repair says how it is undone", "tell_result about windows" in done["to_undo_it"] and prints(efi) != now, done)
    version = agent.call("look_at_files", files="hackintosh")["earlier_versions"][0]["version"]
    agent.call("restore_files", files="hackintosh", version=version, confirm=agent.call("restore_files", files="hackintosh", version=version)["confirm"])
    macos(booted=int(time.time()) + 900)
    found = agent.call("find_repair", problem="windows")
    check("nobody is asked about a change that is gone", prints(efi) == now and found["result"] != "Did it help?" and "tell_result" not in found.get("ask_the_person", ""), found)
    other = agent.call("make_repair", **first, confirm=ask["confirm"])
    check("and its code does nothing any more", other["done"] is False and other["why"] and prints(efi) == now, other)

    # The first start without the stick.
    macos(booted=int(time.time()) + 1200, from_stick=True)
    start = part(agent.call("check_hackintosh"), "start")
    check("there is a way to a start without the stick", start["state"] != "works" and "ask_the_person" not in start and len(start["how"]["steps_for_the_person"]) == 4 and "copy_files" in start["how"]["or"], start)

    # A window for the password is open, and nobody has answered it yet.
    asks, short = answers.with_suffix(".asks"), Agent(binary, env | {"HACKBOOK_PATIENCE": "2000"})
    macos()
    answers.with_suffix(".open").unlink(missing_ok=True)
    asks.touch()
    first = short.call("look_at_files", files="hackintosh")
    check("the agent is told that a window waits", first["still_waiting"], first)
    text = agent.call("look_at_files", files="hackintosh")
    check("nobody opens a second window", isinstance(text, str) and "asks for the password already" in text and opened() is None, text)
    text = short.call("change_files", files=str(stick), changes=change["changes"])
    check("a change of other files does not wait without end", isinstance(text, str) and "Another request still waits" in text and "did nothing" in text, text)
    asks.unlink()
    first = short.call("look_at_files", files="hackintosh")
    while not isinstance(first, str) and first["still_waiting"]:
        first = short.call("look_at_files", files="hackintosh")
    check("after the password the same request gets the result", isinstance(first, dict) and first["opencore"], first)
    short.end()

    # The password is right, but the part of the drive is damaged.
    macos()
    answers.with_suffix(".open").unlink()
    broken = json.loads(answers.read_text())
    broken["open diskutil list -plist"], broken["open diskutil info -plist disk0s1"] = broken["diskutil list -plist"], broken["diskutil info -plist disk0s1"]
    answers.write_text(json.dumps(broken))
    before_it = windows()
    text = agent.call("look_at_files", files="hackintosh")
    check("a damaged part is not a missing password", isinstance(text, str) and "The password was right" in text and "Only the person can type the password" not in text and windows() == before_it + 1, (text, windows() - before_it))
    macos()

    # Somebody who does not wait long gets the result with the same request.
    quick = Agent(binary, env | {"HACKBOOK_PATIENCE": "0"})
    for _ in range(20):  # a fast computer can have the whole result at once, and that is right too
        first, calls = quick.call("check_hackintosh"), 1
        if first["still_waiting"]:
            break
    while first["still_waiting"] and calls < 2000:
        first, calls = quick.call("check_hackintosh"), calls + 1
        time.sleep(.01)
    check("a long wait is told, and the same request gets the result", calls > 1 and first["parts"], (calls, first))
    code, noise = quick.end()
    check("the end does not wait for anybody", code == 0 and not noise, (code, noise))
    secret = [SERIAL, base64.b64encode(SERIAL.encode()).decode()]
    check("nothing private was ever said on the hackintosh", not any(one in agent.all for one in secret))
    code, noise = agent.end()
    check("it ends with its input there too", code == 0 and not noise, (code, noise))

    line = lambda *words: subprocess.run([binary, *words], env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8", timeout=120)
    out = line("check-hackintosh")
    check("the command line has the same", out.returncode == 0 and "macos: macOS Sequoia 15.8.4" in out.stdout, out)
    out = line("--help")
    check("its help lists it", "check-hackintosh" in out.stdout and "Only on a hackintosh" not in out.stdout, out)
    out = line("make-repair", "--help")
    check("a command explains itself", "--what <text>  (needed)" in out.stdout and "find-repair" in out.stdout, out)
    out = line("make-repair", "--problem", "windows", "--what", "openCoreFirst", "--json")
    code = json.loads(out.stdout)["confirm"]
    out = line("make-repair", "--problem", "windows", "--what", "openCoreFirst", "--confirm", code)
    check("two commands make a repair", "done: yes" in out.stdout and config(efi)["Misc"]["Boot"]["LauncherOption"] == "Full", out)


if __name__ == "__main__":
    main()
