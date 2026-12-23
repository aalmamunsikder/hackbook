# 01 - Hardware detection

Status: draft for implementation. Written 2026-12-22. British English.

Target crate: `engine-hw` (suggested name), a pure Rust library with no UI dependency, plus one small elevated helper binary.

Each important rule carries a tag:

- **VERIFIED (source)** - checked against a primary source, named in brackets. Source keys (`[MS-…]`, `[KERNEL-…]`) are listed in section 9.
- **REFERENCE-ONLY** - seen only in OpCore Simplify or Hardware Sniffer. Plausible, not independently confirmed.
- **UNCERTAIN** - our own design judgement or an unconfirmed fact. Needs a test on real hardware.
- **OBSERVED** - seen on one Linux 7.0 laptop while writing this. True there, not proven everywhere.

---

## 1. Purpose

Find out what is inside the PC, without running any third-party executable, and hand the rest of the engine one typed `HardwareProfile` plus a copy of the PC's ACPI tables.

Replaces: Hardware Sniffer (a separate Windows program that OpCore Simplify downloads and runs) and `acpidump.exe`.

Principles:

1. **Never guess silently.** A field we could not read is `Unknown`, never a comfortable default. Hardware Sniffer reports "UEFI" and "Secure Boot: Disabled" when it cannot tell; we must not copy that.
2. **Read only.** Detection writes nothing to firmware, registry, disks or sysfs.
3. **Least privilege.** The app runs as a normal user. Only the ACPI step may ask for administrator rights, once, with an explanation.
4. **Identify by numeric ID, not by name.** Device names are translated by Windows and change with drivers. Names are for display only.
5. **Collect no personal identifiers** (section 3.12).

Out of scope: deciding whether a device works in macOS, choosing kexts, SMBIOS, quirks or patches. This spec only supplies facts.

---

## 2. Inputs and outputs

### 2.1 Inputs

| Input | When |
|---|---|
| The live PC (Windows 10/11 x64, or Linux x86-64) | Default |
| A Hardware Sniffer `Report.json`, optionally with its `ACPI` folder | User picks "I already have a report" |
| A `profile.json` previously exported by our app, with its `ACPI` folder | User is preparing the USB stick on a different PC |

### 2.2 Entry points

```rust
pub fn detect(opts: DetectOptions, progress: &dyn ProgressSink) -> Result<Detection, DetectError>;
pub fn dump_acpi(progress: &dyn ProgressSink) -> Result<AcpiTableSet, AcpiError>; // may elevate
pub fn import_sniffer_report(json: &[u8], acpi_dir: Option<&Path>) -> Result<Detection, ImportError>;
pub fn import_profile(json: &[u8], acpi_dir: Option<&Path>) -> Result<Detection, ImportError>;

pub struct Detection { pub profile: HardwareProfile, pub questions: Vec<Question>, pub issues: Vec<Issue> }
```

`detect` never elevates. The UI calls `dump_acpi` as a second step so it can explain the prompt first.

### 2.3 Canonical types

Serialised with `serde`, `camelCase` keys, enums as strings. TypeScript types are generated from these definitions, never written by hand.

```rust
/// Any fact that matters to a boot decision.
pub enum Fact<T> {
    Known { value: T, source: Source, confidence: Confidence },
    Unknown { reason: UnknownReason },
}
pub enum Confidence { Measured, Inferred, UserConfirmed, Imported }
pub enum UnknownReason { NotExposed, AccessDenied, ReadFailed, Conflict, NotInTable, NotInReport }
pub struct Source(pub Cow<'static, str>);   // short tag, e.g. "GetFirmwareType", "sysfs:dmi"

pub struct HardwareProfile {
    pub schema_version: u32,                // starts at 1
    pub collection: CollectionInfo,
    pub system: SystemInfo,
    pub firmware: FirmwareInfo,
    pub cpu: CpuInfo,
    pub gpus: Vec<Gpu>,                     // stable order, see 3.5
    pub monitors: Vec<Monitor>,
    pub audio: Vec<AudioDevice>,
    pub network: Vec<NetworkDevice>,
    pub storage: Vec<StorageController>,
    pub usb_controllers: Vec<PciFunction>,
    pub bluetooth: Vec<BluetoothDevice>,
    pub input: Vec<InputDevice>,
    pub sd_readers: Vec<PeripheralDevice>,
    pub biometric: Vec<PeripheralDevice>,
    pub pci: Vec<PciFunction>,              // EVERY PCI function; other lists refer to it by key
    pub acpi_devices: Vec<AcpiDevice>,      // present ACPI devices, by HID
}

pub struct CollectionInfo {
    pub origin: Origin,                     // LiveWindows | LiveLinux | SnifferWindows | SnifferLinux | SnifferUnknown | OwnProfile
    pub app_version: String,
    pub collected_at: Option<String>,       // RFC 3339, UTC
    pub environment: EnvironmentFlags,
}
pub struct EnvironmentFlags {
    pub virtual_machine: Option<String>,    // product name when sure
    pub booted_through_opencore: Tri,       // Yes | No | Unknown
    pub windows_pe: bool,
    pub real_mac: bool,
}

pub struct SystemInfo {
    pub system_manufacturer: Option<String>, pub system_model: Option<String>, pub system_family: Option<String>,
    pub board_manufacturer: Option<String>,  pub board_model: Option<String>,
    pub display_name: String,               // 3.2
    pub form_factor: Fact<FormFactor>,
    pub chipset: Fact<Chipset>,
}
pub enum FormFactor { Desktop, AllInOne, MiniPc, Laptop, Tablet, Server }
impl FormFactor { pub fn is_portable(&self) -> bool { /* Laptop | Tablet */ } }

pub struct Chipset {
    pub name: String,                       // vocabulary of chipset table, e.g. "Z390", "B550", "500 Series"
    pub precision: ChipsetPrecision,        // Exact | SeriesOnly
    pub lpc_id: Option<PciId>,
}

pub struct FirmwareInfo {
    pub vendor: Option<String>, pub version: Option<String>, pub release_date: Option<String>, // YYYY-MM-DD
    pub boot_mode: Fact<BootMode>,          // Uefi | Legacy
    pub secure_boot: Fact<SecureBoot>,      // Enabled | Disabled | NotSupported
    pub uefi_bitness: Fact<u8>,             // 64 or 32
    pub bar_above_4g_seen: Option<bool>,    // evidence only, see 3.5.4
}

pub struct CpuInfo {
    pub vendor: Fact<CpuVendor>,            // Intel | Amd | Other(String)
    pub brand_raw: String, pub display_name: String,
    pub family: u16, pub model: u16, pub stepping: u8,   // decoded CPUID values, decimal
    pub codename: Fact<CpuCodename>,        // enum; legacy_name() gives the reference spelling
    pub segment: Fact<CpuSegment>,          // Mobile | Desktop | Hedt | Server | Embedded
    pub sku: Option<CpuSku>,
    pub features: CpuFeatures,
    pub topology: CpuTopology,
}
pub struct CpuSku { pub line: SkuLine, pub number: String, pub prefix: Option<String>, pub suffix: Option<String>, pub version: Option<u8> }
pub struct CpuFeatures { // one bool each, all from CPUID
    pub sse: bool, pub sse2: bool, pub sse3: bool, pub ssse3: bool, pub sse4_1: bool, pub sse4_2: bool,
    pub sse4a: bool, pub avx: bool, pub avx2: bool, pub avx512f: bool, pub hypervisor: bool,
}
pub struct CpuTopology {
    pub packages: Fact<u16>,
    pub physical_cores: Fact<u16>,          // total over all packages, NOT threads
    pub logical_processors: u16,
    pub performance_cores: Option<u16>, pub efficiency_cores: Option<u16>, // None on non-hybrid
}

pub struct PciId { pub vendor: u16, pub device: u16 }               // Display "10EC-0295"
pub struct SubsystemId { pub vendor: u16, pub device: u16 }         // never stored as one string
pub enum Bus { Pci, Usb, Acpi, HdAudio, IntelSst, AmdAcp, Hid, Ps2, I2c, Smbus, Root, Other(String) }

pub struct PciFunction {
    pub key: DeviceKey,                     // "pci:0000:00:02.0", unique within one profile
    pub name: String, pub id: PciId, pub subsystem: Option<SubsystemId>, pub revision: u8,
    pub class: u32,                         // 24 bit: base, sub, prog-if
    pub segment: u16, pub bus: u8, pub device: u8, pub function: u8,
    pub pci_path: Option<PciDevicePath>,    // UEFI text form, 3.4
    pub acpi: Option<AcpiLocation>,
    pub root_uid: Fact<u32>,
    pub removable: bool,                    // Thunderbolt, ExpressCard
    pub enabled_in_os: Option<bool>,
    pub bars: Vec<Bar>,                     // Bar { index, size, address_above_4g, prefetchable }
}
pub struct PciDevicePath(pub String);       // validated on construction
pub struct AcpiLocation { pub path: String, pub exact: bool, pub below: Vec<(u8, u8)> } // see 3.4.3

pub struct Gpu {
    pub pci: DeviceKey, pub vendor: GpuVendor, pub kind: Fact<GpuKind>,   // Integrated | Discrete
    pub codename: Fact<String>, pub large_bar: Fact<bool>, pub boot_display: Option<bool>,
}
pub struct Monitor {
    pub name: String, pub gpu: Option<DeviceKey>, pub connector: Fact<Connector>,
    pub internal_panel: bool, pub native_resolution: Fact<(u32, u32)>, pub active: bool,
}
pub enum Connector { Vga, Dvi, Hdmi, DisplayPort, EmbeddedDisplayPort, Lvds, InternalOther, UsbC, Virtual, Other }

pub struct AudioDevice {
    pub name: String, pub bus: Bus, pub id: PciId, pub subsystem: Option<SubsystemId>, pub revision: Option<u32>,
    pub controller: Option<DeviceKey>, pub role: AudioRole,      // AnalogueCodec | DisplayAudio | Usb | DspMicrophones | Unknown
    pub endpoints: Vec<AudioEndpoint>,
}
pub enum AudioEndpoint { Speaker, Headphone, LineOut, Microphone, LineIn, Spdif, Display, Other }

pub struct NetworkDevice { pub name: String, pub bus: Bus, pub id: PciId, pub subsystem: Option<SubsystemId>,
    pub pci: Option<DeviceKey>, pub kind: NetKind /* Ethernet | WiFi | Cellular | Unknown */, pub removable: bool }
pub struct StorageController { pub pci: DeviceKey, pub mode: StorageMode, pub drives: Vec<Drive>,
    pub hides_nvme: Fact<bool>, pub contains_boot_disk: Option<bool> }
pub enum StorageMode { Nvme, Ahci, RaidRst, Vmd, Ide, Sas, Emmc, Other }
pub struct Drive { pub model: String, pub rotational: Option<bool>, pub external: bool }
pub struct BluetoothDevice { pub name: String, pub bus: Bus, pub id: PciId, pub removable: bool }
pub struct InputDevice { pub name: String, pub kind: InputKind, pub transport: Bus, pub acpi_hid: Option<String>,
    pub vid_pid: Option<PciId>, pub acpi_path: Option<String>, pub internal: bool }
pub enum InputKind { Keyboard, Touchpad, Mouse, Trackpoint, Touchscreen, Unknown }
pub struct PeripheralDevice { pub name: String, pub bus: Bus, pub id: Option<PciId>, pub subsystem: Option<SubsystemId>,
    pub pci: Option<DeviceKey>, pub acpi_hid: Option<String> }
pub struct AcpiDevice { pub hid: String, pub cids: Vec<String>, pub uid: Option<String>, pub path: Option<String> }

pub struct AcpiTableSet { pub tables: Vec<AcpiTable>, pub completeness: Completeness, pub source: Source }
pub struct AcpiTable { pub signature: [u8; 4], pub oem_id: String, pub oem_table_id: String, pub revision: u32,
    pub instance: u16, pub dynamic: bool, pub file_name: String, pub sha256: String, #[serde(skip)] pub bytes: Vec<u8> }
pub enum Completeness { Complete, MissingSsdt { expected: u16, got: u16 }, CannotTell }
```

### 2.4 Output on disk

```
<work dir>/profile.json
<work dir>/ACPI/DSDT.aml
<work dir>/ACPI/SSDT-00-<OemTableId>.aml   (00, 01, … in firmware order)
<work dir>/ACPI/<SIG>.aml                  (single tables: FACP, APIC, DMAR, MCFG, …)
<work dir>/ACPI/manifest.json              (list of AcpiTable without bytes)
```

