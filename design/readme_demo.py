"""Draws the demo of Claude and ChatGPT at work with Hackbook as design/readme-demo.figcraft, and makes the moving pictures of it.

What the tools say is what `hackbook-cli mcp` answers in the session of app/tests/agent.py: the log, both faults, the changes
and the kept copy. The words of the person and of the agent are an example. The windows are drawn after the two apps as they
looked in December 2026. Their names are text, their logos are not used.
Run:  python3 design/readme_demo.py [folder for temporary files]
"""
import math
import pathlib
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor

from PIL import Image

from readme_kit import OUT, ROOT, THEMES, Drawing, export, falls

TMP = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else tempfile.mkdtemp()).resolve()
FILE = ROOT / "design/readme-demo.figcraft"
W, H, TURNS = 1280, 850, 8
WW, WH, SIDE, COL = 1160, 758, 220, 724  # the window, its sidebar, the column of the chat
X = SIDE + (WW - SIDE - COL) / 2
# what is on the screen, how long it stays in milliseconds
SCENES = [("empty", 700), ("question", 1100), ("log runs", 1200), ("log", 1500), ("check runs", 960), ("check", 1500), ("found", 2200), ("changes", 3200), ("yes", 900), ("save runs", 1200), ("saved", 1300), ("end", 4200)]
ORDER = [name for name, _ in SCENES]
APPS = {
    "claude": dict(
        title="Claude", face="Noto Serif", ask="Reply to Claude", model="Opus 5.6", under="Claude is AI and can make mistakes. Please double-check responses.",
        nav=(("add", "New chat"), ("agent", "Chats"), ("layers", "Projects"), ("doc", "Artifacts"), ("gear", "Settings")), radius=14, boxed=True,
        light=dict(page="#faf9f5", side="#f5f4ed", text="#1f1e1d", soft="#73726c", bubble="#f0eee6", card="#ffffff", rim="#1f1e1d24", send="#c96442", good="#437426"),
        dark=dict(page="#262624", side="#1f1e1d", text="#faf9f5", soft="#a6a39a", bubble="#141413", card="#30302e", rim="#ffffff21", send="#d97757", good="#8fbf6a")),
    "chatgpt": dict(
        title="ChatGPT", face="Inter", ask="Ask ChatGPT", model="", under="ChatGPT can make mistakes. Check important info.",
        nav=(("add", "New chat"), ("camera", "Images"), ("place", "Maps"), ("chip4", "Plugins"), ("gear", "Settings")), radius=26, boxed=False,
        light=dict(page="#fcfcfc", side="#fcfcfc", text="#0d0d0d", soft="#5d5d5d", bubble="#f0f0f0", card="#ffffff", rim="#0000001f", send="#2f6fed", good="#1f8a3d"),
        dark=dict(page="#000000", side="#000000", text="#ffffff", soft="#afafaf", bubble="#262626", card="#1a1a1a", rim="#ffffff26", send="#3f7bf0", good="#4cd071")),
}


def spinner(parent, c, x, y, size, turn):
    d.oval(parent, "Ring", x, y, size, None, stroke=c["rim"], strokeWeight=2.2, strokeAlign="center")
    a, r = math.tau * turn / TURNS, size / 2
    at = lambda angle: f"{r + r * math.sin(angle):.3f} {r - r * math.cos(angle):.3f}"
    g = d.frame(parent, "Turning", x, y, size, size)
    d.add(g, {"type": "vector", "name": "Arc", "x": 0, "y": 0, "path": f"M{at(a)} A{r} {r} 0 0 1 {at(a + 1.7)}", "props": {"fill": None, "stroke": c["soft"], "strokeWeight": 2.2, "strokeCap": "round"}})


def tool(w, app, c, y, title, answer, runs, turn):
    """A call of Hackbook. Claude shows it in a box, ChatGPT as a plain line."""
    r = d.frame(w, title, X, y, COL, 46, c["card"] if app["boxed"] else None, 10, c["rim"] if app["boxed"] else None)
    left = 12 if app["boxed"] else 0
    d.picture(r, ROOT / "app/ui/art/icon.webp", "Hackbook logo", left, 12, 22, 22)
    d.text(r, title, left + 32, 14, 15, 600, c["text"])
    d.text(r, "Hackbook" if runs else answer, left + 32 + len(title) * 8.1 + 12, 14.5, 14, 400, c["soft"])
    if runs:
        spinner(r, c, COL - 34, 14, 18, turn)
    else:
        d.glyph(r, "check", COL - 35, 13, 20, c["good"], 2.6)


def bubble(w, app, c, y, words, wide):
    b = d.frame(w, "The person", X + COL - wide, y, wide, 48, c["bubble"], 12 if app["boxed"] else 22)
    d.text(b, words, 0, 14, 16, 400, c["text"], wide, "center")


def says(w, app, c, y, words):
    d.text(w, words, X, y, 16.5, 400, c["text"], COL, lh=26, font=app["face"])


def changes(w, c, y):
    b = d.frame(w, "What would change", X, y, COL, 98, c["card"], 12, c["rim"])
    for i, (title, detail, state) in enumerate((("HfsPlus.efi", "Reads installers in Apple's older format", "File added"), ("Where to look for systems", "USB drives were left out", "Looks everywhere"))):
        d.text(b, title, 16, 8 + i * 45, 15, 600, c["text"])
        d.text(b, detail, 16, 27 + i * 45, 13.5, 400, c["soft"])
        d.text(b, state, COL - 226, 17 + i * 45, 14, 500, c["good"], 210, "right")
    d.frame(b, "Line", 16, 49, COL - 32, 1, c["rim"])


