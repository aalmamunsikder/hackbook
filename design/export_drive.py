"""Draws the external drive in the style of the USB sticks and exports it to app/ui/art/stick-drive.webp."""
import pathlib
import subprocess
import sys

from PIL import Image

from figcraft import FigCraft

ROOT = pathlib.Path(__file__).resolve().parent.parent
TMP = pathlib.Path(sys.argv[1]).resolve()
f = FigCraft([ROOT], TMP)
run = lambda command, **p: f.tool("run_command", command=command, params=p)
run("file.new")
sheet = run("frame.create", x=0, y=0, width=306, height=136, name="drive", select=False, props={"fill": None, "clip": True})["id"]
grad = lambda stops, a=(.5, 0), b=(.5, 1): [{"type": "linearGradient", "stops": list(stops), "from": list(a), "to": list(b)}]


def frame(parent, name, x, y, w, h, fill, radius, effects=()):
    return run("node.create", parent=parent, select=False, type="frame", name=name, x=x, y=y, width=w, height=h,
               props={("fills" if isinstance(fill, list) else "fill"): fill, "cornerRadius": radius, "clip": False, "effects": list(effects)})["id"]


drop = lambda dy, r, c: {"type": "dropShadow", "offset": [0, dy], "radius": r, "color": c}
edge = lambda dy, r, c: {"type": "innerShadow", "offset": [0, dy], "radius": r, "color": c}
cable = frame(sheet, "Cable", -6, 58, 60, 9, grad(("#55585f", "#2b2d32", "#1b1c20")), 4, [drop(5, 8, "#00000040")])
plug = frame(sheet, "Plug", 40, 48, 32, 29, grad(("#e9ebee", "#aeb3bb", "#868b94")), 4, [drop(5, 9, "#00000040"), edge(1, 1, "#ffffffb0")])
body = frame(sheet, "Body", 68, 10, 214, 104, grad(("#5c6067", "#3d4046", "#282a2f"), (.3, 0), (.7, 1)), 17, [drop(11, 20, "#0000005c"), edge(1.4, 1.2, "#ffffffa0"), edge(-1.4, 1.6, "#00000070")])
frame(body, "Top", 9, 9, 196, 86, grad(("#565a61", "#383b41", "#2c2e33"), (.2, 0), (.8, 1)), 10, [edge(.8, .8, "#ffffff3c")])
frame(body, "Groove", 22, 78, 170, 1.5, "#00000046", 0)
frame(body, "Light", 24, 21, 16, 4, "#dff0ff", 2, [drop(0, 7, "#0a84ff")])
f.tool("save_file", path=str(TMP / "drive.figcraft"))
f.close()
subprocess.run(["figcraft-cli", "export", str(TMP / "drive.figcraft"), "--node", str(sheet), "--scale", "2", "--out", str(TMP / "drive.png")], check=True, stdout=subprocess.DEVNULL)
im = Image.open(TMP / "drive.png").convert("RGBA")
im.save(ROOT / "app/ui/art/stick-drive.webp", quality=90, method=6)
back = Image.new("RGBA", im.size, "#e4e6ea")
back.alpha_composite(im)
back.save(TMP / "drive-look.png")
print(im.size, (ROOT / "app/ui/art/stick-drive.webp").stat().st_size)
