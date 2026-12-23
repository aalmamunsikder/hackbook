# 03 - Mac model (SMBIOS) selection and identity generation

Status: draft for implementation. Sources read on 22 December 2026.

Labels used on rules:

- **VERIFIED (source)**: confirmed in a primary source, listed in section 9.
- **REFERENCE-ONLY**: seen only in OpCore Simplify.
- **UNCERTAIN**: inferred, or sources disagree. The reason is given.
- **DESIGN**: our own product decision, not a claim about hardware.

## 1. Purpose

macOS only runs on machines that identify themselves as a Mac. OpenCore supplies that identity from `PlatformInfo -> Generic` in `config.plist`. This subsystem does two separate jobs:

1. **Choose a Mac model** (`SystemProductName`, for example `iMac19,1`) that fits the PC and that the chosen macOS version still supports.
2. **Create an identity** for that model: serial number, board serial (MLB), UUID and ROM. It must be unique to this PC and must not belong to a real Mac.

Decisions in brief:

| Question | Decision |
| :-- | :-- |
| Who chooses the model? | The app, always. The user may change it in an advanced panel. |
| How? | An ordered list of models per hardware class. Take the first one that natively supports the chosen macOS. |
| Own generator or `macserial`? | Our own Rust generator, using data converted from OpenCorePkg. `macserial` is not run by the app. Reasons in 3.7. |
| When is an identity made? | Once per PC and model, then saved and reused on every rebuild. |
| Can we prove a serial is not a real Mac's? | No. We make a clash unlikely, and the user confirms on Apple's own page. The app never queries Apple itself. |

A wrong model can stop macOS booting (unsupported model), cause a black screen (wrong graphics layout), or break sleep and updates. A bad serial does not stop booting, but can affect Apple services or a real Mac owner.

Out of scope, owned by other specs: GPU compatibility verdicts, kext selection, ACPI patches, and writing `config.plist`. This module passes them typed hints (2.2).

## 2. Inputs and outputs

### 2.1 Inputs

```rust
pub struct SmbiosInput {
    pub form_factor: FormFactor,       // hardware report
    pub board_name: String,            // baseboard/system name, any case
    pub cpu: CpuInfo,
    pub gpus: Vec<GpuInfo>,            // ALL detected GPUs, order carries no meaning
    pub target: MacOsTarget,
    pub nics: Vec<NicInfo>,            // for ROM only
    pub pc_fingerprint: PcFingerprint, // opaque local hash, see 3.9
}

pub enum FormFactor { Desktop, Laptop, MiniPc } // normalised by rule 3.2

pub struct CpuInfo {
    pub vendor: CpuVendor,             // Intel | Amd
    pub brand: String,                 // "Intel(R) Core(TM) i7-8750H CPU @ 2.20GHz"
    pub codename: String,              // "Coffee Lake-H"
    pub physical_cores: u16,           // cores, NOT threads
}

pub struct GpuInfo {
    pub vendor: GpuVendor,             // Intel | Amd | Nvidia
    pub kind: GpuKind,                 // Integrated | Discrete | Unknown
    pub family: GpuFamily,             // from the GPU spec
    pub usable_on_target: bool,        // compatibility verdict for THIS macOS, after spoofing
    pub enabled: bool,                 // false if the build will disable it
}

pub struct MacOsTarget {
    pub major: MacOsMajor,             // HighSierra ..= Tahoe
    pub exact: Option<MacOsVersion>,   // only if the user pinned a point release
}

pub struct NicInfo {
    pub permanent_mac: Option<[u8; 6]>, // burned-in address, not the current one
    pub kind: NicKind,                 // Ethernet | WiFi | Other
    pub bus: NicBus,                   // Pci | Usb | Virtual | Other
}
```

`MacOsVersion` is `(u16, u16, u16)` using Apple's public numbering, for example `(10,14,6)` or `(26,0,0)`. Do not use Darwin numbers in this module's data. Mixing the two is a proven source of errors (section 9.3).

If another module supplies Darwin numbers, convert at the boundary (VERIFIED for the listed majors by consistency between the reference table and AppleModels):

- `10.x` is Darwin `x + 4`.
- `11` to `15` is Darwin `n + 9`.
- `26` is Darwin `25`.
- Refuse any other value. Never guess for a future release.

### 2.2 Outputs

```rust
pub struct SmbiosDecision {
    pub model: MacModelId,             // "iMac19,1"
    pub source: ChoiceSource,          // Automatic | UserOverride
    pub class: HardwareClass,          // ladder id, for diagnostics
    pub reason: ReasonCode,            // maps to a plain-language sentence
    pub confidence: Confidence,        // Verified | ReferenceOnly | Uncertain
    pub warnings: Vec<SmbiosWarning>,
    pub alternatives: Vec<MacModelId>, // natively supported, same form factor
    pub hints: DownstreamHints,
}

pub struct DownstreamHints {
    pub board_ids: Vec<String>,        // for USB maps and similar
    pub secure_boot_model: Option<String>, // "j137"; None = no T2 chip
    pub needs_restrict_events: bool,   // true for MacPro7,1
    pub needs_no_touch_id: bool,       // rule 3.6
    pub is_mac_pro: bool,              // ACPI uses this for the MCHC decision
    pub min_macos: MacOsVersion,       // earliest installer that knows this model
}

pub struct MacIdentity {
    pub model: MacModelId,
    pub serial: String,                // 12 chars in V1
    pub mlb: String,                   // 17 chars in V1
    pub system_uuid: Uuid,             // v4; written as upper-case text
    pub rom: [u8; 6],
    pub rom_source: RomSource,         // PermanentMac | RandomLocal
    pub serial_check: SerialCheck,     // Unchecked | UserConfirmedNotFound
    pub generator_version: u16,
    pub pc_fingerprint: PcFingerprint,
}

pub enum SmbiosError {
    UnknownMacOs,
    NoUsableGpu,
    NoNativeModel { class: HardwareClass, target: MacOsTarget },
    PinnedVersionTooOld { model: MacModelId, needs: MacOsVersion },
    GenerationUnsupported { class: HardwareClass },
    ModelDataInvalid { model: MacModelId, field: &'static str },
    RandomSourceUnavailable,
    IdentityNotSaved,
}
```

`MacIdentity` must have a hand-written `Debug` that hides serial, MLB, UUID and ROM. These values must never appear in logs, crash reports or analytics.

### 2.3 Values handed to the config writer

| Key in `PlatformInfo` | Value | Status |
| :-- | :-- | :-- |
| `Automatic` | `true` | VERIFIED (OpenCore manual): with `false`, `Generic` is unused |
| `Generic/SystemProductName` | model id | VERIFIED (OpenCore manual) |
| `Generic/SystemSerialNumber` | serial | VERIFIED |
| `Generic/MLB` | board serial | VERIFIED |
| `Generic/SystemUUID` | UUID, upper case with hyphens | VERIFIED |
| `Generic/ROM` | `<data>` holding **6 raw bytes**, not text | VERIFIED |
| `Generic/SpoofVendor` | `true` | VERIFIED (Dortania). The manual warns against using "Apple Inc." as vendor on a PC |
| `Generic/SystemMemoryStatus` | `Auto` | VERIFIED (Dortania) |
| `Generic/AdviseFeatures`, `Generic/MaxBIOSVersion` | `false` | VERIFIED (Dortania) |
| `Generic/ProcessorType` | `0`, except when the CPU-name patch is active: `0x0F01` (3841) for 8 or more cores, `0x0601` (1537) for fewer | VERIFIED (RestrictEvents README). The README says OpenCore already picks these for CPUs it does not know natively |
| `UpdateDataHub`, `UpdateNVRAM`, `UpdateSMBIOS` | `true` | VERIFIED (Dortania) |
| `UpdateSMBIOSMode` | `Custom`, **only together with** `Kernel/Quirks/CustomSMBIOSGuid = true` | See below |

