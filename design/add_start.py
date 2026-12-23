"""Adds the pages after a start to design/hackbook.figcraft: "Did macOS start?" and "Why it stopped". Everything else stays as it is.

The pages show only what the log reader (app/engine/startlog) knows: how far a start came, a reason, and how sure it is.
Run:  python3 design/add_start.py input.figcraft output.figcraft [name for pictures]
"""
import ast
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE))
from figcraft import FigCraft
from mac_art import tower  # noqa: F401, used by the functions below
from mac_glyphs import G, box, scale  # noqa: F401

SOURCE, OUT = (pathlib.Path(p).resolve() for p in sys.argv[1:3])
f = FigCraft([HERE, SOURCE.parent], OUT.parent)
f.tool("open_file", path=str(SOURCE))

tree = ast.parse((HERE / "build_mac.py").read_text())
plain = {"FONT", "DW", "WX", "SIDE", "PAD", "CW", "COLOURS", "GLASS", "PALETTES", "STEPS", "SX", "SH", "LX", "IY", "NAV", "S", "B"}


def first_name(node):
    first = node.targets[0].elts[0] if isinstance(node.targets[0], ast.Tuple) else node.targets[0]
    return getattr(first, "id", "")


keep = [n for n in tree.body if isinstance(n, ast.FunctionDef) or (isinstance(n, ast.Assign) and first_name(n) in plain)]
exec(compile(ast.Module(keep, []), "build_mac.py", "exec"))

kit = next(p for p in run("page.list") if p["name"] == "Components")["id"]


def find(node, want):
    for child in f.tool("get_node", id=node, depth=6).get("children", []):
        stack = [child]
        while stack:
            n = stack.pop()
            if n["name"] == want:
                return n["id"]
            stack += n.get("children", [])


button_id = {kind: find(kit, f"Kind={kind}") for kind in ("Primary", "Secondary", "Destructive", "Unavailable")}
assert all(button_id.values()), button_id
assert not any("Did macOS start" in c["name"] for c in f.tool("get_node", id=1, depth=1)["children"]), "the pages are already there"
THEME = "VariableCollectionId:1"
ROW = 8
run("page.select", id=1)
FOR = "macOS Sequoia for Home PC"


def lit(b, h=None):
    """The softly lit panel on the left."""
    st = frame(b, "Stage", SX, SY, SW, h or SH, None, 14, clip=True, fills=grad(("#f3f4f6", "#dcdfe4")))
    studio(st)
    return st


def under(st, title, sentence):
    text(st, title, 0, SH - 58, 13, 600, width=SW, align="center")
    text(st, sentence, 16, SH - 38, 12, 400, "soft", width=SW - 32, align="center")


def question(name, column):
    """The first page when somebody comes back after making an installer drive."""
    b = window(name, column, ROW, 4, "Install", FOR, "You made the installer drive yesterday.", done=4)
    st = lit(b)
    badge(st, "sequoia", "Sequoia", (SW - 168) / 2, (SH - 168) / 2 - 16, 168)
    under(st, "macOS Sequoia", "Installer on SanDisk Ultra, 32 GB")
    heading(b, LX, SY + 4, LW, "Did macOS start?", "Welcome back. Tell Hackbook how it went.")
    rows = group(b, LX, SY + 82, LW, 3, 84, "Answers")
    answers = (("check", "Yes, macOS is running", "See what to do next, such as Wi-Fi and updates."),
               ("bang", "No, it stopped", "Hackbook reads the installer drive to find out why."),
               ("clock", "I haven't tried yet", "Go on with the guide where you left it."))
    for r, (icon, t, d) in zip(rows, answers):
        tile(r, icon, 16, 24, 36)
        text(r, t, 68, 16, 14, 600)
        text(r, d, 68, 37, 13, 400, "soft", lh=18)
        glyph(r, "next", LW - 30, 35, 14, "faint", 2.2)
    B[name] = foot(b, ("Start Over...", "Secondary"))


def waiting(name, column):
    b = window(name, column, ROW, 4, "Install", FOR, "Hackbook only reads the drive now.", done=4)
    st = lit(b)
    stick_render(st, (SW - 266) / 2, SH / 2 - 62, 1.4, True)
    busy(st, (SW - 20) / 2, SH - 96, 20)
    under(st, "Waiting for the drive", "It appears here by itself.")
    heading(b, LX, SY + 4, LW, "Plug in the installer drive", "OpenCore wrote on it what happened at the start.")
    rows = group(b, LX, SY + 82, LW, 2, 66, "How")
    for i, (r, (t, d)) in enumerate(zip(rows, (("Take the drive that you started from", "Only that one has the log."), ("Plug it into this PC", "Any USB socket will do.")))):
        n = add(r, {"type": "frame", "name": "Number", "x": 16, "y": 21, "width": 24, "height": 24, "props": {"fill": col("tile"), "cornerRadius": 12, "layout": "horizontal", "mainAlign": "center", "crossAlign": "center"}})
        text(n, str(i + 1), 0, 0, 12, 600)
        text(r, t, 54, 14, 13, 600)
        text(r, d, 54, 34, 13, 400, "soft")
    note(b, LX, SY + 228, LW, 72, "shield", "Nothing leaves this PC", "The file stays on the drive, and serial numbers are not shown.")
    B[name] = foot(b, ("Back", "Secondary"))


