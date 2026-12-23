"""Colours and drawing helpers for the pictures of the README. Used by readme_images.py and readme_demo.py."""
import pathlib
import subprocess

from figcraft import FigCraft
from mac_glyphs import G, scale

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "docs/images"
THEMES = {
    "light": dict(top="#f7f8fa", low="#dde2ea", glow="#0a84ff24", text="#1d1d1f", soft="#5b5d63", card="#ffffffd9", rim="#0000001a", tile="#e8eef7", accent="#0066cc", shadow="#1b25404d", term="#ffffff", bar="#eceef2", good="#1f8a3d", care="#9a5b00", faint="#8a8c92", hair="#00000014", group="#f4f5f7", bubble="#0071e3", panel="#f7f8fa"),
    "dark": dict(top="#25272c", low="#101114", glow="#0a84ff33", text="#f5f5f7", soft="#a6a8ae", card="#ffffff12", rim="#ffffff24", tile="#ffffff1a", accent="#5aabff", shadow="#000000a6", term="#1b1c1f", bar="#26282c", good="#4cd071", care="#ffb340", faint="#7d8087", hair="#ffffff17", group="#27292d", bubble="#0a6fdc", panel="#222327"),
}


class Drawing:
    def __init__(self, name):
        self.f = FigCraft([ROOT], ROOT / "design")
        self.run("file.new")
        pages = self.run("page.list")
        self.page = (pages["pages"] if isinstance(pages, dict) else pages)[0]["id"]
        self.run("page.rename", id=self.page, name=name)
        self.run("page.setBackground", id=self.page, color="#c9ccd2")
        self.run("page.select", id=self.page)

    def run(self, command, **params):
        return self.f.tool("run_command", command=command, params=params)

    def save(self, path):
        self.f.tool("save_file", path=str(path))
        self.f.close()

    def add(self, parent, node):
        return self.run("node.create", parent=parent, select=False, **node)["id"]

    def frame(self, parent, name, x, y, w, h, fill=None, radius=0, stroke=None, clip=False, **props):
        p = {"cornerRadius": radius, "cornerSmoothing": .6 if radius else 0, "clip": clip, **props}
        p["fills" if isinstance(fill, list) else "fill"] = fill
        if stroke:
            p |= {"stroke": stroke, "strokeWeight": 1, "strokeAlign": "inside"}
        return self.add(parent, {"type": "frame", "name": name, "x": x, "y": y, "width": w, "height": h, "props": p})

    def oval(self, parent, name, x, y, d, fill, **props):
        return self.add(parent, {"type": "ellipse", "name": name, "x": x, "y": y, "width": d, "height": d, "props": {"fills" if isinstance(fill, list) else "fill": fill, **props}})

    def text(self, parent, value, x, y, size, weight, color, width=None, align=None, lh=None, font="Inter"):
        p = {"fontFamily": font, "fontSize": size, "fontWeight": weight, "fill": color}
        if font == "Inter":
            p["letterSpacing"] = round((-.012 if size < 20 else -.024) * size, 2)
        if lh:
            p["lineHeight"] = lh
        node = {"type": "text", "text": value, "name": value[:40], "x": x, "y": y, "props": p}
        if width:
            node["width"] = width
            p["textAutoResize"] = "height"
        if align:
            p["textAlign"] = align
        return self.add(parent, node)

    def glyph(self, parent, name, x, y, size, color, weight=1.7):
        g = self.frame(parent, f"Symbol/{name}", x, y, size, size)
        k = size / 24
        for mode, path in G[name]:
            p = {"fill": color} if mode == "f" else {"fill": None, "stroke": color, "strokeWeight": weight * k, "strokeCap": "round", "strokeJoin": "round"}
            self.add(g, {"type": "vector", "name": "shape", "x": 0, "y": 0, "path": scale(path, k), "props": p})

    def picture(self, parent, path, name, x, y, w, h):
        self.run("image.place", path=str(path), parent=parent, x=x, y=y, width=w, height=h, name=name)

    def glow(self, parent, t, cx, cy, r):
        self.oval(parent, "Glow", cx - r, cy - r, 2 * r, [{"type": "radialGradient", "stops": [t["glow"], t["glow"][:7] + "00"], "from": [.5, .5], "to": [.5, 1]}])

    def stage(self, name, t, x, y, w, h, radius=20):
        """The softly lit background. Its corners are round and clear, so it fits on any page."""
        return self.frame(self.page, name, x, y, w, h, [{"type": "linearGradient", "stops": [t["top"], t["low"]], "from": [.5, 0], "to": [.5, 1]}], radius, clip=True)


def falls(t):
    return [{"type": "dropShadow", "offset": [0, 22], "radius": 54, "color": t["shadow"]}, {"type": "dropShadow", "offset": [0, 3], "radius": 10, "color": t["shadow"][:7] + "33"}]


def export(file, node, png, scale):
    subprocess.run(["figcraft-cli", "export", str(file), "--node", str(node), "--scale", str(scale), "--out", str(png)], check=True, stdout=subprocess.DEVNULL)