Replace any character in an OEM table ID that is not `A-Z a-z 0-9 _ -` with `_`. The two-digit instance keeps names unique. These are the PC's original tables, for the ACPI engine to read. They must **not** be copied into the finished EFI's `OC/ACPI` folder.

### 2.5 ID formatting, one place only

| Thing | Rule | Status |
|---|---|---|
| Vendor/device text | Four upper-case hex digits, `-`, four upper-case hex digits | REFERENCE-ONLY (report format) |
| PCI subsystem on Windows | `SUBSYS_` holds subsystem **device** first, subsystem **vendor** second | VERIFIED ([MS-PCI-ID]) |
| PCI subsystem, legacy text used in the reference tables | Same order as Windows, e.g. `A811144D` = device A811, vendor 144D | REFERENCE-ONLY, consistent with [MS-PCI-ID] |
| HD Audio subsystem | 32-bit value with the board **manufacturer in the high half**, so the order is the opposite of PCI | VERIFIED ([MS-HDA-ID]) |

Provide `SubsystemId::to_pci_legacy()` and `to_hda_legacy()`. Never concatenate by hand elsewhere.

---

## 3. Rules and algorithms

### 3.0 Order of work

1. Preflight (3.1). Stop early on unsupported environments.
2. Enumerate all PCI functions, then all other PnP devices (3.3).
3. Read SMBIOS/DMI, then firmware state (3.2, 3.8).
4. CPU (3.6).
5. PCI and ACPI paths (3.4).
6. GPUs, monitors, audio, network, storage, input, others (3.5, 3.7, 3.9 to 3.11).
7. Chipset (needs PCI list and board name) and form factor (needs SMBIOS, battery, panel).
8. Consistency checks and questions (3.13).
9. ACPI dump as a separate, possibly elevated, step (3.14).
10. Second pass: fill `root_uid` and confirm ACPI paths from the dumped tables.

Each step is isolated. A failure in one becomes an `Issue` and `Unknown` facts; the rest still run. Give every OS call that can hang (monitor queries mainly) a 10 second limit on a worker thread.

### 3.1 Preflight

| # | Check | Windows | Linux | Result |
|---|---|---|---|---|
| 1 | x86-64 CPU | `IsWow64Process2` native machine is AMD64. An x64 build can run emulated on ARM. | `uname -m` equivalent via `nix::sys::utsname` | Otherwise stop: E01 |
| 2 | Real Mac | SMBIOS system manufacturer is `Apple Inc.` and the CPU, board and booted-through-OpenCore checks do not contradict it | same, DMI | Stop: E02 |
| 3 | Virtual machine | SMBIOS manufacturer/model matches the table below | same | Warn: W01. Allow continuing |
| 4 | Windows PE | Registry key `HKLM\SYSTEM\CurrentControlSet\Control\MiniNT` exists (UNCERTAIN but long-standing) | n/a | Warn: W02 (monitor and audio data will be poor) |
| 5 | Booted through OpenCore | see below | see below | Stop ACPI use: E03 |

VM strings (UNCERTAIN, extend with samples): `QEMU`, `VMware`, `innotek GmbH`, `VirtualBox`, `Xen`, `Parallels`, and `Microsoft Corporation` **together with** model `Virtual Machine`. Do not use the CPUID hypervisor bit alone: normal Windows 11 PCs with virtualisation-based security also set it.

**Booted through OpenCore or Clover.** This matters. OpenCore applies its ACPI changes to every operating system it starts (VERIFIED, [OC-CONF] line 857) and Dortania warns that DSDT dumps taken then already contain the patches (VERIFIED, [DORT-DUMP]). A profile taken that way would describe a disguised PC, and patches would be applied twice. Set `booted_through_opencore = Yes` when any holds:

- SMBIOS manufacturer is `Acidanthera` (VERIFIED: OpenCore `SpoofVendor` writes this, [OC-CONF]).
- SMBIOS product is a Mac model identifier (`iMac\d`, `Macmini\d`, `MacBook`, `MacPro\d`, `iMacPro\d`) while other DMI strings or the CPU cannot belong to that Mac.
- After the ACPI dump: any SSDT has OEM ID `ACDT`, `DRTNIA`, `CORP` or `ZPSS`. VERIFIED by reading sources: `ACDT` in acidanthera samples, `DRTNIA` in Dortania samples, `CORP` in SSDTTime, `ZPSS` in OpCore Simplify.

Otherwise `Unknown`, not `No`: DSDT patches and custom SMBIOS strings can be invisible to us.

### 3.2 Motherboard name

Read all five strings. Trim, collapse spaces.

| Field | Windows (raw SMBIOS via `GetSystemFirmwareTable('RSMB')`) | Linux `/sys/class/dmi/id/` |
|---|---|---|
| system manufacturer / model / family | Type 1 | `sys_vendor`, `product_name`, `product_family` |
| board manufacturer / model | Type 2 | `board_vendor`, `board_name` |
| BIOS vendor / version / date | Type 0 | `bios_vendor`, `bios_version`, `bios_date` |
| chassis type | Type 3, byte offset 5, mask `0x7F` (bit 7 is the lock flag, VERIFIED [DMIDECODE]) | `chassis_type` |

None of these needs administrator rights: Microsoft documents no privilege for `GetSystemFirmwareTable` (VERIFIED by absence, [MS-GSFT]); the listed Linux files are world-readable while the serial numbers and `product_uuid` are root-only (OBSERVED).

Placeholders: treat a value as empty if, ignoring case, it equals or contains any of `to be filled by o.e.m.`, `o.e.m.`, `default string`, `system manufacturer`, `system product name`, `system version`, `not applicable`, `not specified`, `unknown`, `undefined`, `base board`, `type1productconfigid`, `invalid`. Use whole-phrase matches; the reference drops anything that contains "product" or "manufacturer", which can hide real names.

`display_name`:

- Laptop, tablet, all-in-one or mini PC: system manufacturer + system model, else board strings.
- Desktop: board manufacturer + board model, else system strings.
- Shorten company names for display only (`ASUSTeK COMPUTER INC.` to `ASUS`).

Downstream rules search for words such as `DELL`, `ASUS`, `HP `, `SURFACE`, `GOOGLE`, `NUC`. They must search **all** raw strings through `SystemInfo::contains_token()`, not `display_name`. The reference keeps only the first word of the manufacturer and whichever string is longer, so it can lose the word it later looks for (REFERENCE-ONLY, risky).

Normalise dates: Windows SMBIOS and Linux both give `MM/DD/YYYY` (older `MM/DD/YY`); output `YYYY-MM-DD`.

#### 3.2.1 Form factor

Collect votes, then apply the first matching row.

| Order | Evidence | Result |
|---|---|---|
| 1 | Chassis type 8, 9, 10, 14 | Laptop |
| 2 | Chassis type 30, 31, 32 | Tablet (30), Laptop (31, 32) |
| 3 | Chassis type 13 | AllInOne |
| 4 | Chassis type 35, 36, or system model/family contains `NUC` | MiniPc |
| 5 | Chassis type 17, 23, 28, 29 and CPU segment Server | Server |
| 6 | Chassis type 3, 4, 5, 6, 7, 15, 16, 24 | Desktop |
| 7 | Chassis 1, 2 or invalid, **and** system battery present **and** internal panel present | Laptop, Inferred |
| 8 | Chassis 1, 2 or invalid, FADT preferred profile is 2 (mobile) and an internal panel is present | Laptop, Inferred |
| 9 | anything else | Unknown; ask Q02 |

Code meanings: 1 to 24 and 30 to 32 VERIFIED ([MS-ENCLOSURE]); 28, 29, 35 and 36 VERIFIED ([DMIDECODE]). FADT profile 1 desktop, 2 mobile, 8 tablet VERIFIED ([ACPICA-TBL]).

If rows 1 to 6 disagree with battery + internal panel (for example chassis "Desktop" but there is a battery and an eDP panel), set `Conflict` and ask Q02. A UPS is not a system battery: on Windows use `GetSystemPowerStatus` and require a battery device whose HID is `PNP0C0A`; on Linux `/sys/class/power_supply/*` with `type=Battery` and `scope` not `Device` (UNCERTAIN).

The reference maps Windows `PCSystemType` 2, 8, 9, 10 to "Laptop". Microsoft documents 2 = Mobile and 8 = Maximum for `PCSystemType`; 8 = Slate exists only in `PCSystemTypeEx` ([MS-WMI-CS]). On Linux Hardware Sniffer applies the same four numbers to SMBIOS chassis types, where 2 means "Unknown" and where 14, 31 and 32 are missed. Both are wrong for some PCs. Do not copy them.

#### 3.2.2 Chipset

**Intel.** Find the PCI function with vendor 8086 and class `0601xx` (ISA bridge); prefer device 0x1F function 0. Look its ID up in the chipset table (section 4, T2). Precision `Exact` when the name is a retail chipset, `SeriesOnly` for family names such as `Sunrise Point-H`. No match: `Unknown(NotInTable)`.

X58 (Bloomfield, Gulftown) has no entry in the Hardware Sniffer table although OpCore Simplify's rules expect the name `X58`. Its ISA bridge is a generic ICH10 part. Rule: ICH10 ISA bridge plus an Intel "5520/5500/X58 I/O Hub" host bridge gives `X58`. UNCERTAIN; confirm IDs from `pci.ids` during table conversion.

**AMD.** The ISA bridge `1022-790E` is the same on every Zen platform, so it proves nothing. Combine two clues.

1. *Name clue.* Search every SMBIOS string (system **and** board) for a token from T3, longest token first. The character before must not be a letter or digit; the character after must not be a digit. So `X670E` wins over `X670`, and `TUF GAMING B550M-PLUS` gives `B550`.
2. *PCI clue.* Look for these AMD USB/SATA functions. Names VERIFIED against [PCI-IDS]:

| IDs (1022-…) | Meaning |
|---|---|
| 43B9, 43B5 | X370 |
| 43BA, 43B6 | X399 |
| 43B8 | A320 |
| 43BB, 43B7 | 300 Series |
| 43D5, 43C8 | 400 Series |
| 43EC | A520 |
| 43EE, 43EB | 500 Series |
| 43F7, 43F6 | 600 Series |
| 43FA | A620 |
| 43FC, 43FD | 800 Series |

| Name clue | PCI clue | Result |
|---|---|---|
| found | same family, or none | the name, Exact |
| found | a different family | Unknown(Conflict); ask Q03 |
| none | found | the series, SeriesOnly |
| none | none, laptop | `AMD` (integrated), SeriesOnly |
| none | none, desktop | Unknown; ask Q03 |

X570 and TRX40 have no 43xx device, so for them the name is the only clue.

Why we ask: Dortania says X570, B550, A520 and TRX40 boards may need `SetupVirtualMap` off, and that late-2020 firmware on X470/B450 may too (VERIFIED, [DORT-ZEN]). A wrong chipset can therefore stop the PC from booting macOS.

The reference takes the first match in list order, so `X870E` becomes `X870`, and its list lacks `B840`, `B850`, `WRX80`, `WRX90`, `A300` and `X300`.

### 3.3 Enumerating devices

#### 3.3.1 Windows

