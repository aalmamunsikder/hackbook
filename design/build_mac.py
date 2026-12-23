"""Builds design/pome-mac.figcraft: the app in a macOS 27 inspired style.

Sober and neutral: edge-to-edge translucent sidebar, one even toolbar with
glass capsules, grouped lists, realistic hardware renders, one accent colour.
Light and dark. All artwork is original. Sample data only.

Run:  python3 design/build_mac.py [output.figcraft]
"""
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from figcraft import FigCraft
from mac_art import tower
from mac_glyphs import G, scale

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = pathlib.Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "design" / "hackbook.figcraft"
FONT = "Inter"
DW, DH = 1280, 800                       # the desktop behind the window
WX, WY, WW, WH, R = 80, 66, 1120, 660, 16  # the window; 16 pt corners, as measured on the macOS 27 release
SIDE, BAR, FOOT = 232, 52, 64            # sidebar width, toolbar height, bottom action area
PAD = 24
CW = WW - SIDE                           # content width

f = FigCraft([ROOT], OUT.parent)


def run(command, **params):
    return f.tool("run_command", command=command, params=params)


run("file.new")
COLOURS = {  # light, dark
    "content": ("#ffffff", "#1e1e20"), "sidebar": ("#ecedf0db", "#26272ad4"), "toolbar": ("#fbfbfcf2", "#26272af2"), "group": ("#f6f6f7", "#29292b"),
    "raised": ("#ffffff", "#36373b"), "edge": ("#00000042", "#ffffff4d"), "line": ("#0000001a", "#ffffff1f"), "hair": ("#00000012", "#ffffff14"), "text": ("#1d1d1f", "#f5f5f7"), "soft": ("#636366", "#a1a1a6"),
    "faint": ("#7c7c82", "#8e8e93"), "accent": ("#0071e3", "#0a75e8"), "accent text": ("#0066cc", "#4aa3ff"), "accent wash": ("#0071e314", "#0a84ff2e"), "on accent": ("#ffffff", "#ffffff"),
    "pick": ("#00000017", "#ffffff24"), "fill": ("#00000012", "#ffffff1c"), "good": ("#1f8a3d", "#4cd071"), "care": ("#9a5b00", "#ffb340"), "bad": ("#d70015", "#ff6961"), "red": ("#d8232f", "#e5383b"),
    "rim": ("#0000001f", "#ffffff2e"), "edge of window": ("#00000026", "#ffffff33"), "soft red": ("#d8232f1f", "#ff69612e"), "glass": ("#fcfcfcf2", "#37373bf2"), "tile": ("#e8e9ed", "#3d3e43"), "stage top": ("#f3f4f6", "#2d2e32"), "stage low": ("#dcdfe4", "#1a1b1d"), "care wash": ("#ff9f0a1c", "#ff9f0a26"),
}
THEME = run("variable.createCollection", name="Colours", modes=["Light", "Dark"])["id"]
for name, (light, dark) in COLOURS.items():
    run("variable.create", collection=THEME, name=name, type="color", values={"Light": light, "Dark": dark})


def col(c):
    return {"$var": c} if c in COLOURS else c


def add(parent, node):
    return run("node.create", parent=parent, select=False, **node)["id"]


def text(parent, value, x, y, size=13, weight=400, color="text", width=None, align=None, lh=None, **props):
    p = {"fontFamily": FONT, "fontSize": size, "fontWeight": weight, "fill": col(color), "letterSpacing": round(-.012 * size if size < 20 else -.022 * size, 2), **props}
    if lh:
        p["lineHeight"] = lh
    node = {"type": "text", "text": value, "name": value[:40], "x": x, "y": y, "props": p}
    if align:
        p["textAlign"] = align
    if width:
        node["width"] = width
        p["textAutoResize"] = "height"
    return add(parent, node)


def frame(parent, name, x, y, w, h, fill=None, radius=0, stroke=None, clip=False, **props):
    p = {"fill": col(fill) if fill else None, "cornerRadius": radius, "cornerSmoothing": .6 if radius else 0, "clip": clip, **props}
    if "fills" in p:
        p.pop("fill")
    if stroke:
        p |= {"stroke": col(stroke), "strokeWeight": props.get("strokeWeight", 1), "strokeAlign": props.get("strokeAlign", "inside")}
    return add(parent, {"type": "frame", "name": name, "x": x, "y": y, "width": w, "height": h, "props": p})


def line(parent, x, y, w, h=1, color="hair"):
    return add(parent, {"type": "rectangle", "name": "Separator", "x": x, "y": y, "width": w, "height": h, "props": {"fill": col(color)}})


def oval(parent, name, x, y, w, h, fill, **props):
    return add(parent, {"type": "ellipse", "name": name, "x": x, "y": y, "width": w, "height": h, "props": {"fill": col(fill) if fill else None, **props}})


def glyph(parent, name, x, y, size, color="text", weight=1.7, **props):
    g = frame(parent, f"Symbol/{name}", x, y, size, size, **props)
    k = size / 24
    for mode, path in G[name]:
        p = {"fill": col(color)} if mode == "f" else {"fill": None, "stroke": col(color), "strokeWeight": max(weight * k, 1), "strokeCap": "round", "strokeJoin": "round"}
        add(g, {"type": "vector", "name": "shape", "x": 0, "y": 0, "path": scale(path, k), "props": p})
    return g


def grad(stops, a=(.5, 0), b=(.5, 1)):
    return [{"type": "linearGradient", "stops": list(stops), "from": list(a), "to": list(b)}]


GLASS = [{"type": "backgroundBlur", "radius": 20}, {"type": "innerShadow", "offset": [0, 1], "radius": .5, "color": "#ffffff40"},
         {"type": "dropShadow", "offset": [0, 2], "radius": 8, "color": "#0000001a"}]

# ------------------------------------------------------------------ pages and components
pages = run("page.list")
first = (pages["pages"] if isinstance(pages, dict) else pages)[0]["id"]
run("page.rename", id=first, name="Screens")
run("page.setBackground", id=first, color="#d5d7db")
kit = run("page.add", name="Components")["id"]
run("page.setBackground", id=kit, color="#f5f5f7")
run("page.select", id=kit)
button_id = {}
for i, (kind, fill, ink) in enumerate((("Primary", "accent", "on accent"), ("Secondary", "fill", "text"), ("Destructive", "soft red", "bad"), ("Unavailable", "fill", "faint"))):
    b = add(kit, {"type": "frame", "name": f"Kind={kind}", "x": i * 150, "y": 0, "width": 96, "height": 32,
                  "props": {"fill": col(fill), "cornerRadius": 16, "layout": "horizontal", "padding": [0, 18, 0, 18], "mainAlign": "center", "crossAlign": "center", "sizingH": "hug", "sizingV": "fixed", "minWidth": 84}})
    text(b, "Button", 0, 0, 13, 600 if kind in ("Primary", "Destructive") else 500, ink)
    run("component.create", ids=[b])
    button_id[kind] = b
made = run("component.combineVariants", ids=list(button_id.values()))
if made.get("id"):
    run("node.set", ids=[made["id"]], name="Button")
