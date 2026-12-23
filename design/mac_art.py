"""A realistic, product-style render of a PC tower seen through its glass side.

Native FigCraft vectors with restrained gradients. Drawn on a 440 x 480 stage,
scaled by `k`. Parts can be dimmed or outlined, to show which one is meant.
"""
from mac_glyphs import ring, scale

ACCENT = "#0a84ff"
AREA = {  # part: x, y, w, h, corner radius on the stage
    "cpu": (142, 112, 92, 92, 14), "ram": (246, 102, 46, 112, 6), "gpu": (76, 238, 258, 66, 8), "drive": (150, 214, 84, 17, 4),
    "sound": (74, 196, 40, 26, 4), "cable": (48, 132, 14, 24, 2), "wifi": (48, 166, 14, 24, 2), "drive2": (270, 356, 76, 46, 6),
}


def tower(add, parent, x, y, k, lit=None, mark=None, accent=ACCENT, stick=False, shadow=True, glow=1.0, name="PC render", layer=None):
    """`layer` splits the picture for the app: "body" leaves out the fan blades and glass, "glass" is the glass alone."""
    s = add(parent, {"type": "frame", "name": name, "x": x, "y": y, "width": 440 * k, "height": 480 * k, "props": {"fill": None, "clip": False}})

    def grad(stops, a=(.5, 0), b=(.5, 1), kind="linearGradient"):
        return [{"type": kind, "stops": list(stops), "from": list(a), "to": list(b)}]

    def paint(p, fills):
        p["fills" if isinstance(fills, list) else "fill"] = fills
        return p

    def pane(to, label, px, py, w, h, r, fills, effects=None, stroke=None, width=1, **props):
        p = paint({"cornerRadius": [n * k for n in r] if isinstance(r, (list, tuple)) else r * k, "clip": False, **props}, fills)
        if effects:
            p["effects"] = effects
        if stroke:
            p |= {"stroke": stroke, "strokeWeight": max(width * k, .4), "strokeAlign": "inside"}
        return add(to, {"type": "frame", "name": label, "x": px * k, "y": py * k, "width": max(w * k, .4), "height": max(h * k, .4), "props": p})

    def oval(to, label, cx, cy, rx, ry, fills, effects=None, stroke=None, width=1):
        p = paint({}, fills)
        if effects:
            p["effects"] = effects
        if stroke:
            p |= {"stroke": stroke, "strokeWeight": max(width * k, .4), "strokeAlign": "inside"}
        return add(to, {"type": "ellipse", "name": label, "x": (cx - rx) * k, "y": (cy - ry) * k, "width": 2 * rx * k, "height": 2 * ry * k, "props": p})

    def shape(to, label, path, fills=None, stroke=None, width=1.0, effects=None, **props):
        p = paint({**props}, fills)
        if stroke:
            p |= {"stroke": stroke, "strokeWeight": max(width * k, .4), "strokeCap": "round", "strokeJoin": "round"}
        if effects:
            p["effects"] = effects
        return add(to, {"type": "vector", "name": label, "x": 0, "y": 0, "path": scale(path, k), "props": p})

    drop = lambda dy, r, c: {"type": "dropShadow", "offset": [0, dy * k], "radius": r * k, "color": c}
    inner = lambda dx, dy, r, c: {"type": "innerShadow", "offset": [dx * k, dy * k], "radius": r * k, "color": c}
    blur = lambda r: [{"type": "layerBlur", "radius": r * k}]

    def cover_glass():
        # tempered glass: faint tint, edge light and one broad studio reflection
        glass = pane(s, "Glass side", 40, 36, 340, 398, 11, "#ffffff08", [inner(0, 1, .8, "#ffffff66"), inner(0, 0, 10, "#ffffff14")], "#ffffff2b", 1, clip=True)
        shape(glass, "Studio reflection", "M0 0H150L20 398H0Z", grad(("#ffffff2b", "#ffffff05")))
        shape(glass, "Studio reflection", "M172 0H204L74 398H42Z", grad(("#ffffff18", "#ffffff03")))
        for u, v in ((52, 48), (368, 48), (52, 422), (368, 422)):
            oval(s, "Glass screw", u, v, 3.500, 3.500, grad(("#a5a9b1", "#4a4d53"), (0, 0), (1, 1)), [drop(.5, 1.500, "#000000a0")])

    if layer == "glass":
        cover_glass()
        return s
    moving = layer != "body"
    if shadow:
        oval(s, "Contact shadow", 220, 455, 186, 9, "#00000073", blur(9))
        oval(s, "Soft shadow", 220, 456, 206, 20, "#00000033", blur(24))
    for fx in (58, 338):
        pane(s, "Foot", fx, 444, 46, 10, [1, 1, 4, 4], grad(("#1b1c1f", "#3a3c41")))

    # chassis: bead-blasted graphite aluminium with a lit top edge
    body = pane(s, "Chassis", 28, 24, 384, 422, 16, grad(("#6a6d73", "#4a4c52", "#36383d"), (0, 0), (1, 1)), [inner(0, 1.200, .8, "#ffffff70"), inner(0, -1.500, 2, "#00000070"), inner(1, 0, .8, "#ffffff26")])
    pane(s, "Front edge", 386, 25, 25, 420, [2, 15, 15, 2], grad(("#7b7e85", "#54575d", "#44464c"), (0, 0), (1, 0)), [inner(-1, 0, .8, "#ffffff40"), inner(1, 0, 1, "#00000066")])
    for i in range(34):
        pane(s, "Front vent", 393, 128 + i * 8, 11, 3, 1.500, "#1a1b1ecc")
    pane(s, "Power button", 392, 44, 13, 13, 6.500, grad(("#3a3c41", "#606369")), [inner(0, 1, 1, "#00000080")])
    oval(s, "Power light", 398.500, 50.500, 1.700, 1.700, "#ffffff", [drop(0, 5, "#ffffffcc")])
    for uy in (68, 88):
        pane(s, "USB port", 395, uy, 7, 14, 1.500, "#0c0d0f", [inner(0, 1, 1, "#000000")])

    # interior behind the glass
    room = pane(s, "Interior", 44, 40, 332, 390, 9, grad(("#1d1e22", "#121316", "#0b0c0e")), [inner(0, 6, 16, "#000000b0")], clip=True)
    ox, oy = 44, 40
    off = lambda px, py: (px - ox, py - oy)

    def part(key):
        return 1.0 if lit is None or key in lit else .22

    oval(room, "Interior light", 150, 60, 190, 130, "#ffffff" + f"{int(20 * glow):02x}", blur(60))
    # motherboard
    board = pane(room, "Motherboard", *off(70, 66), 252, 264, 4, grad(("#2a2c31", "#1d1f23"), (0, 0), (1, 1)), [drop(3, 8, "#00000090"), inner(0, .8, .5, "#ffffff22")])
    for i in range(9):
        shape(board, "Trace", f"M{14 + i * 5} 252V{206 - i * 3}L{34 + i * 5} {186 - i * 3}H{70 + i * 7}", None, "#ffffff0e", .8)
    for i in range(7):
        shape(board, "Trace", f"M232 {150 + i * 5}H{204 - i * 3}L{190 - i * 3} {164 + i * 5}V{190 + i * 4}", None, "#ffffff0e", .8)
    # power stage heatsinks beside the processor
    for hx, hy, w, h, across in ((40, 40, 24, 98, False), (74, 14, 88, 22, True)):
        sink = pane(board, "Heatsink", hx, hy, w, h, 3, grad(("#5a5d64", "#3a3c42"), (0, 0), (1, 1)), [drop(2, 5, "#00000080"), inner(0, .8, .5, "#ffffff50")])
        for i in range(8 if not across else 10):
            pane(sink, "Fin", *((3, 6 + i * 11.500, w - 6, 2) if not across else (7 + i * 7.800, 3, 2, h - 6)), 1, "#00000059")
    io = pane(board, "Socket shield", 4, 30, 30, 150, 3, grad(("#3f4248", "#26282c"), (0, 0), (1, 0)), [inner(0, .8, .5, "#ffffff40"), drop(1, 4, "#00000080")], opacity=1)
    for iy in range(4):
        pane(io, "Shield line", 6, 14 + iy * 7, 18, 1.500, .7, "#ffffff1f")
    # processor cooler: a machined disc with fine radial detail
    cx, cy = 188 - 70, 158 - 66
    a = part("cpu")
    cool = add(board, {"type": "frame", "name": "Processor cooler", "x": 72 * k, "y": 46 * k, "width": 92 * k, "height": 92 * k, "props": {"fill": None, "clip": False, "opacity": a}})
    oval(cool, "Shadow", 46, 49, 45, 45, "#000000a0", blur(6))
    oval(cool, "Rim", 46, 46, 45, 45, grad(("#a5a9b1", "#55585f", "#2f3136"), (.1, 0), (.9, 1)), [inner(0, 1, .8, "#ffffff90")])
    oval(cool, "Well", 46, 46, 40, 40, grad(("#17181b", "#26282c")), [inner(0, 3, 6, "#000000c0")])
    import math
    for i in range(9 if moving else 0):
        t = math.tau * i / 9
        p0, p1 = (46 + 13 * math.cos(t), 46 + 13 * math.sin(t)), (46 + 38 * math.cos(t + .62), 46 + 38 * math.sin(t + .62))
        c0, c1 = (46 + 27 * math.cos(t + .1), 46 + 27 * math.sin(t + .1)), (46 + 38 * math.cos(t + 1.02), 46 + 38 * math.sin(t + 1.02))
        c2 = (46 + 24 * math.cos(t + .62), 46 + 24 * math.sin(t + .62))
        q = (46 + 13 * math.cos(t + .5), 46 + 13 * math.sin(t + .5))
        shape(cool, "Blade", f"M{p0[0]:.2f} {p0[1]:.2f}Q{c0[0]:.2f} {c0[1]:.2f} {p1[0]:.2f} {p1[1]:.2f}L{c1[0]:.2f} {c1[1]:.2f}Q{c2[0]:.2f} {c2[1]:.2f} {q[0]:.2f} {q[1]:.2f}Z", grad(("#4b4e55", "#2b2d32"), (0, 0), (1, 1)))
    oval(cool, "Hub", 46, 46, 15, 15, grad(("#74787f", "#3b3d43"), (.1, 0), (.9, 1)), [inner(0, .8, .6, "#ffffff80"), drop(1, 3, "#00000080")])
    # memory
    for i in range(4):
        on = i in (1, 3)
        stick_ = pane(board, "Memory", 178 + i * 11.500, 38, 8, 108, 1.500, grad(("#8f939b", "#4d5057", "#6b6f76"), (0, 0), (1, 0)) if on else "#0e0f11", [drop(1, 3, "#00000090"), inner(0, .8, .5, "#ffffff70")] if on else [inner(0, 1, 1, "#000000")], opacity=part("ram") if on else 1)
        if on:
            pane(stick_, "Notch", 3, 10, 2, 88, 1, "#00000050")
    # small solid-state drive
    ssd = pane(board, "Solid-state drive", 80, 150, 84, 13, 2, grad(("#3d4046", "#25272b")), [drop(1, 3, "#00000080"), inner(0, .8, .5, "#ffffff50")], opacity=part("drive"))
    for i, w in enumerate((22, 22, 14)):
        pane(ssd, "Chip", 6 + i * 26, 2.500, w, 8, 1, "#0c0d0f")
    # sound chip and board labels
    snd = pane(board, "Sound chip", 10, 232, 20, 20, 2, grad(("#1a1b1e", "#0d0e10")), [inner(0, .6, .5, "#ffffff40"), drop(1, 2, "#00000080")], opacity=part("sound"))
    pane(snd, "Shield", 4, 4, 12, 12, 1, grad(("#8f939b", "#5c6067")))
    for i in range(3):
        oval(board, "Capacitor", 40 + i * 9, 243, 3.200, 3.200, grad(("#c9ccd2", "#7a7e86")))
    # rear sockets, seen edge on
    for key, py in (("cable", 100), ("wifi", 134)):
        pane(room, f"Rear socket: {key}", 4, py - 8, 14, 24, 2, grad(("#8f939b", "#54575d"), (0, 0), (1, 0)), [inner(0, .8, .5, "#ffffff70"), drop(0, 3, "#00000090")], opacity=part(key))
    # graphics card, side on, with two fans
    card = pane(room, "Graphics card", *off(80, 240), 252, 64, 5, grad(("#54575e", "#33353a", "#232528")), [drop(8, 14, "#000000c0"), inner(0, 1, .6, "#ffffff70")], opacity=part("gpu"))
    pane(card, "Backplate", 0, 0, 252, 7, [5, 5, 0, 0], grad(("#7d8189", "#4a4d53")))
    for fx in (52, 126):
        oval(card, "Fan well", fx, 36, 26, 24, grad(("#0d0e10", "#1b1c1f")), [inner(0, 2, 4, "#000000")], "#ffffff1c", 1)
        for i in range(7 if moving else 0):
            t = math.tau * i / 7 + fx
            shape(card, "Blade", f"M{fx + 7 * math.cos(t):.2f} {36 + 6.500 * math.sin(t):.2f}Q{fx + 18 * math.cos(t + .1):.2f} {36 + 17 * math.sin(t + .1):.2f} {fx + 24 * math.cos(t + .6):.2f} {36 + 22 * math.sin(t + .6):.2f}L{fx + 24 * math.cos(t + 1.0):.2f} {36 + 22 * math.sin(t + 1.0):.2f}Q{fx + 15 * math.cos(t + .7):.2f} {36 + 14 * math.sin(t + .7):.2f} {fx + 7 * math.cos(t + .7):.2f} {36 + 6.500 * math.sin(t + .7):.2f}Z", "#3a3d43")
        oval(card, "Hub", fx, 36, 8, 7.500, grad(("#6b6f76", "#383a40")), [inner(0, .8, .5, "#ffffff60")])
    for i in range(9):
        shape(card, "Cooling slot", f"M{170 + i * 8} 54L{180 + i * 8} 20", None, "#0000008c", 2.200)
    pane(room, "Card bracket", *off(70, 234), 5, 78, 1, grad(("#a5a9b1", "#6b6f76"), (0, 0), (1, 0)))
    # power supply cover with the second drive
    cover = pane(room, "Power supply cover", 0, 300, 332, 90, 0, grad(("#34363b", "#1f2024", "#17181b")), [inner(0, 1, .6, "#ffffff40"), drop(-3, 10, "#00000080")])
    for r_ in range(5):
        for c in range(16):
            oval(cover, "Vent hole", 24 + c * 9 + (r_ % 2) * 4.500, 28 + r_ * 9, 2.400, 2.400, "#0a0b0c")
    ssd2 = pane(cover, "Drive bay", 228, 20, 72, 44, 4, grad(("#6a6d74", "#43454b"), (0, 0), (1, 1)), [drop(2, 6, "#00000090"), inner(0, .8, .5, "#ffffff70")], opacity=part("drive2"))
    pane(ssd2, "Label", 8, 8, 34, 4, 1, "#ffffff50")
    pane(ssd2, "Label", 8, 16, 22, 3, 1, "#ffffff2e")

    if mark:
        for key in ([mark] if isinstance(mark, str) else mark):
            mx, my, mw, mh, mr = AREA[key]
            pane(s, f"Marked: {key}", mx - 3, my - 3, mw + 6, mh + 6, mr + 3, accent + "2e", None, accent, 2.800)

    if layer != "body":
        cover_glass()
    if stick:
        pane(s, "USB plug", 401, 71, 14, 9, 1, grad(("#e4e7eb", "#8b9099")))
        pane(s, "USB stick", 414, 67, 44, 17, 4, grad(("#6a6d74", "#3a3c42", "#2a2c30")), [drop(4, 9, "#00000066"), inner(0, .8, .5, "#ffffff90")])
        oval(s, "Stick light", 449, 75.500, 1.700, 1.700, "#ffffff", [drop(0, 5, accent)])
    return s
