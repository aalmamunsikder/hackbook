# 04 - Kexts: selection, dependencies, version limits, conflicts, load order

Status: ready for implementation, with the open questions in section 10.
Language: American English. Checked against primary sources in December 2026. The limits and paths of the drivers in our catalogue were compared with the real files on 22 December 2026. The versions that the app uses are in `app/engine/fetch/catalogue/sources.json`, not here.

A **kext** (kernel extension) is a macOS driver or patch. OpenCore loads kexts from `EFI/OC/Kexts` in the order of the `Kernel > Add` array in `config.plist`.

### How rules are marked

| Mark | Meaning |
|---|---|
| VERIFIED (source) | Read in a primary source: OpenCore manual or source code, the kext's own repository, or Dortania's guide. |
| REFERENCE-ONLY | Seen only in OpCore Simplify's code. Plausible, not confirmed. |
| UNCERTAIN | Sources conflict, or no source was found. Needs a test on hardware. |
| DESIGN | Our own decision. |

"The reference" is OpCore Simplify (BSD 3-Clause, Copyright (c) 2024 lzhoang2601). File and line references are in section 9 only.

---

## 1. Purpose

Given the detected hardware, the chosen macOS version, and a few user choices, this subsystem:

1. decides which kexts are needed, and records why;
2. adds what they depend on, and removes conflicts;
3. applies macOS version limits;
4. reads each kext's `Info.plist` and builds a correctly ordered `Kernel > Add` array;
5. tells the config subsystem which boot arguments, NVRAM values, properties, blocks and quirks those kexts need;
6. returns plain-language explanations and warnings for the UI.

Principles (DESIGN):

- **Deterministic.** The same input and catalog always give byte-identical output. No random choices.
- **Asks almost nothing.** Every question the reference asks has an automatic default here (section 6).
- **Fails before writing, not at boot.** A missing file or dependency stops the build. OpenCore itself does not: it skips a missing dependency and disables an entry whose file is missing, so the user would only see a Mac that hangs. VERIFIED (OpenCorePkg `OpenCoreKernel.c`, `PrelinkedKext.c`).
- **Few kexts.** Anything not needed to install and use the computer stays out by default.

Not covered here: downloading and hash checking (downloads subsystem), ACPI tables, SMBIOS choice, writing `config.plist`, and deciding whether hardware is supported at all (compatibility subsystem). This spec states what it needs from each.

---

## 2. Inputs and outputs

### 2.1 Versions

```rust
/// Darwin kernel version. macOS 11 = 20, 12 = 21, 13 = 22, 14 = 23, 15 = 24, 26 = 25.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DarwinVersion { pub major: u8, pub minor: u8, pub patch: u8 } // each 0..=99

/// Inclusive at both ends. None = no limit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct KernelRange { pub min: Option<DarwinVersion>, pub max: Option<DarwinVersion> }
```

- Text form is `major.minor.patch`, always with three parts on output.
- Each part has at most two digits. OpenCore computes `major*10000 + minor*100 + patch`, and treats text it cannot parse as "no version", which would silently remove the limit. Reject anything else at catalog load time. VERIFIED (OpenCorePkg `KernelVersion.c`).
- An empty string in `config.plist` means no limit. Limits are inclusive. VERIFIED (OpenCore manual 1.0.9, Kernel > Add; `KernelVersion.c`).
- macOS 14.4 is Darwin 23.4; macOS 12.3 is Darwin 21.4. VERIFIED (Dortania and OCLP use these pairs).

The build target is a **whole macOS major version**, not a point release, because the installer downloads the newest point release and the user will update later (DESIGN):

```rust
pub struct MacTarget { pub darwin_major: u8 }   // range = major.0.0 ..= major.99.99
```

### 2.2 Input

```rust
pub struct KextPlanInput<'a> {
    pub target: MacTarget,
    pub hw: KextHardware,          // from the hardware subsystem
    pub smbios_model: String,      // e.g. "iMac20,1", from the SMBIOS subsystem
    pub acpi: AcpiFacts,           // from the ACPI subsystem
    pub usb_map: Option<UsbMap>,   // from the USB mapping screen
    pub choices: KextChoices,
    pub catalog: &'a KextCatalog,
}

pub struct KextHardware {
    pub form: FormFactor,                  // Desktop | Laptop
    pub board_name: String,
    pub cpu: CpuFacts,
    pub gpus: Vec<GpuFacts>,
    pub network: Vec<PciOrUsbDevice>,
    pub bluetooth: Vec<UsbId>,
    pub audio_codecs: Vec<CodecId>,        // vendor + device, e.g. 10EC:0897
    pub input: Vec<InputDevice>,
    pub storage: Vec<StorageController>,
    pub usb_controllers: Vec<PciDevice>,
    pub card_readers: Vec<PciOrUsbDevice>,
}

pub struct CpuFacts {
    pub vendor: CpuVendor,                 // Intel | Amd
    pub brand: String,                     // "Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz"
    pub family: CpuFamily,                 // named enum, never a list position
    pub cores: u16,
    pub sockets: u8,
    pub has_avx2: bool,
}

pub struct GpuFacts { pub vendor: GpuVendor, pub integrated: bool, pub family: GpuFamily,
                      pub id: PciId, pub usable: bool }   // usable: decided by compatibility
pub struct PciId { pub vendor: u16, pub device: u16 }
pub struct PciDevice { pub id: PciId, pub subsystem: Option<PciId>, pub class: Option<u32>, pub name: String }
pub struct InputDevice { pub acpi_id: String, pub bus: InputBus, pub smbus_capable: Option<bool> }
pub enum InputBus { Ps2, I2c, Usb, Unknown }
pub struct StorageController { pub pci: PciDevice, pub kind: StorageKind } // Nvme | Ahci | Raid | Other
pub struct AcpiFacts { pub ec_fields_over_8_bit: bool, pub gpio_trackpad_ready: bool }

pub struct KextChoices {
    pub intel_wifi: Option<IntelWifiChoice>,     // None = automatic
    pub wifi_login: Option<WifiLogin>,           // only with explicit consent
    pub audio_layout: Option<u8>,                // None = automatic
    pub optional: BTreeSet<KextId>,              // extras the user switched on
    pub removed: BTreeSet<KextId>,               // allowed only for tier Optional or Feature
    pub accepted_experimental: BTreeSet<KextId>,
}
```

PCI IDs are compared as numbers. The reference stores text like `8086-A0F0`; the converter must parse both cases of hex letters.

### 2.3 Catalog

The catalog is data shipped with the app (JSON), validated in continuous integration. No rule may depend on a list position.

```rust
pub struct KextCatalog { pub schema: u16, pub kexts: Vec<KextSpec>, pub device_groups: BTreeMap<String, Vec<DeviceMatch>> }

pub struct KextSpec {
    pub id: KextId,                 // "WhateverGreen"
    pub order: u16,                 // position in table 4.1; tie-breaker in the sort
    pub tier: Tier,                 // Boot | Feature | Optional | Experimental
    pub license: String, pub homepage: Url,
    pub requires: Vec<KextId>,      // our own knowledge; Info.plist is read as well
    pub load_after: Vec<BundleRef>, // ordering only, does not select anything
    pub conflict_group: Option<ConflictGroup>,
    pub priority: u8,               // inside a conflict group, higher wins
    pub variants: Vec<KextVariant>, // usually one
}

pub struct KextVariant {
    pub range: KernelRange,
    pub asset: AssetRef,            // pinned URL + SHA-256, owned by downloads subsystem
    pub path_in_asset: String,
    pub install_as: String,         // folder name in EFI/OC/Kexts; unique in the whole catalog
    pub bundles: Vec<BundleSpec>,   // the kext itself, then each nested plug-in we know
}

pub struct BundleSpec {
    pub relative_path: String,      // "" or "Contents/PlugIns/VoodooInput.kext"
    pub identifier: String,         // expected CFBundleIdentifier, checked after download
    pub has_code: bool,             // false = codeless ("plist only")
    pub range: KernelRange,         // narrows the variant range
    pub policy: BundlePolicy,       // Always | Never | When(BundleCondition)
}
```

### 2.4 Output

```rust
pub struct KextPlan {
    pub entries: Vec<KernelAddEntry>,       // final order
    pub files: Vec<KextFile>,               // what to copy, from where, to which folder
    pub config: Vec<ConfigRequest>,         // section 3.12
    pub reasons: BTreeMap<KextId, Reason>,  // rule id + the device that caused it
    pub notices: Vec<Notice>,               // code + severity + device, text in section 5
    pub audio_layouts: Option<AudioPlan>,   // chosen layout + ordered alternatives
}

pub struct KernelAddEntry {
    pub arch: Arch,               // always "Any"
    pub bundle_path: String,      // forward slashes, relative to EFI/OC/Kexts
    pub comment: String,          // ASCII, "<id> <version>"
    pub enabled: bool,            // always true; we leave out what is not used
    pub executable_path: String,  // "" for codeless kexts
    pub max_kernel: String, pub min_kernel: String,
    pub plist_path: String,
}
```

`plan_kexts(input) -> Result<KextPlan, KextError>` is a pure function until step 7 (reading files). Keep the two halves separate so rules can be tested without downloads:

- `select(input) -> Selection`
- `assemble(selection, staged_files) -> KextPlan`

---

## 3. Rules and algorithms

### 3.1 Order of work

1. Validate the catalog and the input.
2. Collect **requests** from all rules in 3.2 to 3.9. A request is `(kext id, range, reason, source)`, where source is `Rule` or `User`. Rules only add requests; they never remove anything.
3. Add dependencies (3.10).
4. Apply version limits (3.10).
5. Resolve conflict groups (3.10). If something was removed, drop requests that existed only as its dependency and repeat from step 3. Limit: 10 rounds, then an internal error.
6. The pure part ends here. Hand the list to the downloads subsystem.
7. Read each `Info.plist` (3.11).
8. Choose nested plug-ins, sort, and create entries (3.11).
9. Validate the result (3.14).

"Target ≥ N" below means the target Darwin major version is N or higher. When a rule has a finer limit, such as 21.4, attach that limit to the request, so it ends up in `MinKernel`.

### 3.2 Always

| Rule | Condition | Add | Mark |
|---|---|---|---|
| BASE-1 | always | Lilu, VirtualSMC | VERIFIED (Dortania: no system boots without them) |
| BASE-2 | always, unless NootRX or NootedRed is chosen | WhateverGreen | VERIFIED (Dortania: required, all GPUs benefit) |
| BASE-3 | always | USBToolBox, plus UTBMap if a USB map exists, otherwise UTBDefault | VERIFIED (USBToolBox README) |

