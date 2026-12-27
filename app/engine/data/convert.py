#!/usr/bin/env python3
"""Turns the data tables of OpCore Simplify into the JSON files in tables/.

    python3 convert.py                         write the tables
    python3 convert.py --check                 only compare them with what is on disk
    python3 convert.py --pci-ids /usr/share/misc/pci.ids
                                               first refresh sources/pci_ids_extract.json
    python3 convert.py --apple-models <OpenCorePkg folder>
                                               first refresh sources/apple_models_extract.json
    python3 convert.py --apple-alc <AppleALC folder at the tag below>
                                               first refresh sources/apple_alc_extract.json

The Python files of the reference are read as a syntax tree and never run. Lists that
the reference reads by position become named sets here, and nowhere else. Counts are
checked, so a changed reference stops the script instead of changing the app.

Everything where we do not follow the reference is in corrections.json, with a reason.
The tables macos_releases.json, network_support.json, nvme_names.json and support_matrix.json
are written by hand and not touched here. Needs only the Python standard library.
"""

import argparse
import ast
import json
import plistlib
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
TABLES = HERE / "tables"
EXTRACT = HERE / "sources" / "pci_ids_extract.json"
REFERENCE = HERE.parents[2] / "OpCore-Simplify"
APPLE_MODELS = HERE / "sources" / "apple_models_extract.json"
APPLE_ALC = HERE / "sources" / "apple_alc_extract.json"
COMMIT = "24b49b5f0f31ad69e57bab65fe302879bff27a3e"
AS_OF = "2026-12-28"

OCS = {"project": "OpCore Simplify", "url": "https://github.com/lzhoang2801/OpCore-Simplify", "version": COMMIT,
       "licence": "BSD-3-Clause, Copyright (c) 2024 lzhoang2601", "licenceFile": "LICENSE-OpCore-Simplify.txt"}

OCPKG = {"project": "OpenCorePkg", "url": "https://github.com/acidanthera/OpenCorePkg",
         "version": "f2b0aba812becc2b66659dabead73737230d2e69",
         "licence": "BSD-3-Clause, Copyright (c) 2016-2020 Download-Fritz, savvas, vit9696 and others",
         "licenceFile": "LICENSE-OpenCorePkg.txt"}

# The commit of the tag 1.9.8, the version in engine/fetch/catalogue/sources.json. Change both together.
ALC = {"project": "AppleALC", "url": "https://github.com/acidanthera/AppleALC",
       "version": "c44a22fb41876e9c19a93e89454e2efa18006735",
       "licence": "BSD-3-Clause, Copyright (c) 2016-2017, vit9696", "licenceFile": "LICENSE-AppleALC.txt"}

# Rows in the reference, and how many of them are different.
COUNTS = {
    "IntelCPUGenerations": (77, 77), "AMDCPUGenerations": (43, 43),
    "IntelGPUDeviceIDs": (58, 58), "NvidiaSupportedDeviceIDs": (245, 245), "AMDCodenames": (9, 9),
    "AtherosBluetoothIDs": (52, 52), "BroadcomBluetoothIDs": (99, 99), "IntelBluetoothIDs": (14, 14),
    "RealtekBluetoothIDs": (116, 116), "BluetoothIDs": (337, 336), "InputIDs": (99, 99),
    "AtherosWiFiIDs": (13, 13), "BroadcomWiFiIDs": (21, 21), "IntelWiFiIDs": (87, 87),
    "rtw88WiFiIDs": (9, 9), "rtw89WiFiIDs": (12, 12), "WirelessCardIDs": (142, 142), "WirelessUSBIDs": (496, 485),
    "AppleIGBIDs": (38, 38), "AquantiaAqtionIDs": (17, 16), "AtherosE2200IDs": (7, 7), "BroadcomBCM57XXIDs": (34, 34),
    "IntelI22XIDs": (7, 7), "IntelMausiIDs": (59, 59), "IntelX500IDs": (46, 46), "RealtekRTL8100IDs": (1, 1),
    "RealtekRTL8111IDs": (4, 4), "RealtekRTL8125IDs": (3, 3), "RealtekRTL812xIDs": (5, 5), "EthernetIDs": (221, 217),
    "RealtekCardReaderIDs": (14, 14), "UnsupportedUSBControllerIDs": (17, 17), "UnsupportedSATAControllerIDs": (27, 27),
    "IntelVMDIDs": (15, 15), "UnsupportedNVMeSSDIDs": (9, 9), "SpoofGPUIDs": (19, 19), "IntelSSTIDs": (23, 23),
    "ChromebookIDs": (13, 13), "ThinkPadTWX30IDs": (2, 2), "AMDUSB4NHIIDs": (14, 14), "FingerprintSensorIDs": (123, 123),
    "IntelChipsets": (184, 184), "AMDChipsets": (42, 42), "mac_devices": (77, 77),
}


class Problem(Exception):
    """The reference or a correction is not what we expect. Nothing is written."""


def need(ok, text):
    if not ok:
        raise Problem(text)


# --- reading the reference -------------------------------------------------

class Dataset:
    """The top-level values of one Python file, worked out without running it."""

    def __init__(self, name):
        self.values = {}
        tree = ast.parse((REFERENCE / "Scripts" / "datasets" / name).read_text(encoding="utf-8"))
        for node in tree.body:
            if isinstance(node, ast.Assign) and isinstance(node.targets[0], ast.Name):
                try:
                    self.values[node.targets[0].id] = self.value(node.value)
                except Problem:
                    pass  # A calculated value. We work those out ourselves.

    def value(self, node):
        if isinstance(node, ast.Constant):
            return node.value
        if isinstance(node, (ast.List, ast.Tuple, ast.Set)):
            return [self.value(item) for item in node.elts]
        if isinstance(node, ast.Dict):
            return {self.value(key): self.value(item) for key, item in zip(node.keys, node.values)}
        if isinstance(node, ast.Name) and node.id in self.values:
            return self.values[node.id]
        if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
            return self.value(node.left) + self.value(node.right)
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name):  # Layout(...), MacDevice(...)
            fields = {"args": [self.value(item) for item in node.args]}
            return fields | {word.arg: self.value(word.value) for word in node.keywords}
        raise Problem(f"unexpected Python code in line {getattr(node, 'lineno', '?')}")

    def __getitem__(self, symbol):
        need(symbol in self.values, f"{symbol} is missing in the reference")
        rows = self.values[symbol]
        if symbol in COUNTS:
            found = (len(rows), len({json.dumps(row) for row in rows}))
            need(found == COUNTS[symbol], f"{symbol}: expected {COUNTS[symbol]} rows, found {found}")
        return rows


def device_id(text):
    need(re.fullmatch(r"[0-9A-F]{4}-[0-9A-F]{4}", text), f"not a device id: {text!r}")
    return text


def subsystems(value):
    """The reference writes one subsystem as plain text and several as a list: device first, then vendor."""
    rows = [value] if isinstance(value, str) else value
    need(all(re.fullmatch(r"[0-9A-F]{8}", row) for row in rows), f"not a subsystem id: {value!r}")
    return [{"vendor": row[4:], "device": row[:4]} for row in sorted(rows)]


# --- corrections -----------------------------------------------------------