def scene(key, theme, name, turn, at):
    app, t, here = APPS[key], THEMES[theme], ORDER.index(name)
    c = app[theme]
    past = lambda what: here >= ORDER.index(what)
    s = d.stage(f"{key} {theme} {name}" + (f" {turn}" if "runs" in name else ""), t, at[0], at[1], W, H)
    d.glow(s, t, 640, 380, 560)
    w = d.frame(s, "Window", 60, 42, WW, WH, c["page"], 14, t["rim"], effects=falls(t))
    side = d.frame(w, "Sidebar", 0, 0, SIDE, WH, c["side"], [14, 0, 0, 14])
    d.frame(w, "Line", SIDE, 0, 1, WH, c["rim"])
    for i, light in enumerate(("#ec6a5e", "#f4bf4f", "#61c554")):
        d.oval(side, "Light", 20 + i * 21, 20, 12, light)
    d.text(side, app["title"], 20, 56, 21, 600 if key == "chatgpt" else 500, c["text"], font=app["face"])
    for i, (icon, words) in enumerate(app["nav"]):
        d.glyph(side, icon, 20, 104 + i * 38, 18, c["text"], 1.7)
        d.text(side, words, 48, 104 + i * 38, 14.5, 400, c["text"])
    now = d.frame(side, "This chat", 10, 318, SIDE - 20, 36, c["bubble"], 9)
    d.text(side, "Recents" if key == "claude" else "Chats", 20, 296, 12.5, 500, c["soft"])
    d.text(now, "Installer not in the menu", 10, 10, 14, 500, c["text"])

    # The box to type in.
    box = d.frame(w, "Input", X, WH - 96, COL, 56, c["card"], app["radius"] if app["boxed"] else 28, c["rim"], effects=[{"type": "dropShadow", "offset": [0, 3], "radius": 12, "color": "#0000000f"}])
    d.glyph(box, "add", 18, 18, 20, c["text"], 1.7)
    d.text(box, app["ask"], 52, 18, 16, 400, c["soft"])
    if app["model"]:
        d.text(box, app["model"], COL - 150, 20, 14, 500, c["soft"], 90, "right")
    send = d.frame(box, "Send", COL - 44, 12, 32, 32, c["send"], 9 if app["boxed"] else 16)
    d.add(send, {"type": "vector", "name": "Arrow", "x": 0, "y": 0, "path": "M16 23 L16 10 M10.5 15 L16 9.5 L21.5 15", "props": {"fill": None, "stroke": "#ffffff", "strokeWeight": 2, "strokeCap": "round", "strokeJoin": "round"}})
    d.text(w, app["under"], SIDE, WH - 28, 12, 400, c["soft"], WW - SIDE, "center")

    if past("question"):
        bubble(w, app, c, 26, "The macOS installer isn't in the start menu. Can you fix it?", 474)
    if past("log runs"):
        tool(w, app, c, 92, "Read start logs", "Driver HfsPlus.efi at 1 cannot be found!", not past("log"), turn)
    if past("check runs"):
        tool(w, app, c, 146, "Check startup files", "2 problems on the installer drive", not past("check"), turn)
    if past("found"):
        says(w, app, c, 208, "I found two things that hide the installer. A driver is missing, and the start menu doesn't look at USB drives. I can repair both:")
    if past("changes"):
        changes(w, c, 274)
        says(w, app, c, 386, "OpenCore's own check is fine with this. Nothing is saved yet. Shall I save it?")
    if past("yes"):
        bubble(w, app, c, 426, "Yes, please", 122)
    if past("save runs"):
        tool(w, app, c, 492, "Change startup files", "Saved. The files from before are kept.", not past("saved"), turn)
    if past("end"):
        says(w, app, c, 554, "Done. Start from the drive again. If it stops, plug it in here and I'll read the new log. You can go back to the old files at any time.")
    return s


def film(job):
    key, theme = job
    get = lambda name, turn=0: Image.open(TMP / f"{key}-{theme}-{name}-{turn}.png").convert("RGBA")
    frames, times, last = [], [], None
    for name, stay in SCENES:
        first = get(name)
        if last:  # the new part appears softly
            for part in (.25, .5, .75):
                frames.append(Image.blend(last, first, part)), times.append(45)
        if "runs" in name:
            pictures = [get(name, turn) for turn in range(TURNS)]
            for i in range(stay // 80):
                frames.append(pictures[i % TURNS]), times.append(80)
        else:
            frames.append(first), times.append(stay)
        last = frames[-1]
    file = OUT / f"demo-{key}-{theme}.webp"
    last.save(OUT / f"demo-{key}-{theme}-still.webp", quality=90, method=5)
    frames[0].save(file, save_all=True, append_images=frames[1:], duration=times, loop=0, quality=80, method=3)
    return f"{file.name} {frames[0].size} {len(frames)} pictures, {sum(times) / 1000:.1f} s, {file.stat().st_size // 1024} KB"


if __name__ == "__main__":
    d, jobs = Drawing("Claude and ChatGPT demo"), []
    both = [(key, theme) for key in APPS for theme in THEMES]
    for row, (key, theme) in enumerate(both):
        column = 0
        for name, _ in SCENES:
            for turn in range(TURNS if "runs" in name else 1):
                jobs.append((scene(key, theme, name, turn, (column * (W + 80), row * (H + 80))), f"{key}-{theme}-{name}-{turn}"))
                column += 1
    d.save(FILE)
    with ThreadPoolExecutor(6) as pool:
        list(pool.map(lambda job: export(FILE, job[0], TMP / f"{job[1]}.png", 1.25), jobs))
    with ProcessPoolExecutor(4) as pool:
        print(*pool.map(film, both), sep="\n")
