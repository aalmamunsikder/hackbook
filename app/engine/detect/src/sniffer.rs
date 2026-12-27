//! Imports a `Report.json` made by Hardware Sniffer.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use hackbook_data::{HardwareData, PciGroup, TouchpadGroup, UsbGroup};
use hackbook_types::{
    AcpiLocation, AcpiPath, AudioDevice, AudioEndpoint, AudioRole, BluetoothDevice, Board, BootMode, Bus, ChildKind,
    CollectionInfo, Connector, CpuCodename, CpuFeatures, CpuInfo, CpuSegment, CpuTopology, CpuVendor, DeviceKey, Drive, Fact,
    Firmware, FormFactor, Gpu, GpuKind, GpuVendor, HardwareProfile, HwId, InputDevice, InputKind, Message, Monitor,
    NetworkDevice, Origin, PciClass, PciDevicePath, PciFunction, PciId, PeripheralDevice, PeripheralKind, Resolution,
    SecureBoot, StorageController, StorageMode, SubsystemId, Tri, UnknownReason, UsbController, UsbHostKind, UsbId,
};
use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use crate::linux::{codec_role, is_thunderbolt, is_usb_wifi, pci_net_kind, natural};
use crate::{clean, cpu, facts, Blocks, Detection, ImportError, Issue, IssueCode, QuestionCode};

const MAX_BYTES: usize = 5 << 20;
const MAX_DEPTH: usize = 16;
const MAX_ENTRIES: usize = 2_000;
const MAX_TEXT: usize = 512;
/// More values than 14 full sections could ever hold.
const MAX_VALUES: usize = 400_000;
/// More drives than any PC has, in the whole report.
const MAX_DRIVES: usize = 256;
/// How many devices of a section are used. Far more than a PC has, but few enough that
/// every later step stays fast.
const SECTIONS: [(&str, usize); 11] = [
    ("GPU", 16),
    ("Monitor", 32),
    ("Network", 64),
    ("USB Controllers", 64),
    ("Storage Controllers", 64),
    ("System Devices", 1_000),
    ("Sound", 64),
    ("Bluetooth", 32),
    ("Input", 128),
    ("SD Controller", 16),
    ("Biometric", 16),
];
/// PCI devices of the section "System Devices", which has many others as well.
const MAX_SYSTEM_PCI: usize = 256;

/// Reads a report with the tables that ship with the app (spec 01, section 3.15).
///
/// The bytes are untrusted: at most 5 MiB, 16 levels, 2,000 entries per section and
/// 512 characters per text. Of a section with more devices than a PC can have, and of
/// more than 256 drives in the whole report, only the first ones are used, and an issue
/// says so. Devices with the same name stay separate devices. A leading byte order mark
/// is fine. Values that the report
/// cannot know are `Unknown`: the core count of a Linux report counts threads and is kept as such, and
/// `Disabled` for Secure Boot is also its value for "could not read". The code name of
/// the processor is worked out again, and a feature that the list leaves out is only answered
/// if the family of the processor or a complete list decides it. How a storage controller works comes from its id, or
/// from the name of its driver. The report does not say what is on a drive, so
/// `holds_running_os`, `in_use` and `holds_windows` stay `Unknown`. Devices get `DeviceKey::imported` keys, and
/// drives have no size, because the report does not contain it.
pub fn import_sniffer_report(json: &[u8]) -> Result<Detection, ImportError> {
    import_sniffer_report_with(json, HardwareData::bundled()?)
}

/// Like [`import_sniffer_report`], with other tables. For tests.
pub fn import_sniffer_report_with(json: &[u8], data: &HardwareData) -> Result<Detection, ImportError> {
    let Report { sections: report, repeated } = parse(json)?;
    let mut import = Import { data, functions: Vec::new(), next: 0, skipped: 0, left_out: BTreeMap::new(), repeated, trust_paths: false };

    // Without these three there is nothing to tell the user.
    let parts = ["Motherboard", "CPU", "GPU"];
    let missing: Vec<&'static str> = parts.into_iter().filter(|part| section(&report, part).is_none()).collect();
    if !missing.is_empty() {
        return Err(ImportError::Incomplete { missing });
    }
    let bios = section(&report, "BIOS");
    let origin = origin(bios);
    let empty = Map::new();
    let bios = bios.unwrap_or(&empty);
    let is_x64 = import.text(bios, "System Type").is_some_and(|text| text.to_ascii_lowercase().starts_with("x64"));
    let cpu = import.cpu(section(&report, "CPU").unwrap_or(&empty), origin, is_x64);
    // Linux reports number every root bridge 0, which is wrong on big platforms.
    import.trust_paths = origin == Origin::SnifferWindows || cpu.is_hedt().is_no();

    let motherboard = section(&report, "Motherboard").unwrap_or(&empty);
    let mut board = Board { board_model: import.text(motherboard, "Name").and_then(|name| clean::name(&name)), ..Board::default() };
    board.display_name = board.board_model.clone().unwrap_or_default();

    let (gpus, gpu_names) = import.gpus(&report, origin);
    let monitors = import.monitors(&report, &gpu_names);
    let (storage, mut drives) = import.storage(&report);
    let usb = import.usb(&report);
    let network = import.network(&report);
    import.system_devices(&report);
    let audio = import.audio(&report);
    let bluetooth = import.bluetooth(&report);
    let input = import.input(&report);
    let other = import.readers(&report);

    let ids: Vec<PciId> = import.functions.iter().map(|function| function.id).collect();
    let reported_chipset = import.text(motherboard, "Chipset").and_then(|name| clean::name(&name));
    let platform = import.text(motherboard, "Platform");
    let form_factor = platform_fact(platform.as_deref(), &cpu);
    let form = form_factor.or_unknown();
    board.chipset = chipset(reported_chipset, &board, &ids, &cpu, data);

    let internal = facts::panel_seen(&monitors);
    let (started_through_opencore, real_mac) = facts::opencore_clue(&board, &cpu, Tri::Unknown);
    let virtual_machine = clean::virtual_machine(None, board.board_model.as_deref());
    import.drop_shared_paths();
    import.place_drives(&mut drives, origin);
    let firmware = import.firmware(bios, origin);

    let profile = HardwareProfile {
        collection: CollectionInfo { origin, virtual_machine, real_mac, ..CollectionInfo::default() },
        has_internal_panel: facts::internal_panel(form, internal, Tri::Unknown),
        form_factor,
        board,
        firmware,
        cpu,
        gpus,
        monitors,
        storage,
        drives,
        network,
        usb,
        audio,
        bluetooth,
        input,
        other,
        pci: import.functions,
        started_through_opencore,
        ..HardwareProfile::default()
    };
    let mut issues = incomplete(&report, import.skipped, &import.left_out);
    let mut questions = vec![facts::question(QuestionCode::WhichPc)];
    facts::check(&profile, &mut issues, &mut questions);
    Ok(Detection { profile, questions, issues })
}

