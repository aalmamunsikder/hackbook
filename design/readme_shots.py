"""Takes the pictures of the app for the README: twice the usual pixels, with made-up PCs, in light and dark.

Runs scenarios of app/tests/drive.py and keeps the pictures in docs/images/app. After it, run readme_images.py.
Run:  python3 design/readme_shots.py path/to/hackbook [folder for all pictures]
"""
import os
import pathlib
import sys
import tempfile

from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "app/tests"))
import drive  # noqa: E402

KEEP = {"check": ("layout", "result usual"), "choose": ("layout", "choose usual"), "build": ("real-tower", "building"),
        "usb": ("real-stick", "one stick usual"), "why": ("real-why", "why usual"), "editor": ("real-editor", "editor drivers usual")}
binary, out = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2] if len(sys.argv) > 2 else tempfile.mkdtemp()).resolve()
shot = drive.App.shot


def screen(self, env):
    r, w = os.pipe()
    env["GDK_SCALE"] = "2"
    self.spawn(["/usr/bin/Xvfb", "-displayfd", str(w), "-screen", "0", "2800x1800x24", "-nolisten", "tcp", "-noreset"], env, pass_fds=(w,))
    os.close(w)
    with os.fdopen(r) as pipe:
        env["DISPLAY"] = ":" + pipe.readline().strip()


def both(self, name):
    """A build does not wait for a second picture, so the scenario runs once for each theme."""
    if (self.name, name) != KEEP["build"]:
        return shot(self, name)
    self.js("document.documentElement.dataset.theme = arguments[0]", THEME)
    shot(self, f"{name} {THEME}")


drive.App.screen, drive.App.shot = screen, both
for THEME, scenarios in (("light", sorted({scenario for scenario, _ in KEEP.values()})), ("dark", ["real-tower"])):
    sys.argv = ["drive.py", *scenarios, "--jobs", "5", "--binary", str(binary), "--out", str(out)]
    try:
        drive.main()
    except SystemExit as end:
        print("some checks failed on the larger screen, see above" if end.code else "all checks passed")
for name, (scenario, words) in KEEP.items():
    for theme in ("light", "dark"):
        (found,) = out.glob(f"{scenario}-[0-9][0-9] {words} {theme}.png")
        Image.open(found).convert("RGB").save(ROOT / f"docs/images/app/{name}-{theme}.webp", quality=92, method=6)
