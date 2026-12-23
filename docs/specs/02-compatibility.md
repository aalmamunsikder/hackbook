# 02. Compatibility

Status: draft for implementation. Evidence checked 22 December 2026.
Reference commit read: OpCore Simplify `14a09b815a2125b6ac080542338a1117759098b8` (19 December 2026).

Evidence labels used on every important rule:

- **VERIFIED [key]**: a primary source says so. Keys are listed in section 9.2.
- **REFERENCE-ONLY**: seen only in OpCore Simplify.
- **UNCERTAIN**: sources conflict, or the rule is our own cautious inference.

"The reference" always means OpCore Simplify.

## 1. Purpose

Given a hardware report, this subsystem answers five questions:

1. Can this PC run macOS at all? If not, what stops it, and can the user fix it?
2. For each macOS release, which devices work, and what does it take?
3. Which release do we suggest?
4. Which graphics device drives the screen, and which devices must be switched off?
5. Which questions must the user answer, and what is the safe default for each?

The output is data. It contains no terminal text, no colour codes and no prompts. The engine never exits the process: a blocker is a value in the result.

Out of scope: choosing exact kexts, SMBIOS, ACPI patches and config values. This spec only names the *kind* of help a device needs, so that the kext, ACPI, SMBIOS and config specs can act on it.

### 1.1 Main differences from the reference

The reference stores one `(maximum, minimum)` pair per device, merges pairs across devices, and suggests the highest merged version. We use a support cell per device **per release**, for three reasons:

- Merging two ranges as "highest maximum, lowest minimum" fills gaps that do not exist. A PC could be offered a release on which no graphics device works.
- A pair cannot separate "Apple's driver works" from "works after installing an experimental package inside macOS". The reference shows both as plain support.
- In the reference, a Wi-Fi card can drag the suggestion for the whole PC down to High Sierra.

Section 9.3 lists each place where we deliberately differ.

## 2. Inputs and outputs

### 2.1 Inputs

`HardwareReport` comes from the hardware detection spec. This subsystem needs these fields.

```rust
pub struct CompatInput {
    pub cpu: CpuInfo,
    pub form_factor: FormFactor,            // Desktop, Laptop, AllInOne, MiniPc, Unknown
    pub gpus: Vec<GpuInfo>,
    pub monitors: Vec<MonitorInfo>,
    pub storage_controllers: Vec<StorageController>,
    pub disks: Vec<DiskInfo>,
    pub network: Vec<NetDevice>,
    pub audio: Vec<AudioDevice>,
    pub bluetooth: Vec<UsbDevice>,
    pub sd_readers: Vec<PciOrUsbDevice>,
    pub biometric: Vec<UsbDevice>,
    pub firmware: FirmwareInfo,             // UEFI or legacy boot
}

pub struct CpuInfo {
    pub vendor: CpuVendor,                  // Intel, Amd, Other
    pub brand: String,
    pub family: u16,                        // display family from CPUID
    pub generation: CpuGeneration,          // enum, never an index into a list
    pub is_64bit: Option<bool>,
    pub sse4_1: Option<bool>,
    pub sse4_2: Option<bool>,
    pub avx2: Option<bool>,
}

pub struct GpuInfo {
    pub key: DeviceKey,
    pub name: String,
    pub pci: PciId,                         // vendor and device as u16
    pub subsystem: Option<PciId>,
    pub placement: GpuPlacement,            // Integrated, Discrete, Unknown
    pub codename: Option<String>,           // a hint; the PCI ID wins
    pub pci_path: Option<String>,
    pub acpi_path: Option<String>,
}

pub struct MonitorInfo {
    pub connector: Connector,               // Vga, Dvi, Hdmi, DisplayPort, Edp, Lvds, Internal, Unknown
    pub is_internal_panel: bool,
    pub gpu: Option<DeviceKey>,             // None when detection could not tell
}

pub struct StorageController {
    pub key: DeviceKey,
    pub pci: Option<PciId>,
    pub kind: StorageKind,                  // Nvme, SataAhci, IntelRaid, IntelVmd, Emmc, SdCard, UsbStorage, Other
}

pub struct DiskInfo {
    pub key: DeviceKey,
    pub controller: DeviceKey,
    pub pci: Option<PciId>,                 // NVMe disks have their own PCI function
    pub subsystem: Option<PciId>,
    pub model: String,
    pub firmware: Option<String>,
    pub size_bytes: u64,
    pub is_external: bool,
    pub holds_running_os: bool,
}
```

Input rules:

- `DeviceKey` must be stable and unique (PCI path plus function, or USB path). **Never key by display name**: the reference does, so two identical cards collapse into one entry.
- Compare vendor and device together. Device ID `1636` is both an Intel Broadwell and an AMD Renoir graphics device, and the reference removes the vendor part before most comparisons. VERIFIED [PCIIDS].
- CPU feature flags must be real booleans from CPUID. The reference searches a text field for `SSE4`, which would also match `SSE4a`, a different AMD feature.
- `None` means "not known". It never means "not supported" and never means "supported".

### 2.2 Releases

```rust
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MacRelease { HighSierra = 17, Mojave = 18, Catalina = 19, BigSur = 20, Monterey = 21,
                      Ventura = 22, Sonoma = 23, Sequoia = 24, Tahoe = 25 }
pub struct Darwin { pub major: u8, pub minor: u8, pub patch: u8 }
```

The Darwin mapping is an explicit table (section 4.1). Do not calculate it from the marketing name.

### 2.3 Support cells

```rust
pub struct SupportCell {
    pub path: SupportPath,
    pub stability: Stability,
    pub minimum: Option<MarketingVersion>,  // for example 12.1 within Monterey
    pub renderer_limited: bool,             // true for non-Metal root patches
    pub evidence: Evidence,                 // Verified, ReferenceOnly, Uncertain
    pub reason: ReasonCode,
}

pub enum SupportPath {
    Native,         // Apple's driver, with no identity change
    NativeTweaked,  // Apple's driver, plus a device property or identity change
    InjectedKext,   // community driver loaded by OpenCore; macOS files untouched
    PostInstall,    // user must install a driver package inside macOS
    RootPatch,      // OpenCore Legacy Patcher changes macOS system files
}

pub enum Stability { Stable, Community, Experimental }

/// A missing entry means "does not work on this release".
pub type SupportMap = BTreeMap<MacRelease, SupportCell>;
```

`Community` means widely used but unofficial, with known rough edges. `Experimental` means new, prerelease or untested on this device; the UI must ask before using it.

### 2.4 Result

```rust
pub struct CompatReport {
    pub schema_version: u32,
    pub data_version: String,               // rule data date, shown in "Details"
    pub outcome: Outcome,                   // Ready, NeedsUserFix, ExperimentalOnly, NotPossible
    pub blockers: Vec<Blocker>,
    pub devices: Vec<DeviceVerdict>,
    pub releases: Vec<ReleaseVerdict>,      // always all nine, newest first
    pub suggested: Option<MacRelease>,
    pub suggestion_reasons: Vec<ReasonCode>,
    pub decisions: Vec<Decision>,
    pub warnings: Vec<Message>,
}

pub struct Blocker { pub code: BlockerCode, pub user_fixable: bool, pub devices: Vec<DeviceKey>, pub message: Message }

pub struct DeviceVerdict {
    pub device: DeviceKey,
    pub category: DeviceCategory,
    pub support: SupportMap,
    pub known: bool,                        // false: we do not recognise the device
    pub message: Message,
}

pub struct ReleaseVerdict {
    pub release: MacRelease,
    pub status: ReleaseStatus,              // Works, ExtraSteps, Experimental, NotPossible
    pub gpu_plan: Option<GpuPlan>,
    pub features: FeatureMatrix,            // graphics, ethernet, wifi, audio, bluetooth, sd: Good | ExtraSteps | Experimental | No | Unknown
    pub score: Option<Score>,
    pub gets_security_updates: bool,
    pub problems: Vec<Message>,
}

pub struct GpuPlan {
    pub display_gpu: DeviceKey,
    pub roles: BTreeMap<DeviceKey, GpuRole>,// Display, HelperNoScreen, Secondary, Disabled
    pub cable_move: Option<CableMove>,      // "move the monitor cable from X to Y"
}

pub struct Message { pub code: MessageCode, pub title: String, pub body: String, pub action: Option<UserAction>, pub args: BTreeMap<String, String> }
```

