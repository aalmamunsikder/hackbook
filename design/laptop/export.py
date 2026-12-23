"""Exports the laptop as layered images for the app into result/. Run: python3 export.py"""
import json
import pathlib
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]
from PIL import Image  # noqa: E402

from figcraft import FigCraft  # noqa: E402
from laptop_art import AREA, FANS, HUB, LOW, blades, laptop  # noqa: E402
from small_art import small  # noqa: E402

OUT = HERE / "result"
OUT.mkdir(exist_ok=True)
TMP = pathlib.Path(tempfile.mkdtemp())
f = FigCraft([HERE], TMP)
run = lambda command, **p: f.tool("run_command", command=command, params=p)
run("file.new")


def add(parent, node):
    return run("node.create", parent=parent, select=False, **node)["id"]


def sheet(name, w, h, x, y=0):
    return run("frame.create", x=x, y=y, width=w, height=h, name=name, select=False, props={"fill": None, "clip": True})["id"]


K = .7
LAYERS = {"laptop": dict(lit=tuple(AREA), layer="body"), "laptop-dim": dict(lit=(), layer="body"), "laptop-glass": dict(layer="glass")}
ids = {}
for i, (n, how) in enumerate(LAYERS.items()):
    ids[n] = sheet(n, 480 * K, 510 * K, i * 400)
    laptop(add, ids[n], 20 * K, 0, K, **how)
ids["laptop-small"] = sheet("laptop-small", 44, 48, 1300)
small(add, ids["laptop-small"])
ids["laptop-whole"] = sheet("laptop-whole", 480, 510, 0, 500)
laptop(add, ids["laptop-whole"], 20, 0, 1)
f.tool("save_file", path=str(TMP / "laptop.figcraft"))
f.close()
(HERE / "laptop.figcraft").write_bytes((TMP / "laptop.figcraft").read_bytes())

jobs = [(n, subprocess.Popen(["figcraft-cli", "export", str(TMP / "laptop.figcraft"), "--node", str(i), "--scale", "2", "--out", str(TMP / f"{n}.png")],
                             stdout=subprocess.DEVNULL)) for n, i in ids.items()]
for n, job in jobs:
    if job.wait():
        raise SystemExit(f"export failed: {n}")
    im = Image.open(TMP / f"{n}.png").convert("RGBA")
    if n == "laptop-whole":
        im.save(HERE / f"{n}.png")
        continue
    im.save(OUT / f"{n}.webp", quality=90, method=6)
    print(n, im.size, (OUT / f"{n}.webp").stat().st_size)

spin = "".join(
    f'<g data-part="{part}"><g transform="translate({x + 20} {y + LOW})"><g class="fan"><path d="{blades(r, n)}" fill="#4a4d54"/></g>'
    f'<circle r="{HUB}" fill="url(#lhub)" stroke="#ffffff" stroke-opacity=".18" stroke-width=".7"/></g></g>' for part, x, y, r, n in FANS)
(OUT / "laptop-fans.svg").write_text(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 480 510"><defs><linearGradient id="lhub" x1=".1" y1="0" x2=".9" y2="1">'
    f'<stop stop-color="#74787f"/><stop offset="1" stop-color="#3b3d43"/></linearGradient></defs>{spin}</svg>\n')
(OUT / "areas.json").write_text("{\n" + ",\n".join(f'  "{k}": {json.dumps(v)}' for k, v in AREA.items()) + "\n}\n")
print("fans", (OUT / "laptop-fans.svg").stat().st_size)