`Custom` versus `Create`: the OpenCore manual says `Custom` makes SMBIOS changes exclusive to macOS, which avoids affecting Windows activation and OEM software. Dortania defaults to `Create` and does not endorse `Custom` as an isolation method because it breaks Boot Camp tools. The reference always uses `Custom` plus the quirk. We use the `Custom` pair, because most of our users keep Windows. The two settings must be written by one function so they can never differ. Final ownership is with the config spec.

Never write empty strings for the four identity fields. OpenCore then falls back to the PC's own values (VERIFIED, OpenCore manual).

## 3. Rules and algorithms

### 3.1 Order of work

1. Normalise the form factor (3.2).
2. Classify CPU family and mobile tier (3.3).
3. Classify graphics role (3.4).
4. Pick the ladder and walk it (3.5).
5. Produce hints (3.6).
6. Load or create the identity (3.7 to 3.10).

Steps 1 to 5 are pure functions: no disk, network, clock or randomness. They run **after** GPU compatibility is known and **before** ACPI, kexts, USB mapping and config, because all of those depend on the model. Changing the macOS version, the model or the enabled GPUs must rerun the chain.

### 3.2 Form factor

Apply in order:

1. Report says Laptop: `Laptop`.
2. Report says Desktop and the board or system name matches `(?i)\bNUC` (a word that starts with NUC, so `NUC8i5BEH` counts): `MiniPc`. REFERENCE-ONLY for the name test (the reference uses a plain, case-sensitive substring). Dortania confirms that NUCs suit Mac mini class models.
3. Report says Desktop and `is_mobile_cpu` is true (3.3): `MiniPc`. UNCERTAIN: our extension, based on Dortania's wording that Mac mini models suit "mobile hardware without a built-in display". The reference treats non-NUC mini PCs as desktops.
4. Otherwise `Desktop`.

If the report has no reliable form factor, ask the user one question: "Is this a laptop?" Do not infer it from a battery alone, because a UPS can look like a battery.

### 3.3 CPU family and mobile tier

Match `codename` in this order. The first match wins. Order matters because, for example, `Broadwell-E` contains `Broadwell`.

| Family | Codenames |
| :-- | :-- |
| `Amd` | any CPU whose vendor is AMD |
| `FirstGen` | Beckton, Westmere-EX, Gulftown, Westmere-EP, Clarkdale, Arrandale, Lynnfield, Jasper Forest, Clarksfield, Gainestown, Bloomfield |
| `OldHedt` | Sandy Bridge-E, Ivy Bridge-E |
| `ModernHedt` | Haswell-E, -EP, -EX; Broadwell-E; Skylake-X; Kaby Lake-X; Cascade Lake-X, -P, -W; Ice Lake-SP |
| `Sandy`, `Ivy`, `Haswell`, `Broadwell`, `Skylake` | the remaining codenames starting with that name |
| `Kaby` | remaining Kaby Lake, and Amber Lake |
| `Coffee8` | Coffee Lake, Cannon Lake or Whiskey Lake, except those in `Coffee9` |
| `Coffee9` | Coffee Lake where the SKU number is 9xxx |
| `Comet` | Comet Lake |
| `IceMobile` | Ice Lake-U, Ice Lake-Y |
| `OtherIntel` | everything newer or unknown |

`Coffee9` only matters on laptops. It exists because `MacBookPro16,x` needs macOS 10.15 (VERIFIED, AppleModels and Dortania). Parse the SKU from the brand: the digits after `i3-`, `i5-`, `i7-`, `i9-`. If parsing fails use `Coffee8`, whose models cover more macOS versions.

`is_mobile_cpu` is true for an Intel CPU when the codename ends in `-U`, `-Y`, `-H`, `-ULT`, `-ULX`, `-P`, `-UP3`, `-UP4` or `-H35`, or when the letters after the SKU digits are one of the mobile suffixes listed in rule 2 below. Exclude the HEDT families first, because `Cascade Lake-P` is not mobile. When neither test is conclusive, return false. Never use core count here: a desktop i7-9700K must not become a mini PC.

Mobile tier, computed only once the form factor is known to be `Laptop` or `MiniPc`:

1. `Comet`, `Coffee8`, `Coffee9`: High if `physical_cores >= 6`, else Low. VERIFIED (Dortania tables list four-core parts under 15,2 and 16,3, and six-core parts under 15,1 and 16,1).
2. Other Intel: take the letters after the SKU digits. `H`, `HQ`, `HK`, `QM`, `MQ`, `QE`, `EQ`, `XM`, `MX`: High. `U`, `Y`, `M`, `G1`, `G4`, `G7`, or an `m3-`/`m5-`/`m7-` brand: Low.
3. If there is no known suffix, use High for 4 or more cores and otherwise Low.
4. Exception to rule 2: a High part with only 2 cores is Low.

This differs from the reference on purpose. The reference uses core count alone, so a 15 W four-core i5-8250U (Kaby Lake family) becomes `MacBookPro14,3`, a 45 W model with a Radeon GPU. Dortania's method is to match tier first, and its table lists `14,3` for 45 W and `14,1` for 15 W. Our rule gives `14,1`.

### 3.4 Graphics role

Consider only GPUs with `enabled && usable_on_target`. Never use list position. An iGPU that this macOS cannot drive counts as absent.

| Role | Condition |
| :-- | :-- |
| `IntelIgpuOnly` | usable Intel iGPU, no usable discrete GPU |
| `IgpuPlusDgpu` | usable Intel iGPU and usable discrete GPU |
| `DgpuOnly` | usable discrete GPU, no usable Intel iGPU |
| `AmdIgpuOnly` | usable AMD iGPU (NootedRed), no usable discrete GPU |
| none | return `NoUsableGpu` |

On laptops, if a usable Intel iGPU exists, treat the role as `IntelIgpuOnly`. In most dual-GPU laptops the internal screen is wired to the iGPU and the discrete GPU is disabled. Dortania warns that a model expecting a discrete GPU can give black external screens (VERIFIED).

Also derive `legacy_dgpu = true` when the usable discrete GPU is AMD GCN older than Polaris, or NVIDIA Kepler, and no newer usable discrete GPU exists.

Why it matters (VERIFIED, Dortania): iMac models assume an Intel iGPU exists. PCs without one, including AMD CPUs, must use an iMac Pro or Mac Pro model. `iMacPro1,1` and `MacPro7,1` need Polaris, Vega or Navi to work properly.

### 3.5 Model ladders

**Algorithm**

1. Choose the ladder id from the tables below.
2. For each model in order, test `supports(model, target)`. Return the first match.
3. If none matches, return `NoNativeModel`. Do not fall back to a random or default model.

**`supports(model, target)`**

- Let `t` be `target.exact`, or else the last point release of the chosen major. Ordinary installers download the latest point release.
- Accept if `t >= model.min_macos` and `major(t) <= major(model.max_macos)`. Compare the maximum by major only: `10.x` counts as `(10, x)`, later releases as `(n)`. AppleModels stores the last known point release, which goes stale after each update.
- For `MacBookPro15,1` and `15,2`, override the minimum to 10.14.0. Their 10.13.6 support exists only in the special build 17G2112 (VERIFIED, OpenCore manual), so the normal High Sierra installer cannot be relied on.
- If `target.exact` is set and a higher rung was skipped only because its minimum is newer, continue down the ladder. If nothing remains, return `PinnedVersionTooOld`.

**Desktop, and any MiniPc whose role is not `IntelIgpuOnly`**

