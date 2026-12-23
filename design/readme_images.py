"""Draws the pictures of the README as design/readme.figcraft and exports them to docs/images, in light and dark.

The windows are real pictures of the app with made-up PCs (docs/images/app), taken by app/tests/drive.py.
The text in the terminal is a shortened real answer of `hackbook-cli read-start-logs`.
Run:  python3 design/readme_images.py [folder for temporary files]
"""
import pathlib
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

from PIL import Image

from readme_kit import OUT, ROOT, THEMES, Drawing, export, falls

SHOTS = OUT / "app"
TMP = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else tempfile.mkdtemp()).resolve()
FILE = ROOT / "design/readme.figcraft"
d = Drawing("README")
text, frame, glyph, picture, glow = d.text, d.frame, d.glyph, d.picture, d.glow
jobs = []


def board(name, theme, w, h, radius=20):
    t = THEMES[theme]
    column, row = board.at.setdefault(name, len(board.at)), list(THEMES).index(theme)
    b = d.stage(f"{name}-{theme}", t, column * 1500, row * 1100, w, h, radius)
    jobs.append((b, f"{name}-{theme}"))
    return b, t


board.at = {}


def window(b, t, shot, theme, x, y, w):
    h = w * 1320 / 2240
    frame(b, "Shadow", x, y, w, h, t["low"], 13, effects=falls(t))
    pane = frame(b, f"Window {shot}", x, y, w, h, None, 13, clip=True)
    picture(pane, SHOTS / f"{shot}-{theme}.webp", f"The app: {shot}", 0, 0, w, h)
    frame(b, "Edge", x, y, w, h, None, 13, t["rim"])


def hero(theme):
    b, t = board("hero", theme, 1280, 800)
    glow(b, t, 640, 470, 520)
    picture(b, ROOT / "app/ui/art/icon.webp", "Hackbook logo", 592, 48, 96, 96)
    text(b, "Hackbook", 0, 152, 60, 700, t["text"], 1280, "center")
    text(b, "Set up macOS on your PC, one clear step at a time.", 0, 232, 22, 400, t["soft"], 1280, "center")
    window(b, t, "check", theme, 140, 304, 1000)


STEPS = (("search", "Check", "Looks at your PC and changes nothing."), ("layers", "Choose macOS", "Shows what works in each version."), ("hammer", "Build", "Prepares files made for your PC."),
         ("usb", "USB stick", "Makes the installer drive."), ("install", "Install", "Guides you to the desktop."))


def steps(theme):
    b, t = board("steps", theme, 1280, 236)
    w, gap, left = 229, 14, 40
    w = (1280 - 2 * left - 4 * gap) / 5
    for i, (icon, title, sentence) in enumerate(STEPS):
        c = frame(b, title, left + i * (w + gap), 32, w, 172, t["card"], 16, t["rim"])
        tile = frame(c, "Tile", 18, 18, 44, 44, t["tile"], 11)
        glyph(tile, icon, 10, 10, 24, t["accent"], 1.8)
        text(c, str(i + 1), w - 40, 20, 15, 600, t["faint"], 22, "right")
        text(c, title, 18, 78, 18, 600, t["text"])
        text(c, sentence, 18, 106, 15, 400, t["soft"], w - 34, lh=21)


def feature(shot, theme):
    """A window that goes over the lower and the right edge, so that its text stays large enough to read."""
    b, t = board(f"feature-{shot}", theme, 960, 600)
    glow(b, t, 560, 330, 420)
    window(b, t, shot, theme, 56, 52, 1000)


ANSWER = (("$ ", "hackbook-cli read-start-logs", "accent"), ("", "", ""), ("stage: ", "menu", "text"), ("summary: ", "The start menu appeared, and nothing was started from it.", "text"), ("causes:", "", ""),
          ("  - title: ", "A driver of OpenCore is not in its folder", "text"), ("    sure: ", "certain", "good"), ("    lines:", "", ""), ("      - number: ", "5", "text"),
          ("        text: ", "OC: Driver HfsPlus.efi at 1 cannot be found!", "text"), ("    settings:", "", ""), ("      - ", "UEFI/Drivers", "text"))


def agent(theme):
    b, t = board("feature-agent", theme, 960, 600)
    glow(b, t, 560, 330, 420)
    w, h = 848, 496
    p = frame(b, "Terminal", 56, 52, w, h, t["term"], 13, t["rim"], clip=False, effects=falls(t))
    frame(p, "Bar", 0, 0, w, 44, t["bar"], [13, 13, 0, 0])
    for i, c in enumerate(("#ec6a5e", "#f4bf4f", "#61c554")):
        d.oval(p, "Light", 18 + i * 21, 16, 12, c)
    text(p, "Terminal", 0, 13, 14, 600, t["soft"], w, "center")
    for i, (key, value, color) in enumerate(ANSWER):
        y = 70 + i * 33
        if key:
            text(p, key.replace(" ", "\u00a0"), 28, y, 17, 400, t["faint"], font="DejaVu Sans Mono")
        if value:
            text(p, value, 28 + len(key) * cell_width, y, 17, 400, t[color], font="DejaVu Sans Mono")


cell_width = 17 * 1233 / 2048  # every letter of DejaVu Sans Mono


def social(theme):
    """The picture that other sites show beside a link. GitHub wants 1280 x 640 and square corners."""
    b, t = board("social", theme, 1280, 640, 0)
    glow(b, t, 860, 330, 460)
    picture(b, ROOT / "app/ui/art/icon.webp", "Hackbook logo", 72, 164, 96, 96)
    text(b, "Hackbook", 72, 280, 64, 700, t["text"])
    text(b, "Set up macOS on your PC, one clear step at a time.", 72, 368, 25, 400, t["soft"], 400, lh=35)
    window(b, t, "check", theme, 540, 96, 1000)


for theme in THEMES:
    hero(theme)
    steps(theme)
    for shot in ("choose", "build", "usb", "why", "editor"):
        feature(shot, theme)
    agent(theme)
social("dark")
d.save(FILE)


def picture_of(job):
    node, name = job
    png = TMP / f"{name}.png"
    export(FILE, node, png, 1 if name.startswith("social") else 2)
    if name.startswith("social"):
        Image.open(png).convert("RGB").save(OUT / f"{name}.png", optimize=True)
    else:
        Image.open(png).convert("RGBA").save(OUT / f"{name}.webp", quality=90, method=5)


with ThreadPoolExecutor(4) as pool:
    list(pool.map(picture_of, jobs))
print(len(jobs), "pictures in", OUT)
