# 00. Cross-check of specs 01 to 08

Date: 22 December 2026. Reference read: OpCore Simplify, commit `14a09b815a2125b6ac080542338a1117759098b8` (BSD 3-Clause, Copyright (c) 2024 lzhoang2601). Nothing in that clone was changed.

## 1. Verdict

The specs are careful and mostly sound on their own. **They can't be built as they stand, because they don't agree with each other.** Three things must be settled before any engine code is written:

1. **One support list.** Five specs give five different answers to "which PCs and macOS versions does version 1 cover?" Today a user can be told "this PC can run macOS" and then have the build refuse.
2. **One owner for each decision.** The screen's graphics device, the sound layout, Secure Boot for macOS and the RestrictEvents values are each decided in two or three places, with different results.
3. **One set of shared types**, including facts that specs need but detection does not collect.

The rules for erasing a USB stick (07, section 7) are strict and agree with 08. I found no contradiction there that could erase the wrong drive. The larger data-loss risks are outside the app: Apple's Disk Utility, and changing a drive mode in the BIOS.

### 1.1 What was checked, and what was not

| Checked | How |
|---|---|
| All eight specs | Read in full |
| 23 of the riskiest claims, most of them marked VERIFIED | Compared with raw source text from Dortania, OpenCorePkg, RestrictEvents, WhateverGreen, AMD_Vanilla, UDisks2, itlwm and PC711Probe. Section 7 |
| Reference behaviour that specs may have missed | Read the build and BIOS parts of `OpCore-Simplify.py`, all of `gathering_files.py`, most of `config_prodigy.py`, and the kext selection in `kext_maestro.py`. Then searched the specs for each behaviour |

**Not checked:**

- No code, `ocvalidate`, `iasl` or hardware test was run. "Supported by the source" does not mean "tested on a PC".
- Most VERIFIED claims were not sampled. Microsoft, Apple, Dell and EA pages were not opened.
- `acpi_guru.py` was compared by function list only. `compatibility_checker.py`, `hardware_customizer.py`, `smbios.py`, `updater.py`, `wifi_profile_extractor.py` and the datasets were not read for this review.
- The byte tables and hashes in 06 were not recalculated.

References such as "05:524" mean spec 05, line 524, on the date above.

## 2. Blocking issues

Fix these before building the part they touch. "Boot", "Data" and "Stuck" show what goes wrong for the user.

### B01. "Works" does not mean "we can build it" (02, 04, 05, 07) - Stuck

- 02 allows a build for every PC with status `Works` (02:727). It gives that status to Navi 22 cards (RX 6700 family) through NootRX (02:303) and to Vega APUs through NootedRed (02:299). Its tests T8 and T20 suggest Sequoia and Sonoma for such PCs.
- 04 says neither kext is in version 1 (04:261-262). 05 lists both as later (05:954-956).
- Result: a green answer, a download, then a stop.

**Fix.** Keep two separate answers: *can macOS run here* and *can this version of the app build it*. Take the second only from the shared support matrix (section 6.2). The main screen shows the second. For these PCs, S04 says "It may be possible, but we can't set it up yet."

### B02. Five different version 1 scopes (02, 03, 04, 05, 06, 07) - Stuck, Boot

| Spec | Processors | macOS |
|---|---|---|
| 02:728-729 | Intel Nehalem to Raptor Lake, AMD 17h and 19h. High-end desktops not excluded | 10.13 to 26 |
| 04:895-897 | "Intel desktops and laptops, and AMD desktops" | 11 to 15, with 26 experimental |
| 05:941-945 | Intel Core, Haswell to Raptor Lake. Ryzen on 300 to 800 series boards | 11 to 15, with 26 as a preview on Intel |
| 06 | Includes Sandy and Ivy Bridge. Stops high-end desktops (M-14). Marks Alder Lake and newer, and B550 and A520, as experimental (06:761-763) | - |
| 07:435-443 | - | Recovery table from 10.13 to 26 |

02 calls a Ryzen 5 5600X simply `Works` (T5). Many of those PCs use the B550 boards that 06 calls experimental and has not tested.

**Fix.** One signed `support-matrix.json`, read by every module. No module keeps its own list. A row is `Offered` only after a real PC of that class has completed an installation. Section 5 proposes the first rows.

### B03. macOS 26 has three labels (02, 04, 05, 08) - Boot

02 says `Works` for many PCs, including AMD (T5). 05 says not on AMD (KP-08), and calls Intel a preview. 04 says experimental. 08 has one card and asks for one label (Q-12).

Dortania's Tahoe page reports kernel panics from WhateverGreen's AMD connector patching, with removing the kext as its only advice. It also says built-in analogue sound no longer works. Navi cards usually need that kext, so 02's `Works` is not safe.

**Fix.** Do not build macOS 26 in version 1. Show it as "Not yet", with one sentence why.

