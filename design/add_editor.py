"""Adds the editor for startup files to design/hackbook.figcraft and leaves everything else as it is.

Uses the functions of build_mac.py, but not its build, which would start the file again.
Run:  python3 design/add_editor.py input.figcraft output.figcraft [folder for pictures]
"""
import ast
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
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
THEME = "VariableCollectionId:1"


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
screens = [c["name"] for c in f.tool("get_node", id=1, depth=1)["children"]]
assert not any(name.startswith("E1") for name in screens), "the pages are already there"
ROW = 6
run("page.select", id=1)
G["add"] = [("s", "M12 5V19M5 12H19")]
G["undo"] = [("s", "M8 5L4 9L8 13M4.500 9H14C17.500 9 20 11.300 20 14.500C20 17.700 17.500 20 14 20H9")]
G["redo"] = [("s", "M16 5L20 9L16 13M19.500 9H10C6.500 9 4 11.300 4 14.500C4 17.700 6.500 20 10 20H15")]
G["sliders"] = G["chip4"]




PARTS_OF_EDITOR = [("Overview", "shield"), ("Start Options", "sliders"), ("Drivers", "cpu"), ("Hardware Tables", "layers"), ("Devices", "gpu"), ("Mac Model", "about"), ("Start Menu", "phone"), ("All Settings", "gear")]


def switch(parent, x, y, on):
    frame(parent, "Switch", x, y, 38, 22, "accent" if on else "fill", 11)
    oval(parent, "Knob", x + (18 if on else 2), y + 2, 18, 18, "content")


def editor(name, column, chosen, title, subtitle, status, items, dark=False, add=False, query=""):
    s = desktop(name, column, ROW, dark)
    w = shell(s, WX, WY, WW, WH, dark=dark)
    side = frame(w, "Sidebar", 0, 0, SIDE, WH, "sidebar", effects=[{"type": "backgroundBlur", "radius": 60}])
    b = frame(w, "Content", SIDE, 0, CW, WH, "content")
    line(side, SIDE - 1, 0, 1, WH, "line")
    lights(side)
    tile(side, "doc", 20, 62, 36)
    text(side, "macOS Sonoma", 66, 64, 13, 600)
    text(side, "Startup files for Home PC", 66, 82, 11, 400, "soft")
    q = frame(side, "Search", 10, 114, SIDE - 20, 30, "fill", 8)
    glyph(q, "search", 9, 7, 16, "soft", 1.8)
    text(q, query or "Search all settings", 32, 7, 13, 400, "text" if query else "faint")
    for i, (label, icon) in enumerate(PARTS_OF_EDITOR):
        on = i == chosen
        item = frame(side, f"Part: {label}", 10, 158 + i * 34, SIDE - 20, 32, "pick" if on else None, 8)
        glyph(item, icon, 10, 7, 18, "accent text", 1.8)
        text(item, label, 38, 8, 13, 600 if on else 400)
    glyph(side, "back", 20, WH - 38, 17, "soft", 1.9)
    text(side, "Close the Editor", 46, WH - 37, 13, 400, "soft")
    capsule(b, 8, 8, ["undo", "redo"], off=("redo",))
    text(b, title, 98, 9, 15, 600)
    text(b, subtitle, 98, 28, 11, 400, "soft")
    if add:
        capsule(b, CW - 44, 8, ["add"])
    line(b, 0, WH - FOOT, CW, 1, "hair")
    text(b, status, PAD, WH - FOOT + 24, 12, 400, "soft")
    S[name] = s
    B[name] = foot(b, *items)
    return b


def setting(row, w, title, detail, right=80):
    text(row, title, 14, 10, 13, 600, width=w - right - 28)
    text(row, detail, 14, 29, 12, 400, "soft", width=w - right - 28)


SAVE = (("Review and Save...", "Primary"),)
IN = CW - 2 * PAD
TOP = BAR + PAD

b = editor("E1 Editor, overview", 0, 0, "Overview", "OpenCore 1.0.8", "Nothing is changed until you save.", (("Review and Save...", "Unavailable"),))
heading(b, PAD, TOP, IN, "Two things need a look", "Hackbook has read these startup files. It says what is wrong with them, not if this PC will start.")
for r, (icon, t, d, act) in zip(group(b, PAD, TOP + 72, IN, 2, 60, "Findings"), (
        ("caution", "The driver WhateverGreen is listed, but its file is missing", "OpenCore stops at a missing driver. Add the file, or switch the entry off.", "Fix..."),
        ("caution", "Lilu has to come before WhateverGreen", "WhateverGreen needs Lilu, so the order matters.", "Sort"))):
    caution(r, 14, 20)
    text(r, t, 46, 12, 13, 600)
    text(r, d, 46, 32, 12, 400, "soft")
    buttons(r, IN - 14, 14, ((act, "Secondary"),))
for r, (t, v) in zip(group(b, PAD, TOP + 216, IN, 4, 38, "Facts", title="In these files"), (("OpenCore", "1.0.8"), ("Mac model", "iMac20,1"), ("Drivers", "9, all switched on"), ("OpenCore's own checker", "No mistakes found"))):
    text(r, t, 14, 11, 13, 500)
    text(r, v, IN - 314, 11, 13, 400, "soft", width=300, align="right")