After the user picks a release and answers the decisions, a second pure function returns the final build facts:

```rust
pub fn resolve(input: &CompatInput, report: &CompatReport, choices: &Choices) -> Result<ResolvedPlan, ResolveError>;

pub struct ResolvedPlan {
    pub release: MacRelease,
    pub target: Darwin,
    pub gpu_plan: GpuPlan,
    pub disable: Vec<DisableRequest>,       // consumed by the ACPI and config specs
    pub not_working: Vec<DeviceKey>,        // left alone; reported to the user
    pub needs: BTreeSet<Need>,              // RootPatcher, CryptexFixup, KabyLakeIdentity, NvmeWorkaround(..), GraphicsPackage(..) ...
}
pub struct DisableRequest { pub device: DeviceKey, pub why: ReasonCode, pub mandatory: bool }
```

Both functions are pure. The same input and rule data always give the same output.

## 3. Rules and algorithms

Run the steps in this order. Every step always runs, so that the user sees all problems at once.

### Step 1. Check the input

1. No graphics device: blocker `NoGpuInReport`. This is a detection failure, not a verdict about the PC.
2. No storage controller **and** no disk: blocker `NoStorageInReport`.
3. Any CPU feature flag is `None`: do not guess. Report `CpuFeaturesUnknown` as a user-fixable blocker and offer a new scan.
4. Form factor unknown: treat as `Laptop` if there is an internal panel or a battery, otherwise `Desktop`.

### Step 2. CPU cells

Apply in order. The first matching row wins.

| # | Condition | Result | Evidence |
|---|---|---|---|
| C1 | Not 64-bit x86 (for example an Arm PC) | No cells. Blocker `CpuNotSupported` | VERIFIED [DOR-LIMITS] for the 64-bit need; Arm is out of scope |
| C2 | No SSE4.2 | No cells. Blocker `CpuTooOld` | VERIFIED [DOR-LIMITS]: 10.14 and newer need SSE4.2. See note 1 |
| C3 | No AVX2 | High Sierra to Monterey: base stability. Ventura to Tahoe: `InjectedKext`, `Experimental`, need `CryptexFixup` | VERIFIED [DOR-LIMITS, CRYPTEX] |
| C4 | Anything else | High Sierra to Tahoe at base stability | see table below |

Note 1: an SSE4.1-only CPU can natively run High Sierra, and Mojave or newer only with an extra kext (`telemetrap`). VERIFIED [DOR-LIMITS]. The reference gives such CPUs Mojave to Monterey, which leaves out the one natively supported release, and it ships no `telemetrap` entry. We block these CPUs in version 1.

Note 2: `CryptexFixup` has costs: updates need the full download of about 12 GB, and Apple could remove the files it relies on. VERIFIED [CRYPTEX, DOR-VENTURA].

Base stability:

| CPU group | Stability | Evidence |
|---|---|---|
| Intel Nehalem to Comet Lake, desktop, HEDT and server | Stable | VERIFIED [DOR-LIMITS] |
| Intel laptop Core i and Xeon, Arrandale to Ice Lake | Stable | VERIFIED [DOR-LIMITS] |
| Intel Rocket Lake and Alder Lake | Community; needs a Comet Lake CPU identity | VERIFIED [OC-CONF] |
| Intel Tiger Lake and Raptor Lake | Community, same method | REFERENCE-ONLY |
| Intel Meteor, Lunar and Arrow Lake | Experimental | REFERENCE-ONLY |
| Lakefield, Cannon Lake | Experimental | UNCERTAIN |
| Mobile Intel Atom, Celeron, Pentium and "N" series | Experimental. Dortania lists the older mobile ones as not supported | UNCERTAIN |
| AMD families 15h, 16h | Community. 15h before Excavator also has no AVX2 | VERIFIED [AMDV, CRYPTEX] |
| AMD families 17h, 19h, desktop | Stable; needs AMD kernel patches | VERIFIED [AMDV] |
| AMD laptop CPUs of any family | Community. Dortania says not supported; the reference supports them | UNCERTAIN |
| AMD family 1Ah (Zen 5) | Experimental. Not listed in the AMD patch documentation | UNCERTAIN |

The AMD patch set covers High Sierra to Tahoe. VERIFIED [AMDV].

### Step 3. Graphics cells

Match on vendor, then use the tables below **in order**; the first match wins. Codes: `N` Native, `T` NativeTweaked, `K` InjectedKext, `P` PostInstall, `O` RootPatch; then `S` Stable, `C` Community, `X` Experimental; `n` non-Metal (`renderer_limited`); `-` no cell. Columns are Darwin majors 17 (High Sierra) to 25 (Tahoe).

#### 3.1 Intel integrated graphics (vendor 8086)

| # | Match | 17 | 18 | 19 | 20 | 21 | 22 | 23 | 24 | 25 | Evidence |
|---|---|---|---|---|---|---|---|---|---|---|---|
| I1 | `WhateverXe` ID set (60 IDs) | - | - | - | PX | PX | PX | PX | PX | PX | VERIFIED [WEX] |
| I2 | CPU brand contains Celeron, Pentium or Atom, and not I1 | - | - | - | - | - | - | - | - | - | VERIFIED [DOR-IGPU] |
| I3 | GT1 set (section 4.3) | - | - | - | - | - | - | - | - | - | VERIFIED [DOR-IGPU, I915] |
| I4 | Iron Lake, laptop only | NS | - | - | OCn | OCn | OCn | OCn | OCn | OXn | VERIFIED [WEG-FAQ, OCLP] |
| I5 | Sandy Bridge `0116`, `0126` | NS | - | - | OCn | OCn | OCn | OCn | OCn | OXn | VERIFIED [WEG-FAQ, DOR-LEGACY, OCLP] |
| I6 | Sandy Bridge `0112`, `0122` | TS | - | - | OCn | OCn | OCn | OCn | OCn | OXn | Range VERIFIED; identity change UNCERTAIN |
| I7 | Ivy Bridge `0162`, `0166`, `016A` | NS | NS | NS | NS | OC | OC | OC | OC | OX | VERIFIED [DOR-IGPU, WEG-FAQ, OCLP] |
| I8 | Haswell, other than GT1 | NS | NS | NS | NS | NS | OC | OC | OC | OX | VERIFIED [DOR-IGPU, WEG-FAQ, OCLP] |
| I9 | Broadwell | NS | NS | NS | NS | NS | OC | OC | OC | OX | VERIFIED [DOR-IGPU, WEG-FAQ, OCLP] |
| I10 | Skylake, other than GT1 | NS | NS | NS | NS | NS | TS | TS | TS | TX | 17 to 24 VERIFIED [DOR-VENTURA, WEG-FAQ]; 25 UNCERTAIN |
| I11 | Amber Lake `87C0` | - | NS | NS | NS | NS | NS | NS | NS | NS | Minimum 10.14.1 VERIFIED [WEG-FAQ]; 25 UNCERTAIN |
| I12 | Kaby Lake, other than GT1 | NS | NS | NS | NS | NS | NS | NS | NS | NS | 17 to 24 VERIFIED [DOR-IGPU]; 25 see note |
| I13 | Coffee and Whiskey Lake `3Exx`, `87CA`, other than GT1 | TC | NS | NS | NS | NS | NS | NS | NS | NS | VERIFIED [WEG-FAQ]; 25 see note |
| I14 | Comet Lake `9Bxx`, other than GT1 | - | - | NS | NS | NS | NS | NS | NS | NS | Minimum 10.15.4 VERIFIED [WEG-FAQ]; 25 see note |
| I15 | Ice Lake, the nine IDs in section 4.3 | - | - | NS | NS | NS | NS | NS | NS | NS | Minimum 10.15.4 VERIFIED [WEG-FAQ]; 25 see note |
| I16 | Everything else, including all Intel Arc cards | - | - | - | - | - | - | - | - | - | VERIFIED [DOR-IGPU] |

Notes:

