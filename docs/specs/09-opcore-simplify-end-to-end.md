# 09. How OpCore Simplify works, end to end

Studied version: commit 14a09b8 (2026-12-19), folder `OpCore-Simplify/`, read only. Date of this study: 2026-12-22. Two people checked it on the same day. Their corrections are in the text, and section 7 has the state of each gap that evening.

**How we know this.**
- READ: the main program and its logic files were read. The data tables and the internals of the scope repair (`acpi_scope.py`) were only sampled.
- RAN: one made-up PC (i7-6700K, RX 6600, ALC1220, Intel cable network, SATA) was taken through the real program in a scratch copy, from the report to the finished folder, for macOS Tahoe and Sequoia. There was no network in this run. The ACPI compiler, the serial number tool, the OpenCore files and two drivers were stand-ins, so the content of the compiled ACPI files was not checked.
- The checks: 113 single claims were read again in both programs, and Hackbook's engine was run with 44 made-up PCs. 89 claims are right, 24 only in part, none is wrong as a whole.
- Nothing here was started on a real PC.

## 1. The whole way in one table

| # | Step | What the program does | What the person must do |
|---|---|---|---|
| 1 | Start | Looks for a newer version of itself and replaces its files | Install Python if it is missing |
| 2 | Hardware report | Windows: downloads Hardware Sniffer, which writes `Report.json` and a copy of the PC's ACPI tables. Linux and macOS: cannot make a report | Press E, or drag a report made on Windows |
| 3 | Compatibility | Works out a lowest and highest macOS for each part, and the common range | Read a list, press Enter |
| 4 | macOS version | Suggests the newest one that all parts can use | Press Enter or type a number |
| 5 | Parts to use | Switches off what macOS cannot use | Choose if there are several graphics cards, Wi-Fi or Bluetooth devices |
| 6 | Mac model | Chooses the Mac the PC pretends to be | Nothing |
| 7 | ACPI fixes | Chooses from 25 fixes | Drag the ACPI folder if step 2 did not make one |
| 8 | Drivers | Chooses from 96 drivers | Answer questions for Intel Wi-Fi, some AMD cards, unsupported drivers |
| 9 | Main menu | Shows the choices | Change something (optional), then choose 6, Build |
| 10 | Downloads | Fetches OpenCore, drivers and patches | Wait |
| 11 | Build | Five steps, see section 3 | Choose a sound number, and allow reading Wi-Fi passwords for one Wi-Fi driver |
| 12 | After | Shows BIOS settings, opens the folder | BIOS, USB mapping with two other tools, make the USB installer, copy the folder, install, find errors |

The seven inputs that decide everything: the report, the ACPI tables, the macOS version, the switched off parts, the Mac model, the ticked ACPI fixes, the ticked drivers.

## 2. How it decides

### 2.1 Compatibility (`compatibility_checker.py`)
- Processor: only the SSE4 level counts. Without SSE4 the program ends.
- Graphics: rules per device number and generation. Each card gets a normal range and a second range that needs OpenCore Legacy Patcher.
- Storage: ends if Intel VMD is on. Some NVMe drives are known as bad.
- Sound, network, Bluetooth, fingerprint and card readers: lists of known device numbers.
- Suggested version: the highest normal version, lowered by graphics, network, Bluetooth and card reader limits. Never a beta. Drives do not count, so it can suggest a version in which the drive has no driver.
- The check for screens that are only on VGA is also true if the report names no screen at all.

### 2.2 Mac model (`smbios.py`)
- Starts from a default (MacBookPro16,2 for laptops, iMacPro1,1 for desktops before macOS 26, MacPro7,1 from 26), then changes it by processor, graphics and core count.
- Serial number: from Acidanthera's `macserial`. The network address and the unique number are random.
- If macOS does not support the chosen Mac, a patch skips Apple's model check.

### 2.3 ACPI fixes (`acpi_guru.py`, based on CorpNewt's SSDTTime)
It reads the PC's own tables with Intel's compiler `iasl`, searches the text, writes small new tables and compiles them.