class Corrections:
    """Applies corrections.json. Each one must fit the reference exactly and be used once."""

    def __init__(self):
        self.rows = json.loads((HERE / "corrections.json").read_text(encoding="utf-8"))["corrections"]
        ids = [row["id"] for row in self.rows]
        need(len(ids) == len(set(ids)), "a correction id is used twice")
        self.open = {row["id"] for row in self.rows if row["action"] != "structure"}

    def apply(self, table, groups, part=None):
        """`groups` maps names to lists of ids, or keys to values. It is changed in place."""
        for row in self.rows:
            if (row["table"], row.get("part")) != (table, part) or row["action"] == "structure":
                continue
            action, items, where = row["action"], row.get("items"), row["id"]
            if action == "move":
                for item in items:
                    need(item in groups[row["from"]], f"{where}: {item} is not in {row['from']}")
                    groups[row["from"]].remove(item)
                    groups.setdefault(row["to"], []).append(item)
            elif action == "add":
                for item in items:
                    need(item not in groups[row["to"]], f"{where}: {item} is already in {row['to']}")
                    groups[row["to"]].append(item)
            elif action == "remove":
                for item in items:
                    need(item in groups[row["from"]], f"{where}: {item} is not in {row['from']}")
                    groups[row["from"]].remove(item)
            elif action == "set":
                for key, value in items.items():
                    if row.get("new"):
                        need(key not in groups, f"{where}: {key} is already in the reference")
                    else:
                        was = row["was"][key] if isinstance(row["was"], dict) else row["was"]
                        need(groups.get(key) == was, f"{where}: {key} is {groups.get(key)}, not {was}")
                    groups[key] = value
            else:
                raise Problem(f"{where}: unknown action {action}")
            self.open.discard(where)


# --- writing ---------------------------------------------------------------

def dump(value, indent=0, width=118):
    """JSON that is easy to read and to compare: short things on one line, id lists filled up to the margin."""
    line = json.dumps(value, ensure_ascii=False)
    if len(line) + indent <= width or not isinstance(value, (list, dict)):
        return line
    pad = " " * (indent + 1)
    if isinstance(value, dict):
        rows = [f"{pad}{json.dumps(key, ensure_ascii=False)}: "
                f"{dump(item, indent + 1, width)}" for key, item in value.items()]
        return "{\n" + ",\n".join(rows) + "\n" + " " * indent + "}"
    if any(isinstance(item, (list, dict)) for item in value):
        return "[\n" + ",\n".join(pad + dump(item, indent + 1, width) for item in value) + "\n" + " " * indent + "]"
    lines, current = [], pad
    for item in value:
        text = json.dumps(item, ensure_ascii=False) + ", "
        if len(current) + len(text) > width:
            lines.append(current.rstrip())
            current = pad
        current += text
    return "[\n" + "\n".join(lines + [current.rstrip(", ")]) + "\n" + " " * indent + "]"


def table(name, about, sources, evidence, data, notes=()):
    """One finished file: what it is, where it comes from, how sure we are, and the data."""
    used = [row["id"] for row in CORRECTIONS.rows if row["table"] == name]
    header = {"schema": 1, "table": name, "about": about, "asOf": AS_OF, "madeBy": "convert.py", "sources": sources,
              "evidence": evidence, "corrections": used, "notes": list(notes)}
    return name, header | {"data": data}


def ocs(file, *symbols):
    return OCS | {"file": f"Scripts/datasets/{file}", "symbols": list(symbols)}


# --- pci.ids ---------------------------------------------------------------

# GCN chips by id range, as the Linux radeon and amdgpu drivers group them. The notebook
# names (Mars, Opal, Venus, Sun, Curacao) are the same chips, so names alone are not enough.
GCN = [("6600", "6631", "Oland", "gcn1"), ("6640", "665F", "Bonaire", "gcn2"), ("6660", "666F", "Hainan", "gcn1"),
       ("6780", "679F", "Tahiti", "gcn1"), ("67A0", "67BE", "Hawaii", "gcn2"), ("6800", "6819", "Pitcairn", "gcn1"),
       ("6820", "683F", "Cape Verde", "gcn1"), ("6920", "693B", "Tonga", "gcn3"), ("7300", "730F", "Fiji", "gcn3")]
# Newer AMD chips by the start of their name in pci.ids.
AMD_NAMES = [("Ellesmere", "Ellesmere", "polaris10"), ("Polaris 20", "Polaris 20", "polaris10"),
             ("Baffin", "Baffin", "polaris11"), ("Lexa", "Lexa", "polaris12"), ("Polaris12", "Lexa", "polaris12"),
             ("Polaris 22", "Polaris 22", "polaris22"), ("Vega 10", "Vega 10", "vega10"), ("Vega 12", "Vega 12", "vega12"),
             ("Vega 20", "Vega 20", "vega20"), ("Navi 10", "Navi 10", "navi10"), ("Navi 12", "Navi 12", "navi12"),
             ("Navi 14", "Navi 14", "navi14"), ("Navi 21", "Navi 21", "navi21"), ("Navi 22", "Navi 22", "navi22"),
             ("Navi 23", "Navi 23", "navi23"), ("Navi 24", "Navi 24", "navi24"), ("Navi 31", "Navi 31", "navi3x"),
             ("Navi 32", "Navi 32", "navi3x"), ("Navi32", "Navi 32", "navi3x"), ("Navi 33", "Navi 33", "navi3x"),
             ("Navi 44", "Navi 44", "navi4x"), ("Navi 48", "Navi 48", "navi4x")]
AMD_VEGA_APU = {"Raven Ridge": "Raven Ridge", "Picasso/Raven 2": "Picasso", "Renoir": "Renoir", "Lucienne": "Lucienne",
                "Cezanne": "Cezanne", "Barcelo": "Barcelo"}
AMD_RDNA_APU = {"VanGogh": "Van Gogh", "Rembrandt": "Rembrandt", "Mendocino": "Mendocino", "Raphael": "Raphael",
                "Phoenix": "Phoenix", "HawkPoint": "Hawk Point", "Strix Halo": "Strix Halo", "Strix": "Strix Point",
                "Krackan": "Krackan Point", "Granite Ridge": "Granite Ridge"}
AMD_OLD_APU = ("Sumo", "SuperSumo", "Wrestler", "Trinity", "Richland", "Kabini", "Temash", "Mullins", "Kaveri", "Wani",
               "Stoney")
# Radeon HD 2000 to HD 7000 cards without GCN, and the chipset graphics RS780 and RS880.
AMD_PRE_GCN = ("RV6", "RV7", "R600", "R680", "R700", "Cypress", "Hemlock", "Juniper", "Redwood", "Cedar", "Broadway",
               "Madison", "Park", "Robson", "Pinewood", "Granville", "Lexington", "Barts", "Turks", "Caicos", "Cayman",
               "Antilles", "Blackcomb", "Whistler", "Seymour", "Thames", "Onega")
NVIDIA = {"GF": "fermi", "GK": "kepler", "GM": "maxwell", "GP": "pascal", "GV": "volta", "TU": "turing",
          "GA": "ampere", "AD": "adaLovelace"}
NOT_GRAPHICS = re.compile(r"audio|usb|ucsi|bridge|switch|controller|coprocessor|processor|port\b|nvlink|smbus|mxgpu|"
                          r"tegra|orin|\bvf\b|playstation|xbox", re.I)
