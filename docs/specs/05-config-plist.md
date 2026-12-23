# 05. config.plist generation

Status: draft for implementation. Written 2026-12-22.
Baseline: OpenCore **1.0.8** (latest acidanthera release found, published 2026-09-27). The `master` branch documents 1.0.9, which was not released when this was written.

**Tags used on rules**

| Tag | Meaning |
| --- | --- |
| VERIFIED (source) | Checked against the named primary source. Source codes are in section 9.1 |
| REFERENCE-ONLY | Only seen in OpCore Simplify. Works for its users as far as we know, but no primary source was found |
| UNCERTAIN | Sources disagree, are silent, or the exact value was not confirmed. Needs hardware testing |
| POLICY | Our own product choice, not a hardware fact |

---

## 1. Purpose

Turn a normalised hardware profile, a target macOS version and the outputs of the other subsystems (ACPI, kexts, SMBIOS, USB, file collection) into one `EFI/OC/config.plist` that:

1. matches the exact OpenCore version being installed;
2. is the same every time for the same inputs (no random choices);
3. explains every non-default value, so the UI can say why it was set;
4. passes our own checks **and** `ocvalidate` before anything is written to the user's disk;
5. carries a short ordered list of safe alternatives for when the first attempt does not start.

This subsystem does not download files, build SSDTs, select kexts, choose the Mac model or generate serial numbers. It receives those results.

### 1.1 Safety principles

- **Never write to the internal EFI partition by default.** Output goes to a staging folder, then to a USB stick. Copying to an internal disk is a separate, confirmed step owned by the installer subsystem.
- **Never lower security without a stated reason.** SIP stays on, and AMFI is never disabled in version 1.
- **Unknown hardware is an error or a warning, never a silent default.**
- **Do not mix OpenCore versions.** Schema, binaries and `ocvalidate` must come from one release. VERIFIED (OCV, OCC): OpenCore gives little backward compatibility between config versions, and unknown keys are undefined behaviour.

---

## 2. Inputs and outputs

### 2.1 Types

```rust
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Darwin { pub major: u8, pub minor: u8, pub patch: u8 } // 24.0.0 = macOS 15

pub struct ConfigInput {
    pub hw: HardwareProfile,
    pub target: MacosTarget,
    pub profile: BuildProfile,
    pub smbios: SmbiosIdentity,        // from the SMBIOS spec
    pub acpi: AcpiPlan,                // Add / Delete / Patch entries, ready to insert
    pub kexts: KextPlan,               // ordered Kernel.Add entries, plus Kernel.Block requests
    pub opencore: OpenCoreBundle,      // version, schema id, files present, ocvalidate path
    pub choices: UserChoices,
    pub variant: Option<VariantId>,    // section 3.14
}

pub struct MacosTarget {
    pub major: u8,                     // Darwin major: 20 = macOS 11 ... 25 = macOS 26
    pub assumed: Darwin,               // newest point release we know for that major
}

pub enum BuildProfile { Install, Daily } // USB installer, or finished system

pub enum Platform { Desktop, Laptop, MiniPc } // MiniPc = Intel NUC class
pub enum FirmwareMode { Uefi, Legacy }
pub enum CpuVendor { Intel, Amd }

pub struct HardwareProfile {
    pub platform: Platform,
    pub firmware: Firmware,
    pub board: Board,
    pub cpu: Cpu,
    pub gpus: Vec<Gpu>,
    pub monitors: Vec<Monitor>,
    pub audio: Vec<AudioCodec>,
    pub network: Vec<PciDevice>,
    pub storage: Vec<PciDevice>,
    pub pci: Vec<PciDevice>,           // everything else, includes IMEI and USB4 controllers
}

pub struct Firmware {
    pub mode: FirmwareMode,
    pub release_date: Option<Date>,
    pub resizable_bar: Tri,            // On, Off, Unknown
    pub above_4g: Tri,
    pub dvmt_prealloc_mb: Option<u16>,
}
pub struct Board {
    pub vendor: BoardVendor,           // Asus, Hp, Dell, Lenovo, Msi, Gigabyte, Asrock, Google, Other
    pub model: String,
    pub chipset: String,
    pub class: ChipsetClass,           // section 4.1
}
pub struct Cpu {
    pub vendor: CpuVendor,
    pub name: String,
    pub codename: CpuGen,              // enum, never a string or a list index
    pub family: u16, pub model: u16, pub stepping: u8, // from CPUID leaf 1
    pub physical_cores: u16, pub threads: u16,
    pub tier: CpuTier,                 // Core, PentiumCeleron, Xeon, Hedt, Ryzen, Threadripper, Other
    pub has_avx2: bool,
}
pub struct Gpu {
    pub vendor: GpuVendor, pub device_id: u16, pub codename: String,
    pub kind: GpuKind,                 // Integrated, Discrete
    pub path: Option<DevicePath>,
    pub usable: bool,                  // decided by the compatibility spec for this macOS
    pub disabled_by_acpi: bool,
}
pub struct Monitor { pub gpu: Option<GpuIndex>, pub connector: Connector, pub width: u32, pub height: u32 }
pub struct AudioCodec {
    pub codec: PciId,                  // vendor:device of the codec, e.g. 10EC:0897
    pub revision: Option<u32>,
    pub controller_path: Option<DevicePath>,
}
```

Output:

```rust
pub struct ConfigOutput {
    pub config: OcConfig,              // typed mirror of the OpenCore 1.0.8 schema
    pub plist_xml: Vec<u8>,
    pub decisions: Vec<Decision>,
    pub warnings: Vec<UserNotice>,
    pub variants: Vec<Variant>,        // ordered alternatives
    pub validation: ValidationReport,
}
pub struct Decision {
    pub key_path: String,              // "Booter/Quirks/SetupVirtualMap"
    pub value: PlistValue,
    pub rule_id: &'static str,         // "BQ-08"
    pub confidence: Confidence,        // Verified, ReferenceOnly, Uncertain, Policy
    pub plain_reason: String,          // one short sentence for the UI
}
```

### 2.2 Value encoding

| Item | Rule | Tag |
| --- | --- | --- |
| Hex written in this spec | Bytes in plist order. `07009B3E` means `07 00 9B 3E` | - |
| DeviceProperties and NVRAM values | `Data`, `String`, `Integer` or `Boolean`. Integer becomes 32-bit little endian, string gets a trailing NUL, boolean becomes one byte | VERIFIED (OCC) |
| Our choice for device properties | Always `Data`, except `disable-gpu` (Boolean) and `model` / `IOName` (String) | POLICY |
| PCI `device-id` | Always **4 bytes** little endian: `0x67FF` becomes `FF670000` | VERIFIED (DOR examples) |
| Keys starting with `#` | Treated as comments by OpenCore. We never emit them | VERIFIED (OCC) |
| All other keys | Written explicitly, even when equal to the default | VERIFIED (OCC asks for this) |

Never build a byte value by asking "does this string look like hex". The reference does so, and a GPU name made only of hex letters would become bytes. Use typed values from the start.

### 2.3 Boundaries with other specs

| Section | Owner of the content | We do |
| --- | --- | --- |
| `ACPI.Add/Delete/Patch` | ACPI spec | Insert and check that files exist |
| `Kernel.Add` | Kext spec | Insert, check order and files |
| `Kernel.Block` | Kext spec requests | Convert to entries |
| `PlatformInfo.Generic` identity | SMBIOS spec | Insert and check format |
| `Kernel.Patch` | **This spec** | |
| Everything else | **This spec** | |

### 2.4 Points to settle with the other specs

Drafts 02, 03, 04 and 06 were checked for overlaps only, not reviewed in full.

| Topic | Other draft | Here | Proposed owner |
| --- | --- | --- | --- |
| Shared types | Each draft defines its own `CpuInfo`, `GpuInfo`, Darwin and target types | 2.1 | One shared hardware crate. The names in 2.1 show the facts needed, not final names |
| `revpatch` | 04 asks for `sbvmm` plus `cpuname` from macOS 14 | `auto,sbvmm`, because `auto` already includes the CPU name patch and more (3.12.4) | Config |
| Audio layout scoring | 04 has a similar method with other weights | 3.5.1 | One implementation. The kext spec owns the table and score; config writes the result |
| `ForceAquantiaEthernet` | 04 says it needs AppleVTD | KQ-10 pairs it with patches that work without VT-d. Aquantia is out of version 1 | Config, later |
| Unsupported Mac model | 03 always picks a supported model | The board ID patch (3.6.4) is then not used in version 1 | SMBIOS |
| SecureBootModel | 03 asks config to decide | 3.10.1 | Config |

---

## 3. Rules and algorithms

Run the steps in this order. Later steps read earlier results.

1. Pre-checks (3.1)
2. Load the base for the exact OpenCore version and clear sample data (3.2)
3. Insert ACPI and kext results
4. DeviceProperties (3.3 to 3.5)
5. Booter (3.6)
6. Kernel (3.7 to 3.9)
7. Misc (3.10)
8. UEFI (3.11)
9. NVRAM: boot arguments, SIP, RestrictEvents (3.12)
10. PlatformInfo (3.13)
11. Apply the selected variant, if any (3.14)
12. Validate (3.15), then write atomically

### 3.1 Pre-checks

Stop with a user message (section 5) when any of these is true:

| ID | Condition |
| --- | --- |
| PC-01 | `firmware.mode == Legacy`. Version 1 supports UEFI only |
| PC-02 | No usable GPU for the target macOS |
| PC-03 | The target needs root patching (OCLP) to get graphics |
| PC-04 | CPU generation is unknown |
| PC-05 | `opencore.version` has no matching schema in the app |
| PC-06 | SMBIOS identity is missing or still holds sample values |
| PC-07 | A GPU must be disabled but it has no PCI path and no ACPI method. The reference silently skips it, which can leave a black screen |
| PC-08 | AMD CPU and `physical_cores` is 0 or above 255 |

### 3.2 Base configuration

- Model the 1.0.8 schema as Rust structs. The default values are the values in that release's `Docs/Sample.plist` (BSD 3-Clause).
- Emit every schema key. Do not take keys from the `master` sample: it already has `DeviceColors`, `SimpleTextInputEx` and `background-color`, which are not in the 1.0.8 sample. VERIFIED (both samples compared).
- Never fetch "latest" sample at run time.

The sample is for reading, not booting. Clear these first, or sample entries reach the user:

