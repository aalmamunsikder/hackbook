"""Draws the Hackbook logo ideas. Each mark lives on a 100 x 100 grid."""
import pathlib
HERE = pathlib.Path(__file__).resolve().parent
W, B = "#ffffff", "#3d9bff"

def poly(pts, fill, r=5, extra=""):
    d = "M" + "L".join(f"{x} {y}" for x, y in pts) + "Z"
    return f'<path d="{d}" fill="{fill}" stroke="{fill}" stroke-width="{r}" stroke-linejoin="round" {extra}/>'

def rect(x, y, w, h, r, fill, extra=""):
    return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{fill}" {extra}/>'

def mirror(pts):
    return [(100 - x, y) for x, y in pts]

page = [(17.5, 20), (36.5, 28.5), (36.5, 82), (17.5, 73.5)]
MARKS = {
    # an H that opens like a book: two pages in perspective, joined by the lit spine
    "1-open-book": lambda w, b: poly(page, w) + poly(mirror(page), w) + rect(39, 48.5, 22, 13, 0, b),
    # two solid stems, the bar between them is a start-up progress bar
    "2-startup-bar": lambda w, b: rect(20, 20, 17, 60, 6, w) + rect(63, 20, 17, 60, 6, w) + rect(41.5, 46, 17, 8, 4, w, 'opacity=".28"') + rect(41.5, 46, 11, 8, 4, b),
    # an open laptop from the front: the screen above, the lit hinge, the base below
    "3-hinge": lambda w, b: f'<path d="M20 20H34V41H66V20H80V47A3 3 0 0 1 77 50H23A3 3 0 0 1 20 47Z" fill="{w}" stroke="{w}" stroke-width="2" stroke-linejoin="round"/>' + rect(19, 53.500, 62, 5, 2.5, b) + rect(19, 62, 16, 19, 2.5, w) + rect(65, 62, 16, 19, 2.5, w),
    # one sheet folded twice
    "4-fold": lambda w, b: poly([(21, 21), (35, 21), (35, 79), (21, 79)], w) + poly([(65, 21), (79, 21), (79, 79), (65, 79)], w) + poly([(38, 58), (62, 42), (62, 51), (38, 67)], b, 0),
    # a power key inside a chip outline, with the H as its cut
    "5-chip": lambda w, b: f'<rect x="21" y="21" width="58" height="58" rx="14" fill="none" stroke="{w}" stroke-width="7"/><path d="M39 36V64M61 36V64" stroke="{w}" stroke-width="8" stroke-linecap="round"/><path d="M39 50H61" stroke="{b}" stroke-width="8"/>'
        + "".join(f'<path d="M{x} 8.500V15M{x} 85V91.500M8.500 {x}H15M85 {x}H91.500" stroke="{w}" stroke-width="5" stroke-linecap="round" opacity=".55"/>' for x in (36, 50, 64)),
    # a small h as a doorway with the light on inside
    "6-doorway": lambda w, b: f'<path d="M29 18V82M29 52C29 42 37 37 48 37C60 37 71 42 71 56V82" fill="none" stroke="{w}" stroke-width="15" stroke-linecap="round" stroke-linejoin="round"/>' + rect(43.500, 55, 13, 34.500, 5, b),
}
NAMES = {"1-open-book": "Open Book", "2-startup-bar": "Start-up Bar", "3-hinge": "Hinge", "4-fold": "Fold", "5-chip": "Chip", "6-doorway": "Doorway"}

def tile(mark, uid):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs><linearGradient id="g{uid}" x2="0" y2="1"><stop stop-color="#5d6169"/><stop offset=".5" stop-color="#33353b"/><stop offset="1" stop-color="#1d1e22"/></linearGradient>'
            f'<linearGradient id="e{uid}" x2="0" y2="1"><stop stop-color="#fff" stop-opacity=".45"/><stop offset=".2" stop-color="#fff" stop-opacity=".06"/></linearGradient></defs>'
            f'<rect x="4" y="4" width="92" height="92" rx="21.500" fill="url(#g{uid})"/><rect x="4.400" y="4.400" width="91.200" height="91.200" rx="21.100" fill="none" stroke="url(#e{uid})" stroke-width=".8"/>'
            f'<g transform="translate(50 50) scale(.78) translate(-50 -50)">{mark(W, B)}</g></svg>')