// ---- reading the file ---------------------------------------------------

type Object = Map<String, Value>;

struct Report {
    sections: Object,
    repeated: BTreeSet<String>,
}

fn parse(json: &[u8]) -> Result<Report, ImportError> {
    if json.len() > MAX_BYTES {
        return Err(ImportError::NotAReport);
    }
    let json = json.strip_prefix(b"\xef\xbb\xbf").unwrap_or(json);
    check_shape(json).ok_or(ImportError::NotAReport)?;
    let mut repeated = BTreeSet::new();
    let mut reader = serde_json::Deserializer::from_slice(json);
    let value = Reader { level: 0, repeated: &mut repeated }.deserialize(&mut reader).map_err(|_| ImportError::NotAReport)?;
    reader.end().map_err(|_| ImportError::NotAReport)?;
    match value {
        Value::Object(sections) => Ok(Report { sections, repeated }),
        _ => Err(ImportError::NotAReport),
    }
}

/// Reads JSON without losing what has the same name as something before it. The normal
/// reader keeps only the last one.
struct Reader<'a> {
    /// 0 for the whole report, 1 for a section, 2 for a device.
    level: usize,
    repeated: &'a mut BTreeSet<String>,
}

impl<'de> DeserializeSeed<'de> for Reader<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, reader: D) -> Result<Value, D::Error> {
        reader.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Reader<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a hardware report")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = list.next_element_seed(Reader { level: self.level + 1, repeated: self.repeated })? {
            if self.level < 2 && values.len() >= MAX_ENTRIES {
                return Err(A::Error::custom("too many entries"));
            }
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some(name) = map.next_key::<String>()? {
            let value = map.next_value_seed(Reader { level: self.level + 1, repeated: self.repeated })?;
            // Sections are found without regard to case and outer spaces, so these are equal too.
            let known = if self.level == 0 && !values.contains_key(&name) {
                values.keys().find(|known| known.trim().eq_ignore_ascii_case(name.trim())).cloned()
            } else {
                None
            };
            let name = known.unwrap_or(name);
            match values.get_mut(&name) {
                None => {
                    values.insert(name, value);
                }
                Some(first) => match (first, value) {
                    // The same section again: its devices belong to the first one.
                    (Value::Object(first), Value::Object(more)) if self.level == 0 => {
                        for (name, value) in more {
                            add_repeated(first, name, value, self.repeated);
                        }
                    }
                    (_, value) if self.level == 1 => add_repeated(&mut values, name, value, self.repeated),
                    (first, value) => join(first, value),
                },
            }
            let too_many = |value: &Value| value.as_object().is_some_and(|section| section.len() > MAX_ENTRIES);
            if self.level < 2 && (values.len() > MAX_ENTRIES || self.level == 0 && values.values().any(too_many)) {
                return Err(A::Error::custom("too many entries"));
            }
        }
        Ok(Value::Object(values))
    }
}

/// Adds a device to a section. If the name is taken, it gets a number at the end, which
/// is how the report itself tells equal devices apart.
fn add_repeated(section: &mut Object, name: String, value: Value, repeated: &mut BTreeSet<String>) {
    let Some(first) = section.get_mut(&name) else {
        section.insert(name, value);
        return;
    };
    if !first.is_object() && !value.is_object() {
        return join(first, value);
    }
    // Starting at the length finds a free one at once, also with 2,000 equal names.
    let free = (section.len()..).map(|number| format!("{name}_#{number}")).find(|other| !section.contains_key(other));
    repeated.insert(name.trim().to_owned());
    if let Some(free) = free {
        section.insert(free, value);
    }
}

/// Two values for one field. Lists become one. Of two others that differ nobody knows
/// the right one, so none is left, and reading the field counts it as skipped.
fn join(first: &mut Value, second: Value) {
    match (first, second) {
        (Value::Array(first), Value::Array(second)) => first.extend(second),
        (first, second) if *first != second => *first = Value::Null,
        _ => {}
    }
}

/// Counts levels and values before anything is built in memory.
fn check_shape(json: &[u8]) -> Option<()> {
    let (mut depth, mut values, mut in_text, mut escaped) = (0usize, 0usize, false, false);
    for byte in json {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if in_text => escaped = true,
            b'"' => in_text = !in_text,
            _ if in_text => {}
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.checked_sub(1)?,
            b',' => values += 1,
            _ => {}
        }
        if depth > MAX_DEPTH || values > MAX_VALUES {
            return None;
        }
    }
    Some(())
}

/// Keys are compared without regard to case and outer spaces.
fn get<'a>(object: &'a Object, key: &str) -> Option<&'a Value> {
    object.get(key).or_else(|| object.iter().find(|(name, _)| name.trim().eq_ignore_ascii_case(key)).map(|(_, value)| value))
}

fn section<'a>(report: &'a Object, name: &str) -> Option<&'a Object> {
    get(report, name)?.as_object().filter(|section| !section.is_empty())
}

fn is(text: &str, word: &str) -> bool {
    text.trim().eq_ignore_ascii_case(word)
}