| Clear to empty | Why |
| --- | --- |
| `ACPI.Add`, `ACPI.Delete`, `ACPI.Patch` | Filled by the ACPI spec |
| `Booter.MmioWhitelist`, `Booter.Patch` | Sample entries |
| `DeviceProperties.Add`, `DeviceProperties.Delete` | The sample sets `layout-id` on `PciRoot(0x0)/Pci(0x1b,0x0)` |
| `Kernel.Add`, `Kernel.Block`, `Kernel.Force`, `Kernel.Patch` | Sample entries |
| `Misc.BlessOverride`, `Misc.Entries`, `Misc.Tools` | Sample entries |
| `NVRAM.Add`, `NVRAM.Delete`, `NVRAM.LegacySchema` | Rebuilt in 3.12. LegacySchema is only for emulated NVRAM |
| `UEFI.Drivers`, `UEFI.ReservedMemory`, `UEFI.Unload` | Sample entries |
| Four root `#WARNING` keys | Sample text |

`ACPI.Quirks` stays at sample defaults (all false except `ResetLogoStatus = true`). VERIFIED (DOR: leave ACPI quirks alone).

### 3.3 DeviceProperties: roles

Work out each GPU's role before choosing values.

```
igpu_role =
  Unused    if no usable Intel iGPU
  Display   if platform is Laptop
  Display   if any monitor is attached to the iGPU
  Display   if there is no usable discrete GPU
  Headless  otherwise (a usable discrete GPU drives the screens)
```

- The third line matters. The reference picks a headless ID whenever it sees no monitor on the iGPU, including when monitor data is missing and the iGPU is the only GPU. That gives a black screen.
- Use `Headless` only if the chosen Mac model expects an iGPU. With `iMacPro1,1` or `MacPro7,1`, treat the iGPU as `Unused`. VERIFIED in principle (DOR smbios-support: those two let the discrete GPU do all work).
- An unsupported Intel iGPU (Rocket Lake, Alder Lake, Raptor Lake, Tiger Lake and newer) gets `disable-gpu = true` when a usable discrete GPU exists. Without one, stop with PC-02.
- Default iGPU path if none is reported: `PciRoot(0x0)/Pci(0x2,0x0)`. VERIFIED (DOR).

Conditions used below:

- `HIRES` = built-in display at least 1600 wide and 900 high.
- `UHD` = any display at least 3840 wide and 2160 high. Compare width and height separately. The reference compares pairs in order, so it accepts any width above 3840 whatever the height.
- `MEM(both)` = add `framebuffer-stolenmem = 00003001` and `framebuffer-fbmem = 00009000`. `MEM(stolen)` = the first only. Skip both when `UHD` is true (REFERENCE-ONLY) or when `dvmt_prealloc_mb >= 64` is known. VERIFIED as a workaround for low DVMT (DOR); always adding it when DVMT is unknown is REFERENCE-ONLY.
- Whenever any `framebuffer-*` key is set, also set `framebuffer-patch-enable = 01000000`. VERIFIED (DOR). The reference also adds it when only other keys such as `AAPL,snb-platform-id` are present, which does no useful work.
- Headless entries get the platform ID only, no framebuffer patches. VERIFIED (DOR).

### 3.4 DeviceProperties: Intel iGPU table

`AAPL,ig-platform-id` unless stated. "Spoof" is `device-id`.

| ID | Generation (device IDs) | Role | Platform ID | Spoof and extra | Tag |
| --- | --- | --- | --- | --- | --- |
| IG-01 | Haswell `04xx`,`0Axx`,`0Cxx`,`0Dxx` | Desktop display | `0300220D` | MEM(both); spoof `12040000` unless `0412`, `0D22`, `0D26`, `0A26`, `0A2E` | VERIFIED (DOR, WEG) |
| IG-02 | Haswell | Desktop headless | `04001204` | same spoof rule | VERIFIED (DOR, WEG) |
| IG-03 | Haswell, HD 5000/5100/5200 (`0A2x`,`0D2x`) | Laptop | `0500260A` | `framebuffer-cursormem = 00009000` | VERIFIED (DOR) |
| IG-04 | Haswell, HD 4200/4400/4600 | Laptop | `0600260A` | spoof `12040000`; cursormem as above | VERIFIED (DOR, WEG) |
| IG-05 | Haswell | MiniPc | `0300220D` | spoof as IG-01; cursormem as above | VERIFIED (DOR) |
| IG-06 | Broadwell `16xx` | Desktop | `07002216` | MEM(both) | VERIFIED (DOR) |
| IG-07 | Broadwell | Laptop | `06002616` | HD 5600 (`1612`): spoof `26160000`; MEM(both) | VERIFIED (DOR). WEG lists `1612` as native, so the spoof may not be needed |
| IG-08 | Broadwell | MiniPc | `02001616` | MEM(both) | VERIFIED (DOR) |
| IG-09 | Skylake `19xx`, macOS 12 or older | Desktop display | `00001219` | MEM(both); P530 (`191D`): spoof `1B190000` | VERIFIED (DOR, WEG) |
| IG-10 | Skylake, macOS 12 or older | Desktop headless | `01001219` | | VERIFIED (DOR, WEG) |
| IG-11 | Skylake, macOS 12 or older | Laptop | `00001619`; HD 510 (`1902`,`1906`,`190B`) `00001B19` | HD 510: spoof `02190000`; MEM(both) | VERIFIED (DOR) |
| IG-12 | Skylake, macOS 12 or older | MiniPc | HD 515 `00001E19`; HD 520/530 `02001619`; HD 540/550 `02002619`; HD 580 `05003B19` | MEM(both) | VERIFIED (DOR) |
| IG-13 | Skylake, macOS 13 or newer | Desktop | `00001259` or headless `03001259` | spoof as Kaby Lake: `12590000` | Need for the spoof VERIFIED (DOR, WEG). Exact IDs UNCERTAIN: the reference uses `16590000` |
| IG-14 | Skylake, macOS 13 or newer | Laptop | `00001B59` | spoof `1B590000` for HD 530, `16590000` for the rest; MEM(both) | Same status as IG-13. `AAPL,GfxYTile = 01000000` if there is display corruption (WEG) |
| IG-15 | Kaby Lake `59xx` | Desktop display | `00001259` | MEM(stolen) | VERIFIED (DOR, WEG) |
| IG-16 | Kaby Lake | Desktop headless | `03001259` | | VERIFIED (DOR, WEG) |
| IG-17 | Kaby Lake HD 6xx | Laptop | `00001B59` | MEM(both) | VERIFIED (DOR, WEG) |
| IG-18 | Kaby Lake-R UHD 620 (`5917`) | Laptop | `0000C087` | spoof `16590000`; MEM(both) | VERIFIED (DOR; spoof also WEG). The reference uses `00001659`: keep it as the first variant |
| IG-19 | Amber Lake UHD 617 (`87C0`) | Laptop | `0000C087` | MEM(both) | VERIFIED (DOR) |
| IG-20 | Kaby Lake | MiniPc | HD 615 `00001E59`; HD/UHD 620 `00001659`; HD 630 `00001B59`; HD 640/650 `02002659` | UHD 620 spoof `16590000`; MEM(both) | VERIFIED (DOR). The reference gives HD 620 mini PCs `00001E59` |
| IG-21 | Coffee Lake `3Exx` | Desktop display | `07009B3E` | spoof `9B3E0000` only if not `3E9B 3EA5 3EA6 3E92 3E91 3E98`; MEM(stolen) | VERIFIED (DOR, WEG). DOR also reports many black screens with it from 10.15.5 on and suggests `00009B3E`. The reference uses `00009B3E` first from 10.15.5. See V-04 and Q-05 |
| IG-22 | Coffee Lake | Desktop headless | `0300913E` | | VERIFIED (DOR, WEG) |
| IG-23 | Comet Lake `9Bxx` | Desktop display | `07009B3E` | spoof `9B3E0000` only if not `9BC8 9BC5 9BC4`; MEM(stolen) | VERIFIED (DOR, WEG). Same note as IG-21 |
| IG-24 | Comet Lake | Desktop headless | `0300C89B` | | VERIFIED (DOR, WEG) |
| IG-25 | Coffee/Comet UHD 630 | Laptop | `0900A53E` | spoof `9B3E0000` if not a native ID; MEM(both) | VERIFIED (DOR, WEG) |
| IG-26 | Whiskey Lake UHD 620 (`3EA0`,`3EA9`) and Comet Lake-U (`9B21`,`9B41`,`9BAA`,`9BAC`,`9BCA`,`9BCC`) | Laptop | `00009B3E` | spoof `9B3E0000`; MEM(both) | VERIFIED (DOR, both laptop pages: "UHD 620" needs this ID and this spoof). That every listed Comet Lake-U ID counts as UHD 620 is UNCERTAIN: the reference uses `0900A53E` for them. WEG suggests spoof `A53E0000` for Whiskey Lake |
| IG-27 | Coffee/Comet UHD 620/630 | MiniPc | `07009B3E` | MEM(stolen) | VERIFIED (DOR) |
| IG-28 | Coffee Lake UHD 655 (`3EA5`,`3EA8`) | MiniPc | `0000A53E` | MEM(stolen) | VERIFIED (DOR) |
| IG-29 | Ice Lake `8Axx` | Laptop | `0000528A` | spoof `528A0000` if not `8A70 8A71 8A51 8A5C 8A5D 8A52 8A53 8A5A 8A5B`; MEM(both); plus the four keys below | Platform ID VERIFIED (DOR, WEG default). The reference uses `0200518A` |

Ice Lake extra keys, each `01000000`: `enable-dbuf-early-optimizer`, `enable-dvmt-calc-fix`, `enable-cdclk-frequency-fix`, `enable-backlight-registers-fix`. The fixes exist and target Ice Lake: VERIFIED (WEG). Enabling them by default: REFERENCE-ONLY.

Other iGPU properties:

| ID | Rule | Tag |
| --- | --- | --- |
| IG-30 | Laptop with Kaby, Coffee or Comet Lake iGPU: macOS 13.4 or newer (Darwin 22.5) set `enable-backlight-registers-alternative-fix = 01000000`; older set `enable-backlight-registers-fix = 01000000`. Never both | Meaning and cut-off VERIFIED (WEG). On by default: REFERENCE-ONLY |
| IG-31 | Laptop and `UHD`: `enable-max-pixel-clock-override = 01000000` | Meaning VERIFIED (WEG). Default REFERENCE-ONLY |
| IG-32 | Kaby Lake laptop connector patches (`framebuffer-con1-*`, `con2-*`) are **off** by default | VERIFIED (DOR: only for lock-ups when a display is plugged in). The reference applies one set to every HD 6xx laptop |
| IG-34 | Kaby Lake ID outside `5912 5916 591B 591C 591E 5926 5927 5923 87C0`: spoof `16590000`, except in IG-18 where it is already set | REFERENCE-ONLY. HD 610 (`5902`, `5906`) is UNCERTAIN: treat as unusable in version 1 |
| IG-33 | VGA as the only connection on Haswell or older | Warn: analogue VGA is not supported. VERIFIED for Sandy/Ivy laptops (DOR), UNCERTAIN for Haswell |