| Id | When | Models, first supported wins | Status |
| :-- | :-- | :-- | :-- |
| D0 | DgpuOnly, FirstGen | MacPro5,1; MacPro6,1; iMacPro1,1; MacPro7,1 | VERIFIED to 12 (Dortania Nehalem page). Later rungs UNCERTAIN |
| D1 | DgpuOnly, Sandy, Ivy, OldHedt | MacPro6,1; iMacPro1,1; MacPro7,1 | VERIFIED (Dortania Sandy, Ivy, Ivy-E pages). The iGPU must be off when this replaces an iMac model |
| D4 | DgpuOnly, any other CPU, `legacy_dgpu` | MacPro6,1; iMacPro1,1; MacPro7,1 | VERIFIED for old GCN (Dortania AMD page). UNCERTAIN for Kepler |
| D3 | DgpuOnly, Amd | MacPro7,1; iMacPro1,1 | VERIFIED (Dortania AMD page) |
| D2 | DgpuOnly, all other Intel | iMacPro1,1; MacPro7,1 | VERIFIED for HEDT (Dortania). REFERENCE-ONLY for F-series and 11th gen or newer |
| D5 | AmdIgpuOnly | iMacPro1,1; MacPro7,1 | REFERENCE-ONLY |
| P1 | IgpuPlusDgpu, Sandy | iMac12,2; MacPro6,1; iMacPro1,1; MacPro7,1 | VERIFIED to 12 (Dortania) |
| P2 | IgpuPlusDgpu, Ivy | iMac13,2; iMac15,1; MacPro6,1; iMacPro1,1; MacPro7,1 | VERIFIED to 12 (Dortania) |
| P3 | IgpuPlusDgpu, Haswell | iMac15,1; iMac17,1; iMacPro1,1; MacPro7,1 | VERIFIED (Dortania Haswell, Monterey, Ventura) |
| P4 | IgpuPlusDgpu, Broadwell | iMac17,1; iMacPro1,1; MacPro7,1 | VERIFIED (same pages) |
| P5 | IgpuPlusDgpu, Skylake | iMac17,1; iMac18,3; iMac19,1; iMac20,1 | VERIFIED to 13 (Dortania). Later UNCERTAIN |
| P6 | IgpuPlusDgpu, Kaby | iMac18,3; iMac19,1; iMac20,1 | VERIFIED to 13. Later UNCERTAIN |
| P7 | IgpuPlusDgpu, Coffee8, Coffee9 | iMac19,1; iMac18,3; iMac20,1 | VERIFIED to 15. macOS 26 rung UNCERTAIN but the only supported iMac |
| P8 | IgpuPlusDgpu, Comet, fewer than 10 cores | iMac20,1; iMac19,1; iMac18,3 | VERIFIED (Dortania Comet page). Older rungs UNCERTAIN |
| P9 | IgpuPlusDgpu, Comet, 10 or more cores | iMac20,2; iMac19,1; iMac18,3 | VERIFIED (Dortania Comet page) |

Evaluate D0, D1, D4, D3, D2 in that order. If role is `IgpuPlusDgpu` but the family is not listed, use the matching D ladder.

**Desktop, IntelIgpuOnly**

| Id | Family | Models | Status |
| :-- | :-- | :-- | :-- |
| I0 | FirstGen | iMac11,2 (Later scope) | VERIFIED (Dortania), to 10.13 only |
| I1 | Sandy | iMac12,2 | VERIFIED, to 10.13 only |
| I2 | Ivy | iMac13,1; iMac14,4 | VERIFIED, to 11 |
| I3 | Haswell | iMac14,4; iMac16,2; iMac18,1 | VERIFIED. The 13 rung needs unofficial graphics patches |
| I4 | Broadwell | iMac16,2; iMac18,1 | VERIFIED. Same note |
| I5 | Skylake | iMac17,1; iMac18,1; iMac19,1; iMac20,1 | VERIFIED to 13. Later UNCERTAIN |
| I6 | Kaby | iMac18,1; iMac19,1; iMac20,1 | VERIFIED to 13. Later UNCERTAIN |
| I7, I8, I9 | Coffee; Comet under 10 cores; Comet 10 or more | same as P7, P8, P9 | as P7 to P9 |

**MiniPc, IntelIgpuOnly**

| Id | Family | Models | Status |
| :-- | :-- | :-- | :-- |
| M1 | Sandy | Macmini5,1 (under 4 cores) or Macmini5,3 | VERIFIED, to 10.13 only |
| M2 | Ivy | Macmini6,1 (under 4 cores) or Macmini6,2; then Macmini7,1 | VERIFIED |
| M3 | Haswell | Macmini7,1; iMac18,1 | VERIFIED to 12 |
| M4 | Broadwell | iMac16,1; iMac18,1 | VERIFIED to 12 |
| M5 | Skylake | iMac17,1; iMac18,1; Macmini8,1; iMac20,1 | VERIFIED to 12. Later UNCERTAIN |
| M6 | Kaby | iMac18,1; Macmini8,1; iMac20,1 | VERIFIED to 13. Later UNCERTAIN |
| M7 | Coffee, Comet | Macmini8,1; iMac18,1; iMac20,1 | VERIFIED for 10.14 to 15 (Dortania lists it for Coffee NUCs). macOS 26 UNCERTAIN |
| M8 | IceMobile | MacBookAir9,1; MacBookPro16,2 | REFERENCE-ONLY. A laptop model on a mini PC is odd, but no Ice Lake desktop Mac exists |

**Laptop, IntelIgpuOnly** (`MBP` = MacBookPro)

| Id | Family and tier | Models | Status |
| :-- | :-- | :-- | :-- |
| L0 | FirstGen | MBP6,1 (Later scope) | VERIFIED, to 10.13 only |
| L1 | Sandy Low / High | MBP8,1 / MBP8,2 | VERIFIED, to 10.13 only |
| L2 | Ivy Low | MBP10,2; MBP11,1; MBP11,4 | VERIFIED to 11 |
| L3 | Ivy High | MBP10,1; MBP11,4 | VERIFIED to 11 |
| L4 | Haswell Low | MBP11,1; MBP11,4; MBP14,1 | VERIFIED |
| L5 | Haswell High | MBP11,4; MBP14,1 | VERIFIED |
| L6 | Broadwell Low / High | MBP12,1; MBP14,1 / MBP11,4; MBP14,1 | VERIFIED |
| L7 | Skylake Low | MBP13,1; MBP14,1; MBP15,2; MBP16,2 | VERIFIED to 13 |
| L8 | Skylake High | MBP13,3; MBP14,1; MBP15,1; MBP16,1 | VERIFIED to 13 |
| L9 | Kaby Low | MBP14,1; MBP15,2; MBP16,2 | VERIFIED to 13 |
| L10 | Kaby High | MBP14,3; MBP15,1; MBP16,1 | VERIFIED to 13 |
| L11 | Coffee8 Low | MBP15,2; MBP14,1; MBP16,2 | VERIFIED for 10.14 to 15 |
| L12 | Coffee8 High | MBP15,1; MBP14,3; MBP16,1 | VERIFIED for 10.14 to 15 |
| L13 | Coffee9 or Comet Low | MBP16,3; MBP15,2; MBP14,1; MBP16,2 | VERIFIED for 10.15 to 15 |
| L14 | Coffee9 or Comet High | MBP16,1; MBP15,1; MBP14,3 | VERIFIED from 10.15 |
| L15 | IceMobile | MacBookAir9,1; MBP16,2 | VERIFIED (Dortania Ice Lake page) |

All rungs outside the stated ranges are UNCERTAIN: the model is officially supported by that macOS, but no source confirms the pairing with that CPU.

**Laptop, other roles**

| Id | When | Models | Status |
| :-- | :-- | :-- | :-- |
| L16 | AmdIgpuOnly | MBP16,2 | REFERENCE-ONLY |
| L17 | DgpuOnly | MBP16,1 | UNCERTAIN. The reference uses 16,2. We follow Dortania's rule to match a discrete-GPU model |

**Expected results matrix** (generated from the ladders and AppleModels limits; use it as a snapshot test):