### B04. The drive mode change can trap the user (01, 02, 04, 08) - Data, Stuck

- 02 blocks everything until the user turns VMD or RAID off and scans again (02:349-350, 02:608-609).
- 01 (W04) and 04 (`STORAGE_RAID`) say "do not change it yet".
- 08 section 3.7 builds the stick first, then changes the setting in the same BIOS visit.

If the user follows 02, Windows may no longer start. They then can't scan again and can't make the stick. 02 also blocks whenever any VMD or RAID controller exists, even if the chosen drive is not behind it.

**Fix.** Adopt 08's order. Block only if the *chosen* drive is behind the controller. Allow the build with `pending_drive_mode_change` when that drive is identified by model and size. If it can't be identified, stop before anything is built. S17 (way back, BitLocker key) stays a hard gate. Correct the texts in 01 and 02.

### B05. The screen's graphics device is worked out three times (02, 03, 05) - Boot

02 produces a `GpuPlan` with roles and a "move your cable" instruction (02:189-192). 05 works out the role again from where the monitor is plugged in *now* (05:231-255). 03 has its own version.

If the monitor cable is still in the motherboard, 02 plans the graphics card as the display while 05 writes a display setup for the built-in graphics. That is a likely black screen.

**Fix.** 02's resolved plan is the only source. 03 and 05 receive it and must not look at monitors. Add one test per wiring case that checks all three outputs.

Two related gaps to close at the same time:

- 03 rule D1 says built-in graphics must be **off** when an iMac Pro or Mac Pro model replaces an iMac model. 05 only marks them `Unused`. Its rule for switching graphics off covers unsupported built-in graphics, not this case.
- 03 rule L17 picks a model for laptops where only the graphics card works. 02 says such a laptop is only possible if its panel is wired to that card. Leave these laptops out of version 1.

### B06. Internet "works" even when the installer can't use it (02, 04, 08) - Stuck

02 counts Intel Wi-Fi as ordinary internet and prefers it, "because Apple's online installer downloads macOS" (02:506). 04 says itlwm does not work in macOS recovery (04:293). On macOS 15, 04 has no other Intel Wi-Fi driver for version 1.

02 also counts Ethernet that 04 has no driver for: Aquantia (02:426), Intel X500 and Broadcom 57xx (04:283-284), and Intel I210/I211 on macOS 11 (04:278).

**Fix.** Store two facts for each device and release: `works_in_installer` and `works_in_macos`. 02's internet key and 08's S09 use the first. Both come from the same table that 04 uses to pick kexts.

### B07. The plan can't be final before downloads (04, 07) - Stuck

07 needs the final ordered kext list and the final config before the first download (07:106-110, 07:520). 04 needs to read each kext's `Info.plist` *after* download to sort the list, narrow versions and swap IntelMausi for IntelMausiEthernet (04:201, 04:276, 04:446). The swap could need a file that was never downloaded.

**Fix.** Our catalogue tool reads every pinned kext once and stores its identifier, dependencies, device matches, executable and nested plug-ins in the signed catalogue. Planning becomes a pure function. The app still reads the downloaded `Info.plist`, but only to confirm it matches.

### B08. OpenCanopy has no pictures (05, 07) - Boot

**Decided on 2026-12-23:** the owner chose the theme BsxM1. It has no licence, and the letters from OcBinaryData have none either. So nothing of them is in the app: each build downloads them from their authors at fixed commits and checks the hashes. Settings can switch the pictures off.

05 sets the graphical menu (`PickerMode = External`) and loads `OpenCanopy.efi`. The OpenCore manual says OpenCanopy needs files in the `Resources` folder. No spec lists those files, and the check in 07 section 6.3 does not look for them. 07 also marks their source, OcBinaryData, as having no licence file and downloads from its author only (07:493).

05 relies on a fallback when the *driver* is missing. It does not cover missing *resources*.

**Fix.** 07 names the exact fonts, labels and icon set, pinned by hash. Add a check: if OpenCanopy is enabled, the resources for the chosen `PickerVariant` must exist. Our own icon set would also solve the licence question. Until then, use OpenCore's built-in text menu, and draw G4 in the guide to match.

### B09. The app may treat its own changes as the PC's original data (01, 03, 05, 06) - Boot

03 and 05 hide the Mac identity from Windows (`Custom` with `CustomSMBIOSGuid`). That is right for Windows, but it means 01's checks for a Mac model or the maker "Acidanthera" find nothing when Windows was started through our menu.

What remains is a list of known ACPI table makers. 01 lists `ACDT`, `DRTNIA`, `CORP`, `ZPSS` (01:264). 06 lists `ACDT`, `DRTNIA`, `ZPSS` and our own ID (06:199). Neither list is complete, and **01 lacks our own ID**. If the check misses, tables are read with our patches already in them and then patched again.