The reference adds WhateverGreen only when its GPU loop reaches a matching card, so it can be missing. We always add it.

### 3.3 Processor

| Rule | Condition | Add | Mark |
|---|---|---|---|
| CPU-1 | Intel | SMCProcessor, SMCSuperIO | VERIFIED (Dortania: both not for AMD) |
| CPU-2 | AMD, range 21.4.0 and up | AppleMCEReporterDisabler | VERIFIED (Dortania). Dortania ties it to SMBIOS MacPro6,1, MacPro7,1 and iMacPro1,1. We add it for every AMD system. Its `Info.plist` acts only on the board IDs of these three models, so on another one it should do nothing. |
| CPU-3 | more than one processor socket, range 19.0.0 and up | AppleMCEReporterDisabler | VERIFIED (Dortania) |
| CPU-4 | Arrow Lake | AppleMCEReporterDisabler | REFERENCE-ONLY |
| CPU-5 | no AVX2, target ≥ 22 | CryptexFixup | VERIFIED (CryptexFixup README). AMD Polaris, Vega and Navi drivers also need AVX2, so compatibility must block those pairs. |
| CPU-6 | Intel high-end desktop or server family | CpuTscSync | VERIFIED (Dortania: needed on many HEDT and server boards, never on AMD). CPUs without MSR 03Bh are not supported on macOS 12+ (CpuTscSync README). |

The CPU-6 families are: Cascade Lake-X/-W/-P, Skylake-X/-W/-SP, Broadwell-E/-EP/-EX, Haswell-E/-EP/-EX, Ivy Bridge-E/-EP/-EX, Sandy Bridge-E/-EP, and first-generation Core or older families only if the brand contains "Xeon". The hardware subsystem should expose this as `CpuFamily::is_hedt()`. REFERENCE-ONLY for the exact list.

Not added automatically:

- **CpuTopologyRebuild** (hybrid Intel CPUs, 12th generation and newer). The reference always adds it above six cores and turns on its `ctrsmt=full` mode. Dortania calls it experimental, and its README reports random boot failures, mainly with `-v`. VERIFIED. Tier Experimental, off.
- **ForgedInvariant** on ASUS laptops. The reference always adds it there. Its license is non-standard (section 8). Tier Experimental, off; offer it as a troubleshooting step for "very slow, or freezes after sleep".
- **Legacy power management kexts** for Sandy Bridge and Ivy Bridge on macOS 13+. They need Apple files patched by OpenCore Legacy Patcher. Not in version 1; compatibility should offer macOS 12 at most.

### 3.4 System behavior

| Rule | Condition | Add | Mark |
|---|---|---|---|
| SYS-1 | SMBIOS is MacPro7,1 | RestrictEvents | VERIFIED (README: blocks false memory and PCI warnings) |
| SYS-2 | CPU brand does not contain " Core" (AMD, Xeon, Pentium, Celeron) | RestrictEvents | VERIFIED for AMD (README: CPU name patch). REFERENCE-ONLY for other Intel names. |
| SYS-3 | target ≥ 23 | RestrictEvents | REFERENCE-ONLY for the limit. The README confirms the purpose: the `sbvmm` option lets unsupported models receive macOS updates. |

### 3.5 Audio

1. Look at codecs in the order reported. Ignore HDMI and DisplayPort codecs. Take the first codec found in the layout table (4.3). REFERENCE-ONLY for "first one".
2. If found and target ≤ 24: add AppleALC and choose a layout (3.12). VERIFIED (AppleALC, Dortania).
3. If found and target = 25: macOS 26 no longer includes the audio driver that AppleALC patches. VERIFIED (Dortania Tahoe page). Add nothing by default and return notice `AUDIO_TAHOE`. If the user accepts the experimental option, add **SimpleHDA only**.
   - Do not add AppleALC as well. Current SimpleHDA contains the AppleALC settings, and its installation steps use only Lilu, then SimpleHDA. It tolerates a separate AppleALC, so the reference's pair works, but the second kext has no benefit. VERIFIED (SimpleHDA README; its `Info.plist` needs Lilu 1.7.1).
   - Never combine it with VoodooHDA. VERIFIED (same README).
4. If no codec matches: notice `AUDIO_UNKNOWN`, no kext.

### 3.6 Graphics

This subsystem trusts `usable` from compatibility and never makes an unsupported GPU supported.

| Rule | Condition | Result | Mark |
|---|---|---|---|
| GPU-1 | Intel graphics or supported AMD card | WhateverGreen (from BASE-2) | VERIFIED (Dortania) |
| GPU-2 | Navi 21 or Navi 23 (RX 6600 to RX 6900 class) | WhateverGreen, no question. NootRX is a later troubleshooting option. | Same default as the reference |
| GPU-3 | Navi 22 (RX 6700 class) | Only NootRX can help. Not in version 1. Notice `GPU_NEEDS_EXPERIMENTAL`. | VERIFIED (NootRX README) |
| GPU-4 | AMD integrated Vega | Only NootedRed can help. Not in version 1. Same notice. | VERIFIED (NootedRed README) |
| GPU-5 | Intel Xe integrated (11th to 14th generation) | WhateverXe is experimental and needs changes inside macOS after install. Not in version 1. Same notice. | VERIFIED (WhateverXe README) |
| GPU-6 | NVIDIA Turing or newer | No driver in version 1. Same notice. | REFERENCE-ONLY |

WhateverGreen, NootRX, NootedRed and WhateverXe must never be used together. VERIFIED for WhateverXe; REFERENCE-ONLY for the full group. Note a reference bug to avoid: on a computer with Intel graphics and a Navi 22 card, its order of selection can leave the Intel graphics without WhateverGreen.

### 3.7 Network

Each device is checked against the named groups in 4.2. A device can match one group only (enforced in tests).

**Wired**