Use CfgMgr32 throughout. No administrator rights needed (UNCERTAIN: Microsoft's page states no privilege; confirm on a standard account).

1. `CM_Get_Device_ID_List_SizeW` / `CM_Get_Device_ID_ListW` with `CM_GETIDLIST_FILTER_PRESENT`.
2. For each instance ID, `CM_Locate_DevNodeW`, then `CM_Get_DevNode_PropertyW` for:

| Property | Used for |
|---|---|
| `DEVPKEY_Device_HardwareIds`, `_CompatibleIds` | IDs, class code, HID-over-I2C |
| `DEVPKEY_Device_ClassGuid`, `_Service` | setup class, driver service |
| `DEVPKEY_Device_Parent`, `_Children` | device tree |
| `DEVPKEY_Device_LocationPaths` | PCI and ACPI paths |
| `DEVPKEY_Device_BusNumber`, `_Address` | bus, device, function |
| `DEVPKEY_Device_FriendlyName`, `_DeviceDesc`, `_BusReportedDeviceDesc` | display names |
| `DEVPKEY_Device_RemovalPolicy` | removable |

3. `CM_Get_DevNode_Status` for the problem code. **Keep** devices with problems: a missing Windows driver does not mean the hardware is missing. Mark `enabled_in_os = false` only for problem 22 (disabled).
4. For PCI devices, parse a hardware ID of the form `PCI\VEN_v&DEV_d&SUBSYS_sn&REV_r` and read the class from an ID containing `CC_ccsspp`. Formats VERIFIED ([MS-PCI-ID]). For `Address`: device = high 16 bits, function = low 16 bits (UNCERTAIN, standard practice; cross-check with the last `PCI(ddff)` node).

Skip devices whose bus is `SWD`, `ROOT`, `BTHENUM`, `DISPLAY` (except for monitors) for the hardware lists.

Class GUIDs: use the `GUID_DEVCLASS_*` constants from the `windows` crate. Setup class is only a second opinion. Classify by PCI class code first (3.3.3), so devices without drivers are still recognised. The reference uses the setup class first and falls back to an ID list.

**WMI is not needed for version 1.** It is slower, can be broken on some PCs, and returns the same data. Allowed use: an optional "compare with WMI" developer command. Mapping: `Win32_PnPEntity` for devices, `Win32_ComputerSystem`, `Win32_BaseBoard`, `Win32_BIOS`, `Win32_Processor`, and `root\wmi` classes `WmiMonitorID`, `WmiMonitorConnectionParams`.

#### 3.3.2 Linux

- PCI: every folder in `/sys/bus/pci/devices/`. Read `vendor`, `device`, `subsystem_vendor`, `subsystem_device`, `revision`, `class`, `resource`, `removable` if present, `boot_vga`. All world-readable (OBSERVED).
- USB: `/sys/bus/usb/devices/`, folders with `idVendor`. Read `idVendor`, `idProduct`, `bDeviceClass`, `removable`; and `bInterfaceClass/SubClass/Protocol` of child interfaces.
- ACPI: `/sys/bus/acpi/devices/*/{hid,path,uid,status}` (documented, VERIFIED [KERNEL-ABI]).
- HD Audio: `/sys/bus/hdaudio/devices/`. Input: 3.10. Drives: `/sys/block`.

Names come from embedded ID databases (section 4), not from `lspci` or `lsusb`.

#### 3.3.3 Classification by PCI class

| Class | Category |
|---|---|
| 0300, 0302, 0380 | GPU |
| 0200 | Ethernet; 0280 network, Wi-Fi unless the ID table says otherwise |
| 0403 | HD Audio controller; 0401 also accepted (Intel SST/SOF, AMD ACP) |
| 0C03 prog-if 00/10/20/30 | USB controller (UHCI, OHCI, EHCI, xHCI); 40 is USB4 host interface |
| 0101 | IDE |
| 0104 | RAID (Intel RST or VMD) |
| 0106 | SATA, prog-if 01 = AHCI |
| 0107 | SAS |
| 0108 | NVMe, prog-if 02 |
| 0805 | SD host; also any device in the Realtek card reader table |
| 0601 | ISA/LPC bridge (chipset) |
| 0600 | Host bridge |

PCI class meanings are from the PCI code assignments, unchanged for decades; not re-fetched, so treat as UNCERTAIN until compared with the class list at the end of `pci.ids`.

### 3.4 PCI and ACPI paths

These end up in OpenCore `DeviceProperties` and SSDTs. A wrong path is usually ignored silently, or worse, attaches a property to a different device. If a path cannot be derived, leave it `None`.

#### 3.4.1 Windows

`DEVPKEY_Device_LocationPaths` is a list of strings, language-neutral (VERIFIED, [MS-LOC]). The text format itself is not documented there; the conversion below is REFERENCE-ONLY and was checked by running it on sample strings.

PCI: take the entry starting `PCIROOT(`.

```
PCIROOT(r)      -> PciRoot(<uid>)      see 3.4.4
#PCI(ddff)      -> Pci(0x<dd>,0x<ff>)  dd = device, ff = function, both hex, no leading zeros in output
any other node  -> stop; the device is not a pure PCI function, return None
```

`PCIROOT(0)#PCI(1C04)#PCI(0000)` becomes `PciRoot(0x0)/Pci(0x1c,0x4)/Pci(0x0,0x0)`.

ACPI: take the entry starting `ACPI(`. Join the names with `.` and prefix `\`. Strip trailing underscores from every name: `ACPI(_SB_)#ACPI(PCI0)#ACPI(LPC_)` becomes `\_SB.PCI0.LPC`. (Hardware Sniffer strips only the first name. ACPI treats `LPC_` and `LPC` as the same name, so compare after stripping.)

#### 3.4.2 Linux

Resolve the real path of `/sys/bus/pci/devices/<slot>`. Example: `/sys/devices/pci0000:00/0000:00:1c.4/0000:02:00.0`.

- `pciDDDD:BB` is a root bridge. Each `DDDD:BB:DD.F` after it adds `Pci(0xDD,0xF)`.
- If a **second** `pciDDDD:BB` component appears, the device sits behind Intel VMD. Set the path to `None` and mark the storage controller (3.9). UNCERTAIN on the exact layout.
- Root number: see 3.4.4. Hardware Sniffer uses the PCI *domain* number, which is 0 for all root bridges on nearly all PCs. That is wrong on multi-root systems such as X299, X399 and TRX40.

ACPI: read `<device>/firmware_node/path` (documented, VERIFIED [KERNEL-ABI]; world-readable, OBSERVED). `\_SB_.PCI0.RP01` becomes `\_SB.PCI0.RP01`.

#### 3.4.3 Devices with no ACPI name

Many cards in slots have no ACPI object of their own. Walk up to the nearest ancestor that has one, and return `exact: false` with the remaining `(device, function)` steps in `below`. Consumers that need an exact object must check `exact`. Never pass a parent's path as if it were the device's own.

#### 3.4.4 The root bridge number

UEFI requires the UID in the root bridge's device path node to match `_UID` in ACPI (VERIFIED, [UEFI-10]). So the correct number is the bridge's `_UID`, not a bus number or domain.

1. Linux: `/sys/devices/pciDDDD:BB/firmware_node/uid` (OBSERVED world-readable; attribute documented in [KERNEL-ABI]). It is a string: parse decimal, else hex with `0x`.
2. Windows: take the root bridge's ACPI path, then evaluate `_UID` in the dumped DSDT if it is a plain constant.
3. Windows, no ACPI dump yet: use `PCIROOT(n)` and mark `Inferred`. What Windows puts in `n` on multi-root PCs is UNCERTAIN.
4. If (2) and (3) disagree, or more than one root bridge exists and `_UID` is not a constant: `Unknown(Conflict)`; no `PciDevicePath` for devices under roots other than the first. For a PC with exactly one root bridge and no readable `_UID`, use `0x0`, marked Inferred: it is the value in Dortania's guides (for example `PciRoot(0x0)/Pci(0x2,0x0)`, [DORT-CFL]).

A mailing-list report describes one exception, in the OVMF virtual firmware, where the two values differed (seen in a search excerpt only). That is a VM case and does not change the rule.

`PciDevicePath` must match `^PciRoot\(0x[0-9a-f]+\)(/Pci\(0x[0-9a-f]+,0x[0-9a-f]+\))+$`.

### 3.5 GPUs

1. Take every PCI function of class 0300, 0302, 0380 with vendor 8086, 1002 or 10DE. Others go in `pci` only, with issue W05.
2. Drop duplicates of one card: AMD and NVIDIA audio or USB functions are not class 03, so normally nothing to do.
3. Look up codename and kind.
4. Order: discrete first, then integrated, then unknown kind; inside each group by PCI path. Consumers must use `profile.integrated_gpu()` and `profile.discrete_gpus()`, not list positions. The reference relies on "first is discrete, last is integrated" in at least eight places, which breaks when a GPU is unknown ("Unknown" sorts last).

#### 3.5.1 Kind and codename

- **Intel**: device ID in T4. Codenames in the discrete set (T5) are Discrete, the rest Integrated. Not in the table but located at bus 0 device 2 function 0: Integrated, Inferred, codename Unknown.
- **AMD**: longest matching prefix in T6. Unknown ID: kind Integrated if the function's parent bridge also holds class 1080 or 0C03 functions of vendor 1022 (the APU's internal bus), else ask nothing and leave Unknown. UNCERTAIN.
- **NVIDIA**: device ID in T7. Always Discrete.

The reference checks AMD prefixes in written order; some later entries can never match (the `959` prefix is listed twice, for example). Longest match removes the order problem. Convert to a sorted table and have a test assert that both give the same answer for every ID in `pci.ids`, listing differences for review.

#### 3.5.2 Switchable graphics

On laptops the dGPU may be powered down but still enumerates. If the firmware is set to "discrete only", the integrated GPU disappears. If the CPU model normally has graphics, form factor is Laptop and no integrated GPU is found, raise W06 and suggest switching the BIOS or vendor tool to hybrid mode, then rescanning.

#### 3.5.3 Large BAR (Resizable BAR in use)

What matters to OpenCore is the size of the GPU's memory window now.

- Linux: first six lines of `/sys/bus/pci/devices/<slot>/resource`: start, end, flags in hex. Size = end - start + 1, skipping all-zero lines. World-readable (OBSERVED).
- Windows: `CM_Get_First_Log_Conf(ALLOC_LOG_CONF)`, then `CM_Get_Next_Res_Des` for `ResType_Mem` and `ResType_MemLarge`, then `CM_Get_Res_Des_Data`. Must run as a native 64-bit process (VERIFIED, [MS-LOGCONF]).
- `large_bar = Known(true)` for a discrete GPU when any prefetchable memory window is larger than 256 MiB (268,435,456 bytes); `Known(false)` when all are 256 MiB or less; `Unknown` when the list is empty (device off).

The 256 MiB line is UNCERTAIN: 256 MiB is the usual window without Resizable BAR, but some workstation cards have a larger fixed one. That is still useful, because Dortania ties `ResizeAppleGpuBars = 0` to large windows (VERIFIED, [DORT-ZEN]). Skip integrated GPUs.

Hardware Sniffer on Windows decides this from one AMD driver registry value, so NVIDIA and Intel cards always show "Disabled". On Linux it needs a window of 4 GiB or more, so it misses smaller settings. Do not copy either.

#### 3.5.4 Above 4G decoding

There is no reliable reading from the operating system. A window placed above 4 GiB shows only that 64-bit addressing is in use; an operating system can move windows itself. Store `bar_above_4g_seen` for display to helpers and never treat `false` as "disabled". The BIOS checklist always asks the user to check the setting.

### 3.6 CPU

Everything except core counts comes from the `CPUID` instruction via `raw-cpuid`. No rights needed.

1. Vendor: leaf 0 string. `GenuineIntel`, `AuthenticAMD`; `HygonGenuine` and others are `Other`.
2. Brand: leaves 0x80000002 to 0x80000004, collapse spaces.
3. Signature, leaf 1 EAX: base family bits 11:8, model 7:4, stepping 3:0, extended model 19:16, extended family 27:20. Family = base + extended family if base is 15, else base. Model = model + (extended model << 4) if base family is 6 or 15.
4. SIMD bits: leaf 1 EDX 25 SSE, 26 SSE2; ECX 0 SSE3, 9 SSSE3, 19 SSE4.1, 20 SSE4.2, 28 AVX; leaf 0x80000001 ECX 6 SSE4a; leaf 7 subleaf 0 EBX 5 AVX2, 16 AVX-512F. The first nine positions match the reference; use the crate's named accessors instead of typing bit numbers.
5. Check the maximum supported leaf before reading leaf 7.

If a VM hides features, keep them as measured and rely on W01.

Feature tests must compare booleans. The reference stores one text string and searches for `SSE4`, which AMD's unrelated `SSE4a` also satisfies.

#### 3.6.1 Cores

`physical_cores` counts real cores, never threads. The AMD kernel patches need the physical core count and the patch authors state explicitly not to use the thread count (VERIFIED, [AMD-VANILLA]). A wrong number can stop the kernel from booting.

- Windows: `GetLogicalProcessorInformationEx(RelationProcessorCore)`: one record per physical core over all processor groups. Sum them. `RelationProcessorPackage` gives packages. `EfficiencyClass`: if two or more classes exist, highest = performance, lowest = efficiency; middle classes count as efficiency (UNCERTAIN for three-tier chips).
- Linux: for each online CPU folder read `topology/physical_package_id`, `topology/die_id` and `topology/core_id`. The number of distinct triples is the core count. Do not count `processor` lines in `/proc/cpuinfo`; those are threads. On hybrid Intel: `/sys/devices/cpu_core/cpus` and `/sys/devices/cpu_atom/cpus` give the CPU lists (names VERIFIED, [KERNEL-PERF]).

Cross-check with SMBIOS type 4 (core count and enabled cores, using the 16-bit fields when the byte is 0xFF) on Windows, and on AMD with the CPUID leaf 0x80000008 thread count.

