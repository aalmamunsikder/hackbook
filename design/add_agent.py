"""Adds the settings for the start menu, the start logs and AI agents to design/hackbook.figcraft and leaves everything else as it is.

Uses the functions of build_mac.py, but not its build, which would start the file again.
Run:  python3 design/add_agent.py input.figcraft output.figcraft [folder for pictures]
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
screens = f.tool("get_node", id=1, depth=1)["children"]
assert not any("AI Agent" in c["name"] for c in screens), "the pages are already there"
ROW = 7
run("page.select", id=1)


def switch(parent, x, y, on):
    frame(parent, "Switch", x, y, 38, 22, "accent" if on else "fill", 11)
    oval(parent, "Knob", x + (18 if on else 2), y + 2, 18, 18, "content")


def sheet(name, column, title, w, h, dark=False):
    window(name, column, ROW, 1, "Welcome", "", "", done=0, dark=dark)
    s = S[name]
    frame(s, "Dimmed window", WX, WY, WW, WH, "#00000047", R)
    a = frame(s, title, WX + (WW - w) / 2, WY + (WH - h) / 2, w, h, "raised", 16, effects=[{"type": "dropShadow", "offset": [0, 20], "radius": 56, "color": "#00000080"}])
    text(a, title, 24, 22, 16, 700, width=w - 48)
    return a


def settings(name, column, files, dark=False):
    w, h = 520, 540
    a = sheet(name, column, "Settings", w, h, dark)
    def segments(y, labels, chosen):
        seg = frame(a, "Segments", 24, y, 4 + 122 * len(labels), 30, "fill", 15)
        frame(seg, "Chosen", 2 + 122 * chosen, 2, 122, 26, "raised", 13)
        for i, label in enumerate(labels):
            text(seg, label, 2 + 122 * i, 7, 12, 600 if i == chosen else 500, "text" if i == chosen else "soft", width=122, align="center")
    segments(54, ("General", "Startup Files"), int(files))
    y = 102
    def part(title, rows, tall):
        nonlocal y
        text(a, title, 24, y, 13, 600)
        for r, (t, d, control) in zip(group(a, 24, y + 22, w - 48, len(rows), tall, title), rows):
            text(r, t, 14, 10, 13, 600)
            text(r, d, 14, 29, 12, 400, "soft", width=w - 48 - 130)
            if isinstance(control, bool):
                switch(r, w - 48 - 52, (tall - 22) / 2, control)
            else:
                buttons(r, w - 48 - 14, (tall - 32) / 2, ((control, "Secondary"),))
        y += 22 + tall * len(rows) + 18
    if files:
        part("For the next files you make", (("Start menu with pictures", "Off shows a plain list of words, for screens that have trouble with pictures.", True),
                               ("Write start logs", "OpenCore writes a file about every start to the installer drive. It shows why macOS does not start.", True)), 66)
        part("On this PC", (("Downloads, 859 MB", "Hackbook gets them again when it needs them.", "Delete..."),
                            ("Startup files", "They hold serial numbers, so don't share them.", "Open Folder"),
                            ("Serial number", "Only if Apple's page already knows the one you have.", "Make New...")), 58)
    else:
        text(a, "Appearance", 24, y, 13, 600)
        segments(y + 22, ("System", "Light", "Dark"), 0)
        y += 70
        part("Installer drive", (("Show external hard drives and SSDs", "They often hold backups. Making the installer erases the whole drive.", False),), 66)
        part("AI agents", (("Let an AI agent help", "It can read the start logs and repair your startup files. It is told to ask you before every change.", "Set Up..."),), 66)
    text(a, "Hackbook 0.1.0, an early version", 24, h - 45, 12, 400, "soft")
    B[name] = buttons(a, w - 24, h - 52, (("Done", "Primary"),))


BRANDS = HERE / "brands"   # see app/ui/art/brands/README.md
WAYS = (("Claude Code", "Enter this in a terminal.", "claude mcp add --scope user hackbook -- hackbook-cli mcp", 44),
        ("Claude app", "Open Settings, Developer, Edit Config, and add this. Then start the app again.", '{ "mcpServers": { "hackbook": {\n    "command": "hackbook-cli", "args": ["mcp"] } } }', 58)), \
       (("ChatGPT app", "Open Settings, MCP servers, Add server. Choose STDIO, name it hackbook and enter this command.", "hackbook-cli mcp", 44),
        ("Codex", "Or enter this in a terminal. It counts for the ChatGPT app too.", "codex mcp add hackbook -- hackbook-cli mcp", 44)), \
       (("In its settings", "Look for MCP servers and add a local one (STDIO) with this command.", "hackbook-cli mcp", 44),
        ("In its settings file", "Many agents keep their MCP servers in a JSON file. Add this to it, and start the agent again.", '{ "mcpServers": { "hackbook": {\n    "command": "hackbook-cli", "args": ["mcp"] } } }', 58))


def connect(name, column, chosen, dark=False):
    """The logos are the files of their owners, unchanged, on a light ground also in the dark."""
    w, h = 520, 520
    a = sheet(name, column, "Connect an AI Agent", w, h, dark)
    text(a, "It can check this PC, read the start logs, and build or repair startup files. It is told to show you every change first, and you can always go back.", 24, 48, 13, 400, "soft", width=w - 48)
    for i, label in enumerate(("Claude", "ChatGPT", "Other agents")):
        x = 24 + i * 160.67
        if i == chosen:
            frame(a, "Chosen", x - 2.5, 97.5, 155.67, 81, "accent", 14)
        card = frame(a, f"Agent: {label}", x, 100, 150.67, 76, "#f9f9f9", 12)
        if i == 2:
            text(card, label, 30, 29, 14, 700, "#141413")
        elif i:
            run("image.place", path=str(BRANDS / "chatgpt.png"), parent=card, x=(150.67 - 135.1) / 2, y=0, width=135.1, height=76, name="ChatGPT logo")
        else:
            run("image.place", path=str(BRANDS / "claude.png"), parent=card, x=(150.67 - 100.7) / 2, y=27, width=100.7, height=22, name="Claude logo")
    y = 192
    for title, how, words, tall in WAYS[chosen]:
        text(a, title, 24, y, 13, 600)
        text(a, how, 24, y + 20, 12, 400, "soft", width=w - 48)
        c = frame(a, f"Command: {title}", 24, y + 54, w - 48, tall, "fill", 8)
        text(c, words, 12, (tall - 17 * (words.count("\n") + 1)) / 2, 12, 500, width=w - 48 - 104)
        buttons(c, w - 48 - 8, (tall - 32) / 2, (("Copy", "Secondary"),))
        y += 54 + tall + 14
    glyph(a, "shield", 24, h - 88, 18, "accent text", 1.8)
    text(a, "Hackbook never lets it erase a drive or see your serial numbers.", 50, h - 87, 12, 500)
    B[name] = buttons(a, w - 24, h - 52, (("Done", "Primary"),))


settings("1e Settings sheet, General", 0, False)
settings("1f Settings sheet, Startup Files", 1, True)
connect("1g Connect an AI Agent, Claude", 2, 0)
connect("1h Connect an AI Agent, ChatGPT, dark", 3, 1, dark=True)
connect("1i Connect an AI Agent, others", 4, 2)
run("select.none")
f.tool("save_file", path=str(OUT))
if len(sys.argv) > 3:
    for i, name in enumerate(S):
        f.tool("export", ids=[S[name]], path=str(OUT.parent / f"{pathlib.Path(sys.argv[3]).name}-{i}.png"), format="png", scale=1)
print("added", list(S))
f.close()