/// Windows reports have the kind of system, Linux reports a line about memory.
fn origin(bios: Option<&Object>) -> Origin {
    let Some(bios) = bios else {
        return Origin::SnifferUnknown;
    };
    let date = get(bios, "Release Date").and_then(Value::as_str).unwrap_or_default();
    if get(bios, "Above 4G Decoding").is_some() {
        Origin::SnifferLinux
    } else if get(bios, "System Type").is_some() {
        Origin::SnifferWindows
    } else if date.contains('/') {
        Origin::SnifferLinux
    } else {
        Origin::SnifferUnknown
    }
}

/// What the report lacks, how many values we could not use, and what was too much.
fn incomplete(report: &Object, skipped: u32, left_out: &BTreeMap<&'static str, usize>) -> Vec<Issue> {
    let parts = ["BIOS", "Network", "USB Controllers", "Input", "Storage Controllers"];
    let missing: Vec<&str> = parts.into_iter().filter(|part| section(report, part).is_none()).collect();
    let mut issues = Vec::new();
    if !missing.is_empty() {
        let message = Message::warning("detect.reportMissingParts").with("parts", missing.join(", "));
        issues.push(facts::issue(IssueCode::ReportIncomplete, Blocks::Nothing, message));
    }
    if skipped > 0 {
        let message = Message::info("detect.reportSkippedValues").with("count", skipped);
        issues.push(facts::issue(IssueCode::ReportIncomplete, Blocks::Nothing, message));
    }
    if !left_out.is_empty() {
        // No real PC is like this, and what is missing could be important.
        let parts: Vec<&str> = left_out.keys().copied().collect();
        let message = Message::warning("detect.reportTooManyDevices")
            .with("parts", parts.join(", "))
            .with("count", left_out.values().sum::<usize>());
        issues.push(facts::issue(IssueCode::ReportIncomplete, Blocks::Build, message));
    }
    issues
}

// ---- the parts of the report --------------------------------------------

struct Import<'a> {
    data: &'a HardwareData,
    functions: Vec<PciFunction>,
    next: u16,
    /// Values that do not have the expected form. They are left out.
    skipped: u32,
    /// How many devices were too much, by section. Drives count as "Disk Drives".
    left_out: BTreeMap<&'static str, usize>,
    /// Names that several devices of one section have. A reference to one is not clear.
    repeated: BTreeSet<String>,
    trust_paths: bool,
}

/// What every device entry can have.
struct Device {
    key: DeviceKey,
    name: String,
    bus: Bus,
    id: Option<HwId>,
    subsystem: Option<SubsystemId>,
}