**Fix.** One shared list with all five IDs. Every build must contain at least one table with our ID, even if no fix is needed. The result has three values, and `Unknown` must never be treated as "clean".

### B10. Nobody says how the finished Mac is kept alive (05, 07, 08) - Stuck

- After installation, only the app can change the stick. If the user erased Windows, they have no app: they can't try the next sound layout, turn off the white text or fix a black screen.
- 05 has an `Install` and a `Daily` profile, but only 08's P10 mentions switching.
- The app never writes to internal drives (07), so the stick is needed at every start. 08 says so honestly in P09.

**Fix for version 1.** (a) Keep "Windows stays on another drive" as the recommended path. (b) Before "Erase Windows", ask whether the user has another Windows PC, and explain why. Without one, stop. (c) Let the app open a stick it made on any Windows PC (08 Q-15). (d) Record in 05, 07 and 08 that `Daily` is applied to the stick at P10.

### B11. Hidden drives are promised but not deliverable (02, 06) - Boot

02 says a problem SSD must be hidden from macOS even when it is not the target (02:376), and keeps the release possible. 06 can hide a drive only if it has a fixed ACPI device without `_DSM` (06:505). The class value it uses is REFERENCE-ONLY.

02 also puts spare PCI Wi-Fi cards on its `disable` list (02:537). No spec carries that out.

**Fix.** In version 1, a known-bad SSD on any slot is something the user must remove or switch off in the BIOS, before the build. Drop the Wi-Fi item. Every entry in `disable` must name the module that carries it out, or the plan is refused.

### B12. The PC711 SSD is both "works" and "stop" (02, 04) - Boot, legal

02 marks `1C5C-174A` as `Works` with an automatic driver (D2, T15). 04 makes that driver opt-in with "No" as the default, and otherwise stops (STO-4). They also disagree on `1C5C-1639`: 02 says unsupported (02:371), 04 treats it the same.

The driver's README shows a complete installation on macOS 15 for the tested PC711, and a verified recovery start on 11 to 14. Versions from 1.2.0 on use a non-commercial licence.

**Fix.** Unsupported as the target or as a second drive in version 1. Move the driver to "later".

### B13. Facts that nobody collects (01 against 02, 03, 04, 08) - Boot, Data

| Fact | Needed by | State in 01 |
|---|---|---|
| Drive size, stable key, own PCI ID and subsystem, firmware version | 02 `DiskInfo`, 08 `DriveCard`, 08's "look alike" check | `Drive` has only model, rotational and external (01:191) |
| Whether *this drive* holds Windows, or started the PC | 02, 08 S07 | Known per controller only |
| Permanent network address for `ROM` | 03 `permanent_mac` (03:71) | 01 forbids storing it (01:768) |
| Stable PC fingerprint | 03 (03:483) | Not collected |
| USB ports: number, speed, connector, live plug events | 04 map, 08 S11 | Deferred (01:1154), and no spec says how to read it on Windows |
| Cable plugged in or not | 08 S09 | Not collected |
| `smbus_capable`, `gpio_trackpad_ready` | 04 (04:108-111) | Not in 01, and not in 06's hints |

The drive facts matter most. 08's protection against erasing the wrong drive in Disk Utility depends on model and size.

**Fix.** Extend 01 with the drive, port and link facts. Read the network address and fingerprint in separate calls that only the identity module can make. They never enter the profile, logs or reports. If a touchpad fact is unknown, choose the driver that is safe either way, and always say "keep a USB mouse ready".

### B14. Files without a clear origin or licence are needed to start (04, 05, 07) - Boot, legal

- **CtlnaAHCIPort**: 04 adds it at `Boot` tier for listed SATA controllers. Its only known source is the reference author's website (04:663). Dortania advises testing without it first.
- **AMD_Vanilla**: required for every AMD PC. No licence file was found, and which copy to use is open (07 Q12).
- **USBToolBox kext**: used in *every* build. 07 found no licence file at the usual names (07:493).

**Fix.** Ask the authors of USBToolBox and AMD_Vanilla for permission first, because everything depends on them. Until that is settled, download by pinned hash from the author's own address, never bundle. Test the listed SATA controllers without CtlnaAHCIPort. Leave out PCs that need it.

### B15. Apple's licence (07, 08) - owner decision

07 (Q1) and 08 (Q-01) both ask for legal advice, on the recovery download and on section 2J of Apple's licence. This review can't settle it.

**Fix.** Get the advice before the recovery download or the S06 wording is made public. Keep the download in its own module behind a build switch, so that the app can ship as an EFI builder without it.

## 3. Other contradictions