**Sandy and Ivy Bridge** (macOS 10.13 to 10.15 or OCLP, so not in version 1):

| Case | Values | Tag |
| --- | --- | --- |
| Sandy desktop display / headless | `AAPL,snb-platform-id` `10000300` + spoof `26010000` / `00000500` + spoof `02010000` | VERIFIED (DOR) |
| Sandy laptop | `00000100`; `HIRES` adds `AAPL00,DualLink = 01000000` | VERIFIED (DOR) |
| Sandy MiniPc | `10000300` | VERIFIED (DOR) |
| Ivy desktop display / headless | `0A006601` / `07006201` | VERIFIED (DOR) |
| Ivy laptop | `03006601`; `HIRES` uses `04006601` plus the port patch set at reference lines 107-112 | VERIFIED (DOR) |
| Ivy MiniPc | `0B006601` | VERIFIED (DOR) |
| Mixed IMEI | Sandy CPU + IMEI `8086:1E3A`: IMEI `device-id = 3A1C0000`. Ivy CPU + IMEI `8086:1C3A`: `3A1E0000`. Path `PciRoot(0x0)/Pci(0x16,0x0)` | VERIFIED (DOR) |

### 3.5 DeviceProperties: other devices

| ID | Rule | Tag |
| --- | --- | --- |
| DP-01 | GPU marked for disabling and not handled by ACPI: `disable-gpu = true` (Boolean) on its path. Needs WhateverGreen | VERIFIED (DOR, WEG). Dortania notes CSM must be off |
| DP-02 | AMD GPU found in `SpoofGPUIDs`: `device-id` = mapped ID as 4 bytes, `model` = real GPU name (String) | Mechanism VERIFIED (WEG). Table REFERENCE-ONLY. The reference writes only 2 bytes: do not copy that |
| DP-03 | Network device with no ACPI path: `built-in = 01` | REFERENCE-ONLY |
| DP-04 | Storage controller with no ACPI path: `built-in = 01` | REFERENCE-ONLY |
| DP-05 | Broadcom BCM57xx in `BroadcomBCM57XXIDs` except its last 5 rows: `IOName = pci14e4,16b4`, `device-id = B4160000` | REFERENCE-ONLY |
| DP-06 | Atheros `168C:002B` or `168C:002E`: `IOName = pci168c,2a`, `device-id = 2A000000` | REFERENCE-ONLY. Later |
| DP-07 | First 18 rows of `BroadcomWiFiIDs`: `IOName = pci14e4,43a0` | REFERENCE-ONLY. Later |
| DP-08 | Aquantia `1D6A:00B1` or `1D6A:80B1`: the reference sets `IOName = 1D6A-91B1` | UNCERTAIN. This is not the usual `pciVVVV,DDDD` form. Do not ship without testing |
| DP-09 | Intel I225-V (`8086:15F3`), macOS 10.15 to 11.3 only: `device-id = F2150000` | VERIFIED (DOR). Not needed for our targets |
| DP-10 | Audio `layout-id` | Section 3.5.1 |

If two rules write the same key on the same path with different values, fail the build (internal error). Do not let the last one win.

#### 3.5.1 Audio layout choice

```rust
pub struct LayoutRow { pub codec: PciId, pub id: u16, pub comment: String, pub author: Option<String> }
```