impl Import<'_> {
    /// The devices of a section, always in the same order, and not more than a PC can have.
    fn entries<'r>(&mut self, report: &'r Object, name: &'static str) -> Vec<(&'r str, &'r Object)> {
        let all = section(report, name).into_iter().flatten();
        let devices = all.filter_map(|(name, value)| Some((name.as_str(), self.keep(value.as_object())?)));
        let mut devices: Vec<(&str, &Object)> = devices.collect();
        devices.sort_by_cached_key(|(name, _)| natural(name));
        let most = SECTIONS.iter().find(|(section, _)| *section == name).map_or(MAX_DRIVES, |(_, most)| *most);
        self.shorten(&mut devices, most, name);
        devices
    }

    fn shorten<T>(&mut self, list: &mut Vec<T>, most: usize, part: &'static str) {
        let extra = list.len().saturating_sub(most);
        if extra > 0 {
            *self.left_out.entry(part).or_default() += extra;
            list.truncate(most);
        }
    }

    fn key(&mut self) -> DeviceKey {
        let key = DeviceKey::imported(self.next);
        // The limits on the file keep this far away from the end.
        self.next = self.next.saturating_add(1);
        key
    }

    /// A text that is present, not empty and not too long. A missing field is normal
    /// and is not counted.
    fn text(&mut self, object: &Object, key: &str) -> Option<String> {
        let value = get(object, key)?;
        let text = match value {
            Value::String(text) if text.chars().count() <= MAX_TEXT => clean::text(text),
            Value::Number(number) => number.to_string(),
            _ => String::new(),
        };
        self.keep(Some(text).filter(|text| !text.is_empty()))
    }

    /// Counts a value that we had to throw away.
    fn keep<T>(&mut self, value: Option<T>) -> Option<T> {
        self.skipped = self.skipped.saturating_add(u32::from(value.is_none()));
        value
    }

    /// `8086-3E98`. Four digits alone are a device without a maker, so they give nothing.
    fn id(&mut self, object: &Object) -> Option<PciId> {
        let text = self.text(object, "Device ID")?;
        let parsed = text.parse().ok();
        self.keep(parsed)
    }

    /// The fields that are the same everywhere. PCI devices also become a PCI function.
    fn device(&mut self, name: &str, object: &Object, class: Option<u32>) -> Device {
        let bus_text = self.text(object, "Bus Type").unwrap_or_default();
        let bus = bus(&bus_text);
        let id = self.id(object);
        let subsystem = self.subsystem(object);
        let key = self.key();
        // Equal devices are called `Name_#1`, `Name_#2`.
        let shown = name.rsplit_once("_#").filter(|(_, n)| n.bytes().all(|b| b.is_ascii_digit())).map_or(name, |(name, _)| name);
        // People name their Bluetooth devices after themselves, also headsets and phones.
        let name = if is_bluetooth(&bus_text) { clean::BLUETOOTH_DEVICE.to_owned() } else { clean::text(shown) };
        if let (Bus::Pci, Some(id)) = (bus, id) {
            let path = self.pci_path(object);
            let acpi = self.acpi_path(object);
            self.functions.push(PciFunction {
                name: name.clone(),
                // Subsystem ids of sound chips have the other order, but those are not on PCI.
                subsystem: subsystem.map(|raw| SubsystemId { vendor: raw as u16, device: (raw >> 16) as u16 }),
                class: class.map(PciClass),
                root_uid: path.as_ref().map_or(Fact::unknown(UnknownReason::NotInReport), |path| Fact::imported(path.root(), "report")),
                path,
                acpi: acpi.map(|path| AcpiLocation { path, below: Vec::new() }),
                ..PciFunction::new(key.clone(), id)
            });
        }
        Device {
            key,
            name,
            bus,
            id: id.map(|id| match bus {
                Bus::Usb => HwId::Usb(UsbId::new(id.vendor, id.device)),
                Bus::HdAudio => HwId::Codec(id),
                _ => HwId::Pci(id),
            }),
            subsystem: subsystem.map(|raw| match bus {
                Bus::HdAudio => SubsystemId::from_hda(raw),
                _ => SubsystemId { vendor: raw as u16, device: (raw >> 16) as u16 },
            }),
        }
    }

    fn subsystem(&mut self, object: &Object) -> Option<u32> {
        let text = self.text(object, "Subsystem ID")?;
        let digits = text.trim_start_matches("0x").trim_start_matches("0X");
        let ok = (1..=8).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
        let value = u32::from_str_radix(digits, 16).ok().filter(|_| ok);
        // All zeros is what the report has when nobody filled it in.
        self.keep(value).filter(|value| *value != 0)
    }

    fn pci_path(&mut self, object: &Object) -> Option<PciDevicePath> {
        let text = self.text(object, "PCI Path")?;
        let path: Option<PciDevicePath> = text.parse().ok();
        self.keep(path).filter(|path| self.trust_paths && path.root() == 0)
    }

    fn acpi_path(&mut self, object: &Object) -> Option<AcpiPath> {
        let text = self.text(object, "ACPI Path")?;
        let path = text.parse().ok();
        self.keep(path)
    }

    /// Two devices cannot have the same path. If the report says so, it named a parent
    /// and not the device, and a wrong path is worse than none.
    fn drop_shared_paths(&mut self) {
        let mut pci: BTreeMap<PciDevicePath, usize> = BTreeMap::new();
        let mut acpi: BTreeMap<AcpiPath, usize> = BTreeMap::new();
        for function in &self.functions {
            function.path.iter().for_each(|path| *pci.entry(path.clone()).or_default() += 1);
            function.acpi.iter().for_each(|place| *acpi.entry(place.path.clone()).or_default() += 1);
        }
        for function in &mut self.functions {
            function.path = function.path.take().filter(|path| pci.get(path) == Some(&1));
            function.acpi = function.acpi.take().filter(|place| acpi.get(&place.path) == Some(&1));
        }
    }

    fn cpu(&mut self, object: &Object, origin: Origin, is_x64: bool) -> CpuInfo {
        let brand = self.text(object, "Processor Name").unwrap_or_default();
        let maker = self.text(object, "Manufacturer").unwrap_or_default();
        let vendor = match maker.to_ascii_lowercase().as_str() {
            "" => Fact::unknown(UnknownReason::NotInReport),
            "intel" | "genuineintel" => Fact::imported(CpuVendor::Intel, "report"),
            "amd" | "authenticamd" => Fact::imported(CpuVendor::Amd, "report"),
            _ => Fact::imported(CpuVendor::Other, "report"),
        };
        let reported = self.text(object, "Codename").and_then(|name| CpuCodename::from_legacy_name(&name));
        let mut identity = cpu::identify_from_name(vendor.or_unknown(), &brand, reported);
        let mut number = |key: &str| {
            let text = self.text(object, key)?;
            let value = text.parse::<u16>().ok().filter(|n| facts::CORE_COUNTS.contains(n));
            self.keep(value)
        };
        let (cores, packages) = (number("Core Count"), number("CPU Count"));
        let unknown = || Fact::unknown(UnknownReason::NotInReport);
        let topology = CpuTopology {
            // On Linux the report counts threads. With two processors we don't know what was counted.
            physical_cores: match cores {
                Some(cores) if origin == Origin::SnifferWindows && packages == Some(1) => Fact::imported(cores, "report"),
                _ => unknown(),
            },
            packages: packages.map_or(unknown(), |packages| Fact::imported(packages, "report")),
            logical_processors: cores.filter(|_| origin == Origin::SnifferLinux && packages == Some(1)),
            ..CpuTopology::default()
        };
        let list = self.text(object, "SIMD Features").unwrap_or_default();
        let features = features(&list, is_x64, cpu::family_features(identity.codename.or_unknown(), &brand));
        // The report has other names for the last Core 2 processors. Only these have SSE4.1 without SSE4.2.
        let last_core_2 = vendor.or_unknown() == CpuVendor::Intel && features.sse4_1.is_yes() && features.sse4_2.is_no();
        if !identity.codename.is_known() && last_core_2 {
            identity.codename = Fact::inferred(CpuCodename::Penryn, "cpu.sku");
        }
        CpuInfo {
            vendor,
            display_name: cpu::display_name(&brand),
            sku: cpu::parse_sku(&brand),
            signature: None,
            codename: identity.codename,
            segment: identity.segment,
            features,
            topology,
            brand_raw: brand,
        }
    }

    fn firmware(&mut self, bios: &Object, origin: Origin) -> Firmware {
        let kind = self.text(bios, "Firmware Type").unwrap_or_default();
        let secure = self.text(bios, "Secure Boot").unwrap_or_default();
        let boot_mode = if is(&kind, "UEFI") {
            Fact::imported(BootMode::Uefi, "report")
        } else if is(&kind, "BIOS") || is(&kind, "Legacy") {
            Fact::imported(BootMode::Legacy, "report")
        } else {
            Fact::unknown(UnknownReason::NotInReport)
        };
        // "Disabled" is also what the report says when it could not find out.
        let secure_boot = if is(&secure, "Enabled") && origin != Origin::SnifferLinux {
            Fact::imported(SecureBoot::Enabled, "report")
        } else {
            Fact::unknown(UnknownReason::NotInReport)
        };
        let version = self.text(bios, "Version");
        let date = self.text(bios, "Release Date");
        Firmware {
            version: version.and_then(|version| clean::name(&version)),
            release_date: date.and_then(|date| clean::date(&date)),
            boot_mode,
            secure_boot,
            ..Firmware::default()
        }
    }

    /// The devices, and the names under which the screens refer to them.
    fn gpus(&mut self, report: &Object, origin: Origin) -> (Vec<Gpu>, BTreeMap<String, DeviceKey>) {
        let mut found = Vec::new();
        let mut names = BTreeMap::new();
        for (name, object) in self.entries(report, "GPU") {
            // Graphics devices are always on PCI, and the report does not say so.
            let Some(id) = self.id(object) else {
                // An id that is there but wrong was counted already.
                if get(object, "Device ID").is_none() {
                    self.keep(None::<()>);
                }
                continue;
            };
            let mut object = object.clone();
            object.insert("Bus Type".into(), "PCI".into());
            let device = self.device(name, &object, Some(0x03_0000));
            let mut gpu = Gpu { name: device.name, subsystem: device.subsystem, ..Gpu::new(device.key, id) };
            facts::name_gpu(&mut gpu, self.data, Tri::Unknown);
            let kind = self.text(&object, "Device Type").unwrap_or_default();
            if !gpu.kind.is_known() {
                gpu.kind = match kind.to_ascii_lowercase().as_str() {
                    "integrated gpu" => Fact::imported(GpuKind::Integrated, "report"),
                    "discrete gpu" => Fact::imported(GpuKind::Discrete, "report"),
                    _ => gpu.kind,
                };
            }
            if !gpu.codename.is_known() {
                let name = self.text(&object, "Codename").filter(|name| !is(name, "Unknown"));
                gpu.codename = name.map_or(gpu.codename, |name| Fact::imported(name, "report"));
            }
            let bar = self.text(&object, "Resizable BAR").unwrap_or_default();
            gpu.large_bar = if is(&bar, "Enabled") {
                Fact::imported(true, "report")
            } else if is(&bar, "Disabled") && gpu.vendor() == GpuVendor::Amd && origin == Origin::SnifferWindows {
                Fact::imported(false, "report")
            } else {
                Fact::unknown(UnknownReason::NotInReport)
            };
            let name = name.trim();
            if names.insert(name.to_owned(), gpu.key.clone()).is_some() {
                self.repeated.insert(name.to_owned());
            }
            found.push(gpu);
        }
        let path = |gpu: &Gpu| self.functions.iter().find(|function| function.key == gpu.key).and_then(|function| function.path.clone());
        found.sort_by_cached_key(|gpu| (facts::gpu_rank(gpu), path(gpu).is_none(), path(gpu)));
        names.retain(|name, _| !self.repeated.contains(name));
        (found, names)
    }

    fn monitors(&mut self, report: &Object, gpus: &BTreeMap<String, DeviceKey>) -> Vec<Monitor> {
        let mut found = Vec::new();
        for (name, object) in self.entries(report, "Monitor") {
            let kind = self.text(object, "Connector Type").unwrap_or_default();
            let connector = connector(&kind);
            let size = self.text(object, "Resolution").unwrap_or_default();
            let size = size.split_once(['x', 'X']).and_then(|(width, height)| Some((width.parse().ok()?, height.parse().ok()?)));
            let size = size.filter(|(width, height): &(u32, u32)| (1..=32_768).contains(width) && (1..=32_768).contains(height));
            let gpu = self.text(object, "Connected GPU");
            found.push(Monitor {
                name: clean::text(name),
                gpu: gpu.and_then(|name| gpus.get(name.trim()).cloned()),
                internal_panel: match connector {
                    Some(Connector::Lvds | Connector::EmbeddedDisplayPort | Connector::InternalOther) => Tri::Yes,
                    Some(_) => Tri::No,
                    None => Tri::Unknown,
                },
                connector: connector.map_or(Fact::unknown(UnknownReason::NotInReport), |connector| Fact::imported(connector, "report")),
                native_resolution: match size {
                    Some((width, height)) => Fact::imported(Resolution { width, height }, "report"),
                    None => Fact::unknown(UnknownReason::NotInReport),
                },
                active: Tri::Unknown,
            });
        }
        found
    }

    fn network(&mut self, report: &Object) -> Vec<NetworkDevice> {
        let mut found = Vec::new();
        for (name, object) in self.entries(report, "Network") {
            let device = self.device(name, object, None);
            // Only the tables can tell the kind. A name could be in any language.
            let kind = match device.id {
                Some(HwId::Pci(id)) => pci_net_kind(id, 0, self.data),
                Some(HwId::Usb(id)) if is_usb_wifi(id, self.data) => hackbook_types::NetKind::WiFi,
                _ => hackbook_types::NetKind::Unknown,
            };
            let on_pci = self.functions.iter().any(|function| function.key == device.key);
            found.push(NetworkDevice {
                pci: on_pci.then(|| device.key.clone()),
                key: device.key,
                name: device.name,
                bus: device.bus,
                id: device.id,
                subsystem: device.subsystem,
                kind,
                removable: Tri::Unknown,
                link: Tri::Unknown,
            });
        }
        found
    }

    fn usb(&mut self, report: &Object) -> Vec<UsbController> {
        let mut found = Vec::new();
        for (name, object) in self.entries(report, "USB Controllers") {
            let device = self.device(name, object, None);
            found.push(UsbController {
                key: device.key,
                name: device.name,
                id: device.id.and_then(HwId::pci),
                kind: UsbHostKind::Unknown,
                ports: Vec::new(),
                all_ports_known: Tri::Unknown,
            });
        }
        found
    }

    fn storage(&mut self, report: &Object) -> (Vec<StorageController>, Vec<Drive>) {
        let (mut controllers, mut drives) = (Vec::new(), Vec::new());
        for (name, object) in self.entries(report, "Storage Controllers") {
            let device = self.device(name, object, None);
            let id = device.id.and_then(HwId::pci);
            let mode = match id {
                Some(id) if device.bus != Bus::Usb => self.storage_mode(id, &device.name),
                _ => StorageMode::Other,
            };
            let mut controller = StorageController { name: device.name, id, ..StorageController::new(device.key.clone(), mode) };
            controller.hides_nvme = match mode {
                StorageMode::Vmd => Fact::inferred(true, "vmd"),
                StorageMode::Nvme => Fact::inferred(false, "drive id"),
                // Only Intel's chips can swallow NVMe drives.
                StorageMode::Ahci | StorageMode::Ide if id.is_some_and(|id| id.vendor != 0x8086) => Fact::inferred(false, "maker"),
                _ => Fact::unknown(UnknownReason::NotInReport),
            };
            // The mode has no value for AMD, but these ids exist only in RAID mode.
            let amd_raid = id.is_some_and(|id| self.data.pci_in(PciGroup::AmdRaid, id));
            let names = get(object, "Disk Drives").and_then(|names| self.keep(names.as_array()));
            let mut names: Vec<&Value> = names.into_iter().flatten().collect();
            self.shorten(&mut names, MAX_DRIVES.saturating_sub(drives.len()), "Disk Drives");
            for (number, model) in names.into_iter().enumerate() {
                let model = model.as_str().filter(|text| text.chars().count() <= MAX_TEXT);
                let model = model.map(clean::text).filter(|text| !text.is_empty());
                let Some(model) = self.keep(model) else {
                    continue;
                };
                let is_nvme = mode == StorageMode::Nvme;
                drives.push(Drive {
                    controller: Some(device.key.clone()),
                    pci: id.filter(|_| is_nvme),
                    subsystem: device.subsystem.filter(|_| is_nvme),
                    external: if device.bus == Bus::Usb { Tri::Yes } else { Tri::Unknown },
                    behind_vmd_or_raid: match mode {
                        _ if device.bus == Bus::Usb => Tri::No,
                        StorageMode::Vmd | StorageMode::RaidRst => Tri::Yes,
                        StorageMode::Nvme | StorageMode::Ahci | StorageMode::Ide => Tri::No,
                        _ if amd_raid => Tri::Yes,
                        _ => Tri::Unknown,
                    },
                    ..Drive::new(DeviceKey::child(&device.key, ChildKind::Drive, number as u16), model)
                });
            }
            controllers.push(controller);
        }
        (controllers, drives)
    }

    /// The report has no class code. An id that stands for one mode is the best sign. For a
    /// chip that is too new for the tables, or has one id for all modes, the name can help:
    /// Windows names the drivers `Standard SATA AHCI Controller` and `Standard NVM Express
    /// Controller` after the class code, in every language with these words.
    fn storage_mode(&self, id: PciId, name: &str) -> StorageMode {
        if let Some(mode) = facts::storage_mode_by_id(id, self.data) {
            return mode;
        }
        let name = name.to_ascii_uppercase();
        let has = |word: &str| name.split(|c: char| !c.is_ascii_alphanumeric()).any(|own| own == word);
        // These drivers serve several modes, or hide the drives.
        // AMD in RAID mode has no value of its own. The drives on it are marked in `storage`.
        let unclear = ["RAID", "RST", "VMD", "RAPID"].iter().any(|word| has(word)) || name.contains("RAID") || name.contains("VOLUME MANAGEMENT");
        if unclear || self.data.pci_in(PciGroup::AmdRaid, id) {
            return StorageMode::Other;
        }
        match (has("NVME") || name.contains("NVM EXPRESS"), has("AHCI"), has("IDE")) {
            (true, false, false) => StorageMode::Nvme,
            (false, true, false) => StorageMode::Ahci,
            (false, false, true) => StorageMode::Ide,
            _ => StorageMode::Other,
        }
    }

    /// What only the whole report can tell about a drive: whether it is in the case, and
    /// whether it is really outside of VMD.
    fn place_drives(&self, drives: &mut [Drive], origin: Origin) {
        // Linux shows the drives behind VMD as if they were alone. Windows shows only VMD.
        let may_be_behind_vmd =
            origin != Origin::SnifferWindows && self.functions.iter().any(|function| self.data.pci_in(PciGroup::IntelVmd, function.id));
        let places: BTreeMap<&PciDevicePath, &PciFunction> =
            self.functions.iter().filter_map(|function| Some((function.path.as_ref()?, function))).collect();
        for drive in drives.iter_mut() {
            let Some(function) = self.functions.iter().find(|function| Some(&function.key) == drive.controller.as_ref()) else {
                continue;
            };
            if may_be_behind_vmd && drive.pci.is_some() {
                drive.behind_vmd_or_raid = Tri::Unknown;
            }
            drive.external = self.is_external(function, &places);
        }
    }

    /// "No" for a controller that is a part of the chipset, and for a device whose bridges
    /// are all in the report and none of them belongs to Thunderbolt or USB4.
    fn is_external(&self, function: &PciFunction, places: &BTreeMap<&PciDevicePath, &PciFunction>) -> Tri {
        let groups = [PciGroup::IntelVmd, PciGroup::IntelRaid, PciGroup::AmdRaid, PciGroup::SataAhci, PciGroup::SataIde];
        let of_chipset = [0x8086, 0x1022, 0x1002].contains(&function.id.vendor);
        if of_chipset && groups.iter().any(|group| self.data.pci_in(*group, function.id)) {
            return Tri::No;
        }
        let Some(path) = &function.path else {
            return Tri::Unknown;
        };
        let above = 1..path.steps().len();
        let ordinary = |end: usize| {
            let steps = path.steps().get(..end)?.to_vec();
            let bridge = places.get(&PciDevicePath::new(path.root(), steps)?)?;
            Some(!is_thunderbolt(bridge.id, &bridge.name, self.data))
        };
        if above.into_iter().all(|end| ordinary(end) == Some(true)) { Tri::No } else { Tri::Unknown }
    }

    /// The report lists sound controllers and bridges only here.
    fn system_devices(&mut self, report: &Object) {
        let mut devices = self.entries(report, "System Devices");
        devices.retain(|(_, object)| {
            let on_pci = get(object, "Bus Type").and_then(Value::as_str).is_some_and(|text| bus(text) == Bus::Pci);
            on_pci && get(object, "Device ID").is_some()
        });
        self.shorten(&mut devices, MAX_SYSTEM_PCI, "System Devices");
        for (name, object) in devices {
            self.device(name, object, None);
        }
    }

    fn audio(&mut self, report: &Object) -> Vec<AudioDevice> {
        let mut found = Vec::new();
        for (name, object) in self.entries(report, "Sound") {
            let device = self.device(name, object, None);
            // Two equal controllers: then nobody can tell which one it is.
            let wanted = self.text(object, "Controller Device ID");
            let wanted: Option<PciId> = wanted.and_then(|text| text.parse().ok());
            let mut fitting = self.functions.iter().filter(|function| Some(function.id) == wanted);
            let controller = fitting.next().filter(|_| fitting.next().is_none()).map(|function| function.key.clone());
            let list = get(object, "Audio Endpoints").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
            let mut endpoints: Vec<AudioEndpoint> = list.iter().take(64).filter_map(|text| endpoint(text.as_str()?)).collect();
            endpoints.sort();
            endpoints.dedup();
            found.push(AudioDevice {
                role: match (device.bus, device.id) {
                    (Bus::Usb, _) => AudioRole::Usb,
                    (Bus::HdAudio | Bus::IntelSst, Some(HwId::Codec(id) | HwId::Pci(id))) => codec_role(id),
                    (Bus::AmdAcp, _) => AudioRole::DspMicrophones,
                    _ => AudioRole::Unknown,
                },
                key: device.key,
                name: device.name,
                bus: device.bus,
                id: device.id,
                subsystem: device.subsystem,
                revision: None,
                controller,
                endpoints,
            });
        }
        found
    }

    fn bluetooth(&mut self, report: &Object) -> Vec<BluetoothDevice> {
        let mut found = Vec::new();
        for (name, object) in self.entries(report, "Bluetooth") {
            let device = self.device(name, object, None);
            let what = if device.name == clean::BLUETOOTH_DEVICE { clean::BLUETOOTH_DEVICE } else { "Bluetooth radio" };
            let name = neutral_name(what, device.id, None);
            found.push(BluetoothDevice { key: device.key, name, bus: device.bus, id: device.id, removable: Tri::Unknown });
        }
        found
    }

    fn input(&mut self, report: &Object) -> Vec<InputDevice> {
        let mut found = Vec::new();
        for (name, object) in self.entries(report, "Input") {
            let device = self.device(name, object, None);
            let mut optional = |key: &str| self.text(object, key);
            // An ACPI name such as `SYNA7DB5`, or USB maker and product without a dash.
            let is_code = |text: &String| text.len() <= 16 && text.bytes().all(|b| b.is_ascii_alphanumeric());
            let code = optional("Device").map(|text| text.to_ascii_uppercase()).filter(is_code);
            let way = optional("Device Type").unwrap_or_default().to_ascii_uppercase();
            let is_touchpad = code.as_ref().is_some_and(|code| self.data.touchpads.contains_key(code));
            let general = |start: &str| code.as_ref().is_some_and(|code| code.starts_with(start));
            let transport = match device.bus {
                _ if way.contains("I2C") => Bus::I2c,
                _ if way.contains("PS/2") => Bus::Ps2,
                other => other,
            };
            let usb_code = code.as_ref().filter(|code| code.len() == 8).and_then(|code| {
                let (vendor, product) = code.split_at_checked(4)?;
                format!("{vendor}-{product}").parse::<UsbId>().ok()
            });
            let is_hid = |code: &String| {
                code.starts_with(|c: char| c.is_ascii_alphabetic()) && usb_code.is_none() && (7..=8).contains(&code.len())
            };
            let kind = match () {
                _ if is_touchpad => InputKind::Touchpad,
                _ if general("PNP03") => InputKind::Keyboard,
                _ if general("PNP0F") => InputKind::Mouse,
                _ => InputKind::Unknown,
            };
            let group = code.as_ref().and_then(|code| self.data.touchpads.get(code));
            let on_ps2 = transport == Bus::Ps2 && matches!(group, Some(TouchpadGroup::ElanSmbus | TouchpadGroup::SynapticsRmi));
            let smbus_capable = if on_ps2 { Tri::Yes } else { Tri::Unknown };
            let id = device.id.or(usb_code.map(HwId::Usb));
            let acpi_hid = code.filter(is_hid);
            // Kind, id and connection are all that anybody needs from here.
            let name = if device.name == clean::BLUETOOTH_DEVICE {
                device.name
            } else {
                neutral_name(input_word(kind), id, acpi_hid.as_deref())
            };
            found.push(InputDevice {
                kind,
                acpi_hid,
                id,
                key: device.key,
                name,
                transport,
                acpi_path: None,
                internal: if transport == Bus::I2c { Tri::Yes } else { Tri::Unknown },
                smbus_capable,
            });
        }
        found
    }

    fn readers(&mut self, report: &Object) -> Vec<PeripheralDevice> {
        let mut found = Vec::new();
        for (section, kind) in [("SD Controller", PeripheralKind::CardReader), ("Biometric", PeripheralKind::FingerprintReader)] {
            for (name, object) in self.entries(report, section) {
                let device = self.device(name, object, None);
                let on_pci = self.functions.iter().any(|function| function.key == device.key);
                found.push(PeripheralDevice {
                    pci: on_pci.then(|| device.key.clone()),
                    key: device.key,
                    name: device.name,
                    kind: match device.id {
                        Some(HwId::Usb(id)) if self.data.usb_in(UsbGroup::CardReaderRealtek, id) => PeripheralKind::CardReader,
                        _ => kind,
                    },
                    bus: device.bus,
                    id: device.id,
                    subsystem: device.subsystem,
                    acpi_hid: None,
                });
            }
        }
        found
    }
}