for r in group(b, PAD, TOP + 412, IN, 1, 58, "Backups"):
    setting(r, IN, "Go back to an earlier version", "Every save keeps the files from before. The last one is from today, 14:15.")
    buttons(r, IN - 14, 13, (("Show Backups...", "Secondary"),))

DRIVERS = (("Lilu", "1.7.1", "Other drivers build on it. It has to come first.", True), ("VirtualSMC", "1.3.7", "Makes the PC answer like a Mac. macOS does not start without it.", True),
           ("WhateverGreen", "1.7.0", "Repairs the graphics.", True), ("AppleALC", "1.9.5", "Makes the sound work.", True), ("RealtekRTL8111", "2.4.2", "For the network cable.", True),
           ("NVMeFix", "1.1.3", "Saves power with NVMe drives.", False), ("USBMap", "1.0", "The USB ports of this PC.", True))
b = editor("E2 Editor, drivers", 1, 2, "Drivers", "7 in these files", "1 change is not saved yet.", SAVE, add=True)
heading(b, PAD, TOP, IN, "Drivers", "OpenCore loads them from top to bottom. A driver that is switched off stays in the folder.")
for i, (r, (t, v, d, on)) in enumerate(zip(group(b, PAD, TOP + 72, IN, 7, 58, "Drivers"), DRIVERS)):
    text(r, t, 14, 10, 13, 600)
    text(r, v, 14 + len(t) * 7.6 + 8, 11, 12, 400, "faint")
    text(r, d, 14, 30, 12, 400, "soft")
    switch(r, IN - 86, 18, on)
    glyph(r, "next", IN - 32, 21, 16, "faint", 2)

b = editor("E3 Editor, search", 2, 7, "Search", "3 settings", "1 change is not saved yet.", SAVE, query="boot")
heading(b, PAD, TOP, IN, "Results for “boot”", "The small line names the place in OpenCore's settings.")
FOUND = (("Start options", "NVRAM, Add, 7C436110-AB2A-4BBB-A880-FE41995C9F82, boot-args", "Words that macOS gets when it starts.", "alcid=1 -v"),
         ("Show the start menu", "Misc, Boot, ShowPicker", "Lets you choose what to start each time.", True),
         ("Wait in the start menu", "Misc, Boot, Timeout", "Seconds until the marked entry starts. 0 waits for you.", "5"))
for r, (t, path, d, v) in zip(group(b, PAD, TOP + 72, IN, 3, 76, "Results"), FOUND):
    text(r, t, 14, 10, 13, 600)
    text(r, d, 14, 29, 12, 400, "soft")
    text(r, path, 14, 49, 11, 400, "faint")
    if v is True:
        switch(r, IN - 52, 27, True)
    else:
        q = frame(r, "Field", IN - 194, 22, 180, 32, "raised", 7, "edge")
        text(q, v, 10, 8, 13)

b = editor("E4 Editor, review", 3, 2, "Drivers", "7 in these files", "2 changes are not saved yet.", SAVE, add=True)
s = S["E4 Editor, review"]
frame(s, "Dimmed window", WX, WY, WW, WH, "#00000047", R)
w, h = 520, 396
a = frame(s, "Review sheet", WX + (WW - w) / 2, WY + (WH - h) / 2, w, h, "raised", 16, effects=[{"type": "dropShadow", "offset": [0, 20], "radius": 56, "color": "#00000080"}])
text(a, "Save 2 changes?", 24, 22, 16, 700)
text(a, "Hackbook keeps the files from before, so you can go back.", 24, 48, 13, 400, "soft")
for r, (t, d) in zip(group(a, 24, 80, w - 48, 2, 58, "Changes"), (("NVMeFix", "Was on. Is off now."), ("Start options", "Was “alcid=1”. Is “alcid=1 -v” now."))):
    text(r, t, 14, 10, 13, 600)
    text(r, d, 14, 30, 12, 400, "soft")
n = frame(a, "Checker", 24, 212, w - 48, 58, "group", 12)
glyph(n, "shield", 14, 12, 20, "accent text", 1.8)
text(n, "OpenCore's own checker found no mistakes", 44, 11, 13, 600)
text(n, "It knows wrong settings, but not this PC.", 44, 31, 12, 400, "soft")
text(a, "If the PC does not start with these files, start it with the old ones from your backup.", 24, 286, 12, 400, "soft", width=w - 48, lh=17)
B["E4 Editor, review"] = buttons(a, w - 24, h - 52, (("Keep Editing", "Secondary"), ("Save", "Primary")))

run("select.none")
f.tool("save_file", path=str(OUT))
if len(sys.argv) > 3:
    for name in S:
        f.tool("export", ids=[S[name]], path=str(OUT.parent / f"{pathlib.Path(sys.argv[3]).name}-{name[:2]}.png"), format="png", scale=1)
print("added", list(S))
f.close()