WAY = ("OpenCore", "Its settings", "Start menu", "Choosing macOS", "Loading macOS", "macOS itself")


def way(b, reached, foot_text, here="It stopped here"):
    """How far the start came. The words belong to the stages of the log reader."""
    st = lit(b)
    text(st, "How far it came", 24, 22, 13, 600)
    top, gap = 66, 56
    for i, label in enumerate(WAY):
        y = top + i * gap
        if i + 1 < len(WAY):
            line(st, 24 + 10.5, y + 24, 2, gap - 26, "good" if i + 1 < reached else "edge")
        if i < reached:
            oval(st, "Reached", 24, y, 22, 22, "good")
            glyph(st, "check", 28, y + 4, 14, "content", 3)
        elif i == reached:
            caution(st, 23, y - 1, 24)
        else:
            oval(st, "Not reached", 24, y, 22, 22, None, stroke=col("edge"), strokeWeight=1.5, strokeAlign="inside")
        text(st, label, 60, y + 3, 13, 600 if i == reached else 400, "text" if i <= reached else "faint")
        if i == reached:
            text(st, here, 60, y + 21, 12, 500, "care")
    line(st, 24, SH - 62, SW - 48, 1, "hair")
    text(st, foot_text, 24, SH - 44, 12, 400, "soft", width=SW - 48)


def sureness(b, y, words, kind):
    """In words and with a symbol, so colour is never the only sign."""
    pill = frame(b, "How sure", LX, y, 0, 26, "group", 13)
    glyph(pill, "check" if kind == "good" else "help", 10, 6, 14, kind, 2.4)
    label = text(pill, words, 30, 6, 12, 600, kind)
    run("node.set", ids=[pill], width=30 + f.tool("get_node", id=label if isinstance(label, (int, str)) else label["id"], depth=0)["width"] + 12)


def reason(name, column, dark=False):
    b = window(name, column, ROW, 4, "Install", FOR, "Nothing is changed until you say so.", done=4, dark=dark)
    way(b, 3, "Start of today, 14:32, from SanDisk Ultra")
    sureness(b, SY + 4, "Found in the log", "good")
    heading(b, LX, SY + 42, LW, "A file is missing on the drive", "OpenCore needs HfsPlus.efi to see the macOS installer. Without it, the installer is not in the start menu.")
    fix = frame(b, "Repair", LX, SY + 138, LW, 132, "group", 12)
    tile(fix, "download", 16, 16, 36)
    text(fix, "Add the missing file", 68, 16, 14, 600)
    text(fix, "Hackbook downloads it from its maker and puts it on the installer drive. Nothing else on the drive changes.", 68, 37, 13, 400, "soft", width=LW - 84, lh=18)
    buttons(fix, LW - 16, 86, (("Repair...", "Primary"),))
    row = group(b, LX, SY + 284, LW, 2, 52, "More")
    for r, (t, label) in zip(row, (("Read the log yourself", "Show Log"), ("Ask Claude, ChatGPT or another agent", "Connect..."))):
        text(r, t, 16, 18, 13, 500)
        buttons(r, LW - 12, 10, ((label, "Secondary"),))
    B[name] = foot(b, ("Back", "Secondary"))


def confirm(name, column):
    reason(name, column)
    s, w, h = S[name], 440, 284
    frame(s, "Dimmed window", WX, WY, WW, WH, "#00000047", R)
    a = frame(s, "Repair", WX + (WW - w) / 2, WY + (WH - h) / 2 - 20, w, h, "raised", 16, effects=[{"type": "dropShadow", "offset": [0, 20], "radius": 56, "color": "#00000080"}])
    text(a, "Repair the installer drive?", 24, 24, 16, 700, width=w - 48)
    text(a, "This changes the startup files on SanDisk Ultra. The installer on it stays, and the drives inside this PC are not touched.", 24, 50, 13, 400, "soft", width=w - 48, lh=19)
    rows = group(a, 24, 108, w - 48, 2, 44, "Changes")
    for r, (icon, t) in zip(rows, (("add", "HfsPlus.efi is added"), ("undo", "The version from before is kept"))):
        glyph(r, icon, 14, 13, 18, "accent text", 1.8)
        text(r, t, 44, 14, 13, 500)
    B[name] = buttons(a, w - 24, h - 56, (("Cancel", "Secondary"), ("Repair", "Primary")))