| Situation | Action |
|---|---|
| OS count = SMBIOS enabled count | Known, Measured |
| SMBIOS missing | Known, Measured from OS |
| OS count lower than SMBIOS enabled count (boot limited by msconfig `numproc`, `maxcpus=`) | Unknown(Conflict), Q04 |
| SMBIOS enabled lower than SMBIOS total (cores switched off in BIOS) | Known = enabled count; issue W07 |

On Linux SMBIOS type 4 needs root, so use `/sys/devices/system/cpu/{present,online}`: if they differ, W07 or Q04.

#### 3.6.2 SKU parsing

Normalise: remove `(R)` and `(TM)`; cut at `@`; remove the words `CPU`, `Processor`, `Genuine`, `12th Gen` style prefixes, `8-Core` style counts, and `with Radeon …` or `w/ Radeon …`; collapse spaces. Then try these expressions in order (tested against the names in section 7.1):

| Line | Expression |
|---|---|
| CoreUltra | `Core Ultra [3579] (?<num>\d{3})(?<suf>[A-Z]{0,2})\b` |
| CoreN | `Core i3-(?<num>N\d{3})\b` |
| CoreY | `Core (?:i[357]\|m[357])-(?<gen>\d)Y(?<num>\d{2})\b` |
| Core | `Core (?:i[3579]\|m[357])[- ](?:(?<pre>[A-Z]{1,2}) )?(?<num>\d{3,5})(?<suf>[A-Z]{1,3}\|G[1-7])?\b` |
| CoreNew | `Core [3579] (?<num>\d{3})(?<suf>[A-Z]{0,2})\b` |
| Xeon | `Xeon (?<line>E[357]?\|W\|D\|Gold\|Silver\|Bronze\|Platinum\|[XL])?[- ]?(?<num>\d{4,5})(?<suf>[A-Z]{0,2})(?: v(?<ver>\d))?\b` |
| PentiumCeleron | `(?:Pentium\|Celeron)(?: Gold\| Silver)? (?<pre>[A-Z])?(?<num>\d{3,4})(?<suf>[A-Z]{0,2})\b` |
| IntelN | `Intel (?<num>N\d{2,3})\b` |
| RyzenAI | `Ryzen AI (?:\d\|Max\+?) (?:PRO )?(?:HX )?(?<num>\d{3})\b` |
| Threadripper | `Ryzen Threadripper (?:PRO )?(?<num>\d{4})(?<suf>[A-Z]{0,2})\b` |
| Ryzen | `Ryzen [3579] (?:PRO )?(?<num>\d{4})(?<suf>[A-Z]{0,3}\d?[A-Z]?)\b` |
| Epyc | `EPYC (?<num>[0-9A-F]{4})(?<suf>[A-Z]?)\b` |
| Athlon | `Athlon ` |

(`\|` is a plain `|` escaped for the Markdown table. The `regex` crate accepts `(?<name>…)`.) `None` is acceptable: the codename then falls back to the default for the model.

#### 3.6.3 Codename and segment

Match on exact numeric family, model and stepping, then on the parsed SKU. Never search for single letters in the brand string.

**Why not copy the reference table.** Hardware Sniffer walks its table backwards and accepts a row when a hint letter occurs anywhere in the name. The letter `M` occurs in every `(TM)`, and a row without a hint can hide better rows. Reading its code and replaying the affected rows gives:

| CPU | Family/model/stepping | Reference says | Correct |
|---|---|---|---|
| Core i7-860 | 6/30/5 | Clarksfield (mobile) | Lynnfield |
| Core i5-650 | 6/37/5 | Arrandale (mobile) | Clarkdale |
| Core i9-9900K, i7-9750H | 6/158/13 | Coffee Lake-U | Coffee Lake-S, Coffee Lake-H |
| Pentium G4560 | 6/158/9 | Kaby Lake-G | Kaby Lake |
| Core i7-4930K | 6/62/4 | Ivy Bridge (mainstream) | Ivy Bridge-E, HEDT |
| Core i7-3930K | 6/45/7 | Sandy Bridge (mainstream) | Sandy Bridge-E, HEDT |
| Xeon E3-1230 v3 | 6/60/3 | Haswell-E, then treated as HEDT | Haswell, mainstream |

The last three change HEDT-only settings. "Correct" is VERIFIED for the model-to-generation part ([KERNEL-FAM]), and general product knowledge for the segment part.

Intel, family 6. Model numbers and generation names VERIFIED against [KERNEL-FAM] (v6.12). Stepping and SKU splits are REFERENCE-ONLY or UNCERTAIN unless noted.

| Model (dec) | Stepping | Condition | Codename | Segment |
|---|---|---|---|---|
| 23, 29 | | | Penryn | by SKU, else Unknown |
| 26 | | Xeon other than W35xx | Gainestown | Server |
| 26 | | otherwise | Bloomfield | Hedt |
| 30 | 4 | | Jasper Forest | Server |
| 30 | other | SKU prefix Q or X, or suffix QM/XM | Clarksfield | Mobile |
| 30 | other | otherwise | Lynnfield | Desktop |
| 37 | | Core with prefix M, U, L, E or suffix M/UM/LM/E; Pentium/Celeron prefix P or U | Arrandale | Mobile |
| 37 | | otherwise | Clarkdale | Desktop |
| 44 | | Xeon other than W36xx | Westmere-EP | Server |
| 44 | | otherwise | Gulftown | Hedt |
| 46 / 47 | | | Beckton / Westmere-EX | Server |
| 42 | | | Sandy Bridge | by SKU |
| 45 | | | Sandy Bridge-E | Xeon Server, Core Hedt |
| 58 | | | Ivy Bridge | by SKU |
| 62 | | | Ivy Bridge-E | Xeon Server, Core Hedt |
| 60 | | suffix H, HQ, MQ, MX, M, EQ | Haswell-H | Mobile |
| 60 | | otherwise | Haswell | Desktop |
| 69 | | suffix Y / otherwise | Haswell-ULX / Haswell-ULT | Mobile |
| 70 | | suffix R is desktop | Haswell-H | Mobile |
| 63 | 4 / other | | Haswell-EX / Haswell-EP | Core i7 Hedt, Xeon Server |
| 61 | | suffix Y / otherwise | Broadwell-Y / Broadwell-U | Mobile |
| 71 | | suffix HQ, H / otherwise | Broadwell-H / Broadwell | Mobile / Desktop |
| 79, 86 | | | Broadwell-E, Broadwell-D | Core i7 Hedt, Xeon Server |
| 78, 94 | | | Skylake | 78 Mobile, 94 by SKU |
| 85 | 0 to 4 | | Skylake-X | Core i9/i7 and Xeon W Hedt, else Server |
| 85 | 5 to 7 | Xeon W / other Xeon / Core | Cascade Lake-W / -P / -X | Hedt / Server / Hedt |
| 85 | 10, 11 | | Cooper Lake | Server |
| 142 | 9 | number starts 8 and suffix Y | Amber Lake-Y | Mobile |
| 142 | 9 | otherwise | Kaby Lake | Mobile |
| 142 | 10 | integrated GPU ID is in the Coffee Lake set | Coffee Lake-U | Mobile |
| 142 | 10 | otherwise | Kaby Lake-R | Mobile |
| 142 | 11 | | Whiskey Lake-U | Mobile |
| 142 | 12 | number starts 10 and suffix Y / starts 8 / otherwise | Amber Lake-Y / Whiskey Lake-U / Comet Lake-U | Mobile |
| 158 | 9 | suffix G and Core / suffix H, HQ, HK / 7640X, 7740X / otherwise | Kaby Lake-G / Kaby Lake-H / Kaby Lake-X / Kaby Lake | Mobile / Mobile / Hedt / Desktop |
| 158 | 10 to 13 | suffix H, HK, HF, HQ, M / Xeon E / otherwise | Coffee Lake-H / Coffee Lake-E / Coffee Lake-S | Mobile / Server / Desktop |
| 102 | | | Cannon Lake-U | Mobile |
| 125, 126 | | | Ice Lake-U | Mobile |
| 106, 108 | | | Ice Lake-SP | Server |
| 165 | | suffix H, HK, HF, HX / Xeon W / otherwise | Comet Lake-H / -W / -S | Mobile / Desktop / Desktop |
| 166 | | | Comet Lake-U | Mobile |
| 167 | | Xeon E / otherwise | Rocket Lake-E / -S | Server / Desktop |
| 138 | | | Lakefield | Mobile |
| 140 | | suffix H / number ends 0 and suffix G, e.g. 1160G7, or UP4 list / otherwise | Tiger Lake-H35 / -UP4 / -UP3 | Mobile |
| 141 | | suffix B or KB / otherwise | Tiger Lake-B / -H | Desktop / Mobile |
| 151 | | suffix HX / otherwise | Alder Lake-HX / -S | Mobile / Desktop |
| 154 | | suffix H, HK / P / otherwise | Alder Lake-H / -P / -U | Mobile |
| 190 | | | Alder Lake-N | Mobile |
| 183 | | suffix HX / Xeon E / otherwise | Raptor Lake-HX / -E / -S | Mobile / Server / Desktop |
| 191 | | suffix HX / otherwise | Raptor Lake-HX / -S | Mobile / Desktop |
| 186 | | suffix H, HK / P / otherwise | Raptor Lake-H / -P / -U | Mobile |
| 170, 172 | | suffix H, HL / otherwise | Meteor Lake-H / -U | Mobile |
| 198 | | suffix HX / otherwise | Arrow Lake-HX / -S | Mobile / Desktop |
| 197 / 181 / 189 / 204 | | | Arrow Lake-H / Arrow Lake-U / Lunar Lake / Panther Lake | Mobile |
| 143, 207, 173, 174 | | | Sapphire Rapids, Emerald Rapids, Granite Rapids | Server |
| 55, 76, 92, 122, 150, 156 | | | Bay Trail, Cherry Trail/Braswell, Apollo Lake, Gemini Lake, Elkhart Lake, Jasper Lake | Mobile (Atom class) |

"by SKU" for models 42, 58, 94: suffix M, QM, UM, LM, U, H, HQ, HK, MQ, XM, Y or Pentium/Celeron without a G prefix is Mobile; everything else Desktop. Xeon E3 is Desktop. The exception is a laptop with chassis evidence: if segment and form factor disagree, form factor decides platform rules and segment stays as read.

The kernel header groups models 142 and 158 as Kaby Lake and leaves the finer split to stepping; that is why the Kaby Lake-R/Coffee Lake-U choice uses the GPU ID.

AMD. Zen generation by family and model is VERIFIED ([KERNEL-AMD]); marketing codenames are REFERENCE-ONLY.

| Family | Model (dec) | Condition | Codename |
|---|---|---|---|
| 23 | 1 | Threadripper / EPYC / otherwise | Whitehaven / Naples / Summit Ridge |
| 23 | 8 | Threadripper / otherwise | Colfax / Pinnacle Ridge |
| 23 | 17 | Embedded V1 / otherwise | Great Horned Owl / Raven Ridge |
| 23 | 24 | 3200U, 3250U, Athlon / Embedded R1 / R2 / otherwise | Dali / Banded Kestrel / River Hawk / Picasso |
| 23 | 32 | Embedded / otherwise | Banded Kestrel / Dali |
| 23 | 49 | EPYC / otherwise | Rome / Castle Peak |
| 23 | 96 | Embedded V2 / otherwise | Grey Hawk / Renoir |
| 23 | 104 / 113 / 144, 145 / 160 | | Lucienne / Matisse / Van Gogh / Mendocino |
| 25 | 1 / 8 / 33 | | Milan / Chagall / Vermeer |
| 25 | 80 | number 5x25 or 5x75 / 7x30 / otherwise | Barcelo / Barcelo-R / Cezanne |
| 25 | 68 | Embedded V3 / 7x35, 7x36 / otherwise | V3000 / Rembrandt-R / Rembrandt |
| 25 | 97 | suffix HX / otherwise | Dragon Range / Raphael |
| 25 | 17 / 24 | | Genoa / Storm Peak |
| 25 | 116, 117, 120, 124 | number 8xxx or 2xx / otherwise | Hawk Point / Phoenix |
| 26 | 68 | suffix HX / otherwise | Fire Range / Granite Ridge |
| 26 | 36 / 96 / 112 / 2 / 8 | | Strix Point / Krackan Point / Strix Halo / Turin / Shimada Peak (the last four UNCERTAIN) |
| 21, 22 | | | `AMD Family 15h`, `AMD Family 16h` |

The kernel places family 23 model 96 (0x60) in Zen 2, so the reference's fallback "Picasso" (a Zen+ part) for that model is wrong.

Unknown model: codename `Unknown(NotInTable)`, `Issue W08`, and segment from SKU. Do **not** guess the nearest one.