# SATA controllers of Intel chipsets that the firmware has switched to RAID (Intel RST). Three Comet Lake names do not
# say SATA. RAID cards for servers and VMD (which has a group of its own) are something else.
INTEL_RAID = r"(?i)^(?!.*Volume Management).*(SATA.*RAID|^Comet Lake .*RAID)"
# AMD controllers in RAID mode. 1022-780A has one id for RAID and AHCI, so it is in no group.
AMD_RAID = r"SATA Controller \[(RAID ?5?|Non-RAID5) mode\]|\(RAID 5 mode\)|^RAID Bottom Device"
# Names that say AHCI. Some old chips have one id for several modes, and those are left out.
AHCI = r"(?i)^(?!.*(RAID|non-AHCI|\bIDE\b)).*\bAHCI\b"
# SATA controllers that pci.ids names without a mode. The list has another id or no word at all for their RAID mode, and
# the ahci driver of Linux names each of them or takes their class. By vendor.
AHCI_NOT_NAMED = {"1022": r"^(X\d+|\d00)( Series)? Chipset SATA Controller$",
                  "144d": r"^XP941 PCIe SSD$",
                  "197b": r"^JMB362 SATA Controller$",
                  "1b21": r"^ASM[\d/ASM]+ Serial ATA Controller$",
                  "1b4b": r"(?i)^88SE9(?!.*(RAID|\bIDE\b|SAS)).*SATA 6(\.0)? ?Gb/s controller$",
                  "8086": r"^(Tiger Lake-LP SATA|Celeron/Pentium Silver Processor SATA|Atom Processor C3000 Series SATA"
                          r"|Atom/Celeron/Pentium Processor x5-E8000/J3xxx/N3xxx Series SATA) Controller"}
IDE = r"(?i)^(?!.*(RAID|AHCI|SCSI|SATA/IDE|Xilleon)).*\bIDE\b"
IDE_VENDORS = ("8086", "1022", "1002", "197b", "1b4b")
# NVMe drives and the chips on them. Not network cards, RAID cards and helpers of servers that speak NVMe too.
NVME = r"(?i)^(?!.*(RAID|NVMeoF|SNAP|Virtual Function|Initiator|Streamer|Data Path|CN23XX|CONFLUX|DSC )).*(NVMe|NVM Express)"
# Makers whose rows often say only SSD. The first ones of 1344 (RealSSD) have a protocol of their own, others are AHCI.
SSD = r"(?i)^(?!.*(RAID|AHCI|RealSSD|Marvell|XP941|Volume Management)).*(\bSSD|Solid State)"
SSD_VENDORS = {"8086", "126f", "1bb1", "1c28", "1cc1", "1d82", "1dee", "1e95", "1ed0", "1eb4", "1f03", "20bc", "7526", "9d32"}
# These sell nothing but NVMe drives. Some of their rows have only the name of the model.
NVME_MODELS = r"^(PBlaze|N-\d+|ZHITAI |ORCA \d+ Series eSSD|[DTX][EP]\d{4} |PCIe Gen\d x4 M\.2)"
NVME_MODEL_VENDORS = ("1c5f", "1d97", "1dd4", "1e49", "1f99")
# These list other devices as well, but no other kind of storage controller. A new id of theirs in that place is a drive.
NVME_MAKERS = {"126f", "1344", "144d", "14a4", "1bb1", "1bcd", "1c5f", "1cc1", "1d97", "1dd4", "1e49", "1f99", "2646"}
# Everything that something can be plugged in below. Not the USB and control parts of the same chips.
THUNDERBOLT = (r"^(?!.*(NHI|USB (3|Controller))).*(Thunderbolt|USB4).*(Bridge|Root Port|tunnel|Controller \[)"
               r"|^ASM4242 PCIe Switch")
THUNDERBOLT_VENDORS = ("8086", "1022", "1b21")
# How pci.ids writes a chipset family, and the name in the reference's list.
BRIDGE_FAMILIES = [("C600/X79", "C600/X79"), ("C610/X99", "C610/X99"), ("Lewisburg", "Lewisburg"),
                   ("Sunrise Point-H", "Sunrise Point-H"), ("Sunrise Point-LP", "Sunrise Point-LP"),
                   ("Sunrise Point LPC", "Sunrise Point"), ("Wildcat Point-LP", "Wildcat Point-LP"),
                   ("Cannon Point-LP", "Cannon Point-LP"), ("Comet Lake PCH-LP", "Comet Lake"),
                   ("Ice Lake-LP", "Ice Lake-LP"), ("Ice Lake", "Ice Lake"), ("Tiger Lake-LP", "Tiger Lake-LP"),
                   ("Elkhart Lake", "Elkhart Lake"), ("Jasper Lake", "Jasper Lake"), ("Alder Lake-N", "Alder Lake-N"),
                   ("Alder Lake", "Alder Lake"), ("Meteor Lake-P", "Meteor Lake-P"), ("Meteor Lake-H", "Meteor Lake-H"),
                   ("Lunar Lake-M", "Lunar Lake-M"), ("Arrow Lake-HX", "Arrow Lake-HX"), ("Arrow Lake-H", "Arrow Lake-H"),
                   ("Panther Lake", "Panther Lake"),
                   ("6 Series", "Cougar Point"), ("Mobile 6 Series", "Cougar Point"), ("Mobile SFF 6", "Cougar Point"),
                   ("7 Series", "Panther Point"), ("8 Series", "Lynx Point"), ("9 Series", "9 Series"),
                   ("5 Series", "5 Series"), ("Mobile 5 Series", "5 Series"), ("3400 Series", "5 Series"),
                   ("3420 ", "5 Series"), ("3450 ", "5 Series")]


def read_pci_ids(path):
    """The devices of all vendors: {vendor: {device: name}}, and the version of the file."""
    vendors, current, version = {}, None, None
    for line in Path(path).read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("#\tVersion:"):
            version = line.split(":", 1)[1].strip()
        elif re.match(r"[0-9a-f]{4}  ", line):
            current = vendors.setdefault(line[:4], {})
        elif line and line[0] not in "#\t":  # The classes at the end of the file.
            current = None
        elif current is not None and re.match(r"\t[0-9a-f]{4}  ", line):
            current[line[1:5].upper()] = line[7:].strip()
    need(version, "no version line in pci.ids")
    return vendors, version


def amd_chip(device, name):
    """(chip, family, kind), or None if we cannot tell or it is not a graphics device."""
    for start, end, chip, family in GCN:
        if start <= device <= end:
            return chip, family, "discrete"
    for start, chip, family in AMD_NAMES:
        if name.startswith(start):
            return chip, family, "discrete"
    for names, family in ((AMD_VEGA_APU, "vegaApu"), (AMD_RDNA_APU, "rdnaApu")):
        for start, chip in names.items():
            if name.startswith(start):
                return chip, family, "integrated"
    first = name.split()[0]
    if first in AMD_OLD_APU:
        return first, "amdOldApu", "integrated"
    if first.startswith(("RS780", "RS880")):
        return first[:5], "amdPreGcn", "integrated"
    if first.startswith(AMD_PRE_GCN):
        return first.split("/")[0], "amdPreGcn", "discrete"
    return None


def nvidia_chip(device, name):
    chip = re.match(r"(G[FKMPVA]|TU|AD|GB)(\d{3})", name)
    if chip and chip[1] in NVIDIA:
        return chip[1] + chip[2], NVIDIA[chip[1]], "discrete"
    if chip and chip[1] == "GB" and chip[2].startswith("2"):  # GB1xx are for servers, GB10 is not a card.
        return chip[1] + chip[2], "blackwell", "discrete"
    if "[" not in name:
        return None
    if re.match(r"(G8\d|G9\d|GT2\d\d)", name):
        return re.match(r"G[T\d]\d+", name)[0], "tesla", "discrete"
    if re.match(r"(MCP7[789]|MCP89|C77|C78|C79)", name):
        return re.match(r"\w+", name)[0], "tesla", "integrated"
    if re.match(r"(C51|C61|C67|C68|C73|MCP61|MCP67|MCP73)", name):
        return re.match(r"\w+", name)[0], "nvidiaPreTesla", "integrated"
    if re.match(r"(NV\d|G7\d)", name):
        return re.match(r"NV\d+|G\d+", name)[0], "nvidiaPreTesla", "discrete"
    return None


