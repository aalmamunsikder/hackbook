"""Writes a made-up Linux system into a folder, for the real check of Hackbook. No value comes from a real PC."""
import shutil
from pathlib import Path

Z = "pci0000:00"
EFI, DATA, LINUX = ("c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7", "0fc63daf-8483-4772-8e79-3d69d8477de4")

# The same parts of the main board, two generations earlier.
SKYLAKE = {"8086:3ec2": "8086:191f", "8086:a36d": "8086:a12f", "8086:a352": "8086:a102", "8086:a305": "8086:a145", "8086:a348": "8086:a170", "8086:15bc": "8086:15b8"}

# An AMD main board instead.
AMD = {"8086:3ec2": "1022:1480", "8086:1901": "1022:1483", "8086:a36d": "1022:149c", "8086:a352": "1022:7901", "8086:a305": "1022:790e", "8086:a348": "1022:1487", "8086:15bc": "10ec:8168"}


def firmware():
    """A small DSDT: six processor cores, and a PCI bridge with a clock. The same as in engine/prepare/src/tests/firmware.rs."""
    def sized(op, body):
        n = len(body)
        length = bytes([n + 1]) if n < 63 else bytes([0x40 | (n + 2) & 15, (n + 2) >> 4])
        return op + length + body

    def number(n):
        return bytes([n]) if n < 2 else b"\x0c" + n.to_bytes(4, "little")

    def eisa(name):
        letters = 0
        for c in name[:3]:
            letters = letters << 5 | ord(c) - 0x40
        return number(int.from_bytes((letters << 16 | int(name[3:], 16)).to_bytes(4, "big"), "little"))

    def value(name, data):
        return b"\x08" + name + data

    def device(name, *members):
        return sized(b"\x5b\x82", name + b"".join(members))

    def bus(body):
        return sized(b"\x10", b"\\_SB_" + body)

    cores = b"".join(sized(b"\x5b\x83", b"PR0%d" % i + bytes([i, 0x10, 0x18, 0, 0, 6])) for i in range(6))
    bridge = device(b"LPCB", value(b"_ADR", number(0x1f0000)), device(b"RTC_", value(b"_HID", eisa("PNP0B00"))))
    body = bus(cores) + bus(device(b"PCI0", value(b"_HID", eisa("PNP0A08")), value(b"_CID", eisa("PNP0A03")), bridge))
    table = bytearray(b"DSDT" + (36 + len(body)).to_bytes(4, "little") + b"\2\0FAKEPCMADE UP " + b"\1\0\0\0TEST\1\0\0\0" + body)
    table[9] = -sum(table) & 255
    return bytes(table)


def saved(root, found):
    """For Windows: what Hackbook has found in such a PC, and its firmware. `found` comes from
    `cargo run -p hackbook-detect --example show <folder of desktop()> -- --json`."""
    tables = Path(root) / "sys/firmware/acpi/tables"
    tables.mkdir(parents=True)
    (tables / "DSDT").write_bytes(firmware())
    shutil.copy(found, Path(root) / "made-up-pc.json")