| ID | Specs | Conflict | Fix |
|---|---|---|---|
| C01 | 04, 05 | 04 asks for `SecureBootModel` not `Disabled` with AirportItlwm (04:314, 04:535). 05 sets `Disabled` from macOS 14 | 05 owns it. itlwm's installation page limits the need to Catalina and earlier. Remove 04's request, then test Wi-Fi on macOS 14 with `Disabled` |
| C02 | 04, 05 | 04 asks for `revpatch=sbvmm` plus `cpuname`. 05 writes `auto,sbvmm` | 05 is right (section 7, V05). 04 only decides whether the kext is present |
| C03 | 04, 05 | 05's `needs_name` includes Rocket Lake and newer. 04 rule SYS-2 does not add RestrictEvents for them on macOS 13 and older | 04 adds the kext whenever `needs_name` is true. Put the test in shared code |
| C04 | 04, 05 | Two ways to score sound layouts. Different answers for ALC897: 04's tests expect 11 and 66, 05's expects 97. Types are `u8` and `u16` | One function, owned by the kext module, `u16`. Rewrite both tests |
| C05 | 05, 06 | `ResetLogoStatus`: 05 says true (05:229), 06 says false (06:152) | 06 owns ACPI quirks. The OpenCore manual gives `false` as the failsafe, while 05 cites the sample value `true`. Pick one and test it |
| C06 | 04, 07 | 04 pins snapshot builds (for example IntelMausi 1.0.9). 07 prefers official releases | 07 owns versions. 04 names kexts only |
| C07 | 07, 08 | 08 adds `.contentDetails` and `START HERE.html` to the stick. 07's layout and its "no extra files" check don't know them | Add both to 07's plan and manifest |
| C08 | 05, 08 | The start-up menu waits 5 seconds (05:500). 08 asks for no time limit during installation and 20 seconds afterwards | Use 0 (no limit) in `Install` and 20 in `Daily`, and say so in G9. Test that macOS setup continues after its restarts |
| C09 | 01, 07 | 07 says Linux never needs administrator rights. 01 needs `pkexec` to read ACPI tables | Correct 07's text to "for the stick" |
| C10 | 01, 07 | Two helpers with administrator rights on Windows | Keep them separate. The ACPI helper only reads. Share the pipe and signature code |
| C11 | 02, 05 | 02 suggests Sequoia for Skylake graphics (T18). 05 calls the exact IDs UNCERTAIN (IG-13, IG-14) | Not offered until tested. Offer macOS 12, and say it no longer gets security updates |
| C12 | 01-06 | All-in-one PCs are "a screen device" in 02 and 06, and desktops in 03 and 05 | Separate fact `has_internal_panel` |
| C13 | 04, 06 | 04 has `ec_fields_over_8_bit: bool`. 06 returns `Tri` | Use `Tri`. Unknown on a laptop adds ECEnabler |
| C14 | 02, 08 | Ventura can be suggested over Sequoia only because Wi-Fi works there (02 T13, question 2) | Suggest the newest offered release, and solve the internet problem in S09 |
| C15 | 02, 08 | 08 stops below 60 GB. 02 has no size rule | Move the rule to 02. 08 only shows it |
| C16 | 07, 08 | Interface toolkit is still open (08 Q-13) | Decide before screens are built. The engine crates must not depend on it |

## 4. Rules that could stop a PC starting, or lose data

These are not contradictions. They are single rules that deserve a real test or a safer default.

| ID | Rule | Risk | What to do |
|---|---|---|---|
| R01 | 05 IG-21, IG-23: `07009B3E` first for Coffee and Comet Lake desktops | Dortania reports many black screens with it from 10.15.5, and **all** our targets are newer. These are likely the most common version 1 PCs | Test both on hardware. Prefer `00009B3E` unless the test says otherwise. The other stays as V-04 |
| R02 | 05 variant V-01 swaps two settings and "nothing else changed" (05:885) | Dortania's troubleshooting page also turns `SyncRuntimePermissions` **off** for this older set. Our variant is a mix that it does not describe | Make V-01 change all three |
| R03 | 05: `SetupVirtualMap` true for Intel 500 to 700 series, false for B450 and X470 | No Dortania page for 500 to 700. Dortania says many 2020 and newer firmwares do not work with it on, and that B450 and X470 depend on BIOS age | Not offered until tested by board. V-02 helps |
| R04 | 06 R5.3: our own processor table for B550 and A520 | Dortania requires its `SSDT-CPUR` there. Ours is similar but untested | Test on two boards. Until then these boards are not offered |
| R05 | 06: ACPI fixes that end in `Blocked`, with no way forward | Very common boards could be refused | Collect ACPI dumps first, and measure how often each block happens |
| R06 | 05 BM-01 and BM-02: memory exceptions for Ice Lake and AM5 | REFERENCE-ONLY. A wrong one can stop the start | Not offered until tested |
| R07 | 04's touchpad driver table (from 04:378) | A wrong driver leaves no pointer in the installer | Always tell laptop users to have a USB mouse |
| R08 | 08 G7: erasing in Apple's Disk Utility | The app has no control there. The drive name may differ from the Windows name (08 Q-06) | Strongest advice: disconnect other drives where possible. Test names on common makers. Keep "Stop here" as the only answer when unsure |
| R09 | 08 B02: turning CSM off | An old-style Windows stops starting | 01 already detects the mode. Keep D08 as a hard stop |
| R10 | 08 S17: BitLocker | Without the key, files are lost after BIOS changes | 08 still allows "Continue" after a second notice. Require "I have my key" or a confirmed "BitLocker is off" |
| R11 | 05: NVRAM reset entry left out on Lenovo laptops | The OpenCore manual confirms the risk. If the maker is unknown, the entry would be added | Leave it out for **all** laptops whose maker is unknown |
| R12 | OpenCore 1.0.8 | The unreleased 1.0.9 list fixes memory-map size errors with `RebuildAppleMemoryMap` and `SyncRuntimePermissions`, which we turn on for most PCs | Stay on 1.0.8. Plan a fast catalogue update when 1.0.9 is released. Do not use the reference author's own 1.0.9 build |

