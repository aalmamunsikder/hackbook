"""What the programs of a made-up macOS answer, for test builds of Hackbook on Linux: HACKBOOK_MAC names the file."""
import base64, datetime, json

OC = "nvram 4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102:"
PART = "69A8AF57-A334-4E4E-A7D7-B8D79450E169"


def plist(inside):
    return f'<plist version="1.0">{inside}</plist>'


def drive(name, bus):
    return plist(f"<dict><key>MediaName</key><string>{name}</string><key>BusProtocol</key><string>{bus}</string></dict>")


def night(wakes):
    """The sleep of last night, with moments when something on USB woke it."""
    day = datetime.datetime.now().replace(hour=0, minute=0, second=0, microsecond=0) - datetime.timedelta(minutes=50)
    at = lambda minutes: (day + datetime.timedelta(minutes=minutes)).strftime("%Y-%m-%d %H:%M:%S +0000")
    rows = [f"{at(0)} Sleep               \tEntering Sleep state due to 'Software Sleep pid=140':TCPKeepAlive=active Using AC (Charge:0%)"]
    for minutes in wakes:
        rows += [f"{at(minutes)} Wake                \tWake from Normal Sleep [CDNVA] : due to XHC1/HID Activity Using AC (Charge:0%)",
                 f"{at(minutes + 10)} Sleep               \tEntering Sleep state due to 'Idle Sleep':TCPKeepAlive=active Using AC (Charge:0%)"]
    return "\n".join([*rows, f"{at(500)} Wake                \tWake from Normal Sleep [CDNVA] : due to PWRB/UserActivity Assertion Using AC (Charge:0%)", ""])


def answers(macos="15.8.4", driver=True, wakes=(152, 245, 370), card="AMD Radeon RX 6600", start=("WD Blue SN570", "PCI-Express")):
    graphics = {"_name": card, "sppci_model": card} | ({"spdisplays_mtlgpufamilysupport": "spdisplays_metal3"} if driver else {})
    profile = {"SPDisplaysDataType": [graphics],
               "SPAudioDataType": [{"_items": [{"_name": "Built-in Output", "coreaudio_default_audio_output_device": "spaudio_yes", "coreaudio_device_output": 2,
                                                "coreaudio_device_transport": "coreaudio_device_type_builtin", "coreaudio_output_source": "Headphones"}]}],
               "SPBluetoothDataType": [{"controller_properties": {"controller_address": "00:00:00:00:00:01", "controller_state": "attrib_on"}}]}
    ports = "".join(f"<dict><key>locationID</key><integer>{0x14 << 24 | port << 20}</integer></dict>" for port in range(1, 12))
    return {
        "sw_vers -productVersion": macos,
        "sysctl -n machdep.cpu.brand_string": "Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz",
        "sysctl -n hw.model": "iMac20,1",
        OC + "opencore-version": "x\tREL-107-2026-06-01",
        OC + "boot-path": f"x\tPciRoot(0x0)/HD(1,GPT,{PART},0x28,0x64000)/x",
        "system_profiler -json SPDisplaysDataType SPAudioDataType SPBluetoothDataType": json.dumps(profile),
        "networksetup -listallhardwareports": "Hardware Port: Wi-Fi\nDevice: en1\n",
        "networksetup -getairportpower en1": "Wi-Fi Power (en1): On",
        "ioreg -a -r -c AppleUSBHostPort -d 1": plist(f"<array>{ports}</array>"),
        "pmset -g log": night(wakes),
        "diskutil info -plist /": plist("<dict><key>DeviceIdentifier</key><string>disk0s2</string></dict>"),
        "diskutil info -plist disk0": drive("WD Blue SN570", "PCI-Express"),
        "diskutil info -plist disk1": drive(*start),
        "diskutil list -plist": plist(f"<dict><key>AllDisksAndPartitions</key><array><dict><key>DeviceIdentifier</key><string>disk1</string><key>Partitions</key><array><dict><key>DiskUUID</key><string>{PART}</string></dict></array></dict></array></dict>"),
    }


STICK = "0F0F0F0F-A334-4E4E-A7D7-B8D79450E169"


def table():
    """A table of a mainboard whose method GPRW lets USB wake the PC."""
    returns = bytes([0xA4, 0x12, 6, 2, 0x0A, 1, 0x0A, 4])
    code = bytes([0x14, 6 + len(returns)]) + b"GPRW" + bytes([2]) + returns
    head = b"DSDT" + (36 + len(code)).to_bytes(4, "little") + bytes([2, 0]) + b"ALASKA" + b"A M I   " + bytes([1, 0, 0, 0]) + b"INTL" + bytes([1, 0, 0, 0])
    whole = bytearray(head + code)
    whole[9] = -sum(whole) % 256
    return bytes(whole)


def with_files(efi, stick, booted, from_stick=False):
    """The same PC, whose startup files are in the folder `efi` after the password, and on a stick that is `stick` or None."""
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
        "ioreg -a -r -c AppleACPIPlatformExpert -d 1": plist(f"<array><dict><key>ACPI Tables</key><dict><key>DSDT</key><data>{base64.b64encode(table()).decode()}</data></dict></dict></array>"),
        OC + "boot-path": f"x\tPciRoot(0x0)/HD(1,GPT,{STICK if from_stick else PART},0x28,0x64000)/x",
    }


def write(file, files=None, **more):
    """A new file takes the place of the old one at once, so Hackbook never reads half of it."""
    new = file.with_suffix(".new")
    new.write_text(json.dumps(answers(**more) | (with_files(**files) if files else {})))
    new.rename(file)
