# 06. ACPI patching

Status: draft for implementation. Subsystem name: `acpi`.

Confidence tags used in this document:

- **VERIFIED (source)**: checked against the named primary source.
- **REFERENCE-ONLY**: seen only in OpCore Simplify (the "reference"). Treat as a hint, not as a fact.
- **UNCERTAIN**: sources disagree, or we could not check it.
- **DESIGN**: our own engineering decision or inference. It needs hardware testing, not a citation.

Source keys: **OC-DOC** is the OpenCore Configuration manual. **OC-SRC** is the OpenCore source (`OpenCoreAcpi.c`, `OcAcpiLib.c`, `DataPatcher.c`). **OC-SAMPLE** is `OpenCorePkg/Docs/AcpiSamples/Source`. **DORT-ACPI**, **DORT-INST** and **DORT-POST** are the Dortania ACPI, Install and Post-Install guides. **ACPICA** is the ACPICA source. Links are in section 11.

## 1. Purpose

Firmware describes the PC's built-in devices to the operating system in ACPI tables: one DSDT, several SSDTs and some fixed tables. Most PC tables were written for Windows, and macOS needs a few additions. This subsystem:

1. reads the PC's own ACPI tables;
2. works out which additions this PC needs;
3. writes small extra tables (`SSDT-*.aml`);
4. produces the `ACPI` section of OpenCore's `config.plist`;
5. reports, in plain language, anything it could not do.

It never flashes firmware, never replaces the DSDT, and never changes the running system.

### 1.1 The recommendation in short

| Question | Decision |
|---|---|
| How do we read the DSDT? | With our own structural AML reader in Rust. It records names, nesting and exact byte offsets. It does not execute AML. |
| How do we write SSDTs? | With our own small AML writer in Rust, from typed templates. No ASL source and no compiler at run time. |
| Do we bundle or download `iasl`? | No, neither. We use a pinned `iasl` only in our own CI, as an independent check. |
| Do we ship precompiled SSDTs? | No. Every table is generated for the PC. Each template has a fixed "golden" byte test, which gives the same assurance. |
| What if a patch cannot be made? | Each patch is all-or-nothing. If it is essential, the build stops with an explanation. If not, it is left out and reported. |

Reasons are in section 3.1.

## 2. Inputs and outputs

### 2.1 Inputs

```rust
pub struct AcpiInput {
    /// Every table we could read, in firmware order. Must include the DSDT.
    pub tables: Vec<RawTable>,
    pub source: DumpSource,
    pub hw: HwFacts,
    pub target: BuildTarget,
}

pub struct RawTable {
    pub origin: String,        // "DSDT", "SSDT3", or the imported file name
    pub bytes: Vec<u8>,        // full table including the 36-byte header
}

pub enum DumpSource { LiveWindows, LiveLinux, ImportedFolder }

pub struct HwFacts {
    pub form_factor: FormFactor,           // Desktop, Laptop, AllInOne, Nuc, Unknown
    pub cpu_vendor: CpuVendor,             // Intel, Amd
    pub cpu_gen: CpuGen,                   // enum owned by the hardware database
    pub is_hedt: bool,
    pub board_vendor: String,              // SMBIOS baseboard manufacturer
    pub pci: Vec<PciDevice>,
    /// None when no iGPU exists or it is switched off.
    pub igpu: Option<IgpuFacts>,
    pub internal_panel_on_igpu: Option<bool>,
    pub bios_version: String,
    /// True if this session was started through OpenCore, None if unknown.
    pub booted_via_opencore: Option<bool>,
}

pub struct PciDevice {
    pub segment: u16, pub bus: u8, pub device: u8, pub function: u8,
    pub vendor_id: u16, pub device_id: u16, pub class_code: u32,
    /// Path reported by the operating system, if it has one.
    pub acpi_path: Option<AcpiPath>,
    /// Root-to-device list of (device, function). Survives bus renumbering.
    pub location: Vec<(u8, u8)>,
}

pub struct IgpuFacts { pub generation: IgpuGen, pub device_id: u16, pub acpi_path: Option<AcpiPath> }

pub struct BuildTarget {
    pub macos: MacosVersion,               // lowest version this EFI must boot
    pub smbios_model: String,              // for example "iMac19,1"
    /// NVMe drives that the compatibility subsystem says macOS must not see.
    pub hide_nvme: Vec<PciDevice>,
}
```

How each platform supplies `tables` (owned by the hardware detection subsystem, but we depend on it):

- **Windows.** `GetSystemFirmwareTable('ACPI', ...)` returns **only the first** table when several share a signature, so it cannot read all SSDTs. **VERIFIED** (Microsoft Learn). ACPICA's own Windows tool reads SSDTs from the registry under `HKLM\HARDWARE\ACPI\`, in keys `SSDT`, `SSD1` ... `SSD9`, `SSDA` and so on. **VERIFIED** (ACPICA `oswintbl.c`). Use the API for single tables and the registry for SSDTs.
- **Linux.** `/sys/firmware/acpi/tables/*`. Files are readable by root only (observed on a current Linux system), so a privileged helper is needed. Ignore the `dynamic` subfolder. OpenCore can only patch tables present in the firmware's list at boot, not tables loaded later by AML.

### 2.2 Outputs

```rust
pub struct AcpiPlan {
    pub verdict: Verdict,                  // Ready, ReadyWithWarnings, Blocked
    pub files: Vec<AmlFile>,               // to EFI/OC/ACPI
    pub add: Vec<AddEntry>,                // order matters
    pub delete: Vec<DeleteEntry>,
    pub patch: Vec<PatchEntry>,            // order matters
    pub quirks: AcpiQuirks,
    pub results: Vec<PatchResult>,         // one for every rule, even "not needed"
    pub hints: AcpiHints,                  // facts for other subsystems
    pub fingerprint: AcpiFingerprint,      // see rule R0.7
}

pub struct AmlFile { pub file_name: String, pub bytes: Vec<u8>, pub sha256: [u8; 32] }

pub struct PatchResult {
    pub id: PatchId,
    pub outcome: Outcome,
    pub reason: ReasonCode,                // stable code, translated by the UI
    pub evidence: Vec<Evidence>,           // table, path, offset
    pub user_message: Option<MessageKey>,
}

pub enum Outcome {
    NotNeeded,            // checked, nothing to do
    AlreadyPresent,       // firmware already does this
    Generated,
    SkippedOptional,      // could not or should not do it; safe to go on
    Blocked,              // essential and could not be done
}

pub struct AcpiHints {
    pub pci_root: Option<AcpiPath>,
    pub lpc: Option<AcpiPath>,
    pub xhci: Vec<AcpiPath>,
    pub igpu: Option<AcpiPath>,
    pub i2c_hid_devices: Vec<AcpiPath>,
    pub ec_has_wide_fields: Tri,           // Yes, No, Unknown: feeds the ECEnabler rule
    pub rhub_disabled: bool,
    pub pci_to_acpi: Vec<(PciLocation, AcpiPath)>,
}
```

`AddEntry`, `DeleteEntry` and `PatchEntry` mirror OpenCore's schema field for field:

| Entry | Fields |
|---|---|
| Add | `Comment`, `Enabled`, `Path` |
| Delete | `All`, `Comment`, `Enabled`, `OemTableId` (8 bytes), `TableLength`, `TableSignature` (4 bytes) |
| Patch | `Base`, `BaseSkip`, `Comment`, `Count`, `Enabled`, `Find`, `Limit`, `Mask`, `OemTableId` (8 bytes), `Replace`, `ReplaceMask`, `Skip`, `TableLength`, `TableSignature` (4 bytes) |

Any other field name must be a compile error for us. **VERIFIED** (OC-DOC).

`AcpiQuirks` in version 1 is always all `false`: `FadtEnableReset`, `NormalizeHeaders`, `RebaseRegions`, `ResetHwSig`, `ResetLogoStatus`, `SyncTableIds`. All have failsafe `false`, and Dortania says to leave them alone. **VERIFIED** (OC-DOC, DORT-INST).

### 2.3 How OpenCore applies our output

These facts drive the design. All are **VERIFIED** in OC-SRC.

1. The order is Delete, then Quirks, then Patch, then Add. OC-DOC says the same in its introduction. (One sentence under the `Patch` property says "before table addition or removal"; the code shows deletion comes first.)
2. So **patches never touch the tables we add**. An added SSDT may safely contain `_OSI` even when we rename `_OSI` everywhere else.
3. Changes apply to **every** operating system started through OpenCore, including Windows. macOS-only behaviour must be written inside the tables, with `_OSI ("Darwin")`.
4. A patch with an all-zero `TableSignature` is tried on the DSDT and on every other table. `Count` and `Skip` restart for each table.
5. The search goes left to right and does not overlap. After a hit it moves on by the pattern length.
6. A patch is ignored, with a log line, if `Replace` is empty, if `Find` and `Replace` differ in length, or if `Find` and `Base` are both empty.
7. A patch that matches nothing is not an error. Booting goes on without it.
8. Added tables go at the end of the table list. An added table whose header length differs from the file size is ignored.
9. A table whose signature is `DSDT` replaces the firmware's DSDT. We must never emit one.
10. OpenCore fixes checksums after patching.