## 5. Version 1 scope

### 5.1 What is too large

- **Too many PC classes.** Each needs a real installation test. 04's 45 kexts, 05's 16 chipset classes and 06's table list multiply.
- **Two host systems.** 07 describes Linux in full, while 08 says Windows only. Follow 08.
- **USB port mapping** needs live port data on Windows that no spec describes. Research it early. If it fails, use the plain `UTBDefault` route, and tell users that ports after the fifteenth won't work.
- **Nine macOS releases** in 02 and 07. Offer three.

### 5.2 Where a beginner is still left stuck

| Situation | Needed in version 1 |
|---|---|
| Only one drive, and Windows was erased | B10 |
| Only Intel Wi-Fi on macOS 15 | S09 must say plainly: use a network cable or a USB network adapter that macOS supports |
| The first start fails, and Windows is on the same PC | Good: the help finder works. It depends on the user getting back to Windows, so section 3.11 of 08 must be in the phone guide |
| The app itself needs an update | 07 has an error for it and 08 has "Check for updates", but **no spec owns the app's own updates** (signing, channel, going back). Write a short one |
| BIOS changed or updated later | 06 stores a fingerprint, and 08 section 3.3 clears the build if the BIOS version changed. But nothing says that this is read again when a saved journey is resumed. The app must do so at every start |

### 5.3 Proposed first release

**Ring 1: offered first.** Every row still needs at least one full installation on real hardware.

- Windows 10 and 11, 64-bit, UEFI only.
- Desktop, Intel Core 8th to 10th generation (not B365, see V16), with built-in UHD 630 or a supported Radeon card (Polaris, Vega 10 and 20, Navi 10, 14, 21, 23).
- Desktop, Ryzen on X570 with a current BIOS, and one of the same Radeon cards.
- macOS 13, 14 and 15. Suggest 15.
- Installation on a separate internal drive, or on the only drive under the conditions in B10.
- Wired network that 04 has a driver for. On macOS 13 and 14, Intel Wi-Fi through AirportItlwm, once it is proven in recovery.

**Ring 2: turned on row by row in the support matrix after a test.**

- B550, A520, B450, X470 and AM5 boards. Intel 11th to 14th generation with a supported card.
- Desktops with 4th to 7th generation Intel processors. Ventura and newer dropped Haswell, Broadwell and Skylake built-in graphics, so those need a supported card or macOS 12.
- Intel laptops with 7th to 10th generation graphics.
- Mini PCs up to 10th generation.

**Shown but not built:** everything else, each with its own reason.

## 6. Shared core types and ownership

### 6.1 One owner for each decision

| Decision | Owner | Others may only read it |
|---|---|---|
| What is in the PC | 01 | all |
| What is offered | support matrix, applied by 02 | all |
| macOS release, graphics roles, target drive, devices to disable | 02 | 03 to 08 |
| Mac model and identity | 03 | 05, 07 |
| Which kexts, sound layout | 04 | 05, 07 |
| Kext versions, hashes and metadata | 07 (catalogue) | 04 |
| ACPI tables, patches, ACPI quirks and hints | 06 | 04, 05 |
| Everything else in `config.plist`, `SecureBootModel`, `revpatch`, boot arguments | 05 | 07 |
| Files on the stick, stages, checks | 07 | 08 |
| Journey, wording, which message is shown | 08 | - |

### 6.2 Crate `core-types`

A small Rust crate with no input or output and no UI. TypeScript types are generated from it, if a web view is used. Reference lists selected by position become named sets.