- **Tahoe.** Dortania's graphics pages still stop at Sequoia. Apple's Tahoe list includes the 16-inch 2019 MacBook Pro and the 2020 iMac (Comet and Coffee Lake era graphics) and the 2020 four-port MacBook Pro (Ice Lake). VERIFIED [APPLE-TAHOE]. That those drivers therefore remain is our inference. For Kaby Lake the evidence is weaker: OCLP lists `iMac18,1` as having native graphics and its Tahoe branch has no Kaby Lake patch [OCLP].
- **I10.** On Ventura and newer, Skylake must be presented as the nearest Kaby Lake device (WhateverGreen 1.6.1 or newer). Emit need `KabyLakeIdentity`. VERIFIED [DOR-VENTURA].
- **I1.** Needs the WhateverXe kext, relaxed system protection and a graphics package installed inside macOS. Minimum versions: 11.7.11, 12.7.6, 13.7.8, 14.8.9, 15.8, 26.7. VERIFIED [WEX]. Only some models in each family were tested by the project.
- **I2 with I1.** The reference rejects every Celeron and Pentium, including the 12th generation ones whose graphics WhateverXe supports. We let I1 win because the result is experimental anyway.
- **HD 2000, HD 2500, HD P2500** (`0102`, `0106`, `010A`, `0152`, `0156`, `015A`) cannot drive a normal desktop. VERIFIED [DOR-IGPU, DOR-LEGACY, I915]. The reference wrongly accepts `015A`, which is a GT1 part. `010A` is UNCERTAIN: Dortania names HD P3000 as supported, but Linux lists `010A` as GT1.
- **Broadwell** GT1 parts sold as Celeron or Pentium are caught by I2. We found no agreement on the remaining GT1 IDs (`1606` is native according to WhateverGreen), so they follow I9. UNCERTAIN.
- **Rocket Lake** graphics (UHD 730/750 on 11th generation desktop) never work, but the CPU is fine with a supported graphics card. VERIFIED [WEX, DOR-IGPU].

#### 3.2 AMD graphics (vendor 1002)

| # | Match | Releases with AVX2 | Releases without AVX2 | Evidence |
|---|---|---|---|---|
| A1 | Vega APU IDs `15D8 15DD 15E7 1636 1638 164C` | 19 to 23 `KC`; 24, 25 `KX` | not applicable | Kind VERIFIED [DOR-AMD]; range UNCERTAIN |
| A2 | `6FDF` (RX 580 2048SP, RX 590 GME) | none | none | VERIFIED [DOR-AMD, PCIIDS] |
| A3 | Navi 24 (RX 6400, 6500 XT and so on) | none | none | VERIFIED [DOR-AMD] |
| A4 | Navi 23. `73EF` and `73E1` are `T` | 21 to 25 `NS`; minimum 12.1 | 21 `NS`; 22 to 25 `OX` | VERIFIED [DOR-AMD, OCLP] |
| A5 | Navi 22 (RX 6700 family) | 21 to 25 `KC` with NootRX | 21 `KC` only | VERIFIED [DOR-AMD] for the kext; range UNCERTAIN |
| A6 | Navi 21. `73AF` and `73A5` are `T` | 20 to 25 `NS`; minimum 11.4 | 20, 21 `NS`; 22 to 25 `OX` | VERIFIED [DOR-AMD, OCLP] |
| A7 | Navi 10, 12, 14 | 19 to 25 `NS`; minimum 10.15.1 | 19 to 21 `NS`; 22 to 25 `OX` | VERIFIED [DOR-AMD, OCLP] |
| A8 | Vega 20 | 18 to 25 `NS`; minimum 10.14.5 | 18 to 21 `NS`; 22 to 25 `OX` | VERIFIED [DOR-AMD, OCLP] |
| A9 | Vega 10, Ellesmere, Polaris 20, Baffin, Polaris 22 | 17 to 25 `NS` | 17 to 21 `NS`; 22 to 25 `OX` | VERIFIED [DOR-AMD, OCLP]; Polaris 22 REFERENCE-ONLY |
| A10 | Lexa `699F 6995 6985 6981 6987` | 17 to 25 `TS` | 17 to 21 `TS`; 22 to 25 `OX` | VERIFIED [DOR-AMD] that an identity change is needed |
| A11 | Older GCN: the nine codenames in section 4.3 | 17 to 21 `NS`, or `TS` if in the identity table; 22 to 24 `OC`; 25 `OX` | same | VERIFIED [DOR-AMD, OCLP] |
| A12 | Everything else: Navi 3x, Navi 4x, RDNA APUs, older cards | none | none | VERIFIED [DOR-AMD] for Navi 3x and APUs |

Notes:

- **Without AVX2 the sources conflict.** Dortania and CryptexFixup say AMD Polaris, Vega and Navi drivers cannot work on Ventura without AVX2. The OCLP source has patch sets aimed at exactly that case. We therefore mark it Experimental and never suggest it.
- **A1.** One older project page gives Catalina to Sonoma; recent changes mention Mojave; no source we could open confirms Sequoia or Tahoe. The project warns of occasional crashes. Its GitHub repository was archived on 15 November 2026 and moved to another host [NRED]. NootRX was archived the same day [NRX].
- **A5.** One guide notes that NootRX may not work in Recovery or during upgrades. UNCERTAIN; the kext spec must handle it.
- **Without AVX2 the reference skips the Navi model check**, so a Navi 24 card on an old CPU is wrongly reported as supported.
- **Tahoe.** Dortania warns of WhateverGreen problems with AMD connector patches on Tahoe that can cause a crash at startup. VERIFIED [DOR-TAHOE]. Attach warning `TahoeAmdGraphicsRisk`.

#### 3.3 NVIDIA graphics (vendor 10DE)

| # | Match | Result | Evidence |
|---|---|---|---|
| V1 | Kepler | 17 to 20 `NS`; 21 to 24 `OC`; 25 `OX` | VERIFIED [DOR-NV, OCLP] |
| V2 | Fermi, Tesla | 17 `NS`; 20 to 24 `OCn`; 25 `OXn` | VERIFIED [OCLP] |
| V3 | Maxwell, Pascal | 17 `PC` (NVIDIA Web Drivers, build 17G14042 first); 20 to 24 `OCn`; 25 `OXn` | VERIFIED [DOR-NV, OCLP] |
| V4 | Volta | none | VERIFIED [DOR-NV] |
| V5 | Turing or newer, device ID in the supported list | 24, 25 `PX`; minimum 15.5 on Sequoia | VERIFIED [NULLMOTH] |
| V6 | Everything else | none | default |

Notes:

- V1: cards with the GK106 chip have a known memory problem. VERIFIED [DOR-NV]. Add warning `KeplerGk106Unstable` when the chip is known.
- V5: Apple never supported these cards. The driver is a new community project tested mostly on one card, and it needs several macOS protections turned off. The reference offers it from Darwin 24.0; the project says 15.5, which is Darwin 24.5.
- V5 on laptops: the driver has no support for switching the screen between two graphics chips. VERIFIED [NULLMOTH]. Rule 5.1 therefore applies.

#### 3.4 Root patching

- The stable OCLP release (2.5.1) covers up to Sequoia. Tahoe support exists only in 3.0.0 prereleases, whose notes warn about crashes and data loss. VERIFIED [OCLP]. Hence `X` in every Tahoe root patch cell. The reference treats Tahoe root patching as normal.
- When OCLP 3.0.0 becomes stable, only the data file changes.
- OCLP offers no support for ordinary PCs, needs system protections off, and blocks small updates. VERIFIED [DOR-VENTURA].

### Step 4. Storage

4.1 **Hidden disks.** Check every PCI device, including controllers with no visible disk.

| Condition | Result | Evidence |
|---|---|---|
| Any device ID in the VMD set (15 IDs) | Blocker `IntelVmdOn`, user-fixable | macOS limit REFERENCE-ONLY; that VMD hides NVMe disks is VERIFIED for other systems |
| `8086-2822` or `8086-282A` (Intel RAID mode) | Blocker `IntelRaidOn`, user-fixable | IDs VERIFIED [PCIIDS]; AHCI is the required setting, VERIFIED [DOR-BIOS] |

The reference only looks for VMD among controllers that list disks. If detection cannot see disks behind VMD, it passes silently. It has no RAID check.

**Danger.** Turning off VMD or RAID can stop an installed Windows from starting. VERIFIED [DELL]. The message must say so, tell the user to back up and to save the BitLocker recovery key first, and must not present the change as harmless.

4.2 **Disk cells.** First match wins.