def intel_bridge(name):
    paren = re.search(r"200 Series PCH LPC Controller \((\w+)\)", name)
    if paren:
        return paren[1]
    model = re.match(r"(?:Upgraded )?([A-Z]{1,3}\d{2,3}[A-Z]?) (?:Express |Series )?(?:Chipset|LPC|LPC/eSPI)", name)
    if model:
        return None if model[1] == "US15W" else model[1]
    return next((chipset for start, chipset in BRIDGE_FAMILIES if name.startswith(start)), None)


def extract_pci_ids(path):
    vendors, version = read_pci_ids(path)
    groups = {}
    for vendor, chip_of in (("1002", amd_chip), ("10de", nvidia_chip)):
        for device, name in sorted(vendors[vendor].items()):
            found = None if NOT_GRAPHICS.search(name) else chip_of(device, name)
            if found:
                groups.setdefault((vendor.upper(), *found), []).append(device)
    bridges = {}
    for device, name in sorted(vendors["8086"].items()):
        # The older chips are PCI-to-ISA bridges without a chipset name that we use.
        if re.search(r"LPC|eSPI", name):
            chipset = "Sunrise Point-LP" if device == "9D46" else intel_bridge(name)
            if chipset and not re.search(r"ICH|8280|C3000|C740", name):
                bridges[f"8086-{device}"] = chipset
    find = lambda pattern, names: [f"{vendor.upper()}-{device}" for vendor in sorted(names)
                                   for device, name in sorted(vendors[vendor].items()) if re.search(pattern, name)]
    ids = lambda pattern: find(pattern, ["8086"])
    ahci = find(AHCI, vendors) + [i for vendor, pattern in AHCI_NOT_NAMED.items() for i in find(pattern, [vendor])]
    nvme = sorted(set(find(NVME, vendors) + find(SSD, SSD_VENDORS) + find(NVME_MODELS, NVME_MODEL_VENDORS)))
    others = {vendor: [device for device in sorted(devices) if f"{vendor.upper()}-{device}" not in nvme]
              for vendor, devices in sorted(vendors.items())}
    makers = {vendor.upper(): rest for vendor, rest in others.items()
              if vendor in NVME_MAKERS or (vendors[vendor] and not rest)}
    extract = {
        "about": "The rows of pci.ids that the tables use. Made by convert.py --pci-ids. Device names are shortened.",
        "source": {"project": "The PCI ID Project", "url": "https://pci-ids.ucw.cz/", "version": version,
                   "licence": "3-clause BSD (chosen from GPL-2.0-or-later or BSD), Martin Mares and Albert Pool",
                   "licenceFile": "LICENSE-pci-ids.txt"},
        "graphics": [{"vendor": vendor, "codename": chip, "family": family, "kind": kind, "devices": devices}
                     for (vendor, chip, family, kind), devices in sorted(groups.items())],
        "intelBridges": bridges,
        "ich10Bridges": ids(r"\(ICH10.*LPC"),
        "x58HostBridges": ids(r"X58 I/O Hub to ESI Port"),
        "intelRaid": ids(INTEL_RAID),
        "amdRaid": find(AMD_RAID, ["1002", "1022"]),
        "sataAhci": sorted(set(ahci)),
        "sataIde": find(IDE, IDE_VENDORS),
        "nvmeDrive": nvme,
        "nvmeMakers": makers,
        "thunderboltBridge": find(THUNDERBOLT, THUNDERBOLT_VENDORS),
    }
    EXTRACT.parent.mkdir(exist_ok=True)
    EXTRACT.write_text(dump(extract) + "\n", encoding="utf-8")


# --- OpenCorePkg -----------------------------------------------------------

def extract_apple_models(folder):
    """Four values for each Mac model that the reference has, and the T2 table of the OpenCore manual.

    The files are simple YAML. Only plain keys and lists of texts are read, so no YAML library is needed.
    """
    wanted = {device["args"][0] for device in Dataset("mac_model_data.py")["mac_devices"]}
    models = {}
    for path in sorted(Path(folder).glob("AppleModels/DataBase/*/*.yaml")):
        text = path.read_text(encoding="utf-8")

        def values(key):
            found = re.search(rf'^{key}:(?: "([^"]*)"|((?:\n\s*- "[^"]*")+))\s*$', text, re.M)
            return [] if not found else [found[1]] if found[2] is None else re.findall(r'"([^"]*)"', found[2])

        name = values("SystemProductName")
        if len(name) != 1 or name[0] not in wanted:
            continue
        first, last, secure = values("MinimumOSVersion"), values("MaximumOSVersion"), values("AppleModelId")
        boards = values("BoardProduct")
        need(name[0] not in models, f"{name[0]} is there twice")
        need(boards and len(first) == len(last) == 1, f"{path.name}: a value is missing")
        need(all(re.fullmatch(r"Mac-([0-9A-F]{8}|[0-9A-F]{16})", board) for board in boards), f"{path.name}: bad board id")
        models[name[0]] = {"boardIds": sorted(boards), "firstVersion": first[0], "lastVersion": last[0]}
        if secure:
            models[name[0]]["secureBootModel"] = secure[0].lower()
    need(set(models) == wanted, f"no AppleModels file for {sorted(wanted - set(models))}")
    manual = (Path(folder) / "Docs" / "Configuration.tex").read_text(encoding="utf-8")
    rows = re.findall(r"\\texttt\{(j\d+\w*)\} --- \\texttt\{([\w,]+) \([^)]*\)\. Minimum macOS ([\d.]+) \((\w+)\)", manual)
    need(len(rows) == 16, f"expected 16 T2 models in the manual, found {len(rows)}")
    extract = {
        "about": "What the Mac model table takes from OpenCorePkg. Made by convert.py --apple-models. No serial numbers.",
        "source": OCPKG | {"file": "AppleModels/DataBase"},
        "manual": OCPKG | {"file": "Docs/Configuration.tex", "symbols": ["SecureBootModel"]},
        "models": dict(sorted(models.items())),
        "manualT2": {model: {"secureBootModel": code, "firstVersion": version, "build": build}
                     for code, model, version, build in sorted(rows, key=lambda row: row[1])},
    }
    APPLE_MODELS.write_text(dump(extract) + "\n", encoding="utf-8")


def extract_apple_alc(folder):
    """What AppleALC has for each sound chip. A layout needs both parts: the pins, which are in the Info.plist of
    the finished kext, and the layout with its platform, which are in its program."""
    resources = Path(folder) / "Resources"
    read = lambda path: plistlib.loads(path.read_bytes())
    vendors, chips = read(resources / "Vendors.plist"), {}
    for path in sorted(resources.glob("*/Info.plist")):
        chip, files = read(path), {}
        key = device_id(f"{vendors[chip['Vendor']]:04X}-{chip['CodecID']:04X}")
        for part in ("Layouts", "Platforms"):
            files[part] = sorted({row["Id"] for row in chip["Files"][part]})
        need(files["Layouts"] == files["Platforms"], f"{path.parent.name}: a layout without a platform")
        # AppleALC takes the first of two folders for one chip.
        chips.setdefault(key, {"revisions": sorted(f"{revision:06X}" for revision in chip.get("Revisions", [])),
                               "layouts": files["Layouts"], "pins": []})
    pins = read(resources / "PinConfigs.kext" / "Contents" / "Info.plist")["IOKitPersonalities"]
    for row in next(iter(pins.values()))["HDAConfigDefault"]:
        key = device_id(f"{row['CodecID'] >> 16:04X}-{row['CodecID'] & 0xFFFF:04X}")
        comment = row.get("Comment") or row.get("CodecName") or row["Codec"]
        chips[key]["pins"].append((row["LayoutID"], " ".join(comment.split())))
    for chip in chips.values():
        chip["pins"].sort()
    APPLE_ALC.write_text(dump({
        "about": "The layouts of AppleALC 1.9.8 for each sound chip, and the pins with the comments of their authors. "
                 "Made by convert.py --apple-alc.",
        "source": ALC | {"file": "Resources"},
        "chips": dict(sorted(chips.items())),
    }) + "\n", encoding="utf-8")