```rust
// --- facts -------------------------------------------------------------
pub enum Tri { Yes, No, Unknown }              // Unknown is never treated as No
pub struct Fact<T> { pub value: Option<T>, pub confidence: Confidence, pub source: Source }
pub enum Confidence { Measured, Inferred, UserConfirmed, Imported }          // how sure about the PC
pub enum Evidence { Verified, ReferenceOnly, Uncertain, HardwareTested }     // how sure about a rule

// --- identifiers -------------------------------------------------------
pub struct PciId { pub vendor: u16, pub device: u16 }
pub struct UsbId { pub vendor: u16, pub product: u16 }                        // 01 reuses PciId today
pub struct SubsystemId { pub vendor: u16, pub device: u16 }
pub struct DeviceKey(String);                  // stable within one profile
pub struct PciDevicePath(String);              // "PciRoot(0x0)/Pci(0x2,0x0)"
pub struct AcpiPath(String);                   // whole 4-character segments

// --- macOS versions: replaces all separate version types ---------------
pub enum MacRelease { HighSierra, Mojave, Catalina, BigSur, Monterey, Ventura, Sonoma, Sequoia, Tahoe }
pub struct DarwinVersion { pub major: u8, pub minor: u8, pub patch: u8 }
pub struct KernelRange { pub min: Option<DarwinVersion>, pub max: Option<DarwinVersion> } // inclusive
pub struct MacTarget {
    pub release: MacRelease,
    pub first_boot: DarwinVersion,             // lowest version this stick may start (06)
    pub assumed_latest: DarwinVersion,         // version the user will end up with (02, 05)
}

// --- hardware (from 01, extended) --------------------------------------
pub enum FormFactor { Desktop, AllInOne, MiniPc, Laptop, Tablet, Server, Unknown }
pub struct HardwareProfile {
    pub form_factor: Fact<FormFactor>,
    pub has_internal_panel: Tri,
    pub board: Board, pub firmware: Firmware,
    pub cpu: CpuInfo, pub gpus: Vec<Gpu>, pub monitors: Vec<Monitor>,
    pub storage: Vec<StorageController>, pub drives: Vec<Drive>,
    pub network: Vec<NetworkDevice>,           // + link: Tri
    pub usb: Vec<UsbController>,               // + ports, may be incomplete
    pub audio: Vec<AudioDevice>, pub bluetooth: Vec<BluetoothDevice>,
    pub input: Vec<InputDevice>, pub other: Vec<PeripheralDevice>,
    pub started_through_opencore: Tri,
}
pub struct Drive {
    pub key: DeviceKey, pub controller: DeviceKey,
    pub model: String, pub bytes: u64, pub firmware: Option<String>,
    pub pci: Option<PciId>, pub subsystem: Option<SubsystemId>,
    pub external: bool, pub rotational: Option<bool>,
    pub holds_running_os: Tri, pub holds_windows: Tri,
    pub behind_vmd_or_raid: Tri,
}
pub enum CpuCodename { /* named, e.g. CoffeeLake, CometLake, Zen3 */ }
impl CpuCodename { /* generation(), segment(), is_hedt() */ }
pub enum ChipsetClass { /* the classes of 05, section 3.6 */ }

// --- one support list --------------------------------------------------
pub enum Offer { Offered, NotYet { reason: MessageKey }, Never { reason: MessageKey } }
pub struct SupportRow { pub platform: PlatformMatch, pub gpu: GpuFamily, pub release: MacRelease,
                        pub offer: Offer, pub evidence: Evidence, pub tested_on: Vec<String> }
pub struct SupportMatrix { pub version: u32, pub rows: Vec<SupportRow> }      // no match = NotYet
pub struct NetworkSupport { pub works_in_installer: Tri, pub works_in_macos: Tri }

// --- decisions ---------------------------------------------------------
pub struct GpuPlan { pub display: DeviceKey, pub roles: BTreeMap<DeviceKey, GpuRole>,
                     pub cable_move: Option<CableMove> }
pub struct ResolvedPlan {
    pub target: MacTarget, pub gpu: GpuPlan, pub install_drive: DeviceKey,
    pub disable: Vec<DisableRequest>,          // each names who carries it out
    pub internet: InternetPlan, pub pending_drive_mode_change: bool,
    pub decisions: Vec<Decision>,              // rule id, reason, evidence
}
pub struct SmbiosDecision { pub model: MacModelId, pub notices: Vec<Message> }
pub struct AcpiPlan { pub tables: Vec<GeneratedTable>, pub deletes: Vec<AcpiDelete>, pub patches: Vec<AcpiPatch>,
                      pub quirks: AcpiQuirks, pub hints: AcpiHints }
pub struct KextPlan { pub ordered: Vec<PlannedKext>, pub audio: Option<AudioPlan>, pub requests: Vec<ConfigRequest> }
pub enum BuildProfile { Install, Daily }
pub struct BuildPlan { /* 07, built from the plans above; no serials in Debug or logs */ }

// --- private: never in the profile, logs, reports or TypeScript --------
pub struct MacIdentity { /* serial, MLB, UUID, ROM; Debug prints "[hidden]" */ }
pub struct NetworkAddress([u8; 6]);            // Debug hidden
pub struct PcFingerprint([u8; 32]);

// --- progress and messages ---------------------------------------------
pub struct Message { pub key: MessageKey, pub args: BTreeMap<String, String>, pub severity: Severity }
pub struct UserError { pub code: String, pub message: Message, pub data_state: DataState, pub action: ActionKey }
pub enum DataState { NothingChanged, StickNotReady, StickReady }
```