## 3. Rules and algorithms

### 3.1 Why our own reader and writer

**What the reference does.** It downloads `iasl` when it runs, turns every table into text, searches that text with string matching, pastes paths into ASL text, and compiles the result.

| Option | For | Against |
|---|---|---|
| Bundle `iasl` | Complete, trusted grammar | One binary per platform to sign and update. We would still have to scrape text. It refuses to disassemble some faulty firmware, which is why the reference carries "pre-patches". |
| Download `iasl` | Small app | Runs a downloaded program on a beginner's PC. The reference does this with no hash check, from several sources, one of which (`corpnewt/linux_iasl`) declares no licence. It also needs a blacklist for a bad release (`20260408`). Fails offline. |
| Precompiled SSDTs | Simple | The paths differ between PCs (`LPCB`, `LPC0`, `SBRG`, `PC00`). Dortania's ready-made files are in a repository with no declared licence, so we must not redistribute them. |
| **Own reader and writer** | Exact offsets, no external program, works offline, testable, tolerant of firmware mistakes | We must write and fuzz a parser. This is acceptable because we need structure only, not an interpreter. |

**`iasl` licence.** Current ACPICA sources are marked `BSD-3-Clause OR GPL-2.0-only`. **VERIFIED** (header of `aslmain.c`). Bundling would be allowed under BSD-3-Clause with the notice included. The reason to avoid it is engineering, not law.

**Rust crates looked at.**

- `acpi_tables` (rust-vmm, Apache-2.0, 0.2.1) writes AML and has Scope, Device, Method, Package, Buffer, If, Else and LogicalNot. It has no `Processor`, `CondRefOf` or `External`, and `IrqNoFlags` accepts one IRQ only. **VERIFIED** (its source). We could implement its `Aml` trait for the missing pieces, but our writer needs only about 15 constructs, so an in-house module that shares one opcode table with the reader is simpler. Do not use both.
- `acpi` (rust-osdev, MIT or Apache-2.0) is an interpreter for operating systems. We need byte offsets and tolerance, not execution.

### 3.2 R0: load and check the tables

Run in this order. Any failure is a `Blocked` result unless stated.

- **R0.1 Size and shape.** Each table is 36 bytes to 8 MiB. The length field (bytes 4 to 7, little-endian) must equal the data length. If the data is longer, cut it to the stated length and note it. If shorter, reject the table.
- **R0.2 Checksum.** All bytes must sum to 0 modulo 256. For a live dump, a bad sum is a warning, because some firmware ships that way. For an imported folder, a bad DSDT sum blocks.
- **R0.3 Exactly one DSDT.** None or several blocks.
- **R0.4 Same computer.** A build may only use tables from the PC it is for. For an imported folder, compare the accompanying report (board, BIOS version, CPU). If it cannot be compared, warn.
- **R0.5 Not already patched.** Tables captured while running through OpenCore already contain changes, and patching them twice gives wrong results. Treat the dump as patched if any of these is true:
  - `booted_via_opencore == Some(true)`;
  - an SSDT header has OEM ID `ACDT`, `DRTNIA`, `ZPSS` or our own OEM ID;
  - the tables define `XOSI`, `XPRW`, `XSTA` or `XCRS`.

  Result: `Blocked`, unless we hold an earlier clean dump with the same fingerprint. **DESIGN**. The reference only notices this in a few functions.
- **R0.6 Parse** each DSDT and SSDT (3.3). Parse MADT (`APIC`) only to list processor IDs.
- **R0.7 Fingerprint.** Store the BIOS version, and for each table its signature, OEM table ID, length and SHA-256. When the app is opened again and the BIOS version or DSDT structure has changed, tell the user to rebuild. Compare structure (names and nesting) rather than the raw hash, because firmware writes changing memory addresses into the DSDT. OC-DOC confirms that addresses can move when firmware settings, hardware or firmware versions change.

### 3.3 R1: the AML reader

#### Data model

```rust
pub struct Namespace { nodes: Vec<Node>, by_path: HashMap<AcpiPath, Vec<NodeId>> }

pub struct Node {
    pub kind: Kind,           // Scope, Device, Method, Name, Processor, PowerResource, ThermalZone,
                              // OpRegion, Field, IndexField, BankField, FieldUnit, Mutex, Event, Alias, ...
    pub path: AcpiPath,       // absolute, segments padded to 4 characters
    pub table: TableIdx,
    pub span: Range<u32>,     // first opcode byte to the end
    pub name_span: Range<u32>,// the encoded NameString
    pub body: Range<u32>,
    pub conditional: bool,    // inside If, Else, While or a Method
    pub value: Option<Const>, // for Name: integer, string, buffer or package
    pub arg_count: u8,        // for Method
    pub field: Option<FieldBits>, // region, bit offset, bit width
}
```

#### Encoding facts

Opcode values are **VERIFIED** (ACPICA `amlcode.h`). The length and name encodings match the reference parser and our own encoder tests. The UEFI Forum site refused automated access, so the engineer should check them once against ACPI 6.5, chapter 20.