// ---- words of the report ------------------------------------------------

fn bus(text: &str) -> Bus {
    let text = text.to_ascii_uppercase();
    match text.trim() {
        "PCI" => Bus::Pci,
        "ACPI" => Bus::Acpi,
        "ROOT" => Bus::Root,
        "HID" => Bus::Hid,
        text if text.contains("USB") => Bus::Usb,
        text if text.contains("HDAUDIO") || text.contains("HD AUDIO") => Bus::HdAudio,
        text if text.contains("INTELAUDIO") || text.contains("SST") => Bus::IntelSst,
        text if text.contains("ACP") && !text.contains("ACPI") => Bus::AmdAcp,
        _ => Bus::Other,
    }
}

/// `BTHENUM`, `BTHLE` and others in Windows, `Bluetooth` in Linux.
fn is_bluetooth(bus: &str) -> bool {
    let bus = bus.to_ascii_uppercase();
    bus.contains("BTH") || bus.contains("BLUETOOTH")
}

/// A name without anything that the owner can have chosen: `Keyboard (046D-C31C)`.
fn neutral_name(what: &str, id: Option<HwId>, acpi: Option<&str>) -> String {
    match (id, acpi) {
        (_, Some(code)) => format!("{what} ({code})"),
        (Some(HwId::Pci(id) | HwId::Codec(id)), _) => format!("{what} ({id})"),
        (Some(HwId::Usb(id)), _) => format!("{what} ({id})"),
        (None, None) => what.to_owned(),
    }
}

