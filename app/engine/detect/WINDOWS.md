# Reading a PC on Windows

**On real PCs with Windows this has run on very few.** What was tried there is in `docs/tested.md`. Every push runs all tests on
Windows Server 2025 there. That machine has a processor, two drives and firmware tables, but no graphics card, no
sound chip, no USB and no Bluetooth. "Documented" below means that we wrote it from what we know of Microsoft's
documentation, not that we saw it work.

## How it is built

| File | What it does | Tested on Linux |
|---|---|---|
| `src/windows.rs` | `Snapshot` (what Windows says) and `detect_snapshot`, which makes a `Detection` of it | yes, `tests/windows.rs` |
| `src/windows/raw.rs` | reads the answers that come as bytes | yes |
| `src/windows/{nodes,devices,storage}.rs` | rules for PCI, USB, sound, network, input and drives | yes |
| `src/windows/system.rs` | asks Windows and fills the snapshot | type check. On GitHub: `core/tests/this_windows.rs` |
| `host/src/windows.rs` | decides whether the hardware tables are complete | yes, `host/src/tests/windows.rs` |
| `host/src/windows/system.rs` | asks Windows for the tables | type check. On GitHub: `core/tests/this_windows.rs` |

`detect_windows()` gives the same type as `detect_linux()`. On other systems it does not exist.

The type check on Linux, from the folder `app`:

```sh
RUSTFLAGS="--cfg hackbook_check_windows" CARGO_TARGET_DIR=target/check-windows \
    cargo check --offline -p hackbook-detect -p hackbook-host
```

`windows-sys` only declares the functions of Windows, so this works on every system. It checks names,
types and the places of the fields in Microsoft's structures. It does not link, and it can't find a wrong idea
about what Windows answers. Never use this name for a build that should run.

## What is read from where

No administrator rights, no PowerShell, no other program. Drives are opened without the right to
read or write them, only to ask about them.