| Group | Fixes | Used when |
|---|---|---|
| Always | FakeEC, USBX | Every PC (USBX only for Mac models with known values) |
| Processor | PLUG, or PM (Legacy) | PM for Sandy and Ivy Bridge, PLUG for all others, AMD too |
| Laptop | PNLF, ALS, BATP, XOSI | Backlight, light sensor, battery test, pretending to be Windows |
| Touchpad | GPI0 | Intel laptops with an I2C device |
| Clock | RTCAWAC, FixHPET, RTC0 | New Intel and AMD, old laptops, workstation boards |
| Bus | BUS0, MCHC | Intel |
| Board | PMC, USB Reset, UNC, APIC, IMEI, CMOS | By chipset or maker |
| Special | Surface, WMIS, RMNE | Surface, Lenovo Yoga, no built-in network |
| Switch off | Disable Devices | Unsupported graphics, Wi-Fi, NVMe |
| Only by hand | PRW | Wake problems |

All new tables act only when macOS asks (`_OSI ("Darwin")`), but renames change the tables for every system started through OpenCore. It also repairs `Scope` errors that stop macOS from reading a table, with its own reader for the compiled tables, and checks that the patches give exactly the expected result.

### 2.4 Drivers (`kext_maestro.py`)
- Always: Lilu, VirtualSMC, USBToolBox with a general USB map.
- By part: processor sensors, graphics, sound, network, Wi-Fi, Bluetooth, touchpad, card reader, USB controllers.
- Each driver has a macOS range, needs (added automatically) and a group in which only one can be used.
- A driver outside its range is offered as "force load".
- The load order comes from the needs written in each driver's own `Info.plist`.

### 2.5 Settings (`config_prodigy.py`)
Starts from OpenCore's `Sample.plist` and changes: memory quirks by chipset, graphics values by generation, processor disguise for unsupported models, start arguments, security settings, drivers and the Mac identity. AMD, Aquantia and hybrid Intel PCs get kernel patches from three GitHub projects.

## 3. Downloads and build

**Downloads (`gathering_files.py`)**
- OpenCore: a fixed version from the author's own fork, checked by SHA-256.
- 22 drivers: fixed links. Only two of them have a hash (CtlnaAHCIPort, SATA-unsupported).
- Most others: the newest automatic build from Dortania's list, with a hash. The rest: the newest GitHub release, with a hash only if the page shows one.
- Without a hash the file is used anyway: OcBinaryData, the kernel patches and most fixed links.
- If the kernel patches can't be downloaded, it prints a message, waits for Enter and goes on. The finished folder for an AMD PC then has no patches.
- Two drivers are not on GitHub: NootRX and NullEthernet.
- Files stay in `OCK_Files` and are used again if nothing changed.

**Build (`OpCore-Simplify.py`)**
1. Empties `Results` and copies the OpenCore base into it.
2. Runs every ticked ACPI fix and collects tables, removals and patches.
3. Copies the drivers, reads their `Info.plist` and writes the load order.
4. Writes `config.plist`.
5. Removes unused drivers, pictures and tools.

It never runs OpenCore's checker `ocvalidate`, and it does not make a USB stick.

## 4. The followed PC

The person answers: 1, report file, Enter, version, ACPI folder, graphics driver, 6, sound number, Enter, Enter. Suggested version: Tahoe 26.

| Point | OpCore Simplify (Sequoia) | Hackbook (Sequoia) |
|---|---|---|
| Mac model | iMacPro1,1 | the same |
| Start arguments | `-v debug=0x100 keepsyms=1 agdpmod=pikera` | the same |
| Memory quirks | | all the same |
| Kernel quirks | | all the same |
| Drivers | 10 | the same 10 parts, with IntelMausi instead of IntelMausiEthernet |
| ACPI | EC, PLUG, USBX, BUS0 | EC, PLUG, USBX |
| Sound number | random: 3, 5, 7 and 15 were all seen as default | 1, always |
| System Integrity Protection | partly off | on |
| Drive driver check (APFS) | off | on |
| Start menu | pictures | plain |