| Construct | Encoding |
|---|---|
| PkgLength, 1 byte | Bits 7-6 are 00; bits 5-0 hold a length of 0 to 63 |
| PkgLength, 2 to 4 bytes | Bits 7-6 of the first byte give the number of following bytes; bits 3-0 are the low nibble; following bytes add 8 bits each, little-endian. The length **includes** the length bytes, not the opcode. |
| Name segment | 4 characters `[A-Z_][A-Z0-9_]{3}`, padded with `_` |
| Name string | Optional `\` (5C) or several `^` (5E); then 00 (null), or 1 segment, or 2E and 2 segments, or 2F, a count and that many segments |
| Containers | Scope 10; Method 14 (then name, then flags: bits 0-2 argument count, bit 3 serialised); Device 5B 82; Processor 5B 83 (name, ID byte, 4-byte address, length byte); PowerResource 5B 84 (name, byte, word); ThermalZone 5B 85 |
| Fields | OpRegion 5B 80; Field 5B 81; IndexField 5B 86; BankField 5B 87 |
| Data | Zero 00; One 01; Ones FF; Byte 0A; Word 0B; DWord 0C; QWord 0E; String 0D up to 00; Buffer 11; Package 12; VarPackage 13 |
| Other | Alias 06; Name 08; External 15; If A0; Else A1; While A2; Noop A3; Return A4; Store 70; LNot 92; LEqual 93; CondRefOf 5B 12 |

#### Algorithm

1. **Pass 1, declarations.** Walk each table from offset 36. For Scope, Device, Processor, PowerResource and ThermalZone, go inside with the new path. For Method, record the header and argument count and skip the body using its length. For If, Else and While, skip the condition, then go inside with `conditional = true`. For Field types, record each field unit with its bit offset and width.
2. **Pass 2, method bodies**, only when a rule asks. AML does not mark how many arguments a method call takes, so all argument counts from pass 1 must be known first. `External` (15) also gives argument counts.
3. **Argument table.** The operand layout of each expression opcode is a data table (section 4.2).
4. **Names.** A Scope target with a single segment and no prefix is searched for upwards through the parents. Every other declaration uses the current path. `^` removes one level. Path comparison works on whole 4-character segments, never on text suffixes. The reference compares by text suffix, so asking it for `EC` can also match names that merely end in `EC`.
5. **Local failures.** If an expression cannot be decoded, mark the smallest enclosing length-delimited block as `opaque` and go on after it. Any rule that needs an answer from an opaque block must give `Unknown`, never "not found".
6. **Limits.** Nesting at most 64 deep, nodes at most 1,000,000, no recursion without a counter, every read bounds-checked. Tables are untrusted input, so fuzz the parser. **DESIGN**
7. **Load faults.** Record duplicate static declarations of one path, and static Scopes whose target is not yet declared (R3).

#### Constant evaluation

`eval_status(device, overrides) -> Present | Absent | Unknown` reads a `_STA`:

- No `_STA` object: `Present`. **VERIFIED** (ACPICA `uteval.c`, which cites the ACPI specification).
- `Name (_STA, n)`: `Present` if bits 0 (present), 1 (enabled) and 3 (functioning) are all set, otherwise `Absent`. Check these bit meanings against ACPI 6.5, section 6.3.7.
- `Method (_STA)`: handle only `Return` of a constant, `If`/`Else`, `LEqual`, `LNot`, `LAnd`, `LOr`, a plain name used as a condition, and `_OSI ("...")`. Names take their value from `overrides`, for example `STAS = 1`; every other name is unknown. `_OSI ("Darwin")` is 1 and all other `_OSI` strings are 0. If a condition is unknown, evaluate both sides, and answer only if they agree. Anything else gives `Unknown`.

`eval_int(path)` works the same way for `_ADR`, `_UID` and `_BBN`.

### 3.4 R2: find the common anchors

- **R2.1 PCI root.** Devices whose `_HID` or `_CID` is `PNP0A08` or `PNP0A03`. Accept both the packed (EISA ID) and the string form. Dortania uses the first `PNP0A08`. **VERIFIED** (DORT-ACPI). If there are several, take the one that contains the LPC device.
- **R2.2 LPC device.** Try in order and stop at the first single static result:
  1. The operating system's path for PCI 00:1f.0 (Intel) or 00:14.3 (AMD), if it exists in the namespace.
  2. A direct child of the PCI root with `_ADR` = `0x001F0000` (Intel) or `0x00140003` (AMD).
  3. The parent of a `PNP0C09` device.
  4. A child of the PCI root named `LPCB`, `LPC0`, `LPC_`, `SBRG` or `PX40`.

  Dortania gives the Intel address and this name list. **VERIFIED** (DORT-ACPI). The AMD address is **REFERENCE-ONLY**. Choose the address by CPU vendor: the reference tries both on every PC, although its own comment says some Intel tables have another device at the AMD address. If two methods disagree, result 1 wins and we log the conflict. If only method 4 worked, mark it as low confidence.
- **R2.3 Embedded controllers.** All devices with `_HID` `PNP0C09`. An EC is "real" when it has `_HID`, `_CRS` and `_GPE` as direct children. **VERIFIED** (DORT-ACPI).
- **R2.4 iGPU.** The operating system's path, otherwise the child of the PCI root with `_ADR` = `0x00020000`.
- **R2.5 XHCI.** Match PCI class 0C0330 devices to ACPI paths by location.
- **R2.6 I2C HID devices.** Devices with `_HID` or `_CID` `PNP0C50` or `ACPI0C50`. **DESIGN**, confirm on real dumps.
- **R2.7 Static only.** An anchor marked `conditional` cannot be the target of a generated Scope. Treat it as not found.

### 3.5 R3: firmware faults that macOS cannot load

Some firmware creates a device inside an `If` block and later opens a `Scope` on it at the top level of the DSDT. The reference treats this as an error that must be repaired, and has a 2,400-line module that rewrites the DSDT bytes in place to delay the Scope. If it cannot, it stops the whole build. **REFERENCE-ONLY**. No primary source we could reach describes the macOS behaviour.

Detection: walk the static top-level declarations in order. Report every static `Scope` whose target is not a predefined root (`_SB_`, `_PR_`, `_GPE`, `_SI_`, `_TZ_`), and which was not statically declared earlier.

- **Version 1: detect and block.** Message M-05. Offer an anonymous report the user can choose to send.
- **Later:** port the repair, with its safety checks: simulate the patches, re-parse, and require an exact match with the planned result.
- **Do not** "fix" it by wrapping the block in `If (Zero)`. On Windows the target device may be real, and its contents would disappear. **DESIGN**

Duplicate declarations: the reference has four known byte patches for Gigabyte, ASRock and MSI boards (section 4.4). It applies one only if `iasl` fails on the DSDT and the pattern occurs exactly once. Our reader does not fail on duplicates. In version 1, detect duplicates, apply a known patch when its pattern occurs exactly once **and** the reader confirms the duplicate at that place, and otherwise warn. **REFERENCE-ONLY**

### 3.6 R4: what the reference's 25 patches do

"Auto" is when the reference selects the patch. "Reads" is what it takes from the tables. "V1" is our decision.

| # | Reference name | Auto when | Reads | Emits | V1 |
|---|---|---|---|---|---|
| 1 | FakeEC | Always | `PNP0C09` devices, their `_STA`, `_CRS`, `_GPE`; LPC path | `SSDT-EC`: `Device (EC)` with `_HID` `ACID0001`. Desktop: also turns off the real EC, renames `_STA`, renames `EC` to `EC0` | **Yes**, simplified |
| 2 | USBX | Always | Nothing; uses the Mac model | `SSDT-USBX` with 2 or 4 USB power values | **Yes** |
| 3 | PLUG | All except Sandy and Ivy Bridge, **including AMD** | First `Processor`; else `ACPI0007` devices and `_UID` | `SSDT-PLUG` (`plugin-type` = 1) or `SSDT-PLUG-ALT` (new Processor objects) | **Yes**, Intel only |
| 4 | RTCAWAC | AMD, or Intel Whiskey Lake and newer in its list | `ACPI000E`, `PNP0B00`, `STAS`, `_STA`, `_CRS` ranges, LPC | `SSDT-RTCAWAC`: sets `STAS`, overrides `_STA`, widens the RTC range or adds a fake RTC, plus renames | **Yes**, simplified |
| 5 | PMC | Chipset list B360 to QM370 | LPC path | `SSDT-PMC`: `PMCR`, `APP9876`, memory 0xFE000000 length 0x10000 | **Yes** |
| 6 | PNLF | Non-Surface laptop with iGPU | iGPU path; text `PNLF`; `NBCF` bytes | `SSDT-PNLF`, plus renames of `PNLF` and `NBCF` | **Yes**, no renames |
| 7 | ALS | Same as PNLF | `ACPI0008` device and `_STA` | `SSDT-ALS0`: fake light sensor, or force the real one on | **Yes**, fake only |
| 8 | IMEI | Sandy Bridge with 7-series, or Ivy Bridge with 6-series | Tries to find address 0x160000 (faulty, see 3.13) | `SSDT-IMEI` | **Yes** |
| 9 | PM (Legacy) | Sandy and Ivy Bridge | OEM table IDs `CpuPm`, `Cpu0Ist` | Two `Delete` entries | **Yes** |
| 10 | XOSI | Every laptop | `Windows ...` text in the DSDT; `OSID`, `OSIF` methods | `SSDT-XOSI`, rename `_OSI` to `XOSI`, plus `OSID` and `OSIF` | **Yes**, only with an I2C touch device |
| 11 | USB Reset | AMD, or 400-series chipsets and newer | Devices `RHUB`, `HUBN`, `URTH`, `_STA` | `SSDT-USB-Reset`: root hub off in macOS, `_STA` renames | **Yes**, narrower |
| 12 | BATP | Laptops | Bit widths in `EmbeddedControl` fields | Nothing; selects the ECEnabler kext | **Yes**, as a hint |
| 13 | Disable Devices | An unsupported PCI device exists | `_OFF`, `_PS3` for GPUs | GPU power-off, Wi-Fi hiding, NVMe hiding | **NVMe only** |
| 14 | FixHPET | Broadwell and older laptops | `PNP0103`, `_CRS`, IRQ bytes of every device | `SSDT-HPET`, `_CRS` rename, IRQ byte patches | Later (3.12) |
| 15 | GPI0 | Intel with I2C input, non-Surface | `GPI0` and `_STA` | `SSDT-GPI0` forcing `_STA` = 0x0F, plus rename | Later |
| 16 | PRW | Never automatically | Bytes `GPRW`, `UPRW`, `USWE`, `WOLE` | `SSDT-PRW` with renames to `XPRW` | Later |
| 17 | BUS0 | All Intel | SMBus device name | `SSDT-BUS0` | Later |
| 18 | MCHC | Never automatically | `MCHC` | `SSDT-MCHC` | Later |
| 19 | CMOS | Board name contains "HP " | Bytes `4701700070000108` | Shortens the RTC range to 2 for **all** systems | No |
| 20 | RMNE | Every network adapter is USB | Nothing | `SSDT-RMNE` with a random MAC | No (GPL template) |
| 21 | WMIS | Yoga WMI devices | `WQBI` method | `SSDT-WMIS`, rename | Later |
| 22 | Surface | Board name contains "SURFACE" | Nothing | `SSDT-SURFACE`: fake sensor, power, battery and touch devices | No |
| 23 | APIC | HEDT | MADT text, processor IDs | A complete replacement MADT plus deletion of the original | No, dangerous |
| 24 | RTC0 | C610/X99, C422, C62x, X299 | `PNP0B00`, `ACPI000E`, LPC | `SSDT-RTC0-RANGE` | Later (HEDT) |
| 25 | UNC | C600/X79, C610/X99 | `UNC0` | `SSDT-UNC`: `PRBM` = 0 | Later (HEDT) |

The reference has no equivalent of Dortania's `SSDT-CPUR` for AMD B550 and A520. See R5.3.

### 3.7 R5: version 1 patches

General rules for every generated table:

- **G1.** A Scope target must be a static device in the clean firmware tables.
- **G2.** Before declaring any name, check that the full path is unused in all tables. A second declaration makes the operating system reject it.
- **G3.** Outside macOS, behaviour must be unchanged: a new device returns `_STA` = 0, and an override returns the original value.
- **G4.** No executable code at the top level of a table. Put the `_OSI ("Darwin")` test inside a method.
- **G5.** One table for each patch. File names use ASCII letters, digits and hyphens, at most 32 characters.
- **G6.** Header: signature `SSDT`, revision 2, OEM ID = our constant, a unique OEM table ID, our creator ID, a correct length and checksum.

G1 to G4 are **DESIGN**. G3 follows the pattern of every OC-SAMPLE table.

#### R5.1 `SSDT-EC`: embedded controller

Why: macOS's `AppleBusPowerController` looks for a device named `EC`. On desktops the real controller does not work with Apple's `AppleACPIEC` driver, so it is hidden from macOS. On laptops it runs the battery and hotkeys, so it must stay on. **VERIFIED** (DORT-ACPI, OC-SAMPLE).

1. If a device at `<any path>.EC__` with `_HID` `PNP0C09` exists: `AlreadyPresent`. **VERIFIED** (DORT-ACPI: "No need to create an SSDT-EC").
2. Otherwise plan a fake `Device (EC)` with `_HID` `ACID0001` and `_STA` 0x0F for macOS, 0 otherwise, inside the LPC device.
3. If the LPC device is unknown, or `<LPC>.EC__` is used by something else, place it in `\_SB` instead. If `\_SB.EC__` is also used, block. The `\_SB` placement is **VERIFIED** (Dortania's `SSDT-EC-LAPTOP`).
4. **Desktop only.** For each real EC (R2.3) with **no** `_STA`, add `_STA` returning 0 for macOS and 0x0F otherwise. **VERIFIED** (OC-SAMPLE, DORT-ACPI).
5. **Desktop, real EC already has `_STA`:** add only the fake EC and leave the real one alone. **VERIFIED** (DORT-ACPI). The reference renames `_STA` here instead.
6. **Laptop:** never touch the real EC.
7. If the form factor is `Unknown`, use the laptop rules. They change less.

**Never rename `EC`, `EC0` or `H_EC`.** OC-DOC names this very rename as an example of what to avoid. The reference replaces the bytes `EC__` everywhere on desktops. Those bytes also occur inside `HEC_._STA` (test T-09), so it can corrupt an unrelated path.

UNCERTAIN: cases 1 and 5 on a desktop leave the real EC visible to macOS. OC-SAMPLE warns that `AppleACPIEC` must not load on desktops. We follow Dortania because it needs no byte patch. Record these cases so we can review them with users' results.

#### R5.2 `SSDT-USBX`: USB power

Needed on Skylake and newer, and on all AMD. Not needed on Broadwell and older. **VERIFIED** (DORT-ACPI). Skip if `\_SB.USBX` exists. Values are in section 4.3. The device sits in `\_SB`, so it does not depend on the PC.

#### R5.3 `SSDT-PLUG`: CPU power management

- **Intel Haswell and newer only.** AMD must not use it. Sandy and Ivy Bridge need another method (R5.9). **VERIFIED** (DORT-ACPI). The reference adds it on AMD.
- **Not required on macOS 12.3 and newer.** **VERIFIED** (DORT-POST). So failure to generate the basic form is `SkippedOptional` when the target is 12.3 or newer, and `Blocked` for older targets. Generate it whenever possible, because it is harmless.
- **Case A, `Processor` objects exist.** Choose the processor whose ID matches the first enabled MADT entry. If MADT is missing, choose the lowest processor ID. If that processor already has `_DSM`, skip. Emit a `_DSM` method on it (section 4.5). Dortania requires it on the first thread. **VERIFIED** (DORT-POST).
- **Case B, no `Processor` objects, only `ACPI0007` devices.** macOS does not recognise CPUs declared as devices, so new `Processor` objects are needed. **VERIFIED** (Dortania's Alder Lake article, `SSDT-PLUG-ALT` in OC-SAMPLE). For each `ACPI0007` device with a constant `_UID` from 0 to 254, in order of `_UID`:
  - declare `Processor (<name>, <uid>, 0x00000510, 0x06)` in `\_SB`, with `_HID` `ACPI0007`, `_UID` and `_STA` (0x0F for macOS, else 0);
  - put the `plugin-type` `_DSM` on the first one only;
  - take names from the first family with no clash at all: `CP00`, `PR00`, `C000`, `P000`, `CX00`, `PX00`, with the last digits replaced by the index in hexadecimal.

  If any `_UID` is not constant, or two are equal: `Blocked`. This case is essential.
- **Case C, both kinds exist:** use case A.
- **Case D, neither:** `Blocked` for targets before 12.3, else a warning.
- **AMD with only `ACPI0007` devices** (typical of B550 and A520). Dortania requires `SSDT-CPUR` on those two chipsets and says not to use it on others. **VERIFIED** (DORT-INST, "AMD Zen"). Emit case B without `_DSM`. This is **UNCERTAIN**: it is close to what the reference produces, but the published `CPUR` table is written differently and has no declared licence. Test on real B550 hardware before release. Until then, show it as experimental.

#### R5.4 `SSDT-AWAC` or `SSDT-RTC0`: system clock

Why: macOS does not support the newer AWAC clock (`ACPI000E`) and needs the older RTC (`PNP0B00`). Without it, affected PCs do not boot. **VERIFIED** (OC-SAMPLE, DORT-ACPI, DORT-INST).

Decide from the tables, never from the chipset name:

| Step | Condition | Action |
|---|---|---|
| 1 | A static `PNP0B00` evaluates to `Present` with no overrides | `NotNeeded` |
| 2 | `\STAS` exists, an RTC evaluates to `Present` with `STAS = 1`, and `\_INI` is unused | Emit `SSDT-AWAC`: `\_INI` sets `STAS` = 1 for macOS |
| 3 | No `PNP0B00` in any table | Emit `SSDT-RTC0`: fake RTC in the LPC device |
| 4 | An RTC exists but is not `Present`, and `ACPI000E` exists | Emit `SSDT-RTC0` and warn |
| 5 | An RTC exists with `Unknown` status, and there is no `ACPI000E` | `NotNeeded`, with a note |

- Steps 2 to 4 follow Dortania's method. **VERIFIED** (DORT-ACPI). Dortania says to do nothing when `ACPI000E` is absent, which gives step 5. Step 3 also covers a PC with no RTC at all; that part is **REFERENCE-ONLY**.
- `SSDT-RTC0`: `_HID` `PNP0B00`; I/O 0x70 to 0x70, alignment 1, length 8; IRQ 8; `_STA` 0x0F for macOS, else 0. **VERIFIED** (OC-SAMPLE).
- Use the first free name of `RTC0`, `RTC1`, `RTC2`.
- Never use the AWAC and RTC0 forms together.
- If steps 2 to 4 apply but the LPC device is unknown or the name check fails: `Blocked`.
- The reference widens a gap in the RTC's I/O range on any PC. Dortania describes this for X99 and X299 only. Version 1 records the gap but does not patch it.

#### R5.5 `SSDT-PMC`: NVRAM on 300-series boards

Needed for real 300-series chipsets. Without it, NVRAM does not work, and on some firmware access can freeze. Not needed on Z370 or on 400-series and newer. **VERIFIED** (OC-SAMPLE, DORT-ACPI).

Use the PCI ID of device 00:1f.0 (vendor 8086), not the marketing name:

| Device IDs | Chipset | Action |
|---|---|---|
| A303 to A30A | H310, H370, Z390, Q370, Q360, B360, C246, C242 | Generate. `Blocked` if impossible |
| A30C, A30D, A30E | QM370, HM370, CM246 (laptops) | Generate. Warn if impossible |
| 9D84 | Cannon Point-LP (8th generation U-series, Whiskey Lake) | Do not generate |
| A2C9 | Z370 | Do not generate |
| A2CA, A2CC | H310C, B365 | Do not generate |

- IDs are **VERIFIED** (pci.ids; H310C and B365 from flashrom).
- **B365 is UNCERTAIN.** Dortania lists it as needing PMC. flashrom treats A2CC and A2CA as 100/200-series parts, like Z370, and the reference leaves B365 out. We follow the silicon. Revisit if B365 users report NVRAM faults.
- **HM370 is UNCERTAIN.** Dortania's ACPI guide says it "shouldn't require this", but its 9th-generation laptop page lists PMC as required.
- **9D84:** the reference includes "Cannon Point-LP". Dortania marks 8th-generation laptops as not needing it.

Skip if `<LPC>.PMCR` exists.

#### R5.6 `SSDT-PNLF`: laptop backlight

Needed on a laptop or all-in-one whose built-in panel is driven by a supported Intel iGPU. Not needed on Intel NUCs. WhateverGreen does the rest. **VERIFIED** (DORT-ACPI, DORT-INST).

Emit `Device (PNLF)` in the iGPU device, with `_HID` `APP0002`, `_CID` `backlight`, `_UID` from the table, and `_STA` 0x0B for macOS, else 0.

| iGPU generation | `_UID` |
|---|---|
| Arrandale, Sandy Bridge, Ivy Bridge | 14 |
| Haswell, Broadwell | 15 |
| Skylake, Kaby Lake (including R, and Amber Lake) | 16 |
| Coffee Lake, Whiskey Lake, Comet Lake, Ice Lake | 19 |

**VERIFIED** (OC-SAMPLE; the sample assigns these from the iGPU device ID). Amber Lake is inferred from being a Kaby Lake graphics part. The sample also has 17, 18 and 99 for custom panels; version 1 does not use them.

- The published `SSDT-PNLF` is **GPL-2.0** (its header says so). It also contains an `_INI` that rescales the panel's PWM register. We write only the device above, from facts, and leave `_INI` out. The reference also leaves it out for Haswell and newer, but copies an adapted form for older chips.
- On 14 (Sandy and Ivy Bridge), brightness may not cover the full range without `_INI`. **UNCERTAIN**. Show M-11.
- If the iGPU's ACPI path is unknown or `PNLF` already exists there: `SkippedOptional`. Do not rename `PNLF` across all tables as the reference does.
- Leave out the `NBCF` 0 to 1 patch. **REFERENCE-ONLY**, and it changes other systems.

#### R5.7 `SSDT-ALS0`: light sensor

From macOS 10.15, an ambient light sensor device must exist for the backlight to work. **VERIFIED** (OC-SAMPLE). Generate it whenever PNLF is generated and there is no `ACPI0008` device. If one exists, do nothing. The reference forces a real sensor on; we do not. Contents: `_HID` `ACPI0008`, `_CID` `smc-als`, `_ALI` 300, one `_ALR` pair (100, 300), and the usual `_STA`.

#### R5.8 `SSDT-IMEI`

Needed when all of these are true:

- the CPU is Sandy Bridge and the chipset is 7-series (HECI device `8086:1E3A`), or the CPU is Ivy Bridge and the chipset is 6-series (`8086:1C3A`);
- the PCI root has no child with `_ADR` = `0x00160000`, under any name, and there is no `IMEI`, `HECI` or `MEI` device.

**VERIFIED** (OC-SAMPLE, DORT-ACPI). The device-id change that goes with it belongs to the DeviceProperties subsystem.

#### R5.9 Sandy and Ivy Bridge CPU tables

Delete the firmware tables `CpuPm` and `Cpu0Ist` so that macOS's older power management does not panic at boot. **VERIFIED** (DORT-INST). For each one present:

| Field | Value |
|---|---|
| All | true |
| TableSignature | `53534454` (`SSDT`) |
| OemTableId | `437075506D000000` (CpuPm) or `4370753049737400` (Cpu0Ist) |
| TableLength | 0 |

- Emit an entry only if the table exists. Use length 0. The reference writes the current length, which stops matching after a BIOS update.
- **Side effect:** this also applies to Windows when it is started through OpenCore, and it breaks turbo boost there. **VERIFIED** (DORT-POST). Show M-09.
- Dortania means this as temporary, until the user makes a power table in macOS with `ssdtPRGen`. Guiding that step is out of scope for version 1.

#### R5.10 `SSDT-XOSI`: make the firmware enable Windows-only devices

Some laptops switch on the I2C touchpad only if the system says it is Windows. OC-DOC says to avoid patching `_OSI` where possible, but accepts that laptop vendors rely on it for I2C input. **VERIFIED**. The reference applies it to every laptop. We apply it only when **all** of these are true:

1. the PC is a laptop;
2. an I2C HID device exists (R2.6);
3. some table calls `_OSI` with a string that starts with `Windows`;
4. every call to `_OSI` is inside a method. If a call is at the top level, the renamed method would be needed before our table is loaded. **DESIGN**;
5. the name `\XOSI` is unused.

Emit:

- **Patches 1 and 2 (only if needed).** Simulate patch 3. If the bytes `_OSI` occur across a segment boundary, such as `ABC_` followed by `OSID`, first rename `OSID` to `XSID` (`4F534944` to `58534944`), and `OSIF` to `XSIF` (`4F534946` to `58534946`) in the same way. The `OSID` rename is **VERIFIED** (DORT-ACPI, for Dell). `OSIF` is **REFERENCE-ONLY**.
- **Patch 3.** `5F4F5349` to `584F5349`, `Count` 0, all tables. It must come after patches 1 and 2. **VERIFIED** (DORT-INST).
- **`SSDT-XOSI`.** `Method (XOSI, 1)`: for macOS, return true when the argument equals one of a list of strings; otherwise return `_OSI (Arg0)`. The list holds the exact `Windows ...` strings found in `_OSI` calls in **all** tables, limited to those known in section 4.1. Never include `Darwin` or `Linux`.

Failure is `SkippedOptional` with M-10: the user can install with a USB mouse. OC-SAMPLE has no `XOSI` table and Dortania's has no declared licence, so write the method from this description, as a chain of `LEqual` tests or a `Match`.

#### R5.11 `SSDT-USBRHUB`: rebuild USB ports

Some firmware has a faulty USB root hub description. Turning the root hub device off for macOS makes macOS find the ports itself. **VERIFIED** (DORT-ACPI).

| PC | Action |
|---|---|
| ASUS desktop, 400-series chipset | Generate. `Blocked` if impossible: the USB installer may not be found |
| Ice Lake laptop | Generate. Warn if impossible |
| MSI desktop, 400-series | Do not generate. Offer in Help. Dortania says "potentially MSI" |
| Gigabyte or ASRock 400-series | Do not generate. **VERIFIED**: not needed |
| AMD, and Intel 500-series and newer | Do not generate. The reference does; Dortania lists AMD as not applicable |

Target: the child with `_ADR` 0 of the Intel XHCI controller (PCI 00:14.0), whatever its name.

- No `_STA` on the hub: add `_STA` returning 0 for macOS and 0x0F otherwise.
- A `_STA` exists: rename that one to `XSTA` with a targeted patch (3.8), and return the result of `XSTA` outside macOS. The reference renames it but then returns a fixed 0x0F to other systems, which breaks rule G3.
- Skip hubs that already evaluate to `Absent`.

#### R5.12 `SSDT-HIDE-NVME`

Only for drives listed in `target.hide_nvme`. Samsung PM981, PM991 and Micron 2200S drives can cause kernel panics in macOS. **VERIFIED** (DORT-INST).

Emit `_DSM` on the drive's ACPI device. For macOS, function 0 returns the buffer `03`, and other calls return `"class-code"` = `FF 08 01 00`. Otherwise return the buffer `00`. The class value is **REFERENCE-ONLY**: the aim is that Apple's NVMe driver no longer matches the drive.

- If the drive has no static ACPI device, or already has `_DSM`: `Blocked` for this method. The reference does not check for an existing `_DSM`.
- **UNCERTAIN.** Test on hardware before release. Safe fallback: ask the user to remove the drive or turn off its slot in the BIOS setup.

#### R5.13 Battery hint

Set `ec_has_wide_fields` to `Yes` if any field unit wider than 8 bits belongs to an `EmbeddedControl` region (space 3) in **any** table, not only the DSDT. The kext subsystem uses it to add ECEnabler, which lets macOS read EC fields longer than one byte. **VERIFIED** (ECEnabler README). Give `Unknown` if an EC field block is opaque. In that case the kext subsystem should add ECEnabler anyway.

### 3.8 R6: targeted renames

Used only by R5.11 in version 1. Steps to rename the segment at offset `o`, in table `t`:

1. Start with the 4 bytes at `o`. Extend right one byte at a time to at least 8 bytes, then extend left if needed. Stop at 48 bytes.
2. Do not include bytes that may change between boots: operands of `OperationRegion`, and any DWord or QWord constant. **DESIGN**, based on OC-DOC's warning that addresses are created at boot.
3. The pattern must occur exactly once in `t`, after all earlier patches have been applied.
4. Set `TableSignature` and `OemTableId` from the header of `t`. Set `Count` = 1 and `Skip` = 0. Leave `TableLength` = 0. If another table has the same signature and OEM ID, the pattern must not occur there.
5. `Find` and `Replace` have equal length and differ only in the renamed segment.
6. If no pattern fits, the patch fails.

The reference makes patterns unique in the DSDT only, then drops the table filter that its upstream SSDTTime sets. They are therefore applied to every table. Do not copy that.

### 3.9 R7: check the whole plan

Before writing any file:

1. **Simulate** OpenCore on copies of the tables: Delete, then Patch, then Add, using the rules in 2.3.
2. **Compare.** Parse the patched tables again. The only differences may be the intended names. Every replaced byte range must be a whole name segment of the expected name.
3. **Load check.** Add our tables to the namespace in order. Every Scope target must exist statically, every new name must be free, and every referenced object must exist or be defined by our own tables.
4. **No orphans.** For each rename there must be a table in the plan that provides the replacement.
5. **Files.** Parse each generated table with our reader. Length and checksum must be right, and the signature must be `SSDT`.
6. **All or nothing.** If any part of a patch fails, remove all its parts: tables, renames and deletes. The reference sets a failed table to `Enabled = false` but leaves its renames active. For XOSI that would point every `_OSI` call at a method that does not exist. This is its most dangerous fault.

### 3.10 R8: order

- `Add`: `SSDT-EC`, `SSDT-USBX`, `SSDT-PLUG` or `SSDT-PLUG-ALT`, `SSDT-AWAC` or `SSDT-RTC0`, `SSDT-PMC`, `SSDT-IMEI`, `SSDT-PNLF`, `SSDT-ALS0`, `SSDT-XOSI`, `SSDT-USBRHUB`, `SSDT-HIDE-NVME`. Our tables do not depend on each other, but a fixed order gives repeatable output.
- `Patch`: known firmware repairs (4.4), then targeted renames, then `OSID`, `OSIF` and `_OSI`.
- The same input must give identical bytes. No dates or random values in tables.

### 3.11 R9: when a patch cannot be generated

| Patch | If it is needed and fails |
|---|---|
| Tables missing, damaged or already patched | Block |
| Firmware Scope fault (R3) | Block |
| EC | Block (rare, because `\_SB` is a fallback) |
| Clock (R5.4) | Block |
| PLUG case B | Block |
| PLUG case A | Block below macOS 12.3, otherwise go on |
| PMC | Block on desktops, warn on laptops |
| RHUB | Block on ASUS 400-series, otherwise warn |
| Hide NVMe | Block, and ask the user to remove or disable the drive |
| USBX, IMEI, PNLF, ALS0, XOSI | Go on with a warning |

For a **blocked** build:

1. Do not write an EFI folder that looks finished.
2. Name the one thing that failed, in plain words, with the next step.
3. Offer in this order: read the tables again; update the BIOS or load its default settings; save a support file, with serial numbers, MAC addresses and the Windows licence table (`MSDM`) removed; and an "Import a fix made by an expert" option in advanced settings, which accepts an `SSDT` `.aml` and runs it through R7.
4. Never offer "ignore and continue" on the main path.

### 3.12 The IRQ patch, for a later version

Dortania lists the IRQ fix for laptops up to Broadwell and not for Skylake and newer. **VERIFIED** (DORT-ACPI). Its page only points to SSDTTime, so the details are **REFERENCE-ONLY**:

1. Find `PNP0103` (HPET). If it has `_CRS`, rename it to `XCRS`, and add a new `_CRS` with IRQs 0, 8 and 11 and the original memory range (default 0xFED00000, length 0x400). If there is no HPET, add a fake one in the LPC device.
2. In `IRQNoFlags` descriptors of devices named PIC, IPIC, TMR, TIMR, RTC, RTC0 or RTC1, or with `_HID` PNP0100 or PNP0B00, remove IRQs 0, 2, 8 and 11. The descriptor is `22` followed by a 16-bit mask, little-endian. The reference also lists `PNPC0000`, probably a mistake for `PNP0000`, so the interrupt controller is matched by name only.
3. These changes affect every operating system.

Our reader knows the exact offset of each descriptor, so we can use R6 instead of the reference's search for typical ending bytes. Until this exists, show M-12 on those laptops: sound may not work.

### 3.13 Faults and risks found in the reference

Do not reproduce these. Lines are in section 9.

1. **Orphaned renames and deletes** (see R7.6). The APIC patch is the worst case: if its new MADT fails to compile, the original is still deleted.
2. **Table filter lost.** Renames that are unique in the DSDT are applied to all tables.
3. **`EC__` renamed by bytes** in every table.
4. **IMEI and SMBus lookups never match.** They pass a PCI address to a function that searches `_HID`. So a second IMEI device is added even when one exists, and the SMBus table always assumes the name `SBUS`.
5. **`GPIO` is never tried.** When `GPI0` is missing, the lookup fails before the alternative is reached.
6. **Mac mini USB values never apply.** The code checks for `MacMini8,1`, but the model is spelled `Macmini8,1`, and that check is case-sensitive.
7. **GPRW and UPRW both become `XPRW`.** If a PC has both, two methods get the same name.
8. **Wrong values returned to Windows.** The USB Reset and HEDT RTC tables return a fixed 0x0F instead of the original status.
9. **XOSI strings** come from a text search of the DSDT only. Strings used in SSDTs are missed, and `Windows 2001` is considered found when only `Windows 2001 SP2` exists.
10. **AMD receives `plugin-type`**, against Dortania's advice.
11. **The HP clock patch** shortens the RTC range for every operating system.
12. **Licences.** The RMNE and PNLF templates come from GPL-2.0 files, and the WMIS sample is from a GPL-2.0 project, although the reference is distributed under BSD-3-Clause. Copying them into a permissively licensed app would be a problem.

## 4. Data tables

### 4.1 Windows `_OSI` strings

- Source: reference `Scripts/acpi_guru.py`, `self.osi_strings` (lines 34 to 57), 22 rows: Windows name and `_OSI` string.
- Target: `data/acpi/osi_strings.json`, `[{ "label": "Windows 10, version 1809", "osi": "Windows 2018.2" }]`.
- Dortania's list also has `Windows 2001 SP3`, which the reference lacks. Add it. Microsoft's `_OSI` page is the primary source; check the file against it during conversion.

### 4.2 AML operand layouts

- Source: reference `Scripts/acpi_scope.py`, `EXPRESSION_ARGS` (lines 131 to 190), 58 rows. Key: opcode. Value: ordered operand kinds. Also `SCALAR_OPCODE_SIZES` (from line 102) and `EXT_CONTAINER_SPECS` (from line 80).
- Target: a Rust `static` table, reviewed against ACPICA `psopcode.c` and ACPI chapter 20. Create the final version from those sources, and use the reference only to cross-check.

### 4.3 USB power values

| Mac model | Sleep supply | Sleep port limit | Wake supply | Wake port limit | Status |
|---|---|---|---|---|---|
| Default, and `MacPro7,1`, `iMacPro1,1`, `iMac16,x` to `iMac20,x` | 0x13EC | 0x0834 | 0x13EC | 0x0834 | VERIFIED (OC-SAMPLE) |
| `Macmini8,1` | 0x0C80 | 0x0834 | 0x0C80 | 0x0834 | REFERENCE-ONLY |
| `MacBookPro13,x` to `16,x`, `MacBookAir9,1` | none | 0x0BB8 | none | 0x0BB8 | REFERENCE-ONLY |
| `MacBook9,1` | 0x05DC | 0x05DC | 0x05DC | 0x05DC | REFERENCE-ONLY |

Property names: `kUSBSleepPowerSupply`, `kUSBSleepPortCurrentLimit`, `kUSBWakePowerSupply`, `kUSBWakePortCurrentLimit`. The reference adds no table for other models. We use the default row, which is the OpenCore sample.

### 4.4 Known firmware repairs

- Source: reference `Scripts/acpi_guru.py`, `self.pre_patches` (lines 58 to 83), 4 rows: name, comment, find, replace. We checked that each pair has equal length: 27, 25, 20 and 12 bytes.
- Target: `data/acpi/firmware_repairs.json`, `{ id, vendor, comment, find_hex, replace_hex, require_count: 1 }`.

### 4.5 Golden tables

Made with a separate small encoder, using OEM ID `EFIAPP`, creator ID `EFIA` and creator revision 1 as **placeholders**. A second small walker confirmed the lengths, nesting and checksums of all of them. **They have not been compiled or disassembled with `iasl`. That is a CI task** (T-20).

`SSDT-EC` for `\_SB.PCI0.LPCB`, OEM table ID `EC`, OEM revision 0x1000, 104 bytes:

```
53 53 44 54 68 00 00 00 02 3B 45 46 49 41 50 50 45 43 00 00 00 00 00 00
00 10 00 00 45 46 49 41 01 00 00 00 10 43 04 5C 2F 03 5F 53 42 5F 50 43
49 30 4C 50 43 42 5B 82 30 45 43 5F 5F 08 5F 48 49 44 0D 41 43 49 44 30
30 30 31 00 14 1B 5F 53 54 41 00 A0 10 5F 4F 53 49 0D 44 61 72 77 69 6E
00 A4 0A 0F A1 03 A4 00
```

`SSDT-AWAC`, OEM table ID `AWACSTAS`, OEM revision 0, 67 bytes:

```
53 53 44 54 43 00 00 00 02 49 45 46 49 41 50 50 41 57 41 43 53 54 41 53
00 00 00 00 45 46 49 41 01 00 00 00 10 1E 5C 00 14 1A 5F 49 4E 49 00 A0
13 5F 4F 53 49 0D 44 61 72 77 69 6E 00 70 01 53 54 41 53
```

`SSDT-PLUG` for `\_SB.PR00`, OEM table ID `CPUPLUG`, OEM revision 0x3000, 102 bytes:

```
53 53 44 54 66 00 00 00 02 8B 45 46 49 41 50 50 43 50 55 50 4C 55 47 00
00 30 00 00 45 46 49 41 01 00 00 00 10 41 04 5C 2E 5F 53 42 5F 50 52 30
30 14 34 5F 44 53 4D 04 A0 28 5F 4F 53 49 0D 44 61 72 77 69 6E 00 A0 08
92 6A A4 11 03 01 03 A4 12 10 02 0D 70 6C 75 67 69 6E 2D 74 79 70 65 00
01 A4 11 03 01 00
```

Others, all with `PCI0` and `LPCB`:

| Table | OEM table ID, revision | Bytes | SHA-256 |
|---|---|---|---|
| EC, with a real `H_EC` turned off (override scope first) | `ECOFF`, 0x1000 | 153 | `9f2e6cfac29eac9c05ce6241cf0b6681c523df15ff959b2f42682575309ba910` |
| USBX, default values | `USBX`, 0x1000 | 216 | `20cbfc451133aba1d42b50d127a9b26f1ba1bb91482eee96f3882e844fd7d31f` |
| PMC | `PMCR`, 0x1000 | 123 | `df88ba63bd516f3a6022c7a49f3b58803f90449cda333b0709452747bdbc7e4d` |
| PNLF, `GFX0`, `_UID` 19 | `PNLF`, 0 | 123 | `340a544f05e86411b2d56902266841ba31c10952028157eb31aee0e062164999` |
| RTC0 | `RTC0`, 0 | 122 | `f30de96efccee13cd9bb298e9403db2287979ddf6cb1b591c48806ca8542302c` |
| IMEI | `IMEI`, 0 | 93 | `8e559f74b3b135dcb821cfc19f5816f956db490753a8352c5c188faf6402eb9b` |
| ALS0 | `ALS0`, 0 | 133 | `d71472b5ef95b43fe5b7c3b7ba9c5136f862bc378e73aabdcb1332784e9933db` |
| RHUB, hub without `_STA` | `USBRHUB`, 0x1000 | 85 | `c95d61759fb1c6f94ddb840985ffa49559c37846278245ac332ad3ab72cc0b61` |
| RHUB, calling `XSTA` | `USBRHUB`, 0x1000 | 107 | `4a91eb47362bee767904ed0655fbc6de5bfaf7bda9251688a5b783e79fd319b2` |

Conventions behind these bytes:

- PkgLength uses the fewest bytes, and integers use the shortest form.
- Scope names start with `\`. A name inside its own Scope is a single segment.
- Members of each device are written in the order given in R5. PMC is `_HID`, `_STA`, `_CRS`; RTC0 is `_HID`, `_CRS`, `_STA`; USBX is `_ADR`, `_DSM`, `_STA`.
- `_STA` is `If (_OSI ("Darwin")) { Return (x) } Else { Return (y) }`.
- The end tag of a resource template is `79 00`.
- Calling a method with no arguments and reading a Name have the same encoding, so the `XSTA` form does not depend on the original's type.
- We emit no `External` records. They only help disassemblers. If `iasl` shows unclear output without them, reconsider.

## 5. Failure cases and messages

The main text must not contain "ACPI", "DSDT" or "SSDT". Show those only under "Technical details".

| ID | Case | Message |
|---|---|---|
| M-01 | Tables cannot be read | "We couldn't read your PC's hardware description. Close the app, open it again as administrator, and choose Try again." |
| M-02 | Damaged tables | "The hardware description we read is incomplete. Restart your PC and scan again. If this keeps happening, update your BIOS from the manufacturer's website." |
| M-03 | Already patched | "Your PC was started through OpenCore, so we can't see its original settings. Restart, pick Windows directly from your PC's boot menu, then scan again." |
| M-04 | Tables from another PC | "These files seem to come from a different computer. An EFI must be made on, or for, the exact PC that will use it. Scan this PC instead." |
| M-05 | Firmware Scope fault | "Your motherboard's firmware has a fault that macOS can't handle, and we can't repair it safely yet. Check for a BIOS update. You can also send us a report so we can add support." |
| M-06 | Clock cannot be fixed | "macOS needs a type of system clock that we couldn't set up on this PC. Without it, macOS won't start, so we stopped here. Nothing on your PC was changed." |
| M-07 | Processor layout unknown | "We couldn't describe your processor to macOS in a way it understands. macOS wouldn't start, so we stopped here." |
| M-08 | Drive cannot be hidden | "Your {drive} can crash macOS, and we can't hide it automatically. Remove it, or turn off its slot in your BIOS settings, then scan again." |
| M-09 | CPU tables removed | "If you also use Windows, start it from your PC's own boot menu, not from the OpenCore menu. Otherwise your processor may run slower in Windows." |
| M-10 | Touchpad fix not possible | "Your touchpad may not work in macOS at first. Keep a USB mouse nearby for the installation." |
| M-11 | Backlight uncertain | "macOS should start normally, but the screen brightness control may be limited on this laptop." |
| M-12 | Older laptop, no IRQ fix | "macOS should start, but sound may not work on this laptop yet." |
| M-13 | BIOS changed since the build | "Your BIOS has changed since this EFI was made. Build it again before you next start macOS." |
| M-14 | High-end desktop | "Your PC uses a high-end desktop or server platform. We don't support these yet, because a wrong setup can stop macOS from starting." |
| M-15 | Real internal error in R7 | "We found a problem in our own result, so we didn't save it. This is our fault, not yours. Please send us the report." |

## 6. Decisions: automatic and by the user

| Decision | Who | Default |
|---|---|---|
| Which patches are needed | Automatic | From R5 |
| Every byte patch and device path | Automatic | Shown only in "Technical details" |
| Go on when an optional fix failed | User | Go on, after reading the message |
| Go on when an essential fix failed | Nobody | Stop |
| Laptop or desktop, when detection is unclear | User, one question with pictures | Laptop rules (safer) |
| Is this EFI for this PC or another one? | User | This PC |
| Also using Windows on this PC? | User | Assume yes, and show M-09 where relevant |
| Turn the touchpad fix off | User, advanced | On when R5.10 allows it |
| USB root hub reset outside the rules | User, Help page only | Off |
| Import a table from an expert | User, advanced | Off; must pass R7 |
| Send a report about unsupported firmware | User | Off; ask each time and show what is sent |

## 7. Test cases

Fixtures are small tables written as ASL in `tests/fixtures/*.dsl`, compiled once by the pinned CI `iasl` and committed as `.aml`. Do not commit users' real DSDTs without consent.

| ID | Input | Expected |
|---|---|---|
| T-01 | Encode lengths with bodies of 62 and 63 bytes | `3F` and `41 04`. The length counts itself: 62 + 1 = 63, and 63 + 2 = 65 |
| T-02 | EISA IDs | `PNP0B00` is `0C 41 D0 0B 00`; `APP9876` is `0C 06 10 98 76`; `APP0002` is `0C 06 10 00 02` |
| T-03 | Desktop, `\_SB.PCI0.LPCB`, no `PNP0C09` | `SSDT-EC` equals the 104-byte golden table; no patches |
| T-04 | Desktop, real EC `H_EC` without `_STA` | Hash of `ECOFF` in 4.5; no patches |
| T-05 | Laptop, same tables as T-04 | The 104-byte golden table; `H_EC` untouched |
| T-06 | Desktop, real EC `H_EC` with a `_STA` method | The 104-byte golden table only |
| T-07 | Any PC, `PNP0C09` named `EC` | EC result `AlreadyPresent`; USBX still generated on Skylake and newer |
| T-08 | `<LPC>.EC__` is an OperationRegion | Fake EC placed in `\_SB` |
| T-09 | Bytes `2E 48 45 43 5F 5F 53 54 41` (`HEC_._STA`), replace `EC__` with `EC0_` | Simulator reports a hit across segments and rejects it. An unchecked replacement would give `2E 48 45 43 30 5F 53 54 41` |
| T-10 | AWAC `_STA`: `If (STAS == 0) Return (0x0F) Else Return (0)`. RTC `_STA`: `If (STAS == 1) Return (0x0F) Else Return (0)` | Step 2; the 67-byte golden table |
| T-11 | As T-10, but `\_INI` exists | Step 4; `SSDT-RTC0` with a free name, and a warning |
| T-12 | RTC without `_STA`, AWAC present | `NotNeeded` |
| T-13 | No `PNP0B00`, LPC unknown | `Blocked`, M-06, and no EFI written |
| T-14 | LPC ID A305 (Z390); A2C9 (Z370); A2CC (B365) | PMC generated; not needed; not needed |
| T-15 | 16 `ACPI0007` devices, `_UID` 0 to 15, no `Processor`, Intel | 16 Processor objects `CP00` to `CP0F`; `_DSM` on `CP00` only |
| T-16 | As T-15, but one `_UID` is a method that reads a field | `Blocked`, M-07 |
| T-17 | Laptop with `PNP0C50`; `_OSI ("Windows 2015")` in the DSDT and `_OSI ("Windows 2013")` in an SSDT | XOSI list holds exactly those two; one patch `5F4F5349` to `584F5349` |
| T-18 | As T-17, but one `_OSI` call at the top level of the DSDT | XOSI `SkippedOptional`; no `_OSI` patch in the plan |
| T-19 | Force the XOSI writer to fail | Neither the table nor any `_OSI`, `OSID` or `OSIF` patch is in the plan |
| T-20 | CI: every golden table through `iasl -d`, then recompile | No errors; the same body apart from the header and `External` records |
| T-21 | Ivy Bridge with `CpuPm` only | One Delete entry, `OemTableId` `437075506D000000`, `TableLength` 0; M-09 |
| T-22 | Dump containing an SSDT with OEM ID `ACDT` | `Blocked`, M-03 |
| T-23 | `If (X) { Device (\_SB.ABCD) {} }`, then a top-level `Scope (\_SB.ABCD)` | `Blocked`, M-05 |
| T-24 | ASUS Z490, `RHUB` without `_STA`, path `\_SB.PCI0.XHC.RHUB` | 85-byte RHUB table by hash |
| T-25 | As T-24, but `RHUB` has `_STA` | One patch with `Count` 1, `TableSignature` `DSDT` and a unique pattern; the 107-byte table |
| T-26 | Live dump in which one SSDT has a wrong checksum | Warning only; rules still run |
| T-27 | Random and cut-off tables (fuzzing) | No panic, no hang, bounded memory |
| T-28 | Run the same input twice | Identical output bytes |

Hardware tests needed before release: one PC of each kind in section 8.1, checking that macOS starts, Windows still starts through OpenCore, and sleep works.

## 8. Scope

### 8.1 Version 1

| Platform | Possible ACPI output |
|---|---|
| Desktop, Haswell and Broadwell | EC, PLUG |
| Desktop, Skylake and Kaby Lake | EC, USBX, PLUG |
| Desktop, Coffee Lake (300-series) | EC, USBX, PLUG, AWAC or RTC0, PMC |
| Desktop, Comet Lake (400-series) | EC, USBX, PLUG, AWAC or RTC0, RHUB (ASUS) |
| Desktop, Alder Lake and newer | EC, USBX, PLUG-ALT, AWAC or RTC0. Marked experimental |
| Desktop, Sandy and Ivy Bridge | EC, IMEI if mixed, CPU table deletes |
| Desktop, AMD Zen | EC, USBX, RTC0 if missing. B550 and A520: Processor objects, experimental |
| Laptop, Haswell to Ice Lake | The matching desktop list, plus PNLF, ALS0, XOSI if I2C, the battery hint, and RHUB on Ice Lake |
| Laptop, Sandy and Ivy Bridge | EC, IMEI if mixed, CPU table deletes, PNLF, ALS0 |

Hiding an NVMe drive can apply to any row. Whether macOS supports a platform at all is decided by the compatibility subsystem, not here.

Version 1 contains only these binary patches: `_OSI` (with `OSID` and `OSIF`), one targeted `_STA` rename for the USB hub, and the four known firmware repairs. Everything else is an added table.

### 8.2 Later, in suggested order

1. Repair of firmware Scope faults (R3), if reports show it is common.
2. IRQ patch for Broadwell and older laptops (3.12).
3. HEDT: `SSDT-UNC` for X79, C602, X99 and C612, and `SSDT-RTC0-RANGE` for X99 and X299. **VERIFIED** as required (DORT-ACPI). Until then show M-14.
4. Instant wake (GPRW or UPRW). Dortania says to confirm the problem first, so this belongs in a "fix sleep" helper after installation. Use a different new name for each method.
5. Turning off a laptop's discrete GPU to save battery. Dortania calls this post-install work. For installation, `-wegnoegpu` or the `disable-gpu` property is enough. **VERIFIED** (DORT-INST).
6. `SSDT-SBUS-MCHC`: not needed for installation. **VERIFIED** (DORT-ACPI).
7. GPI0: Dortania changes the firmware variable that controls the device rather than forcing `_STA`.
8. RTC range repair on normal desktops, YogaSMC's WMI fix (our own code), and panel-specific backlight values.

### 8.3 Not planned

- Replacing the MADT (the reference's APIC patch). A mistake can stop every operating system from starting through OpenCore.
- The HP clock patch. OpenCore's `DisableRtcChecksum`, or RTCMemoryFixup, is Dortania's route. **VERIFIED** (DORT-POST).
- Null Ethernet and Surface tables, unless rewritten from scratch with a clear need.
- Replacing the DSDT.

### 8.4 Suggested modules

`acpi::table` (headers), `acpi::aml::{opcodes, reader, eval, writer}`, `acpi::anchors`, `acpi::rules::*` (one file for each patch), `acpi::rename`, `acpi::simulate`, `acpi::plan`. The rules must be pure functions of `AcpiInput`, with no file or network access.

## 9. Provenance

OpCore Simplify is Copyright (c) 2024 lzhoang2601, BSD 3-Clause. Much of its ACPI code comes from CorpNewt's **SSDTTime** (MIT, Copyright (c) 2019 CorpNewt): `acpi_guru.py` line 1 and `dsdt.py` line 1 name the exact upstream versions. Credit both. Record the commit of the local clone when converting data; we did not read it for this spec.

All paths are in `Scripts/`:

| Topic | Location |
|---|---|
| List of patches | `datasets/acpi_patch_data.py`, `patches` (25 entries) |
| Automatic selection | `acpi_guru.py:3232-3311` |
| Loading tables and pre-patches | `acpi_guru.py:58-83`, `111-272` |
| `_STA` inspection, LPC search | `acpi_guru.py:289-351`, `353-392` |
| CPU | `acpi_guru.py:402-573` |
| IRQ and HPET | `acpi_guru.py:575-966` |
| AWAC and RTC | `acpi_guru.py:968-1228` |
| EC | `acpi_guru.py:1230-1452` |
| Writing and compiling tables | `acpi_guru.py:1462-1484` |
| Patch entries (table filter lost) | `acpi_guru.py:1486-1505` |
| IMEI, MCHC, SMBus | `acpi_guru.py:1508-1643` |
| USB power values | `acpi_guru.py:1645-1722` |
| Light sensor | `acpi_guru.py:1724-1815` |
| Disabled devices | `acpi_guru.py:1848-2038` |
| Backlight | `acpi_guru.py:2040-2216` |
| GPIO, PMC, HP clock, Null Ethernet | `acpi_guru.py:2218`, `2262`, `2335`, `2347` |
| HEDT detection, RTC, uncore | `acpi_guru.py:2420-2518`, `2641-2692` |
| Instant wake | `acpi_guru.py:2520-2639` |
| XOSI | `acpi_guru.py:2694-2755` |
| Surface, battery fields | `acpi_guru.py:2757`, `2887-3013` |
| Table deletes, MADT | `acpi_guru.py:3015-3082`, `3198-3210` |
| USB hubs, WMI | `acpi_guru.py:3084-3196` |
| `iasl` download, text parsing, unique patterns | `dsdt.py:20-42` and `346-500`, `133-344`, `703-777` |
| AML parser and Scope repair | `acpi_scope.py` (whole file); entry point `generate_scope_patches`, line 323 |
| How results reach `config.plist` | `OpCore-Simplify.py:208-234` (repository root) |

Chipset and CPU list slices used by the selection rules were resolved by reading `datasets/chipset_data.py` and `datasets/cpu_data.py`.

Licences that affect us:

| Item | Licence | Consequence |
|---|---|---|
| OpenCorePkg samples, except PNLF | BSD-3-Clause | May be used with credit |
| `SSDT-PNLF.dsl` | GPL-2.0 in its header | Do not copy code |
| RehabMan Null Ethernet `SSDT-RMNE.dsl` | GPL-2.0 or later | Do not copy code |
| YogaSMC samples | GPL-2.0 | Do not copy code |
| Dortania guides and compiled tables | None declared on GitHub | Do not redistribute; link to them |
| SSDTTime | MIT | May be used with credit |
| ACPICA (`iasl`) | BSD-3-Clause or GPL-2.0-only | Used in CI only |

This is an engineering reading of the licence texts, not legal advice.

## 10. Open questions

1. **Scope faults.** Which macOS versions fail on them, and how many boards are affected? This decides whether R3 can stay a block.
2. **AMD B550 and A520.** Are Processor objects without `_DSM` enough? Needs hardware.
3. **B365 and HM370.** Do they need `SSDT-PMC`?
4. **Desktop EC with its own `_STA`, or named `EC`.** Is leaving it visible safe on current macOS versions?
5. **NVMe hiding.** Does the class-code method work on current macOS versions, and does it affect sleep?
6. **Sandy and Ivy Bridge backlight** without the PWM setup. How limited is it?
7. **RTC step 4.** Can a fake RTC conflict with a real one whose status we could not read?
8. **`External` records.** Should we emit them for people who inspect our tables?
9. **OEM ID and creator ID.** They depend on the product name. All golden bytes and hashes must be regenerated when it is chosen.
10. **MSI 400-series boards.** Do they need the USB hub reset?

## 11. Sources

- OpenCore manual: <https://github.com/acidanthera/OpenCorePkg/blob/master/Docs/Configuration.tex>
- OpenCore source: `Library/OcMainLib/OpenCoreAcpi.c`, `Library/OcAcpiLib/OcAcpiLib.c`, `Library/OcMiscLib/DataPatcher.c` in <https://github.com/acidanthera/OpenCorePkg>
- OpenCore samples: <https://github.com/acidanthera/OpenCorePkg/tree/master/Docs/AcpiSamples/Source>
- Dortania, Getting Started With ACPI: <https://dortania.github.io/Getting-Started-With-ACPI/>
- Dortania, Install Guide: <https://dortania.github.io/OpenCore-Install-Guide/>
- Dortania, Post-Install: <https://dortania.github.io/OpenCore-Post-Install/>
- Dortania, Alder Lake: <https://dortania.github.io/hackintosh/updates/2022/01/09/alder-lake.html>
- ACPICA: <https://github.com/acpica/acpica>
- `GetSystemFirmwareTable`: <https://learn.microsoft.com/en-us/windows/win32/api/sysinfoapi/nf-sysinfoapi-getsystemfirmwaretable>
- PCI IDs: <https://pci-ids.ucw.cz/>; flashrom `chipset_enable.c`: <https://github.com/flashrom/flashrom>
- ECEnabler: <https://github.com/1Revenger1/ECEnabler>
- `acpi_tables`: <https://github.com/rust-vmm/acpi_tables>; `acpi`: <https://github.com/rust-osdev/acpi>
- SSDTTime: <https://github.com/corpnewt/SSDTTime>
- ACPI Specification 6.5, chapter 20 (not reachable by automated access when this was written): <https://uefi.org/specs/ACPI/6.5/20_AML_Specification.html>

All were read in December 2026.
