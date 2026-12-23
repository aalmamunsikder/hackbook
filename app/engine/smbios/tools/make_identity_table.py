"""Writes src/identity/table.rs from OpenCorePkg. Only for maintainers, never part of the app.

    python3 make_identity_table.py <OpenCorePkg folder> <commit> [text files of guides ...]

It covers the models of src/ladders.rs. Serial numbers that others published (samples in
OpenCorePkg, examples in the guides, examples in our own specs) are written as hashes only,
so that this project holds no complete number. Needs PyYAML.
"""
import pathlib
import re
import sys

import yaml

B34 = "0123456789ABCDEFGHJKLMNPQRSTUVWXYZ"
HERE = pathlib.Path(__file__).resolve().parent.parent


def fnv(text):
    value = 0xCBF29CE484222325
    for byte in text.encode():
        value = (value ^ byte) * 0x100000001B3 % 2**64
    return value


def ladder_models():
    lines = (HERE / "src/ladders.rs").read_text().splitlines()
    rows = [line for line in lines if re.match(r"\s+\w+ \"\w+\" ", line) and " off:" not in line]
    return sorted({name for row in rows for name in re.findall(r"\"([A-Za-z]+\d+,\d+)\"", row)})


def block(source, name):
    body = re.search(name + r"\[\]\s*=\s*\{(.*?)\}", source, re.S).group(1)
    # The checksum can never accept a letter outside the alphabet, so "OP" is useless.
    items = sorted({item for item in re.findall(r"\"(\w+)\"", body) if set(item) <= set(B34)})
    return ", ".join(f'"{item}"' for item in items)


def main():
    root, commit = pathlib.Path(sys.argv[1]), sys.argv[2]
    macs = [yaml.safe_load(path.read_text()) for path in root.glob("AppleModels/DataBase/**/*.yaml")]
    macs = {mac["SystemProductName"]: mac for mac in macs}
    info = (root / "Utilities/macserial/modelinfo.h").read_text()

    rows, codes, boards = [], set(), set()
    for name in ladder_models():
        mac = macs[name]
        sample, code, board = mac["SystemSerialNumber"], mac["AppleModelCode"][0], mac["AppleBoardCode"][0]
        years = mac.get("MacserialModelYear") or mac["AppleModelYear"]
        years = years if isinstance(years, list) else [years]
        fits = len(sample) == 12 and len(code) == len(board) == 4 and set(sample[:3] + code + board) <= set(B34)
        if not fits or not years or max(years) - min(years) > 9:
            sys.exit(f"{name}: the data does not fit the format")
        codes.add(code)
        boards.add(board)
        years = ", ".join(str(year) for year in sorted(years))
        rows.append(f'    mac("{name}", "{sample[:3]}", "{code}", "{board}", &[{years}]),')

    texts = [pathlib.Path(name).read_text(errors="ignore") for name in sys.argv[3:]]
    texts.append((HERE / "../../../docs/specs/03-smbios.md").resolve().read_text())
    found = {str(mac["SystemSerialNumber"]) for mac in macs.values()}
    found |= {number for text in texts for number in re.findall(r"\b(?:[0-9A-Z]{12}|[0-9A-Z]{17})\b", text)}
    # Only numbers that could pass the other checks matter.
    published = {n for n in found if len(n) == 12 and n[8:] in codes or len(n) == 17 and n[11:15] in boards}
    hashes = sorted(fnv(number) for number in published)
    hashes = "\n".join(f"    0x{value:016x}," for value in hashes)

    (HERE / "src/identity/table.rs").write_text(f"""\
// Made by tools/make_identity_table.py. Do not edit by hand.
//
// Source: OpenCorePkg, commit {commit}:
// AppleModels/DataBase and Utilities/macserial/modelinfo.h (macserial by vit9696 and
// contributors). BSD 3-Clause, see LICENSE-OpenCorePkg.txt in this crate's folder.
// Nobody at Apple confirmed any of it.

use super::Mac;

const fn mac(
    id: &'static str,
    location: &'static str,
    model_code: &'static str,
    board_code: &'static str,
    years: &'static [u16],
) -> Mac {{
    Mac {{ id, location, model_code, board_code, years }}
}}

/// Every model of the ladders in use, sorted by name.
#[rustfmt::skip]
pub(super) static MACS: [Mac; {len(rows)}] = [
{chr(10).join(rows)}
];

/// Known values for three parts of a board serial, each once.
#[rustfmt::skip]
pub(super) const ITEMS: &[&str] = &[{block(info, "MLBBlock1")}];
pub(super) const INFIXES: &[&str] = &[{block(info, "MLBBlock2")}];
pub(super) const SUFFIXES: &[&str] = &[{block(info, "MLBBlock3")}];

/// FNV-1a hashes of serials and board serials that somebody published. They are never used.
pub(super) static PUBLISHED: [u64; {len(hashes.splitlines())}] = [
{hashes}
];
""")


main()
