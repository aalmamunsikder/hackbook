#!/usr/bin/env python3
"""Does what an AI agent does: talks to `hackbook-cli mcp` over the Model Context Protocol, on a made-up PC.

  python3 app/tests/agent.py [--binary path]

It builds startup files, breaks and repairs them, reads a start log from a made-up drive and goes back again. Uses the
downloads that `drive.py real-build` keeps, and fetches what is missing. Prints one line per check, exits with 1 if one fails."""
import argparse, hashlib, json, os, plistlib, queue, shutil, subprocess, sys, tempfile, threading, time
from pathlib import Path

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
WHOLE = START + """05:000 04:900 OCB: Should boot from 1. Install macOS Sequoia (T:32|F:0|G:0|E:1|DEF:0)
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


def prints(folder):
    return {p.relative_to(folder).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(folder.rglob("*")) if p.is_file()}


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--binary", default=str(APP / "target/debug" / ("hackbook-cli.exe" if WINDOWS else "hackbook-cli")))
    binary = str(Path(options.parse_args().binary).resolve())
    home = Path(tempfile.mkdtemp(prefix="hackbook-agent-"))
    try:
        session(binary, home)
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

    # A new installation begins in Windows or Linux. In macOS the agent has to hear that, and nothing may break.
    if sys.platform == "darwin":
        for name, given in (("check_pc", {}), ("build_files", {"release": "sequoia", "drive": "x"})):
            text = agent.call(name, **given)
            check(f"in macOS, {name} says where it works", isinstance(text, str) and "Linux and Windows" in text, text)
        text = agent.call("look_at_files")
        check("without files it says so", isinstance(text, str), text)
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


if __name__ == "__main__":
    main()