fn input_word(kind: InputKind) -> &'static str {
    match kind {
        InputKind::Keyboard => "Keyboard",
        InputKind::Mouse => "Mouse",
        InputKind::Touchpad => "Touchpad",
        InputKind::Touchscreen => "Touchscreen",
        InputKind::Trackpoint => "Pointing stick",
        _ => "Input device",
    }
}

fn connector(text: &str) -> Option<Connector> {
    Some(match text.trim().to_ascii_uppercase().as_str() {
        "VGA" => Connector::Vga,
        "DVI" | "DVI-D" | "DVI-I" | "DVI-A" => Connector::Dvi,
        "HDMI" | "HDMI-A" | "HDMI-B" => Connector::Hdmi,
        "LVDS" => Connector::Lvds,
        "DP" => Connector::DisplayPort,
        "EDP" => Connector::EmbeddedDisplayPort,
        "INTERNAL" => Connector::InternalOther,
        _ => return None,
    })
}

/// The report takes these names from Windows, so in other languages most stay unknown.
fn endpoint(text: &str) -> Option<AudioEndpoint> {
    if text.len() > MAX_TEXT {
        return None;
    }
    let text = text.to_lowercase();
    let names = [("speaker", AudioEndpoint::Speaker), ("headphone", AudioEndpoint::Headphone), ("headset", AudioEndpoint::Headphone),
        ("microphone", AudioEndpoint::Microphone), ("mic", AudioEndpoint::Microphone), ("line out", AudioEndpoint::LineOut),
        ("line in", AudioEndpoint::LineIn), ("spdif", AudioEndpoint::Spdif), ("digital output", AudioEndpoint::Spdif)];
    Some(names.iter().find(|(name, _)| text.contains(name)).map_or(AudioEndpoint::Other, |(_, endpoint)| *endpoint))
}