| Ladder | 10.13 | 10.14 | 10.15 | 11 | 12 | 13 | 14 | 15 | 26 |
| :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- |
| D0 | MacPro5,1 | MacPro5,1 | MacPro6,1 | MacPro6,1 | MacPro6,1 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | MacPro7,1 |
| D1, D4 | MacPro6,1 | MacPro6,1 | MacPro6,1 | MacPro6,1 | MacPro6,1 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | MacPro7,1 |
| D2, D5 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | MacPro7,1 |
| D3 | iMacPro1,1 | iMacPro1,1 | MacPro7,1 | MacPro7,1 | MacPro7,1 | MacPro7,1 | MacPro7,1 | MacPro7,1 | MacPro7,1 |
| P1 | iMac12,2 | MacPro6,1 | MacPro6,1 | MacPro6,1 | MacPro6,1 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | MacPro7,1 |
| P2 | iMac13,2 | iMac13,2 | iMac13,2 | iMac15,1 | MacPro6,1 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | MacPro7,1 |
| P3 | iMac15,1 | iMac15,1 | iMac15,1 | iMac15,1 | iMac17,1 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | MacPro7,1 |
| P4 | iMac17,1 | iMac17,1 | iMac17,1 | iMac17,1 | iMac17,1 | iMacPro1,1 | iMacPro1,1 | iMacPro1,1 | MacPro7,1 |
| P5 | iMac17,1 | iMac17,1 | iMac17,1 | iMac17,1 | iMac17,1 | iMac18,3 | iMac19,1 | iMac19,1 | iMac20,1 |
| P6 | iMac18,3 | iMac18,3 | iMac18,3 | iMac18,3 | iMac18,3 | iMac18,3 | iMac19,1 | iMac19,1 | iMac20,1 |
| P7, I7 | iMac18,3 | iMac19,1 | iMac19,1 | iMac19,1 | iMac19,1 | iMac19,1 | iMac19,1 | iMac19,1 | iMac20,1 |
| P8, I8 | iMac18,3 | iMac19,1 | iMac20,1 | iMac20,1 | iMac20,1 | iMac20,1 | iMac20,1 | iMac20,1 | iMac20,1 |
| P9, I9 | iMac18,3 | iMac19,1 | iMac20,2 | iMac20,2 | iMac20,2 | iMac20,2 | iMac20,2 | iMac20,2 | iMac20,2 |
| I1 | iMac12,2 | - | - | - | - | - | - | - | - |
| I2 | iMac13,1 | iMac13,1 | iMac13,1 | iMac14,4 | - | - | - | - | - |
| I3 | iMac14,4 | iMac14,4 | iMac14,4 | iMac14,4 | iMac16,2 | iMac18,1 | - | - | - |
| I4 | iMac16,2 | iMac16,2 | iMac16,2 | iMac16,2 | iMac16,2 | iMac18,1 | - | - | - |
| I5 | iMac17,1 | iMac17,1 | iMac17,1 | iMac17,1 | iMac17,1 | iMac18,1 | iMac19,1 | iMac19,1 | iMac20,1 |
| I6 | iMac18,1 | iMac18,1 | iMac18,1 | iMac18,1 | iMac18,1 | iMac18,1 | iMac19,1 | iMac19,1 | iMac20,1 |
| M1 (2 / 4 cores) | Macmini5,1 / 5,3 | - | - | - | - | - | - | - | - |
| M2 (2 / 4 cores) | Macmini6,1 / 6,2 | Macmini6,1 / 6,2 | Macmini6,1 / 6,2 | Macmini7,1 | Macmini7,1 | - | - | - | - |
| M3 | Macmini7,1 | Macmini7,1 | Macmini7,1 | Macmini7,1 | Macmini7,1 | iMac18,1 | - | - | - |
| M4 | iMac16,1 | iMac16,1 | iMac16,1 | iMac16,1 | iMac16,1 | iMac18,1 | - | - | - |
| M5 | iMac17,1 | iMac17,1 | iMac17,1 | iMac17,1 | iMac17,1 | iMac18,1 | Macmini8,1 | Macmini8,1 | iMac20,1 |
| M6 | iMac18,1 | iMac18,1 | iMac18,1 | iMac18,1 | iMac18,1 | iMac18,1 | Macmini8,1 | Macmini8,1 | iMac20,1 |
| M7 | iMac18,1 | Macmini8,1 | Macmini8,1 | Macmini8,1 | Macmini8,1 | Macmini8,1 | Macmini8,1 | Macmini8,1 | iMac20,1 |
| M8, L15 | - | - | MacBookAir9,1 | MacBookAir9,1 | MacBookAir9,1 | MacBookAir9,1 | MacBookAir9,1 | MacBookAir9,1 | MBP16,2 |
| L1 Low / High | MBP8,1 / 8,2 | - | - | - | - | - | - | - | - |
| L2 | MBP10,2 | MBP10,2 | MBP10,2 | MBP11,1 | MBP11,4 | - | - | - | - |
| L3 | MBP10,1 | MBP10,1 | MBP10,1 | MBP11,4 | MBP11,4 | - | - | - | - |
| L4 | MBP11,1 | MBP11,1 | MBP11,1 | MBP11,1 | MBP11,4 | MBP14,1 | - | - | - |
| L5 | MBP11,4 | MBP11,4 | MBP11,4 | MBP11,4 | MBP11,4 | MBP14,1 | - | - | - |
| L6 Low / High | MBP12,1 / 11,4 | MBP12,1 / 11,4 | MBP12,1 / 11,4 | MBP12,1 / 11,4 | MBP12,1 / 11,4 | MBP14,1 | - | - | - |
| L7 | MBP13,1 | MBP13,1 | MBP13,1 | MBP13,1 | MBP13,1 | MBP14,1 | MBP15,2 | MBP15,2 | MBP16,2 |
| L8 | MBP13,3 | MBP13,3 | MBP13,3 | MBP13,3 | MBP13,3 | MBP14,1 | MBP15,1 | MBP15,1 | MBP16,1 |
| L9 | MBP14,1 | MBP14,1 | MBP14,1 | MBP14,1 | MBP14,1 | MBP14,1 | MBP15,2 | MBP15,2 | MBP16,2 |
| L10 | MBP14,3 | MBP14,3 | MBP14,3 | MBP14,3 | MBP14,3 | MBP14,3 | MBP15,1 | MBP15,1 | MBP16,1 |
| L11 | MBP14,1 | MBP15,2 | MBP15,2 | MBP15,2 | MBP15,2 | MBP15,2 | MBP15,2 | MBP15,2 | MBP16,2 |
| L12 | MBP14,3 | MBP15,1 | MBP15,1 | MBP15,1 | MBP15,1 | MBP15,1 | MBP15,1 | MBP15,1 | MBP16,1 |
| L13 | MBP14,1 | MBP15,2 | MBP16,3 | MBP16,3 | MBP16,3 | MBP16,3 | MBP16,3 | MBP16,3 | MBP16,2 |
| L14 | MBP14,3 | MBP15,1 | MBP16,1 | MBP16,1 | MBP16,1 | MBP16,1 | MBP16,1 | MBP16,1 | MBP16,1 |
| L16 | - | - | MBP16,2 | MBP16,2 | MBP16,2 | MBP16,2 | MBP16,2 | MBP16,2 | MBP16,2 |
| L17 | - | - | MBP16,1 | MBP16,1 | MBP16,1 | MBP16,1 | MBP16,1 | MBP16,1 | MBP16,1 |

This matrix answers "which model", not "will it work". GPU and CPU compatibility checks run first and will block many cells, for example Sandy Bridge on macOS 13.

**macOS 26 model list.** VERIFIED by Apple's compatibility page, Dortania's Tahoe page and AppleModels: the only Intel models are `MacBookPro16,1`, `16,2`, `16,4`, `MacPro7,1`, `iMac20,1` and `iMac20,2`. Dortania's large SMBIOS table still says "Current" for `iMac19,1`, `iMacPro1,1`, `Macmini8,1`, `MacBookAir9,1` and `MacBookPro15,x`. That text is out of date for 26; do not import it.

**Unsupported models.** OpenCore can skip Apple's model check, either with the `-no_compat_check` boot argument (OpenCore manual) or with a board-id patch (what the reference does). V1 does neither. The reference picks a model first and patches afterwards. We pick a supported model instead, so the EFI has one less patch.

### 3.6 Hints for other modules