`CpuCodename::legacy_name()` returns the spelling in T1 so rule tables converted from the reference still match. New names not in T1: `Kaby Lake-R`, `Cooper Lake`, `Broadwell-D`, `Penryn`, the Atom names, the newer server names, and the AMD family names. Rule authors must handle these explicitly. The reference encodes rules as list positions ("first 20 entries"); our rules must use `CpuCodename::generation()` instead.

### 3.7 Monitors

**Windows.** `GetDisplayConfigBufferSizes` and `QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS)`, then `QDC_ALL_PATHS` and keep targets with `targetAvailable` set. For each target, `DisplayConfigGetDeviceInfo` with:

- `GET_TARGET_NAME`: friendly name, monitor device path, output technology
- `GET_TARGET_PREFERRED_MODE`: width and height (VERIFIED fields, [MS-PREF])
- `GET_ADAPTER_NAME`: adapter interface path, converted to an instance ID with `CM_Get_Device_Interface_PropertyW(DEVPKEY_Device_InstanceId)` and matched to the GPU

No administrator rights; it fails with access denied when run outside the interactive desktop session (an access-denied code is documented, [MS-QDC]). Never run this inside the elevated helper.

Output technology values VERIFIED ([MS-OUTTECH]):

| Value | Connector |
|---|---|
| 0 | Vga |
| 4 | Dvi |
| 5 | Hdmi |
| 6 | Lvds, internal |
| 10 | DisplayPort |
| 11 | EmbeddedDisplayPort, internal |
| 0x80000000 | InternalOther, internal |
| 15, 16, 17 | Virtual; ignore |
| others | Other |

**Linux.** `/sys/class/drm/card*-*`: read `status` (keep `connected`), `enabled`, `modes`, `edid`. The folder's `device` link leads to the card, whose `device` link is the PCI function. Connector text comes from the folder name after the card number and before the last `-N`. Kernel names VERIFIED ([KERNEL-DRM]): `VGA`; `DVI-I`, `DVI-D`, `DVI-A` give Dvi; `HDMI-A`, `HDMI-B` give Hdmi; `DP`; `eDP`; `LVDS`; `DSI` gives InternalOther; `Virtual`, `Writeback` ignored; others Other.

**Native resolution**, in order: preferred mode from Windows; else first detailed timing descriptor in EDID (bytes 54 to 71: horizontal = byte 56 + ((byte 58 >> 4) << 8), vertical = byte 59 + ((byte 61 >> 4) << 8)); else the first line of Linux `modes`; else Unknown. Check the EDID header `00 FF FF FF FF FF FF 00` and that the 128 bytes sum to 0 modulo 256. The reference takes the largest width and the largest height separately, possibly from two different modes.

No monitor found is normal (server, remote session): W03, not an error.

### 3.8 Firmware

**Boot mode**

- Windows: `GetFirmwareType` (Windows 8 and later): 1 = Legacy, 2 = UEFI (VERIFIED, [MS-FWTYPE]). No privilege documented. On failure read `HKLM\SYSTEM\CurrentControlSet\Control\PEFirmwareType` (1 or 2; REFERENCE-ONLY). Otherwise Unknown.
- Linux: `/sys/firmware/efi` exists = UEFI; else Legacy. `fw_platform_size` gives 64 or 32.

This is how the *current* system was started, not what the firmware can do. A PC in Legacy mode may support UEFI. Wording in the UI must reflect that.

**Secure Boot**

- Windows: DWORD `UEFISecureBootEnabled` under `HKLM\SYSTEM\CurrentControlSet\Control\SecureBoot\State`: 1 Enabled, 0 Disabled (REFERENCE-ONLY; readable without elevation, UNCERTAIN). Key missing: `NotSupported` when boot mode is Legacy, else Unknown. Do not use `GetFirmwareEnvironmentVariable`: it needs the `SE_SYSTEM_ENVIRONMENT_NAME` privilege (VERIFIED, [MS-FWENV]).
- Linux: `/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c`. Five bytes: four attribute bytes, then the value. Fifth byte 1 = Enabled, 0 = Disabled. Mode 0644, so no root needed (VERIFIED, [KERNEL-EFIVARS]; OBSERVED). File missing on a UEFI system (not mounted): Unknown.

Hardware Sniffer returns "Disabled" on every failure. On Linux it parses these five binary bytes as decimal text, which cannot succeed, so from reading the code its Linux reports always say "Disabled".

### 3.9 Storage

1. Controllers: PCI classes 0101, 0104, 0106, 0107, 0108, plus eMMC (SD host with an MMC card).
2. Drives. Windows: PnP children of class DiskDrive; walk `DEVPKEY_Device_Parent` up to the first PCI function. Linux: `/sys/block/*`, real path up to the first PCI function; skip `loop`, `ram`, `zram`, `dm-`, `md`, `sr`. Model from `device/model`; `queue/rotational`.
3. Mark USB drives `external`.
4. Mode from class: 0108 Nvme; 0106 Ahci; 0104 RaidRst; an ID in T10 is always Vmd, whatever its class.
5. `hides_nvme`:
   - Vmd controller with drives behind it, or any VMD ID with class 0104: `true`.
   - Linux: `/sys/bus/pci/devices/<slot>/remapped_nvme` greater than 0: `true` (attribute exists in the kernel AHCI driver, VERIFIED [KERNEL-AHCI]).
   - Windows: Intel controller in RAID mode with an NVMe drive below it: `true`. Class 0104 without a visible NVMe drive: `Unknown`.
   - Plain AHCI or NVMe: `false`.
6. `contains_boot_disk`: the controller above the disk that holds the running system. Windows: volume of `GetWindowsDirectoryW`, then `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` opened with zero access rights (UNCERTAIN that no elevation is needed). Linux: device of `/` from `/proc/self/mountinfo`, resolved through dm and md `slaves`.

**Warning that must always accompany the advice "switch to AHCI / turn off VMD":** Dortania's checklist asks for SATA mode AHCI (VERIFIED, [DORT-CFL]), but changing it can stop the installed Windows from starting until it is prepared. If `hides_nvme` is true and the boot disk is behind that controller, raise W04 with a high-severity flag. The guidance text belongs to the BIOS checklist spec; detection must supply the flag.

### 3.10 Input devices

Goal: decide between PS/2, I2C, SMBus and USB for the built-in keyboard and touchpad.

**Windows**

1. Consider devices of classes HIDClass, Keyboard, Mouse that are present.
2. Transport:
   - Any compatible ID `PNP0C50` or `ACPI0C50` on an ACPI device: HID over I2C (VERIFIED, [MS-HIDI2C]; the Linux driver matches the same two, [KERNEL-I2CHID]). Take the ACPI HID from the hardware ID.
   - Service `i8042prt`: PS/2 (REFERENCE-ONLY).
   - Ancestor on USB: USB.
   - Other HID: walk up parents until one of the above matches.
3. Kind: HID usage page and usage from hardware IDs `HID_DEVICE_UP:xxxx_U:yyyy`: 000D/0005 touchpad, 000D/0004 touchscreen, 0001/0006 keyboard, 0001/0002 mouse (UNCERTAIN; from the HID usage tables, not re-fetched).
4. Merge collections (`&Col01`, `&Col02`) of one physical device: group by the nearest non-HID ancestor.

Do not test the display name for "I2C" as the reference does.

**Linux**

- `/sys/class/input/input*/`: `name`, `phys`, `id/bustype`, `id/vendor`, `id/product`, `properties`, `capabilities/*`. Bus values VERIFIED ([KERNEL-INPUT]): 0x03 USB, 0x05 Bluetooth, 0x11 i8042, 0x18 I2C, 0x19 host, 0x1D RMI.
- I2C: `/sys/bus/i2c/devices/i2c-<HID>:NN/firmware_node/{hid,path}` gives HID and ACPI path (OBSERVED).
- PS/2: `/sys/bus/serio/devices/serio*/firmware_id`, for example `PNP: SYN1234 PNP0f13`. The first ID that is not generic `PNP0F..`/`PNP03..` is the vendor ID.
- `BUS_RMI` or a `rmi4` parent on an SMBus adapter: Smbus.
- Skip buttons, lid switch, PC speaker, video bus, hot-key and audio-jack entries: anything without a real key map, relative or absolute axes, or with bus 0.
- Touchpad: property bit 0 (pointer) plus absolute X/Y and `BTN_TOOL_FINGER`.

`internal` = transport is PS/2, I2C or SMBus, or USB with `removable` = `fixed`.

Lookups in T9 use the ACPI HID, or VID and PID joined without a dash. Provide both.

### 3.11 Other devices

**HD Audio codecs**

- Windows: devices whose ID begins `HDAUDIO\FUNC_01&VEN_vvvv&DEV_dddd&SUBSYS_ssssssss&REV_rrrr` (VERIFIED, [MS-HDA-ID]; 01 is the audio function group). Also `INTELAUDIO\…` (Intel SST) and AMD ACP buses (REFERENCE-ONLY).
- Linux: `/sys/bus/hdaudio/devices/*/{vendor_id,subsystem_id,revision_id,chip_name}`. Entries are named `hdaudioCxDy` or `ehdaudioXDy` depending on driver; match both (`ehdaudio` OBSERVED). Values are 32-bit hex: high half vendor, low half device.
- Controller: walk parents to the first PCI function. Codec `layout-id` is applied to that device's PCI path, so it must be exact.
- Role: vendor 8086, 10DE or 1002 codecs: DisplayAudio (UNCERTAIN, true for all known HDMI codecs). Others on HD Audio: AnalogueCodec. Class 0403/0401 controller with no codec found: add an issue W09, "sound chip not visible".
- Endpoints, Windows: children of class AudioEndpoint; read the form factor (`PKEY_AudioEndpoint_FormFactor`) instead of the translated name. Linux: `/proc/asound/card*/pcm*/info` and jack names, best effort.

**Network.** PCI class 02xx and USB network devices. `removable` for USB adapters unless marked fixed. Kind from table membership (T8), then class 0200 Ethernet, then Linux `wireless` folder or Windows `NdisPhysicalMedium`. Ignore virtual adapters: they have no PCI or USB parent.

**Bluetooth.** USB devices with an interface of class E0, subclass 01, protocol 01 (VERIFIED as the generic match in the Linux driver, [KERNEL-BTUSB]) or an ID in T8's Bluetooth list. Exclude protocol 04.

**SD readers.** PCI class 0805 or an ID in the Realtek reader list; USB devices from the same list.

**Fingerprint readers.** Windows class Biometric. Linux: ID in the reference list, or USB product text containing `fingerprint`. Low value in version 1; failures are silent.

**ACPI devices.** All present ACPI devices with HID, for rules such as laptop hot-key drivers.

### 3.12 Privacy

Never store, log, export or send: serial numbers (system, board, chassis, disk, EDID bytes 12 to 15 and the serial text descriptor), system UUID, MAC addresses, Wi-Fi names, host name, user name, file paths containing the user name, asset tags, Windows product data.

- Device instance IDs can contain USB serial numbers. Use them in memory only. `DeviceKey` for USB is `usb:<port path>`.
- **Do not save ACPI tables `MSDM` and `SLIC`.** They hold Windows licensing data (VERIFIED, [MS-MSDM]); `MSDM` carries the PC's Windows product key. Plain `acpidump -b` saves them. Also skip `BGRT` and `TPM2`; nothing needs them.
- SMBIOS raw tables are parsed in memory and never written.
- Our export is a plain file the user can read. Nothing is uploaded.

### 3.13 Consistency checks

Run after collection. Each produces an `Issue` or `Question`.

1. At least one GPU, one storage controller and one USB controller, else E05, E06, W10.
2. Exactly one chipset clue source, or agreement.
3. No duplicate `DeviceKey`; every reference resolves.
4. CPU and chipset generation plausible together (table by generation; UNCERTAIN, warn only).
5. Hybrid CPU: performance + efficiency = total.
6. Intel iGPU ID generation matches CPU generation (Kaby Lake-R with Kaby Lake graphics is fine).
7. ACPI completeness (3.14.4).

**Build gate.** The engine must refuse to build while any of these is Unknown and unanswered: CPU vendor; CPU features; boot mode; form factor; physical core count on AMD; chipset on AMD desktops and on Intel; GPU IDs; DSDT present; `booted_through_opencore != Yes`.

### 3.14 Dumping ACPI tables

#### 3.14.1 Windows

`GetSystemFirmwareTable` returns only the **first** table when several share a name (VERIFIED, [MS-GSFT]). PCs have many SSDTs, so it is not enough alone. The approach follows how ACPICA's own Windows tool does it (VERIFIED by reading, [ACPICA-WIN]).

