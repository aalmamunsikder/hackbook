"""Adds the pages of the USB port check to design/hackbook.figcraft and leaves everything else as it is.

Uses the functions of build_mac.py, but not its build, which would start the file again.
Run:  python3 design/add_ports.py input.figcraft output.figcraft [folder for pictures]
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
assert not any("USB ports" in name for name in screens), "the pages are already there"
ROW = 4
run("page.select", id=1)


def progress(st, found, of, y):
    """One pill for each socket. A filled one was found."""
    w, gap = 26, 8
    x = (SW - of * w - (of - 1) * gap) / 2
    for i in range(of):
        frame(st, f"Socket {i + 1}", x + i * (w + gap), y, w, 8, "accent" if i < found else "fill", 4)


def ports(name, column, found, of, live, rows, status, dark=False):
    b = window(name, column, ROW, 2, "USB Ports", "macOS Sequoia for Home PC", status, done=2, dark=dark)
    st = frame(b, "Stage", SX, SY, SW, SH, None, 14, clip=True, fills=grad(("#f3f4f6", "#dcdfe4")))
    studio(st)
    stick_render(st, (SW - 266) / 2, SH / 2 - 92, 1.400, True)
    progress(st, found, of, SH - 108)
    text(st, live[0], 0, SH - 82, 15, 700, width=SW, align="center")
    text(st, live[1], 24, SH - 58, 12, 400, "soft", width=SW - 48, align="center", lh=17)
    heading(b, LX, SY + 4, LW, "Try your USB sockets", "macOS can use 15 USB ports on this PC, and it has 18. Plug a USB stick into one socket after the other, so that Hackbook keeps the right ones.")
    y = SY + 92
    for r, (title, detail, state_) in zip(group(b, LX, y, LW, len(rows), 48, "Sockets"), rows):
        if state_ == "waiting":
            oval(r, "Waiting", 14, 15, 18, 18, None, stroke=col("edge"), strokeWeight=1.5, strokeAlign="inside")
        elif state_ == "inside":
            glyph(r, "cpu", 13, 14, 20, "accent text", 1.7)
        else:
            oval(r, "Found", 14, 15, 18, 18, "good")
            glyph(r, "check", 17, 18, 12, "content", 3)
        text(r, title, 44, 8, 13, 600 if state_ == "new" else 500, "soft" if state_ == "waiting" else "text")
        text(r, detail, 44, 26, 12, 400, "soft")
    y += 48 * len(rows) + 14
    note(b, LX, y, LW, 66, "eye", "Any stick, mouse or keyboard will do", "Hackbook only watches the ports. It doesn't open your files.")
    B[name] = foot(b, ("Back", "Secondary"), *(() if found == of else (("Skip", "Secondary"),)), ("Continue", "Primary" if found else "Unavailable"))
    return b


FOUND = [("Socket 1", "USB 3", "ok"), ("Socket 2", "USB 3, tried with a slow stick", "ok"), ("Socket 3", "USB-C, a stick is plugged in now", "new")]
REST = [("2 more sockets", "They can be on the other side or at the back.", "waiting"), ("3 built-in devices", "Such as the camera. They are always kept.", "inside")]
ports("6c USB ports", 0, 3, 5, ("Found socket 3", "Pull the stick out and plug it into the next socket."), FOUND + REST, "This takes about a minute.")
ALL = [("Socket 1", "USB 3", "ok"), ("Socket 2", "USB 3, tried with a slow stick", "ok"), ("Socket 3", "USB-C", "ok"), ("Socket 4", "USB 2", "ok"), ("Socket 5", "USB 2", "ok"), REST[1]]
ports("6d USB ports, all found", 1, 5, 5, ("All 5 sockets found", "Is there another one? Try it too before you go on."), ALL, "10 of 15 ports used. Everything fits.")
ports("6e USB ports, dark", 2, 3, 5, ("Found socket 3", "Pull the stick out and plug it into the next socket."), FOUND + REST, "This takes about a minute.", dark=True)
ports("6f USB ports, some not tried", 3, 3, 5, ("Found socket 3", "Pull the stick out and plug it into the next socket."), FOUND + REST, "This takes about a minute.")
s = S["6f USB ports, some not tried"]
frame(s, "Dimmed window", WX, WY, WW, WH, "#00000047", R)
a = frame(s, "Alert", WX + (WW - 420) / 2, WY + (WH - 226) / 2 - 20, 420, 226, "raised", 16, effects=[{"type": "dropShadow", "offset": [0, 20], "radius": 56, "color": "#00000080"}])
stick_render(a, 24, 26, .50, True)
text(a, "Did you try every socket?", 24, 74, 16, 700, width=372)
text(a, "Hackbook expected 2 more. If you can't find or reach them, go on. They are kept if there is room.", 24, 100, 13, 400, "soft", width=372, lh=19)
B["6f"] = buttons(a, 396, 170, (("Go On", "Secondary"), ("Keep Trying", "Primary")))
run("select.none")
f.tool("save_file", path=str(OUT))
if len(sys.argv) > 3:
    for i, name in enumerate(n for n in S if n.startswith("6")):
        f.tool("export", ids=[S[name]], path=str(OUT.parent / f"{pathlib.Path(sys.argv[3]).name}-{i}.png"), format="png", scale=1)
print("added", list(S))
f.close()