Two programs written separately agree on almost all important settings. That is a good sign, not proof that the PC starts.

In this run BUS0 was written for a device `SBUS` that the PC's table does not contain. The name is assumed because the search looks in the wrong place.

## 5. Weak points

1. **Random sound number.** The default is `random.choice` of the recommended ones, new on every build.
2. **Security is lowered for everyone.** System Integrity Protection is partly off and the check of old drive drivers is off, whether needed or not.
3. **Files without a hash are used.**
4. **Two builds on two days can differ**, because drivers and patches are the newest ones.
5. **Changing the macOS version (menu 2) does not choose the ACPI fixes again**, although the switched off parts can change.
6. **The result is not checked** with `ocvalidate`. If the ACPI compiler fails, the new table is only switched off, but its renames stay.
7. **Some ACPI searches never match**, for example the search for IMEI and SMBus (06, section on errors).
8. **Saved Wi-Fi passwords** can be written into a driver as plain text (only itlwm).
9. **Hard for beginners:** driver names, number menus, ProperTree, USBToolBox and a separate tool for the installer.
10. **No report on Linux or macOS.**

## 6. What Hackbook does with this

**Take over**
- The wide choice of drivers, from their authors on GitHub. macOS itself can't come from there, only from Apple.
- Files kept on the PC for the next build.
- A list of BIOS settings, and what to do next.
- Telling the person what will not work, before the build.
- Later: repair of `Scope` errors. Hackbook has none.

**Do better**
- Fixed, known versions with a hash for every file. Renewing the list from GitHub is planned, and needs signing keys first. A new list can only change versions of drivers that the app knows: rules, the OpenCore version and the AMD patches need a new app.
- The most likely sound number first, chosen by the words of its author, then "No sound? Try the next one". The numbers come from the AppleALC version that we use.
- Security stays on unless a part needs it off.
- `ocvalidate` runs before the result is shown.
- The report is made by the app itself.
- No driver names in questions.

**Leave out**
- Replacing the program's files silently, forcing drivers, collecting saved passwords, experimental graphics drivers, menus for ACPI and drivers.

## 7. Gaps in Hackbook, and their state

Found by this study and its two checks on 2026-12-22. "State" is what the code did that evening at 20:35. Other work was going on, so look at the code before you start on a gap. **Done** means that code and tests exist, not that it was tried on a real PC. The ids are those of the study: KC = drivers and settings, DL = downloads.

### 7.1 Flow and questions

| Gap | State |
|---|---|
| Notices about Wi-Fi, sound, USB and the BIOS were never shown | Done. Page "Your Startup Files" and `START HERE.html` |
| No BIOS list and no next step for a real PC | Done |
| Versions that Hackbook can't build were refused only at the end, after the password: missing drivers and `.efi` files, community graphics drivers, Legacy Patcher, Legacy start, workstation processors, Tahoe on AMD | Done. `prepare::rehearse` goes through the real steps at the check. Only problems that the ACPI tables show can still come later |
| One missing touchpad, Bluetooth or spare Wi-Fi driver stopped the build | Done. It is left out with a notice. A driver that macOS needs to start, or the best way to the internet, still stops |
| No way to try another sound number or another start setting | Done. Up to three sound numbers and the other alternatives. Not there: rebuilding the USB ports (ACPI-9), one setting for older workstation boards (KC-22) |
| Hackbook read hardware only on Linux | Partly. The check for Windows is written and was never run there. Files can't be made on Windows yet |
| No help for USB ports | Open. There is a notice, but no port check of our own |
| The number of cores is unknown for some processors | Done. The app asks for it, with a way to find it |
| No USB stick, no macOS from Apple | Open. Waits for legal advice (00, B15) |

### 7.2 Drivers and downloads