| # | Match | Result | Evidence |
|---|---|---|---|
| D1 | eMMC or SD card | none | UNCERTAIN; safe default |
| D2 | `1C5C-174A` (SK hynix PC711, BC711; shared with Gold P31) | 20 to 24 `KC`, need `NvmeWorkaround(PC711)`; 25 `NS`; none below 20 | VERIFIED [PC711]. Dortania still says it never works |
| D3 | `1344-5410` (Micron 2200S), any subsystem | none | VERIFIED [DOR-STORAGE] |
| D4 | Device and subsystem pair in the unsupported NVMe table | none | REFERENCE-ONLY, except Optane acceleration: VERIFIED [DOR-LIMITS] |
| D5 | Model text contains `PM981`, `PM991`, `MZVLB` or `MZVLQ` | 17 `NX`; 18 to 25 `KX`, need `NvmeWorkaround(NVMeFix)` | Problem VERIFIED [DOR-STORAGE, NVMEFIX]; part number prefixes UNCERTAIN |
| D6 | Anything else on NVMe, SATA AHCI or USB | 17 to 25 `NS` | VERIFIED [DOR-LIMITS] |

Notes:

- `144D-A808` is shared by the problematic PM981 and the retail 970 EVO, 970 EVO Plus and 970 PRO, so the ID alone cannot decide. VERIFIED [PCIIDS]. Use the model text. For "970 EVO Plus" add warning `Samsung970Firmware`: a firmware update is needed. VERIFIED [DOR-STORAGE].
- `144D-A809` is also a shared ID (980 and others). Never reject it by ID alone.
- `1C5C-1639` (PC611) stays unsupported through D4. The PC711 kext now matches it, but its author says that is not yet tested on hardware.
- Add warning `Intel600p` for `8086-F1A5`. VERIFIED [DOR-LIMITS, PCIIDS].

4.3 **Install candidates.** Internal disks with a cell for the release. An external disk counts only if the user explicitly turns that on. If there is none on any release: blocker `NoUsableDisk`.

4.4 **Problem disks must be hidden from macOS even when they are not the target**, because macOS starts every NVMe disk and can crash. Emit a mandatory `DisableRequest`. If the disk to hide is the only candidate, the result is the blocker, not a request.

4.5 This subsystem never picks the disk to install to and never suggests erasing one.

### Step 5. Graphics plan for each release

5.1 **Laptop or all-in-one.** The display device is the one wired to the built-in panel. If that is unknown, assume the integrated device and add `PanelWiringUnknown`.

- If it has no cell for the release, the release is not possible, even when another graphics chip is supported.
- Every other graphics device gets role `Disabled`.

Reason: about 90 percent of laptop graphics chips are wired in a way macOS cannot use, and Dortania advises switching them off. VERIFIED [DOR-LIMITS]. The reference leaves this choice to the user.

5.2 **Desktop.** The candidates are all devices with a cell. Rank by these keys, highest first:

1. graphics tier (step 7.1);
2. discrete before integrated;
3. a monitor is attached;
4. lowest PCI path.

The first is the display device.

5.3 **Other devices on a desktop.** A device keeps running only if all of these hold: it has a cell, its path is `Native` or `NativeTweaked`, it is not Experimental, and both it and the display device belong to the standard driver family. An integrated device then gets `HelperNoScreen`; a discrete one gets `Secondary`. Otherwise it is `Disabled`.

Driver families:

| Family | Members | May run beside |
|---|---|---|
| Standard (WhateverGreen) | everything not listed below | Standard |
| WhateverXe | rule I1 | nothing. Never with WhateverGreen: VERIFIED [WEX] |
| NootedRed | rule A1 | nothing. REFERENCE-ONLY |
| NootRX | rule A5 | nothing. REFERENCE-ONLY |
| NullMoth | rule V5 | nothing in version 1. The project allows WhateverGreen with one extra setting |

The reference also allows NootedRed or NootRX together with "other" cards, such as older AMD or NVIDIA. We do not in version 1.

5.4 **Cable.** If a monitor is attached to a device that will be disabled or have no screen, set `cable_move`. This is the most likely cause of a black screen for a beginner, and the reference never mentions it.

5.5 **VGA.** For Sandy Bridge, Ivy Bridge and Haswell integrated graphics as display device: if every monitor *known to be attached to it* uses VGA, add problem `VgaNotSupported`. VERIFIED for Ivy Bridge [WEG-FAQ]; REFERENCE-ONLY for the others. This does not remove the cell, because another port may work. With no monitor data, say nothing. (The reference treats "no monitors listed" as "all monitors are VGA" and rejects the device.)

### Step 6. Other devices

These never block a release. They set `features` and influence the suggestion.

#### 6.1 Network

| # | Match | Result | Evidence |
|---|---|---|---|
| N1 | `EthernetIDs`, except below | 17 to 25 `KS` | REFERENCE-ONLY per ID |
| N2 | Intel I225/I226 set | 19 to 25 `KS` | REFERENCE-ONLY |
| N3 | Aquantia set | 21 to 25 `KS` | Cautious. Dortania says AQC107 is native much earlier |
| N4 | Broadcom `43A0 43A3 43BA 43B1 43B2 4357` | 17 to 22 `KS`; 23, 24 `OC`; 25 `OX` | VERIFIED [DOR-WIFI, DOR-TAHOE, OCLP] |
| N5 | Broadcom `4331 4353` | as N4 | Native to 19 VERIFIED [DOR-WIFI]; 20 to 22 REFERENCE-ONLY; 23 and newer [OCLP] |
| N6 | Broadcom `432B` | 17 to 20 `KS`; 21 to 24 `OC`; 25 `OX` | Native to 18 VERIFIED [DOR-WIFI]; the rest UNCERTAIN |
| N7 | The other 12 Broadcom IDs | none | UNCERTAIN. Dortania lists several as El Capitan or older; the reference accepts them |
| N8 | Intel Wi-Fi set (87 IDs) | 17 to 25 `KC` | Third-party driver VERIFIED [ITLWM, DOR-WIFI]; releases REFERENCE-ONLY |
| N9 | Atheros, first 8 IDs | 17 `NS`; 18 to 20 `KX`; 21 to 24 `OC`; 25 `OX` | 17 VERIFIED [DOR-WIFI]; 21 and newer [OCLP]; 18 to 20 UNCERTAIN |
| N10 | Atheros, last 5 IDs | 17 to 20 `KX` | UNCERTAIN. Needs ATH9KFixup, which the reference does not include |
| N11 | Realtek `rtw88` set | 20 to 25 `KX` | REFERENCE-ONLY |
| N12 | Realtek `rtw89` set | 17 to 22 `KX`; 23 to 25 `OX` | REFERENCE-ONLY |
| N13 | USB Wi-Fi list (485 unique IDs) | `known = true`, no cells | The reference calls these supported but supplies no driver |
| N14 | Anything else | `known = false`, no cells | default |

Important: **Apple removed Broadcom Wi-Fi in Sonoma.** VERIFIED [DOR-TAHOE]. The reference marks Broadcom as supported up to Tahoe and does not flag OCLP for it, so a user can end up with no Wi-Fi and no warning.

Newer drivers claim to restore Broadcom without root patching (SimpleBCM, and AppleBCMWLANCompanion, which is in beta). They are not used in version 1; see section 10.

A device counts as **ordinary internet** on a release if its cell is not `RootPatch`, not `PostInstall` and not Experimental.

If several Wi-Fi cards are present, prefer the one with the highest path and stability for the chosen release, then the lowest PCI path. Disable the others only if they are PCI devices. The same preference applies to Bluetooth, but a USB Bluetooth adapter can only be unplugged or left out of the USB map.

#### 6.2 Audio

| Match | Result | Evidence |
|---|---|---|
| USB audio; AMD or Intel HDMI and DisplayPort audio | 17 to 25 `NS` | VERIFIED [DOR-TAHOE] for Tahoe |
| Codec in the AppleALC layout table (109 codecs) | 17 to 24 `KS`; 25 `KX` | VERIFIED [DOR-TAHOE]: Apple removed the driver AppleALC relies on |
| Intel Smart Sound IDs (23) and anything else | none | Smart Sound VERIFIED [DOR-LIMITS] |

On Tahoe always add `TahoeNoBuiltInAudio` when the PC relies on a codec. NVIDIA HDMI audio is `known = false`.

#### 6.3 Bluetooth, card readers, fingerprint readers