| What | From |
|---|---|
| Maker, model, board, firmware, shape, enabled cores | `GetSystemFirmwareTable("RSMB")` |
| UEFI or Legacy start | `GetFirmwareType` |
| Secure Boot | `HKLM\SYSTEM\CurrentControlSet\Control\SecureBoot\State`, `UEFISecureBootEnabled` |
| Repair system (Windows PE) | the key `HKLM\SYSTEM\CurrentControlSet\Control\MiniNT` |
| Processor | the CPUID instruction, `GetLogicalProcessorInformationEx`, `IsWow64Process2` |
| Devices, their ids and places | `CM_Get_Child`, `CM_Get_Sibling`, `CM_Get_DevNode_PropertyW` |
| Large memory window of a graphics card | `CM_Get_First_Log_Conf` and the functions around it |
| Screens and connectors | `QueryDisplayConfig`, `DisplayConfigGetDeviceInfo` |
| Drives | the interface `GUID_DEVINTERFACE_DISK`, `DeviceIoControl` |
| Which drives Windows uses | `FindFirstVolumeW`, `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, `HKLM\SYSTEM\Setup`, `SystemPartition` |
| Hardware tables (crate `host`) | `EnumSystemFirmwareTables("ACPI")`, `GetSystemFirmwareTable("ACPI")`, `HKLM\HARDWARE\ACPI` |
| Deep sleep | the same tables, through `hackbook_acpi::deep_sleep`. The scan itself leaves it unknown |

## What stays private

- The SMBIOS table has serial numbers and the id of the PC. `raw::names` takes out only names, and
  the bytes are dropped at once. For this reason the snapshot holds the names and not the bytes.
- Instance ids contain serial numbers and network addresses. The tree is walked from the root, so
  no id is needed. Two functions get an id or a path inside a local buffer, to find a drive or a
  graphics card again.
- `may_read` lists the kinds of device whose ids may be read. Bluetooth is not among them.
  `plain_ids` cuts the ids of input devices.
- The answer about a drive is asked for with 36 bytes. The serial number would come after them.
- The licence of Windows (`MSDM`, `SLIC`) is never asked for.

## What Windows does not tell

These stay unknown or empty. The test `windows_and_linux_agree_about_one_pc` holds this list too.

- The revision of a sound chip and what its jacks are for. Microphones of a sound processor
  (`DspMicrophones`) are not found, so a laptop that has only those is reported without a sound chip.
- Whether a network cable is plugged in. Windows tells it only together with the network address.
- Which graphics card showed the start screen, and the number of each memory window (`bars`).
- The file system of a partition. So `holds_windows` is certain only for the drive that Windows runs
  from, and "no" is rare for another drive.
- The number of an ACPI device among equal ones (`uid`).
- The ports of USB controllers. USB keys count the controllers from 1, so they differ from those of Linux.
- Whether a device can be unplugged, except when Windows says that it never can.
- With several PCI root bridges: the UEFI path of everything that is not on the first one.

Names of devices come from their drivers and can be in the language of the user.

## Hardware tables: when it stops

For tables with the same name, `GetSystemFirmwareTable` gives only the first. Most PCs have several
SSDTs. Windows keeps copies in the registry, under `SSDT`, `SSD1` to `SSD9` and `SSDA` to `SSDS`.
That layout is known from other tools, and we found no promise of Microsoft about it.

So the reading trusts neither place alone. It counts the lines of the firmware's own list (XSDT) and stops with
`AdminError::Incomplete` ("Windows gave us only a part of what we need") if

- a table that Windows has named can't be read, or its length is wrong;
- the DSDT, or both the XSDT and the RSDT, are missing;
- the registry has more or fewer SSDTs than there must be, or not the one that Windows gave;
- there are two tables of a kind that the plan looks into (`APIC`, `PSDT`).

A build never goes on with a part. It is possible that this stops on every PC. Then the way out is Linux
or a folder with a copy.

## Not verified

1. That `EnumSystemFirmwareTables` repeats equal names, and that it leaves out the DSDT. Both answers
   are handled. The virtual machine has no SSDT.
2. That it all works without administrator rights. Programs on GitHub's machine have them.
3. Any PC with several SSDTs, which is nearly every real one.
4. The layout of `HKLM\HARDWARE\ACPI`, and that a normal user may read it.
5. That a drive opened without rights answers all questions, and that the short answer of 36 bytes is
   accepted.
6. That `SystemPartition` is there, and that its path opens through `\\?\GLOBALROOT`.
7. That one device has the same number (`DEVINST`) in all functions during one scan.
8. That `QDC_ALL_PATHS` lists connectors without a screen. "No built-in screen" is only said if at
   least one such connector is in the list.
9. The texts of location paths for ACPI names, and which number `PCIROOT(...)` has on PCs with several
   root bridges.
10. How the driver for Intel VMD shows its drives. Two ways are handled.
11. The units of memory windows above 4 GB in `MEM_LARGE_DES`.

## To try on a real Windows PC

1. Run `cargo test -p hackbook-core --test this_windows -- --nocapture` there as a normal user.
2. Call `detect_windows()` as a normal user on Windows 10 and on Windows 11. Compare the result with
   the Device Manager, and with `detect_linux()` from a Linux stick on the same PC.
3. Search the result for the serial number of the PC, the name of the user, the name of the PC and
   the network address. None may be in it.
4. Try these PCs: a desktop with an AMD card, a laptop with two graphics chips and its lid closed, a
   laptop with drives behind VMD or RAID, an old PC with a Legacy start, and one with BitLocker.
5. Pair a Bluetooth keyboard and repeat step 3 with its address.
6. Compare the drives with the Disk Management of Windows: the drive of Windows, a second one, a USB
   stick and an empty card reader.
7. Read the hardware tables. Compare their number and bytes with `/sys/firmware/acpi/tables` from
   Linux on the same PC. Do this on a PC with one SSDT and on one with many.
8. Start Windows with fewer processors (`msconfig`), and check that the number of cores is not claimed.
9. Check that the folders in `%LOCALAPPDATA%\Hackbook` can't be opened by another normal user.