1. `EnumSystemFirmwareTables('ACPI')`. Count signatures; note `n_ssdt`. DSDT and XSDT are not in this list; add them.
2. For every signature except SSDT: `GetSystemFirmwareTable('ACPI', sig)`, sized first with a null buffer. The signature is passed in memory byte order, so build it with `u32::from_le_bytes(*b"DSDT")`.
3. SSDTs from the registry, `HKLM\HARDWARE\ACPI\`: subkeys `SSDT`, `SSD1` to `SSD9`, `SSDA` to `SSDS`. Under each, open **every** `<OEM ID>\<OEM table ID>\<revision>` branch and read every `REG_BINARY` value. (ACPICA follows only one branch.)
4. Also fetch the first SSDT with the API and check it is in the set.
5. If DSDT is missing, retry from `HKLM\HARDWARE\ACPI\DSDT`. FACP may be stored as `FADT`, XSDT as `RSDT`.
6. Remove exact duplicates (same SHA-256).
7. Known limit: ACPICA notes that around 29 or more SSDTs the registry names wrap and an entry can be overwritten. `n_ssdt` reveals this.

Rights: Microsoft documents none for the API. Whether a standard user can read `HKLM\HARDWARE\ACPI` on every Windows build is **UNCERTAIN**. So: try without elevation; on `ERROR_ACCESS_DENIED`, or when tables are missing, offer the elevated helper.

#### 3.14.2 Linux

Files in `/sys/firmware/acpi/tables/` have mode 0400, owner root (VERIFIED, [KERNEL-ACPISYS]; OBSERVED). Root is always needed.

- `DSDT`, `SSDT` (only one) or `SSDT1`, `SSDT2`, … (several), other signatures likewise. Sort numerically, not as text.
- `dynamic/`: tables loaded while running. Save separately with `dynamic: true` and do not feed them to the ACPI engine by default, since the firmware loads them itself.
- `data/`: skip.
- Read to end of file; do not trust the file size.

#### 3.14.3 The elevated helper

A separate tiny binary of our own, `acpi-helper`, that takes no path or command arguments, reads only the fixed locations above, writes the tables to standard output (or a named pipe on Windows) in a simple length-prefixed format, and exits. It never writes files, so nothing in the user's folder ends up owned by an administrator.

- Windows: `ShellExecuteExW` with verb `runas`. The pipe name is random, access limited to the current user and administrators, and the helper refuses a second client. Helper must be code-signed like the main app.
- Linux: `pkexec` with a polkit policy file installed by the package. `pkexec` is part of the desktop system, not something we ship. If the app runs as an AppImage, root usually cannot read the mounted image, so the helper cannot be started from there (UNCERTAIN, known FUSE behaviour). Options: provide deb/rpm packages first, or show manual instructions. If no polkit agent answers, show F03.
- The user can cancel. That is not an error; show E04 with "Try again".

The parent treats helper output as untrusted: at most 256 tables, 16 MiB each, 64 MiB total.

#### 3.14.4 Validation

For each table: length at least 36 bytes; header length field equals the byte count; bytes sum to 0 modulo 256; signature is four printable characters. `FACS` has no checksum and a different header: check signature and its own length only.

- Bad checksum: keep, `Issue W11`. Some firmware ships bad checksums (UNCERTAIN), and dropping the DSDT would be worse.
- Length mismatch: re-read once, then drop.
- DSDT missing or invalid: `AcpiError::NoDsdt`, E07.
- SSDT count: Windows compares with `n_ssdt`, and with the number of entries in XSDT ((length - 36) / 8) minus known non-SSDT tables when XSDT is readable. Linux: complete by definition.
- Missing SSDTs: `MissingSsdt`; W12. The ACPI engine must then not conclude that an object is absent.

After success rerun the OpenCore check in 3.1.

#### 3.14.5 Loading an ACPI folder the user supplies

Accept `.aml`, `.dat`, `.bin`, or no extension, one level deep, also a subfolder named `ACPI`. Identify by content, not name. Reject text (`.dsl`) files with F04. Reject two different DSDTs with F05.

### 3.15 Importing a Hardware Sniffer `Report.json`

Optional input for people who already have one. Same limits as untrusted data: 5 MiB, UTF-8 with optional BOM, nesting 16, 2,000 entries per section, 512 characters per string.

#### 3.15.1 Schema

Top level is an object. All values are strings unless noted. Required = the reference validator rejects the report without it.

| Section | Required | Shape |
|---|---|---|
| `Motherboard` | yes | `Name`, `Chipset`, `Platform` (`Desktop`, `Laptop`); all required |
| `BIOS` | yes | `Version`, `Release Date`, `System Type` optional; `Firmware Type` (`UEFI`, `BIOS`), `Secure Boot` (`Enabled`, `Disabled`) required |
| `CPU` | yes | `Manufacturer` (`Intel`, `AMD`), `Processor Name`, `Codename`, `Core Count`, `CPU Count` (digits, zero-padded), `SIMD Features` (comma list); all required |
| `GPU` | yes | map name to: `Manufacturer` (`Intel`, `AMD`, `NVIDIA`), `Codename`, `Device ID`, `Device Type` (`Integrated GPU`, `Discrete GPU`, `Unknown`) required; `Subsystem ID`, `PCI Path`, `ACPI Path`, `Resizable BAR` optional |
| `Monitor` | no | map: `Connector Type` (`VGA`, `DVI`, `HDMI`, `LVDS`, `DP`, `eDP`, `Internal`, `Uninitialized`), `Resolution` (`WxH`) required; `Connected GPU` (a key of `GPU`) optional |
| `Network` | yes | map: `Bus Type`, `Device ID` required; `Subsystem ID`, paths optional |
| `Sound` | no | map: `Bus Type` (free text), `Device ID` required; `Subsystem ID`, `Audio Endpoints` (list of strings), `Controller Device ID` optional |
| `USB Controllers` | yes | as Network |
| `Input` | yes | map: `Bus Type` required; `Device`, `Device ID`, `Device Type` optional |
| `Storage Controllers` | yes | as Network, plus `Disk Drives` (list of strings) |
| `Biometric` | no | map: `Bus Type` required; `Device`, `Device ID` optional |
| `Bluetooth` | no | map: `Bus Type`, `Device ID` required |
| `SD Controller` | no | as Network |
| `System Devices` | no | map: `Bus Type` (free text) required; `Device`, `Device ID`, `Subsystem ID`, paths optional |

Value formats: `Bus Type` one of `PCI`, `USB`, `ACPI`, `ROOT` unless free text. `Device ID` `XXXX` or `XXXX-XXXX`, upper-case hex. `Subsystem ID` hex, optional `0x`. PCI path as in 3.4.4 but upper-case hex allowed. ACPI path: optional `\`, then `_SB`, then `.NAME` parts. Repeated names carry a suffix `_#1`, `_#2`; strip it for display.

#### 3.15.2 Our validation differs on purpose

1. Match keys and enum values without regard to case or surrounding spaces.
2. Unknown keys: ignore, count, mention once.
3. Missing `CPU`, `GPU` or `Motherboard`: reject (F02). Missing `Network`, `Input`, `USB Controllers`, `Storage Controllers`: accept, with an issue. Hardware Sniffer omits empty sections, so its own valid output for a PC without network hardware fails the reference validator.
4. One bad device does not reject the report. Drop that field; drop the device only if `Device ID` is unusable.
5. Accept extra connector names from Linux reports: `HDMI-A`, `HDMI-B`, `DVI-D`, `DVI-I`, `DVI-A`. The reference validator rejects them.
6. Accept `Legacy` as well as `BIOS` for `Firmware Type`; both give `BootMode::Legacy`. The reference validator allows only `BIOS`, while later reference code tests for `Legacy` after the user is asked. Forgetting this mapping would configure a legacy PC as if it were UEFI.
7. `Device ID` with only four digits is a device without a vendor. Keep the text, no `PciId`.

#### 3.15.3 Origin and trust

`SnifferLinux` if `BIOS` contains `Above 4G Decoding`, or `System Type` is absent and the date uses slashes. `SnifferWindows` if `System Type` is present. Else `SnifferUnknown`.

| Field | Windows report | Linux report |
|---|---|---|
| Names, IDs, subsystem IDs | trust | trust |
| Core count | trust | **discard**: counts threads, not cores. AMD: ask Q04. Intel: ask Q04 only if a rule needs it |
| CPU codename | recompute, see below | same |
| Platform | trust unless the CPU SKU says otherwise; then Q02 | same |
| Secure Boot `Disabled` | Unknown (it is also the failure value); `Enabled` trusted | Unknown |
| Firmware Type | trust; `UEFI` may also be a failure value, so show it for confirmation | trust |
| Resizable BAR `Disabled` | trust for AMD, Unknown for NVIDIA and Intel | Unknown |
| Resizable BAR `Enabled` | trust | trust |
| PCI paths | trust if `PciRoot(0x0)` | trust only if the PC is not HEDT/server class; else None |
| Monitor resolution | Imported; `0x0` is Unknown | same |
| Connector `Internal` | InternalOther. `Uninitialized`: Unknown | same |

Recompute the codename: a report has no family/model/stepping. Parse the SKU; if the codename in the report contradicts it (the table in 3.6.3), derive generation from the SKU number and mark `Inferred`. If the SKU cannot be parsed, keep the reported name, `Imported`.

Build `PciFunction` entries from all sections with a `Device ID` and `Bus Type: PCI`. `segment/bus/device/function` are unknown there; use `imported:<n>` keys, class from the section, and `Fact::Unknown` for the rest. Resolve `Connected GPU` by name and `Controller Device ID` by searching `System Devices`; if two match, leave unset.

ACPI tables: look next to the report for an `ACPI` folder and load it through 3.14.5. Without it the user can view compatibility but not build (E07). Remind the user the report must come from the PC that will run macOS (Q01).

### 3.16 Rust crates

Versions seen on crates.io on 2026-12-22; pin in `Cargo.lock`.

| Need | Crate | Note |
|---|---|---|
| Windows API | `windows` 0.101 (MIT/Apache-2.0) | Features: `Win32_Devices_DeviceAndDriverInstallation`, `Win32_Devices_Properties`, `Win32_Devices_Display`, `Win32_System_SystemInformation`, `Win32_System_Threading`, `Win32_Storage_FileSystem`, `Win32_UI_Shell`. Confirm feature names at compile time |
| Registry | `windows-registry` 0.101 | |
| CPUID | `raw-cpuid` 11.6 (MIT) | |
| SMBIOS parsing | `dmidecode` 1.0 (MIT) or our own parser for types 0, 1, 2, 3, 4 | `smbios-lib` 0.9 also collects by itself; we want to pass bytes in. Own parser is about 150 lines and easier to fuzz |
| Linux sysfs | `std::fs` only | Avoid `udev` (needs the C library) and `procfs` (few fields needed) |
| POSIX calls | `nix` 0.32 | uname, statfs |
| EDID | own 60-line parser | Existing pure Rust crates are from 2019; `libdisplay-info` needs a C library |
| PCI/USB names | generate our own table from `pci.ids` and `usb.ids` at build time | `pci-ids` 0.2 and `usb-ids` 1.2026 also do this |
| Binary structs | `zerocopy` 0.8 | For Windows variable-length structs |
| JSON, schema, TS | `serde`, `serde_json` (`preserve_order`), `schemars` 1.2, `ts-rs` 12 | |
| Other | `regex`, `sha2`, `thiserror` 2 | |
| WMI (developer command only) | `wmi` 0.18 | Optional feature, off by default |

For testability all OS access goes through two traits. `SysfsRoot(PathBuf)` for Linux lets tests point at a captured folder tree. `WinProbe` for Windows returns plain records (`DevNode { instance_id, props }`, registry reads, firmware tables, display paths) and has a JSON-backed fake. All parsing and rules compile and run on every platform.

---

## 4. Data tables

Do not retype. Write one converter script (`tools/convert-reference-data`) that parses the Python with an AST reader, **without executing it**, and writes JSON with an attribution header: source repository, commit, file, symbol, licence. Commit the JSON.

`OCS` = OpCore Simplify clone, commit `14a09b8`. `HS` = github.com/lzhoang2801/Hardware-Sniffer, commit `afcaa00`. Both BSD 3-Clause, copyright 2024 lzhoang2601.