| Device | Match | Result | Evidence |
|---|---|---|---|
| Bluetooth | Atheros set (52) | 17 to 20 `KC` | REFERENCE-ONLY |
| Bluetooth | rest of `BluetoothIDs` | 17 to 25 `KC` | REFERENCE-ONLY |
| Card reader | Realtek set (14) | 17 to 25 `KC` | REFERENCE-ONLY |
| Fingerprint | `27C6-533C` | 22 to 25 `KX` | REFERENCE-ONLY |
| Fingerprint | anything else | none | VERIFIED [DOR-LIMITS] |

Do not disable these devices. They are simply reported as not working.

### Step 7. Release verdicts and the suggestion

7.1 **Graphics tier** of a cell:

| Tier | Cell |
|---|---|
| 0 | Experimental, or non-Metal |
| 1 | `RootPatch`, Metal |
| 2 | `InjectedKext` or `PostInstall` |
| 3 | `Native` or `NativeTweaked` |

7.2 **Release status**, first match wins:

1. `NotPossible`: no CPU cell, or no graphics plan, or no install candidate.
2. `Experimental`: the CPU cell, the display device's cell, or the best install candidate's cell is Experimental.
3. `ExtraSteps`: the display device needs `RootPatch` or `PostInstall`.
4. `Works`.

Wi-Fi or audio needing extra work does not change the status; it appears in `features` and `problems`.

7.3 **Score.** Compare as a tuple, left to right, higher is better:

| # | Key | Value |
|---|---|---|
| 1 | safe | 1 if status is not Experimental |
| 2 | graphics | tier 0 to 3 |
| 3 | modern | 1 for Monterey or newer |
| 4 | internet | 1 if at least one device gives ordinary internet |
| 5 | security | 1 if Apple still updates the release |
| 6 | extras | one point if a built-in codec or USB audio works and is not Experimental, one point if Bluetooth works |
| 7 | preference | Sequoia, Sonoma, Tahoe, Ventura, Monterey, Big Sur, Catalina, Mojave, High Sierra |

The suggested release is the best scoring one that is not `NotPossible`. There are no ties, because key 7 is unique.

Why this order:

- `modern` comes before `internet`, so an old Wi-Fi card cannot pull the PC down to High Sierra.
- `internet` comes before `security`, because Apple's online installer downloads macOS. A PC with no working network cannot finish installing.
- Sequoia is preferred over Tahoe: it keeps built-in audio, has a stable OCLP, and still gets updates. This is a product decision; the reference suggests the newest release.

7.4 **Attach warnings** to the suggestion:

- `OldMacosNoUpdates` if Apple no longer updates it.
- `NewerPossibleWithTradeoff` if a newer release has status `Works` but lost on internet.
- `NoInternetInMacos` if internet is 0.
- `LastIntelMacos` always, in "Details". macOS 27 needs Apple silicon, so Tahoe is the last release for ordinary PCs. VERIFIED [APPLE-27].

7.5 **Outcome**, first match wins:

1. `NeedsUserFix`: at least one blocker, and all blockers are user-fixable.
2. `NotPossible`: any other blocker, or no feasible release.
3. `ExperimentalOnly`: every feasible release is Experimental.
4. `Ready`.

A blocker is user-fixable only if a setting, a cable, a firmware update or a new scan solves it. Having to buy hardware is not user-fixable, so `NoUsableDisk` and `NoSupportedGpu` give `NotPossible`; their messages still say what to buy.

If nothing is feasible because no graphics device has any cell, add blocker `NoSupportedGpu`.

If a user-fixable storage blocker exists, still compute the releases by treating the storage gate as passed, so the user can see what they would gain. The build stays locked until a new scan.

### Step 8. Resolve

Run after the user has chosen. In order:

1. Reject if the report has a blocker, or the release is `NotPossible`: `ResolveError::NotAvailable`.
2. Reject if the release is Experimental, or needs root patching, and the matching consent is missing: `ResolveError::ConsentRequired(code)`.
3. Set `target` to the highest Darwin version of the release, or to the exact version given in Advanced. If an exact version is below any required cell's `minimum`, return `ResolveError::VersionTooEarly { device, minimum }`.
4. Take the release's graphics plan, or the user's alternative after checking it against rules 5.1 to 5.3 again.
5. Build `disable`: graphics devices with role `Disabled`, problem disks from 4.4, spare PCI Wi-Fi cards.
6. Check that `disable` contains neither the display device nor the chosen install disk. If it does, stop with `ResolveError::Internal`. **Never build in that state.**
7. Collect `needs` from the CPU, display, storage and enabled network cells.
8. Everything without a cell goes to `not_working`.

If the user changes the release, run `resolve` again from the original input. Do not edit an earlier plan.

## 4. Data tables

Ship the tables as JSON under `data/compat/`. Each file starts with `schema`, `as_of`, `source`, `source_commit` and `licence`. IDs are upper-case hex strings `VVVV-DDDD`, sorted and without duplicates. A small converter reads the reference's Python tables once; its output is reviewed and committed. The app never needs the reference.

### 4.1 Releases (`releases.json`)

| Name | Version | Darwin major | Updated by Apple |
|---|---|---|---|
| High Sierra | 10.13 | 17 | no |
| Mojave | 10.14 | 18 | no |
| Catalina | 10.15 | 19 | no |
| Big Sur | 11 | 20 | no |
| Monterey | 12 | 21 | no |
| Ventura | 13 | 22 | no; last entry 13.7.8, August 2025 |
| Sonoma | 14 | 23 | yes; 14.8.10, 21 December 2026 |
| Sequoia | 15 | 24 | yes; 15.8.5, 21 December 2026 |
| Tahoe | 26 | 25 | yes; 26.7.5, 21 December 2026 |

Update status for Ventura and newer: VERIFIED [APPLE-SEC]. For Monterey and older it is inferred from age. Update status must be data, not code: Sonoma may lose updates at any time. Exact minimums, as Darwin versions: 10.14.5 = 18.6, 10.15.4 = 19.4, 11.4 = 20.5, 12.1 = 21.2, 15.5 = 24.5. The first four match the reference; 15.5 follows the same pattern and must be confirmed.

### 4.2 Tables to convert from the reference

All paths are below `OpCore-Simplify/Scripts/datasets/`.

| Target file | Source symbol | Rows | Fields and use |
|---|---|---|---|
| `intel_gpu_families.json` | `gpu_data.py` `IntelGPUDeviceIDs` | 58 families | family name to device ID set. Rules I4 to I16 |
| `intel_xe.json` | `gpu_data.py` `WhateverXeDeviceIDs` | 60 | union of 8 families. Rule I1. Matches the project's own list |
| `amd_gcn_legacy.json` | `gpu_data.py` `AMDCodenames` | 9 | codenames. Rule A11. Prefer converting to device IDs |
| `nvidia_turing_plus.json` | `gpu_data.py` `NvidiaSupportedDeviceIDs` | 245 | device IDs. Rule V5. The driver project now has 251; take its current list after a licence check |
| `gpu_identity.json` | `pci_data.py` `SpoofGPUIDs` | 19 | real ID to presented ID. Marks `T` cells; the config spec uses the values |
| `vmd.json` | `pci_data.py` `IntelVMDIDs` | 15 | step 4.1 |
| `nvme_unsupported.json` | `pci_data.py` `UnsupportedNVMeSSDIDs` | 9 | device ID to list of subsystem IDs. Rule D4. Subsystem text is device then vendor, so `A811144D` means `144D:A811`. Drop `1344-5410`, which D3 covers |
| `ethernet.json` | `pci_data.py` `EthernetIDs` and its 11 part lists | 221 (217 unique) | keep the part name, because each part maps to one driver |
| `wifi.json` | `AtherosWiFiIDs` 13, `BroadcomWiFiIDs` 21, `IntelWiFiIDs` 87, `rtw88WiFiIDs` 9, `rtw89WiFiIDs` 12 | 142 | add an explicit `group` field. Do not rely on list position |
| `usb_wifi.json` | `WirelessUSBIDs` | 496 (485 unique) | information only |
| `bluetooth.json` | `BluetoothIDs` | 221 (220 unique) | with groups Atheros 52, Broadcom 99, Intel 14, other |
| `audio_sst.json` | `IntelSSTIDs` | 23 | step 6.2 |
| `audio_codecs.json` | `codec_layouts.py` `data` keys | 109 | only the keys are used here |
| `sd_readers.json` | `RealtekCardReaderIDs` | 14 | step 6.3 |
| `cpu_generations.json` | `cpu_data.py` `IntelCPUGenerations`, `AMDCPUGenerations` | 77 and 43 | codename to generation group, see below |
| `chipsets.json` | `chipset_data.py` `IntelChipsets`, `AMDChipsets` | 184 and 42 | not used for any verdict here; for the firmware and patch specs |