def desktop(root, card="1002:73ff", name="Navi 23 [Radeon RX 6600]", raid=False, chassis=3, uefi=True, skylake=False, amd=False, wifi=None, count=True, usb=(), third=False, seller="System manufacturer", laptop=False, new=False, inside=None, sleep=None):
    """A Coffee Lake desktop (or a Skylake or AMD one) with a graphics card, an SSD with Windows, an SSD with the running system and a cable.
    `wifi`: the ids of a Wi-Fi card. `count` = False: nobody can count the cores. `usb`: devices built in, as (ids, name). `third`: one more SSD with files.
    `seller`: who made the PC. OpenCore writes its own name there. `laptop`: the graphics are in the processor and drive a built-in screen.
    `inside`: the graphics in the processor beside the card, as (ids, name).
    `sleep`: the kinds of sleep that Linux offers, as in /sys/power/mem_sleep. "[s2idle]" is a PC without deep sleep.
    `new`: a gaming laptop of 2023, with an NVIDIA card beside them and two NVMe drives. One of these is known to crash macOS."""
    chassis = 10 if laptop else chassis
    root = Path(root)

    def write(path, text):
        file = root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(text if isinstance(text, bytes) else text.encode())

    def files(folder, **values):
        for key, value in values.items():
            write(f"{folder}/{key.replace('__', '/')}", f"{value}\n")

    def link(path, to):  # relative like the real ones: a path from "/" would lead into the PC that runs the test
        file = root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.symlink_to("../" * path.count("/") + to)

    def pci(where, ids, kind):
        vendor, device = ids.split(":")
        files(f"sys/devices/{where}", vendor="0x" + vendor, device="0x" + device, **{"class": "0x" + kind}, subsystem_vendor="0x1234", subsystem_device="0x5678", revision="0x02")
        link(f"sys/bus/pci/devices/{where.rsplit('/')[-1]}", f"sys/devices/{where}")

    def disk(block, where, number, gb, model, parts):
        full = f"sys/devices/{where}/{block}"
        files(full, size=gb * 1953125, dev=f"8:{number}", removable=0, queue__rotational=0, device__model=model[:16])
        link(f"sys/block/{block}", full)
        link(f"sys/class/block/{block}", full)
        write(f"run/udev/data/b8:{number}", "E:ID_MODEL_ENC=" + model.replace(" ", "\\x20") + "\nE:ID_PART_TABLE_TYPE=gpt\n")
        for i, (kind, content, size) in enumerate(parts, 1):
            files(f"{full}/{block}{i}", partition=i, size=size * 1953125, dev=f"8:{number + i}")
            link(f"sys/class/block/{block}{i}", f"{full}/{block}{i}")
            link(f"sys/dev/block/8:{number + i}", f"{full}/{block}{i}")
            write(f"run/udev/data/b8:{number + i}", f"E:ID_PART_ENTRY_TYPE={kind}\nE:ID_FS_TYPE={content}\n")

    files("sys/class/dmi/id", chassis_type=chassis, sys_vendor=seller, product_name="System Product Name", board_vendor="ASUSTeK COMPUTER INC.", board_name="EXAMPLE B550" if amd else "EXAMPLE Z170" if skylake else "EXAMPLE Z390", bios_vendor="Example", bios_version="F1", bios_date="03/04/2021")
    cpu, cores = "", 8 if amd else 4 if skylake else 6
    model, brand, stepping = (33, "AMD Ryzen 7 5800X 8-Core Processor", 0) if amd else (94, "Intel(R) Core(TM) i7-6700K CPU @ 4.00GHz", 3) if skylake else (158, "Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz", 10)
    if laptop:
        cores, model, brand, stepping = 2, 78, "Intel(R) Core(TM) i7-6600U CPU @ 2.60GHz", 3
    if new:
        cores, model, brand, stepping = 10, 186, "13th Gen Intel(R) Core(TM) i7-13620H", 2
    maker, family = ("AuthenticAMD", 25) if amd else ("GenuineIntel", 6)
    for thread in range(cores * 2):
        cpu += (f"processor\t: {thread}\nvendor_id\t: {maker}\ncpu family\t: {family}\nmodel\t\t: {model}\nmodel name\t: {brand}\n"
                f"stepping\t: {stepping}\nflags\t\t: fpu lm sse sse2 pni ssse3 sse4_1 sse4_2 avx avx2\n\n")
        if count:
            files(f"sys/devices/system/cpu/cpu{thread}/topology", physical_package_id=0, die_id=0, core_id=thread % cores)
    write("proc/cpuinfo", cpu)
    files("sys/devices/system/cpu", present=f"0-{cores * 2 - 1}", online=f"0-{cores * 2 - 1}")
    write("sys/firmware/dmi/entries/readme", "")
    write("sys/firmware/acpi/tables/DSDT", firmware())
    if sleep:
        write("sys/power/mem_sleep", sleep + "\n")
    if uefi:
        files("sys/firmware/efi", fw_platform_size=64)
        write("sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c", bytes([6, 0, 0, 0, 0]))
    files(f"sys/devices/{Z}/firmware_node", uid=0, path="\\_SB_.PCI0")

    gpu = f"{Z}/0000:00:02.0" if laptop else f"{Z}/0000:00:01.0/0000:01:00.0"
    for where, ids, kind in ((f"{Z}/0000:00:00.0", "8086:3ec2", "060000"), (f"{Z}/0000:00:01.0", "8086:1901", "060400"), (gpu, card, "030000"),
                             (f"{Z}/0000:00:14.0", "8086:a36d", "0c0330"), (f"{Z}/0000:00:17.0", "8086:2822" if raid else "8086:a352", "010400" if raid else "010601"),
                             (f"{Z}/0000:00:1f.0", "8086:a305", "060100"), (f"{Z}/0000:00:1f.3", "8086:a348", "040300"), (f"{Z}/0000:00:1f.6", "8086:15bc", "020000")):
        pci(where, (AMD if amd else SKYLAKE if skylake else {}).get(ids, ids), kind)
    if wifi:
        pci(f"{Z}/0000:00:1c.0/0000:02:00.0", wifi, "028000")
    maker = "Intel Corporation" if laptop else "NVIDIA Corporation" if card.startswith("10de") else "Advanced Micro Devices, Inc. [AMD/ATI]"
    write(f"run/udev/data/+pci:{gpu.rsplit('/')[-1]}", f"E:ID_VENDOR_FROM_DATABASE={maker}\nE:ID_MODEL_FROM_DATABASE={name}\n")
    files(f"sys/devices/{gpu}", boot_vga=1)
    for out, on in (("card1-eDP-1" if laptop else "card1-HDMI-A-1", True), ("card1-DP-1", False)):
        files(f"sys/devices/{gpu}/drm/card1/{out}", status="connected" if on else "disconnected", enabled="enabled" if on else "disabled", modes="1920x1080" if on else "")
        link(f"sys/class/drm/{out}", f"sys/devices/{gpu}/drm/card1/{out}")
    disk("sda", f"{Z}/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0/block", 0, 500, "EXAMPLE SSD 500", [(EFI, "vfat", 1), (LINUX, "ext4", 400)])
    disk("sdb", f"{Z}/0000:00:17.0/ata2/host1/target1:0:0/1:0:0:0/block", 16, 1000, "EXAMPLE DATA 1TB", [(EFI, "vfat", 1), ("e3c9e316-0b5c-4db8-817d-f92df00215ae", "", 0), (DATA, "ntfs", 900)])
    for slot, (ids, title) in enumerate((("15b7:5041", "WD Blue SN580 1TB"), ("1344:5410", "Micron 2200S 512GB")) if new else ()):
        where = f"{Z}/0000:00:06.{slot}/0000:{slot + 4:02x}:00.0"
        pci(f"{Z}/0000:00:06.{slot}", "8086:a74d", "060400")
        pci(where, ids, "010802")
        files(f"sys/devices/{where}/nvme/nvme{slot}", model=title)
        disk(f"nvme{slot}n1", f"{where}/nvme/nvme{slot}", 64 + 16 * slot, 1000 if slot == 0 else 512, title, [(DATA, "ntfs", 400)])
    if new:
        pci(f"{Z}/0000:00:01.0/0000:01:00.0", "10de:28a1", "030000")
        write("run/udev/data/+pci:0000:01:00.0", "E:ID_VENDOR_FROM_DATABASE=NVIDIA Corporation\nE:ID_MODEL_FROM_DATABASE=AD107M [GeForce RTX 4050]\n")
    if inside:
        ids, title = inside
        pci(f"{Z}/0000:00:02.0", ids, "030000")
        write("run/udev/data/+pci:0000:00:02.0", f"E:ID_VENDOR_FROM_DATABASE=Intel Corporation\nE:ID_MODEL_FROM_DATABASE={title}\n")
    if third:
        disk("sdc", f"{Z}/0000:00:17.0/ata3/host2/target2:0:0/2:0:0:0/block", 32, 256, "EXAMPLE MORE 256", [(EFI, "vfat", 1), (DATA, "ntfs", 200)])
    write("proc/self/mountinfo", "30 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw\n31 30 0:5 / /proc rw - proc proc rw\n")
    net = f"sys/devices/{Z}/0000:00:1f.6/net/eth0"
    files(net, carrier=1, uevent="INTERFACE=eth0", device__vendor="0x8086")
    link("sys/class/net/eth0", net)
    write("proc/asound/card0/codec#0", "Codec: Realtek ALC1220\nAddress: 0\nVendor Id: 0x10ec1168\nSubsystem Id: 0x14620001\nRevision Id: 0x100101\n"
          "Node 0x14 [Pin Complex] wcaps 0x400581: Stereo\n  Pin Default 0x01014010: [Jack] Line Out at Ext Rear\n")
    files(f"sys/devices/{Z}/0000:00:1f.3/sound/card0", id="PCH")
    link("sys/class/sound/card0", f"sys/devices/{Z}/0000:00:1f.3/sound/card0")
    for port, (ids, title) in enumerate(usb, 5):
        vendor, device = ids.split(":")
        where = f"sys/devices/{Z}/0000:00:14.0/usb1/1-{port}"
        files(where, idVendor=vendor, idProduct=device, bDeviceClass="ff", product=title, removable="fixed")
        link(f"sys/bus/usb/devices/1-{port}", where)
    return root