# --- the tables ------------------------------------------------------------

def cpu_generations(cpu):
    """Positions in the Intel list (02, section 4.2) and the AMD order become names."""
    intel = [(4, "arrowLake"), (1, "lunarLake"), (2, "meteorLake"), (7, "raptorLake"), (6, "alderLake"), (1, "lakefield"),
             (2, "rocketLake"), (5, "tigerLake"), (2, "iceLake"), (4, "cometLake"), (4, "coffeeLake"), (1, "cannonLake"),
             (1, "whiskeyLake"), (4, "kabyLake"), (1, "amberLake"), (3, "cascadeLake"), (2, "skylake"), (5, "broadwell"),
             (7, "haswell"), (2, "ivyBridge"), (2, "sandyBridge"), (11, "nehalemOrWestmere")]
    amd = {"zen": ["Summit Ridge", "Whitehaven", "Naples", "Raven Ridge", "Great Horned Owl", "Dali", "Banded Kestrel"],
           "zenPlus": ["Pinnacle Ridge", "Colfax", "Picasso", "River Hawk"],
           "zen2": ["Matisse", "Castle Peak", "Rome", "Renoir", "Grey Hawk", "Lucienne", "Van Gogh", "Mendocino"],
           "zen3": ["Vermeer", "Milan", "Chagall", "Cezanne", "Barcelo", "Barcelo-R"],
           "zen3Plus": ["Rembrandt", "Rembrandt-R", "V3000"],
           "zen4": ["Raphael", "Storm Peak", "Genoa", "Bergamo", "Dragon Range", "Phoenix", "Hawk Point"],
           "zen5": ["Granite Ridge", "Shimada Peak", "Turin", "Fire Range", "Strix Point", "Krackan Point", "Strix Halo"],
           "unknown": ["Cardinal"]}
    names, groups = list(cpu["IntelCPUGenerations"]), {}
    for size, group in intel:
        groups[group] = names[:size]
        del names[:size]
    need(not names, "Intel processor list is longer than expected")
    westmere = {"Westmere-EX", "Gulftown", "Westmere-EP", "Clarkdale", "Arrandale"}
    first = groups.pop("nehalemOrWestmere")
    groups["nehalem"] = [name for name in first if name not in westmere]
    groups["westmere"] = [name for name in first if name in westmere]
    need(len(groups["westmere"]) == 5, "the Westmere names have changed")
    need(sorted(sum(amd.values(), [])) == sorted(cpu["AMDCPUGenerations"]), "the AMD processor list has changed")
    return table("cpu_generations", "Code names of processors by generation.",
                 [ocs("cpu_data.py", "IntelCPUGenerations", "AMDCPUGenerations")], "referenceOnly", groups | amd,
                 ["Not part of the app: a test compares it with CpuCodename in hackbook-types.",
                  "The AMD groups are general product knowledge; the reference has only the names."])


# Family of each Intel code name in the reference.
INTEL_FAMILIES = {
    "intelGma": ["i810", "i815", "Almador", "Brookdale", "Montara", "Springdale", "Grantsdale", "Alviso", "Lake Port",
                 "Calistoga", "Bearlake", "Pineview", "Crestline", "Broad Water", "Bear Lake", "Eagle Lake", "Cantiga"],
    "ironLake": ["Iron Lake"], "sandyBridge": ["Sandy Bridge"], "ivyBridge": ["Ivy Bridge"], "haswell": ["Haswell"],
    "broadwell": ["Broadwell"], "skylake": ["Skylake"], "kabyLake": ["Kaby Lake"], "amberLake": ["Amber Lake"],
    "coffeeLake": ["Coffee Lake"], "cometLake": ["Comet Lake"], "cannonLake": ["Cannon Lake"], "iceLake": ["Ice Lake"],
    "intelAtom": ["Bay Trail", "Cherryview", "Apollo Lake", "Gemini Lake", "Elkhart Lake", "Jasper Lake"],
    "intelXeLp": ["Tiger Lake", "Rocket Lake", "Alder Lake-P", "Alder Lake-N", "Twin Lake", "Alder Lake-S",
                  "Raptor Lake-P", "Raptor Lake-U", "Raptor Lake-S"],
    "intelXeNewer": ["Meteor Lake", "Arrow Lake-U", "Arrow Lake-S", "Arrow Lake-H", "Lunar Lake", "Panther Lake",
                     "Wildcat Lake", "Nova Lake-S", "Nova Lake-P"],
    "intelArc": ["DG1", "Alchemist", "Arctic Sound-M", "Ponte Vecchio", "Battlemage", "Crescent Island"],
}
WHATEVER_XE = ["Tiger Lake", "Alder Lake-P", "Alder Lake-N", "Twin Lake", "Alder Lake-S", "Raptor Lake-P",
               "Raptor Lake-U", "Raptor Lake-S"]


def intel_graphics(gpu):
    names = {name: sorted(ids) for name, ids in gpu["IntelGPUDeviceIDs"].items()}
    need(sum(map(len, names.values())) == 453, "expected 453 Intel graphics ids")
    CORRECTIONS.apply("gpus", names)
    names = {name: ids for name, ids in names.items() if ids}
    families = {name: family for family, group in INTEL_FAMILIES.items() for name in group}
    need(set(names) == set(families), f"Intel code names without a family: {set(names) ^ set(families)}")
    return names, families


def gpus(gpu, extract):
    names, families = intel_graphics(gpu)
    rows = [{"vendor": "8086", "codename": name, "family": families[name],
             "kind": "discrete" if families[name] == "intelArc" else "integrated", "devices": sorted(ids)}
            for name, ids in names.items()]
    rows += extract["graphics"]
    need(set(gpu["AMDCodenames"]) <= {row["codename"] for row in rows}, "an older GCN chip has no ids")
    every = [(row["vendor"], device) for row in rows for device in row["devices"]]
    need(len(every) == len(set(every)), "a graphics id has two chips")
    # The Turing and newer list of the reference has no code names, but id ranges tell the generation.
    known = {device for vendor, device in every if vendor == "10DE"}
    ranges = [("1E", "21", "turing"), ("22", "25", "ampere"), ("26", "28", "adaLovelace"), ("2B", "2F", "blackwell")]
    for start, end, family in ranges:
        rest = sorted(d for d in gpu["NvidiaSupportedDeviceIDs"] if start <= d[:2] <= end and d not in known)
        if rest:
            rows.append({"vendor": "10DE", "codename": "", "family": family, "kind": "discrete", "devices": rest})
            known |= set(rest)
    need(set(gpu["NvidiaSupportedDeviceIDs"]) <= known, "an NVIDIA id is in no known range")
    return table("gpus", "Graphics devices by PCI id. What works is decided elsewhere.",
                 [ocs("gpu_data.py", "IntelGPUDeviceIDs", "NvidiaSupportedDeviceIDs", "AMDCodenames"), extract["source"]],
                 "referenceOnly", {"devices": rows, "prefixes": []},
                 ["Intel ids come from the reference. AMD and NVIDIA ids come from pci.ids, because the reference has none.",
                  "Ids that pci.ids does not name are left out: a guess could call an unknown card supported.",
                  "Iceland chips (Topaz, Meso) are left out: they are GCN 3, but not among the chips that macOS knows."])