The reference selects CPU groups by list position. Convert the Intel list to an explicit group field, using these zero-based positions: 0 to 3 Arrow Lake; 4 Lunar; 5 to 6 Meteor; 7 to 13 Raptor; 14 to 19 Alder; 20 Lakefield; 21 to 22 Rocket; 23 to 27 Tiger; 28 to 29 Ice; 30 to 33 Comet; 34 to 37 Coffee; 38 Cannon; 39 Whiskey; 40 to 43 Kaby; 44 Amber; 45 to 47 Cascade; 48 to 49 Skylake; 50 to 54 Broadwell; 55 to 61 Haswell; 62 to 63 Ivy Bridge; 64 to 65 Sandy Bridge; 66 to 76 Nehalem and Westmere. The AMD list starts at Zen, so families 15h and 16h must be recognised by CPU family.

### 4.3 Small tables written by us

- **GT1 set** (rule I3). Haswell: every ID whose third hex digit is `0`, such as `0402` and `0A06`. Skylake: `1902 1906 190A 190B 190E`. Kaby Lake: `5902 5906 5908 590A 590B 590E`. Coffee and Whiskey Lake: `3E90 3E93 3E99 3E9C 3EA1 3EA4`. Comet Lake: `9B21 9BA0 9BA2 9BA4 9BA5 9BA8 9BAA 9BAB 9BAC`. VERIFIED [I915], except `9BA0` and `9BAB`, which are REFERENCE-ONLY. WhateverGreen names `1902` as native while Dortania calls that chip (HD 510) unsupported, so `1902` is UNCERTAIN. The reference excludes only the Coffee, Whiskey and Comet Lake IDs and relies on the CPU name for the rest.
- **Ice Lake supported set** (rule I15): `8A51 8A52 8A53 8A5A 8A5B 8A5C 8A5D 8A70 8A71`. VERIFIED [WEG-FAQ]. The reference accepts all 15 Ice Lake IDs, including `8A56` and `8A58`. Those are "UHD Graphics G1", which Dortania lists as unsupported.
- **Older GCN codenames** (rule A11): Hainan, Oland, Cape Verde, Pitcairn, Tahiti, Bonaire, Hawaii, Tonga, Fiji.

## 5. Failure cases and messages

Rules for text: name the device, say what it means, say what to do. No jargon in the title or first sentence. Technical detail goes behind "Details". Placeholders are in braces.

| Code | Title | Body | Fixable |
|---|---|---|---|
| `NoGpuInReport` | We could not find your graphics hardware | The scan did not list any graphics device. This is a problem with the scan, not with your PC. Please scan again. | yes |
| `NoStorageInReport` | We could not find any drives | The scan did not list any drives. Please scan again. | yes |
| `CpuFeaturesUnknown` | We need another look at your processor | The scan is missing some details about your processor. Please scan again. | yes |
| `CpuNotSupported` | This processor cannot run macOS | macOS for PCs needs a 64-bit Intel or AMD processor. {cpu} is a different type, so this PC cannot be used. | no |
| `CpuTooOld` | This processor is too old | {cpu} is missing features that macOS needs. A setting cannot fix this. | no |
| `NoSupportedGpu` | macOS cannot use your graphics | macOS has no working driver for {gpus}. On a desktop PC, adding a supported graphics card solves this. | desktop: buy a card; laptop: no |
| `LaptopPanelGpuUnsupported` | Your laptop screen will not work in macOS | The screen is connected to {gpu}, which macOS cannot use. The second graphics chip, {other}, cannot show a picture on the built-in screen. | no |
| `IntelVmdOn` | A BIOS setting is hiding your drives | "Intel VMD" is on, and macOS cannot see drives behind it. It can be turned off in the BIOS. **Windows may stop starting after this change. Back up your files and save your BitLocker recovery key first.** Then scan again. | yes |
| `IntelRaidOn` | Your drives are in RAID mode | macOS needs drives in "AHCI" mode. **Changing this can stop Windows from starting. Back up your files and save your BitLocker recovery key first.** Then scan again. | yes |
| `NoUsableDisk` | macOS cannot use your drive | {disk} is known to fail with macOS. You need another internal drive. Your files on this drive are not affected. | buy a drive |
| `DiskWillBeHidden` | One drive will be hidden from macOS | {disk} can crash macOS, so macOS will not see it. Nothing on it is changed. | information |
| `DiskRisky` | This drive may cause crashes | Some people have crashes with {disk} in macOS. We add a known workaround, but another drive is safer. | consent |
| `Samsung970Firmware` | Update your Samsung drive first | {disk} needs a firmware update from Samsung before macOS works reliably. Back up first. | yes |
| `CableMove` | Move your monitor cable | Plug your monitor into {to}. With the cable in {from}, the screen will stay black in macOS. | yes |
| `VgaNotSupported` | The VGA port will not work | Use HDMI, DVI or DisplayPort instead. | yes |
| `PanelWiringUnknown` | We are not sure which chip runs your screen | We will use {gpu}, which is the usual choice for laptops. | information |
| `NoInternetInMacos` | No internet in macOS with this hardware | None of your network devices will work straight away. The installer needs internet. A supported USB network adapter or a wired connection fixes this. | yes |
| `WifiNeedsPatch` | Wi-Fi needs extra work on this version | {wifi} worked in older macOS versions, but Apple removed its driver. A wired connection is easier. | choice |
| `IntelWifiNote` | Wi-Fi works, with limits | {wifi} works with a community driver. AirDrop and some other Apple features will not work. | information |
| `TahoeNoBuiltInAudio` | Speakers and headphone jack may not work | macOS Tahoe removed the driver for built-in PC sound. HDMI, DisplayPort and USB sound still work. | information |
| `TahoeAmdGraphicsRisk` | Possible graphics crash on Tahoe | Some PCs with AMD graphics crash while starting macOS Tahoe. macOS Sequoia is safer. | choice |
| `OldMacosNoUpdates` | This macOS no longer gets security updates | It is the best match for your hardware, but Apple has stopped fixing security problems in it. Avoid it for banking or important accounts. | consent |
| `NewerPossibleWithTradeoff` | A newer macOS is possible | {release} also works, but {device} would need another solution. | choice |
| `ExperimentalOnly` | Only experimental options are available | The driver for {device} is new and unofficial. Expect problems, and do not use this PC for important work. | consent |
| `VersionTooEarly` | That version is too early | {device} needs macOS {minimum} or newer. | yes |
| `NotAvailable` | This macOS cannot run on your PC | Please choose one of the versions marked as working. | yes |
| `KeplerGk106Unstable` | This graphics card can be unstable | {gpu} has a known memory problem in macOS. | information |
| `Intel600p` | This drive often causes problems | {disk} is known to be unreliable in macOS. | consent |
| `LastIntelMacos` | Tahoe is the last macOS for PCs like yours | Later versions only run on Apple's own chips. | information |

`LaptopPanelGpuUnsupported` replaces `NoSupportedGpu` when a laptop has another supported graphics chip. An unknown device is worded "We do not know this device", never "not supported".

## 6. Decisions

### 6.1 The user decides

| Decision | Safe default | Notes |
|---|---|---|
| macOS version | The suggestion | Show working releases first. Hide `NotPossible` ones behind "Why not the others?" |
| Use an Experimental release | No | Separate consent with an explanation |
| Use root patching (OCLP) | No | Consent must say that macOS protections are turned off, small updates stop working, and PCs get no support |
| Use a macOS with no security updates | Allowed after a notice | Only when it is the best option or chosen on purpose |
| Which disk to install to | None selected | Never preselect. Belongs to the installer flow |
| Install to an external disk | No | Advanced |
| Change VMD, RAID or other BIOS settings | Not done | We only explain. The user does it |
| Two graphics cards of the same standard family | Use the best one as display; keep the other as `Secondary` | Changeable in Advanced |
| Broadcom Wi-Fi on Sonoma or newer | Leave Wi-Fi not working; recommend wired | |

### 6.2 We decide