XHC = f"sys/devices/{Z}/0000:00:14.0"
SOCKETS = [(1, 1), (2, 2), (3, 3), (4, None), (5, None)]     # five sockets: their port on the slow hub and on the fast one


def usb_card(root, slot, ids="1b21:2142"):
    """One more USB controller, on a card behind a bridge. Gives its folder, for `sockets`."""
    root, bridge = Path(root), f"sys/devices/{Z}/0000:00:1b.{slot}"
    card = f"{bridge}/0000:{slot + 6:02x}:00.0"
    for where, (vendor, device), kind in ((bridge, ("8086", "a340"), "060400"), (card, ids.split(":"), "0c0330")):
        (root / where).mkdir(parents=True)
        for name, value in dict(vendor=vendor, device=device, **{"class": kind}, subsystem_vendor="1234", subsystem_device=f"900{slot}", revision="01").items():
            (root / where / name).write_text(f"0x{value}\n")
        (root / "sys/bus/pci/devices" / where.rsplit("/")[-1]).symlink_to("../../../../" + where)
    return card


def sockets(root, numbers=True, sure=True, pairs=SOCKETS, count=(10, 6), where=XHC, buses=(1, 2), built_in=True, type_c=()):
    """USB ports for a controller: five sockets, a camera, and ports that lead nowhere. 16 of them, so not all can be used.
    `numbers` = False: the firmware does not say which port is which. `sure` = False: it does not say what the ports that
    lead nowhere are, so the person has to try the sockets. `where` and `buses`: another controller. `type_c`: the slow
    ports of the USB-C sockets."""
    root = Path(root)
    camera = max((slow for slow, _ in pairs), default=0) + 1 if built_in else None
    port_of = lambda half, own: f"{where}/usb{buses[half]}/{buses[half]}-0:1.0/usb{buses[half]}-port{own}"

    def put(path, text):
        file = root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(f"{text}\n")

    for half, speed, ports, first in ((0, 480, count[0], 1), (1, 5000, count[1], count[0] + 1)):
        hub = f"{where}/usb{buses[half]}"
        put(f"{hub}/speed", speed)
        put(f"{hub}/maxchild", ports)
        for own in range(1, ports + 1):
            port = port_of(half, own)
            socket = any(own == pair[half] for pair in pairs)
            put(f"{port}/connect_type", "hotplug" if socket else "hardwired" if (half, own) == (0, camera) else "not used" if sure else "unknown")
            if numbers:
                put(f"{port}/firmware_node/adr", f"0x{first + own - 1:08x}")
        (root / "sys/bus/usb/devices").mkdir(parents=True, exist_ok=True)
        (root / f"sys/bus/usb/devices/usb{buses[half]}").symlink_to(f"../../../../{hub}")
    for slow, fast in pairs:
        if fast:
            for half, own, its in ((0, slow, fast), (1, fast, slow)):
                (root / port_of(half, own) / "peer").symlink_to(f"../../../usb{buses[1 - half]}/{buses[1 - half]}-0:1.0/usb{buses[1 - half]}-port{its}")
                if slow in type_c:
                    put(f"{port_of(half, own)}/connector/data_role", "host")
    if built_in:
        plug(root, buses[0], camera, "Made Up Camera", "0e")
    return root