def finished():
    """The recommended mark as a finished icon: lit pages and a glowing spine."""
    left = "M" + "L".join(f"{x} {y}" for x, y in page) + "Z"
    right = "M" + "L".join(f"{x} {y}" for x, y in mirror(page)) + "Z"
    return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs>'
            '<linearGradient id="t" x2="0" y2="1"><stop stop-color="#5a5e67"/><stop offset=".5" stop-color="#30323a"/><stop offset="1" stop-color="#191a1f"/></linearGradient>'
            '<linearGradient id="r" x2="0" y2="1"><stop stop-color="#fff" stop-opacity=".5"/><stop offset=".25" stop-color="#fff" stop-opacity=".07"/></linearGradient>'
            '<linearGradient id="l"><stop stop-color="#fff"/><stop offset=".6" stop-color="#eef1f5"/><stop offset="1" stop-color="#b4bdca"/></linearGradient>'
            '<linearGradient id="m" x1="1" x2="0"><stop stop-color="#fff"/><stop offset=".6" stop-color="#eef1f5"/><stop offset="1" stop-color="#b4bdca"/></linearGradient>'
            '<linearGradient id="b" x2="0" y2="1"><stop stop-color="#6db8ff"/><stop offset="1" stop-color="#0a78f0"/></linearGradient>'
            '<radialGradient id="g"><stop stop-color="#2f93ff" stop-opacity=".75"/><stop offset="1" stop-color="#2f93ff" stop-opacity="0"/></radialGradient></defs>'
            '<rect x="4" y="4" width="92" height="92" rx="21.500" fill="url(#t)"/><rect x="4.400" y="4.400" width="91.200" height="91.200" rx="21.100" fill="none" stroke="url(#r)" stroke-width=".8"/>'
            '<g transform="translate(50 50) scale(.8) translate(-50 -51)"><ellipse cx="50" cy="55" rx="27" ry="24" fill="url(#g)"/>'
            f'<path d="{left}" fill="url(#l)" stroke="url(#l)" stroke-width="5" stroke-linejoin="round"/><path d="{right}" fill="url(#m)" stroke="url(#m)" stroke-width="5" stroke-linejoin="round"/>'
            '<rect x="38.800" y="48.500" width="22.400" height="13" fill="url(#b)"/></g></svg>')

(HERE / "hackbook-icon.svg").write_text(finished() + "\n")
cells = []
for i, (n, m) in enumerate(MARKS.items()):
    (HERE / f"{n}.svg").write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">{m("#1d1d1f", "#0071e3")}</svg>\n')
    t = tile(m, i)
    (HERE / f"{n}-icon.svg").write_text(t + "\n")
    if i == 0:
        t = finished()
    size = lambda s: f'<span style="width:{s}px;height:{s}px">{t}</span>'
    flat = f'<svg viewBox="0 0 100 100">{m("#1d1d1f", "#0071e3")}</svg>'
    mono = f'<svg viewBox="0 0 100 100">{m("#fff", "#fff")}</svg>'
    cells.append(f'<div class="c"><div class="big">{size(150)}</div><div class="row">{size(64)}{size(32)}{size(16)}<i>{mono}</i></div><div class="lock">{flat}<b>Hackbook</b></div><p>{i + 1}. {NAMES[n]}{' (recommended)' if i == 0 else ''}</p></div>')
(HERE / "options.html").write_text('<!doctype html><meta charset="utf-8"><title>Hackbook logo options</title><style>@font-face{font-family:Inter;src:url(../../app/ui/fonts/Inter.ttf);font-weight:100 900}'
    'body{margin:0;padding:28px;background:#eceef1;font:13px Inter;display:grid;grid-template-columns:repeat(3,1fr);gap:20px;width:1144px}.c{background:#fff;border-radius:18px;padding:26px 26px 18px;text-align:center}'
    'span{display:inline-block}span svg,i svg{display:block;width:100%}.big span{filter:drop-shadow(0 8px 14px #0004)}.row{display:flex;gap:18px;justify-content:center;align-items:center;margin:18px 0}i{width:44px;padding:8px;background:#0071e3;border-radius:10px}'
    '.lock{display:flex;justify-content:center;align-items:center;gap:6px;font-size:30px;letter-spacing:-.03em}.lock svg{width:46px}.lock b{font-weight:650}p{color:#636366;margin:12px 0 0}</style>' + "".join(cells) + "\n")
