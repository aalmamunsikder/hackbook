"""The small open laptop for the sidebar: a 44 x 48 sheet, in the graphite of the big picture."""


def small(add, parent, k=1.0):
    grad = lambda stops, a=(0, 0), b=(1, 1): [{"type": "linearGradient", "stops": list(stops), "from": list(a), "to": list(b)}]

    def shape(label, path, fills, effects=(), **props):
        import re
        path = re.sub(r"-?\d*\.?\d+", lambda m: f"{float(m.group()) * k:.3f}", path)
        return add(parent, {"type": "vector", "name": label, "x": 0, "y": 0, "path": path,
                            "props": {("fills" if isinstance(fills, list) else "fill"): fills, "effects": list(effects), **props}})

    def pane(label, x, y, w, h, r, fills, effects=(), to=None, clip=False):
        return add(to or parent, {"type": "frame", "name": label, "x": x * k, "y": y * k, "width": w * k, "height": h * k,
                                  "props": {("fills" if isinstance(fills, list) else "fill"): fills, "cornerRadius": r if isinstance(r, list) else r * k, "clip": clip, "effects": list(effects)}})

    top = lambda c, d=.5: {"type": "innerShadow", "offset": [0, d * k], "radius": .3 * k, "color": c}
    # lid with its screen
    pane("Lid", 4.5, 8.5, 35, 25, [2, 2, .6, .6], grad(("#74777e", "#4a4c52", "#36383d")), [top("#ffffff90")])
    screen = pane("Screen", 5.7, 9.7, 32.6, 22.1, 1, grad(("#2b2d32", "#17181b", "#0c0d0f")), [], clip=True)
    add(screen, {"type": "vector", "name": "Reflection", "x": 0, "y": 0, "path": f"M0 0H{15 * k}L{6 * k} {22.1 * k}H0Z", "props": {"fills": grad(("#ffffff30", "#ffffff06"), (.5, 0), (.5, 1))}})
    add(screen, {"type": "vector", "name": "Reflection", "x": 0, "y": 0, "path": f"M{17.5 * k} 0H{21 * k}L{12 * k} {22.1 * k}H{8.5 * k}Z", "props": {"fills": grad(("#ffffff1c", "#ffffff04"), (.5, 0), (.5, 1))}})
    # deck, seen a little from above
    pane("Hinge", 7, 32.8, 30, 1.2, .3, "#17181b")
    shape("Deck", "M4.6 33.7H39.4L42.4 39.7C42.7 40.3 42.4 40.8 41.8 40.8H2.2C1.6 40.8 1.3 40.3 1.6 39.7Z", grad(("#7b7e85", "#5a5d64", "#4a4c52")), [top("#ffffff70", .4)])
    shape("Keyboard", "M7.4 34.6H36.6L38 37.5H6Z", grad(("#1b1c1f", "#26282c"), (.5, 0), (.5, 1)))
    for i, (y, x0, x1) in enumerate(((35.5, 7.2, 36.8), (36.5, 6.7, 37.3))):
        shape("Key gap", f"M{x0} {y}H{x1}V{y + .3}H{x0}Z", "#ffffff2e")
    shape("Trackpad", "M17.3 38.1H26.7L27.1 40.1H16.9Z", grad(("#43454b", "#54575e")))
    shape("Front edge", "M1.5 40.4H42.5V40.9C42.5 41.6 41.9 42 41.1 42H2.9C2.1 42 1.5 41.6 1.5 40.9Z", grad(("#8b8f97", "#36383d"), (.5, 0), (.5, 1)))