def hub_of(root, bus):
    """The folder of all ports of one bus, whatever controller it belongs to."""
    return (Path(root) / f"sys/bus/usb/devices/usb{bus}").resolve()


def plug(root, bus, own, name="Made Up Stick", kind="08", behind=()):
    """`kind`: the class, and for a keyboard or a mouse also the two numbers after it, such as "03 01 01". `behind`: the
    names of sticks in a hub."""
    hub = hub_of(root, bus)
    device = hub / f"{bus}-{own}"
    folders = [(device, name, kind), *((device / f"{bus}-{own}.{at}", its, "08") for at, its in enumerate(behind, 1))]
    for folder, title, codes in folders:
        part = folder / f"{folder.name}:1.0"
        part.mkdir(parents=True)
        (folder / "product").write_text(title + "\n")
        for file, code in zip(("bInterfaceClass", "bInterfaceSubClass", "bInterfaceProtocol"), codes.split()):
            (part / file).write_text(code + "\n")
    (hub / f"{bus}-0:1.0/usb{bus}-port{own}/device").symlink_to(f"../../{bus}-{own}")


def unplug(root, bus, own):
    hub = hub_of(root, bus)
    (hub / f"{bus}-0:1.0/usb{bus}-port{own}/device").unlink()
    shutil.rmtree(hub / f"{bus}-{own}")