for i, name in enumerate(G):
    glyph(kit, name, 24 + i % 14 * 48, 130 + i // 14 * 48, 24, "#1d1d1f")


def buttons(parent, right, y, items, gap=8):
    row = add(parent, {"type": "frame", "name": "Buttons", "x": 0, "y": y, "width": 200, "height": 32, "props": {"fill": None, "layout": "horizontal", "gap": gap, "sizingH": "hug", "sizingV": "fixed"}})
    out = {}
    for label, kind in items:
        n = run("instance.create", component=button_id[kind], x=0, y=0, parent=row)["id"]
        run("node.set", ids=[f.tool("get_node", id=n, depth=1)["children"][0]["id"]], characters=label)
        run("node.set", ids=[n], name=f"Button: {label}")
        out[label] = n
    run("node.set", ids=[row], x=right - f.tool("get_node", id=row, depth=0)["width"])
    return out


# ------------------------------------------------------------------ abstract artwork: soft folded sheets
PALETTES = {
    "desk": ("#c9d2de", "#8fa0b8", [("#e6ebf2", "#a9b7ca"), ("#c3cedd", "#71849f"), ("#f2ede6", "#b6b2b4"), ("#93a5be", "#4a5d7a")]),
    "desk dark": ("#1c222c", "#0c0f15", [("#3a4760", "#1b2230"), ("#2a3447", "#10151e"), ("#4a4f5e", "#1f232c"), ("#1f2939", "#090c12")]),
    "sequoia": ("#40221c", "#1b1016", [("#d98a4e", "#6d2f22"), ("#f0b678", "#a34f2c"), ("#8c3d2a", "#331a1c"), ("#f7d9ae", "#c4733f")]),
    "sonoma": ("#24324a", "#101a2b", [("#5f8fa0", "#274a5e"), ("#a8bf9b", "#4a7566"), ("#39597a", "#172841"), ("#d9dcb8", "#7fa287")]),
    "ventura": ("#2a2340", "#120f20", [("#c9705a", "#5a2c4a"), ("#e8a77c", "#a34e52"), ("#6a4a86", "#241c3e"), ("#f3cfa6", "#cc7a62")]),
    "tahoe": ("#0f2540", "#071221", [("#4f8fc4", "#17406e"), ("#8fc3df", "#2f6c9e"), ("#1f4c7e", "#0a1d38"), ("#c8e2ee", "#5b9cc6")]),
}


def folds(parent, x, y, w, h, palette, radius=0, name="Artwork"):
    top, low, sheets = PALETTES[palette]
    a = frame(parent, name, x, y, w, h, radius=radius, clip=True, fills=grad((top, low), (0, 0), (1, 1)))
    s = max(w / 1280, h / 832)
    WAVES = [((-.10, .62), (.22, .20), (.52, .86), (1.10, .30)), ((-.10, .86), (.30, .42), (.60, 1.02), (1.10, .52)), ((-.10, 1.02), (.26, .74), (.66, 1.06), (1.10, .70)), ((-.10, 1.16), (.40, .84), (.62, 1.22), (1.10, .90))]
    for i in range(4):
        if palette == "sequoia":    # tall leaning sheets
            u = .10 + i * .23
            path = f"M{u * w:.2f} {h * 1.1:.2f}C{(u + .02) * w:.2f} {h * .7:.2f} {(u + .16) * w:.2f} {h * .45:.2f} {(u + .13) * w:.2f} {-h * .1:.2f}H{w * 1.2:.2f}V{h * 1.1:.2f}Z"
        elif palette == "ventura":  # nested discs
            rad, cx, cy = h * (1.12 - i * .25), w * (.50 + i * .035), h * (1.12 - i * .02)
            q = rad * .5523
            path = f"M{cx - rad:.2f} {cy:.2f}C{cx - rad:.2f} {cy - q:.2f} {cx - q:.2f} {cy - rad:.2f} {cx:.2f} {cy - rad:.2f}C{cx + q:.2f} {cy - rad:.2f} {cx + rad:.2f} {cy - q:.2f} {cx + rad:.2f} {cy:.2f}Z"
        elif palette == "sonoma":   # crossing diagonals
            v0, v1 = (.30, .52, .78, 1.00)[i], (.74, .18, .92, .55)[i]
            path = f"M{-w * .1:.2f} {v0 * h:.2f}C{w * .3:.2f} {(v0 + (v1 - v0) * .05) * h:.2f} {w * .6:.2f} {(v0 + (v1 - v0) * .9) * h:.2f} {w * 1.1:.2f} {v1 * h:.2f}V{h * 1.4:.2f}H{-w * .1:.2f}Z"
        else:
            (x0, y0), (x1, y1), (x2, y2), (x3, y3) = WAVES[i]
            path = f"M{x0 * w:.2f} {y0 * h:.2f}C{x1 * w:.2f} {y1 * h:.2f} {x2 * w:.2f} {y2 * h:.2f} {x3 * w:.2f} {y3 * h:.2f}V{h * 1.4:.2f}H{x0 * w:.2f}Z"
        light, dark = sheets[i]
        add(a, {"type": "vector", "name": "Sheet", "x": 0, "y": 0, "path": path,
                "props": {"fills": grad((light, dark), (.2, 0), (.6, 1)), "effects": [{"type": "dropShadow", "offset": [0, -10 * s], "radius": 46 * s, "color": "#00000059"}, {"type": "innerShadow", "offset": [0, 2 * s], "radius": 5 * s, "color": "#ffffff73"}]}})
    return a


run("page.select", id=first)
STEPS = [("Check", "search"), ("Choose macOS", "layers"), ("Build", "hammer"), ("USB Stick", "usb"), ("Install", "install")]
S, B, NAV = {}, {}, {}


def desktop(name, column, row, dark=False):
    s = run("frame.create", x=column * (DW + 90), y=row * (DH + 130), width=DW, height=DH, name=name, select=False, props={"fill": "#8fa0b8", "clip": True})["id"]
    if dark:
        run("variable.setMode", ids=[s], collection=THEME, mode="Dark")
    folds(s, 0, 0, DW, DH, "desk dark" if dark else "desk", name="Desktop")
    return s


def shell(s, x, y, w, h, radius=R, dark=False):
    """The window: a shadow behind it, then a clipped frame."""
    tint = ("#26334a", "#151b27") if dark else ("#c3cddb", "#a3b2c7")
    frame(s, "Window shadow", x + 1, y + 1, w - 2, h - 2, None, radius, fills=grad(tint), effects=[{"type": "dropShadow", "offset": [0, 18], "radius": 50, "color": "#000000a6" if dark else "#0a162866"},
          {"type": "dropShadow", "offset": [0, 0], "radius": 1.500, "color": "#00000066"}])
    return frame(s, "Window", x, y, w, h, None, radius, "edge of window", clip=True, strokeAlign="outside")


def lights(w, x=19, y=19):
    for i, (c, n) in enumerate((("#f0695e", "Close"), ("#f8bf3c", "Minimise"), ("#62c654", "Zoom"))):
        oval(w, n, x + i * 23, y, 14, 14, c, stroke="#00000030", strokeWeight=.75, strokeAlign="inside", effects=[{"type": "innerShadow", "offset": [0, 1.5], "radius": 2, "color": "#ffffff8c"}])


def capsule(parent, x, y, names, off=(), cell=36):
    """Glass toolbar group with thin dividers, as in macOS 27."""
    g = frame(parent, "Toolbar group", x, y, cell * len(names), 36, "glass", 18, "rim", effects=GLASS)
    for i, n in enumerate(names):
        glyph(g, n, i * cell + (cell - 18) / 2, 9, 18, "faint" if n in off else "text", 1.8)
        if i:
            line(g, i * cell, 10, 1, 16, "line")
    return g


def window(name, column, row, step, title, subtitle, status, done=0, dark=False, back=True, specs="Core i5, Radeon RX 6600", tools=()):
    s = desktop(name, column, row, dark)
    w = shell(s, WX, WY, WW, WH, dark=dark)
    side = frame(w, "Sidebar", 0, 0, SIDE, WH, "sidebar", effects=[{"type": "backgroundBlur", "radius": 60}])
    body = frame(w, "Content", SIDE, 0, CW, WH, "content")
    line(side, SIDE - 1, 0, 1, WH, "line")
    lights(side)
    # this PC
    pc = frame(side, "This PC", 10, 60, SIDE - 20, 52, None, 10)
    tower(add, pc, 8, 4, .1, shadow=False)
    text(pc, "Home PC", 62, 10, 13, 600)
    text(pc, specs, 62, 28, 11, 400, "soft")
    text(side, "Setup", 20, 130, 11, 600, "soft")
    for i, (label, icon) in enumerate(STEPS):
        on, later = i == step, i > max(step, done)
        item = frame(side, f"Step: {label}", 10, 150 + i * 34, SIDE - 20, 32, "pick" if on else None, 8)
        glyph(item, icon, 10, 7, 18, "faint" if later else "accent text", 1.8)
        text(item, label, 38, 8, 13, 600 if on else 400, "faint" if later else "text")
        if i < done:
            glyph(item, "check", SIDE - 46, 9, 14, "soft", 2.4)
        NAV[name, i] = item
    text(side, "Reference", 20, 340, 11, 600, "soft")
    for i, (label, icon) in enumerate((("Guide", "book"), ("PC Report", "doc"), ("Get Help", "help"))):
        glyph(side, icon, 20, 367 + i * 34, 18, "accent text", 1.8)
        text(side, label, 48, 368 + i * 34, 13)
    glyph(side, "gear", 20, WH - 38, 17, "soft", 1.7)
    text(side, "Settings", 46, WH - 37, 13, 400, "soft")
    # one even toolbar
    frame(body, "Toolbar", 0, 0, CW, BAR, "content")
    capsule(body, 8, 8, ["back", "next"], off=("next",) + (() if back else ("back",)))
    text(body, title, 98, 9, 15, 600)
    text(body, subtitle, 98, 28, 11, 400, "soft")
    if tools:  # only what applies to this step
        capsule(body, CW - 8 - 36 * len(tools), 8, list(tools))
    line(body, 0, WH - FOOT, CW, 1, "hair")
    text(body, status, PAD, WH - FOOT + 24, 12, 400, "soft")
    S[name] = s
    return body


def foot(body, *items):
    return buttons(body, CW - PAD, WH - FOOT + 16, items)


def studio(node):
    for i, name in enumerate(("stage top", "stage low")):
        run("variable.bind", ids=[node], field=f"fills/0/stops/{i}/color", variable=name)


def stage(parent, x, y, w, h, k, **kw):
    """The PC on a softly lit studio backdrop."""
    st = frame(parent, "Stage", x, y, w, h, None, 14, clip=True, fills=grad(("#f3f4f6", "#dcdfe4")))
    studio(st)
    add(st, {"type": "ellipse", "name": "Studio light", "x": w * .12, "y": -h * .18, "width": w * .76, "height": h * .5, "props": {"fill": "#ffffff66" if not kw.pop("dark", False) else "#ffffff14", "effects": [{"type": "layerBlur", "radius": 50}]}})
    tower(add, st, (w - 440 * k) / 2 + kw.pop("dx", 0), (h - 480 * k) / 2 + kw.pop("base", 6), k, **kw)
    return st


def group(parent, x, y, w, rows, row_h=44, name="Group", title=None, plain=()):
    """Inset grouped list. Returns the row frames."""
    if title:
        text(parent, title, x, y, 13, 700)
        y += 24
    g = frame(parent, name, x, y, w, row_h * rows, "group", 12, clip=True)
    out = []
    for i in range(rows):
        out.append(frame(g, f"Row {i + 1}", 0, i * row_h, w, row_h))
        if i and i not in plain:
            line(out[-1], 10, 0, w - 20)
    return out


def tile(parent, name, x, y, size=28, mark=False):
    t = frame(parent, f"Icon/{name}", x, y, size, size, "accent" if mark else "tile", size * .27, effects=[{"type": "innerShadow", "offset": [0, .5], "radius": .5, "color": "#ffffff59"}])
    glyph(t, name, size * .18, size * .18, size * .64, "on accent" if mark else "text", 1.7)


def state(row, w, label, kind="good", chevron=False, mid=22):
    """Right-aligned status with a small symbol, so colour is never the only sign."""
    right = w - (34 if chevron else 14)
    icon = {"good": "check", "care": "bang", "bad": "cross", "soft": None}[kind]
    text(row, label, right - 220, mid - 8, 12, 500, kind if kind != "good" else "soft", width=200 if icon else 220, align="right")
    if icon:
        oval(row, "State", right - 14, mid - 7, 14, 14, {"good": "good", "care": "care", "bad": "bad"}[kind])
        glyph(row, icon, right - 12, mid - 5, 10, "content", 3.2)
    if chevron:
        glyph(row, "next", w - 26, mid - 7, 14, "faint", 2.2)


def radio(parent, x, y, on, size=18):
    oval(parent, "Radio", x, y, size, size, "accent" if on else "raised", stroke=col("accent" if on else "edge"), strokeWeight=1, strokeAlign="inside")
    if on:
        oval(parent, "Dot", x + size * .31, y + size * .31, size * .38, size * .38, "on accent")


def tick(parent, x, y, on, size=16):
    frame(parent, "Check box", x, y, size, size, "accent" if on else "raised", 5, None if on else "edge")
    if on:
        glyph(parent, "check", x + 2, y + 2, size - 4, "on accent", 3)


def switch(parent, x, y, on=True):
    t = frame(parent, "Switch", x, y, 36, 18, "accent" if on else "fill", 9)
    frame(t, "Knob", 14 if on else 2, 2, 20, 14, "#ffffff", 7, effects=[{"type": "dropShadow", "offset": [0, 1], "radius": 3, "color": "#00000040"}])


def caution(parent, x, y, size=20):
    k = size / 24
    t = frame(parent, "Caution", x, y, size, size)
    add(t, {"type": "vector", "name": "Triangle", "x": 0, "y": 0, "path": scale("M10.300 3.600C11 2.300 13 2.300 13.700 3.600L22 18.700C22.700 20 21.800 21.500 20.300 21.500H3.700C2.200 21.500 1.300 20 2 18.700Z", k), "props": {"fill": "#f08a00"}})
    add(t, {"type": "vector", "name": "Mark", "x": 0, "y": 0, "path": scale("M12 8.300V13.700", k), "props": {"fill": None, "stroke": "#ffffff", "strokeWeight": 2.200 * k, "strokeCap": "round"}})
    oval(t, "Dot", 10.700 * k, 16.200 * k, 2.600 * k, 2.600 * k, "#ffffff")


def note(parent, x, y, w, h, icon, title, body_text):
    n = frame(parent, "Note", x, y, w, h, "group", 12)
    caution(n, 14, 12) if icon == "caution" else glyph(n, icon, 14, 12, 20, "accent text", 1.8)
    text(n, title, 44, 13, 13, 600, width=w - 58)
    text(n, body_text, 44, 34, 12, 400, "soft", width=w - 60, lh=17)
    return n


def meter(parent, x, y, w, part, h=6):
    m = frame(parent, "Progress", x, y, w, h, "fill", h / 2, clip=True)
    frame(m, "Done", 0, 0, w * part, h, "accent", h / 2)


def heading(body, x, y, w, title, sentence, lh=19):
    text(body, title, x, y, 24, 700, width=w)
    text(body, sentence, x, y + 35, 13, 400, "soft", width=w, lh=lh)


SX, SY, SW = PAD, BAR + PAD, 336            # stage column
SH = WH - FOOT - SY - 20
LX, LW = SX + SW + 28, CW - SX - SW - 28 - PAD  # list column

PARTS = [("cpu", "Processor", "Intel Core i5-10400", "Works", "good"), ("gpu", "Graphics", "AMD Radeon RX 6600", "Works", "good"), ("drive", "Drives", "WD Blue SN570 and Crucial MX500", "Works", "good"),
         ("sound", "Sound", "Realtek ALC897", "Works, driver included", "good"), ("cable", "Network cable", "Realtek Gigabit", "Works", "good"), ("wifi", "Wi-Fi", "Intel AX200", "After installing", "care")]


def part_list(body, found=6, mark=None, change=None, row_h=48):
    rows = group(body, LX, SY + 92, LW, 6, row_h, "Parts", plain=() if mark is None else (mark, mark + 1))
    for i, (r, (icon, title, model, answer, kind)) in enumerate(zip(rows, PARTS)):
        if mark == i:
            frame(r, "Selected", 4, 4, LW - 8, row_h - 8, "accent wash", 8)
        if change and i in change:
            model, answer, kind = change[i]
        known, now = i < found, i == found
        tile(r, icon, 12, 10)
        text(r, title, 52, 8, 13, 600 if known or now else 500, "text" if known or now else "soft")
        text(r, model if known else "Checking" if now else "Waiting", 52, 25, 11, 400, "soft")
        if known:
            state(r, LW, answer, kind, mid=row_h / 2)
        elif now:
            busy(r, LW - 30, 16, 16)
    return rows


def busy(parent, x, y, s):
    h, e = s / 2, 1.250
    oval(parent, "Working", x, y, s, s, None, stroke=col("fill"), strokeWeight=2.5, strokeAlign="inside")
    add(parent, {"type": "vector", "name": "Working", "x": x, "y": y, "path": f"M{h} {e}C{h + (h - e) * .5523} {e} {s - e} {h - (h - e) * .5523} {s - e} {h}", "props": {"fill": None, "stroke": col("accent"), "strokeWeight": 2.5, "strokeCap": "round"}})


NOTE_Y, NOTE_H = SY + 92 + 288 + 12, 108  # the note under the parts list, level with the picture


# ------------------------------------------------------------------ 1 Welcome: a single panel, no sidebar
s = S["1 Welcome"] = desktop("1 Welcome", 0, 0)
w = shell(s, 210, 106, 860, 580)
frame(w, "Panel", 0, 0, 860, 580, "content")
st = frame(w, "Preview", 0, 0, 320, 580, None, fills=grad(("#f3f4f6", "#dcdfe4")), clip=True)
studio(st)
tower(add, st, 28, 145, .60)
line(w, 320, 0, 1, 580)
lights(w)
text(w, "Set up macOS on this PC", 364, 62, 26, 700, width=450)
text(w, "Hackbook checks your hardware, prepares the startup files and makes a USB stick to install from.", 364, 100, 13, 400, "soft", width=440, lh=20)
for i, (icon, t, d) in enumerate((("eye", "Checking changes nothing", "Hackbook only reads what is inside this PC."), ("usb", "Have a USB stick and a network cable", "A stick of 4 GB to 256 GB. Hackbook asks before erasing it."),
                                  ("shield", "Back up your files first", "Copy anything important to another drive or to the cloud."), ("drive", "Use a separate drive for macOS if you can", "Windows stays as it is, and you have an easy way back."))):
    glyph(w, icon, 364, 172 + i * 58, 24, "accent text", 1.6)
    text(w, t, 404, 168 + i * 58, 13, 600)
    text(w, d, 404, 187 + i * 58, 12, 400, "soft")
line(w, 364, 414, 452)
text(w, "Apple's licence allows macOS only on Apple computers, so going ahead is your decision. Hackbook is not connected to Apple.", 364, 430, 12, 400, "soft", width=440, lh=17)
B["1 Welcome"] = buttons(w, 816, 516, (("Open a Report...", "Secondary"), ("Check This PC", "Primary")))

# ------------------------------------------------------------------ 2 Checking
b = window("2 Checking", 1, 0, 0, "Check", "Looking at your hardware", "Nothing on this PC is changed.", back=False)
stage(b, SX, SY, SW, SH, .70, lit=("cpu", "ram", "gpu", "drive", "drive2", "sound"), mark="cable")
heading(b, LX, SY + 4, LW, "Checking this PC", "This takes a few seconds.")
meter(b, LX, SY + 72, LW, 4 / 6)
part_list(b, found=4)
foot(b, ("Cancel", "Secondary"), ("Continue", "Unavailable"))


# ------------------------------------------------------------------ 3 Results
def result(name, column, row, dark=False, pick=5):
    b = window(name, column, row, 0, "Check", "Finished just now", "6 parts checked", done=1, dark=dark, tools=("again", "share"))
    stage(b, SX, SY, SW, SH, .70, mark=PARTS[pick][0], dark=dark)
    heading(b, LX, SY + 4, LW, "This PC can run macOS", "Five parts work fully. Wi-Fi has limits. Select a part to read more.")
    rows = part_list(b, mark=pick)
    note(b, LX, NOTE_Y, LW, NOTE_H, "about", *{5: ("You need a network cable to install", "With macOS Sequoia, Wi-Fi does not work while macOS installs. Afterwards you connect with a small free app called HeliPort. AirDrop does not work with this card."),
                                               1: ("Connect your screen to this card", "This card works fully. Plug the screen into the graphics card, not into the socket on the motherboard.")}[pick])
    return foot(b, ("Back", "Secondary"), ("Continue", "Primary")), rows


B["3 Result"], ROWS = result("3 Result", 2, 0)

b = window("3b One change later", 3, 0, 0, "Check", "Finished just now", "6 parts checked, 1 change to make later", done=1, tools=("again", "share"))
stage(b, SX, SY, SW, SH, .70, mark=("drive", "drive2"), accent="#ff9f0a")
heading(b, LX, SY + 4, LW, "This PC can run macOS after one change", "You make the change later. Hackbook shows you how.")
part_list(b, mark=2, change={2: ("WD Blue SN570 and Crucial MX500", "Change later", "care")})
note(b, LX, NOTE_Y, LW, NOTE_H, "caution", "Back up your files first", "macOS can't see your drives with their current setting, called RAID. Changing it can stop Windows from starting until you change it back. Hackbook makes the USB stick first, and the guide covers both directions.")
B["3b One change later"] = foot(b, ("Back", "Secondary"), ("Continue", "Primary"))

b = window("3c Not supported", 4, 0, 0, "Check", "Finished just now", "Nothing on this PC was changed.", done=0, specs="Core i5, GeForce RTX 3060", tools=("again", "share"))
stage(b, SX, SY, SW, SH, .70, mark="gpu", accent="#ff453a")
heading(b, LX, SY + 4, LW, "macOS can't use this graphics card", "It is the only part that stops this PC.")
part_list(b, mark=1, change={0: ("Intel Core i5-10400F", "Works", "good"), 1: ("NVIDIA GeForce RTX 3060", "No macOS driver", "bad")})
note(b, LX, NOTE_Y, LW, NOTE_H, "about", "A different card would fix this", "There is no macOS driver for this card, and this processor has no graphics of its own. A supported card, such as the AMD Radeon RX 6600, works. After changing it, check again.")
B["3c Not supported"] = foot(b, ("Save Report...", "Secondary"), ("Check Again", "Primary"))

B["3d Result, dark"], _ = result("3d Result, dark", 5, 0, dark=True, pick=1)


# ------------------------------------------------------------------ 4 Before you go on
def consent(name, column, row, agreed):
    b = window(name, column, row, 1, "Before You Go On", "Home PC", "Nothing has been downloaded yet.", done=1)
    heading(b, PAD, SY + 4, CW - 48, "Four things to know first", "Take a minute to read these. You can stop at any point before the USB stick is made.")
    full = CW - 2 * PAD
    rows = group(b, PAD, SY + 82, full, 4, 68, "What to know")
    for r, (icon, t, d) in zip(rows, (("about", "It may not work", "PCs are not made for macOS. Most steps can be undone, but nobody can promise a result."), ("shield", "Files can be lost", "Back up everything you care about. Picking the wrong drive later would erase it."),
                                      ("doc", "Apple's licence", "Apple allows macOS only on Apple computers. Going ahead is your decision."), ("clock", "There is an end date", "macOS Tahoe is the last version for PCs with Intel or AMD processors. Later versions will not run."))):
        glyph(r, icon, 18, 21, 26, "accent text", 1.6)
        text(r, t, 62, 16, 13, 600)
        text(r, d, 62, 35, 12, 400, "soft")
    r = group(b, PAD, SY + 370, full, 1, 48, "Agree")[0]
    tick(r, 18, 16, agreed)
    text(r, "I understand, and I want to continue", 46, 16, 13, 500)
    return foot(b, ("Back", "Secondary"), ("Continue", "Primary" if agreed else "Unavailable")), r


B["4 Before you go on"], AGREE = consent("4 Before you go on", 0, 1, False)
B["4b Agreed"], _ = consent("4b Agreed", 1, 1, True)

# ------------------------------------------------------------------ 5 Choose macOS
VERSIONS = [("sequoia", "Sequoia", "macOS 15", "Recommended", "text"), ("sonoma", "Sonoma", "macOS 14", "Works on this PC", "soft"), ("ventura", "Ventura", "macOS 13", "No security updates", "care"),
            ("monterey", "Monterey", "macOS 12", "No security updates", "care"), ("tahoe", "Tahoe", "macOS 26", "Experimental\nNo built-in sound", "care")]
TOO_OLD = [("big-sur", "Big Sur", "macOS 11"), ("catalina", "Catalina", "macOS 10.15"), ("mojave", "Mojave", "macOS 10.14"), ("high-sierra", "High Sierra", "macOS 10.13")]


def badge(parent, art, n, x, y, d, ring=3, lettering=True):
    """The real macOS release image in a round white ring."""
    out = frame(parent, f"{n} image", x, y, d, d, "#ffffff", d / 2, effects=[{"type": "dropShadow", "offset": [0, 2], "radius": 8, "color": "#00000033"}])
    size = d - 2 * ring
    pic = frame(out, "Picture", ring, ring, size, size, None, size / 2, clip=True)
    run("image.place", path=str(ROOT / "design/versions" / f"{art}.webp"), parent=pic, x=0, y=0, width=size, height=size, name=f"macOS {n}")
    if lettering:
        glow = [{"type": "dropShadow", "offset": [0, 1], "radius": 5, "color": "#00000066"}]
        text(pic, "macOS", 0, size * .31, 10, 500, "#ffffff", width=size, align="center", effects=glow)
        text(pic, n, 0, size * .42, 19, 600, "#ffffff", width=size, align="center", effects=glow)
    return out


def choose(name, column, row, dark=False):
    b = window(name, column, row, 1, "Choose macOS", "Home PC", "You will pick Crucial MX500 again in Apple's installer.", done=1, dark=dark)
    heading(b, PAD, SY + 4, CW - 48, "Choose a version", "Not sure? Keep Sequoia. It is the best match for this PC.")
    full, gap = CW - 2 * PAD, 12
    cw = (full - 4 * gap) / 5
    for i, (art, n, num, tag, c) in enumerate(VERSIONS):
        on = i == 0
        card = frame(b, f"Version: {n}", PAD + i * (cw + gap), SY + 76, cw, 184, "group", 12, "accent" if on else None, strokeWeight=2)
        badge(card, art, n, (cw - 104) / 2, 14, 104)
        text(card, num, 14, 128, 13, 700)
        text(card, tag, 14, 147, 12, 500, c, width=cw - 24, lh=16)
        radio(card, cw - 30, 128, on)
    old = frame(b, "Not for this PC", PAD, SY + 272, full, 60, "group", 12)
    text(old, "Too old for your graphics card", 14, 13, 13, 600)
    text(old, "The Radeon RX 6600 needs Monterey or newer.", 14, 32, 12, 400, "soft")
    for i, (art, n, num) in enumerate(TOO_OLD):
        x = full - 4 * 126 + i * 126
        badge(old, art, n, x, 12, 36, 2, lettering=False)
        frame(old, "Muted", x, 12, 36, 36, "group", 18, opacity=.45)
        text(old, n, x + 44, 14, 12, 600, "soft")
        text(old, num, x + 44, 31, 11, 400, "soft")
    y, half = SY + 346, (CW - 2 * PAD - 20) / 2
    rows = group(b, PAD, y, half, 2, 62, "Install on", "Install on")
    for i, (r, (t, d, c)) in enumerate(zip(rows, (("Crucial MX500, 500 GB", "Recommended. Empty, so Windows stays as it is.", "soft"), ("WD Blue SN570, 1 TB", "Erases Windows and all your files.", "care")))):
        radio(r, 14, 22, i == 0)
        glyph(r, "drive", 44, 18, 26, "text" if i == 0 else "soft", 1.5)
        text(r, t, 82, 14, 13, 600)
        text(r, d, 82, 33, 12, 400 if c == "soft" else 500, c)
    rows = group(b, PAD + half + 20, y, half, 4, 31, "What to expect", "With Sequoia on this PC")
    for r, (t, v) in zip(rows, (("Graphics", "Works fully"), ("Sound", "Works"), ("Wi-Fi", "After installing, with HeliPort"), ("AirDrop", "Not available"))):
        text(r, t, 14, 8, 12)
        text(r, v, half - 254, 8, 12, 500, "soft", width=240, align="right")
    return foot(b, ("Back", "Secondary"), ("Continue", "Primary"))


B["5 Choose macOS"] = choose("5 Choose macOS", 2, 1)
B["5b Choose, dark"] = choose("5b Choose, dark", 3, 1, dark=True)


# ------------------------------------------------------------------ 6 Building and 9 Writing share one layout
def stick_render(parent, x, y, k, light):
    """A brushed metal USB stick, seen from the side."""
    g = frame(parent, "USB stick", x, y, 190 * k, 60 * k)
    e = lambda dy, r, c: {"type": "dropShadow", "offset": [0, dy * k], "radius": r * k, "color": c}
    top = {"type": "innerShadow", "offset": [0, 1 * k], "radius": .8 * k, "color": "#ffffffb0"}
    plug = frame(g, "Plug", 0, 15 * k, 46 * k, 30 * k, None, 2 * k, fills=grad(("#f1f3f5", "#b4b9c0", "#8b9099")), effects=[e(4, 8, "#00000040"), top])
    for i in (0, 1):
        frame(plug, "Contact hole", (14 + i * 14) * k, 6 * k, 7 * k, 7 * k, "#33353a", 1 * k)
    a, m, z = ("#c9ccd2", "#8d9199", "#6b6f77") if light else ("#5b5e65", "#3a3c42", "#26282c")
    body_ = frame(g, "Body", 42 * k, 4 * k, 146 * k, 52 * k, None, [6 * k, 16 * k, 16 * k, 6 * k], fills=grad((a, m, z)), effects=[e(8, 16, "#00000059"), top])
    frame(body_, "Groove", 14 * k, 10 * k, 1.500 * k, 32 * k, "#00000040")
    frame(body_, "Loop", 120 * k, 18 * k, 14 * k, 16 * k, "#1a1b1e", 7 * k, effects=[{"type": "innerShadow", "offset": [0, 1], "radius": 2, "color": "#000000"}])
    oval(body_, "Light", 100 * k, 24 * k, 4 * k, 4 * k, "#ffffff", effects=[e(0, 5, "#0a84ff")])


def working(name, column, row, step, title, subtitle, status, head, sentence, part, left, tasks, now, extra, dark=False, stick=False, caption=None):
    b = window(name, column, row, step, title, subtitle, status, done=step, dark=dark, back=False)
    if stick:
        st = frame(b, "Stage", SX, SY, SW, SH, None, 14, clip=True, fills=grad(("#f3f4f6", "#dcdfe4")))
        studio(st)
        stick_render(st, (SW - 266) / 2, SH / 2 - 56, 1.400, True)
    else:
        st = stage(b, SX, SY, SW, SH, .70, dark=dark, mark="gpu", base=-10)
    text(st, caption[0], 0, SH - 54, 13, 600, width=SW, align="center")
    text(st, caption[1], 0, SH - 35, 12, 400, "soft", width=SW, align="center")
    heading(b, LX, SY + 4, LW, head, sentence)
    meter(b, LX, SY + 72, LW, part)
    text(b, f"{round(part * 100)}% complete", LX, SY + 86, 12, 400, "soft")
    text(b, left, LX + LW - 220, SY + 86, 12, 400, "soft", width=220, align="right")
    rows = group(b, LX, SY + 116, LW, len(tasks), 44, "Tasks")
    for i, (r, t) in enumerate(zip(rows, tasks)):
        if i < now:
            oval(r, "Done", 14, 13, 18, 18, "good")
            glyph(r, "check", 17, 16, 12, "content", 3)
        elif i == now:
            busy(r, 14, 13, 18)
        else:
            oval(r, "Waiting", 14, 13, 18, 18, None, stroke=col("edge"), strokeWeight=1.5, strokeAlign="inside")
        text(r, t, 44, 14, 13, 600 if i == now else 400, "text" if i <= now else "soft")
        text(r, "Done" if i < now else "Working" if i == now else "", LW - 194, 15, 12, 400, "soft", width=180, align="right")
    y = SY + 116 + 44 * len(tasks) + 14
    note(b, LX, y, LW, 86, *extra)
    return foot(b, ("Stop", "Secondary"), ("Continue", "Unavailable"))


BUILD = dict(step=2, title="Build", subtitle="macOS Sequoia for Home PC", status="You can keep using this PC.", head="Building your startup files", sentence="These tell macOS how to work with your hardware.", part=.64, left="About 3 minutes left",
             tasks=["Download OpenCore", "Download drivers for your parts", "Download the macOS installer from Apple", "Write the settings", "Check every file"], now=3, caption=("Setting up graphics", "AMD Radeon RX 6600"),
             extra=("lock", "Everything stays in one folder", "Windows and your own files are not touched. You can delete the folder at any time. No USB stick is needed yet."))
working("6 Building", 4, 1, **BUILD)
working("6b Building, dark", 5, 1, dark=True, **BUILD)


# ------------------------------------------------------------------ 7 USB stick, and 8 the confirmations
def usb(name, column, row, pick):
    b = window(name, column, row, 3, "USB Stick", "macOS Sequoia for Home PC", "Only USB sticks are shown, never the drives inside this PC.", done=3)
    heading(b, PAD, SY + 4, CW - 48, "Choose a USB stick", "Everything on the stick you choose is replaced.")
    half = (CW - 2 * PAD - 20) / 2
    cards = []
    for i, (n, d, tag, c) in enumerate((("Kingston DataTraveler", "64 GB, drive F:", "Recommended. This stick is empty.", "soft"), ("SanDisk Ultra", "32 GB, drive E:", "Has 214 files. All of them will be erased.", "care"))):
        on = i == pick
        card = frame(b, f"USB: {n}", PAD + i * (half + 20), SY + 76, half, 250, "group", 12, "accent" if on else None, strokeWeight=2, clip=True)
        pic = frame(card, "Stage", 8, 8, half - 16, 158, None, 8, fills=grad(("#f3f4f6", "#dcdfe4")))
        studio(pic)
        stick_render(pic, (half - 16 - 209) / 2, 46, 1.100, i == 0)
        text(card, n, 16, 178, 14, 700)
        text(card, d, 16, 199, 12, 400, "soft")
        text(card, tag, 16, 219, 12, 500, c)
        radio(card, half - 36, 180, on)
        cards.append(card)
    full = CW - 2 * PAD
    rows = group(b, PAD, SY + 346, full, 2, 56, "Good to know")
    for r, (icon, t, d) in zip(rows, (("shield", "Every file is checked after writing", "Hackbook reads the whole stick back, and adds the install guide."), ("again", "Don't see your stick?", "Unplug it, wait a moment and plug it in again."))):
        glyph(r, icon, 16, 17, 22, "accent text", 1.7)
        text(r, t, 54, 11, 13, 600)
        text(r, d, 54, 30, 12, 400, "soft")
    return cards, foot(b, ("Back", "Secondary"), ("Make USB Stick...", "Primary"))


def alert(name, h, title, sentence, light):
    s = S[name]
    frame(s, "Dimmed window", WX, WY, WW, WH, "#00000047", R)
    a = frame(s, "Alert", WX + (WW - 420) / 2, WY + (WH - h) / 2 - 20, 420, h, "raised", 16, effects=[{"type": "dropShadow", "offset": [0, 20], "radius": 56, "color": "#00000080"}])
    stick_render(a, 24, 26, .50, light)
    text(a, title, 24, 74, 16, 700, width=372)
    text(a, sentence, 24, 100, 13, 400, "soft", width=372, lh=19)
    return a


CARDS, B["7 USB stick"] = usb("7 USB stick", 0, 2, 0)
usb("8 Confirm, empty stick", 1, 2, 0)
a = alert("8 Confirm, empty stick", 226, "Use \u201cKingston DataTraveler\u201d?", "This 64 GB stick (drive F:) is empty. Hackbook will format it. The drives inside this PC are not changed.", True)
B["8 Confirm, empty stick"] = buttons(a, 396, 170, (("Cancel", "Secondary"), ("Make USB Stick", "Primary")))
for name, column, typed in (("8b Confirm, stick with files", 2, False), ("8c Confirm, ready to erase", 3, True)):
    usb(name, column, 2, 1)
    a = alert(name, 336, "Erase \u201cSanDisk Ultra\u201d?", "All 214 files on this 32 GB stick (drive E:) will be deleted, such as Holiday.jpg, Invoice.pdf and Thesis.docx. This cannot be undone. The drives inside this PC are not changed.", False)
    text(a, "Type ERASE to confirm", 24, 192, 12, 600)
    field = frame(a, "Text field", 24, 214, 372, 30, "content", 7, "accent" if typed else "edge", strokeWeight=2 if typed else 1)
    text(field, "ERASE", 10, 7, 13, 500) if typed else line(field, 10, 7, 1, 16, "text")
    B[name] = buttons(a, 396, 280, (("Erase Stick", "Destructive" if typed else "Unavailable"), ("Cancel", "Primary"))) | {"field": field}

# ------------------------------------------------------------------ 9 Writing
working("9 Writing", 4, 2, 3, "USB Stick", "macOS Sequoia for Home PC", "Keep the stick plugged in and the PC awake.", "Making the USB stick", "You can use other programs while this runs.", .42, "About 4 minutes left",
        ["Erase the stick", "Copy the macOS installer", "Copy your startup files and guide", "Read everything back to check"], 1, stick=True, caption=("Kingston DataTraveler", "64 GB, drive F:"),
        extra=("cable", "You need internet to install", "The stick starts the installation. The full macOS is downloaded from Apple while it installs, so keep the network cable connected."))


# ------------------------------------------------------------------ 10 Windows key
def key(name, column, row, chosen):
    b = window(name, column, row, 4, "Install", "Your USB stick is ready", "Hackbook never asks for the key itself.", done=4)
    heading(b, PAD, SY + 4, CW - 48, "Make sure you can get back into Windows", "Windows may ask for a recovery key after the next steps. Without it you can't open your files.")
    full = CW - 2 * PAD
    rows = group(b, PAD, SY + 82, full, 2, 68, "Windows key")
    for i, (r, (t, d)) in enumerate(zip(rows, (("I have saved my key", "It has 48 numbers. Keep it on paper or on your phone, not only on this PC."), ("Encryption is off on this PC", "In Windows, search for BitLocker or Device encryption. If it says Off, you don't need a key.")))):
        radio(r, 18, 25, chosen and i == 0)
        text(r, t, 54, 16, 13, 600)
        text(r, d, 54, 35, 12, 400, "soft")
    n = note(b, PAD, SY + 236, full, 80, "lock", "Where to find the key", "Sign in at account.microsoft.com/devices/recoverykey with the account you use for Windows.\nA work or school PC may need help from its IT team.")
    return foot(b, ("Back", "Secondary"), ("Continue", "Primary" if chosen else "Unavailable")), rows


B["10 Windows key"], KEYS = key("10 Windows key", 5, 2, False)
B["10b Key saved"], _ = key("10b Key saved", 0, 3, True)

# ------------------------------------------------------------------ 11 to 13 Install: three pages under one step
import random
TABS = ("1  Settings", "2  Install", "3  Afterwards")
left = 548
px, pw = PAD + left + 20, CW - 2 * PAD - left - 20
IY = SY + 116


def install(name, column, row, tab, title, sentence, status):
    b = window(name, column, row, 4, "Install", "Your USB stick is ready", status, done=4, tools=("share", "print"))
    heading(b, PAD, SY + 4, CW - 48, title, sentence)
    seg = frame(b, "Pages", PAD, SY + 70, 372, 30, "fill", 15)
    pages_ = []
    for i, t in enumerate(TABS):
        c = add(seg, {"type": "frame", "name": f"Page: {t}", "x": 2 + i * 123, "y": 2, "width": 122, "height": 26, "props": {"fill": col("raised") if i == tab else None, "cornerRadius": 13, "layout": "horizontal", "mainAlign": "center", "crossAlign": "center",
                      "effects": [{"type": "dropShadow", "offset": [0, 1], "radius": 3, "color": "#00000030"}] if i == tab else []}})
        text(c, t, 0, 0, 12, 600 if i == tab else 500, "text" if i == tab else "soft")
        pages_.append(c)
    return b, pages_


def numbered(b, y, items, row_h, start=1, title=None):
    rows = group(b, PAD, y, left, len(items), row_h, title or "Steps", title)
    for i, (r, item) in enumerate(zip(rows, items)):
        t, d, v = (*item, None)[:3]
        n = add(r, {"type": "frame", "name": "Number", "x": 14, "y": (row_h - 24) / 2, "width": 24, "height": 24, "props": {"fill": col("tile"), "cornerRadius": 12, "layout": "horizontal", "mainAlign": "center", "crossAlign": "center"}})
        text(n, str(start + i), 0, 0, 12, 600)
        text(r, t, 52, row_h / 2 - 18, 13, 600)
        text(r, d, 52, row_h / 2 + 1, 12, 400, "soft")
        if v:
            text(r, v, left - 134, row_h / 2 - 8, 13, 600, "text", width=120, align="right")


def guide_card(b, y, h):
    p = frame(b, "Guide", px, y, pw, h, "group", 12)
    text(p, "Open the guide on your phone", 16, 16, 13, 600)
    text(p, "This window closes when the PC restarts.", 16, 35, 12, 400, "soft", width=pw - 32, lh=17)
    q = frame(p, "Sample code", (pw - 148) / 2, 70, 148, 148, "#ffffff", 12, "hair")
    rnd, n, c = random.Random(27), 21, 6
    corner = lambda i, j: (i < 8 and j < 8) or (i > 12 and j < 8) or (i < 8 and j > 12)
    for j in range(n):  # a stand-in pattern, not a working code
        i = 0
        while i < n:
            if not corner(i, j) and rnd.random() < .48:
                size = 1
                while i + size < n and not corner(i + size, j) and rnd.random() < .45:
                    size += 1
                add(q, {"type": "rectangle", "name": "m", "x": 11 + i * c, "y": 11 + j * c, "width": c * size, "height": c, "props": {"fill": "#1d1d1f"}})
                i += size
            i += 1
    for i, j in ((0, 0), (14, 0), (0, 14)):
        frame(q, "Finder", 11 + i * c, 11 + j * c, 42, 42, None, 8, "#1d1d1f", strokeWeight=6)
        frame(q, "Finder eye", 11 + (i + 2) * c, 11 + (j + 2) * c, 18, 18, "#1d1d1f", 4)
    buttons(p, pw / 2 + 72, h - 48, (("Print the Guide...", "Secondary"),))


P = {}
b, P[0] = install("11 Settings", 1, 3, 0, "Change these settings in the BIOS", "The BIOS is your PC's own settings screen. Hackbook can restart into it for you.", "Take a photo of each setting before you change it.")
numbered(b, IY, (("Secure Boot", "Lets the PC start from your stick", "Set to Off"), ("CSM or Legacy mode", "Uses the modern way of starting up", "Set to Off")), 56, title="Must change")
numbered(b, IY + 152, (("Above 4G Decoding", "Gives your graphics card the room it needs", "Set to On"),), 56, 3, "Change if you see it")
note(b, PAD, IY + 248, left, 80, "about", "If the BIOS does not open by itself", "Tap Delete as soon as the screen goes dark. This is the usual key for your MSI board. When you are done, save and exit with F10.")
guide_card(b, IY, 282)
B["11 Settings"] = foot(b, ("Back", "Secondary"), ("Continue", "Primary"))

b, P[1] = install("12 Install macOS", 2, 3, 1, "Install macOS", "Read this now. The same steps are in the guide on your phone.", "Allow an hour or more. The screen can stay dark for a while.")
numbered(b, IY, (("Connect the network cable", "Leave the USB stick plugged in the whole time."), ("Turn on the PC and tap F11", "Choose your USB stick from the list, then the macOS installer."), ("Open Disk Utility and erase Crucial MX500", "Only this one. Give it the name macOS."),
                 ("Choose Reinstall macOS Sequoia", "Pick the drive you just named macOS."), ("Let the PC restart a few times", "This is normal. It continues by itself.")), 66)
n = frame(b, "Erase only this drive", px, IY, pw, 172, "group", 12)
caution(n, 14, 13)
text(n, "Erase only this drive", 44, 14, 13, 600)
text(n, "Crucial MX500, 500 GB", 44, 38, 13, 600, "text")
text(n, "Do not erase", 44, 76, 12, 400, "soft")
text(n, "WD Blue SN570, 1 TB", 44, 94, 13, 600, "text")
text(n, "It holds Windows and your files.", 44, 113, 12, 400, "soft")
line(n, 44, 66, pw - 58)
note(b, px, IY + 186, pw, 144, "again", "If something goes wrong", "Shut down, remove the stick and change the settings back. Windows should start as before. If it asks for a key, type your recovery key.")
B["12 Install macOS"] = foot(b, ("Back", "Secondary"), ("Continue", "Primary"))

b, P[2] = install("13 Afterwards", 3, 3, 2, "After macOS is installed", "Four things to remember once you see the desktop.", "Save your work before you restart.")
numbered(b, IY, (("Keep the USB stick in this PC", "macOS needs it every time it starts."), ("Connect to Wi-Fi with HeliPort", "The guide shows where to get this small free app."), ("Stay on Sequoia for now", "Skip the upgrade to Tahoe when macOS offers it."),
                 ("Going back to Windows", "Restart, tap F11 and choose Windows from the list.")), 66)
guide_card(b, IY, 282)
B["13 Afterwards"] = foot(b, ("Back", "Secondary"), ("Restart into the BIOS...", "Primary"))


# ------------------------------------------------------------------ prototype
def link(node, dest, trigger="onClick", **extra):
    run("proto.interaction.add", id=node, trigger={"type": trigger, **extra}, action={"type": "navigate", "dest": S[dest]}, transition={"type": "smartAnimate"}, durationMs=320, easing="easeOut")


for a_, label, b_ in (("1 Welcome", "Check This PC", "2 Checking"), ("3 Result", "Continue", "4 Before you go on"), ("3 Result", "Back", "1 Welcome"), ("3b One change later", "Continue", "4 Before you go on"), ("3b One change later", "Back", "3 Result"),
                      ("3c Not supported", "Check Again", "2 Checking"), ("3d Result, dark", "Continue", "5b Choose, dark"), ("3d Result, dark", "Back", "3 Result"), ("4 Before you go on", "Back", "3 Result"), ("4b Agreed", "Back", "3 Result"), ("4b Agreed", "Continue", "5 Choose macOS"),
                      ("5 Choose macOS", "Continue", "6 Building"), ("5 Choose macOS", "Back", "4b Agreed"), ("5b Choose, dark", "Continue", "6b Building, dark"), ("5b Choose, dark", "Back", "3d Result, dark"), ("7 USB stick", "Back", "5 Choose macOS"),
                      ("7 USB stick", "Make USB Stick...", "8 Confirm, empty stick"), ("8 Confirm, empty stick", "Cancel", "7 USB stick"), ("8 Confirm, empty stick", "Make USB Stick", "9 Writing"), ("8b Confirm, stick with files", "Cancel", "7 USB stick"), ("8b Confirm, stick with files", "field", "8c Confirm, ready to erase"),
                      ("8c Confirm, ready to erase", "Cancel", "7 USB stick"), ("8c Confirm, ready to erase", "Erase Stick", "9 Writing"), ("10 Windows key", "Back", "7 USB stick"), ("10b Key saved", "Back", "7 USB stick"), ("10b Key saved", "Continue", "11 Settings"), ("11 Settings", "Back", "10b Key saved"),
                      ("11 Settings", "Continue", "12 Install macOS"), ("12 Install macOS", "Back", "11 Settings"), ("12 Install macOS", "Continue", "13 Afterwards"), ("13 Afterwards", "Back", "12 Install macOS"), ("13 Afterwards", "Restart into the BIOS...", "1 Welcome")):
    link(B[a_][label], b_)
link(S["2 Checking"], "3 Result", "afterDelay", ms=2200)
for name in ("6 Building", "6b Building, dark"):
    link(S[name], "7 USB stick", "afterDelay", ms=2600)
link(S["9 Writing"], "10 Windows key", "afterDelay", ms=2600)
for node, dest in ((ROWS[1], "3d Result, dark"), (ROWS[2], "3b One change later"), (ROWS[0], "3c Not supported"), (AGREE, "4b Agreed"), (CARDS[1], "8b Confirm, stick with files"), (KEYS[0], "10b Key saved"), (KEYS[1], "10b Key saved")):
    link(node, dest)
INSTALL = ("11 Settings", "12 Install macOS", "13 Afterwards")
for here, tabs in P.items():
    for there, node in enumerate(tabs):
        if there != here:
            link(node, INSTALL[there])
run("proto.settings", device="Custom size", width=DW, height=DH, background="#1c222c")
run("select.none")
f.tool("save_file", path=str(OUT))
print("saved", OUT, len(S), "screens")
f.close()
