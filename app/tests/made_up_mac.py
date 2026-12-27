"""What the programs of a made-up macOS answer, for test builds of Hackbook on Linux: HACKBOOK_MAC names the file."""
import base64, datetime, json, pathlib, plistlib

OC = "nvram 4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102:"
PART = "69A8AF57-A334-4E4E-A7D7-B8D79450E169"


def plist(inside):
    return f'<plist version="1.0">{inside}</plist>'


def drive(name, bus):
    return plist(f"<dict><key>MediaName</key><string>{name}</string><key>BusProtocol</key><string>{bus}</string></dict>")


def clock():
    """Now, in a part of the world where it is about 10 in the morning. So last night is over, whenever the tests run."""
    now = datetime.datetime.now(datetime.timezone.utc)
    return now.astimezone(datetime.timezone(datetime.timedelta(hours=(10 - now.hour + 11) % 24 - 11)))


def midnight():
    return clock().replace(hour=0, minute=0, second=0, microsecond=0)


def night(wakes):
    """The sleep of last night, with moments when something on USB woke it."""
    day = midnight() - datetime.timedelta(minutes=50)
    at = lambda minutes: (day + datetime.timedelta(minutes=minutes)).strftime("%Y-%m-%d %H:%M:%S %z")
    # What will wake it later. A real one writes this down each time it goes to sleep.
    later = lambda minutes: f"{at(minutes)} Wake Requests       \t[process=powerd request=Maintenance deltaSecs=3600]"
    rows = [f"{at(0)} Sleep               \tEntering Sleep state due to 'Software Sleep pid=140':TCPKeepAlive=active Using AC (Charge:0%)", later(0)]
    for minutes in wakes:
        rows += [f"{at(minutes)} Wake                \tWake from Normal Sleep [CDNVA] : due to XHC1/HID Activity Using AC (Charge:0%)",
                 f"{at(minutes + 10)} Sleep               \tEntering Sleep state due to 'Idle Sleep':TCPKeepAlive=active Using AC (Charge:0%)", later(minutes + 10)]
    return "\n".join([*rows, f"{at(500)} Wake                \tWake from Normal Sleep [CDNVA] : due to PWRB/UserActivity Assertion Using AC (Charge:0%)", ""])


def no_waking(before=60, ahead=0):
    """A sleep of 8 hours that ended with a new start: the log of macOS says nothing about what went wrong.
    It began `before` minutes before midnight, or `ahead` minutes from now."""
    start = clock() + datetime.timedelta(minutes=ahead) if ahead else midnight() - datetime.timedelta(minutes=before)
    at = lambda minutes: (start + datetime.timedelta(minutes=minutes)).strftime("%Y-%m-%d %H:%M:%S %z")
    return f"{at(0)} Sleep               \tEntering Sleep state due to 'Clamshell Sleep':TCPKeepAlive=active Using Batt (Charge:81%)\n{at(480)} Start               \tpowerd process is started\n"


def hibernation(on, laptop=True):
    """How macOS sleeps, for each power source."""
    battery = f"Battery Power:\n Sleep On Power Button 1\n standby              {on}\n hibernatemode        {3 * on}\n powernap             1\n displaysleep         2\n"
    return (battery if laptop else "") + f"AC Power:\n Sleep On Power Button 1\n autopoweroff         {on}\n standby              {on}\n hibernatemode        {3 * on}\n displaysleep         10\n"


def sleeps(laptop=True, typed=True):
    """A PC that hibernates, and what its settings are after the password was typed: for the change and for the way back."""
    ask = lambda now: ('osascript -e do shell script "/usr/bin/pmset ' + (f"-b hibernatemode {3 * now} standby {now} " if laptop else "") + f"-c hibernatemode {3 * now} standby {now} autopoweroff {now}"
                       + '" with prompt "Hackbook wants to change how this PC sleeps." with administrator privileges')
    on, off = hibernation(1, laptop), hibernation(0, laptop)
    return {"pmset -g custom": on} | ({ask(0): "off", "off pmset -g custom": off, ask(1): "on", "on pmset -g custom": on} if typed else {})


def answers(macos="15.8.4", driver=True, wakes=(152, 245, 370), card="AMD Radeon RX 6600", start=("WD Blue SN570", "PCI-Express"), sockets=11, model="iMac20,1", log=None, also=()):
    graphics = {"_name": card, "sppci_model": card} | ({"spdisplays_mtlgpufamilysupport": "spdisplays_metal3"} if driver else {})
    profile = {"SPDisplaysDataType": [graphics],
               "SPAudioDataType": [{"_items": [{"_name": "Built-in Output", "coreaudio_default_audio_output_device": "spaudio_yes", "coreaudio_device_output": 2,
                                                "coreaudio_device_transport": "coreaudio_device_type_builtin", "coreaudio_output_source": "Headphones"}]}],
               "SPBluetoothDataType": [{"controller_properties": {"controller_address": "00:00:00:00:00:01", "controller_state": "attrib_on"}}]}
    ports = "".join(f"<dict><key>locationID</key><integer>{0x14 << 24 | port % 16 << 20}</integer></dict>" for port in range(1, sockets + 1))
    return {
        "sw_vers -productVersion": macos,
        "sysctl -n machdep.cpu.brand_string": "Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz",
        "sysctl -n hw.model": model,
        "date +%z": clock().strftime("%z"),
        OC + "opencore-version": "x\tREL-107-2026-06-01",
        OC + "boot-path": f"x\tPciRoot(0x0)/HD(1,GPT,{PART},0x28,0x64000)/x",
        "system_profiler -json SPDisplaysDataType SPAudioDataType SPBluetoothDataType": json.dumps(profile),
        "networksetup -listallhardwareports": "Hardware Port: Wi-Fi\nDevice: en1\n",
        "networksetup -getairportpower en1": "Wi-Fi Power (en1): On",
        "ioreg -a -r -c AppleUSBHostPort -d 1": plist(f"<array>{ports}</array>"),
        "pmset -g log": log or night(wakes),
        "diskutil info -plist /": plist("<dict><key>DeviceIdentifier</key><string>disk0s2</string></dict>"),
        "diskutil info -plist disk0": drive("WD Blue SN570", "PCI-Express"),
        "diskutil info -plist disk1": drive(*start),
        "diskutil list -plist": plist(f"<dict><key>AllDisksAndPartitions</key><array><dict><key>DeviceIdentifier</key><string>disk1</string><key>Partitions</key><array><dict><key>DiskUUID</key><string>{PART}</string></dict></array></dict></array></dict>"),
        **dict(also),
    }


