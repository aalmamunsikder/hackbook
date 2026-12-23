"""A slim dark laptop from straight above, with its bottom cover off.

The sister of tower() in ../mac_art.py: same 440 x 480 stage, same graphite, same light from the top left,
same `lit`, `mark` and `layer`. The hinge is at the top, the battery at the bottom.
"""
import math
import re

ACCENT = "#0a84ff"
LOW = 22          # the laptop is drawn around y 230 and then moved down to the middle of the sheet
PLACE = {  # part: x, y, w, h, corner radius, before LOW
    "cpu": (26, 97, 204, 107, 8), "gpu": (238, 108, 176, 88, 6), "ram": (102, 214, 104, 56, 3),
    "drive": (218, 214, 122, 23, 3), "drive2": (218, 247, 122, 23, 3), "cable": (17, 218, 26, 26, 3), "wifi": (58, 214, 32, 46, 3),
    "sound": (26, 281, 42, 94, 8), "sound2": (372, 281, 42, 94, 8), "battery": (78, 281, 284, 94, 7),
}
AREA = {key: (x, y + LOW, w, h, r) for key, (x, y, w, h, r) in PLACE.items()}     # on the stage, as in mac_art.py
# fan: part, centre before LOW, radius of the opening, blades. export.py draws the turning layer from the same numbers.
FANS = (("cpu", 74, 161, 37.5, 25),)
HUB = 14
DIM = {"battery": .5}         # it covers a third of the picture, so it never goes as dark as the rest


def blades(r, n, turn=0.0):
    """Thin, swept blades of a laptop blower around 0,0."""
    at = lambda q, t: f"{q * math.cos(t):.2f} {q * math.sin(t):.2f}"
    a, b, w, out = HUB + .5, r - 2.2, .085, ""
    for i in range(n):
        t = turn + math.tau * i / n
        out += f"M{at(a, t)}Q{at((a + b) / 2, t + .05)} {at(b, t + .42)}L{at(b, t + .42 + w)}Q{at((a + b) / 2, t + .05 + w * 1.5)} {at(a, t + w * 1.6)}Z"
    return out


def moved(path, dx, dy):
    """Shifts a path of M L Q C Z commands."""
    n = iter(range(10 ** 6))
    return re.sub(r"-?\d+\.?\d*", lambda m: f"{float(m.group()) + (dy if next(n) % 2 else dx):.2f}", path)


def scale(path, k):
    return re.sub(r"-?\d*\.?\d+", lambda m: f"{float(m.group()) * k:.3f}", path)