- Which device drives the screen, and which graphics devices are switched off.
- Which problem disks are hidden from macOS.
- Which of several Wi-Fi cards is used.
- All identity changes (`NativeTweaked`) and drive workarounds.
- UEFI is the target. If the PC now starts in legacy mode, pass `FirmwareInfo` to the firmware spec, which explains the change. Version 1 does not build legacy EFIs. The reference asks a yes or no question here.

Tell the user about each of these in one line on the summary screen.

## 7. Test cases

Unless stated otherwise: the CPU has SSE4.2 and AVX2, there is one ordinary NVMe disk (`15B7-5006`), Ethernet is `10EC-8168`, audio is codec `10EC-0295`, and update status is as in section 4.1. The suggestions, status values and graphics roles in 7.1 come from running a throwaway prototype of steps 2 to 7. The remaining checks, and all of 7.2 and 7.3, were worked out by hand from the rules.

### 7.1 Whole PCs

| # | PC | Expected status by release | Suggested | Other checks |
|---|---|---|---|---|
| T1 | Desktop i7-8700K; `1002-67DF` with monitor; iGPU `8086-3E92`; Ethernet `8086-15B8`; Wi-Fi `14E4-43A0` | 17 to 25 Works | Sequoia | RX 580 Display, iGPU HelperNoScreen; `WifiNeedsPatch` |
| T2 | Laptop i5-8250U; `8086-5917` on panel; `10DE-1D10` Pascal; Wi-Fi `8086-24FD`; Bluetooth `8087-0A2B` | 17 to 25 Works | Sequoia | MX150 Disabled on every release, including High Sierra |
| T3 | Desktop i5-4590; `8086-0412` only | 17 to 21 Works; 22 to 24 ExtraSteps; 25 Experimental | Monterey | `OldMacosNoUpdates` |
| T4 | Desktop i5-3570K, no AVX2; `1002-67DF`; iGPU `8086-0162` | 17 to 21 Works; 22 to 25 Experimental | Monterey | iGPU Disabled on Monterey, HelperNoScreen on Big Sur |
| T5 | Desktop Ryzen 5 5600X; `1002-73FF` | 17 to 20 NotPossible; 21 to 25 Works | Sequoia | minimum 12.1 on Monterey |
| T6 | Desktop Ryzen; `1002-743F` (Navi 24) | all NotPossible | none | `NoSupportedGpu`; outcome NotPossible |
| T7 | Desktop i5-12400; `8086-4692` only | 17 to 19 NotPossible; 20 to 25 Experimental | Sequoia | outcome ExperimentalOnly |
| T8 | Desktop Ryzen 5 5600G; `1002-1638`; `1002-73DF` with monitor | 17, 18 NotPossible; 19 to 25 Works | Sequoia | From 21: RX 6700 XT Display, APU Disabled. On 19 and 20 the reverse, plus `CableMove` |
| T9 | Desktop Ryzen; `10DE-2503` only | 17 to 23 NotPossible; 24, 25 Experimental | Sequoia | minimum 15.5; ExperimentalOnly |
| T10 | Desktop Ryzen; `10DE-1B80` only | 17 ExtraSteps; 18, 19 NotPossible; 20 to 24 ExtraSteps; 25 Experimental | High Sierra | `OldMacosNoUpdates`; advise a supported card |
| T11 | Laptop i7-1065G7; `8086-8A52` on panel; Wi-Fi `8086-2723` | 17, 18 NotPossible; 19 to 25 Works | Sequoia | minimum 10.15.4 |
| T12 | Laptop i3-1005G1; `8086-8A56` on panel | all NotPossible | none | the reference says supported |
| T13 | Laptop; `8086-3EA0` on panel; only network is `14E4-43BA` | 17 to 25 Works | Ventura | `OldMacosNoUpdates`, `NewerPossibleWithTradeoff` (Sequoia) |
| T14 | Laptop; `8086-3EA0` on panel; only network is `168C-002B` | 17 to 25 Works | Sequoia | `NoInternetInMacos`. Must not suggest High Sierra |
| T15 | Laptop i5-8265U; `8086-3EA0`; only disk `1C5C-174A`; Wi-Fi `8086-2723` | 17 to 19 NotPossible; 20 to 25 Works | Sequoia | `NvmeWorkaround(PC711)` on 20 to 24, not on 25 |
| T16 | Desktop; `8086-3E92`; only disk `1344-5410` | all NotPossible | none | `NoUsableDisk` |
| T17 | Desktop, no SSE4.2, text flags include `SSE4a`; `1002-67DF` | all NotPossible | none | `CpuTooOld` |
| T18 | Desktop; `8086-1912` only | 17 to 24 Works; 25 Experimental | Sequoia | `KabyLakeIdentity` from 22 |
| T19 | Laptop, no AVX2; `8086-0166` on panel | 17 to 20 Works; 21 ExtraSteps; 22 to 25 Experimental | Big Sur | `OldMacosNoUpdates` |
| T20 | Desktop Ryzen 7 5700G; `1002-1638` only | 17, 18 NotPossible; 19 to 23 Works; 24, 25 Experimental | Sonoma | |
| T21 | Desktop Pentium G4560; `8086-5902` only | all NotPossible | none | `NoSupportedGpu` |
| T22 | Desktop; `1002-6FDF`, codename "Polaris 20" | all NotPossible | none | the PCI ID wins over the codename |
| T23 | Desktop i9-14900K; `1002-73BF`; iGPU `8086-A780` | 17 to 19 NotPossible; 20 to 25 Works | Sequoia | iGPU Disabled |
| T24 | Desktop i7-2600, no AVX2; `10DE-1180` Kepler; iGPU `8086-0102` | 17 to 20 Works; 21 ExtraSteps; 22 to 25 Experimental | Big Sur | iGPU Disabled |

### 7.2 Single rules

| # | Input | Expected |
|---|---|---|
| U1 | Navi 24, no AVX2 | no cells |
| U2 | `8086-015A` | no cells |
| U3 | `8086-5902` with brand "Core i5" | no cells |
| U4 | `8086-1636` and `1002-1636` | Broadwell rule and Vega APU rule, never mixed |
| U5 | `8086-0412`, no monitor data | cells unchanged, no `VgaNotSupported` |
| U6 | `8086-0412`, two monitors: VGA and HDMI | no `VgaNotSupported` |
| U7 | Device `8086-467F` with no disks listed | `IntelVmdOn`; outcome NeedsUserFix; releases still computed |
| U8 | `144D-A808`, model "Samsung SSD 970 EVO 1TB" | 17 to 25 `NS` |
| U9 | `144D-A808`, model "MZVLB512HAJQ" | 18 to 25 `KX` |
| U10 | Good SATA disk plus `1344-5410` | releases possible; mandatory disable for the Micron disk; `DiskWillBeHidden` |
| U11 | Two identical cards with different PCI paths | two verdicts |
| U12 | APU at list position 0, discrete card at 1 | same result as the reverse order (the reference loses the APU at position 0) |
| U13 | Devices in random order | identical report |
| U14 | `resolve` with exact version 12.0.1 and `1002-73FF` | `VersionTooEarly`, minimum 12.1 |
| U15 | `resolve` with a root patch release and no consent | `ConsentRequired` |
| U16 | Laptop: panel on `8086-9A49`, plus a supported AMD chip | display is the Intel device; AMD Disabled |
| U17 | Laptop: panel on `8086-8A56`, plus a supported AMD chip | NotPossible with `LaptopPanelGpuUnsupported` |

### 7.3 Properties to test with generated input

- The suggested release is never `NotPossible`.
- Every release that is not `NotPossible` has exactly one display device, and it has a cell for that release.
- The display device and the install disk are never in `disable`.
- Removing a Wi-Fi, audio or Bluetooth device never changes any release status.
- `path = RootPatch` in the final plan implies `Need::RootPatcher`.

## 8. Version 1 scope and later

**Version 1**

- All steps above, for every device category, with full explanations.
- Builds allowed for status `Works`.
- `ExtraSteps` and Experimental releases are shown and explained. Building them is off by default.
- Intel Nehalem to Raptor Lake, and AMD 17h and 19h.

**Later**

- Building with root patching, after OCLP 3.0.0 is stable and tested on ordinary PCs.
- WhateverXe and the NVIDIA community driver, once their install steps can be guided safely.
- Broadcom Wi-Fi without root patching.
- SSE4.1-only CPUs, 15h and 16h AMD, legacy BIOS boot, eMMC.
- "What should I buy?" advice based on the same rules.
- Signed rule data updates between app releases, for OCLP status and Apple's update status.

