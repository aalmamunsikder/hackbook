"""Exports the approved artwork as small layered images for the app in app/ui/art."""
import math
import pathlib
import subprocess
import sys
import tempfile

from PIL import Image

from figcraft import FigCraft
from mac_art import tower

ROOT = pathlib.Path(__file__).resolve().parent.parent
ART = ROOT / "app/ui/art"
TMP = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else tempfile.mkdtemp())
f = FigCraft([ROOT], TMP)
run = lambda command, **p: f.tool("run_command", command=command, params=p)
run("file.new")


def add(parent, node):
    return run("node.create", parent=parent, select=False, **node)["id"]


def sheet(name, w, h, x):
    return run("frame.create", x=x, y=0, width=w, height=h, name=name, select=False, props={"fill": None, "clip": True})["id"]


ALL = ("cpu", "ram", "gpu", "drive", "sound", "cable", "wifi", "drive2")
K = .7
ids = {n: sheet(n, 480 * K, 510 * K, i * 400) for i, n in enumerate(("pc", "pc-dim", "pc-glass"))}
tower(add, ids["pc"], 20 * K, 0, K, lit=ALL, layer="body")
tower(add, ids["pc-dim"], 20 * K, 0, K, lit=(), layer="body")
tower(add, ids["pc-glass"], 20 * K, 0, K, layer="glass")
ids["pc-small"] = sheet("pc-small", 44, 48, 1300)
tower(add, ids["pc-small"], 0, 0, .1, shadow=False)

grad = lambda stops, a=(.5, 0), b=(.5, 1): [{"type": "linearGradient", "stops": list(stops), "from": list(a), "to": list(b)}]


def frame(parent, name, x, y, w, h, fill, radius, effects=()):
    return add(parent, {"type": "frame", "name": name, "x": x, "y": y, "width": w, "height": h,
                        "props": {("fills" if isinstance(fill, list) else "fill"): fill, "cornerRadius": radius, "clip": False, "effects": list(effects)}})


def stick(parent, x, y, k, light):
    drop = lambda dy, r, c: {"type": "dropShadow", "offset": [0, dy * k], "radius": r * k, "color": c}
    top = {"type": "innerShadow", "offset": [0, k], "radius": .8 * k, "color": "#ffffffb0"}
    plug = frame(parent, "Plug", x, y + 15 * k, 46 * k, 30 * k, grad(("#f1f3f5", "#b4b9c0", "#8b9099")), 2 * k, [drop(4, 8, "#00000040"), top])
    for i in (0, 1):
        frame(plug, "Contact hole", (14 + i * 14) * k, 6 * k, 7 * k, 7 * k, "#33353a", k)
    tones = ("#c9ccd2", "#8d9199", "#6b6f77") if light else ("#5b5e65", "#3a3c42", "#26282c")
    body = frame(parent, "Body", x + 42 * k, y + 4 * k, 146 * k, 52 * k, grad(tones), [6 * k, 16 * k, 16 * k, 6 * k], [drop(8, 16, "#00000059"), top])
    frame(body, "Groove", 14 * k, 10 * k, 1.5 * k, 32 * k, "#00000040", 0)
    frame(body, "Loop", 120 * k, 18 * k, 14 * k, 16 * k, "#1a1b1e", 7 * k, [{"type": "innerShadow", "offset": [0, 1], "radius": 2, "color": "#000000"}])


for i, (n, light) in enumerate((("stick-silver", True), ("stick-graphite", False))):
    ids[n] = sheet(n, 306, 136, 1400 + i * 350)
    stick(ids[n], 20, 16, 1.4, light)
f.tool("save_file", path=str(TMP / "art.figcraft"))
f.close()

ART.mkdir(parents=True, exist_ok=True)
jobs = [(n, subprocess.Popen(["figcraft-cli", "export", str(TMP / "art.figcraft"), "--node", str(i), "--scale", "2", "--out", str(TMP / f"{n}.png")],
                             stdout=subprocess.DEVNULL)) for n, i in ids.items()]
for n, job in jobs:
    if job.wait():
        raise SystemExit(f"export failed: {n}")
    im = Image.open(TMP / f"{n}.png").convert("RGBA")
    im.save(ART / f"{n}.webp", quality=90, method=6)
    print(n, im.size, (ART / f"{n}.webp").stat().st_size)

# the moving parts stay as vectors, on the same 480 x 510 sheet (the PC starts at x 20)
P = lambda r, t: f"{r * math.cos(t):.2f} {r * math.sin(t):.2f}"


def fan(n, inner, bend, outer, a, b, c, back, d, e):
    return "".join(f"M{P(inner, t)}Q{P(bend, t + a)} {P(outer, t + b)}L{P(outer, t + c)}Q{P(back, t + d)} {P(inner, t + e)}Z" for t in (math.tau * i / n for i in range(n)))


def spinner(cx, cy, path, fill, hub, sy=1.0):
    return (f'<g transform="translate({cx} {cy}) scale(1 {sy})"><g class="fan"><path d="{path}" fill="{fill}"/></g>'
            f'<circle r="{hub}" fill="url(#hub)" stroke="#ffffff" stroke-opacity=".18" stroke-width=".7"/></g>')


blades = fan(9, 13, 27, 38, .1, .62, 1.02, 24, .62, .5)
small = fan(7, 7, 18, 24, .1, .6, 1.0, 15, .7, .7)
(ART / "fans.svg").write_text(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 480 510"><defs><linearGradient id="hub" x1=".1" y1="0" x2=".9" y2="1"><stop stop-color="#74787f"/><stop offset="1" stop-color="#3b3d43"/></linearGradient></defs>'
    f'<g data-part="cpu">{spinner(208, 158, blades, "#3c3f45", 15)}</g>'
    f'<g data-part="gpu">{spinner(152, 276, small, "#3a3d43", 8, .92)}{spinner(226, 276, small, "#3a3d43", 8, .92)}</g></svg>\n')
print("fans", (ART / "fans.svg").stat().st_size)