/// What the list names is there. What it does not name is unknown, except the three features
/// that decide which macOS can run: for these, the family of the processor and a list that is
/// clearly complete count as well. A second import would give the same report, so an open
/// answer here is one that the user can never close.
fn features(list: &str, is_x64: bool, family: CpuFeatures) -> CpuFeatures {
    let names: Vec<String> = list.split(',').map(|name| name.trim().to_ascii_uppercase().replace(['-', '_', ' ', '.'], "")).collect();
    let listed = |name: &str| names.iter().any(|own| own == name);
    let has = |name: &str| if listed(name) { Tri::Yes } else { Tri::Unknown };
    // Nothing is cut off before SSE4.2. SSE3 has another name in Linux, so it does not count.
    let complete = ["SSE", "SSE2", "SSSE3", "SSE41", "SSE42"].into_iter().all(listed);
    let sse4_2 = if listed("SSE42") { Tri::Yes } else { family.sse4_2 };
    CpuFeatures {
        // Every processor with SSE4.2 is a 64-bit one. 32-bit Windows proves nothing.
        x86_64: if is_x64 || sse4_2.is_yes() { Tri::Yes } else { family.x86_64 },
        sse: has("SSE"),
        sse2: has("SSE2"),
        sse3: has("SSE3"),
        ssse3: has("SSSE3"),
        sse4_1: has("SSE41"),
        sse4_2,
        sse4a: has("SSE4A"),
        avx: has("AVX"),
        avx2: match family.avx2 {
            _ if listed("AVX2") => Tri::Yes,
            // The processor should have it, and the list says no: it was cut off or switched off.
            Tri::Yes if complete => Tri::Unknown,
            Tri::Unknown if complete => Tri::No,
            family => family,
        },
        avx512f: has("AVX512F"),
        hypervisor: Tri::Unknown,
    }
}

