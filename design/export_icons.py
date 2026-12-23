"""Writes the glyphs of mac_glyphs.py into the app: python3 design/export_icons.py"""
import json
from pathlib import Path

from mac_glyphs import G

NOT_USED = {"leaf"}
out = Path(__file__).parents[1] / "app/ui/js/icons.js"
shapes = {name: shape for name, shape in G.items() if name not in NOT_USED}
out.write_text("// Generated from design/mac_glyphs.py by design/export_icons.py. Each glyph is a list of [mode, path] on a 24 grid: s = stroke, f = fill.\n"
               f"export const GLYPHS = {json.dumps(shapes, indent=1)};\n")