| Gap | State |
|---|---|
| KC-01, DL-1. Drivers that we choose but could not download | Done, except RealtekRTL8100 (its author closed the project without a release). A PC with only that chip is told to use a USB network adapter |
| KC-02, DL-2. AppleMCEReporterDisabler for AMD | Done. The study said that it exists only as an attachment. The same file is in dortania/OpenCore-Legacy-Patcher and is pinned at a fixed commit. No kext of our own is needed |
| KC-03. XHCI-unsupported and AppleIGB | Done. AppleIGB exists only as a DEBUG build and may lose its connection. The person is told |
| KC-04, DL-7. Realtek RTL8111 | Done for macOS 10.14 and newer: 2.4.2 for every PC. Its author compares it with 2.5.0 only, so nothing is known about 3.0.0 on AMD. 2.2.2 for High Sierra is pinned and in the driver table. No plan takes it until `network_support.json` names it for 10EC-8168 and 1186-8168 |
| KC-10. `apfs_aligned.efi` for macOS 26, `HfsPlusLegacy.efi` for old PCs (DL-14) | Done, each at a fixed commit |
| KC-24. 8 Intel network ids that IntelMausi does not know | Done. IntelMausiEthernet takes them from macOS 10.15 on, before that the answer is no |
| DL-3. Intel Bluetooth on macOS 15 and 26 | Done. Dortania's build of a later commit |
| KC-21. The sound table was a copy of the reference's | Done. Made from AppleALC 1.9.8 and compared with the real kext. 1 of 662 entries was wrong: 11 of 10EC-0233 has pins, but no layout. Open: AppleALC takes only some revisions of 54 chips, and the planner does not look at the revision |
| The planner never looked at the lowest macOS of a driver | Done. The catalogue tool records it and stops if the table says something else |
| `network_support.json` named AirportItlwm up to Catalina, but the planner took itlwm | Done. The table says itlwm |
| DL-5. New lists never reach the user | Open. Needs keys and an address. Turning on `CatalogueStore` before that would break every build |
| DL-6. A file that disappears has no second address | Open. Nobody has cleared a licence for copies yet |
| DL-13. Free disk space is not checked | Done. The app asks the system before a download |
| KC-06, DL-9. OpenCore 1.0.9 | Open. Not released yet. It needs a new app, not only a new list |
| Permission of USBToolBox and AMD_Vanilla, which have no licence file | Open, for the project owner |

### 7.3 Texts and support

| Gap | State |
|---|---|
| KC-07, DL-4. macOS 26 on AMD | Done. Never offered. One patch file is allowed at a time: a second one would stop every AMD build |
| DL-8. iMessage and FaceTime with Intel Wi-Fi from macOS 14.4 | Done. Said as reported by the project behind the driver |
| ACPI-1. A `Scope` mistake in the main table stops the build | Open. No repair of our own yet |
| ACPI-6. A hidden second graphics card may still use power | Done for laptops, as a notice |
| RX 580 with another chip (1002-6FDF) | Done. The text says that the box name is misleading |
| KC-14. A drive on a listed SATA controller may stay invisible | Done, as a warning. Unproven for common Intel controllers such as 8086-A102 |
| 8086-3EA0 and 3EA9 graphics on High Sierra | Open |
| A second NVMe drive that crashes macOS must be taken out | Stays until hiding it was tested on one PC (00, B11) |

### 7.4 Checks

| Gap | State |
|---|---|
| Settings compared with the real `ocvalidate` 1.0.8 | Done for more than 200 made-up PCs, without a problem |
| ACPI tables compiled with `iasl` | Open. Only in the project's own checks, never on the user's PC |
| A finished folder started on a real PC | Open. The most important one. Best first: an Intel desktop of the 8th to 10th generation |

### 7.5 Different on purpose

Fixed versions with a hash instead of the newest build. Protection stays on. No random sound number. No Legacy start, no Legacy Patcher, no saved Wi-Fi passwords, no menus for ACPI and drivers. First generation Core and Core 2 processors, Intel Xe graphics and modern NVIDIA cards stay out. NootedRed (built-in graphics of Ryzen) is the first candidate for later, after a licence review. NootRX has no fixed release.