def repaired(name, column):
    b = window(name, column, ROW, 4, "Install", FOR, "Hackbook remembers this try.", done=4)
    st = lit(b)
    stick_render(st, (SW - 266) / 2, SH / 2 - 62, 1.4, True)
    oval(st, "Done", SW / 2 - 18, SH - 116, 36, 36, "good")
    glyph(st, "check", SW / 2 - 10, SH - 108, 20, "content", 3)
    under(st, "SanDisk Ultra", "Checked after writing")
    heading(b, LX, SY + 4, LW, "Repaired. Try again", "HfsPlus.efi is on the drive now.")
    rows = group(b, LX, SY + 82, LW, 3, 66, "Next")
    for i, (r, (t, d)) in enumerate(zip(rows, (("Leave the drive plugged in", "Save your work and restart the PC."), ("Tap F8 when the screen goes dark", "Choose SanDisk Ultra in the list."), ("Choose Install macOS Sequoia", "This time it should be in the start menu.")))):
        n = add(r, {"type": "frame", "name": "Number", "x": 16, "y": 21, "width": 24, "height": 24, "props": {"fill": col("tile"), "cornerRadius": 12, "layout": "horizontal", "mainAlign": "center", "crossAlign": "center"}})
        text(n, str(i + 1), 0, 0, 12, 600)
        text(r, t, 54, 14, 13, 600)
        text(r, d, 54, 34, 13, 400, "soft")
    note(b, LX, SY + 294, LW, 88, "again", "If it stops again", "Come back and plug the drive in. Hackbook compares the new log with this one and suggests the next step.")
    B[name] = foot(b, ("Undo Repair", "Secondary"), ("How to Restart...", "Primary"))


def several(name, column, dark=False):
    """No certain reason: one change at a time, the most likely first."""
    b = window(name, column, ROW, 4, "Install", FOR, "Try one change at a time.", done=4, dark=dark)
    way(b, 5, "Start of today, 15:10, from SanDisk Ultra")
    sureness(b, SY + 4, "Not certain", "care")
    heading(b, LX, SY + 42, LW, "macOS stopped at the beginning", "The log ends there. Most often the memory settings don't fit this PC's BIOS. These changes help then.")
    rows = group(b, LX, SY + 138, LW, 3, 58, "Changes to try")
    for i, (r, (t, d)) in enumerate(zip(rows, (("Other settings for the memory", "Try this first. Some PCs start only with it."), ("One more setting for the memory", "Try it if the first change did not help."), ("Another place for the parts in memory", "Only if the BIOS has no Above 4G Decoding.")))):
        text(r, t, 16, 11, 13, 600)
        text(r, d, 16, 31, 13, 400, "soft")
        buttons(r, LW - 14, 13, (("Try This...", "Primary" if i == 0 else "Secondary"),))
    note(b, LX, SY + 326, LW, 88, "eye", "A photo helps", "Take a picture of the last lines on the screen. They say more than the log, and you can show them to an AI agent.")
    B[name] = foot(b, ("Back", "Secondary"), ("Show Log", "Secondary"), ("Connect an AI Agent...", "Secondary"))


def nothing(name, column):
    """No log although the logs are on: OpenCore never ran."""
    b = window(name, column, ROW, 4, "Install", FOR, "The files on the drive are in order.", done=4)
    way(b, 0, "SanDisk Ultra has no log of a start", "It never started")
    heading(b, LX, SY + 4, LW, "The PC did not start from the drive", "OpenCore writes a log at every start, and there is none. So the PC probably went past the drive.")
    rows = group(b, LX, SY + 100, LW, 3, 72, "Check")
    for i, (r, (t, d)) in enumerate(zip(rows, (("Choose the drive yourself", "Tap F8 when the screen goes dark. Choose SanDisk Ultra with UEFI in front of it."), ("Turn Secure Boot off", "It is in the BIOS, often under Boot or Security."), ("Turn CSM off", "It is also called Legacy mode. Many newer PCs don't have it.")))):
        n = add(r, {"type": "frame", "name": "Number", "x": 16, "y": 24, "width": 24, "height": 24, "props": {"fill": col("tile"), "cornerRadius": 12, "layout": "horizontal", "mainAlign": "center", "crossAlign": "center"}})
        text(n, str(i + 1), 0, 0, 12, 600)
        text(r, t, 54, 10, 13, 600)
        text(r, d, 54, 29, 13, 400, "soft", width=LW - 70, lh=17)
    note(b, LX, SY + 330, LW, 72, "usb", "Try another USB socket", "Best one directly on the PC, at the back. Not a hub.")
    B[name] = foot(b, ("Back", "Secondary"), ("How to Restart...", "Primary"))


question("14 Did macOS start?", 0)
waiting("14b Plug in the installer drive", 1)
reason("15 Why it stopped", 2)
confirm("15b Repair the drive?", 3)
repaired("15c Repaired", 4)
several("16 Not certain, tries", 5)
nothing("17 No log", 6)
reason("15d Why it stopped, dark", 7, dark=True)
run("select.none")
f.tool("save_file", path=str(OUT))
if len(sys.argv) > 3:
    for i, name in enumerate(S):
        f.tool("export", ids=[S[name]], path=str(OUT.parent / f"{pathlib.Path(sys.argv[3]).name}-{i}.png"), format="png", scale=1)
print("added", list(S))
f.close()