- `secure_boot_model`: AppleModels `AppleModelId`, lower case, or None. Models with a value have a T2 chip identity. From macOS 12, `SecureBootModel` must match the model, and `Default` does this (VERIFIED, OpenCore manual). T2 models without Apple Secure Boot do not receive normal updates (VERIFIED, Dortania Monterey page). From macOS 14.4, Dortania's Tahoe page requires RestrictEvents with `revpatch=sbvmm` and `SecureBootModel = Disabled` for updates. The config spec must resolve this.
- `needs_restrict_events`: true for `MacPro7,1`. The kext hides false memory and expansion-slot warnings (VERIFIED, RestrictEvents README). Other modules may need the kext for other reasons.
- `needs_no_touch_id`: true when the model has a Touch ID sensor and the target is at least 10.13.4 and below 10.15.7 (VERIFIED, NoTouchID README). With an unpinned 10.15 target we assume 10.15.7, so it is false. Touch ID models: `MacBookPro13,2`, `13,3`, `14,2`, `14,3`, `15,1` to `15,4`, `16,1` to `16,4`, `MacBookAir9,1` (VERIFIED, Dortania), plus `MacBookAir8,1` and `8,2` (UNCERTAIN, not in the sources read). Store this as a field in the model table, never as list positions.
- `is_mac_pro`: true if the model starts with `MacPro`. The reference enables its MCHC ACPI patch only for Intel CPUs with a model that is not a Mac Pro (REFERENCE-ONLY).

### 3.7 Own generator versus `macserial`

`macserial` is acidanthera's tool. It ships in the OpenCore release under `Utilities/macserial` and is BSD 3-Clause (VERIFIED, `build_oc.tool`, `LICENSE.txt`).

**Decision: write our own generator in Rust and do not run `macserial` in the app.** Reasons:

1. **Weak randomness on some builds.** When `arc4random` is missing, the tool uses a 32-bit xorshift seeded with the current time in whole seconds. Two people running that build in the same second get the same first result (VERIFIED in `UserPseudoRandom.c`). Dortania's Linux example output shows the matching warning. Whether the current prebuilt Windows and Linux binaries take this path is UNCERTAIN; we did not run them.
2. **It aims at the serials most likely to be real.** For each production line it emits the first copy. Its own format notes say early copies are the ones usually found valid, and later ones not (3.8).
3. **Fewer failure points.** No external process, execute permission, antivirus alert, or parsing. `macserial` also returns exit code 0 when generation fails after argument parsing.
4. It is small: about 200 lines plus a data table.

Costs: we must refresh the model data when OpenCorePkg changes, and keep the BSD notice.

If a future maintainer needs `macserial` as a fallback, call it as `macserial --num 1 --model <id>`, take stdout only, and accept only a line matching `^([0-9A-Z]{11,12}) \| ([0-9A-Z]{13,17})$`, then run every check in 3.10. Never trust the exit code alone.

Developers may use `macserial -i` and `--verify` by hand to compare decoding. This is not a CI requirement.

### 3.8 Serial and board serial algorithms

Use the operating system's cryptographic random source (`getrandom` or `OsRng`). Draw ranges without modulo bias. If the source fails, return `RandomSourceUnavailable`. Never fall back to time, a hash of the PC, or a constant.

The formats are reverse engineered by acidanthera and described in `FORMAT.md` as experimental. "VERIFIED" below means "matches acidanthera's code and notes", not "confirmed by Apple".

**Alphabet.** `B34 = 0123456789ABCDEFGHJKLMNPQRSTUVWXYZ` (34 characters, no `I` or `O`).

**Serial, 12 characters: `LLL Y W SSS PPPP`** (VERIFIED)

| Field | Value |
| :-- | :-- |
| `LLL` | first 3 characters of the model's sample serial in AppleModels. `macserial` notes that random locations reduce plausibility |
| `Y` | index `((year - 2010) mod 10) * 2 + (1 if week >= 27)` into `CDFGHJKLMNPQRSTVWXYZ` |
| `W` | index `week`, or `week - 26` when `week >= 27`, into `0123456789CDFGHJKLMNPQRTVWX`. Index 0 is never used |
| `SSS` | line and copy, below |
| `PPPP` | first 4-character entry of `AppleModelCode` |

- `year`: `MacserialModelYear` if present, otherwise a uniform choice from `AppleModelYear`.
- `week`: uniform 1 to 52. Week 53 is avoided because it is rare.

**Line and copy.** `L = S1*68 + S2*34 + S3`, with `L` from 0 to 3399 and each digit in `B34`. One line has several spellings, called copies. `S1` is the copy digit.

- `rmin(L) = 0` if `L <= 1155`, otherwise `ceil((L - 1155) / 68)`.
- `rmax(L) = min(33, floor(L / 68))`.
- For copy digit `c`: `S1 = B34[c]`, `r = L - 68c`, `S2 = B34[r / 34]`, `S3 = B34[r mod 34]`.

`macserial` picks `c = rmin(L)`. **We pick a late copy (DESIGN):** choose uniformly from all pairs `(L, c)` where `c - rmin(L) >= 8` and `c <= rmax(L)`. There are exactly 15,912 such pairs, compared with 3,400 values from `macserial`.

Reason: `FORMAT.md` reports that, for one line, valid serials are the earliest copies and later ones are normally never valid. It also records a few exceptions. So late copies are much less likely to belong to a real Mac, and Apple's page should answer "not found", the result Dortania recommends. This benefit is UNCERTAIN because the theory is not proven. It lowers risk; it does not replace the check in 3.11.

Build the pair list once as a static table, or use rejection sampling with a fixed attempt limit that returns an error.

**Board serial (MLB), 17 characters: `LLL Y WW III AA EEEE CC`** (VERIFIED)

| Field | Value |
| :-- | :-- |
| `LLL` | same location as the serial |
| `Y`, `WW` | last digit of the year and two-digit week, one week before the serial's week. Week 1 becomes week 52 of the previous year |
| `III` | from `macserial` list `MLBBlock1` (26 distinct values) |
| `AA` | from `MLBBlock2`, without `OP` (5 distinct values). `O` is outside the alphabet and always fails the checksum |
| `EEEE` | first 4-character entry of `AppleBoardCode` |
| `CC` | from `MLBBlock3` (11 values) |

**Checksum.** For length `n` and zero-based position `i`, weight is 3 if `i` and `n` have the same parity, otherwise 1. The sum of `weight * B34 index` must be divisible by 34. Any character outside `B34` fails.

Method: list all 26 x 5 x 11 = 1,430 combinations, keep those that pass, and choose uniformly. This always finishes. Across every 12-character model in our ladders, every listed year and every week from 1 to 52, between 32 and 52 combinations pass (checked by script). Zero results means corrupt data: return `ModelDataInvalid`.

Differences from `macserial`, both deliberate:

- It counts the list's repeated entries twice. We do not.
- Its week conversion has quirks: a first-half week gives the week before, but most second-half weeks give the same week, and late second-half weeks can give a board made after the Mac. We always use the week before, which fits the format notes.

**Known limit.** The MLB space is small. With `macserial`'s lists there are only about 11,000 possible MLBs for `iMacPro1,1` over five years, and about 4,400 for `iMac19,1`. Different hackintosh users therefore probably share MLBs already. `FORMAT.md` would allow any three digits for `III` and any base-34 pair for `AA`, which gives far more values, but nobody has shown how Apple's servers treat them. V1 keeps the known lists. See open question 2.

**Placeholder board codes.** AppleModels has only `0000` for `MacBookPro15,3`, `15,4`, `16,3`, `16,4`, `MacBookAir8,2`, `9,1` and `iMac20,2`. The MLB is well formed but carries no real board code. Effect on Apple services is UNCERTAIN. Add warning `PlaceholderBoardCode`. It does not affect booting.

**Older format (Later scope).** Of the models named in this spec, `iMac11,2` and `MacPro5,1` use 11-character serials and 13-character MLBs (`LL Y WW SSS PPP` and `LL Y WW IIII EEE C`). V1 returns `GenerationUnsupported` for the whole `FirstGen` family, so rows D0, I0 and L0 are documented but switched off. Note for later: `iMac11,2` has a 4-character board code with a 3-character model code, so `macserial` would build a 14-character MLB. Any implementation must check the length.

### 3.9 UUID, ROM and saving