Rules for the crate:

1. Planning functions are pure: `(HardwareProfile, answers, data) -> plan`. The same input gives the same output.
2. Every enum that comes from hardware has an `Unknown` or `Other` value. Every `match` handles it.
3. No spec defines a second type with the same meaning. The table below shows what goes away.

| Today | Becomes |
|---|---|
| `MacRelease`, `MacOsTarget`, `MacTarget`, `MacosTarget` | `MacRelease`, `MacTarget` |
| `Darwin` (02, 05), `DarwinVersion` (04) | `DarwinVersion` |
| `FormFactor` (01, 02, 03, 04, 06), `Platform` (05), and `Nuc` in 06 | `FormFactor` and `has_internal_panel` |
| `CpuInfo` (01, 02, 03), `CpuFacts` (04), `Cpu` (05) | `CpuInfo` |
| `Gpu` (01, 05), `GpuInfo` (02, 03), `GpuFacts` (04) | `Gpu` and `GpuPlan` |
| `StorageController` (01, 02, 04), `PciDevice` (04, 06), `HardwareProfile` (01, 05) | the versions from 01 |

## 7. Sampled claims

"Supported" means that the named source says so. It does not mean tested.

| ID | Claim | Result |
|---|---|---|
| V01 | 05: `SetupVirtualMap` false on Comet Lake desktops and Ice Lake laptops, true on Coffee Lake | Supported by all three Dortania pages |
| V02 | 05: `SetupVirtualMap` false for B550, A520, X570 and TRX40, and unclear for B450 and X470 | Supported for B550, A520 and TRX40. For X570, Dortania ties it to newer BIOS versions, so ask users to update, or offer V-02 |
| V03 | 05 BQ-04, BQ-05: Coffee Lake uses the newer memory settings, against the reference | Supported |
| V04 | 05 V-01: swap two settings only | **Only partly supported.** The generation pages describe the swap. The troubleshooting page they link to also turns `SyncRuntimePermissions` off. See R02 |
| V05 | 05: writing only `sbvmm` turns other RestrictEvents patches off | Supported by its source: our value replaces the default `auto` |
| V06 | 05: 47-character limit for the processor name | Consistent: the README gives a 48-character maximum, and the code forces the last byte to zero |
| V07 | 05: `SecureBootModel` `Default` for 11 to 14.3, `Disabled` from 14.4 for updates | Supported (Dortania security and Tahoe pages) |
| V08 | 04: AirportItlwm needs Secure Boot | itlwm's page limits this to **Catalina and earlier**. 04 was right to mark it UNCERTAIN. See C01 |
| V09 | 05: platform IDs for Kaby, Coffee, Comet and Ice Lake, desktops and laptops | Supported, with the warning in R01 |
| V10 | 05 IG-13: Skylake must pose as Kaby Lake from macOS 13 | Need supported. Exact IDs are not given by Dortania, as 05 says |
| V11 | 05 KP-01, KP-02: 25 AMD patches, four with the core count | Supported: counted in the current upstream file, and the byte position is right |
| V12 | 05 KP-04: which PAT patches are on by default | Supported |
| V13 | 05 KP-07: the hot-plug patch is off upstream | Off in the file. A **different** patch, `probeBusGated`, is on by default. The README credits a default PCI patch with starting Zen 4 PCs, and MSI A520, B550 and X570 boards on Monterey and newer. By elimination that is this one. Never turn it off |
| V14 | 06: `SSDT-PLUG` is not needed from macOS 12.3 | Supported (Dortania power management page) |
| V15 | 06: `SSDT-CPUR` is for B550 and A520 only | Supported |
| V16 | 06: B365 does not need `SSDT-PMC` | **Dortania says it does.** 06 states this openly and marks it UNCERTAIN. A wrong choice affects NVRAM. Leave B365 out until tested |
| V17 | 06: ASUS 400-series boards need the USB reset table | Supported for ASUS Z490. Dortania does not name every ASUS 400-series board |
| V18 | 07: recovery table, nine rows | All nine match `recovery_urls.txt`. Catalina's second command is also noted correctly |
| V19 | 07: `mkfs-args` triggers a stricter permission check in UDisks2 | Consistent: the code passes that option into its authorisation check. I did not trace the check itself |
| V20 | 02: Navi 23 from 12.1, Navi 21 from 11.4 | Supported (Dortania GPU guide) |
| V21 | 02 D2: PC711 on macOS 11 to 15 | **Overstated as `Works`.** The README reports one complete installation on 15.6.1, and a verified recovery start on 11 to 14 |
| V22 | 03: macOS 26 model list | Dortania's Tahoe page agrees on the models |
| V23 | 08: OpenCore names a menu entry from `.contentDetails` | Supported (OpenCore manual) |

