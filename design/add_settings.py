"""Adds the Settings sheet and the external drive on the USB page to design/hackbook.figcraft and leaves everything else as it is.

Uses the functions of build_mac.py, but not its build, which would start the file again.
Run:  python3 design/add_settings.py input.figcraft output.figcraft [folder for pictures]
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
assert not any("Settings sheet" in name for name in screens), "the pages are already there"
ROW = 5
run("page.select", id=1)



def switch(parent, x, y, on):
    frame(parent, "Switch", x, y, 38, 22, "accent" if on else "fill", 11)
    oval(parent, "Knob", x + (18 if on else 2), y + 2, 18, 18, "content")


def sheet(name, column, external, dark=False):
    b = window(name, column, ROW, 1, "Welcome", "", "", done=0, dark=dark)
    s = S[name]
    frame(s, "Dimmed window", WX, WY, WW, WH, "#00000047", R)
    w, h = 520, 506
    a = frame(s, "Settings sheet", WX + (WW - w) / 2, WY + (WH - h) / 2, w, h, "raised", 16, effects=[{"type": "dropShadow", "offset": [0, 20], "radius": 56, "color": "#00000080"}])
    text(a, "Settings", 24, 22, 16, 700, width=w - 48)
    text(a, "Appearance", 24, 56, 13, 600)
    seg = frame(a, "Segments", 24, 78, 372, 30, "fill", 15)
    frame(seg, "Chosen", 2, 2, 122, 26, "raised", 13)
    for i, label in enumerate(("System", "Light", "Dark")):
        text(seg, label, 2 + 122 * i, 7, 12, 600 if i == 0 else 500, "text" if i == 0 else "soft", width=122, align="center")
    text(a, "Installer drive", 24, 124, 13, 600)
    r = group(a, 24, 146, w - 48, 1, 62, "Installer")[0]
    text(r, "Show external hard drives and SSDs", 14, 12, 13, 600)
    text(r, "They often hold backups. Making the installer erases the whole drive.", 14, 32, 12, 400, "soft")
    switch(r, w - 48 - 52, 20, external)
    text(a, "On this PC", 24, 224, 13, 600)
    rows = (("Downloads, 859 MB", "Hackbook gets them again when it needs them.", "Delete..."),
            ("Startup files", "They hold serial numbers, so don't share them.", "Open Folder"),
            ("Serial number", "Only if Apple's page already knows the one you have.", "Make New..."))
    for r, (title, detail, act) in zip(group(a, 24, 246, w - 48, 3, 58, "Kept"), rows):
        text(r, title, 14, 10, 13, 600)
        text(r, detail, 14, 30, 12, 400, "soft")
        buttons(r, w - 48 - 14, 15, ((act, "Secondary"),))
    text(a, "Hackbook 0.1.0, an early version", 24, h - 45, 12, 400, "soft")
    B[name] = buttons(a, w - 24, h - 52, (("Done", "Primary"),))


sheet("1b Settings sheet", 0, False)
sheet("1c Settings sheet, external drives on", 1, True)
sheet("1d Settings sheet, dark", 2, True, dark=True)
run("select.none")
f.tool("save_file", path=str(OUT))
if len(sys.argv) > 3:
    for i, name in enumerate(S):
        if "Settings sheet" in name:
            f.tool("export", ids=[S[name]], path=str(OUT.parent / f"{pathlib.Path(sys.argv[3]).name}-{i}.png"), format="png", scale=1)
print("added", list(S))
f.close()
