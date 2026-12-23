#!/usr/bin/env python3
"""Collects the licence texts that every package has to carry: ours, those beside the data and the font, and those of the
Rust packages that are built in.

  python3 tools/licences.py target/package/LICENCES.txt"""
import json
import subprocess
import sys
from pathlib import Path

APP = Path(__file__).resolve().parent.parent
RULE = "=" * 78


def main(out):
    host = next(line.split()[1] for line in subprocess.run(["rustc", "-vV"], capture_output=True, text=True, check=True).stdout.splitlines() if line.startswith("host:"))
    data = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", host], cwd=APP, capture_output=True, check=True).stdout)
    packages = {p["id"]: p for p in data["packages"]}
    nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    # What the two programs are made of, without what only the tests need.
    seen, todo = set(), [p["id"] for p in data["packages"] if p["name"] in ("hackbook", "hackbook-cli")]
    while todo:
        one = todo.pop()
        if one not in seen:
            seen.add(one)
            todo += [d["pkg"] for d in nodes[one]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    texts = {}
    add = lambda name, file: texts.setdefault(file.read_text("utf-8", "replace").strip(), []).append(name)
    add("Hackbook", APP.parent / "LICENSE")
    for file in sorted([*APP.glob("engine/**/LICENSE*"), *APP.glob("ui/**/*LICENSE*")]):
        add(file.relative_to(APP).as_posix(), file)
    without = []
    for p in sorted((packages[i] for i in seen if packages[i]["source"]), key=lambda p: p["name"]):
        name, folder = f"{p['name']} {p['version']} ({p['license'] or 'see its files'})", Path(p["manifest_path"]).parent
        files = [f for f in sorted(folder.iterdir()) if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT"))]
        for file in files:
            add(name, file)
        if not files:
            without.append(f"{name}  {p['repository'] or ''}")
    parts = [(APP.parent / "THIRD_PARTY.md").read_text("utf-8").strip()]
    parts += [", ".join(dict.fromkeys(names)) + "\n\n" + text for text, names in texts.items()]
    parts.append("These packages name their licence, but come without a text:\n\n" + "\n".join(without))
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(f"\n\n{RULE}\n\n".join(parts) + "\n", "utf-8")
    print(f"{out}: {len(seen)} packages, {len(texts)} texts, {len(without)} without a text")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