| Group | Kext | Range | Mark |
|---|---|---|---|
| `eth_intel_mausi` | IntelMausi; if the device is not listed in its `Info.plist`, IntelMausiEthernet | IntelMausi: none. IntelMausiEthernet: 19.0.0 and up (its 3.0.1 asks for macOS 10.15) | VERIFIED (Dortania: IntelMausi by default, Mieze's version for Rocket Lake and newer or with VT-d). The automatic fallback is DESIGN. IntelMausi 1.0.8 does not list 8 of our 59 IDs: 8086-0DC5 to 0DC8 and 8086-550E to 5511. |
| `eth_intel_i225` | AppleIGC | 19.0.0 and up | VERIFIED (Dortania 10.15+; device IDs match its `Info.plist`) |
| `eth_intel_igb` (I210, I211 and similar) | AppleIGB | 21.0.0 and up | VERIFIED (Dortania: macOS 12+, may be unstable). Its author reports lost connections on X570 and TRX40 boards and publishes v5.11 only as a DEBUG build, so the person must be told. The reference sets no limit. On macOS 11 a different kext is needed: notice `NET_NO_DRIVER`. |
| `eth_realtek_8111` | RealtekRTL8111 2.4.2 | 18.0.0 and up | VERIFIED (Dortania: 2.3+ needs 10.14; the driver's README tells AMD users to stay on 2.4.2) |
| `eth_realtek_8111`, only 10EC-8168 and 1186-8168 | RealtekRTL8111 2.2.2, a build of its own | 17.x only | VERIFIED (Dortania and the author's changelog: 10.12+; its `Info.plist` names only these two of the four IDs). Pinned as `realtekrtl8111-high-sierra`. |
| `eth_realtek_8100` | none: notice `NET_NO_DRIVER`, and advise a USB network adapter | - | RealtekRTL8100 exists, but its author closed the project without a release, so there is no file that we can pin. |
| `eth_realtek_812x` | RTL812xLucy | 19.0.0 and up | VERIFIED (Dortania: 10.15+). LucyRTL8125Ethernet is discontinued; do not offer it. |
| `eth_atheros_e2200` | AtherosE2200Ethernet | none | VERIFIED (Dortania). Killer E2500 is a Realtek chip and matches the Realtek group by its ID. |
| `eth_aquantia` | none; needs a quirk from the config subsystem (3.12) | - | VERIFIED (OpenCore manual) |
| `eth_intel_x500`, `eth_broadcom_57xx` | not in version 1: notice `NET_NO_DRIVER` | - | IntelLucy and CatalinaBCM5701Ethernet need more testing. For the Broadcom kext, OCLP limits it to old Macs, while the reference uses it everywhere. UNCERTAIN |

**Intel Wi-Fi** (`wifi_intel`)

There are two drivers and they must never be loaded together. VERIFIED (OpenIntelWireless documentation).

| | AirportItlwm | itlwm |
|---|---|---|
| Wi-Fi menu | Normal macOS menu | Needs the HeliPort app |
| Works in macOS recovery (online install) | Yes | No, says Dortania |
| WPA-Enterprise networks | Yes | No |
| Hidden networks | No | Yes |
| Location services | Yes | No |
| AirDrop | No | No |
| Builds | One per macOS version | One for all |

The upstream release v2.3.0 has AirportItlwm builds for macOS 10.13 to 14.4 and later 14.x. There is none for macOS 15 or 26. VERIFIED (release files).

Automatic choice (DESIGN, based on those facts):

| Target | Choice | Entries |
|---|---|---|
| 20, 21, 22 | AirportItlwm | One build, limited to that major version: `N.0.0` to `N.99.99` |
| 23 | AirportItlwm | **Two builds**: "Sonoma 14.0" from 23.0.0 to 23.3.99, and "Sonoma 14.4" from 23.4.0 to 23.99.99 |
| 24, 25 | itlwm | One entry. Notices `WIFI_NEEDS_HELIPORT` and `WIFI_NOT_IN_INSTALLER`. |

- The two Sonoma builds share a bundle identifier and a folder name. Store them as `AirportItlwm-Sonoma14.0.kext` and `AirportItlwm-Sonoma14.4.kext`: OpenCore's validator rejects two enabled entries with the same `BundlePath`. VERIFIED (`ValidateKernel.c`). `ExecutablePath` stays `Contents/MacOS/AirportItlwm`.
- The reference chooses only one Sonoma build and gives the 14.4 build a lower limit of 23.0.0, so it could load on 14.0 to 14.3.
- The reference's default for macOS 14 to 26 is **ForbiddenItlwm**. We do not follow it. Its own guide says it was tested on one computer, supports only specific macOS build numbers for its main feature, and requires a rollback plan. VERIFIED (ForbiddenItlwm README and INSTALL). Tier Experimental, not in version 1.
- The reference also offers AirportItlwm on macOS 15 and 26 together with old Apple Wi-Fi files and OCLP patches. Not in version 1.
- **Secure Boot.** The itlwm documentation says AirportItlwm needs Apple Secure Boot (or a `Kernel > Force` entry for IO80211Family) on macOS 10.15 and older. Dortania says it needs Secure Boot in general, and advises against forcing. UNCERTAIN for macOS 11 to 14. Safe choice: when AirportItlwm is selected, ask the config subsystem to keep `SecureBootModel` at a value other than `Disabled`.

**Sample passwords inside itlwm.** The released `Info.plist` has example networks under `IOKitPersonalities/itlwm/WiFiConfig`. VERIFIED (itlwm source). Always remove all `WiFi_N` children. If the user agreed to save a network, write one child `WiFi_1` with `ssid` and `password`. This password is stored as readable text on the EFI partition:

- it needs separate consent, off by default;
- it must never appear in logs, crash reports, exported reports or previews;
- the reference copies *all* saved Windows networks. We never do that.

**Broadcom Wi-Fi**

| Group | Target 20 to 22 | Target ≥ 23 |
|---|---|---|
| `wifi_brcm_native`: 14E4:43A0, 43A3, 43BA | No kext needed. VERIFIED (AirportBrcmFixup README) | No driver |
| `wifi_brcm_patched`: the other 18 IDs in 4.2 | AirportBrcmFixup, range 20.0.0 to 22.99.99 | No driver |

- macOS 14 removed Broadcom Wi-Fi. VERIFIED (Dortania). Two workarounds exist: OCLP root patches, and the young SimpleBCM kext, which needs neither patches nor blocks (its README). Neither is in version 1. Return `WIFI_BROADCOM_REMOVED`, and let compatibility suggest macOS 13.
- AirportBrcmFixup has two nested plug-ins. `AirPortBrcm4360_Injector` must not load on macOS 11+: policy Never. VERIFIED (README). `AirPortBrcmNIC_Injector`: policy Always. The README says injectors are only needed for IDs macOS does not know, so this may be more than some cards need; it is harmless as far as known (UNCERTAIN).

**Other Wi-Fi**: `wifi_atheros`, `wifi_rtw88` and `wifi_rtw89` get no kext in version 1. Notice `NET_NO_DRIVER`. Reasons: Atheros support ended after macOS 10.13 for eight IDs and needs patched Apple files later; Feixiao (rtw88) was validated by its author on one chip, RTL8821CE; AirPort_RTW89 is a preview that needs the old Wi-Fi files and `SecureBootModel` set to Disabled. VERIFIED (their READMEs).

**No usable network at all**: if no device has a driver for the target, return `NET_NONE`. The reference adds NullEthernet when all network devices are USB, or when there are none. That kext dates from 2016 and normally needs a matching ACPI device. We do not add it (UNCERTAIN).

### 3.8 Bluetooth

Rows are cumulative for the matching brand.

| Brand (USB group) | Target 20 | Target ≥ 21 | Mark |
|---|---|---|---|
| `bt_intel` | IntelBluetoothFirmware, IntelBluetoothInjector | IntelBluetoothFirmware, IntelBTPatcher, BlueToolFixup | VERIFIED (IntelBluetoothFirmware docs: remove the injector on macOS 12+) |
| `bt_broadcom` | BrcmBluetoothInjector, BrcmFirmwareData, BrcmPatchRAM3 | BrcmFirmwareData, BrcmPatchRAM3, BlueToolFixup | VERIFIED (BrcmPatchRAM README) |
| `bt_csr`: 0A12:0001 | none | BlueToolFixup | REFERENCE-ONLY |
| Vendor 05AC (Apple) | none | none | DESIGN |
| `bt_atheros` | not in version 1 | not in version 1 | - |

- Order: injector, firmware data, PatchRAM. VERIFIED (Dortania).
- `BrcmFirmwareRepo.kext` cannot be loaded by OpenCore and fails validation. Policy Never. VERIFIED (`ValidateKernel.c`).
- BlueToolFixup needs two NVRAM values (3.12).
- The reference tests the CSR ID as "is this text contained in the last list item". Use exact comparison.
- Never combine IntelBTPatcher with BTLEAdvFixup: both hook the same function and Lilu panics. VERIFIED (ForbiddenItlwm INSTALL).

### 3.9 Laptop, storage and USB

**Laptop basics**

| Rule | Condition | Add | Mark |
|---|---|---|---|
| LAP-1 | laptop | SMCBatteryManager | VERIFIED (Dortania: laptops only) |
| LAP-2 | laptop | BrightnessKeys | VERIFIED for purpose (README) |
| LAP-3 | ACPI subsystem reports battery fields wider than 8 bits | ECEnabler | VERIFIED (README) |
| LAP-4 | laptop | VoodooPS2Controller, **always**. A desktop with a PS/2 keyboard gets only the hint `kexts.roundKeyboard` | VERIFIED (Dortania: most laptop keyboards are PS/2, include it even with an I2C, USB or SMBus trackpad). The reference adds it only if a PS/2 device was reported, so the built-in keyboard may not work. |

Left out on purpose:

- SMCLightSensor: Dortania warns against it without a real sensor. The reference adds it to every laptop. Tier Optional.
- SMCDellSensors: only for Dell machines that support it. Tier Optional.
- AsusSMC, YogaSMC: comfort functions with extra needs. Tier Optional, later.
- Microsoft Surface: BigSurface replaces most of the laptop kexts and needs its own ACPI files. VERIFIED (README). Not in version 1; return `SURFACE_UNSUPPORTED`.

**Trackpad**

For each input device, take the first match. Then join the results.

| Step | Condition | Result | Mark |
|---|---|---|---|
| 1 | I2C bus and ID in `input_synaptics_rmi` | VoodooI2C + VoodooRMI with nested RMII2C | VERIFIED (VoodooRMI README lists the IDs) |
| 2 | I2C bus and ID in `input_alps` | VoodooI2C + VoodooI2CHID, notice `TRACKPAD_LIMITED` | AlpsHID is required for gestures but needs its own VoodooI2CHID build. VERIFIED (AlpsHID README). Later. |
| 3 | any other I2C device | VoodooI2C + VoodooI2CHID | VERIFIED (Dortania: also right for ELAN1200 and newer) |
| 4 | PS/2 bus, ID in `input_elan_smbus` | VoodooSMBus, and drop nested VoodooPS2Mouse. Only if the PC has a controller that its `Info.plist` names (2.2: 8086-9D23, 8086-9D60, 8086-A323), otherwise the pointer would be lost | VERIFIED (VoodooSMBus README and `Info.plist`). IDs REFERENCE-ONLY |
| 5 | PS/2 bus, ID starts with "SYN", **and** `smbus_capable == Some(true)` | VoodooRMI with nested RMISMBus, and the VoodooSMBus that lies beside it in the same archive | VERIFIED (VoodooRMI README: only if the device supports it; Windows shows "Synaptics SMBus Device") |
| 6 | anything else | VoodooPS2Controller alone | DESIGN: basic trackpad function is better than none |

The reference adds VoodooRMI to every PS/2 device whose ID starts with "SYN", without checking SMBus.

If steps 1 and 3 both match on one computer, add both. If steps 4 and 5 both match, step 5 wins.

**Storage**

| Rule | Condition | Add | Mark |
|---|---|---|---|
| STO-1 | any NVMe controller (PCI class 01 08 02) | NVMeFix, range 18.0.0 and up | VERIFIED (README) |
| STO-2 | SATA controller in `sata_ctlna`, target ≥ 20, kind Ahci or Other | CtlnaAHCIPort | VERIFIED for the macOS version (Dortania). ID list REFERENCE-ONLY. Dortania advises testing without it first. We add it because the alternative is an installer that shows no disk. |
| STO-3 | storage kind Raid (Intel RST or VMD) | no kext, notice `STORAGE_RAID` | Common IDs are 8086:2822 and 8086:282A. macOS has no driver for this mode; the firmware must be set to AHCI. UNCERTAIN for the ID list |
| STO-4 | SK Hynix PC711, 1C5C:174A or 1C5C:1639, target 20 to 24 | PC711Probe only if the user accepts it, otherwise `SSD_PC711` | VERIFIED (README): without it, tested drives crash the kernel on macOS 11 to 15; one tested drive works without a kext on 26. The README names the PC711, BC711 and BC511 models; that every drive with these IDs is affected is UNCERTAIN. The license allows non-commercial use only. Never with PC711ProbeForce. |

**USB controllers**

| Rule | Condition | Add | Mark |
|---|---|---|---|
| USB-1 | Intel controller in `xhci_unsupported` | XHCI-unsupported | VERIFIED for purpose (Dortania). ID list REFERENCE-ONLY |
| USB-2 | AMD controller | never XHCI-unsupported | VERIFIED (Dortania: not for AMD) |

GenericUSBXHCI (certain Ryzen laptops) is described by its author as an experimental workaround. Not in version 1.

**Card readers**: default is no kext. RealtekCardReader (range 18.0.0 to 25.99.99, BSD-3) can be switched on as an extra; it is a beta. VERIFIED (README lists all 14 IDs). Prefer it over Sinetek-rtsx, which the reference uses for nine of the IDs, although Sinetek was tested by its author on RTS525A only.

**Fingerprint readers**: none. macOS cannot use them. The reference offers NativeTouchID for one device (27C6:533C); it needs a background program inside macOS.

### 3.10 Dependencies, versions, conflicts

**Dependencies.** For each request, add every kext in `requires`, with reason `NeededBy(id)`. Keep a visited set, because dependency loops are possible. The catalog itself must not contain loops; test that.

**Version limits.**

1. Effective range = request range ∩ variant range ∩ range of every kext it depends on.
2. If the effective range does not overlap the target major version, remove the request. Severity: Boot tier = error `KEXT_NOT_FOR_VERSION`; others = the notice for that device.
3. **Never force a kext onto an unsupported version.** The reference asks to force-load, default No. Our answer is always No. This also means we never add `-lilubetaall`.

**Conflicts.** Only one member per group may survive. The winner is chosen in this order:

1. a member requested by the user;
2. the higher `priority` from table 4.1;
3. the lower `order`.

If two different members are requested by the user, return `CHOICE_CONFLICT` and change nothing. Record each loser in `reasons`. The reference lets the last one selected win, which depends on device order in the hardware report.

| Group | Members |
|---|---|
| Graphics | WhateverGreen, NootRX, NootedRed, WhateverXe |
| IntelWifi | AirportItlwm, itlwm, ForbiddenItlwm |
| Audio | AppleALC, SimpleHDA (new; not in the reference) |
| Skywalk | IOSkywalkFamily, SimpleBCM |
| IntelBtPatch | IntelBTPatcher, BTLEAdvFixup |
| UsbMap | UTBMap, UTBDefault (new) |
| IntelEthernet | IntelMausi, IntelMausiEthernet (new) |
| Realtek25 | RTL812xLucy, LucyRTL8125Ethernet |
| Sata | CtlnaAHCIPort, SATA-unsupported |
| Pc711 | PC711Probe, PC711ProbeForce |
| CardReader | RealtekCardReader, Sinetek-rtsx |
| Tsc | CpuTscSync, ForgedInvariant, AmdTscSync, VoodooTSCSync |

**Turning a kext off in advanced mode.** Boot tier cannot be turned off. For others, first show which kexts depend on it, then remove those too, and remove dependencies nothing else needs.

### 3.11 Info.plist reading, nested plug-ins, load order

**Finding bundles.** Walk each staged kext folder for directories that end in `.kext` (ASCII, ignoring case). Sort paths by bytes before use, so file system order has no effect. Reject symbolic links and any path that leaves the staging folder. Ignore `.dSYM` folders and `__MACOSX`.

**Reading one bundle.**

1. Open `Contents/Info.plist`. If absent, try `Info.plist` in the bundle root. Otherwise fail with `KEXT_BROKEN`.
2. Parse XML and binary property lists. Maximum size 4 MiB. Do not resolve external XML entities.
3. Read `CFBundleIdentifier` (required, non-empty), `CFBundleExecutable`, `CFBundleVersion`, `OSBundleLibraries` (dictionary of identifier to minimum version), `IOKitPersonalities`.
4. If `CFBundleExecutable` exists, the executable path is `Contents/MacOS/<name>`, and that file must exist.
   - File missing and catalog says `has_code = true`: `KEXT_BROKEN`. The reference writes an empty path instead; the kext would then load without its code and do nothing.
   - File missing and `has_code = false`: empty `ExecutablePath`.
5. The identifier must equal the catalog's `identifier`, compared without regard to ASCII case. Otherwise `KEXT_BROKEN`.
6. An identifier still containing `$(` or `${` means unbuilt source was packaged: `KEXT_BROKEN`.
7. A nested bundle that the catalog does not list is an error. With pinned files it can only happen when we update the catalog, so continuous integration catches it.

**Device check.** For PCI drivers with a device-specific rule, confirm that the device is matched in `IOKitPersonalities`. OpenCore does not do this; it is our own safety net (DESIGN).

- `IOPCIMatch` and `IOPCIPrimaryMatch` are space-separated values. `0x43a014e4` means device 43A0, vendor 14E4: the low 16 bits are the vendor. VERIFIED (kext property lists).
- A value may have a mask: `0x00008086&0x0000ffff` matches every device of vendor 8086. VERIFIED (itlwm `Info.plist`).
- `IONameMatch` may be a string or list, with entries like `pci14e4,43a0`.
- No match: for IntelMausi, switch to IntelMausiEthernet; for others, notice `NET_NO_DRIVER` and remove the kext. Skip this check if a kext has none of these keys.

**Nested plug-ins.** OpenCore does not load `PlugIns` by itself; each needs its own entry. VERIFIED (OpenCore manual). Policies:

| Parent | Plug-in | Policy |
|---|---|---|
| VoodooPS2Controller | VoodooPS2Keyboard, VoodooPS2Trackpad | Always |
| | VoodooPS2Mouse | Unless VoodooSMBus is selected on its own (step 4). VoodooRMI needs it enabled. VERIFIED (both READMEs) |
| | VoodooInput | Unless VoodooRMI is selected |
| VoodooI2C | VoodooGPIO, VoodooI2CServices | Always |
| | VoodooInput | Never |
| VoodooRMI | VoodooInput | Always |
| | RMII2C | If an I2C Synaptics device was found |
| | RMISMBus | If step 5 matched |
| beside VoodooRMI, not inside | VoodooSMBus 3.0, called `VoodooSMBus-RMI.kext` | If step 5 matched. Never together with the standalone VoodooSMBus, which has the same identifier |
| AirportBrcmFixup | AirPortBrcmNIC_Injector | Always |
| | AirPortBrcm4360_Injector | Never |

Exactly **one** VoodooInput may be loaded. VERIFIED (Dortania: choose one, disable the rest). VoodooRMI requires its own copy. VERIFIED (VoodooRMI README). Otherwise we use the one from VoodooPS2Controller, which every laptop has. The reference keeps whichever comes first in alphabetical order, which contradicts the VoodooRMI instructions.

**Sorting.** Use Kahn's algorithm with a priority queue, so there is exactly one valid result.

1. Nodes are the bundles chosen above. Each has a key `(catalog order, plug-in order, BundlePath)`. Plug-in order: the parent is 0, then the order in the catalog.
2. Add an edge from A to B ("A before B") when:
   - B's `OSBundleLibraries` contains A's identifier. If several bundles share that identifier (the two AirportItlwm builds), connect all of them;
   - B's catalog entry lists A in `load_after`;
   - B is nested in A, **except** when `load_after` says the opposite.
3. Repeatedly output the ready node with the lowest key.
4. If nodes remain, there is a loop: internal error `ORDER_CYCLE`, naming the bundles.

Required `load_after` facts:

| Bundle | After | Mark |
|---|---|---|
| VoodooPS2Controller, VoodooI2C | the chosen VoodooInput | VERIFIED (Dortania) |
| VoodooInput inside VoodooPS2Controller | nothing; ignore the nesting edge | needed for the rule above |
| VoodooGPIO, VoodooI2CServices | nothing; ignore the nesting edge | VERIFIED: VoodooI2C's `Info.plist` depends on both |
| VoodooInput inside VoodooRMI | VoodooRMI | VERIFIED (README) |
| VoodooSMBus of VoodooRMI (`VoodooSMBus-RMI.kext`) | VoodooInput inside VoodooRMI | VERIFIED (README) |
| RMISMBus / RMII2C | VoodooSMBus / VoodooI2C | VERIFIED (README) |
| BrcmPatchRAM3 | BrcmFirmwareData, BrcmBluetoothInjector | VERIFIED (Dortania) |
| IntelBTPatcher | Lilu, IntelBluetoothFirmware | REFERENCE-ONLY |
| UTBMap, UTBDefault | USBToolBox | VERIFIED (README: declared as dependency) |

**Missing dependencies.** For each identifier in `OSBundleLibraries`:

- in our set: check that the ranges overlap. If the dependency covers less, narrow the dependent's range to the overlap. Empty overlap: `DEPENDENCY_MISSING`;
- starts with `com.apple.`: assume macOS provides it;
- anything else: `DEPENDENCY_MISSING`. Stop the build.

**Duplicate identifiers.** Two bundles may share an identifier only if their ranges do not overlap. Otherwise it is an internal error. OpenCore refuses the second one when an identifier is already present. VERIFIED (`PrelinkedContext.c`).

**Creating the entry.**

- `Arch` = `Any`; `Enabled` = true.
- `BundlePath` = install folder, plus the nested path, with `/`.
- `MinKernel` and `MaxKernel` = effective range from the **catalog**. Do not add the target version as a limit. Two exceptions, where the build is made for one macOS version: AirportItlwm and (later) ForbiddenItlwm and BTLEAdvFixup. This way an EFI keeps working after a macOS update if the kexts support it.
- `Comment` = `<id> <CFBundleVersion>`, ASCII only. VERIFIED (manual: ASCII).

### 3.12 Requests to other subsystems

| When | Request | Mark |
|---|---|---|
| Lilu is present | `Kernel > Quirks > DisableLinkeditJettison = true` | VERIFIED (`ocvalidate` reports an error without it) |
| BlueToolFixup | NVRAM `7C436110-AB2A-4BBB-A880-FE41995C9F82`: `bluetoothExternalDongleFailed` = 1 byte `00`; `bluetoothInternalControllerInfo` = 14 bytes `00` | VERIFIED (BrcmPatchRAM README) |
| AppleALC or SimpleHDA | `layout-id` for the audio controller | VERIFIED (AppleALC) |
| VoodooI2C and `gpio_trackpad_ready == false` | boot argument `-vi2c-force-polling` | VERIFIED that it exists (VoodooI2C). The reference sets it always. Polling uses more power. |
| RestrictEvents and target ≥ 23 | `revpatch=sbvmm`, plus `cpuname` for AMD | README confirms the options; the exact combination is REFERENCE-ONLY |
| AirportBrcmFixup with a non-native ID | `IOName = pci14e4,43a0` for that device | REFERENCE-ONLY |
| AirportItlwm | `Misc > Security > SecureBootModel` not `Disabled` | see 3.7 |
| Aquantia Ethernet | `ForceAquantiaEthernet` quirk, `DisableIoMapper` off, VT-d enabled in the BIOS | VERIFIED (OpenCore manual; tested there on AQC-107s only) |

No kext in version 1 needs `Kernel > Block`. If the old Wi-Fi files are added later, the config subsystem must block `com.apple.iokit.IOSkywalkFamily` with strategy Exclude from 23.0.0.

**Choosing an audio layout.** The reference picks at random, so two runs can differ. Our method:

1. The user's choice, if it exists for this codec.
2. Score each layout. For comparison, lower the case and remove everything except letters and digits. +100 if the comment contains the full board model; +10 per matching word of the board name (words split at spaces and underscores, at least 4 characters, not a brand name); +5 if the comment names one of the authors Mirone, InsanelyDeepak, Toleda or DalianSky (REFERENCE-ONLY).
3. Highest score wins; a tie goes to the lowest layout number.
4. Return the others in the same order. After installation the UI can offer "No sound? Try the next setting" without asking about numbers.

The author's comment is the only evidence, so the first layout often may not be right. Say so in the UI (`AUDIO_TRY`).

### 3.13 USB mapping

How the ports are found and chosen is in `10-usb-ports.md`. That document wins where the two differ.

macOS supports at most 15 ports per USB controller. A USB 3 socket counts as two: one USB 2 and one USB 3 port. VERIFIED (Dortania).

**Without a map**: use USBToolBox + UTBDefault. It turns on all ports but does **not** lift the limit, so ports after the fifteenth do not work. VERIFIED (USBToolBox README). Notice `USB_NOT_MAPPED`.

**XhciPortLimit stays off, always.** The OpenCore manual says to avoid it, the USBToolBox tool README says it is broken from macOS 11.3, and Dortania warns of data corruption. VERIFIED. The reference tells users to turn it on if they have more than 15 ports. Do not copy that advice.

**With a map**: Windows can be used to make the map before macOS is installed, since port numbers are the same. VERIFIED (USBToolBox README). Then replace UTBDefault with our generated `UTBMap.kext`; UTBDefault must be removed. VERIFIED (README).

```rust
pub struct UsbMap { pub controllers: Vec<UsbMapController> }
pub struct UsbMapController { pub matcher: ControllerMatch, pub ports: Vec<UsbMapPort> }
pub enum ControllerMatch {
    PciId { id: PciId, subsystem: Option<PciId> },
    BusDeviceFunction(u8, u8, u8),
    AcpiName(String),
}
pub struct UsbMapPort { pub index: u8, pub speed: UsbSpeed, pub connector: u8, pub label: String }
```

Rules for `UTBMap.kext/Contents/Info.plist` (codeless, no executable). VERIFIED (USBToolBox README and tool source):

- Root: usual bundle keys, `CFBundlePackageType` = `KEXT`, `OSBundleRequired` = `Root`, `OSBundleLibraries` = { `com.dhinakg.USBToolBox.kext`: `1.0.0` }. Use our own `CFBundleIdentifier`, for example `org.<project>.usbmap`.
- One personality per controller:
  - `CFBundleIdentifier` = `com.dhinakg.USBToolBox.kext`
  - `IOClass` and `IOMatchCategory` = `USBToolBox`; `IOProviderClass` = `IOPCIDevice`
  - one matching key: `IOPCIPrimaryMatch` = `0x<device><vendor>` (plus `IOPCISecondaryMatch` for the subsystem), **or** `IOPropertyMatch` = { `pcidebug`: `bus:device:function` }, **or** `IONameMatch` = the last part of the ACPI path
  - `IOProviderMergeProperties` = { `ports`: {...}, `port-count`: data }
- Port names: `HS01`, `HS02`... for USB 2 on an XHCI controller, `SS01`... for USB 3, `PRT1`... otherwise.
- Each port: `port` = index as 4 bytes, lowest byte first; `UsbConnector` = integer.
- `port-count` = highest selected index, 4 bytes, lowest byte first.
- Two controllers with the same PCI ID: do not match by ID. Use `pcidebug`, or the ACPI name.
- Connector values: 0 = USB 2 Type-A, 3 = USB 3 Type-A, 8 = Type-C USB 2 only, 9 = Type-C with switch, 10 = Type-C without switch, 255 = internal. Bluetooth and webcams should be 255. If a Type-C device keeps the same port when the plug is flipped, use 9; otherwise 10.
- At most 15 ports per controller. If the user has more, keep in this order: internal devices, ports used during the test, USB 3 ports, the rest. Then list what was left out.

### 3.14 Final checks

Run these on the result before it is written. Any failure stops the build.

1. Lilu is before every kext that depends on it, and VirtualSMC is before its sensors.
2. No duplicate `BundlePath`.
3. No overlapping ranges for the same identifier.
4. `BundlePath` ends in `.kext`, `PlistPath` in `.plist`. Allowed characters in paths: letters, digits, `.`, `_`, `-`, `/`, space.
5. The path length limit in OpenCore is 192 characters including the `Kexts\` prefix and the end marker. Limit `BundlePath` + `/` + the longer of the other two paths to 180. VERIFIED for 192 (`OcStorageLib.h`); 180 is our safety margin.
6. `MinKernel` ≤ `MaxKernel` if both exist.
7. All files exist in the output folder, with the exact same letter case.
8. If available, run the `ocvalidate` tool from the same OpenCore release. It checks points 1, 2 and 4 as well as known executable paths. VERIFIED (`KextInfo.c`).

---

## 4. Data tables

### 4.1 Kext catalog for version 1

`order` is the row number. "Build repo" is Dortania's build repository, whose index gives a version, link and SHA-256 for each build (`https://raw.githubusercontent.com/dortania/build-repo/builds/latest.json`). The reference always uses the newest version. We pin a version and hash in the catalog and update them after testing. Versions are those listed in December 2026.

| # | Kext | Tier | Requires | Range | Group (priority) | Source |
|---|---|---|---|---|---|---|
| 1 | Lilu | Boot | - | - | - | Build repo, 1.7.3 |
| 2 | VirtualSMC | Boot | Lilu | - | - | Build repo, 1.3.9 |
| 3 | SMCProcessor | Feature | VirtualSMC | - | - | In VirtualSMC |
| 4 | SMCSuperIO | Feature | VirtualSMC | - | - | In VirtualSMC |
| 5 | SMCBatteryManager | Feature | VirtualSMC | - | - | In VirtualSMC |
| 6 | WhateverGreen | Boot | Lilu | - | Graphics (10) | Build repo, 1.7.2 |
| 7 | AppleALC | Feature | Lilu | max 24.99.99 | Audio (10) | Build repo, 1.9.9 |
| 8 | SimpleHDA | Experimental | Lilu | 25.0.0 to 25.99.99 | Audio (20) | github.com/laobamac/SimpleHDA |
| 9 | RestrictEvents | Feature | Lilu | - | - | Build repo, 1.1.7 |
| 10 | CryptexFixup | Boot | Lilu | min 22.0.0 | - | Build repo, 1.0.6 |
| 11 | AppleMCEReporterDisabler | Boot | - (codeless) | from the rule | - | A file of dortania/OpenCore-Legacy-Patcher at a fixed commit. Its `Info.plist` is the same as in acidanthera/bugtracker, attachment 3703498, which has no fixed address |
| 12 | CpuTscSync | Boot | Lilu | - | Tsc (10) | Build repo, 1.1.3 |
| 13 | NVMeFix | Feature | Lilu | min 18.0.0 | - | Build repo, 1.1.4 |
| 14 | PC711Probe | Experimental | Lilu | 20.0.0 to 24.99.99 | Pc711 (10) | github.com/hrx114514x/PC711Probe |
| 15 | CtlnaAHCIPort | Boot | - | min 20.0.0 | Sata (10) | 3.4.1, see below |
| 16 | USBToolBox | Boot | - | - | - | github.com/USBToolBox/kext |
| 17 | UTBMap | Boot | USBToolBox (codeless) | - | UsbMap (20) | Generated by us |
| 18 | UTBDefault | Boot | USBToolBox (codeless) | - | UsbMap (10) | In the USBToolBox zip |
| 19 | XHCI-unsupported | Boot | - (codeless) | - | - | daliansky/OS-X-USB-Inject-All 0.8.1 |
| 20 | IntelMausi | Feature | - | - | IntelEthernet (20) | Build repo, 1.0.9 |
| 21 | IntelMausiEthernet | Feature | - | min 19.0.0 | IntelEthernet (10) | github.com/Mieze/IntelMausiEthernet |
| 22 | RealtekRTL8111 | Feature | - | 2.4.2: min 18.0.0. 2.2.2: only 17.x | - | github.com/Mieze/RTL8111_driver_for_OS_X |
| 23 | RealtekRTL8100 | Feature | - | - | - | None, see below |
| 24 | RTL812xLucy | Feature | - | min 19.0.0 | Realtek25 (10) | github.com/Mieze/RTL812xLucy |
| 25 | AppleIGC | Feature | - | min 19.0.0 | - | github.com/SongXiaoXi/AppleIGC |
| 26 | AppleIGB | Feature | - | min 21.0.0 | - | github.com/donatengit/AppleIGB |
| 27 | AtherosE2200Ethernet | Feature | - | - | - | github.com/Mieze/AtherosE2200Ethernet |
| 28 | AirportItlwm | Feature | - | per build, 3.7 | IntelWifi (20) | OpenIntelWireless/itlwm v2.3.0 |
| 29 | itlwm | Feature | - | - | IntelWifi (10) | same release |
| 30 | AirportBrcmFixup | Feature | Lilu | max 22.99.99 | - | Build repo, 2.2.2 |
| 31 | BrcmBluetoothInjector | Feature | - (codeless) | max 20.99.99 | - | In BrcmPatchRAM, 2.7.3 |
| 32 | BrcmFirmwareData | Feature | - | - | - | In BrcmPatchRAM |
| 33 | BrcmPatchRAM3 | Feature | BrcmFirmwareData | min 19.0.0 | - | In BrcmPatchRAM |
| 34 | IntelBluetoothFirmware | Feature | - | - | - | Build repo, 2.5.0 |
| 35 | IntelBluetoothInjector | Feature | IntelBluetoothFirmware (codeless) | max 20.99.99 | - | same zip |
| 36 | IntelBTPatcher | Feature | Lilu, IntelBluetoothFirmware | min 21.0.0 | IntelBtPatch (10) | same zip |
| 37 | BlueToolFixup | Feature | Lilu | min 21.0.0 | - | In BrcmPatchRAM |
| 38 | BrightnessKeys | Feature | Lilu | - | - | Build repo, 1.0.4 |
| 39 | ECEnabler | Feature | Lilu | - | - | Build repo, 1.0.6 |
| 40 | VoodooPS2Controller | Feature | - | - | - | Build repo, 2.3.8 |
| 41 | VoodooI2C | Feature | - | - | - | Build repo, 2.9.1 |
| 42 | VoodooI2CHID | Feature | VoodooI2C | - | - | In VoodooI2C zip |
| 43 | VoodooRMI | Feature | VoodooPS2Controller | - | - | Build repo, 1.4.3 |
| 44 | VoodooSMBus | Feature | VoodooPS2Controller | min 18.5.0 | - | Build repo, 2.2 |
| 45 | RealtekCardReader | Optional | - | 18.0.0 to 25.99.99 | CardReader (10) | github.com/0xFireWolf/RealtekCardReader |

Plug-in order, which is used for sorting:

- VoodooPS2Controller (0): VoodooInput 1, VoodooPS2Keyboard 2, VoodooPS2Mouse 3, VoodooPS2Trackpad 4.
- VoodooI2C (0): VoodooGPIO 1, VoodooI2CServices 2.
- VoodooRMI (0): VoodooInput 1, `VoodooSMBus-RMI.kext` 2 (beside it, not nested), RMISMBus 3, RMII2C 4.
- AirportBrcmFixup (0): AirPortBrcmNIC_Injector 1.

Notes:

- The reference downloads CtlnaAHCIPort and RealtekRTL8100 from its own author's personal website. RealtekRTL8100 has no original file to compare with, so it is not in the catalogue. CtlnaAHCIPort is left out as well (00, B14).
- Rows 11 and 19: XHCI-unsupported is in release v0.8.1 of daliansky/OS-X-USB-Inject-All, with a hash that GitHub publishes.
- The catalogue tool reads the lowest macOS of each kext and stops if a limit in this table is lower.
- Row 7 has a limit the reference does not have. The reference pairs AppleALC with OCLP patches on macOS 26.
- Kexts from the VirtualSMC and BrcmPatchRAM zips are separate folders. Copy only the selected ones.

Known identifiers, for `BundleSpec.identifier`. Fill in all others by reading the pinned release and commit them with the catalog:

| Bundle | Identifier | Seen in |
|---|---|---|
| Lilu | `as.vit9696.Lilu` | SMCProcessor `Info.plist` |
| VirtualSMC | `as.vit9696.VirtualSMC` | SMCProcessor `Info.plist` |
| USBToolBox | `com.dhinakg.USBToolBox.kext` | README |
| itlwm / AirportItlwm | `com.zxystd.itlwm` / `com.zxystd.AirportItlwm` | `Info.plist` |
| VoodooI2C | `com.alexandred.VoodooI2C` | VoodooI2CHID `Info.plist` |
| VoodooI2CServices | `com.alexandred.VoodooI2CServices` | VoodooI2C `Info.plist` |
| VoodooGPIO | `org.coolstar.VoodooGPIO` | VoodooI2C `Info.plist` |
| VoodooPS2Controller | `as.acidanthera.voodoo.driver.PS2Controller` | VoodooPS2Trackpad `Info.plist` |

Kept in the catalog as Experimental, disabled in version 1: NootRX, NootedRed, WhateverXe, ForbiddenItlwm, BTLEAdvFixup, SimpleBCM, CpuTopologyRebuild, ForgedInvariant, GenericUSBXHCI, Feixiao, AirPort_RTW89, IntelLucy, CatalinaBCM5701Ethernet.

Not included: all kexts that only work with OCLP root patches (IOSkywalkFamily, IO80211FamilyLegacy, IO80211ElCap, corecaptureElCap, the two "-Tahoe" Wi-Fi kexts, AMFIPass, ASPP-Override, AppleIntelCPUPowerManagement and its client), NativeTouchID, NoTouchID, NullEthernet, LucyRTL8125Ethernet, Sinetek-rtsx, VoodooTSCSync, AmdTscSync, PC711ProbeForce.

### 4.2 Device groups

Small groups are given in full. All IDs are vendor:device in hex.

| Group | IDs |
|---|---|
| `wifi_brcm_native` | 14E4: 43A0 43A3 43BA |
| `wifi_brcm_patched` | 14E4: 4311 4312 4313 4318 4319 431A 4320 4324 4325 4328 432C 432D 4357 43B1 43B2 432B 4331 4353 |
| `wifi_atheros` | 106B:0086; 168C: 001C 0023 0024 002A 0030 002B 002E 0032 0033 0034 0036 0037 |
| `wifi_rtw88` | 10EC: B822 C822 C821 8812 8813; 0BDA: 8314 B902 C722 8814 |
| `wifi_rtw89` | 10EC: B851 8852 A85A B852 B85B B520 C852 8922 892B 892D 882D 895D |
| `eth_intel_i225` | 8086: 3102 125B 125C 125D 15F2 15F3 15F8 |
| `eth_realtek_8100` | 10EC:8136 |
| `eth_realtek_8111` | 10EC: 8168 2502 2600; 1186:8168 |
| `eth_realtek_812x` | 10EC: 3000 5000 8125 8126; 1186:8125. The driver also lists 10EC:8162; add it. VERIFIED (`Info.plist`) |
| `eth_atheros_e2200` | 1969: 1090 1091 10A0 10A1 E091 E0A1 E0B1 |
| `eth_aquantia` | 1D6A: 00B1 80B1 0001 07B1 D107 87B1 88B1 89B1 91B1 92B1 00C0 04C0 14C0 34C0 93C0 94C0 |
| `bt_intel` | 8087: 0025 0026 0029 0032 0033 0035 0036 0038 07DA 07DC 0A2A 0A2B 0AA7 0AAA |
| `bt_csr` | 0A12:0001 |
| `xhci_unsupported` | 8086: 02ED 06ED 34ED 43ED 51ED 7A60 7AE0 8CB1 8D31 9DED A0ED A2AF A36D A3AF |
| `sata_ctlna` | 8086: A352 A182 A102 9C83 9C03 8C83 8C03 8C02 3B2F 3B29 3B22 1E03 1E02 1C03 1C02 2822 282A 9D03 9DD3 A103 A282 A353; 1022: 7801 7804 7901 7904 43EB |
| `card_reader_realtek` | 0BDA: 0129 0139 0140; 10EC: 524A 5260 5209 5227 5229 522A 5249 525A 5286 5287 5289 |
| `input_elan_smbus` | ELAN001D ELAN0028 ELAN0200 |
| `input_synaptics_rmi` | SYN1B7F SYN3054 SYNA0000 SYNA1202 SYNA2393 SYNA2B2C SYNA2B31 SYNA2B33 SYNA2B34 SYNA2B5A SYNA2B61 SYNA3083 SYNA3105 SYNA328B SYNA328E SYNA3602 SYNA7500 SYNA7501 SYNA7DAB SYNA7DB5 |

Convert these mechanically from the reference dataset file `Scripts/datasets/pci_data.py`:

| Our group | Reference symbol | Unique IDs expected | Notes |
|---|---|---|---|
| `wifi_intel` | `IntelWiFiIDs` | 87 | Upstream itlwm matches by vendor, so an unknown Intel Wi-Fi ID should produce `NET_NO_DRIVER`, not a guess |
| `eth_intel_mausi` | `IntelMausiIDs` | 59 | All 59 are in Mieze's driver. VERIFIED (`Info.plist`) |
| `eth_intel_igb` | `AppleIGBIDs` | 38 | |
| `eth_intel_x500` | `IntelX500IDs` | 46 | |
| `eth_broadcom_57xx` | `BroadcomBCM57XXIDs` | 34 | |
| `bt_broadcom` | `BroadcomBluetoothIDs` | 99 | |
| `bt_atheros` | `AtherosBluetoothIDs` | 52 | |
| `input_alps` | `InputIDs`, first 76 rows | 76 | The last of these is `O44E1220`, with the letter O. It looks like a typing error for `044E1220`. Include both and note it. |

Target format:

```json
{ "group": "eth_intel_i225",
  "source": { "project": "OpCore-Simplify", "license": "BSD-3-Clause", "file": "Scripts/datasets/pci_data.py", "symbol": "IntelI22XIDs", "commit": "<fill in>" },
  "match": [ { "bus": "pci", "vendor": "8086", "device": "15F3" } ] }
```

The converter must fail if the number of IDs differs, an ID is in two groups of the same kind, or a value is not four hex digits. Keep the copyright notice and BSD 3-Clause text with the converted files.

Always parse the reference files as text or syntax tree. Do not run them.

### 4.3 Audio layouts

Made from the source of AppleALC at the commit of tag 1.9.8, the version in our catalogue (`engine/data/convert.py --apple-alc`): 109 codecs and 661 layouts. Fields: codec ID, layout ID, comment. The list belongs to this version only, so both change together. A test of `tools/catalogue` compares it with the real kext.

- A layout needs three parts for the same codec: pins (`HDAConfigDefault` in the `Info.plist` of the kext), a layout and a platform (both in its program). VERIFIED (AppleALC source).
- The reference's list has one entry without layout and platform: 11 of 10EC-0233. Its comment names an IDT chip. We leave it out. It also lists 3 of 111D-7605 twice, which are two sets of pins for one number.
- For 54 codecs AppleALC also names the chip revisions that it takes. On another revision no layout gives sound. The revisions are in `engine/data/sources/apple_alc_extract.json`. The planner does not use them yet.

```json
{ "codec": "10EC:0897", "layouts": [ { "id": 11, "comment": "..." }, { "id": 12, "comment": "..." } ] }
```

---

## 5. Failure cases and messages

Severity: **Stop** = no EFI is made. **Warn** = the user must see it before continuing. **Info** = shown in the summary. Names in `{}` are filled in. A "Details" link shows the technical reason.

| Code | Severity | Cause | Message |
|---|---|---|---|
| `KEXT_BROKEN` | Stop | Missing or invalid `Info.plist`, executable or identifier | "One of the driver files is damaged or incomplete ({name}). We'll download it again. If this keeps happening, please report it to us." |
| `DEPENDENCY_MISSING` | Stop | A kext needs another one that is not there | "Something went wrong on our side: {name} needs another driver that is missing. Nothing was changed on your computer. Please send us the report." |
| `ORDER_CYCLE`, duplicate, path errors | Stop | Catalog mistake | "Something went wrong on our side while putting the drivers in order. Nothing was changed on your computer. Please send us the report." |
| `KEXT_NOT_FOR_VERSION` | Stop | An essential kext does not support the target | "{macOS} won't start on this computer yet, because an essential driver doesn't support it. Choose {suggested version} instead." |
| `CHOICE_CONFLICT` | Stop | User picked two that exclude each other | "{a} and {b} do the same job and can't be used together. Pick one." |
| `NET_NONE` | Warn | No device can be online | "macOS won't be able to go online with this computer's built-in network. The installer needs internet, so you'll need a USB network adapter that works with Mac, or an iPhone connected by cable." |
| `NET_NO_DRIVER` | Info, or Warn if it is the only wired port | One device has no driver | "{device} won't work in macOS. Your other connection ({other}) will." (or, if none: use `NET_NONE`) |
| `WIFI_NOT_IN_INSTALLER` | Warn | itlwm chosen | "Wi-Fi will work once macOS is installed, but not during installation. Have a network cable ready, or an iPhone connected by cable." |
| `WIFI_NEEDS_HELIPORT` | Info | itlwm chosen | "To connect to Wi-Fi in macOS, you'll use a small free app called HeliPort instead of the normal Wi-Fi menu. We'll remind you after installation." |
| `WIFI_BROADCOM_REMOVED` | Warn | Broadcom Wi-Fi, target ≥ 23 | "Apple removed support for your Wi-Fi card in macOS Sonoma. It works in macOS Ventura. Choose Ventura, or use a network cable." (For patched cards: "should work".) |
| `AIRDROP_NO` | Info | Intel Wi-Fi | "AirDrop won't work with this Wi-Fi card. Regular Wi-Fi and Bluetooth will." |
| `AUDIO_TRY` | Info | Layout chosen | "We picked the most likely sound setting. If you hear nothing after installation, come back here and choose 'Try the next one'." |
| `AUDIO_UNKNOWN` | Warn | Codec not in table | "We don't know this computer's sound chip, so the speakers and headphone jack may stay silent." |
| `AUDIO_TAHOE` | Warn | Target 25 | "Sound needs an experimental driver in macOS Tahoe. macOS Sequoia is the safer choice. Continue without sound, or try the experimental driver?" |
| `GPU_NEEDS_EXPERIMENTAL` | Stop, or Info if another GPU works | See 3.6 | "Your graphics card ({name}) isn't supported by macOS. There are experimental drivers, but they aren't reliable enough for us to include yet." |
| `STORAGE_RAID` | Warn | Controller in RAID mode | "Your drives are in a mode macOS can't read. You'll need to change one BIOS setting to 'AHCI'. **Don't change it yet:** Windows may stop starting until it is prepared. We'll guide you." |
| `SSD_PC711` | Stop if it is the target disk, otherwise Warn | PC711 on macOS 11 to 15 | "This SSD ({name}) can crash macOS Sequoia and older. Install to another drive, choose macOS Tahoe, or allow an extra driver made for it." |
| `TRACKPAD_LIMITED` | Info | Alps trackpad | "The trackpad may only work as a simple mouse, or not at all. Keep a USB mouse nearby." |
| `SURFACE_UNSUPPORTED` | Stop | Surface device | "Microsoft Surface computers need special drivers that we don't support yet." |
| `USB_NOT_MAPPED` | Info before install; Warn after | No map | "Some USB ports may not work yet. Use the ports directly on the computer for the installer. The USB check takes about 10 minutes and fixes this." |
| `EXTRA_MISSING` | Info | An optional kext is not available for the target | "{name} isn't available for {macOS}, so we left it out. Everything else is fine." |

A reminder for `STORAGE_RAID`: this change can make an existing Windows installation unbootable. The BIOS subsystem must own that guide.

The messages suggest an iPhone connected by cable. macOS has a built-in driver for this, but we have not confirmed that it works in the online installer (section 10). A wired connection is the first recommendation.

---

## 6. Decisions

### 6.1 What we ask the user

Only three questions, and only when they apply.

| Question | When | Safe default |
|---|---|---|
| "Save your Wi-Fi password on the USB drive, so macOS can connect on its own? Anyone with the drive can read it." | Only with itlwm | **No** |
| "Try the experimental sound driver?" | macOS 26 with a known codec | **No**, and recommend macOS 15 |
| "Allow the extra SSD driver?" | PC711 on macOS 11 to 15 | **No**, choose another drive or version |

The USB port test is a guided task, not a question. It can be skipped.

### 6.2 Every prompt in the reference, and our automatic answer

| Reference prompt | Its default | Our behavior |
|---|---|---|
| Choose the Intel Wi-Fi kext | ForbiddenItlwm on macOS 14 to 26; AirportItlwm on older versions; itlwm if a beta has no native option | Automatic, table in 3.7. Advanced setting can switch between the two offered drivers. |
| NVIDIA driver notice (Enter to continue) | continue, adds AMFIPass | Not offered. Card treated as unsupported. |
| WhateverXe notice (Enter to continue) | continue, adds it | Not offered. |
| NootRX or WhateverGreen for Navi 21 and 23 | WhateverGreen | WhateverGreen, silently. |
| NativeTouchID notice (Enter to continue) | continue, adds it | Not offered. |
| Force incompatible kexts to load? | No (in effect: the loop repeats until yes or no is typed) | Always No. No question. |
| Kext menu: switch kexts on and off by number | leave as is | Read-only list with reasons. Advanced mode can switch Optional extras and remove Feature kexts. |
| Audio layout number | random choice among recommended ones | Fixed scoring in 3.12, with "try the next one" later. |
| Continue with OCLP root patches? | No | Never in version 1. |
| Use saved Wi-Fi networks for itlwm | varies by system; prompts in its Wi-Fi reader | Single network, only after explicit consent. |
| USB mapping instructions (Enter to continue) | user does it by hand with other tools | Guided in the app. XhciPortLimit never suggested. |

### 6.3 Automatic, shown in the summary

All other choices. Each selected kext has one sentence, for example: "WhateverGreen - makes your graphics card work properly. Added because every setup needs it." Group them by purpose (Essentials, Graphics, Sound, Network, Bluetooth, Keyboard and trackpad, Storage, USB), not by file name.

---

## 7. Test cases

IDs are vendor:device. The expected list is the full, ordered `Kernel > Add` by bundle name. Unless stated otherwise: no USB map, no user choices, AVX2 present, one socket.

### 7.1 Whole systems

**T1. Intel desktop, macOS 13**
Input: desktop; i5-10400, Comet Lake, 6 cores; Intel UHD 630 + AMD Polaris; codec 10EC:0897; Ethernet 8086:0D4D; NVMe disk; USB 8086:06ED; SMBIOS iMac20,1; target 22.
Expected (11): Lilu, VirtualSMC, SMCProcessor, SMCSuperIO, WhateverGreen, AppleALC, NVMeFix, USBToolBox, UTBDefault, XHCI-unsupported, IntelMausi.
Also: AppleALC max 24.99.99; NVMeFix min 18.0.0; all other limits empty. RestrictEvents is absent. Notices: `AUDIO_TRY`, `USB_NOT_MAPPED`. This assumes 0D4D is in the shipped IntelMausi; if not, the last entry is IntelMausiEthernet.

**T2. Same as T1, target 23.** Same list with RestrictEvents after AppleALC (12 entries).

**T3. Intel laptop, macOS 14**
Input: laptop, brand "LENOVO"; Comet Lake-U Core i5; Intel UHD; codec 10EC:0257; Wi-Fi 8086:02F0; Bluetooth 8087:0026; Ethernet 10EC:8168; trackpad "ELAN0001" on I2C; NVMe; USB 8086:02ED; ACPI reports wide battery fields; GPIO not ready; target 23.
Expected (29): Lilu, VirtualSMC, SMCProcessor, SMCSuperIO, SMCBatteryManager, WhateverGreen, AppleALC, RestrictEvents, NVMeFix, USBToolBox, UTBDefault, XHCI-unsupported, RealtekRTL8111, AirportItlwm-Sonoma14.0, AirportItlwm-Sonoma14.4, IntelBluetoothFirmware, IntelBTPatcher, BlueToolFixup, BrightnessKeys, ECEnabler, VoodooInput (in VoodooPS2Controller), VoodooPS2Controller, VoodooPS2Keyboard, VoodooPS2Mouse, VoodooPS2Trackpad, VoodooGPIO, VoodooI2CServices, VoodooI2C, VoodooI2CHID.
Ranges: Sonoma14.0 = 23.0.0 to 23.3.99; Sonoma14.4 = 23.4.0 to 23.99.99.
Requests: `-vi2c-force-polling`; the two Bluetooth NVRAM values; `DisableLinkeditJettison`; `SecureBootModel` not `Disabled`. Notice: `AIRDROP_NO`.

**T4. Same as T3, target 24.** The two AirportItlwm entries are replaced by one `itlwm` entry without limits. Notices add `WIFI_NOT_IN_INSTALLER` and `WIFI_NEEDS_HELIPORT`. `WiFiConfig` has no children.

**T5. AMD desktop, macOS 13**
Input: Ryzen 5 3600; Navi 23; codec 10EC:0897; Ethernet 10EC:8125; NVMe; SATA 1022:43EB (AHCI); SMBIOS MacPro7,1; target 22.
Expected (11): Lilu, VirtualSMC, WhateverGreen, AppleALC, RestrictEvents, AppleMCEReporterDisabler, NVMeFix, CtlnaAHCIPort, USBToolBox, UTBDefault, RTL812xLucy.
Also: AppleMCEReporterDisabler min 21.4.0; no SMCProcessor, SMCSuperIO or CpuTscSync; no graphics question.

**T6. Broadcom Wi-Fi.** Card 14E4:43A0. Target 22: no Wi-Fi kext, no notice. Target 23: no kext, `WIFI_BROADCOM_REMOVED`.
Card 14E4:43B1, target 22: AirportBrcmFixup and AirPortBrcmNIC_Injector, max 22.99.99; AirPortBrcm4360_Injector is absent.

**T7. Broadcom Bluetooth** 0A5C:21E8. Target 20: BrcmBluetoothInjector, BrcmFirmwareData, BrcmPatchRAM3. Target 22: BrcmFirmwareData, BrcmPatchRAM3, BlueToolFixup, in those orders.

**T8. Old CPU without AVX2**, target 22: CryptexFixup present, min 22.0.0. Target 21: absent.

**T9. Tahoe**, codec 10EC:0897, target 25: neither AppleALC nor SimpleHDA; `AUDIO_TAHOE`. With the experimental driver accepted: SimpleHDA only, directly after WhateverGreen.

### 7.2 Trackpads

| # | Laptop input | Bundles from input kexts, in order |
|---|---|---|
| P1 | none reported | VoodooInput (PS2), VoodooPS2Controller, Keyboard, Mouse, Trackpad |
| P2 | SYNA2B33 on I2C | VoodooGPIO, VoodooI2CServices, VoodooRMI, VoodooInput (RMI), VoodooPS2Controller, Keyboard, Mouse, Trackpad, VoodooI2C, RMII2C. Exactly one VoodooInput; no VoodooI2CHID. |
| P3 | SYN3054 on PS/2, SMBus unknown | same as P1 |
| P4 | SYN3054 on PS/2, SMBus confirmed | VoodooRMI, VoodooInput (RMI), VoodooPS2Controller, Keyboard, Mouse, Trackpad, VoodooSMBus (RMI), RMISMBus |
| P5 | ELAN001D on PS/2 | like P1 without VoodooPS2Mouse, then VoodooSMBus |

These orders follow from the sort in 3.11. For P2 and P4 also test the constraints on their own: VoodooRMI < VoodooInput < VoodooPS2Controller; bus driver < RMII2C or RMISMBus.

### 7.3 Units

| # | Input | Expected |
|---|---|---|
| U1 | parse "23.4.0" | 23, 4, 0 |
| U2 | parse "24.100.0", "", "abc", "1.2.3.4" | error for each |
| U3 | ranges 18.0.0-none and none-24.99.99 | overlap 18.0.0-24.99.99 |
| U4 | `0x43a014e4` | device 43A0, vendor 14E4 |
| U5 | `0x00008086&0x0000ffff` with 8086:A0F0 | match; with 10EC:8168 no match |
| U6 | `Info.plist` names an executable that is absent, `has_code = true` | `KEXT_BROKEN` |
| U7 | kext depends on `org.example.Missing` | `DEPENDENCY_MISSING` |
| U8 | two bundles, same identifier, ranges 23.0.0-23.3.99 and 23.4.0-23.99.99 | both kept |
| U9 | same, but second starts at 23.3.0 | error |
| U10 | A depends on B, B on A | `ORDER_CYCLE` naming both |
| U11 | user requests itlwm, rule requests AirportItlwm | itlwm stays |
| U12 | user requests both | `CHOICE_CONFLICT` |
| U13 | hardware lists shuffled 100 times | identical output, except where "first codec" depends on order |
| U14 | bundle path + executable longer than 180 characters | error before writing |
| U15 | Wi-Fi password "S3cret!" given with consent | in itlwm `Info.plist` only; absent from logs, notices and exported report |
| U16 | USB map, port index 17 | `port` = `11 00 00 00`; `port-count` = `11 00 00 00` if it is the highest |
| U17 | USB map present | UTBMap present, UTBDefault absent |
| U18 | layouts for 10EC:0897, unknown board | layout 11 on every run (all scores are 0, so the lowest number wins) |
| U19 | layouts for 10EC:0897, board "PRIME B460M-K" | layout 66 (its comment names that board) |

### 7.4 Checks for continuous integration

- Load the catalog: unique IDs, orders and `install_as`; no dependency loops; every `requires` exists; every variant has a SHA-256.
- For each pinned kext, compare identifiers, plug-ins and executables with the catalog.
- For every group and each target from 20 to 25, build a plan and run the `ocvalidate` tool on the resulting `config.plist`.

---

## 8. Version 1 and later

**Version 1** (assumes macOS 11 to 15 as normal targets, and macOS 26 as "experimental"):

- all rules in section 3 for Intel desktops and laptops, and AMD desktops;
- 45 catalog rows, pinned by version and hash;
- guided USB map from Windows and the generated UTBMap;
- summary with reasons; small advanced area for optional extras;
- "try the next sound setting" after installation.

**Later, in rough order**

1. USB mapping from Linux and macOS.
2. AMD laptops (NootedRed) and Navi 22 (NootRX), after a legal check.
3. AlpsHID, AsusSMC, YogaSMC, SMCLightSensor, SMCDellSensors by exact detection.
4. SimpleBCM for Broadcom Wi-Fi on macOS 14+.
5. macOS 10.13 to 10.15: needs BrcmPatchRAM2, SATA-unsupported, NoTouchID, older AirportItlwm builds.
6. Surface devices.
7. Hybrid CPU tuning, more network drivers.
8. Anything that needs OCLP root patches. This weakens macOS security settings and breaks after updates, so it needs its own design.

**Licenses.** Download kexts from their authors when the user builds; do not ship them inside our app without checking each license.

- NootRX, NootedRed and ForgedInvariant use the ChefKiss Open Knowledge License, which is not a standard open-source license.
- PC711Probe uses PolyForm Noncommercial.
- No license was found in the README files of SimpleHDA, SimpleBCM, AppleIGC and GUX-RyzenXHCIFix. Check their repositories.

---

## 9. Provenance

Paths are relative to the OpCore Simplify clone. Copyright (c) 2024 lzhoang2601, BSD 3-Clause. No code was copied; rules were rewritten and corrected.

| Topic | Source |
|---|---|
| Property list ID formats | `Scripts/kext_maestro.py:35-79` |
| HEDT detection | `Scripts/kext_maestro.py:81-88`; `Scripts/datasets/cpu_data.py` (`IntelCPUGenerations`) |
| Compatibility states, dependency and conflict handling | `Scripts/kext_maestro.py:90-143` |
| Base, CPU, audio, Bluetooth selection | `Scripts/kext_maestro.py:145-203` |
| Network selection, Intel Wi-Fi prompt | `Scripts/kext_maestro.py:205-304` (prompt 219-270) |
| Laptop input | `Scripts/kext_maestro.py:306-335` |
| ECEnabler, card readers, storage, USB controllers | `Scripts/kext_maestro.py:341-381` |
| Fingerprint, legacy CPU, graphics, TSC | `Scripts/kext_maestro.py:383-493` |
| Copying, `Info.plist` reading | `Scripts/kext_maestro.py:505-558` |
| Wi-Fi credentials in itlwm | `Scripts/kext_maestro.py:560-588` |
| Load order, limits, exclusions | `Scripts/kext_maestro.py:590-707` |
| Removal cascade, force-load prompt, menu | `Scripts/kext_maestro.py:709-888` |
| Kext list, limits, groups | `Scripts/datasets/kext_data.py` (`kexts`, 96 rows) |
| Device IDs | `Scripts/datasets/pci_data.py`: Atheros BT 1, Broadcom BT 56, Intel BT 159, input 236, Atheros Wi-Fi 342, Broadcom Wi-Fi 359, Intel Wi-Fi 384, rtw88 475, rtw89 488, IGB 507, Aquantia 549, E2200 572, BCM57xx 583, I22x 622, Mausi 633, X500 696, RTL8100 746, RTL8111 751, RTL812x 766, card readers 1279, USB 1297, SATA 1318 |
| Audio layouts and random default | `Scripts/datasets/codec_layouts.py` (our table comes from AppleALC itself, 4.3); `Scripts/config_prodigy.py:250-313` |
| Config side effects | `Scripts/config_prodigy.py:394-449` (properties, blocks), `598-671` (boot arguments), `865-906` (NVRAM) |
| AirportItlwm build choice, download handling | `Scripts/gathering_files.py:56-300` |
| SMBIOS-dependent kexts | `Scripts/smbios.py:77-91` |
| USB instructions, including the XhciPortLimit advice | `OpCore-Simplify.py:331-339` |
| OCLP prompt | `OpCore-Simplify.py:132` |

Places where the reference is wrong or risky, collected:

1. Conflicts: the last selected kext wins, so device order matters.
2. ForbiddenItlwm is the default for macOS 14 to 26, although it is experimental.
3. The AirportItlwm 14.4 build gets a lower limit of 23.0.0.
4. SimpleHDA is combined with AppleALC; allowed, but no longer needed.
5. Laptops get VoodooPS2 only if a PS/2 device was detected.
6. VoodooRMI's VoodooInput is not preferred.
7. VoodooRMI is added without checking SMBus.
8. The first Alps ID (position 0) is missed, because 0 counts as false.
9. SMCLightSensor on every laptop, SMCDellSensors on every Dell laptop.
10. Random audio layout.
11. A missing executable is silently replaced by an empty path.
12. All saved Wi-Fi passwords can be copied in readable form.
13. XhciPortLimit is recommended.
14. NoTouchID is chosen by list positions that no longer match the intended Mac models.
15. Many downloads have no fixed version or hash.

Primary sources:

- OpenCore: `Docs/Configuration.tex` for version 1.0.9 (Kernel section, XhciPortLimit); in `acidanthera/OpenCorePkg`: `Library/OcMainLib/OpenCoreKernel.c`, `Library/OcAppleKernelLib/{KernelVersion,PrelinkedContext,PrelinkedKext}.c`, `Utilities/ocvalidate/{ValidateKernel,KextInfo}.c`, `Include/Acidanthera/Library/OcStorageLib.h`.
- Dortania OpenCore Install Guide: `ktext.md`, kernel issues page, macOS Tahoe page, USB page, Wi-Fi pages.
- READMEs and `Info.plist` files of the kexts named above; OpenIntelWireless documentation and v2.3.0 release files; USBToolBox kext README and `tool/base.py`; OpenCore Legacy Patcher 3.0.0 source and changelog; Dortania build repository index.

---

## 10. Open questions

1. **itlwm in recovery.** Dortania says it does not work there. Would it work with the network saved in its `Info.plist`? Test on macOS 15; the answer decides how strict `WIFI_NOT_IN_INSTALLER` must be.
2. **itlwm on macOS 26.** Upstream v2.3.0 is from June 2024. The DexterSLamb fork (April 2026) claims fixes for Apple services on 14.4+. Test both, then choose one source.
3. **IntelMausi IDs.** Closed for 1.0.8, the version in our catalogue: 51 of the 59 are in its `Info.plist`. See 3.7.
4. **AppleMCEReporterDisabler** on AMD with SMBIOS other than MacPro and iMacPro, and on Arrow Lake: needed, harmless, or harmful?
5. **CtlnaAHCIPort and RealtekRTL8100**: closed. Neither has an original source that we can pin, so both are left out.
6. **CtlnaAHCIPort on AHCI controllers** that macOS supports by itself: does it cause harm? Dortania's advice is to test without it first.
7. **Real `Info.plist` files.** Most identifiers and dependencies were read in source repositories, where some values are placeholders. Done for every kext in our catalogue: the tool reads them from the released files.
8. **VoodooI2C on AMD laptops**: not confirmed. Not needed for version 1.
9. **AsusSMC limit** of 23.99.99 in the reference: no source found.
10. **RestrictEvents options** on macOS 14+: agree with the config subsystem on the exact values.
11. **macOS 27** (Darwin 26): some kexts already mention it. The catalog must reject it as unknown until tested.
12. **Two audio codecs or several Bluetooth devices**: check with real hardware reports.
13. **iPhone tethering in the online installer**: confirm on real hardware before showing the message.
14. **AirportItlwm and Secure Boot** on macOS 11 to 14: the sources disagree (3.7).
15. **VoodooSMBus**: the first half is closed. The standalone release 2.2 has no VoodooInput of its own. Whether it works with the copy in VoodooPS2Controller still needs a test on hardware.