def device_groups(pci, gpu, extract):
    names, _ = intel_graphics(gpu)
    split = lambda ids, vendor, same: [i for i in ids if i.startswith(vendor) == same]
    intel = lambda ids: [f"8086-{device}" for device in ids]
    wifi, brcm, sata, usb = (pci[s] for s in ("AtherosWiFiIDs", "BroadcomWiFiIDs", "UnsupportedSATAControllerIDs",
                                              "UnsupportedUSBControllerIDs"))
    bcm57, reader, rtw88 = pci["BroadcomBCM57XXIDs"], pci["RealtekCardReaderIDs"], pci["rtw88WiFiIDs"]
    ethernet = {"ethernetIntelMausi": "IntelMausiIDs", "ethernetIntelI225": "IntelI22XIDs", "ethernetIntelIgb": "AppleIGBIDs",
                "ethernetIntelX500": "IntelX500IDs", "ethernetBroadcom57xx": "BroadcomBCM57XXIDs",
                "ethernetRealtek8100": "RealtekRTL8100IDs", "ethernetRealtek8111": "RealtekRTL8111IDs",
                "ethernetRealtek812x": "RealtekRTL812xIDs", "ethernetAtherosE2200": "AtherosE2200IDs",
                "ethernetAquantia": "AquantiaAqtionIDs"}
    groups = {name: list(dict.fromkeys(pci[symbol])) for name, symbol in ethernet.items()}
    need({i for ids in groups.values() for i in ids} == set(pci["EthernetIDs"]), "an Ethernet id has no group")
    groups |= {
        "ethernetBroadcom57xxFakeId": bcm57[:29],
        "wifiIntel": pci["IntelWiFiIDs"], "wifiBroadcom": brcm,
        "wifiBroadcomFixup": brcm[:18], "wifiBroadcomNative": brcm[18:],
        "wifiAtheros": wifi, "wifiAtherosHighSierra": wifi[:8],
        "wifiRtw88": split(rtw88, "0BDA", False), "wifiRtw89": pci["rtw89WiFiIDs"],
        "intelVmd": pci["IntelVMDIDs"], "intelRaid": extract["intelRaid"], "intelSst": pci["IntelSSTIDs"],
        **{name: extract[name] for name in ("amdRaid", "sataAhci", "sataIde", "nvmeDrive", "thunderboltBridge")},
        "cardReaderRealtek": split(reader, "0BDA", False),
        "sataCtlna": sata, "xhciUnsupported": [row[0] for row in usb if row[0].startswith("8086")],
        "amdUsb4": pci["AMDUSB4NHIIDs"],
        "gpuWhateverXe": intel(i for name in WHATEVER_XE for i in names[name]),
        "gpuIntelGt1": intel(i for i in names["Haswell"] if i[2] == "0"), "gpuIceLakeSupported": [],
        "gpuNullMoth": [f"10DE-{device}" for device in gpu["NvidiaSupportedDeviceIDs"]],
        "intelIch10Bridge": extract["ich10Bridges"], "intelX58HostBridge": extract["x58HostBridges"],
    }
    bluetooth = {"bluetoothIntel": "IntelBluetoothIDs", "bluetoothBroadcom": "BroadcomBluetoothIDs",
                 "bluetoothAtheros": "AtherosBluetoothIDs", "bluetoothRealtek": "RealtekBluetoothIDs"}
    usb_groups = {name: pci[symbol] for name, symbol in bluetooth.items()}
    listed = {i for ids in usb_groups.values() for i in ids}
    usb_groups |= {
        "bluetoothOther": sorted(set(pci["BluetoothIDs"]) - listed), "bluetoothCsr": ["0A12-0001"],
        "wifiRtw88": split(rtw88, "0BDA", True), "wifiRtw89": [], "wifiOther": sorted(set(pci["WirelessUSBIDs"])),
        "cardReaderRealtek": split(reader, "0BDA", True), # GXFP5A8B is the name of a device in the ACPI tables. hackbook-acpi looks for it.
        "fingerprint": [i for i in pci["FingerprintSensorIDs"] if i != "GXFP5A8B"],
    }
    need("0A12-0001" in usb_groups["bluetoothOther"], "the CSR Bluetooth id has moved")
    CORRECTIONS.apply("device_groups", groups)
    CORRECTIONS.apply("device_groups", usb_groups, "usb")
    need(not set(groups["intelRaid"]) & set(groups["intelVmd"]), "an Intel id is both RAID and VMD")
    clean = lambda sets: {name: sorted(map(device_id, set(ids))) for name, ids in sets.items()}
    pairs = {"chromebook": pci["ChromebookIDs"], "thinkPadX30": pci["ThinkPadTWX30IDs"],
             "amdGenericXhci": {row[0]: row[1] for row in usb if row[0].startswith("1022")}}
    pairs = {name: {device_id(i): subsystems(value) for i, value in rows.items()} for name, rows in pairs.items()}
    symbols = sorted(set(ethernet.values()) | set(bluetooth.values()) | {
        "BluetoothIDs", "AtherosWiFiIDs", "BroadcomWiFiIDs", "IntelWiFiIDs", "rtw88WiFiIDs", "rtw89WiFiIDs",
        "WirelessUSBIDs", "RealtekCardReaderIDs", "UnsupportedUSBControllerIDs", "UnsupportedSATAControllerIDs",
        "IntelVMDIDs", "IntelSSTIDs", "ChromebookIDs", "ThinkPadTWX30IDs", "AMDUSB4NHIIDs", "FingerprintSensorIDs"})
    return table("device_groups", "Named sets of devices. A set says which device it is, not that it works.",
                 [ocs("pci_data.py", *symbols), ocs("gpu_data.py", "IntelGPUDeviceIDs", "NvidiaSupportedDeviceIDs"),
                  extract["source"]], "referenceOnly",
                 {"pci": clean(groups), "usb": clean(usb_groups), "withSubsystem": pairs,
                  "nvmeMakers": {vendor: sorted(f"{vendor}-{device.upper()}" for device in rest)
                                 for vendor, rest in extract["nvmeMakers"].items()}},
                 ["In withSubsystem, an empty list means every subsystem.",
                  "gpuNullMoth: the licence of the driver project's own list was not checked (02, question 12).",
                  "sataCtlna also has two ids of Intel RAID mode, which no driver helps (04, STO-3).",
                  "intelRaid has the ids that pci.ids names as RAID mode. An id that is not there can still be one: "
                  "then the device class 0104 says it.",
                  "sataAhci has the ids that pci.ids names as AHCI, and SATA controllers of AMD, ASMedia, Intel, JMicron, "
                  "Marvell and Samsung that it names without a mode. For those the mode was compared with the list of ids "
                  "of the ahci driver in Linux. Controllers with one id for several modes are left out.",
                  "xhciUnsupported also has the three ids 8086-7E7D, 8086-7EC0 and 8086-7F6E from the Info.plist of "
                  "XHCI-unsupported. The reference does not have them.",
                  "bluetoothIntel leaves out 8087-07DA, which is in the reference: the Info.plist of "
                  "IntelBluetoothFirmware does not take it.",
                  "bluetoothRealtek leaves out 0BDA-A728, which is in the reference: RealtekBluetoothFirmware 1.0.2 does "
                  "not take it, and the next release will.",
                  "nvmeMakers has the PCI vendors whose storage controllers are all NVMe drives in pci.ids. Behind each is "
                  "what they list besides, so an id of theirs that is new to us counts as a drive."])


def gpu_identities(pci):
    rows = {device_id(real): device_id(shown) for real, shown in pci["SpoofGPUIDs"].items()}
    CORRECTIONS.apply("gpu_identities", rows)
    return table("gpu_identities", "Graphics cards that macOS accepts only under the id of a sister model.",
                 [ocs("pci_data.py", "SpoofGPUIDs")], "referenceOnly", dict(sorted(rows.items())),
                 ["1002-665C is both a real id and a shown id. Look an id up once, never twice."])