**UUID.** Random version 4, stored upper case (VERIFIED: the OpenCore manual strongly recommends an explicit value over the PC's own). Do not derive it from the PC's real UUID.

**ROM**, in order:

1. The permanent MAC of a PCI Ethernet port.
2. The permanent MAC of a PCI Wi-Fi card.
3. Random: 6 random bytes with `byte0 = (byte0 & 0xFC) | 0x02`.

VERIFIED: Dortania recommends the PC's own network address and also accepts random bytes. Never read the current address, since Windows may randomise it. Reject addresses that are all `00` or all `FF`, have bit `0x01` set in the first byte (multicast), or have bit `0x02` set (locally administered). Ignore USB, virtual, VPN and Bluetooth adapters.

Step 3 marks the address as locally administered, so it can never equal a manufacturer-assigned address, including a real Mac's. Do not copy Dortania's other suggestion of inventing the last three bytes under an Apple prefix. That could match a real Apple device. The reference uses six plain random bytes, which may give a multicast or manufacturer-owned address.

Explain in the app that ROM uses this PC's network address and stays in the EFI, and that Apple may see it after sign-in. Offer "Use a random value instead".

**Saving (DESIGN, important).** The reference creates new values on every build. A user who rebuilds their EFI then looks like a new computer to macOS and Apple services. We must:

1. Key identities by `(pc_fingerprint, model)`.
2. On build, reuse the saved identity if it passes 3.10. Do not regenerate.
3. On model change, create an identity for the new model and keep the old one, so switching back restores it.
4. Regenerate only when the user asks, with a warning if a build has already been made.
5. Write atomically (temporary file, flush, rename) **before** writing the EFI. If saving fails, stop with `IdentityNotSaved`.
6. Store in the app's private data folder, with user-only permissions. Do not store in the project folder.
7. `pc_fingerprint` is a salted hash of stable board identifiers, kept locally. If a project is opened on another PC, make a new identity.
8. Any "share my EFI" or "get help" export must remove all four identity values and mark the EFI as not bootable until regenerated.

### 3.10 Validation before use

Reject and regenerate (limit 100 attempts, then `ModelDataInvalid`) if any of these fail:

1. Serial is 12 characters, MLB is 17, all in `B34`.
2. Serial ends with the model's code. MLB positions 11 to 14 (zero-based) equal the model's board code.
3. MLB checksum passes.
4. Decoded serial year is in `AppleModelYear`, week is 1 to 52, and line is 0 to 3399.
5. Serial and MLB are not on the **published sample list**: every `SystemSerialNumber` in AppleModels, the example values in Dortania's pages, all values in this spec, and the reference's fallback values.
6. UUID is version 4. ROM is not multicast, all-zero or all-`FF`.
7. The four values are not already saved for a different PC fingerprint.

Then `ocvalidate` runs in the config stage. It checks the model name, UUID syntax and processor type, but **not** serial or MLB (VERIFIED, `ValidatePlatformInfo.c`), so our own checks are required.

### 3.11 Responsible use: making sure the serial is not a real Mac's

What we can honestly claim: "We made this number at random. It probably does not belong to anyone, but only Apple can tell."

1. Never copy an identity from a real Mac, a forum, a sample file or another user's EFI.
2. Never generate serials in bulk, offer a serial list, or add a feature aimed at finding serials Apple accepts as valid. One PC and model gets one identity.
3. The app must not query Apple's coverage page itself. It is a page for people, reports say it uses a CAPTCHA, and sending serials would be an unrequested disclosure. Provide a **Copy number** button and an **Open Apple's page** button (`https://checkcoverage.apple.com/`). Do not put the serial in the URL.
4. Ask the user what the page said, and act as follows (VERIFIED, Dortania iServices page, which uses the same three outcomes):

| User's answer | Action |
| :-- | :-- |
| "It could not find or check this number" | Good. Set `UserConfirmedNotFound`. |
| "It shows a Mac, a purchase date or coverage" | Must not be used. Delete it, generate a new one, ask to check again. |
| "It says the purchase date is not validated" | Treat as real. Generate a new one. Dortania warns another Mac with that number may be activated later. |
| "The page did not work" | Leave as `Unchecked`. Suggest trying later. Never suggest ways around limits or CAPTCHAs. |

5. The check does not block building the EFI, because it has no effect on installing macOS. It must be on the checklist **before signing in to an Apple Account**. An unchecked identity shows a visible reminder on the final screen.
6. A user mistyping the number also produces "not found", so the copy button is the main path.
7. State clearly that a generated identity gives no warranty, coverage or ownership, and that iMessage and FaceTime may not work.

## 4. Data tables

Do not retype these. Convert them with a checked-in script, keep the source commit in the output, and include the licence notices.

### 4.1 `mac_models.json` (primary)

- **Source:** OpenCorePkg `AppleModels/DataBase/**/*.yaml`, commit `f2b0aba812becc2b66659dabead73737230d2e69`. 121 files, one model each. BSD 3-Clause.
- **Keep:** all 121 for lookup and the sample list. Mark `selectable = true` only for models in the V1 ladders.

| Output field | Source key | Notes |
| :-- | :-- | :-- |
| `id` | `SystemProductName` | |
| `board_ids` | `BoardProduct` | text or list. `iMac17,1` has three, `iMac10,1` two. Always output a list |
| `min_macos`, `max_macos` | `MinimumOSVersion`, `MaximumOSVersion` | parse to three numbers. Xserve values start with `Server ` |
| `years` | `AppleModelYear` | list |
| `preferred_year` | `MacserialModelYear` | optional. Only `MacPro5,1` has it |
| `location` | `SystemSerialNumber` | first 3 characters, or 2 if the serial has 11 |
| `sample_serial` | `SystemSerialNumber` | rejection list only. Never emit |
| `model_code` | `AppleModelCode[0]` | 3 or 4 characters |
| `board_code` | `AppleBoardCode[0]` | `000` and `0000` mean unknown: set `board_code_placeholder` |
| `secure_boot_model` | `AppleModelId` | optional, lower case |
| `cpu_examples`, `gpu_examples`, `marketing_name` | `Specifications/CPU`, `/GPU`, `/MarketingName` | for the model picker |
| `has_touch_id` | none | our own field, from 3.6 |
| `min_macos_override` | none | our own field, from 3.5 |

The converter must fail if a selectable model is missing a field, a code is not in `B34`, or code lengths do not match the format.

### 4.2 Reference model table (cross-check only)

- **Source:** `Scripts/datasets/mac_model_data.py`, symbol `mac_devices`, lines 12 to 97, **77 rows**.
- **Fields:** name; example CPU; CPU generation; discrete GPU or None; first supported version (Darwin); last supported version (Darwin, optional; blank means the newest version the program knows, from `os_data.get_latest_darwin_version`).
- **Use:** compare with 4.1 in a test. Do not ship it as the source of truth, because a blank "last" value silently marks a model as supported by every future macOS.

### 4.3 Other tables

| Output | Source | Rows |
| :-- | :-- | :-- |
| `mlb_blocks.json` | `Utilities/macserial/modelinfo.h`: `MLBBlock1`, `MLBBlock2`, `MLBBlock3`, duplicates and `OP` removed | 28, 7, 11 raw; 26, 5, 11 after |
| Year and week alphabets | same file, `AppleYearReverse`, `AppleWeekReverse` | constants, given in 3.8 |
| `cpu_families.json` | `Scripts/datasets/cpu_data.py`: `IntelCPUGenerations`, `AMDCPUGenerations` | names only; map with 3.3 |
| `ladders.json` | section 3.5 of this spec | 49 table rows |

The ladders are data, not code, so a new macOS release needs only a data update and a new snapshot. Each ladder keeps its status and source link.

## 5. Failure cases

| Code | When | Message for the user | Buttons |
| :-- | :-- | :-- | :-- |
| `NoUsableGpu` | nothing can drive a screen | "macOS can't use the graphics in this PC, so it would start to a black screen. We've stopped here to save you time." | See why; Choose another macOS |
| `NoNativeModel` | ladder ends | "This PC is too old for macOS {name}. The newest version that suits it is {best}." | Use {best}; Go back |
| `PinnedVersionTooOld` | exact release predates the model | "This PC needs macOS {needs} or later. You picked {exact}." | Use {needs} or later |
| `UnknownMacOs` | version not in our data | "We don't know this macOS version yet. Update the app, or pick another version." | Check for updates; Go back |
| `GenerationUnsupported` | `FirstGen` CPU, or an 11-character model | "PCs of this age aren't supported yet." | See supported PCs |
| `ModelDataInvalid` | bad bundled data | "Something in the app is damaged. Reinstall the app and try again. Nothing on your PC was changed." | Copy error code |
| `RandomSourceUnavailable` | OS random source failed | "Your computer couldn't create a safe random number. Restart it and try again." | Try again |
| `IdentityNotSaved` | cannot write our store | "We couldn't save this PC's Mac details, so we haven't built anything. Check that your disk isn't full." | Try again |
| warning `Uncertain` | UNCERTAIN rung | "This should work, but fewer people have tested this combination." | Continue; Details |
| warning `PlaceholderBoardCode` | code is `0000` | "macOS should install normally. iMessage and FaceTime may need extra steps." | OK |

For `NoNativeModel`, find `best` by walking the majors from newest to oldest with the same classification, rerunning GPU compatibility for each. If none works, say so and offer no button for it.

Technical codes go in an expandable "Details" area, never in the main message.

## 6. User decisions versus automatic decisions

| Decision | Who | Safe default |
| :-- | :-- | :-- |
| Mac model | App | first supported rung |
| Changing the model | User, advanced panel | off |
| Serial, MLB, UUID | App | generated once, saved |
| ROM | App, with opt-out | this PC's Ethernet address |
| Check the serial with Apple | User | `Unchecked`, with a reminder |
| Make a new identity | User | keep the current one |
| Is this a laptop? | User, only if unknown | ask, never guess |
| Use a model macOS does not support | nobody in V1 | not offered |

**What a beginner sees:** one line, for example "Your PC will appear as an iMac (2019)", with a "Why?" link. Do not show the word SMBIOS, the serial or the MLB on the main path.

**Advanced panel rules:** list only models that natively support the chosen macOS, with laptop models only for laptops and desktop models only for desktops. Exception: always include the automatic choice. Mark it "Recommended" and offer "Use recommended". Block an iMac model when the role is `DgpuOnly` or `AmdIgpuOnly`. If the macOS version changes and the manual choice is no longer supported, return to automatic and tell the user.

**Making a new identity:** "Your PC will look like a different Mac to Apple. If you've already signed in, you may have to sign in again. Make new details?" with **Keep current** (default) and **Make new details**.

## 7. Test cases

### 7.1 Model selection

Targets use the latest point release unless stated.

| # | Hardware | macOS | Expected |
| :-- | :-- | :-- | :-- |
| 1 | Desktop i5-9400F, RX 580 | 15 | D2, iMacPro1,1 |
| 2 | same as 1 | 26 | D2, MacPro7,1, `needs_restrict_events` |
| 3 | Desktop i7-9700K, UHD 630 usable, RX 580 | 14 | P7, iMac19,1 |
| 4 | same as 3 | 10.13 | P7, iMac18,3 |
| 5 | same as 3, pinned 10.14.0 | 10.14.0 | P7, iMac18,3 (iMac19,1 needs 10.14.4) |
| 6 | Desktop i5-10400, UHD 630 only, 6 cores | 26 | I8, iMac20,1 |
| 7 | Desktop i9-10900K, 10 cores, UHD 630 and RX 6600 | 13 | P9, iMac20,2, `PlaceholderBoardCode` |
| 8 | Desktop i9-12900K, iGPU not usable, RX 6800 | 15 | D2, iMacPro1,1 |
| 9 | Desktop Ryzen 5 3600, RX 570 | 12 | D3, MacPro7,1 |
| 10 | same as 9 | 10.14 | D3, iMacPro1,1 |
| 11 | Desktop Ryzen 5 3600, R9 280X (old GCN) | 12 | D4, MacPro6,1 |
| 12 | Desktop i7-4790K, iGPU usable, R9 290 | 11 | P3, iMac15,1 |
| 13 | same as 12 | 12 | P3, iMac17,1 |
| 14 | Desktop i7-3770, HD 4000 only | 11 | I2, iMac14,4 |
| 15 | same as 14, if GPU check is bypassed in the unit test | 12 | `NoNativeModel` |
| 16 | Laptop i5-8250U, Kaby Lake, 4 cores | 13 | L9, MacBookPro14,1 (not 14,3) |
| 17 | same as 16 | 14 | L9, MacBookPro15,2 |
| 18 | Laptop i7-8750H, 6 cores, GTX 1060 disabled | 15 | L12, MacBookPro15,1 |
| 19 | same as 18 | 26 | L12, MacBookPro16,1 |
| 20 | Laptop i7-9750H | 10.14 | L14, MacBookPro15,1 |
| 21 | Laptop i5-10210U, 4 cores | 15 | L13, MacBookPro16,3, `PlaceholderBoardCode` |
| 22 | Laptop i5-1035G1 | 14 / 26 | L15, MacBookAir9,1 / MacBookPro16,2 |
| 23 | Laptop Ryzen 5 5500U, Vega iGPU usable | 13 | L16, MacBookPro16,2 |
| 24 | Board "NUC8i5BEH", i5-8259U, 4 cores | 13 | M7, Macmini8,1 |
| 25 | Desktop report, board "Generic Mini", i5-8259U | 13 | MiniPc by rule 3.2.3, M7, Macmini8,1 |
| 26 | Desktop i7-6950X (Broadwell-E), RX 580 | 13 | ModernHedt, D2, iMacPro1,1 (not Broadwell) |
| 27 | case 3 with the GPU list reversed | 14 | identical to case 3 |
| 28 | Desktop i7-9700K, UHD 630 only | 15 | Desktop (not MiniPc), I7, iMac19,1 |
| 29 | Laptop i7-1165G7, no usable GPU | 15 | `NoUsableGpu` |
| 30 | Laptop i7-6700HQ | 10.14 | L8, MacBookPro13,3, `needs_no_touch_id` |
| 31 | same as 30 | 10.15 | L8, MacBookPro13,3, `needs_no_touch_id = false` |

Also test the whole matrix in 3.5 as a snapshot, and these properties:

- The chosen model always supports the target.
- Shuffling GPUs or network cards never changes the result.
- A result for macOS 26 is always in the six-model list.
- `DgpuOnly` never gives an iMac model (`iMacPro1,1` is allowed).
- Desktops never get a MacBook model. MiniPc gets one only in M8.

### 7.2 Encoding

These serials are test data. They are on the rejection list and must never be written to an EFI.

| Input | Expected |
| :-- | :-- |
| checksum of `C02733401J9JG36A8` (Dortania) | valid, weighted sum 238 |
| checksum of `C02839303QXH69FJA` (Dortania) | valid |
| checksum of `C02733401J9JG36A9` | invalid |
| checksum of `C02733401OPJG36A8` | invalid (`O`) |
| checksum of `A000000000000000Z` (reference fallback) | invalid |
| line 939, all copies, in order | `0TM 1RM 2PM 3MM 4KM 5HM 6FM 7DM 8BM 99M A7M B5M C3M D1M` |
| line 3399 | `rmin = rmax = 33`, only spelling `ZZZ` |
| number of `(L, c)` pairs with offset at least 8 | 15,912; `L` from 544 to 2855 |
| iMac19,1, 2019, week 10, line 939, copy digit 8 | serial `C02YC8BMJV3Q` |
| same, MLB candidates | 45 candidates, date part `909`, including `C029092004NLNV91M` |
| iMac20,1, 2020, week 30, line 2000, copy digit 21 | serial `C02D4MGUPN5T` |
| same, MLB candidates | 42 candidates, date part `029`, including `C020292004NPHC18C` |
| MacBookPro16,2, 2020, week 1, line 1000, copy digit 9 | serial `C02C19BEML7H` |
| same, MLB candidates | 38 candidates, date part `952` (week 52 of 2019) |

### 7.3 Identity

| Case | Expected |
| :-- | :-- |
| Random source returns an error | `RandomSourceUnavailable`, nothing written |
| Random ROM from `FF FF FF FF FF FF` | `FE FF FF FF FF FF` |
| Random ROM from `00 11 22 33 44 55` | `02 11 22 33 44 55` |
| NICs: USB Ethernet, PCI Wi-Fi `A4:B1:C1:00:00:01` | ROM `A4B1C1000001`, `PermanentMac` |
| Only NIC address is `DA:A1:19:00:00:01` (locally administered) | rejected, `RandomLocal` |
| Build twice with no change | all four values identical |
| Change model A to B to A | first A values restored |
| Project opened on another PC | new identity |
| Disk full while saving | `IdentityNotSaved`, no EFI written |
| 100,000 identities for one model | all pass 3.10; no crash; no duplicate UUIDs |
| Debug-print an identity | no serial, MLB, UUID or ROM in the text |
| Export for help | identity values absent |
| Written plist, ROM key | `<data>` decodes to exactly 6 bytes |

## 8. Version 1 scope versus later

**Version 1**

- Ladders for Sandy Bridge and newer Intel, and AMD, for macOS versions the product supports.
- Native support only. No model-check bypass.
- Own generator for 12-character serials and 17-character MLBs.
- Saved identities, manual Apple check, advanced model picker.
- Bundled data, with source commit and licences on the About page.

**Later**

- First-generation Core and the 11-character format, including `MacPro5,1`.
- Unofficial graphics patches (OpenCore Legacy Patcher) and unsupported models.
- Importing the identity from the user's own existing EFI on the same PC. Never from a real Mac.
- One EFI for several macOS versions. The model must support all of them.
- Signed data updates for new macOS releases.
- Laptops where the discrete GPU drives the screen, and `MacBookPro11,5` type choices.
- Wider MLB fields, if open question 2 is answered.

## 9. Provenance

### 9.1 OpCore Simplify (BSD 3-Clause, Copyright (c) 2024 lzhoang2601)

Commit `14a09b815a2125b6ac080542338a1117759098b8`. Used for behaviour and facts; no code copied.

| Topic | Location |
| :-- | :-- |
| Finding and running `macserial`, download retries | `Scripts/smbios.py:21-49`, `55-67` |
| Random ROM, UUID and constant fallbacks | `Scripts/smbios.py:51-53`, `69-75` |
| MCHC, RestrictEvents and NoTouchID choices | `Scripts/smbios.py:77-91` |
| Model selection per CPU, GPU and form factor | `Scripts/smbios.py:93-161` |
| Manual picker and its filter | `Scripts/smbios.py:163-236` |
| Model table | `Scripts/datasets/mac_model_data.py:12-97` |
| Darwin conversion and version list | `Scripts/datasets/os_data.py:1-35` |
| Codenames | `Scripts/datasets/cpu_data.py` |
| Board-id bypass patch when the model is unsupported | `Scripts/config_prodigy.py:47-67` |
| `CustomSMBIOSGuid` and PlatformInfo writing | `Scripts/config_prodigy.py:792`, `841-845` |
| `ProcessorType` | `Scripts/config_prodigy.py:880-887` |
| NoTouchID version limits | `Scripts/datasets/kext_data.py:1032-1043` |

### 9.2 Primary sources

| Source | Used for |
| :-- | :-- |
| [OpenCorePkg](https://github.com/acidanthera/OpenCorePkg) commit `f2b0aba8` (BSD 3-Clause): `Docs/Configuration.tex`, `AppleModels`, `Utilities/macserial/{macserial.c,macserial.h,modelinfo.h,FORMAT.md}`, `User/Library/UserPseudoRandom.c`, `Utilities/ocvalidate/ValidatePlatformInfo.c`, `Include/Apple/IndustryStandard/AppleSmBios.h`, `build_oc.tool` | formats, checksum, model data, PlatformInfo meaning |
| [Dortania OpenCore Install Guide](https://dortania.github.io/OpenCore-Install-Guide/) commit `6680f2df`: per-CPU config pages, `extras/smbios-support.md`, `extras/monterey.md`, `extras/ventura.md`, `extras/tahoe.md` | ladders |
| [Dortania iServices page](https://dortania.github.io/OpenCore-Post-Install/universal/iservices.html) commit `6efd8202` | serial check outcomes, ROM |
| [RestrictEvents README](https://github.com/acidanthera/RestrictEvents) commit `9265e787` | MacPro7,1, ProcessorType, updates |
| [NoTouchID README](https://github.com/al3xtjames/NoTouchID) | Touch ID delay range |
| Apple compatibility pages: [Sonoma](https://support.apple.com/en-us/105113), [Sequoia](https://support.apple.com/en-us/120282), [Tahoe](https://support.apple.com/en-us/122867) | supported models |

The generator must carry the OpenCorePkg licence text, and a comment naming `macserial` by vit9696 and contributors as the source of the format knowledge.

### 9.3 Problems found in the reference

1. **NoTouchID list is wrong.** `smbios.py:87` picks models by list position. Those positions now give `MacBookAir6,2`, `7,1`, `7,2`, `MacBookPro11,3`, `11,4`, and `12,1` to `15,3`. It includes Macs without Touch ID and misses `MacBookAir8,1` to `9,1`, `MacBookPro15,4` and all `16,x`. Checked by script.
2. **Constant identity on failure.** If `macserial` fails, every affected user silently gets the same serial and MLB (`smbios.py:70`, `73`). That MLB also fails the checksum.
3. **New identity on every build** (`config_prodigy.py:841-842`).
4. **ROM is not made safe.** Six plain random bytes from a non-cryptographic generator.
5. **Model chosen without checking macOS support.** It then relies on the board-id patch. Example: Lynnfield and Clarkdale on Mojave get `iMac11,x`, whose last version is High Sierra in the reference's own table. Dortania says `MacPro6,1`.
6. **GPU roles depend on list order** (`smbios.py:106`, `120`, `127`, `134`, `144`): the last GPU decides "has iGPU", the first decides "iGPU only".
7. **Core count stands in for CPU tier**, see 3.3.
8. **Discrete-GPU models for iGPU-only laptops**, such as `MacBookPro11,5`. Dortania also lists `11,4`, which has only an iGPU.
9. **Darwin mix-up.** `Macmini6,1` and `6,2` list `10.8.1` as the first Darwin version. That is a macOS number; the Darwin value would be 12.x. Harmless today, because the oldest offered version is newer.
10. **Spelling.** `acpi_guru.py:1691` looks for `MacMini8,1`, but the id is `Macmini8,1`, so its USB power values are never applied. The ACPI spec should note this.

## 10. Open questions

1. **Late copies.** Does Apple's page consistently answer "not found" for late-copy serials? A maintainer can test a few by hand. If not, revisit the offset of 8.
2. **MLB variety.** Is it safe to use any three digits and any base-34 infix? Until someone knows, keep the known lists.
3. **`0000` board codes.** Do they affect recovery download or iMessage? If so, prefer `MacBookPro15,2` over `16,3`, and `iMac20,1` over `20,2`.
4. **macOS 26 without a matching Mac.** Is `iMac20,1` best for Coffee Lake mini PCs, and `MacBookPro16,2` for four-core Coffee Lake laptops? Needs test reports.
5. **AMD laptops and APUs.** We found no NootedRed statement on models. The pages we could read did not cover it.
6. **AMD CPUs on macOS 10.15 to 15.** Dortania prefers `MacPro7,1`; the reference uses `iMacPro1,1`. We follow Dortania. Confirm by testing.
7. **`Custom` SMBIOS mode.** Confirm with the config spec that the Windows benefit outweighs Dortania's caution.
8. **Updates on T2 models from macOS 14.4.** Dortania's Monterey and Tahoe pages give different Secure Boot advice for their versions. The config spec must set the rule per version.
9. **NullEthernet.** The reference gives that device its own random address (`acpi_guru.py:2347-2349`). Should it equal our ROM when no real network card is usable?
10. **Prebuilt `macserial`.** Confirm whether current Windows and Linux builds use the time-seeded path. This affects only the wording in 3.7, not the decision.