## 9. Provenance

### 9.1 Reference files (BSD 3-Clause, copyright 2024 lzhoang2601; keep the licence text with converted data)

| Topic | File and lines |
|---|---|
| Range merging and restricting | `Scripts/compatibility_checker.py:13-39` |
| Low-end CPU name rule | `Scripts/compatibility_checker.py:72-73, 146-147` |
| CPU instruction rules | `Scripts/compatibility_checker.py:75-103` |
| Intel graphics ranges | `Scripts/compatibility_checker.py:128-147` |
| AMD graphics ranges | `Scripts/compatibility_checker.py:148-182` |
| NVIDIA graphics ranges | `Scripts/compatibility_checker.py:183-192` |
| VGA rule | `Scripts/compatibility_checker.py:194-197, 215-218` |
| OCLP range calculation | `Scripts/compatibility_checker.py:200-202, 223-230` |
| Audio, fingerprint | `Scripts/compatibility_checker.py:248-285` |
| Network | `Scripts/compatibility_checker.py:287-327` |
| Storage and VMD | `Scripts/compatibility_checker.py:329-390` |
| Bluetooth, card readers | `Scripts/compatibility_checker.py:392-424` |
| Suggested version | `Scripts/compatibility_checker.py:426-450` |
| Legacy boot question | `Scripts/hardware_customizer.py:28-48` |
| Device filtering by version | `Scripts/hardware_customizer.py:50-70` |
| Graphics combinations and conflicts | `Scripts/hardware_customizer.py:117-171, 192-262` |
| Disabling devices | `Scripts/hardware_customizer.py:299-315` |
| Root patch warning, version menu | `OpCore-Simplify.py:111-179` |
| Data | `Scripts/datasets/gpu_data.py:2-106`; `os_data.py:8-35`; `cpu_data.py:1-125`; `chipset_data.py:1-231`; `pci_data.py`: 1-234 Bluetooth, 342-505 Wi-Fi, 507-777 Ethernet, 779 onward USB Wi-Fi, 1279-1295 card readers, 1349-1365 VMD, 1368-1379 NVMe, 1382-1402 identities, 1404-1428 Smart Sound, 1471-1474 fingerprint; `codec_layouts.py:6` onward |
| PC711 kext range | `Scripts/datasets/kext_data.py:796-809` |

### 9.2 Primary sources (read 22 December 2026)

| Key | Source |
|---|---|
| DOR-LIMITS | dortania.github.io/OpenCore-Install-Guide/macos-limits.html |
| DOR-VENTURA, DOR-TAHOE | dortania/OpenCore-Install-Guide, `extras/ventura.md`, `extras/tahoe.md` |
| DOR-BIOS | same guide, `config.plist/comet-lake.md`, BIOS settings |
| DOR-IGPU, DOR-AMD, DOR-NV, DOR-LEGACY | dortania/GPU-Buyers-Guide, modern and legacy pages |
| DOR-WIFI | dortania/Wireless-Buyers-Guide, `unsupported.md`, `Kext.md`, `misc/intel.md` |
| DOR-STORAGE | dortania/Anti-Hackintosh-Buyers-Guide, `Storage.md` |
| WEG-FAQ | acidanthera/WhateverGreen, `Manual/FAQ.IntelHD.en.md` |
| OC-CONF | acidanthera/OpenCorePkg, `Docs/Configuration.tex`, CPU identity examples |
| CRYPTEX, NVMEFIX | acidanthera/CryptexFixup and NVMeFix, README |
| OCLP | dortania/OpenCore-Legacy-Patcher, `sys_patch/patchsets/hardware`, `datasets/pci_data.py`, `CHANGELOG.md`, `docs/MODELS.md`, release list |
| AMDV | AMD-OSX/AMD_Vanilla, README and `patches.plist` |
| WEX | b00t0x/WhateverXe, README, wiki and `docs/device-selection.md` |
| NULLMOTH | nullmoth/nvidia-macos-driver, README and `docs/CARD-SUPPORT.md` |
| NRED, NRX | ChefKissInc/NootedRed and NootRX on GitHub. The project website refused our requests |
| PC711 | hrx114514x/PC711Probe, README |
| ITLWM | openintelwireless.github.io/itlwm/Compat |
| APPLE-TAHOE, APPLE-SEC | support.apple.com/en-us/122867 and /100100 |
| APPLE-27 | MacRumors and TechRadar reports of Apple's statement; Apple's own page not read |
| I915 | Linux `include/drm/intel/pciids.h` |
| PCIIDS | pci-ids.ucw.cz |
| DELL | dell.com support article 000216532 on changing the storage mode; read through a search summary |

### 9.3 Where the reference looks wrong or risky

| # | Reference behaviour | Our rule |
|---|---|---|
| 1 | Broadcom Wi-Fi shown as working to Tahoe, no OCLP flag (`compatibility_checker.py:312-318`) | N4 to N6 |
| 2 | A Wi-Fi or Bluetooth limit can lower the suggested macOS, even below the graphics card's minimum (`:429-444`) | 7.3 |
| 3 | The suggestion is raised or lowered depending on device order (`:435-444`) | fixed score |
| 4 | Merged ranges hide gaps (`:13-27, 223-230`; version menu `OpCore-Simplify.py:151-179`) | per-release cells |
| 5 | Navi 24 accepted without AVX2, and minimums skipped for Navi 21 to 23 (`:149-153`) | A3 to A6 |
| 6 | RX 580 2048SP accepted by codename (`:172-176`) | A2 |
| 7 | Ice Lake G1 accepted (`:141-142`) | I15 |
| 8 | Ivy Bridge `015A` accepted (`:135`) | I7 |
| 9 | "No monitors listed" counts as "all VGA" (`:195-196`) | 5.5 |
| 10 | SSE4.1-only CPUs get Mojave to Monterey (`:82-85`); `SSE4` text match | C2 |
| 11 | No warning that Ventura or newer needs a workaround without AVX2 | C3 |
| 12 | Tahoe root patching treated as final | 3.4 |
| 13 | NVIDIA and Intel Xe drivers shown as normal support, NVIDIA from 15.0 (`:129-130, 189-190`) | I1, V5 |
| 14 | VMD checked only when disks are listed; no RAID check (`:340-360`) | 4.1 |
| 15 | Integrated AMD at list position 0 is dropped, because zero is treated as "none" (`hardware_customizer.py:154-159`) | 5.2 |
| 16 | Five Atheros cards shown as working to Big Sur with no matching kext (`:300-301`) | N10 |
| 17 | Tahoe audio loss not shown as a device limit (`:248-261`) | 6.2 |
| 18 | Laptop graphics chips that macOS supports are not switched off automatically | 5.1 |

These come from reading the code. We did not run the reference.

## 10. Open questions

1. **Sequoia as the default instead of Tahoe.** Product decision. Tahoe will receive updates for longer.
2. **Internet before security** (test T13). Is suggesting Ventura right, or should we suggest Sequoia and ask for a USB network adapter?
3. **Vega APUs on Sequoia and Tahoe.** No source we could open confirms either. Needs real hardware tests, and a decision about depending on a project that moved host.
4. **Skylake as Kaby Lake.** Documented to Sequoia. Needs a hardware test before we suggest it by default. The reference seems to intend Monterey for Skylake.
5. **Kaby Lake on Tahoe.** Evidence is indirect. The reference suggests Ventura for these devices without a stated reason.
6. **Broadcom without root patching.** SimpleBCM is new (September 2026) and claims Sonoma to Tahoe. Worth testing; it could remove the T13 trade-off.
7. **AMD without AVX2 on Ventura and newer.** Dortania and OCLP disagree.
8. **Samsung PM981 and PM991 part numbers.** Confirm the `MZVLB` and `MZVLQ` prefixes, and what subsystem `144D:A811` really is.
9. **SK hynix Gold P31** shares an ID with the PC711. We apply the same rule. Confirm it is harmless.
10. **Hiding disks.** OpenCore applies ACPI changes to every system it starts. The ACPI spec must limit the change to macOS, so that Windows still sees the disk.
11. **Zen 5, Arrow Lake and Meteor Lake.** We found no primary source for support.
12. **Licences.** Check the licences of the NVIDIA ID list and the other projects before converting more than facts.