| # | Source | Rows | Meaning | Target format |
|---|---|---|---|---|
| T1 | OCS `Scripts/datasets/cpu_data.py`: `IntelCPUGenerations`, `AMDCPUGenerations` | 77, 43 | Codename spellings. List order is used as rules in the reference | Enum variants with `legacy_name`, `generation` added by hand |
| T1b | HS `Scripts/datasets/cpu_data.py`: `identifier` | 161 | (codename, "Family F Model M Stepping S", optional hint) | Test data only. Section 3.6.3 replaces it |
| T2 | HS `Scripts/datasets/chipset_data.py`: `chipset_controllers` | 292 | ISA bridge ID to chipset name | `{ "8086-A305": "Z390" }`. Drop `1022-790E` and the rows with ID `8086-????` (repeated placeholder). Two real IDs are listed twice: `A309` must be C246 and `068D` must be HM470 (VERIFIED, [PCI-IDS]); the second entry is right in both cases |
| T3 | OCS `Scripts/datasets/chipset_data.py`: `AMDChipsets` | 42 | AMD names | Tokens for 3.2.2, except `AMD` and the `… Series` names |
| T3b | same file: `IntelChipsets` | 184 | Intel vocabulary in age order | Used only to check that T2 names are known. All T2 names are in it |
| T4 | HS `Scripts/datasets/gpu_data.py`: `IntelGPUDeviceIDs` (same content size in OCS `gpu_data.py`) | 58 groups, 453 IDs | codename to device IDs | `{ "3E98": { codename, kind } }` |
| T5 | HS `gpu_data.py`: `IntelDiscreteGPUCodenames` | 6 | Intel discrete codenames | Merge into T4 `kind` |
| T6 | HS `Scripts/gpu_identifier.py`: `identify_amd_graphics` | about 60 branches | device ID prefix to codename; integrated or discrete | `[{ prefix, codename, kind }]`. This one is code, so convert by hand and review |
| T7 | HS `gpu_data.py`: `NvidiaGPUDeviceIDs` | 11 groups, 953 IDs | codename to device IDs | as T4 |
| T8 | OCS `Scripts/datasets/pci_data.py`: `BluetoothIDs` 221, `WirelessCardIDs` 142, `EthernetIDs` 221, `WirelessUSBIDs` 496, `RealtekCardReaderIDs` 14 | as listed | device categories for classification | `{ id: [categories] }`. Kext choice by list position belongs to the kext spec |
| T9 | OCS `pci_data.py`: `InputIDs` | 99 | touchpad IDs, ACPI HID or VID+PID | `[{ id, group }]`. Row 75 reads `O44E1220` with the letter O; almost certainly `044E1220` |
| T10 | OCS `pci_data.py`: `IntelVMDIDs` | 15 | Intel VMD controllers | set |
| T11 | OCS `pci_data.py`: `IntelSSTIDs` | 23 | audio controllers that can run in DSP mode | set |
| T12 | OCS `pci_data.py`: `FingerprintSensorIDs` | 1 | fingerprint readers | set |
| T13 | `pci.ids`, `usb.ids` (upstream projects) | whole files | names | Compact binary at build time. `pci.ids` states GPL v2+ **or** 3-clause BSD (VERIFIED); choose BSD. Check the `usb.ids` header the same way |

Converter checks: every ID matches `^[0-9A-F]{4}(-[0-9A-F]{4})?$`; no ID in two GPU groups; duplicates fail the build unless listed in an override file with a reason.

---

## 5. Failure cases

Text is final copy for beginners. `{…}` is filled in. Every screen offers "Details" (technical text, safe to share) and "Try again" where it makes sense.

| Code | Situation | Message | Blocks? |
|---|---|---|---|
| E01 | ARM or 32-bit PC | "This PC uses a type of processor that macOS cannot be set up on with this app. It needs a 64-bit Intel or AMD processor." | Yes |
| E02 | Real Mac | "This is already a Mac. This app is for PCs, so there is nothing to do here." | Yes |
| E03 | Booted through OpenCore/Clover | "This PC was started through a Hackintosh boot loader, which hides some of its real details. Restart, open the boot menu and choose Windows (or Linux) directly, then scan again." | Yes, until rescanned or overridden in advanced mode |
| E04 | User declined the administrator prompt | "We need your permission once to read a description of your PC from its firmware. We only read it. Nothing is changed." Button: "Try again" | Build only |
| E05 | No GPU found | "We could not find a graphics card. If you are using remote desktop or a special Windows start-up mode, start Windows normally and scan again." | Yes |
| E06 | No storage controller | "We could not find the part that connects your drives. Please scan again. If this keeps happening, send us the details." | Yes |
| E07 | No DSDT | "Your PC's firmware description could not be read, so we cannot build safe settings for it." | Build only |
| W01 | Virtual machine | "This looks like a virtual computer ({name}), not a real PC. The result will only fit this virtual computer." | No |
| W02 | Windows PE | "Windows is running in a limited repair mode, so some parts cannot be seen. For best results start Windows normally." | No |
| W03 | No monitor information | "We could not see which screen is connected. You can tell us in the next step." | No |
| W04 | Drives behind RST/VMD | "Your drives are running in a mode that macOS cannot see (Intel RST or VMD). You will need to change this in the BIOS. Do not change it yet: Windows may stop starting if it is not prepared first. We will guide you." | Later step |
| W05 | Unknown GPU make | "We found a graphics part we do not recognise ({id}). macOS probably cannot use it." | No |
| W06 | Laptop iGPU missing | "Your laptop's built-in graphics seem to be switched off. Set graphics to 'Hybrid' or 'Auto' in your laptop's software or BIOS, restart and scan again." | No |
| W07 | Some cores off | "Some processor cores are switched off. That is fine, but if you turn them on later you will need to build again." | No |
| W08 | Unknown CPU | "Your processor is newer or rarer than the ones we know ({name}). We will not guess settings for it." | Build only |
| W09 | No sound chip | "We could not identify your sound chip. macOS may start without sound." | No |
| W10 | No USB controller | "We could not see your USB ports' controller. Please scan again." | No |
| W11 | Bad ACPI checksum | "A small error was found in your PC's firmware description. This is usually harmless." | No |
| W12 | Missing SSDTs | "Part of your PC's firmware description could not be read ({got} of {expected}). Try again with administrator permission." | Build only |
| F01 | Import: not JSON | "This file is not a hardware report. Look for a file named Report.json." | Yes |
| F02 | Import: key parts missing | "This report is incomplete: {parts} missing. Please create a new one, or scan this PC directly." | Yes |
| F03 | Linux: no permission prompt available | "Your Linux system cannot show a permission window. Open 'Help' for the two commands that save the needed files, then choose the folder here." | Build only |
| F04 | Import: ACPI text files | "These files are in a readable text form. We need the original files ending in .aml or .dat." | Yes |
| F05 | Import: two DSDTs | "This folder contains files from two different PCs. Please choose a folder made from one PC only." | Yes |

Never show raw error codes, registry paths or function names outside "Details".

---

## 6. Decisions: user or automatic

### 6.1 Questions for the user

Ask only when the fact is unknown or in conflict. At most one question per screen, with a picture and an "I don't know" answer.

| ID | Question | Options | Safe default |
|---|---|---|---|
| Q01 | "Will macOS run on this PC?" | This PC / Another PC | This PC. "Another PC" leads to import or export instructions |
| Q02 | "Is this a laptop or a desktop?" | Laptop / Desktop / All-in-one / Mini PC | None; must answer. Everybody can answer this |
| Q03 | "What is the name of your motherboard?" with help text on where to find it, plus a searchable list of chipsets | list / I don't know | "I don't know" stops the build on AMD desktops and offers help. No silent default |
| Q04 | "How many cores does your processor have?" prefilled if the SKU is known | number / I don't know | None. "I don't know" links to the maker's page for the exact model and blocks the build on AMD |
| Q05 | "Which screen connector do you use?" (only if W03 or `Other`) | pictures of VGA, DVI, HDMI, DisplayPort, built-in | Skip; mark Unknown |

Q03 and Q04 answers are stored as `UserConfirmed` and shown again on the summary page.

### 6.2 Automatic

- Which API or fallback to use, retries, ID database names.
- Ignoring virtual adapters, docks' USB network adapters (kept but `removable`), virtual displays.
- Skipping sensitive tables and serial numbers. No option to include them.
- Recomputing codenames on import.
- Trying ACPI without elevation first on Windows.

### 6.3 Not decided here

Any BIOS change (Secure Boot, CSM, SATA mode, VMD, Resizable BAR). Detection reports the current state only. The BIOS checklist must warn that changing firmware settings can trigger a BitLocker recovery prompt, so the user should have the recovery key first; Microsoft lists firmware and boot changes among the triggers ([MS-BITLOCKER]). We do not detect BitLocker in version 1, so on Windows always show the warning.

---

## 7. Test cases

### 7.1 CPU

Identity from signature and brand string. Rows marked * use the CPUID decoding example.

| Brand | Signature | Family/model/stepping | Codename | Segment |
|---|---|---|---|---|
| `Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz` * | 0x906EA | 6/158/10 | Coffee Lake-S | Desktop |
| `Intel(R) Core(TM) i9-9900K CPU @ 3.60GHz` * | 0x906ED | 6/158/13 | Coffee Lake-S | Desktop |
| `Intel(R) Core(TM) i7-9750H CPU @ 2.60GHz` | 0x906ED | 6/158/13 | Coffee Lake-H | Mobile |
| `Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz`, GPU 5917 * | 0x806EA | 6/142/10 | Kaby Lake-R | Mobile |
| `Intel(R) Core(TM) i5-8259U CPU @ 2.30GHz`, GPU 3EA5 | 0x806EA | 6/142/10 | Coffee Lake-U | Mobile |
| `Intel(R) Core(TM) i7 CPU         860  @ 2.80GHz` * | 0x106E5 | 6/30/5 | Lynnfield | Desktop |
| `Intel(R) Core(TM) i7 CPU       Q 720  @ 1.60GHz` | 0x106E5 | 6/30/5 | Clarksfield | Mobile |
| `Intel(R) Core(TM) i5 CPU         650  @ 3.20GHz` * | 0x20655 | 6/37/5 | Clarkdale | Desktop |
| `Intel(R) Core(TM) i5 CPU       M 520  @ 2.40GHz` | 0x20655 | 6/37/5 | Arrandale | Mobile |
| `Intel(R) Pentium(R) CPU G4560 @ 3.50GHz` | 0x906E9 | 6/158/9 | Kaby Lake | Desktop |
| `Intel(R) Core(TM) i7-4930K CPU @ 3.40GHz` * | 0x306E4 | 6/62/4 | Ivy Bridge-E | Hedt |
| `Intel(R) Xeon(R) CPU E3-1230 v3 @ 3.30GHz` * | 0x306C3 | 6/60/3 | Haswell | Desktop |
| `13th Gen Intel(R) Core(TM) i9-13980HX` * | 0xB0671 | 6/183/1 | Raptor Lake-HX | Mobile |
| `AMD Ryzen 7 5800X3D 8-Core Processor` * | 0xA20F12 | 25/33/2 | Vermeer | Desktop |
| `AMD Ryzen 7 3700X 8-Core Processor` * | 0x870F10 | 23/113/0 | Matisse | Desktop |
| `Intel(R) Core(TM) Ultra 9 285K` | any, 6/198/2 | 6/198/2 | Arrow Lake-S | Desktop |
| Unlisted model, family 6 model 250 | | 6/250/0 | Unknown(NotInTable), W08 | from SKU |

Test signatures pair a brand string with a decodable value to exercise the code; they are not a claim about every retail stepping.

SKU parsing: `Intel(R) Xeon(R) CPU           X5690  @ 3.47GHz` gives line `X`, number `5690`. `AMD Ryzen Threadripper PRO 5995WX 64-Cores` gives `5995`, `WX`. `AMD Ryzen AI 9 HX 370 w/ Radeon 890M` gives `370`. `Intel(R) N100` gives `N100`. `Intel(R) Core(TM)2 Duo CPU     E8400  @ 3.00GHz` gives `None`.

Features: a CPU with SSE4a but neither SSE4.1 nor SSE4.2 (AMD family 16) must have `sse4_1 == false` and `sse4_2 == false`.

Cores: Linux fixture with 16 logical CPUs, 8 distinct (package, die, core) triples gives `physical_cores = 8`. Windows fixture with 24 core records, 8 of class 1 and 16 of class 0 gives 24 total, 8 performance, 16 efficiency.

### 7.2 Paths