## 8. Reference behaviour that the specs miss

| Behaviour | Where | Matters in version 1? |
|---|---|---|
| Copies `Resources` for OpenCanopy, keeps the matching icon set and adds its own background | `gathering_files.py:110-161`, `OpCore-Simplify.py:246-291` | **Yes.** See B08 |
| Checks for its own updates before starting | `updater.py`, noted by 08 | **Yes.** No owner, see 5.2 |
| Blocks `AppleEthernetRL` on macOS 26 when an older IOSkywalkFamily and a Realtek 2.5G kext are used | `config_prodigy.py`, `block_kext_bundle` | No. Only with root patches. Keep for later |
| Blocks `IONDRVSupport` for modern NVIDIA cards | same function | No |
| `NullEthernet` when only USB network devices exist | `kext_maestro.py`, `select_required_kexts` | Partly. 04 leaves it out on purpose. Say in 03 which address `ROM` then uses |

One more fact came from Dortania, not the reference: Intel Bluetooth on macOS 26 needs the argument `-ibtcompatbeta`. No spec has it. Add it when macOS 26 is offered.

The following behaviour looked missing at first, but the specs do cover it: backlight arguments (as properties, IG-30), the USB4 patch, `apfs_aligned.efi`, `disable-gpu`, `built-in`, Chromebook memory protection and HP settings.

The specs are right to leave these reference habits behind: forcing kexts onto unknown macOS versions, a random sound layout, weakened system protection by default, continuing without AMD patches, and turning on the USB port limit patch.

## 9. Build order

Each step ends with something that can be shown or tested.

1. **Owner decisions** (section 10), and the first support matrix.
2. **`core-types`**, message catalogue, CI with format, lint and tests.
3. **Data converters.** Reference tables to named sets, with attribution and count checks.
4. **Hardware detection on Windows**, with the read-only ACPI helper. Collect redacted captures from at least ten different PCs. They are the test data for everything after this.
5. **Compatibility and Mac model choice.** Pure functions, tested with the captures.
6. **First usable slice:** screens S01 to S05, "Can this PC run macOS?" It writes nothing, so it can be tested by beginners early.
7. **Catalogue tool and download cache**, with kext metadata (B07).
8. **ACPI** reader, writer and checks. Compile and compare with `iasl` in CI.
9. **Kext planner**, then **config generator** with `ocvalidate` in CI for every offered row.
10. **Build pipeline** with staging, resources (B08) and "Save a copy". Write the Mac identity store here.
11. **First hardware installations** with manually made sticks. **Don't start the USB helper's release work until at least one Intel and one AMD PC have installed successfully.**
12. **USB helper.** Virtual disks first, then a test PC with a "canary" internal drive whose contents must never change. Get an outside review before any public build.
13. **Recovery download** with signature check, if the legal advice allows it.
14. **Guide, BIOS checklist, way back and help finder.** Test with five people who have never opened a BIOS (08, section 7.4).
15. **USB port check**, if the research in step 4 shows that Windows gives reliable data.
16. **App updates and code signing**, then a private beta limited to Ring 1.

Visual design can go on in parallel from step 1. Screens should be connected to real data from step 6, not before.

## 10. Decisions for the project owner

1. Legal advice on Apple's licence, recovery download and S06 wording (B15).
2. Is macOS 26 "not yet" in version 1? This review recommends yes (B03).
   **Decided 22 December 2026 (owner):** the app supports all macOS versions, read as High Sierra 10.13 to Tahoe 26. This replaces the narrower list in section 5. Tahoe is offered as experimental, so B03 needs a tested answer for sound and for AMD graphics. The extra versions still have to be added to the build specs and tested.
3. Is Ring 1 the first release (5.3)? It is smaller than any single spec proposes, on purpose.
4. Is it acceptable that the stick must stay in the PC in version 1 (B10)?
5. Interface toolkit: a web view or a native one (C16). Screen reader support must be proven first.
6. Code signing certificate for Windows. 07 needs it for the helper.
7. Product name. 06 needs it for the table IDs, and 08 for its texts.
8. Who hosts the phone guide, and for how long (08 Q-03).
9. Which PCs are available for tests? Without them, no row can be offered.