/// The report only knows two shapes. Mini PCs and all-in-one PCs end up in the wrong one,
/// which shows when the processor is of the other kind.
fn platform_fact(platform: Option<&str>, cpu: &CpuInfo) -> Fact<FormFactor> {
    let Some(platform) = platform else {
        return Fact::unknown(UnknownReason::NotInReport);
    };
    match cpu.segment.or_unknown() {
        CpuSegment::Mobile if is(platform, "Desktop") => Fact::unknown(UnknownReason::Conflict),
        CpuSegment::Desktop | CpuSegment::Hedt | CpuSegment::Server if is(platform, "Laptop") => Fact::unknown(UnknownReason::Conflict),
        _ if is(platform, "Laptop") => Fact::imported(FormFactor::Laptop, "report"),
        _ if is(platform, "Desktop") => Fact::imported(FormFactor::Desktop, "report"),
        _ => Fact::unknown(UnknownReason::NotInReport),
    }
}

fn chipset(reported: Option<String>, board: &Board, ids: &[PciId], cpu: &CpuInfo, data: &HardwareData) -> Fact<hackbook_types::Chipset> {
    if cpu.vendor.or_unknown() == CpuVendor::Amd {
        // The reference confuses names that start alike, such as X870 and X870E. Our own
        // clues come first, as long as they give one exact name.
        let own = facts::amd_chipset(board, ids, data, cpu.generation(), Tri::Unknown);
        if own.is_known() || own.reason() == Some(UnknownReason::Conflict) {
            return own;
        }
    }
    match reported {
        // Only names that the tables have. Anything else could be nonsense.
        Some(name) if data.chipsets.classes.contains_key(&name) => Fact::imported(facts::chipset(&name, data, cpu.generation(), None), "report"),
        Some(_) => Fact::unknown(UnknownReason::NotInTable),
        None => Fact::unknown(UnknownReason::NotInReport),
    }
}