| Input | Output |
|---|---|
| `PCIROOT(0)#PCI(0200)` | `PciRoot(0x0)/Pci(0x2,0x0)` |
| `PCIROOT(0)#PCI(0100)#PCI(0000)` | `PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)` |
| `PCIROOT(0)#PCI(1C04)#PCI(0000)` | `PciRoot(0x0)/Pci(0x1c,0x4)/Pci(0x0,0x0)` |
| `PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(5)` | None |
| `ACPI(_SB_)#ACPI(PCI0)#ACPI(PEG0)#ACPI(PEGP)` | `\_SB.PCI0.PEG0.PEGP`, exact |
| `ACPI(_SB_)#ACPI(PCI0)#ACPI(LPC_)` | `\_SB.PCI0.LPC` |
| Linux `/sys/devices/pci0000:00/0000:00:1c.4/0000:02:00.0`, root uid `0` | `PciRoot(0x0)/Pci(0x1c,0x4)/Pci(0x0,0x0)` |
| Linux `/sys/devices/pci0000:40/0000:40:01.1/0000:41:00.0`, root uid `1` | `PciRoot(0x1)/Pci(0x1,0x1)/Pci(0x0,0x0)` |
| Same, uid file missing, two roots present | None, Unknown |
| Linux path with a second `pci10000:e0` component | None, behind VMD |
| Linux `\_SB_.PCI0.I2C1.ETPD` | `\_SB.PCI0.I2C1.ETPD` |

### 7.3 IDs

| Input | Output |
|---|---|
| `PCI\VEN_144D&DEV_A808&SUBSYS_A801144D&REV_00\…` | id 144D-A808; subsystem vendor 144D, device A801; `to_pci_legacy()` = `A801144D` |
| `HDAUDIO\FUNC_01&VEN_10EC&DEV_0295&SUBSYS_10431A00&REV_1000\…` | id 10EC-0295; subsystem vendor 1043, device 1A00 |
| Linux codec `vendor_id` `0x8086280f`, `subsystem_id` `0x80860101` | id 8086-280F; subsystem 8086/0101; DisplayAudio |

### 7.4 System

| Input | Expected |
|---|---|
| Chassis 0x8A (lock bit set) | type 10, Laptop |
| Chassis 31, battery, eDP panel | Laptop |
| Chassis 2, no battery, HDMI monitor | Unknown, Q02 |
| Chassis 3, battery `PNP0C0A`, eDP panel | Conflict, Q02 |
| Board `TUF GAMING X670E-PLUS`, PCI 1022-43F7 | X670E, Exact |
| System model `MS-7C02`, board `B450 TOMAHAWK MAX (MS-7C02)`, PCI 1022-43D5 | B450, Exact |
| Board `Default string`, PCI 1022-43EE | 500 Series, SeriesOnly |
| Board name `B450…`, PCI 1022-43EE | Conflict, Q03 |
| ISA bridge 8086-A305 | Z390, Exact |
| ISA bridge 8086-A309 | C246, Exact |
| ISA bridge 8086-FFFE | Unknown(NotInTable) |

### 7.5 Firmware, GPU, storage

| Input | Expected |
|---|---|
| Linux SecureBoot bytes `06 00 00 00 01` | Enabled |
| `06 00 00 00 00` | Disabled |
| UEFI, efivars not mounted | Unknown, not Disabled |
| Windows, UEFI, Secure Boot key missing | Unknown |
| dGPU BARs 256 MiB, 2 MiB | `large_bar` false |
| dGPU BARs 16 GiB, 32 MiB | `large_bar` true |
| dGPU, no resources | Unknown |
| NVIDIA dGPU + Intel UHD 8086-3E98 | order: NVIDIA, Intel; `integrated_gpu()` = Intel |
| Controller 8086-467F | Vmd, `hides_nvme` true, W04 if boot disk below it |
| AHCI with `remapped_nvme` = 1 | `hides_nvme` true |
| Output technology 0x80000000 | InternalOther, internal |
| `card1-HDMI-A-1`, connected | Hdmi |
| EDID with bad checksum, `modes` first line `1920x1080` | 1920x1080 |

### 7.6 ACPI

1. Windows fake: enum list `[APIC, FACP, SSDT x3]`; registry has `SSDT`, `SSD1`, `SSD2`. Result: DSDT, three SSDTs, Complete.
2. Same, but `SSD2` missing: `MissingSsdt { expected: 3, got: 2 }`, W12.
3. Registry `SSDT` key holding two OEM branches: both read.
4. `MSDM` in the list: never appears in the output, manifest or logs.
5. Table with last byte altered: kept, W11.
6. Any SSDT with OEM ID `CORP`: `booted_through_opencore = Yes`, E03.
7. Linux names `SSDT1, SSDT2, SSDT10`: instances in that order.
8. Helper output claiming a 2 GiB table: rejected without allocating.

### 7.7 Import

1. Minimal valid Windows report: loads, origin SnifferWindows.
2. No `Network` section: loads with an issue (the reference rejects it).
3. `Firmware Type: "BIOS"`: Legacy.
4. Linux report, `Core Count: "16"`, AMD Ryzen 7 5800X: cores Unknown, Q04 prefilled with 8 only if our SKU data has it, else empty.
5. `Codename: "Coffee Lake-U"` with `Processor Name: "Intel(R) Core(TM) i9-9900K"`: corrected to Coffee Lake-S, Inferred.
6. `Connector Type: "HDMI-A"`: Hdmi.
7. NVIDIA GPU with `Resizable BAR: "Disabled"`: Unknown.
8. 50 MiB file, or 10,000 nested arrays: F01, no crash, no large allocation.
9. `ACPI Path: "\\_SB.PCI0.GFX0"` and `"_SB.PCI0.GFX0"`: same result.

### 7.8 Fixtures and fuzzing

- Collect anonymised real captures (a developer command `capture --redact`) for at least: Intel desktop with iGPU only, Intel + AMD, Intel laptop with I2C touchpad, NVIDIA Optimus laptop, AMD AM4, AMD AM5, AMD APU laptop, X299 or TRX40 (multi-root), RST or VMD laptop, German and Chinese Windows.
- Run each PC under Windows and Linux; both profiles must agree on every field except names and `Source`.
- Fuzz with `cargo-fuzz`: SMBIOS, EDID, ACPI header, report import, helper stream, Windows location paths.
- Property test: `detect` as a standard user never triggers UAC.

---

## 8. Scope

**Version 1**

- Windows 10 and 11 x64: everything above.
- Linux: collection code and fixtures share the same core; ship when Windows is stable. deb/rpm with polkit.
- Report import, own profile export and import.
- Questions Q01 to Q05.

**Later**

- macOS host: import only at first. A PC already running macOS through OpenCore shows spoofed data, so live detection there would be misleading. Hardware Sniffer refuses macOS for the same reason.
- Firmware settings hints: CFG Lock through `/dev/cpu/0/msr` on Linux (root). Windows would need a kernel driver, which we will not ship.
- BitLocker status, memory size, per-port USB mapping, Thunderbolt security level.
- A redacted "share my hardware" file for support.

---

## 9. Provenance

### 9.1 Reference code used for facts or behaviour

OpCore Simplify, BSD 3-Clause, (c) 2024 lzhoang2601, commit `14a09b8`:

- Report schema and value formats: `Scripts/report_validator.py:12-28` (patterns), `:30-217` (sections), `:219-294` (validation behaviour).
- Which fields matter and how they are used: `Scripts/compatibility_checker.py:71-488`; `Scripts/config_prodigy.py:255-275, 338-420, 476-483, 725-765, 885-900`; `Scripts/kext_maestro.py:155-395`; `Scripts/smbios.py:94-146`; `Scripts/acpi_guru.py:2043, 3235-3310`.
- Firmware type `Legacy` versus `BIOS`: `Scripts/hardware_customizer.py:28-50`; `OpCore-Simplify.py:298-320`.
- Linux table folder, `.aml` naming and table checks: `Scripts/dsdt.py:53-115, 502-580`. That file is based on work by CorpNewt.
- Tables: `Scripts/datasets/cpu_data.py`, `chipset_data.py`, `gpu_data.py`, `pci_data.py` (symbols in section 4). `InputIDs` typo at `pci_data.py:314`.

Hardware Sniffer, BSD 3-Clause, (c) 2024 lzhoang2601, commit `afcaa00`, read on GitHub, never run:

- `Scripts/platforms/windows.py` (collection order, SIMD bit list, `PCSystemType`, Resizable BAR value, Secure Boot and firmware registry values).
- `Scripts/platforms/linux.py` (sysfs sources, thread counting, Secure Boot parsing, connector names).
- `Scripts/device_locator.py` (location path conversion), `Scripts/cpu_identifier.py`, `Scripts/gpu_identifier.py`, `Scripts/datasets/*`.

No reference code is copied. Data tables converted from these projects keep their copyright notice and licence text in `THIRD_PARTY_NOTICES`.

### 9.2 Primary sources

| Key | Source |
|---|---|
| MS-GSFT | learn.microsoft.com, `GetSystemFirmwareTable` |
| MS-FWTYPE | learn.microsoft.com, `GetFirmwareType` and `FIRMWARE_TYPE` |
| MS-FWENV | learn.microsoft.com, `GetFirmwareEnvironmentVariable` |
| MS-PCI-ID | learn.microsoft.com, Identifiers for PCI devices |
| MS-HDA-ID | learn.microsoft.com, Identifiers for HDAUDIO devices |
| MS-LOC | learn.microsoft.com, `DEVPKEY_Device_LocationPaths` |
| MS-WMI-CS | learn.microsoft.com, `Win32_ComputerSystem` |
| MS-ENCLOSURE | learn.microsoft.com, `Win32_SystemEnclosure` |
| MS-QDC, MS-OUTTECH, MS-PREF | learn.microsoft.com, `QueryDisplayConfig`, `DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY`, `DISPLAYCONFIG_TARGET_PREFERRED_MODE` |
| MS-LOGCONF | learn.microsoft.com, `CM_Get_First_Log_Conf`, `CM_Get_Next_Res_Des` |
| MS-HIDI2C | learn.microsoft.com, HID over I2C plug and play |
| MS-MSDM | learn.microsoft.com, Microsoft Software Licensing Tables |
| MS-BITLOCKER | learn.microsoft.com, BitLocker recovery overview |
| ACPICA-WIN, ACPICA-TBL | github.com/acpica/acpica, `source/os_specific/service_layers/oswintbl.c`, `source/include/actbl.h` |
| DMIDECODE | dmidecode `dmi_chassis_type` (GitHub mirror) |
| KERNEL-* | github.com/torvalds/linux: `arch/x86/include/asm/intel-family.h` v6.12 (FAM); `arch/x86/kernel/cpu/amd.c` (AMD); `Documentation/ABI/testing/sysfs-bus-acpi` (ABI); `drivers/acpi/sysfs.c` (ACPISYS); `fs/efivarfs/super.c` (EFIVARS); `drivers/gpu/drm/drm_connector.c` (DRM); `include/uapi/linux/input.h` (INPUT); `drivers/hid/i2c-hid/i2c-hid-acpi.c` (I2CHID); `drivers/bluetooth/btusb.c` (BTUSB); `drivers/ata/ahci.c` (AHCI); `arch/x86/events/intel/core.c` (PERF) |
| UEFI-10 | UEFI 2.11, section 10, Device Path Protocol. The UID sentence was read through a search excerpt, not the page itself |
| PCI-IDS | github.com/pciutils/pciids |
| OC-CONF | acidanthera OpenCorePkg, `Docs/Configuration.tex` (ACPI section; `SpoofVendor`) |
| DORT-ZEN, DORT-CFL, DORT-DUMP | Dortania OpenCore Install Guide, `AMD/zen.md`, `config.plist/coffee-lake.md`; Getting Started With ACPI, `Manual/dump.md` |
| AMD-VANILLA | github.com/AMD-OSX/AMD_Vanilla, README |

---

## 10. Open questions

1. Can a standard Windows user read all of `HKLM\HARDWARE\ACPI` on current Windows 10 and 11 builds? This decides whether most users ever see a UAC prompt. Test first.
2. What does Windows put in `PCIROOT(n)` on X299, X399 and TRX40? Compare with `_UID` on real machines before enabling PCI paths there.
3. Is 256 MiB the right limit for `large_bar` on workstation cards?
4. AMD: with cores disabled in the BIOS, should the kernel patch use the enabled or the full core count? The patch README only says "physical core count".
5. How should i5-8250U class laptops (Kaby Lake-R) be treated by the SMBIOS and graphics rules? The reference calls them Coffee Lake-U. Must be settled with those specs.
6. Linux distribution format: AppImage and polkit do not fit together. deb/rpm/Flatpak decision needed. Flatpak would hide sysfs and ACPI and is probably unsuitable.
7. Which T2 ISA bridge IDs identify X58 boards?
8. Do we want an advanced override for E03? Some users have no way to start Windows except through OpenCore.