def laptop(add, parent, x, y, k, lit=None, mark=None, accent=ACCENT, shadow=True, glow=1.0, name="Laptop render", layer=None):
    """`layer` splits the picture for the app: "body" leaves out the fan blades and glass, "glass" is the glass alone."""
    s = add(parent, {"type": "frame", "name": name, "x": x, "y": y, "width": 440 * k, "height": 480 * k, "props": {"fill": None, "clip": False}})
    s = add(s, {"type": "frame", "name": "Laptop", "x": 0, "y": LOW * k, "width": 440 * k, "height": 480 * k, "props": {"fill": None, "clip": False}})

    def grad(stops, a=(.5, 0), b=(.5, 1), kind="linearGradient"):
        return [{"type": kind, "stops": list(stops), "from": list(a), "to": list(b)}]

    def finish(p, fills, effects, stroke, width):
        p["fills" if isinstance(fills, list) else "fill"] = fills
        if effects:
            p["effects"] = effects
        if stroke:
            p |= {"stroke": stroke, "strokeWeight": max(width * k, .4)}
        return p

    def pane(to, label, px, py, w, h, r, fills, effects=None, stroke=None, width=1, **props):
        p = {"cornerRadius": [n * k for n in r] if isinstance(r, (list, tuple)) else r * k, "clip": False, **props}
        if stroke:
            p["strokeAlign"] = "inside"
        return add(to, {"type": "frame", "name": label, "x": px * k, "y": py * k, "width": max(w * k, .4), "height": max(h * k, .4), "props": finish(p, fills, effects, stroke, width)})

    def oval(to, label, cx, cy, rx, ry, fills, effects=None, stroke=None, width=1, **props):
        p = {"strokeAlign": "inside", **props} if stroke else {**props}
        return add(to, {"type": "ellipse", "name": label, "x": (cx - rx) * k, "y": (cy - ry) * k, "width": 2 * rx * k, "height": 2 * ry * k, "props": finish(p, fills, effects, stroke, width)})

    def shape(to, label, path, fills=None, stroke=None, width=1.0, effects=None, cap="round", **props):
        p = {"strokeCap": cap, "strokeJoin": "round", **props} if stroke else {**props}
        return add(to, {"type": "vector", "name": label, "x": 0, "y": 0, "path": scale(path, k), "props": finish(p, fills, effects, stroke, width)})

    drop = lambda dy, r, c: {"type": "dropShadow", "offset": [0, dy * k], "radius": r * k, "color": c}
    inner = lambda dx, dy, r, c: {"type": "innerShadow", "offset": [dx * k, dy * k], "radius": r * k, "color": c}
    blur = lambda r: [{"type": "layerBlur", "radius": r * k}]
    lip = inner(0, .8, .5, "#ffffff50")
    D = ((0, 0), (1, 1))        # light falls from the top left
    SCREW = ("#a5a9b1", "#4a4d53")

    def cover_glass():
        glass = pane(s, "Glass cover", 14, 87, 412, 299, 11, "#ffffff08", [inner(0, 1, .8, "#ffffff66"), inner(0, 0, 10, "#ffffff14")], "#ffffff2b", 1, clip=True)
        shape(glass, "Studio reflection", "M0 0H176L56 299H0Z", grad(("#ffffff24", "#ffffff05")))
        shape(glass, "Studio reflection", "M200 0H236L116 299H80Z", grad(("#ffffff16", "#ffffff03")))
        for u, v in ((24, 97), (220, 97), (416, 97), (24, 376), (220, 380), (416, 376)):
            oval(s, "Glass screw", u, v, 3.2, 3.2, grad(SCREW, *D), [drop(.5, 1.5, "#000000a0")])

    if layer == "glass":
        cover_glass()
        return s
    moving = layer != "body"
    if shadow:
        oval(s, "Contact shadow", 220, 397, 205, 9, "#00000078", blur(9))
        oval(s, "Soft shadow", 220, 402, 212, 20, "#00000036", blur(24))

    # the hinge: one dark barrel along the back edge, with a joint at each end
    pane(s, "Hinge", 34, 65, 372, 14, 3.500, grad(("#5d6067", "#303238", "#17181b")), [inner(0, .8, .5, "#ffffff52")])
    for hx in (84, 355):
        pane(s, "Joint", hx, 65.500, 1.200, 9, 0, "#0a0b0cb0")

    # case: the same bead-blasted graphite aluminium as the tower
    pane(s, "Case", 6, 70, 428, 324, 15, grad(("#6a6d73", "#4a4c52", "#36383d"), *D), [inner(0, 1.2, .8, "#ffffff70"), inner(0, -1.5, 2, "#00000070"), inner(1, 0, .8, "#ffffff26")])
    pane(s, "Back edge", 7, 71, 426, 16, [14, 14, 2, 2], grad(("#7b7e85", "#5a5d64", "#4a4c52")), [inner(0, 1, .7, "#ffffff59"), inner(0, -1, .8, "#00000059")])
    for vx in (31, 327):
        for i in range(12):
            pane(s, "Back vent", vx + i * 7, 76, 4, 6.500, 1.500, "#1a1b1ecc")
    room = pane(s, "Interior", 17, 90, 406, 293, 8, grad(("#1f2024", "#141518", "#0d0e10")), [inner(0, 5, 14, "#000000b0")], clip=True)
    ox, oy = 17, 90
    oval(room, "Interior light", 150, 40, 200, 110, "#ffffff" + f"{int(20 * glow):02x}", blur(60))
    # everything inside is drawn in stage coordinates on this sheet
    r = add(room, {"type": "frame", "name": "Parts", "x": -ox * k, "y": -oy * k, "width": 440 * k, "height": 480 * k, "props": {"fill": None, "clip": False}})

    def group(key):
        a = 1.0 if lit is None or key in lit else DIM.get(key, .22)
        return add(r, {"type": "frame", "name": key, "x": 0, "y": 0, "width": 440 * k, "height": 480 * k, "props": {"fill": None, "clip": False, "opacity": a}})

    # mainboard, cut out around the fan and above the battery
    shape(r, "Mainboard", "M130 95H418C420.200 95 422 96.800 422 99V271C422 273.200 420.200 275 418 275H22C19.800 275 18 273.200 18 271V213C18 210.800 19.800 209 22 209H130Z",
          grad(("#2a2c31", "#1d1f23"), *D), "#ffffff14", .8, [drop(3, 8, "#00000090")])
    for i in range(6):
        shape(r, "Trace", f"M{346 + i * 5} 204V{216 + i * 3}L{356 + i * 5} {226 + i * 3}H412", None, "#ffffff0e", .8)

    def screw(to, u, v, q=2.6):
        oval(to, "Screw", u, v, q, q, grad(SCREW, *D), [drop(.4, 1, "#000000a0")])

    PIPE = ((0, "Heat pipe edge", "#1d1e21", 11.500), (0, "Heat pipe", "#5d6067", 10), (-2, "Heat pipe light", "#7b7f87", 4), (-3.400, "Heat pipe light", "#a5a9b1", .900), (3.400, "Heat pipe shade", "#43454b", 2.200))

    def pipe(to, path, shadow=True):
        """A flattened pipe: a dark edge, then light above the middle and shade below it. path(dy) moves the line."""
        for dy, label, tone, w in PIPE:
            shape(to, label, path(dy), None, tone, w, [drop(2, 4, "#00000090")] if shadow and "edge" in label else None, cap="none")

    def chip_plate(to, cx, cy):
        pane(to, "Chip carrier", cx - 27, cy - 27, 54, 54, 2.500, grad(("#33353a", "#202226"), *D), [drop(1, 4, "#00000090"), inner(0, .6, .5, "#ffffff33")])
        pane(to, "Cold plate", cx - 22, cy - 22, 44, 44, 3, grad(("#7b7f87", "#54575e", "#3d3f45"), *D), [drop(2, 5, "#00000090"), inner(0, .9, .6, "#ffffff80")])

    def clamp(to, cx, cy):
        c = pane(to, "Clamp", cx - 12, cy - 17, 24, 34, 2.500, grad(("#8b8f97", "#5f626a", "#4a4d53"), *D), [drop(1.500, 4, "#000000a0"), inner(0, .8, .5, "#ffffff90")])
        for v in (5, 29):
            oval(c, "Rivet", 12, v, 1.800, 1.800, "#26282c", [drop(.5, .5, "#ffffff40")])

    # ---------------------------------------------------------------- cooling: one blower, one pipe over both chips
    LINE = 152          # the two pieces of the pipe meet at x 230, a whole pixel at scale 0.7, so no seam shows
    g = group("cpu")
    fins = pane(g, "Fin stack", 26, 97, 96, 13, 1.500, grad(("#8b8f97", "#55585f")), [drop(1, 3, "#00000080"), inner(0, .8, .5, "#ffffff80")], clip=True)
    for i in range(23):
        pane(fins, "Fin", 3 + i * 4, 1.600, 1.900, 11.400, 0, "#00000080")
    house = pane(g, "Fan housing", 26, 115, 96, 89, 8, grad(("#54575e", "#3a3c42", "#2a2c30"), *D), [drop(3, 7, "#000000a0"), inner(0, .9, .6, "#ffffff50")])
    for u, v in ((89, 82), (7, 82)):
        screw(house, u, v)
    fx, fy = FANS[0][1:3]
    oval(g, "Rim", fx, fy, 41, 41, grad(("#a5a9b1", "#55585f", "#2f3136"), (.1, 0), (.9, 1)), [inner(0, 1, .8, "#ffffff90")])
    oval(g, "Well", fx, fy, 37.500, 37.500, grad(("#121316", "#212327")), [inner(0, 3, 6, "#000000c0")])
    if moving:
        shape(g, "Blades", moved(blades(FANS[0][3], FANS[0][4]), fx, fy), "#464950")
    oval(g, "Hub", fx, fy, HUB, HUB, grad(("#74787f", "#3b3d43"), (.1, 0), (.9, 1)), [inner(0, .8, .6, "#ffffff80"), drop(1, 3, "#00000080")])
    chip_plate(g, 182, LINE)
    pipe(g, lambda d: f"M33 {114 + d}H{118 - d * .4:.2f}C{140 - d * .4:.2f} {114 + d} {130 - d * .4:.2f} {LINE + d} {152 - d * .4:.2f} {LINE + d}H230")
    pane(g, "Pipe end", 28.500, 108.300, 5.500, 11.400, [5, 0, 0, 5], grad(("#84888f", "#5d6067", "#3a3c42")), [inner(0, .8, .5, "#ffffff80"), inner(0, -.6, .4, "#00000080")])
    clamp(g, 182, LINE)

    # graphics: a wide plate like the card in the tower, on the same pipe
    g = group("gpu")
    px, py, pw, ph, pr = PLACE["gpu"]
    plate = pane(g, "Graphics cooler", px, py, pw, ph, pr, grad(("#54575e", "#383a40", "#26282c"), *D), [drop(4, 10, "#000000a8"), inner(0, 1, .6, "#ffffff70")])
    pane(plate, "Upper edge", 0, 0, pw, 6, [pr, pr, 0, 0], grad(("#7d8189", "#4d5057")))
    for i in range(8):
        shape(plate, "Cooling slot", f"M{96 + i * 9} 70L{106 + i * 9} 24", None, "#0000008c", 2.600)
    for u, v in ((8, 80), (168, 80)):
        screw(plate, u, v)
    chip_plate(g, 282, LINE)
    pipe(g, lambda d: f"M230 {LINE + d}H282", False)
    clamp(g, 282, LINE)

    # ---------------------------------------------------------------- the row of cards
    g = group("ram")
    for my in (214, 247):
        pane(g, "Socket", 102, my, 104, 23, 2, grad(("#17181b", "#0e0f11")), [drop(1, 3, "#00000090"), inner(0, .6, .5, "#ffffff2e")])
        stick = pane(g, "Memory", 106, my + 1, 96, 20.500, 1.500, grad(("#6b6f76", "#4a4d53", "#3d3f45"), *D), [drop(1.500, 3, "#00000090"), inner(0, .8, .5, "#ffffff70")])
        for i in range(4):
            pane(stick, "Chip", 5 + i * 22, 4, 20, 11.500, 1, grad(("#1c1d20", "#0c0d0f"), *D), [inner(0, .5, .4, "#ffffff40")])
        pane(stick, "Contacts", 4, 17.600, 88, 1.600, 0, "#a5a9b166")
        for lx in (102, 202):
            pane(g, "Latch", lx, my + 2.500, 4, 18, 1, grad(("#84888f", "#4d5057"), (0, 0), (1, 0)), [inner(0, .7, .4, "#ffffff80")])

    # solid-state drives: one bare, one under a heat spreader, so they read as two
    def card(key):
        cx, cy, w, h, _ = PLACE[key]
        g = group(key)
        pane(g, "Slot", cx, cy + 1, 8, h - 2, 1, grad(("#26282c", "#0e0f11"), (0, 0), (1, 0)), [inner(0, .6, .5, "#ffffff40"), drop(1, 2, "#00000090")])
        c = pane(g, "Solid-state drive", cx + 5, cy, w - 5, h, 2, grad(("#5a5d64", "#404248", "#33353a"), *D), [drop(2, 4, "#00000090"), inner(0, .8, .5, "#ffffff70")])
        screw(c, w - 12, h / 2, 3)
        return c
    c = card("drive")
    for u, w in ((6, 18), (29, 32), (66, 32)):
        pane(c, "Chip", u, 4, w, 15, 1.200, grad(("#1c1d20", "#0c0d0f"), *D), [inner(0, .5, .4, "#ffffff40")])
    c = card("drive2")
    plate = pane(c, "Heat spreader", 6, 3, 92, 17, 1.500, grad(("#8b8f97", "#676b72", "#50535a"), *D), [inner(0, .8, .5, "#ffffff8c"), drop(1, 2, "#00000080")])
    pane(plate, "Label", 6, 5, 34, 3, 1, "#ffffff59")
    pane(plate, "Label", 6, 10, 20, 2.500, 1, "#ffffff33")

    # network socket, against the edge of the case
    g = group("cable")
    jack = pane(g, "Network socket", 17, 218, 26, 26, [1, 3, 3, 1], grad(("#a5a9b1", "#6b6f76", "#54575d"), *D), [drop(1, 4, "#00000090"), inner(0, .8, .5, "#ffffff8c")])
    pane(jack, "Opening", 0, 5, 14, 16, [0, 1.500, 1.500, 0], grad(("#0b0c0e", "#1d1e22"), (0, 0), (1, 0)))
    for i in range(4):
        pane(jack, "Contact", 6, 7.500 + i * 3.200, 6, 1.200, .4, "#c9ccd2a0")
    for py in (218, 246):
        pane(r, "Port", 404, py, 19, 20, [2, 0, 0, 2], grad(("#3f4248", "#292b2f"), *D), [drop(1, 3, "#00000080"), inner(0, .8, .5, "#ffffff38")])

    # wireless card and its two aerial wires to the hinge
    for ends in ("M68 219C68 209.500 66 208.500 58 208.500H30C23 208.700 19.600 206 19.600 199V88", "M80 219C80 207 76 205.800 68 205.500H31C26 205.500 23.600 203 23.600 198V88"):
        shape(r, "Aerial wire", ends, None, "#111214", 2.200, [drop(1, 2, "#000000a0")])
        shape(r, "Aerial wire light", ends, None, "#4a4d53", .800)
    g = group("wifi")
    c = pane(g, "Wireless card", 58, 214, 32, 46, 2, grad(("#4d5057", "#33353a"), *D), [drop(2, 4, "#00000090"), inner(0, .8, .5, "#ffffff70")])
    shield = pane(c, "Shield", 3.500, 14, 25, 26, 1.500, grad(("#a5a9b1", "#6b6f76"), *D), [drop(.8, 2, "#00000080"), inner(0, .8, .5, "#ffffffa0")])
    pane(shield, "Print", 5, 6, 12, 2, .6, "#00000040")
    for u in (68, 80):
        oval(g, "Aerial plug", u, 220.500, 3.200, 3.200, grad(("#d5d8dd", "#7a7e86"), *D), [drop(.6, 1.600, "#000000b0")])
        oval(g, "Aerial pin", u, 220.500, 1.200, 1.200, "#26282c")

    # the clock battery is the only loose part left on the board
    oval(r, "Clock battery", 385, 254, 9, 9, grad(("#5d6067", "#33353a"), *D), [drop(1, 3, "#00000090"), inner(0, .8, .5, "#ffffff70")])

    # ---------------------------------------------------------------- the lower half
    def speaker(key):
        sx, sy, sw, sh, sr = PLACE[key]
        g = group(key)
        box = pane(g, "Speaker", sx, sy, sw, sh, sr, grad(("#3f4248", "#2a2c30", "#1d1e22"), *D), [drop(3, 7, "#00000090"), inner(0, .9, .6, "#ffffff59")])
        pane(box, "Rim", 7, 8, 28, 52, 14, grad(("#8b8f97", "#4a4d53", "#33353a"), (.1, 0), (.9, 1)), [inner(0, .8, .6, "#ffffff70")])
        pane(box, "Surround", 8.800, 9.800, 24.400, 48.400, 12.200, grad(("#0d0e10", "#1b1c1f")), [inner(0, 2, 4, "#000000")])
        pane(box, "Cone", 12, 13, 18, 42, 9, grad(("#565960", "#3a3c42", "#2c2e33"), *D), [inner(0, .8, .6, "#ffffff59"), drop(1, 3, "#00000090")])
        for row in range(4):
            for i in range(4):
                oval(box, "Sound hole", 9 + i * 7 + (row % 2) * 3, 67 + row * 6, 1.700, 1.700, "#0a0b0c")
    speaker("sound")
    speaker("sound2")

    bx, by, bw, bh, br = PLACE["battery"]
    pane(r, "Battery plug", 343, 261, 21, 9, 1.500, grad(("#33353a", "#1b1c1f"), *D), [drop(1, 3, "#00000090"), inner(0, .6, .5, "#ffffff40")])
    for i in range(4):
        shape(r, "Battery wire", f"M{347 + i * 4.200:.1f} 270V284", None, ("#0a0b0c", "#43454b")[i % 2], 2.600)
    g = group("battery")
    pack = pane(g, "Battery", bx, by, bw, bh, br, grad(("#33353a", "#26282c", "#1d1e22"), *D), [drop(4, 10, "#000000b0"), inner(0, 1, .6, "#ffffff50")])
    for i in range(3):
        pane(pack, "Cell", 6 + i * 91.300, 6, 89.300, bh - 12, 4, grad(("#4a4d53", "#36383d", "#2a2c30"), *D), [drop(1, 2, "#00000080"), inner(0, .9, .6, "#ffffff40"), inner(0, -1, 1.500, "#00000059")])
    pane(pack, "Print", 18, 20, 38, 4, 1, "#ffffff50")
    pane(pack, "Print", 18, 28, 24, 3, 1, "#ffffff2e")

    if mark:
        for key in ([mark] if isinstance(mark, str) else mark):
            mx, my, mw, mh, mr = PLACE[key]
            pane(s, f"Marked: {key}", mx - 3, my - 3, mw + 6, mh + 6, mr + 3, accent + "2e", None, accent, 2.800)
    if layer != "body":
        cover_glass()
    return s