1. Skip if AppleALC is not in the kext plan.
2. **macOS 26:** Apple removed `AppleHDA.kext`, so AppleALC cannot give analogue sound. VERIFIED (DOR tahoe). Set nothing and show N-07, unless the kext spec supplies an approved replacement. HDMI, DisplayPort and USB sound still work.
3. Pick the codec whose vendor and device ID are in the layout table. Prefer the one with speaker or headphone endpoints. Ignore HDMI codecs.
4. If AppleALC lists revisions and the known revision is not among them, continue but add a warning.
5. Score every layout, highest first:

   | Points | Match |
   | --- | --- |
   | +100 | Comment contains the exact board or laptop model (tokens normalised: lower case, no spaces, `-`, `_`) |
   | +40 | Comment names the same product family (for example "TUF B550M") |
   | +15 | Comment names the same vendor |
   | +10 | Comment names the same chipset |
   | +10 | Author in Mirone, InsanelyDeepak, Toleda, DalianSky (the reference's preferred list) |
   | -30 | Comment names a different platform type, such as a laptop layout on a desktop |

6. Break ties with the **lowest ID**. The result must be repeatable. The reference picks its suggested default at random (the user may type another ID), so two runs on one PC can differ.
7. Return the top layout and the next four as variants. Scoring is POLICY.
8. If the controller PCI path is known, write `layout-id` as 4-byte little-endian Data on that path. Otherwise add boot argument `alcid=<id>`. **Never set both**: `alcid` overrides the property. VERIFIED (DOP).
9. Layout ID 0 is valid (`1102:0011` has one). Test with `Option`, not "is non-zero". The reference would drop it.

While the user is testing sound, the app changes this one value and rebuilds. Dortania also recommends one ID at a time. VERIFIED (DOP).

### 3.6 Booter

`class` values are defined in 4.1.

#### 3.6.1 Quirks

| ID | Key | Value | Tag |
| --- | --- | --- | --- |
| BQ-01 | `AvoidRuntimeDefrag` | true (UEFI) | VERIFIED (DOR, OCC) |
| BQ-02 | `DevirtualiseMmio` | true for `Intel300` desktop, `Intel300` laptop with 9th gen or newer CPU, `Intel400`, `IceLake`, `IntelHedtModern`, `Trx40`; also `Intel500`, `Intel600`, `Intel700` desktop; also whenever the MMIO whitelist is not empty. Otherwise false | VERIFIED (DOR) for the first group. REFERENCE-ONLY for 500 to 700 series. Whitelist link VERIFIED (OCV) |
| BQ-03 | `EnableSafeModeSlide` | true (UEFI) | VERIFIED (DOR). Requires BQ-07 (OCV) |
| BQ-04 | `EnableWriteUnprotector` | true for `IntelOld`, `IntelHedtOld`; false for all others | VERIFIED (DOR) |
| BQ-05 | `RebuildAppleMemoryMap` | Opposite of BQ-04 | VERIFIED (DOR) |
| BQ-06 | `FixupAppleEfiImages` | true always | VERIFIED (OCC, Sample). Needed on strict firmware when SecureBootModel is Disabled |
| BQ-07 | `ProvideCustomSlide` | true (UEFI) | VERIFIED (DOR) |
| BQ-08 | `SetupVirtualMap` | See 3.6.2 | |
| BQ-09 | `SyncRuntimePermissions` | false for `IntelOld`, `IntelHedtOld`; true for all others | VERIFIED (DOR) up to Comet Lake and Zen. REFERENCE-ONLY for newer Intel |
| BQ-10 | `ProtectUefiServices` | true for Z390; `Intel300` with 9th gen or newer CPU; `Intel400`, `IceLake`, `Intel500`, `Intel600`, `Intel700`. Otherwise false | VERIFIED (DOR) for Z390, 9th gen laptop, Comet and Ice Lake. REFERENCE-ONLY for the rest |
| BQ-11 | `ProtectMemoryRegions` | true for Google Chromebooks (board vendor or `ChromebookIDs`) | VERIFIED for Ice Lake Chromebooks (DOR). REFERENCE-ONLY for others |
| BQ-12 | `ResizeAppleGpuBars` | 0 if Resizable BAR is on, else -1. If unknown on a board made after 2020, use -1 and ask the user to turn the setting off | VERIFIED (DOR, OCC): only 0 and -1 are supported |
| BQ-13 | All others | Sample defaults, all false or 0 | VERIFIED (DOR) |

**BQ-04/05 for Coffee Lake (300 series) differs from the reference.** The reference keeps `EnableWriteUnprotector = true` and `RebuildAppleMemoryMap = false` on 300-series boards. Dortania says the opposite for both desktop and laptop Coffee Lake. We follow Dortania and offer the reverse pair as variant V-01, which Dortania documents for firmware without memory attribute table support.

#### 3.6.2 SetupVirtualMap

| Class | Value | Tag |
| --- | --- | --- |
| `IntelOld`, `IntelHedtOld`, `Intel300` | true | VERIFIED (DOR) |
| `Intel400` desktop | **false** | VERIFIED (DOR Comet Lake). The reference sets true |
| `Intel400` laptop | true | VERIFIED (DOR Coffee Lake Plus and Comet Lake laptop) |
| `IceLake` | **false** | VERIFIED (DOR). The reference sets true |
| `Intel500`, `Intel600`, `Intel700` desktop | true | UNCERTAIN. No Dortania page. Value is from the reference |
| `IntelHedtModern` | true, but false on ASUS | VERIFIED (DOR: ASUS firmware 3006 and later will not boot with it on). The reference sets false for all |
| `Amd300` | true | VERIFIED (DOR) |
| `Amd400` | false | UNCERTAIN. DOR: firmware from late 2020 on may need false. Value is from the reference |
| `Amd500`, `Trx40` | false | VERIFIED (DOR) |
| `Amd600`, `Amd800` | false | REFERENCE-ONLY |

Variant V-02 flips this value.

#### 3.6.3 MMIO whitelist

| ID | Condition | Entry | Tag |
| --- | --- | --- | --- |
| BM-01 | Ice Lake chipset | Address 4284481536 (`0xFF600000`), enabled | REFERENCE-ONLY. Dortania says no whitelist is needed. Keep it: it only exempts one region |
| BM-02 | `Amd600` or `Amd800` | Address 4244635648 (`0xFD000000`), enabled | REFERENCE-ONLY |
| BM-03 | `Trx40` | Cannot be known in advance. Must be read from a debug boot log | VERIFIED (DOR kaslr-fix). The files turn DevirtualiseMmio on with an empty list, which is risky. So the person is told before the choice of macOS (`compat.release.boardMayStop`), and V-10 turns it off |

#### 3.6.4 Booter patch: unsupported Mac model

If the target is outside the chosen Mac model's native range, add the board ID skip patch: `Arch x86_64`, `Identifier Apple`, `Count 0`, `Limit 0`, `Skip 0`, empty masks, `Find` = the text `PlatformSupport.plist` as 21 pairs of (`00`, ASCII byte), `Replace` = 21 pairs of (`00`, `2E`). Both are 42 bytes. REFERENCE-ONLY.

The SMBIOS spec should avoid this by choosing a supported model. When the patch is used, 3.12.4 adds `sbvmm`.

### 3.7 Kernel: Emulate

`Cpuid1Mask` is `FFFFFFFF` + 12 zero bytes whenever `Cpuid1Data` is set. Otherwise both are empty. Take the first matching row.

| ID | CPU | `Cpuid1Data` (first 4 bytes, then 12 zero bytes) | Tag |
| --- | --- | --- | --- |
| CE-01 | AMD | empty | VERIFIED (DOR) |
| CE-02 | Haswell-E | `C3060300` | VERIFIED (OCC, DOR) |
| CE-03 | Broadwell-E | `D4060300` | VERIFIED (OCC, DOR) |
| CE-04 | Comet Lake U62, CPUID family 6 **model 166 (0xA6)** | `EC060800` | VERIFIED (OCC, DOR). **Missing from the reference.** Read the model from CPUID, not the product name |
| CE-05 | Rocket Lake, Alder Lake | `55060A00` | VERIFIED (OCC) |
| CE-06 | Raptor Lake | `55060A00` | REFERENCE-ONLY |
| CE-07 | Meteor, Lunar, Arrow Lake, Lakefield | `55060A00` | REFERENCE-ONLY. Later |
| CE-08 | Tiger Lake | `E5060700` | REFERENCE-ONLY. Later |
| CE-09 | Comet Lake on macOS 10.14 or older | `EB060800` | REFERENCE-ONLY. Out of scope |
| CE-10 | Pentium and Celeron, Haswell or newer | `A9060300` plus DummyPowerManagement | UNCERTAIN. OCC says macOS does not support these properly. Not in version 1 |
| CE-11 | All others, including Skylake-X | empty | VERIFIED (DOR) |

`DummyPowerManagement`: true for AMD, VERIFIED (DOR). True with CE-10, REFERENCE-ONLY. Otherwise false. `MinKernel` and `MaxKernel` stay empty.

### 3.8 Kernel: Quirks

| ID | Key | Value | Tag |
| --- | --- | --- | --- |
| KQ-01 | `AppleCpuPmCfgLock` | true for Ivy Bridge and older Intel, else false | VERIFIED (DOR) |
| KQ-02 | `AppleXcpmCfgLock` | true for Haswell and newer Intel, else false. OCC says to avoid it when the firmware can unlock the register, so false is allowed once the user confirms CFG Lock is off | VERIFIED (DOR, OCC) |
| KQ-03 | `AppleXcpmExtraMsrs` | true for Haswell-E and Broadwell-E. False for Skylake-X and Cascade Lake-X | VERIFIED (DOR) for the first two. The Skylake-X guide does not ask for it, while OCC mentions Skylake-SP and the reference sets true: UNCERTAIN |
| KQ-04 | `AppleXcpmForceBoost` | **false always** | VERIFIED (OCC): strongly discouraged because it holds the maximum multiplier all the time. The reference sets true on Arrow Lake |
| KQ-05 | `CustomSMBIOSGuid` | true, with `UpdateSMBIOSMode = Custom` | The pair is VERIFIED (OCC, OCV). See 3.13 |
| KQ-06 | `DisableIoMapper` | true for Intel, false for AMD | VERIFIED (DOR). See KQ-10 |
| KQ-07 | `DisableLinkeditJettison` | true | VERIFIED (DOR, OCV requires it with Lilu) |
| KQ-08 | `DisableRtcChecksum` | true for ASUS and HP | REFERENCE-ONLY. DOR says enable only if the firmware resets after reboot |
| KQ-09 | `LapicKernelPanic` | true for HP | VERIFIED (DOR) |
| KQ-10 | `ForceAquantiaEthernet` | true if an Aquantia card is present | VERIFIED (OCC). OCC also says VT-d must be on and `DisableIoMapper` false, unless the CaseySJ patches (KP-10) are used, which are made to work without VT-d (AQT). Always pair the quirk with those patches |
| KQ-11 | `PanicNoKextDump`, `PowerTimeoutKernelPanic` | true | VERIFIED (DOR) |
| KQ-12 | `ProvideCurrentCpuInfo` | true for AMD; true for Intel Alder Lake and Raptor Lake | VERIFIED (DOR, AMD; OCC for Alder Lake). Raptor Lake REFERENCE-ONLY. **AMD will not boot without it** |
| KQ-13 | `XhciPortLimit` | false | VERIFIED (DOR: unreliable from 11.3 on; OCC: avoid). USB spec must supply a port map |
| KQ-14 | `SetApfsTrimTimeout` | -1 | VERIFIED (DOR, Sample) |
| KQ-15 | All others | Sample defaults | VERIFIED (DOR) |

`Kernel.Scheme` stays at sample defaults (`FuzzyMatch true`, `KernelArch Auto`, `KernelCache Auto`, `CustomKernel false`). DOR text shows `x86_64` for the architecture; `Auto` is the shipped default and is correct for macOS 10.8 and newer.

`Kernel.Force` is empty. VERIFIED (DOR).

`Kernel.Block`: only entries requested by the kext spec. For reference: block `com.apple.iokit.IOSkywalkFamily`, strategy `Exclude`, `MinKernel 23.0.0`, **only** when the replacement IOSkywalkFamily kext is injected. OCC warns that Exclude is risky without a replacement, so add a check for that pair (CK-12).

### 3.9 Kernel: Patch

Store patches as our own data files, one per source, pinned by commit and SHA-256. Give each patch a stable `id` and `role`. **Do not select patches by searching their comment text**, as the reference does: an upstream rewording would silently leave the core count at zero and the PC would not start.

#### 3.9.1 AMD

| ID | Rule | Tag |
| --- | --- | --- |
| KP-01 | AMD CPU: include the full AMD Vanilla patch set (25 patches in the version read) | VERIFIED (AMD, DOR) |
| KP-02 | Four `cpuid_cores_per_package` patches: replace byte index 1 of `Replace` with the **physical** core count. Results for 6 cores: `B80600000000`, `BA0600000000`, `BA0600000090`, `BA06000000` | VERIFIED (AMD, DOR) |
| KP-03 | Check that exactly four such patches exist and that byte 1 was `00` before the change. Otherwise fail | POLICY |
| KP-04 | PAT patches: keep the algrey versions on and the Shaneee versions off, the upstream default | VERIFIED (AMD): the default works with all GPUs. Shaneee is faster on AMD GPUs but may break HDMI/DP sound and can stop NVIDIA cards booting. The reference switches to Shaneee for AMD-only GPUs |
| KP-05 | Never enable both PAT families for the same kernel range | VERIFIED (AMD) |
| KP-06 | `TRX40`: PAT patches are not required | VERIFIED (AMD). Out of scope |
| KP-07 | `IOPCIIsHotplugPort` patch: on for `Amd600`, `Amd800`, TRX50, WRX90, Zen 4 or newer CPUs, or when an AMD USB4 host controller is found | VERIFIED (AMD) for boards with onboard Thunderbolt or USB4. The wider rule is REFERENCE-ONLY |
| KP-08 | macOS 26 on AMD | UNCERTAIN. Upstream patches claim support to 25.99.99, but the laobamac fork used by the reference has different patches for `probeBusGated` from 26.0 and for `thread_invoke` from 26.4. Do not offer macOS 26 on AMD until tested |

**Licence problem:** no licence file was found in the AMD_Vanilla repository, and the GitHub API reports none. Do not bundle the file until the authors agree. Fetch the pinned commit at build time and check its hash (section 10).

#### 3.9.2 Others

| ID | Rule | Tag |
| --- | --- | --- |
| KP-10 | Aquantia card and Darwin **21.4.0** or newer (macOS 12.3): add the CaseySJ set and enable **Set 1 only** (the 9 patches with a non-empty `Base`). Never enable both sets | VERIFIED (AQT). The reference does not check the minimum version. Same licence check needed |
| KP-11 | Broadcom BCM577xx with the Catalina driver kext: one patch, `MinKernel 20.0.0`, `Find E8CA9EFFFF66898300050000`, `Replace B8B416000066898300050000`, `Count 1`, identifier `com.apple.iokit.CatalinaBCM5701Ethernet` | REFERENCE-ONLY. Later |
| KP-12 | Hyper-threading patches with CpuTopologyRebuild | REFERENCE-ONLY. Later. The kext spec must not select that kext in version 1 |
| KP-13 | Remove non-monotonic time panic on Intel with ForgedInvariant | REFERENCE-ONLY. Later |

The reference stretches `MaxKernel` when a macOS is marked beta. Do not do this: applying a kernel patch to a kernel it was not made for is unsafe.

### 3.10 Misc

| Key | Install profile | Daily profile | Tag |
| --- | --- | --- | --- |
| `Boot.PickerMode` | `External` | `External` | VERIFIED (OCV needs this with OpenCanopy). Falls back to the text menu if the driver is missing (OCC) |
| `Boot.PickerVariant` | `Blackosx\BsxM1` with `PickerMode` `External`; `Auto` with the text menu | the same | Theme's own file names |
| `Boot.ShowPicker` | true | true | Sample |
| `Boot.Timeout` | 5 | 5 | Sample. See Q-08 |
| `Boot.HideAuxiliary` | **false** | true | VERIFIED (OCC): recovery entries are hidden when true, and Dortania warns you may need to press Space to see the installer. A beginner would think the USB failed. The reference leaves it true |
| `Boot.LauncherOption` | `Disabled` | `Disabled` | Sample. Prevents changes to firmware boot entries from a USB stick |
| `Boot.HibernateMode` | `None` | `None` | Sample |
| `Debug.AppleDebug`, `Debug.ApplePanic` | true | false | VERIFIED (DOR recommends true) |
| `Debug.DisableWatchDog` | true | true | VERIFIED (DOR) |
| `Debug.Target` | 67 (enable + screen + file), with OpenCore's DEBUG build. 3 if the person switches start logs off | 3 | VERIFIED (DOR, OCC) |
| `Debug.DisplayLevel` | 2147483650 | same | VERIFIED (DOR) |
| `Security.AllowSetDefault` | true | true | VERIFIED (DOR) |
| `Security.BlacklistAppleUpdate` | true | true | VERIFIED (DOR) |
| `Security.DmgLoading` | `Signed` | `Signed` | VERIFIED (DOR, OCC) |
| `Security.ScanPolicy` | 0 | 0 | VERIFIED (DOR): the default hides USB installers |
| `Security.Vault` | `Optional` | `Optional` | VERIFIED (DOR): `Secure` will not boot without signing |
| `Security.SecureBootModel` | 3.10.1 | 3.10.1 | |
| `Security.ApECID` | 0 | 0 | VERIFIED (DOR) |
| `Tools`, `Entries`, `BlessOverride` | empty | empty | |

**File logging only on USB.** OCC warns that some firmware has faulty FAT support that can corrupt a file system when written to during boot. An internal EFI partition usually also holds the Windows boot files. So `Target` bit 6 and `ApplePanic` are allowed only in the Install profile. Bit 7 (0x80, fast logging) is never set: OCC says it can make the EFI partition unusable. The app must switch to the Daily profile before copying to an internal disk.

#### 3.10.1 SecureBootModel

| Condition (first match) | Value | Tag |
| --- | --- | --- |
| Root patches planned (OCLP) | `Disabled` | VERIFIED (DOR ventura) |
| macOS 14, 15, 26 | `Disabled` | VERIFIED (DOR security and tahoe: from 14.4 needed for updates). 14.0 to 14.3 would allow `Default`, but we always install the newest 14.x |
| macOS 11, 12, 13 | `Default` | VERIFIED (DOR). On macOS 12+ a Mac model with a T2 chip **must** use `Default` to get updates |
| macOS 10.13 to 10.15 | `Disabled` | VERIFIED (DOR): `Default` can block these for models without T2 |

### 3.11 UEFI

#### 3.11.1 Drivers, in this order

| Driver | When | Tag |
| --- | --- | --- |
| `OpenRuntime.efi` | Always. `LoadEarly = false` | VERIFIED (OCV). True is only valid with emulated NVRAM |
| `HfsPlus.efi` | Always (Ivy Bridge and newer). `HfsPlusLegacy.efi` for Sandy Bridge and older | VERIFIED (OCC: older CPUs lack RDRAND) |
| `OpenCanopy.efi` | `PickerMode = External` | VERIFIED (OCV) |
| `ResetNvramEntry.efi` | Except on **Lenovo laptops**. `Arguments = --preserve-boot` | See below |

Each entry: `Enabled true`, `Comment ""`, `LoadEarly false`, `HideVerbose false`, `Arguments ""` unless stated.

**NVRAM reset can brick some Lenovo laptops.** OCC says a firmware bug makes some of them unbootable after an NVRAM reset. The reference adds this entry for everyone. We leave it out on Lenovo laptops. On other PCs, `--preserve-boot` keeps the user's other boot entries. VERIFIED (OCC). OCC also says some problems are only fixed by clearing entries, so a full reset is a support-guided step.

`HfsPlus.efi` is proprietary to Apple. `OpenHfsPlus.efi` is the open alternative, about three times slower and without a security audit (OCC). The file spec decides how to supply it.

#### 3.11.2 APFS

| Target | `EnableJumpstart` | `MinDate` / `MinVersion` | Tag |
| --- | --- | --- | --- |
| macOS 11 to 26 | true | 0 / 0 | VERIFIED (OCC): 0 allows Big Sur and newer |
| macOS 10.15 | true | 20200306 / 1412101001000000 | VERIFIED (DOR) |
| macOS 10.14 | true | 20190820 / 945275007000000 | VERIFIED (DOR) |
| macOS 10.13 | true | 20180621 / 748077008000000 | VERIFIED (DOR) |

- Do not use -1. OCC strongly discourages it because it accepts old, vulnerable drivers. The reference always uses -1.
- **macOS 26:** the reference turns `EnableJumpstart` off and loads `apfs_aligned.efi`. This comes from an open bug report about FileVault passwords being rejected at boot (BT2499). Reports are mixed, and a December 2026 comment says it may only affect early builds. UNCERTAIN. Default: leave Jumpstart on. Offer the workaround as V-08. If Jumpstart is off and the driver is missing, no macOS disk appears, so CK-09 checks the pair.

#### 3.11.3 Input, output and quirks

| Key | Value | Tag |
| --- | --- | --- |
| `ConnectDrivers` | true | VERIFIED (OCV with an HFS driver) |
| `Input.KeySupport` | true on UEFI. Must be false with `OpenUsbKbDxe.efi` | VERIFIED (DOR, OCC, OCV) |
| `Output.*`, `Audio.*`, `ProtocolOverrides.*` | Sample defaults | |
| `Quirks.EnableVectorAcceleration` | false on Lenovo, and on Alder Lake and newer Intel; else true | Lenovo VERIFIED (OCC). Alder Lake and newer REFERENCE-ONLY. False only costs a little speed |
| `Quirks.IgnoreInvalidFlexRatio` | true for Broadwell and older Intel, including HEDT | VERIFIED (DOR) |
| `Quirks.ReleaseUsbOwnership` | true on laptops, false on desktops | VERIFIED (DOR). OCC does not advise it unless needed. The reference sets true for all |
| `Quirks.UnblockFsConnect` | true for HP | VERIFIED (DOR) |
| `Quirks.ForceOcWriteFlash` | true for ThinkPad T430/T530/W530 class machines in `ThinkPadTWX30IDs` | VERIFIED (OCC names T430 and T530). Later |
| `Quirks.RequestBootVarRouting` | true | Sample, needs OpenRuntime (OCV) |
| `Quirks.ResizeGpuBars` | -1 | VERIFIED (Sample, OCC: for testing only) |
| Others | Sample defaults | |

### 3.12 NVRAM

OpenCore only sets a variable if it is not already there. To force a value, list the same name under `Delete`. VERIFIED (OCC).

`WriteFlash = true` (VERIFIED, DOR). `LegacyOverwrite = false`.

#### 3.12.1 Variables

GUID `7C436110-AB2A-4BBB-A880-FE41995C9F82`:

| Name | Type | Value | In Delete | Tag |
| --- | --- | --- | --- | --- |
| `boot-args` | String | 3.12.2 | yes | |
| `csr-active-config` | Data, 4 bytes | 3.12.3 | yes | |
| `prev-lang:kbd` | Data | empty | **no** | VERIFIED (DOR): empty shows the language picker once. Not deleted, so the user's choice is kept |
| `run-efi-updater` | String | `No` | no | VERIFIED (DOR) |
| `SystemAudioVolume` | Data | `46` | no | Sample |
| `ForceDisplayRotationInEFI` | Integer | 0 | yes | Sample |
| `bluetoothExternalDongleFailed` | Data | `00` | yes | Only with BlueToolFixup. VERIFIED (BRC) |
| `bluetoothInternalControllerInfo` | Data | 14 zero bytes | yes | Only with BlueToolFixup. VERIFIED (BRC) |

GUID `4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102`: `rtc-blacklist` (empty Data) plus the RestrictEvents values from 3.12.4. List every name under `Delete`.

GUID `4D1EDE05-38C7-4A6A-9CC6-4BCCA8B38C14`: `DefaultBackgroundColor` = `00000000`, listed under `Delete`. This is the 1.0.8 location.

#### 3.12.2 Boot arguments

Build an ordered list, drop duplicates, join with one space. ASCII only. Maximum 1023 bytes, because the kernel buffer is 1024 with its ending NUL. VERIFIED (XNU `BOOT_LINE_LENGTH`). Fail above that, warn above 800.

| ID | Argument | Condition | Tag |
| --- | --- | --- | --- |
| BA-01 | `-v` | Install profile only | VERIFIED (DOR) |
| BA-02 | `debug=0x100`, `keepsyms=1` | Install profile only | VERIFIED (DOR) |
| BA-03 | `agdpmod=pikera` | A Navi GPU is in use **and** WhateverGreen is loaded. Never for Polaris or Vega | VERIFIED (DOR, WEG) |
| BA-04 | `igfxonln=1` | Desktop, Coffee or Comet Lake iGPU in Display role | Remedy VERIFIED (DOR: "may also need"). Default REFERENCE-ONLY |
| BA-05 | `-radcodec` | GPU spoofed by DP-02 | VERIFIED (DOR, WEG) |
| BA-06 | `radpg=15` | AMD `6610`, `682B`, `6837`, `683D`, `683F` | Purpose VERIFIED for Cape Verde (WEG). ID list REFERENCE-ONLY |
| BA-07 | `-raddvi` | AMD `67B0`, `67B1`, `67B8`, `6810`, `6811` | Purpose VERIFIED for 290X and 370 (WEG). ID list REFERENCE-ONLY |
| BA-08 | `alcid=N` | Only when the audio controller path is unknown | VERIFIED (DOP) |
| BA-09 | `npci=0x2000` | Only through V-03 | VERIFIED (DOR): for freezes at PCI start, not a default. The reference adds it to every HEDT PC without Resizable BAR |
| BA-10 | Extra arguments from the kext plan | As listed there with a reason | |

**Never set by default**

| Argument | Why |
| --- | --- |
| `-igfxvesa` | Turns off Intel graphics acceleration. VERIFIED (WEG docs and source). **The reference adds it to every desktop whose iGPU uses HDMI or DVI**, which would make macOS very slow. Do not copy |
| `-noDC9` | The reference adds it for Ice Lake. It was not found in the eleven WhateverGreen source files or the README checked. Probably has no effect. UNCERTAIN |
| `amfi=0x80`, `amfi_get_out_of_my_way=0x1`, `ipc_control_port_options=0` | Weaken macOS security. Only for root patching or experimental NVIDIA drivers |
| `-lilubetaall`, `-wegbeta` | Forces plugins onto untested macOS. The kext spec should block the build instead |
| `-cdfon` | Not implemented for macOS 11 and newer. VERIFIED (WEG) |
| `nvda_drv_vrl=1`, `ngfxcompat=1`, `ngfxgl=1`, `nvfb=1` and related | NVIDIA cases outside version 1 |
| `-wegnoegpu`, `-wegnoigpu` | Use `disable-gpu` on the exact device instead |

#### 3.12.3 SIP (`csr-active-config`)

| Condition | Value | Tag |
| --- | --- | --- |
| Normal case, every macOS | `00000000` (SIP fully on) | VERIFIED (DOR). Kexts loaded by OpenCore do not need SIP off |
| Root patches planned (later) | `030A0000` | REFERENCE-ONLY |

The reference uses `030A0000` for every macOS 11 or newer. In value order that is `0x0A03` and allows untrusted kexts, unrestricted file system changes, unapproved kexts, and an unauthenticated root volume (XNU `csr.h`). The last bit **stops small incremental updates**, so each update becomes a full download. VERIFIED (DOR monterey). It is also a needless security loss for beginners.

Never set bit 4 (`0x10`): it stops updates from appearing. VERIFIED (DOR monterey).

#### 3.12.4 RestrictEvents values

Only if RestrictEvents is in the kext plan.

```
needs_name = CPU is AMD, or is not a "Core" brand CPU, or is Rocket Lake or newer
revpatch   = ["auto"]
if target >= 23.4.0 or board-id skip patch present (target >= 20.4.0): add "sbvmm"
```

| Name | Value | Condition | Tag |
| --- | --- | --- | --- |
| `revpatch` | String, for example `auto,sbvmm` | Only if it differs from `auto` | `sbvmm` for updates on 14.4+ VERIFIED (DOR tahoe). **Keep `auto`**: the kext replaces its default with our value, so writing only `sbvmm` would turn off the CPU name and MacPro7,1 warning patches. VERIFIED (REV source). The reference drops `auto` |
| `revcpu` | Integer 1 | `needs_name` | VERIFIED (REV) |
| `revcpuname` | String, at most **47** ASCII bytes | `needs_name` | VERIFIED (REV source): buffer is 48 with NUL. A longer value is ignored. Remove `(R)`, `(TM)`, repeated spaces, then cut |
| `revblock` | String | Later, only with root patches. Keep `auto` in the list | VERIFIED (REV) |

### 3.13 PlatformInfo

| Key | Value | Tag |
| --- | --- | --- |
| `Automatic` | true | VERIFIED (Sample, DOR) |
| `Generic.SystemProductName`, `SystemSerialNumber`, `MLB`, `SystemUUID`, `ROM` | From the SMBIOS spec | |
| `Generic.ProcessorType` | 0. If `needs_name`: 1537 (`0x0601`) below 8 cores, 3841 (`0x0F01`) for 8 or more | VERIFIED (REV) |
| `Generic.AdviseFeatures`, `MaxBIOSVersion` | false | Sample |
| `Generic.SpoofVendor` | true | Sample, OCC |
| `Generic.SystemMemoryStatus` | `Auto` | Sample |
| `UpdateDataHub`, `UpdateNVRAM`, `UpdateSMBIOS` | true | Sample |
| `UpdateSMBIOSMode` | `Custom`, with KQ-05 true | Pair VERIFIED (OCC, OCV) |
| `CustomMemory`, `UseRawUuidEncoding` | false | Sample |

**Why `Custom`:** OCC says it makes the Apple SMBIOS data visible to macOS only, which avoids problems with Windows activation and manufacturer software. Dortania's default is `Create` and it does not endorse `Custom`, because it breaks Boot Camp tools. For beginners who also use Windows, protecting Windows is more useful. POLICY.

**Identity rules**

- Never generate a new identity on rebuild. Reuse the stored one, or the user's Apple services may break.
- Refuse sample or placeholder values: serial `W00000000001`, MLB `M0000000000000001`, ROM `112233445566`, an all-zero UUID, and the reference's fallbacks (`A00000000009`, `A000000000000000Z`).
- Hide serial, MLB, ROM and UUID in logs and bug reports.

### 3.14 Variants: when the first attempt fails

Each variant changes one thing, starting from the main config. The UI asks "What do you see?" and offers the matching list. Never apply two at once unless the user keeps a change that helped.

| ID | What the user sees | Change | Tag |
| --- | --- | --- | --- |
| V-01 | Text stops very early, last line has `EXITBS:START` or `[EB\|#LOG` | Swap `EnableWriteUnprotector` and `RebuildAppleMemoryMap` | VERIFIED (DOR) |
| V-02 | Same, V-01 did not help | Flip `SetupVirtualMap` | VERIFIED as a remedy (DOR, OCC) |
| V-03 | Text stops at `PCI Start Configuration` | First ask the user to turn on "Above 4G Decoding". If that setting does not exist, add `npci=0x2000` (Intel) or `npci=0x3000` (AMD). Never both the setting and the argument | VERIFIED (DOR) |
| V-04 | Black screen after the text, Intel graphics | Next platform ID: `07009B3E` to `00009B3E`; `0000C087` to `00001659`; `00001B59` to `00001659`; `00009B3E` (Comet Lake-U) to `0900A53E`; `0000528A` to `0200518A` | First and third VERIFIED (DOR). Others REFERENCE-ONLY |
| V-05 | Black screen after the text, Radeon RX 6000 (Navi 21, 23) | Remove `-v debug=0x100 keepsyms=1` | REFERENCE-ONLY (`kext_maestro.py` 445-455) |
| V-06 | macOS works but no sound | Next audio layout | VERIFIED (DOP) |
| V-07 | Laptop freezes when an external screen is connected, Kaby Lake | Add one of the two connector patch sets on the Dortania Kaby Lake laptop page | VERIFIED (DOR) |
| V-08 | macOS 26, disk password is refused at start | `EnableJumpstart = false` and add `apfs_aligned.efi` | UNCERTAIN (BT2499) |
| V-09 | AMD GPU is slow on an AMD CPU | Use the Shaneee PAT patches | VERIFIED (AMD) |
| V-10 | `Trx40`, stops within the first seconds | `DevirtualiseMmio = false`. Offered first on these boards | VERIFIED (DOR kernel-issues: exclude the areas "or disable this quirk outright") |

### 3.15 Validation

Run all four layers in order. Any **error** blocks the build. Warnings are shown.

**Layer 1: types.** `OcConfig` is strongly typed, so wrong types and unknown keys cannot be built. A CI test compares the key tree and value types with the pinned `Sample.plist`.

**Layer 2: our rules.**

| ID | Check | Level |
| --- | --- | --- |
| CK-01 | Exactly one of `EnableWriteUnprotector` / `RebuildAppleMemoryMap` is true | error |
| CK-02 | `ProvideCustomSlide` or `EnableWriteUnprotector` needs OpenRuntime | error |
| CK-03 | `EnableSafeModeSlide` needs `ProvideCustomSlide` | error |
| CK-04 | Enabled MMIO entries need `DevirtualiseMmio` | error |
| CK-05 | `CustomSMBIOSGuid` if and only if `UpdateSMBIOSMode == Custom` | error |
| CK-06 | `OpenCanopy.efi` needs `PickerMode = External` | error |
| CK-07 | `KeySupport` and `OpenUsbKbDxe.efi` never together | error |
| CK-08 | `ScanPolicy == 0`, `Vault == Optional`, `DmgLoading == Signed` | error |
| CK-09 | `EnableJumpstart == false` only with an APFS driver enabled **and** present | error |
| CK-10 | AMD CPU: `ProvideCurrentCpuInfo`, `DummyPowerManagement`, and four core-count patches with the right byte | error |
| CK-11 | Intel CPU: no AMD CPU patches, `DummyPowerManagement` false | error |
| CK-12 | Every `Exclude` block has its replacement kext enabled | error |
| CK-13 | `csr-active-config` is 4 bytes and 0 unless root patches are planned | error |
| CK-14 | `alcid` and `layout-id` not both present | error |
| CK-15 | `-igfxvesa`, `-radvesa`, `amfi=` not present | error |
| CK-16 | Boot arguments are ASCII, have no duplicates or double spaces, and fit | error |
| CK-17 | Every device path matches `PciRoot(0xN)` followed by one or more `/Pci(0xN,0xN)` | error |
| CK-18 | `*-platform-id` and `device-id` are 4 bytes | error |
| CK-19 | Identity is valid and not a sample value | error |
| CK-20 | No path has both `disable-gpu` and a platform ID | error |
| CK-21 | `Target` bit 7 clear; bit 6 and `ApplePanic` only in Install profile | error |
| CK-22 | `ResetNvramEntry.efi` absent on Lenovo laptops | error |
| CK-23 | Patch `Find`, `Replace` and any masks have equal length; kernel versions parse and min <= max | error |
| CK-24 | At least one GPU is left enabled | error |

**Layer 3: `ocvalidate`** from the same OpenCore archive.

1. Check its hash against our release manifest. Run it with the staged file path as the only argument. No shell, 15 second limit.
2. Capture both stdout and stderr.
3. Its banner must name the same OpenCore version, or the result is invalid.
4. Exit 0 = pass. Exit 1 = problems found. Exit -1 (255 on Linux and macOS) = file could not be read or parsed. VERIFIED (ocvalidate source).
5. If the program cannot run (blocked by antivirus, wrong CPU type), stop. Do not treat it as passed.
6. Allow-list of known warnings starts empty. AQT says its Set 2 patches cause a harmless warning, but we do not use Set 2.

OCC warns that `ocvalidate` may miss problems. Passing means "well formed", not "will boot". The UI must not promise more.

**Layer 4: files on disk.**

- Each enabled ACPI, Kext (bundle, executable, plist), Driver and Tool path exists with **exact letter case**, inside `EFI/OC`.
- Each path, counted from the OpenCore root with its ending NUL, is at most 192 bytes and uses allowed characters. VERIFIED (OCV).
- Read the written file back, parse it, and compare with the in-memory value.

**Writing:** write to a temporary file in the same folder, flush, read back, then rename. Keep the previous working config as a backup outside `EFI/OC`. Output is UTF-8 XML plist with sorted keys inside each dictionary, so the same input gives the same bytes. Never sort arrays.

---

## 4. Data tables

### 4.1 Chipset classes

Use an explicit name-to-class map. **Do not use list positions.** The reference selects ranges such as items 100 to 112 of a list, so inserting one name changes many rules. At least one of its rules looks broken this way (section 9.3).

| Class | Chipsets |
| --- | --- |
| `IntelOld` | 5 to 200 series, desktop and mobile, except X299 class and the B365 note below |
| `Intel300` | B360, H310, H370, Q370, Z370, Z390, C242, C246, HM370, QM370, CM246, Cannon Point-LP |
| `Intel400` | B460, H410, H470, Q470, Z490, W480, H420E, HM470, QM480, WM490, "Comet Lake" |
| `IceLake` | "Ice Lake", "Ice Lake-LP" |
| `Intel500` | B560, H510, H570, Q570, Z590, W580, C252, C256, R580E, "Rocket Lake" |
| `Intel600` | B660, H610, H610E, H670, Q670, Q670E, R680E, W680, Z690 |
| `Intel700` | B760, H770, Z790, C262, C266 |
| `IntelHedtOld` | X79 (C600), X99 (C610, Wellsburg) |
| `IntelHedtModern` | X299, C422, C621 to C628, "Lewisburg" |
| `Amd300` | A300, X300, A320, B350, X370, PRO 500, "300 Series" |
| `Amd400` | B450, X470, "400 Series" |
| `Amd500` | A520, B550, X570, PRO 565, "500 Series" |
| `Trx40` | TRX40, WRX80 |
| `AmdHedtModern` | TRX50, WRX90 |
| `Amd600` | A620, A620A, B650, B650E, X670, X670E, PRO 665, "600 Series" |
| `Amd800` | B840, B850, X870, X870E, "800 Series" |
| `Unsupported` | Everything else, with a warning |

**B365 and H310C/H310D:** these use older chipset silicon with 300-series era firmware. If the CPU is Coffee Lake, use `Intel300`, because Dortania's rules follow the CPU generation. The reference puts B365 with the 200 series and H310D with the 400 series. UNCERTAIN.

### 4.2 Tables to convert mechanically

Copy the reference's BSD notice into the data folder and add `source` and `source_commit` to each file.

| Reference file and symbol | Rows | Meaning | Target |
| --- | --- | --- | --- |
| `datasets/codec_layouts.py` `data` | 109 codecs, 663 layouts | Codec ID (`VVVV-DDDD`) to list of `id` and `comment` | `data/audio/layouts.json`: `[{codec, id, comment, author?, revisions?}]`. **Better: generate from AppleALC** (below) |
| `datasets/pci_data.py` `SpoofGPUIDs` | 19 | Real AMD ID to ID that macOS accepts | `data/gpu/spoof.json`: `[{from, to, name}]` |
| `pci_data.py` `AquantiaAqtionIDs` | 17 (16 unique: `80B1` appears twice) | PCI IDs | `data/net/aquantia.json`, deduplicated |
| `pci_data.py` `BroadcomBCM57XXIDs` | 34 | Use the first 29 for DP-05 | `data/net/bcm57xx.json` with `needs_spoof` |
| `pci_data.py` `BroadcomWiFiIDs` | 21 | Use the first 18 for DP-07 | same style |
| `pci_data.py` `ChromebookIDs` | 13 | Device ID to subsystem ID or IDs | `data/board/chromebook.json`, always lists |
| `pci_data.py` `ThinkPadTWX30IDs` | 2 | Same shape | `data/board/thinkpad_x30.json` |
| `pci_data.py` `AMDUSB4NHIIDs` | 14 | AMD USB4 host controllers | `data/usb/amd_usb4.json` |
| `datasets/chipset_data.py` | 184 Intel, 42 AMD | Names in list order | Convert once into 4.1, then add names by hand |
| `datasets/cpu_data.py` | 77 Intel, 43 AMD | Names in list order | `CpuGen` enum with explicit attributes |
| `datasets/mac_model_data.py` `mac_devices` | 77 | Mac model with first and last Darwin | Owned by the SMBIOS spec |

**Audio table source.** AppleALC (BSD 3-Clause) has one `Resources/<codec>/Info.plist` per codec with `CodecID`, `Vendor`, `Revisions` and `Files/Layouts` (`Id`, `Comment`). Generating from the pinned AppleALC release keeps the table in step with the kext we install and adds revisions. Use the reference table only as a cross-check. Notes on it: `111D-7605` lists layout 3 twice; 39 codecs have no layout by a preferred author; IDs run from 0 to 255.

### 4.3 Kernel to macOS names

20 = 11 Big Sur, 21 = 12 Monterey, 22 = 13 Ventura, 23 = 14 Sonoma, 24 = 15 Sequoia, 25 = 26 Tahoe. VERIFIED (DOR to 15; Tahoe from AMD patch ranges and REV).

Avoid `x.99.99` as a stand-in for "latest". The reference uses it and then tests for equality with `20.0.0`, which can never match (section 9.3).

---

## 5. Failure cases and messages

Show the plain message. Put technical detail behind "Show details".

| ID | Cause | Message |
| --- | --- | --- |
| E-01 | PC-01 Legacy firmware | "Your PC is starting in an older mode that this app can't use yet. Turn on **UEFI** in your PC's setup screen, then scan again. If Windows is already installed in the old mode, it may not start after this change, so check that first." |
| E-02 | PC-02 no usable GPU | "macOS has no driver for the graphics in this PC. You would need a supported graphics card to continue." |
| E-03 | PC-03 needs root patches | "This macOS version only works with your graphics after changing protected system files. We don't do that yet. Try {older version} instead." |
| E-04 | PC-04 unknown CPU | "We don't recognise your processor yet, so we can't build a safe setup. You can send us a report to help add it." |
| E-05 | PC-06 or CK-19 identity | "Your Mac identity details are missing or not valid. Choose **Create new details** to fix this." |
| E-06 | PC-07 GPU cannot be disabled | "We need to turn off {GPU name}, but couldn't find where it is connected. Scan again. If this keeps happening, send us a report." |
| E-07 | Any other CK error | "Something went wrong while preparing your settings. This is a problem in our app, not your PC. Nothing was changed. Please send us a report." |
| E-08 | `ocvalidate` reports problems | "The final safety check found a problem, so we stopped. Nothing was written to your drive." |
| E-09 | `ocvalidate` cannot run | "We couldn't run the final safety check. Your security software may have blocked it. Allow the app, then try again." |
| E-10 | Missing file (Layer 4) | "A required file is missing: {name}. Choose **Download again**." |
| E-11 | Not enough space or write failed | "We couldn't save to {drive}. Check that it is plugged in, not full and not write-protected. Your previous setup is unchanged." |
| E-12 | Patch source missing or hash changed | "We couldn't get the files your AMD processor needs. macOS can't start without them, so we stopped. Check your internet connection and try again." |

The reference continues with **no** AMD patches when that download fails. The result cannot boot. We must stop (E-12).

Notices (not errors):

| ID | When | Message |
| --- | --- | --- |
| N-01 | CFG Lock unknown or on | "If your PC's setup screen has **CFG Lock**, turn it off. If you can't find it, that's fine. We've added a workaround." |
| N-02 | Resizable BAR unknown | "Turn off **Resizable BAR** (also called Smart Access Memory) in your PC's setup screen." |
| N-03 | Any UNCERTAIN rule used | "Some settings for your PC are less tested. If it doesn't start, we have other settings ready to try." |
| N-04 | VGA only | "Your screen uses a VGA cable, which may not work in macOS. Use HDMI or DisplayPort if you can." |
| N-05 | Audio layout guessed | "We picked the most likely sound setting. If you hear nothing, you can try the next one in a click." |
| N-06 | Install profile | "You'll see lines of white text while it starts. That's normal and helps us find problems." |
| N-07 | macOS 26 and analogue audio | "In macOS 26, built-in speakers and headphone sockets don't work with this setup. HDMI and USB sound do. Choose macOS 15 if you need built-in sound." |

---

## 6. Decisions

### 6.1 Ask the user

| Question | Safe default |
| --- | --- |
| Which macOS version? | Newest version where every important device works. Today that favours macOS 15 over 26 for built-in audio |
| Is this for the installer USB or the finished system? | USB. Usually known from the current step |
| Which screen is connected to which GPU, if not detected? | "Laptop" or "only one GPU" is decided automatically |
| Disable an unsupported GPU? | Yes, explained in one sentence |
| What do you see when it fails? | Starts the variant flow (3.14) |

### 6.2 Decide automatically

All Booter, Kernel, Misc and UEFI values; platform IDs; CPU spoofing; AMD core count; PAT patch choice; boot arguments; SIP; SecureBootModel; drivers; first audio layout. Show each one in an "Explain these settings" view, built from `Decision`.

### 6.3 Advanced only

Raw boot arguments, raw layout ID, SIP value, picker timeout, `UpdateSMBIOSMode`. Changes pass through the same validation. An advanced SIP change needs its own warning and is never saved as a default.

---

## 7. Test cases

Unless stated: UEFI, Install profile, no variant, WhateverGreen, AppleALC and RestrictEvents loaded, controller path `PciRoot(0x0)/Pci(0x1f,0x3)`.

**T-01. Desktop i5-10400, B460, UHD 630 (`9BC8`), HDMI on iGPU, no discrete GPU, macOS 15, iMac20,1**

- iGPU: `AAPL,ig-platform-id 07009B3E`, `framebuffer-patch-enable 01000000`, `framebuffer-stolenmem 00003001`; no `device-id`, no `framebuffer-fbmem`
- Booter: DevirtualiseMmio true, EnableWriteUnprotector false, RebuildAppleMemoryMap true, SetupVirtualMap **false**, ProtectUefiServices true, SyncRuntimePermissions true
- Kernel: `Cpuid1Data` empty, AppleXcpmCfgLock true, DisableIoMapper true, ProvideCurrentCpuInfo false
- SecureBootModel `Disabled`; `revpatch = auto,sbvmm`; `csr-active-config 00000000`
- `boot-args` = `-v debug=0x100 keepsyms=1 igfxonln=1` (must not contain `-igfxvesa`)

**T-02. Same PC with RX 6600 (Navi 23) driving the monitor, supported path**

- iGPU: `AAPL,ig-platform-id 0300C89B` only
- `boot-args` = `-v debug=0x100 keepsyms=1 agdpmod=pikera`

**T-03. T-01 with the monitor list empty**: same result as T-01, not headless.

**T-04. Desktop i7-8700K, Z390, macOS 13, iMac19,1**

- EnableWriteUnprotector false, RebuildAppleMemoryMap true, SetupVirtualMap true, ProtectUefiServices true, DevirtualiseMmio true
- SecureBootModel `Default`; no `revpatch` key
- With V-01: EnableWriteUnprotector true, RebuildAppleMemoryMap false, nothing else changed

**T-05. Laptop i5-8250U (Kaby Lake-R), iGPU `5917`, 1920x1080, macOS 13 (22.6.0)**

- `AAPL,ig-platform-id 0000C087`, `device-id 16590000`, stolenmem and fbmem set
- `enable-backlight-registers-alternative-fix 01000000`, no `enable-backlight-registers-fix`
- ReleaseUsbOwnership true, EnableWriteUnprotector true, no `framebuffer-con1-*`

**T-06. Laptop i7-10710U, CPUID model 166, macOS 15**: `Cpuid1Data EC060800` + 12 zero bytes; `Cpuid1Mask FFFFFFFF` + 12 zero bytes. The same machine with model 142 gives both empty.

**T-07. Ryzen 5 5600X, 6 cores/12 threads, B550, RX 580, macOS 15**

- Core count patches become `B80600000000`, `BA0600000000`, `BA0600000090`, `BA06000000`
- DummyPowerManagement true, ProvideCurrentCpuInfo true, DisableIoMapper false, both CfgLock quirks false
- SetupVirtualMap false, RebuildAppleMemoryMap true, SyncRuntimePermissions true, DevirtualiseMmio false
- Algrey PAT patches on, Shaneee off; no `agdpmod`
- `ProcessorType 1537`, `revcpu 1`, `revcpuname "AMD Ryzen 5 5600X 6-Core Processor"`

**T-08. Ryzen 9 7950X, 16 cores, X670E, macOS 15**: core byte `10`; MMIO entry 4244635648 enabled; DevirtualiseMmio true; hotplug patch enabled; `ProcessorType 3841`.

**T-09. i5-12400F, B660, RX 6600, macOS 15**: `Cpuid1Data 55060A00`...; ProvideCurrentCpuInfo true; no iGPU entry; EnableVectorAcceleration false; `revcpuname "12th Gen Intel Core i5-12400F"`.

**T-10. Laptop i7-1065G7, iGPU `8A52`, macOS 14**: `AAPL,ig-platform-id 0000528A`; no `device-id`; four Ice Lake keys set; SetupVirtualMap false; no `-noDC9`.

**T-11. Desktop i7-4790, H97, HD 4600 (`0412`), macOS 11**: `0300220D`, MEM(both), no `device-id`; EnableWriteUnprotector true; IgnoreInvalidFlexRatio true; HfsPlus.efi; SecureBootModel `Default`. With HD 4400 (`041E`): adds `device-id 12040000`.

**T-12. SecureBootModel**: Darwin 20, 21, 22 = `Default`; 23, 24, 25 = `Disabled`; 22 with root patches = `Disabled`.

**T-13. Audio**: codec `10EC:0897`, board "ASUS TUF GAMING B560M-PLUS" gives layout 97. An unknown board gives the same answer on 1,000 runs. macOS 26 gives no layout and notice N-07. Unknown controller path gives `alcid=N` and no `layout-id`.

**T-14. Lenovo laptop**: no `ResetNvramEntry.efi`; EnableVectorAcceleration false. HP desktop: LapicKernelPanic, UnblockFsConnect and DisableRtcChecksum true.

**T-15. Unsupported GPU with no path**: stops with E-06; no file written.

**T-16. AMD patch file missing or hash changed**: stops with E-12; no file written.

**T-17. `revcpuname`**: a 60-character name is cut to 47 bytes; `(R)` and `(TM)` removed first.

**T-18. Boot arguments**: 1,023 bytes pass; 1,024 fail; duplicates removed with first position kept.

**T-19. Daily profile of T-01**: no `-v`, `debug`, `keepsyms`; ApplePanic and AppleDebug false; Target 3; HideAuxiliary true.

**T-20. GPU spoof**: RX 550 Lexa (`699F`) gives `device-id FF670000` (4 bytes), `model` String, and `-radcodec`.

**T-21. Rebuild**: same input twice gives byte-identical files, and the serial, MLB, ROM and UUID are unchanged.

**T-22. CI matrix**: every supported class x macOS 11 to 15 x each profile and variant passes our checks and real `ocvalidate` 1.0.8 on Windows, Linux and macOS.

**T-23. Mutation tests**: break each CK rule once and confirm that check fires.

---

## 8. Version 1 scope and later

**Version 1**

- UEFI only, macOS 11 to 15. macOS 26 on Intel only, marked as a preview without built-in audio
- Intel Core desktops: Haswell to Comet Lake; Rocket Lake to Raptor Lake with a supported AMD GPU
- Intel Core laptops: Haswell to Ice Lake, only macOS versions that support the iGPU natively, plus the Skylake spoof
- AMD Ryzen desktops on 300 to 800 series boards with a supported AMD GPU, macOS up to 15
- Intel NUC class mini PCs up to Comet Lake
- Install and Daily profiles, variants V-01 to V-07 and V-09, full validation

**Later**

- Legacy firmware. It needs OpenDuet, emulated NVRAM, `OpenUsbKbDxe`, `KeySupport` false, and `FixupAppleEfiImages` **true**
- HEDT and Xeon (rules are above, but untested), Threadripper
- Sandy and Ivy Bridge, macOS 10.13 to 10.15
- OCLP root patching and its SIP, AMFI and SecureBootModel changes
- AMD integrated graphics (NootedRed) and laptops with it
- Pentium and Celeron; Tiger, Meteor, Lunar and Arrow Lake
- NVIDIA, WhateverXe, NootRX, Intel and Broadcom Wi-Fi spoofing
- macOS 26 on AMD; Aquantia; FileVault workaround V-08
- ~~Reading boot logs from the USB stick to suggest a variant automatically~~ Built on 2026-12-23: `engine/startlog`, see 12

---

## 9. Provenance

### 9.1 Sources

Read on 2026-12-22. Commit is the repository head that day.

| Code | Source |
| --- | --- |
| OCC | OpenCorePkg `Docs/Configuration.tex`, `f2b0aba812be` (documents 1.0.9). `Sample.plist` read at tag 1.0.8 and on master |
| OCV | OpenCorePkg `Utilities/ocvalidate`: README, `ocvalidate.c`, `ValidateUefi.c` (tag 1.0.8), others from master |
| DOR | Dortania OpenCore Install Guide, `6680f2df86de`: all `config.plist`, `config-laptop.plist`, `config-HEDT` and `AMD` pages, plus security, kaslr-fix, spoof, monterey, ventura, tahoe, smbios-support, kernel-issues |
| DOP | Dortania OpenCore Post-Install: audio, Apple Secure Boot |
| WEG | WhateverGreen README, Intel HD FAQ, Radeon FAQ and source, `17a78749cde1` |
| AMD | AMD-OSX/AMD_Vanilla README and `patches.plist`, `eaf52ef292ab`, file SHA-256 `4bc820109b3d020c3c547fa23c49e0098e4f4a2c625ed6184dd54e390e84e1ab` |
| REV | RestrictEvents README and `RestrictEvents.cpp` (master) |
| AQT | CaseySJ/Aquantia-macOS-Patches README and plist, `cb6f025cf4e0` |
| BRC | BrcmPatchRAM README |
| ALC | AppleALC `ff01db217492`, supported codecs wiki page, `Resources/ALC897/Info.plist` |
| XNU | Apple XNU `pexpert/i386/boot.h`, `bsd/sys/csr.h` (main) |
| BT2499 | acidanthera/bugtracker issue 2499, read through an automated page summary |

OpenCorePkg and AppleALC are BSD 3-Clause. The Dortania guide is CC BY-NC-SA 4.0: use its facts and link to it, but do not copy its text into the app.

### 9.2 OpCore Simplify

BSD 3-Clause, Copyright (c) 2024, lzhoang2601, commit `14a09b815a21`. Files are under `Scripts/`; `config_prodigy.py` unless named.

| Our rules | Reference lines |
| --- | --- |
| IG table, MEM, IG-30 to IG-32 | 71-248, 631-634 |
| Mixed IMEI | 349-361 |
| Audio | 250-323, 378-384, 660-665; `datasets/codec_layouts.py` |
| DP-01 to DP-08 | 362-368, 386-425; `datasets/pci_data.py` 342-583, 1382 |
| Whitelist | 29-45 |
| Booter patch | 47-66 |
| Booter quirks | 734-763 |
| CPU spoof | 20-27, 473-500, 770-782 |
| Kernel quirks | 784-803 |
| Kernel block | 435-471 |
| Kernel patches | 518-589; `gathering_files.py` 23-25, 301-314 |
| Boot arguments | 591-680 |
| SIP | 682-691, 834-837 |
| Drivers, APFS | 693-719, 847-851 |
| Misc, SecureBootModel | 818-828 |
| UEFI quirks | 852-863 |
| Bluetooth NVRAM, RestrictEvents | 865-909 |
| SMBIOS mode, fallbacks | 792, 841-845; `smbios.py` 51-75 |
| HEDT test, USB4 test | 476-483, 502-516 |

### 9.3 Where we think the reference is wrong or risky

| # | Lines | Problem | Our choice |
| --- | --- | --- | --- |
| 1 | 629-630 | `-igfxvesa` turns off acceleration on desktops using iGPU HDMI or DVI | Never set |
| 2 | 682-691 | SIP partly off for everyone, which also stops incremental updates | SIP on |
| 3 | 743-744, 754 | Coffee Lake memory quirks opposite to Dortania | Follow Dortania |
| 4 | 758-761 | SetupVirtualMap true on Comet Lake desktop and Ice Lake | false |
| 5 | none | No spoof for Comet Lake U62, so those laptops may not boot | CE-04 |
| 6 | 474 | "Haswell and newer Pentium" test uses the first 39 list items, which end at Cannon Lake. Haswell to Kaby Lake are missed, probably an out-of-date index | Enum, and out of scope |
| 7 | 97-100 | Ivy Bridge headless ID is always overwritten by the display ID | Correct roles |
| 8 | 152-168 | HD 515 value is always overwritten | Separate rows |
| 9 | 206, 118, 155 and similar | Missing monitor data gives a headless ID even with no other GPU | 3.3 |
| 10 | 285 | Suggested audio layout is random | Scored and repeatable |
| 11 | 366-368 | GPU `device-id` is written as 2 bytes | 4 bytes |
| 12 | 734-735 | Tests equality with Darwin 20.0.0, which a normal selection (20.99.99) never equals | Ranges only |
| 13 | 747-748 | FixupAppleEfiImages off for Legacy on newer macOS, though OCC names OpenDuet as a strict loader that needs it | true always |
| 14 | 790-791 | Forced maximum CPU multiplier on Arrow Lake | false |
| 15 | 849 | Accepts any APFS driver version | 0 |
| 16 | 695-696 | NVRAM reset entry on Lenovo laptops | Left out |
| 17 | `gathering_files.py` 306-314 | Continues without AMD patches | Stop |
| 18 | 563-583 | Finds patches by comment text | Stable IDs |
| 19 | 585-587 | Extends patch ranges on beta systems | Not done |
| 20 | 876-903 | Writes `revpatch` without `auto` | Keep `auto` |
| 21 | 733 | Leaves the sample Booter patch in place (disabled) | Clear |
| 22 | 602 | `npci` for all HEDT without Resizable BAR | Variant only |
| 23 | 328-330 | A device without a PCI path is skipped silently, even when it must be disabled | PC-07 |
| 24 | 194-197 | Unneeded connector patches on all HD 6xx laptops | Variant only |

These are from reading the code, not from running it on hardware.

---

## 10. Open questions

| ID | Question |
| --- | --- |
| Q-01 | May we bundle AMD_Vanilla and Aquantia patches? No licence file was found for AMD_Vanilla. Ask the authors |
| Q-02 | SetupVirtualMap on 500, 600 and 700 series, and on B450/X470: needs test results by board |
| Q-03 | Do upstream AMD patches work on macOS 26.4 and newer, or are the fork's extra patches needed? |
| Q-04 | Is `0xFD000000` needed on all AM5 boards? |
| Q-05 | Which platform ID should be tried first: `07009B3E` or `00009B3E` on Coffee and Comet Lake desktops, and `00009B3E` or `0900A53E` on Comet Lake-U? |
| Q-06 | Skylake on macOS 13+: best Kaby Lake pair for each GPU |
| Q-07 | WhateverGreen has AMD connector problems on macOS 26, with removal as the only guide advice (DOR tahoe). What do we ship for Navi cards that need `agdpmod=pikera`? |
| Q-08 | Picker timeout during installation. macOS restarts several times, and 5 seconds may start the wrong system |
| Q-09 | Can `HfsPlus.efi` be redistributed? If not, download it or use `OpenHfsPlus.efi` |
| Q-10 | Does `--preserve-boot` avoid the Lenovo NVRAM bug? Unknown, so we leave the driver out |
| Q-11 | Should `UpdateSMBIOSMode` stay `Custom` for people without Windows? |
| Q-12 | Does the hardware scan report CPUID model, codec revision, Resizable BAR and which screen is on which GPU, on Windows and Linux? |
| Q-13 | Is `built-in = 01` on storage controllers useful at all? |
