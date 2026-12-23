#!/usr/bin/env python3
"""Makes the setup for Windows: Hackbook itself with the installer at its end. src/setup.rs in src-tauri reads it.

Run:  python3 tools/setup.py hackbook.exe installer.exe setup.exe
"""
import pathlib
import sys

MARK = b"Hackbook setup 1"

program, installer, out = map(pathlib.Path, sys.argv[1:4])
attached = installer.read_bytes()
assert attached[:2] == b"MZ" and program.read_bytes()[:2] == b"MZ", "both have to be programs for Windows"
out.write_bytes(program.read_bytes() + attached + len(attached).to_bytes(8, "little") + MARK)
print(f"{out.name}: {out.stat().st_size / 1e6:.1f} MB")