def nvme_unsupported(pci):
    rows = {device_id(i): subsystems(value) for i, value in pci["UnsupportedNVMeSSDIDs"].items()}
    CORRECTIONS.apply("nvme_unsupported", rows)
    return table("nvme_unsupported", "NVMe drives that macOS cannot use, by id and subsystem.",
                 [ocs("pci_data.py", "UnsupportedNVMeSSDIDs")], "referenceOnly", dict(sorted(rows.items())),
                 ["An empty list means every subsystem. 144D-A808 is shared with good retail drives, so the subsystem decides."])


def audio_codecs(alc):
    rows, half = {}, []
    for codec, chip in alc["chips"].items():
        texts = {}
        for number, comment in chip["pins"]:
            need(0 <= number < 65536, f"{codec}: bad layout id")
            texts.setdefault(number, []).append(comment)
        half += [f"{codec} {number}" for number in texts if number not in chip["layouts"]]
        rows[codec] = [{"id": number, "comment": " / ".join(dict.fromkeys(comments)).replace("\N{EM DASH}", " - ")}
                       for number, comments in sorted(texts.items()) if number in chip["layouts"]]
    # FIX-34. A new version of AppleALC needs a new look at these.
    need(half == ["10EC-0233 11"], f"layouts that have pins and nothing else: {half}")
    return table("audio_codecs", "Sound chips and the layouts that AppleALC 1.9.8 has for them.", [alc["source"]],
                 "referenceOnly", dict(sorted(rows.items())),
                 ["Only for this version of AppleALC, the one in the catalogue. A test of tools/catalogue compares the "
                  "table with the real kext.",
                  "Only layouts with all parts: pins, layout and platform. Two chips have more layouts without pins of "
                  "their own (10EC-0885 and 1013-4206), and 111D-7605 has one. We leave them out.",
                  "The comment is the one next to the pins. Changed by us: a long dash is a hyphen (FIX-33)."])


def codec_revisions(alc):
    rows = {codec: chip["revisions"] for codec, chip in sorted(alc["chips"].items()) if chip["revisions"]}
    return table("codec_revisions", "Sound chips that AppleALC 1.9.8 takes only in some versions, and these versions.",
                 [alc["source"]], "referenceOnly", rows,
                 ["The number is the one that a HD Audio chip gives as its revision, in hexadecimal digits.",
                  "On another version no layout gives sound. A chip that is not here has no such limit.",
                  "Only for this version of AppleALC. A test of tools/catalogue compares the same numbers in "
                  "sources/apple_alc_extract.json with the real kext."])


def chipsets(chips, extract):
    classes = {
        "intel300": "B360 H310 H370 Q370 Z370 Z390 C242 C246 HM370 QM370 CM246 Cannon_Point-LP",
        "intel400": "B460 H410 H470 Q470 Z490 W480 H420E HM470 QM480 WM490 Comet_Lake",
        "iceLake": "Ice_Lake Ice_Lake-LP",
        "intel500": "B560 H510 H570 Q570 Z590 W580 C252 C256 R580E Rocket_Lake",
        "intel600": "B660 H610 H610E H670 Q670 Q670E R680E W680 Z690",
        "intel700": "B760 H770 Z790 C262 C266",
        "intelHedtOld": "C600/X79 C610/X99 Wellsburg",
        "intelHedtModern": "X299 C422 C621 C622 C624 C625 C626 C627 C628 Lewisburg",
        "amd300": "A300 X300 A320 B350 X370 PRO_500 300_Series", "amd400": "B450 X470 400_Series",
        "amd500": "A520 B550 X570 PRO_565 500_Series", "trx40": "TRX40 WRX80", "amdHedtModern": "TRX50 WRX90",
        "amd600": "A620 A620A B650 B650E X670 X670E PRO_665 600_Series", "amd800": "B840 B850 X870 X870E 800_Series",
    }
    named = {name.replace("_", " "): group for group, names in classes.items() for name in names.split()}
    intel, amd = chips["IntelChipsets"], chips["AMDChipsets"]
    need(set(named) <= set(intel) | set(amd), f"class for an unknown chipset: {set(named) - set(intel) - set(amd)}")
    old = intel[:intel.index("B360")]  # 5 to 200 series, with X58, X79, X99 and X299 in between.
    result = {name: named.get(name, "intelOld" if name in old else "unsupported") for name in intel + amd}
    CORRECTIONS.apply("chipsets", result)
    bridges = dict(extract["intelBridges"])
    CORRECTIONS.apply("chipsets", bridges, "bridges")
    bridges = dict(sorted(bridges.items()))
    need(set(bridges.values()) <= set(result), f"bridges without a class: {set(bridges.values()) - set(result)}")
    series = {"43B9": "X370", "43B5": "X370", "43BA": "X399", "43B6": "X399", "43B8": "A320", "43BB": "300 Series",
              "43B7": "300 Series", "43D5": "400 Series", "43C8": "400 Series", "43EC": "A520", "43EE": "500 Series",
              "43EB": "500 Series", "43F7": "600 Series", "43F6": "600 Series", "43FA": "A620", "43FC": "800 Series",
              "43FD": "800 Series"}
    data = {"byBridge": bridges, "amdSeries": {f"1022-{i}": name for i, name in sorted(series.items())},
            "amdNames": sorted(name for name in amd if name != "AMD" and not name.endswith(" Series")),
            "classes": dict(sorted(result.items())), "followsCoffeeLake": ["B365", "H310C", "H310D"]}
    return table("chipsets", "Chipset names, how to recognise them, and the settings class of each (05, section 4.1).",
                 [ocs("chipset_data.py", "IntelChipsets", "AMDChipsets"), extract["source"]], "referenceOnly", data,
                 ["amdSeries is the table of 01, section 3.2.2, which was checked against pci.ids.",
                  "8086-A2CC (B365) is not in pci.ids. It is from memory and UNCERTAIN.",
                  "X58 has no bridge of its own: see the groups intelIch10Bridge and intelX58HostBridge."])


def touchpads(pci):
    rows = pci["InputIDs"]
    elan, rmi = rows.index("ELAN001D"), rows.index("SYN1B7F")
    need((elan, rmi) == (76, 79), "the touchpad groups have moved")
    groups = {"alps": rows[:elan], "elanSmbus": rows[elan:rmi], "synapticsRmi": rows[rmi:]}
    CORRECTIONS.apply("touchpads", groups)
    need(all(re.fullmatch(r"[0-9A-Z]{7,8}", i) for ids in groups.values() for i in ids), "bad touchpad id")
    return table("touchpads", "Touchpads by ACPI name, or by USB vendor and product.", [ocs("pci_data.py", "InputIDs")],
                 "referenceOnly", {name: sorted(ids) for name, ids in groups.items()})


# Kernel versions before High Sierra that the reference uses, as public versions. Every
# release we cover is newer, so these only have to be "early enough".
OLD_KERNELS = {"10.2.0": "10.6.2", "10.3.0": "10.6.3", "10.4.0": "10.6.4", "10.6.0": "10.6.6", "11.0.0": "10.7",
               "11.3.0": "10.7.3", "11.4.0": "10.7.4", "12.2.0": "10.8.2", "12.4.0": "10.8.4", "13.0.0": "10.9",
               "13.2.0": "10.9.3", "14.0.0": "10.10", "14.1.0": "10.10.2", "14.3.0": "10.10.3", "15.0.0": "10.11",
               "15.4.0": "10.11.4", "16.0.0": "10.12", "16.1.0": "10.12.1", "16.5.0": "10.12.4", "16.6.0": "10.12.5"}