STICK = "0F0F0F0F-A334-4E4E-A7D7-B8D79450E169"


def table():
    """A table of a mainboard whose method GPRW lets USB wake the PC."""
    returns = bytes([0xA4, 0x12, 6, 2, 0x0A, 1, 0x0A, 4])
    code = bytes([0x14, 6 + len(returns)]) + b"GPRW" + bytes([2]) + returns
    head = b"DSDT" + (36 + len(code)).to_bytes(4, "little") + bytes([2, 0]) + b"ALASKA" + b"A M I   " + bytes([1, 0, 0, 0]) + b"INTL" + bytes([1, 0, 0, 0])
    return summed(head + code)


def summed(whole):
    """The bytes of a table have the sum 0."""
    whole = bytearray(whole)
    whole[9] = 0
    whole[9] = -sum(whole) % 256
    return bytes(whole)


def tables(place):
    """The tables as macOS gets them from OpenCore, with the changes in the startup files at `place`."""
    oc = pathlib.Path(place) / "EFI/OC"
    try:
        acpi = plistlib.loads((oc / "config.plist").read_bytes())["ACPI"]
    except (OSError, KeyError, plistlib.InvalidFileException):
        acpi = {}
    first = table()
    for patch in acpi.get("Patch", []):
        if patch.get("Enabled") and patch.get("Find"):
            first = first.replace(patch["Find"], patch["Replace"])
    more = [(oc / "ACPI" / one["Path"]).read_bytes() for one in acpi.get("Add", []) if one.get("Enabled") and (oc / "ACPI" / one["Path"]).is_file()]
    # OpenCore leaves out what is no table.
    more = [one for one in more if len(one) >= 36 and sum(one) % 256 == 0]
    named = [("DSDT", summed(first)), *((f"SSDT-{n}", one) for n, one in enumerate(more, 1))]
    return plist("<array><dict><key>ACPI Tables</key><dict>" + "".join(f"<key>{name}</key><data>{base64.b64encode(one).decode()}</data>" for name, one in named) + "</dict></dict></array>")


def with_files(efi, stick, booted, from_stick=False, tells=True):
    """The same PC, whose startup files are in the folder `efi` after the password, and on a stick that is `stick` or None.
    `tells` = False: OpenCore does not say where it was started from."""
    part = lambda name, content, uuid, place="": f"<dict><key>DeviceIdentifier</key><string>{name}</string><key>Content</key><string>{content}</string><key>DiskUUID</key><string>{uuid}</string>{f'<key>MountPoint</key><string>{place}</string>' if place else ''}</dict>"
    disk = lambda name, *parts: f"<dict><key>DeviceIdentifier</key><string>{name}</string><key>Partitions</key><array>{''.join(parts)}</array></dict>"
    disks = lambda place: plist("<dict><key>AllDisksAndPartitions</key><array>" + disk("disk0", part("disk0s1", "EFI", PART, place), part("disk0s2", "Apple_APFS", "2" + PART[1:])) + (disk("disk2", part("disk2s1", "DOS_FAT_32", STICK, stick)) if stick else "") + "</array></dict>")
    prompt = 'do shell script "/usr/sbin/diskutil mount disk0s1" with prompt "Hackbook wants to open the startup files of this PC." with administrator privileges'
    return {
        "diskutil list -plist": disks(""), "open diskutil list -plist": disks(efi),
        "diskutil info -plist disk0s1": plist("<dict/>"), "open diskutil info -plist disk0s1": plist(f"<dict><key>MountPoint</key><string>{efi}</string></dict>"),
        "diskutil info -plist disk2": drive("SanDisk Ultra", "USB"),
        "osascript -e " + prompt: "mounted",
        "sysctl -n kern.boottime": f"{{ sec = {booted}, usec = 1 }} Thu",
        "softwareupdate --list": "* Label: macOS Sequoia 15.8.5-24H510\n\tTitle: macOS Sequoia 15.8.5, Version: 15.8.5, Size: 1573241KiB, Recommended: YES, Action: restart, \n",
        "ioreg -a -r -n IOHDACodecDevice -d 1": plist("<array><dict><key>IOHDACodecVendorID</key><integer>283904151</integer></dict></array>"),
        "ioreg -a -r -c AppleACPIPlatformExpert -d 1": tables(stick if from_stick and stick else efi),
        OC + "boot-path": f"x\tPciRoot(0x0)/HD(1,GPT,{STICK if from_stick else PART},0x28,0x64000)/x" if tells else None,
    }


def write(file, files=None, **more):
    """A new file takes the place of the old one at once, so Hackbook never reads half of it."""
    new = file.with_suffix(".new")
    all_of_it = answers(**more) | (with_files(**files) if files else {})
    new.write_text(json.dumps({name: answer for name, answer in all_of_it.items() if answer is not None}))
    new.rename(file)