RELEASES = ["highSierra", "mojave", "catalina", "bigSur", "monterey", "ventura", "sonoma", "sequoia", "tahoe"]
TOUCH_ID = """MacBookPro13,2 MacBookPro13,3 MacBookPro14,2 MacBookPro14,3 MacBookPro15,1 MacBookPro15,2 MacBookPro15,3
 MacBookPro15,4 MacBookPro16,1 MacBookPro16,2 MacBookPro16,3 MacBookPro16,4 MacBookAir8,1 MacBookAir8,2 MacBookAir9,1""".split()
# No source we read says whether these two have Touch ID (03, section 3.6).
TOUCH_ID_UNSURE = ("MacBookAir8,1", "MacBookAir8,2")
# Models that start later than AppleModels says, because the first version was a special build (03, section 3.5).
LATER_START = {"MacBookPro15,1": "10.14", "MacBookPro15,2": "10.14"}


def release_of(version):
    parts = [int(part) for part in version.split(".")]
    return RELEASES[parts[1] - 13] if parts[0] == 10 else {11: "bigSur", 12: "monterey", 13: "ventura", 14: "sonoma",
                                                           15: "sequoia", 26: "tahoe"}[parts[0]]


def before_high_sierra(version):
    return [int(part) for part in version.split(".")] < [10, 13]


def mac_models(macs, apple):
    points = json.loads((TABLES / "macos_releases.json").read_text(encoding="utf-8"))["data"]["pointReleases"]
    public = dict(OLD_KERNELS)
    for row in points:  # The first public version with this kernel.
        public.setdefault(row["darwin"], row["macos"])
    first, last = {}, {}
    for device in macs["mac_devices"]:
        name, _cpu, _generation, _gpu, start, *end = device["args"]
        # A blank last version means "whatever the reference knows last". We write the release out.
        first[name], last[name] = start, RELEASES[int(end[0].split(".")[0]) - 17] if end else "tahoe"
    reference = dict(first)
    CORRECTIONS.apply("mac_models", first)
    CORRECTIONS.apply("mac_models", last, "maxRelease")
    version = lambda text: text.removeprefix("macOS ") if text.startswith("macOS ") else public.get(text)
    models, manual = apple["models"], apple["manualT2"]
    rows = {}
    for name in first:
        ours, theirs, start = models[name], manual.get(name), version(first[name])
        need(start, f"{name}: no public version for kernel {first[name]}")
        # With our corrections, reference and AppleModels must say the same.
        need(start == LATER_START.get(name, ours["firstVersion"]), f"{name}: first version {start}, not {ours['firstVersion']}")
        need(last[name] == release_of(ours["lastVersion"]), f"{name}: ends with {last[name]}, not {ours['lastVersion']}")
        row = {"maxRelease": last[name], "minMacos": start, "hasTouchId": name in TOUCH_ID}
        # The manual has the T2 models. For the others, two sources that differ must both mean "before High Sierra".
        known = version(reference[name]) or reference[name]  # Macmini6,2 has a public version there (FIX-24).
        need(theirs or known == start or before_high_sierra(known) and before_high_sierra(start),
             f"{name}: the sources disagree about a version that matters ({known} and {start})")
        need(ours.get("secureBootModel") == (theirs or {}).get("secureBootModel"), f"{name}: two T2 names")
        if theirs:
            need(theirs["firstVersion"] == ours["firstVersion"], f"{name}: the manual says {theirs['firstVersion']}")
            row["secureBootModel"] = theirs["secureBootModel"]
        row["boardIds"] = ours["boardIds"]
        row["evidence"] = "uncertain" if name in TOUCH_ID_UNSURE else "verified"
        rows[name] = row
    need({name for name, row in rows.items() if row["maxRelease"] == "tahoe"} ==
         {"MacBookPro16,1", "MacBookPro16,2", "MacBookPro16,4", "MacPro7,1", "iMac20,1", "iMac20,2"},
         "the macOS 26 models are not the six on Apple's list")
    boards = [board for row in rows.values() for board in row["boardIds"]]
    need(len(boards) == len(set(boards)), "two models share a board id")
    need(set(TOUCH_ID) | set(manual) | set(LATER_START) <= set(rows), "a model with a T2 chip or Touch ID is missing")
    return table("mac_models", "Mac models and the macOS versions they can run. No serial numbers.",
                 [apple["source"], apple["manual"], ocs("mac_model_data.py", "mac_devices")], "verified",
                 dict(sorted(rows.items())),
                 ["Board ids, first and last versions: AppleModels in OpenCorePkg. The converter compares them with the "
                  "reference and stops at every difference that corrections.json does not name.",
                  "The evidence is about the releases that we cover. For some old models the sources name different "
                  "first versions before High Sierra (FIX-32), which changes no answer.",
                  "AppleModels sometimes gives the first version of a later edition with the same name. That is the "
                  "careful side: the model is never offered for a version that is too old for it.",
                  "Models with a T2 chip: first version and secureBootModel are the same in AppleModels and in the "
                  "OpenCore manual.",
                  "maxRelease of the six macOS 26 models: Apple's compatibility page (03, section 3.5).",
                  "hasTouchId: 03, section 3.6. UNCERTAIN for MacBookAir8,1 and MacBookAir8,2."])


def build():
    pci, gpu = Dataset("pci_data.py"), Dataset("gpu_data.py")
    extract = json.loads(EXTRACT.read_text(encoding="utf-8"))
    apple = json.loads(APPLE_MODELS.read_text(encoding="utf-8"))
    alc = json.loads(APPLE_ALC.read_text(encoding="utf-8"))
    made = [cpu_generations(Dataset("cpu_data.py")), gpus(gpu, extract), device_groups(pci, gpu, extract),
            gpu_identities(pci), nvme_unsupported(pci), audio_codecs(alc),
            codec_revisions(alc), chipsets(Dataset("chipset_data.py"), extract), touchpads(pci), mac_models(Dataset("mac_model_data.py"), apple)]
    need(not CORRECTIONS.open, f"corrections that changed nothing: {sorted(CORRECTIONS.open)}")
    files = {f"{name}.json": dump(content) + "\n" for name, content in made}
    files["LICENSE-OpCore-Simplify.txt"] = (REFERENCE / "LICENSE").read_text(encoding="utf-8")
    return files


def main():
    args = argparse.ArgumentParser(description="Convert the reference tables. See the top of this file.")
    args.add_argument("--check", action="store_true", help="compare only, write nothing")
    args.add_argument("--pci-ids", metavar="FILE", help="refresh the extract from this copy of pci.ids first")
    args.add_argument("--apple-models", metavar="FOLDER", help="refresh the extract from this copy of OpenCorePkg first")
    args.add_argument("--apple-alc", metavar="FOLDER", help="refresh the extract from this copy of AppleALC first")
    args = args.parse_args()
    head = (REFERENCE / ".git" / "refs" / "heads" / "main").read_text().strip()
    need(head == COMMIT, f"the reference is at {head}, the tables were reviewed for {COMMIT}")
    if args.pci_ids:
        extract_pci_ids(args.pci_ids)
    if args.apple_models:
        extract_apple_models(args.apple_models)
    if args.apple_alc:
        extract_apple_alc(args.apple_alc)
    changed = []
    for name, text in build().items():
        path = TABLES / name
        if not path.exists() or path.read_text(encoding="utf-8") != text:
            changed.append(name)
            if not args.check:
                path.write_text(text, encoding="utf-8")
    print("changed:" if changed else "nothing changed", *changed)
    return 1 if args.check and changed else 0


if __name__ == "__main__":
    try:
        CORRECTIONS = Corrections()
        sys.exit(main())
    except Problem as problem:
        sys.exit(f"stopped, nothing written: {problem}")
