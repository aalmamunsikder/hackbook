//! Identifiers. This is the only place that turns ids into text and back.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Text that does not have the expected form.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a valid {what}: {text:?}")]
pub struct ParseError {
    pub what: &'static str,
    /// The start of the text, at most 60 characters.
    pub text: String,
}

impl ParseError {
    pub fn new(what: &'static str, text: &str) -> Self {
        ParseError { what, text: text.chars().take(60).collect() }
    }
}

/// Plain hex digits only. The standard parser would also take a leading `+`.
fn hex(text: &str, digits: std::ops::RangeInclusive<usize>) -> Option<u32> {
    let ok = digits.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit());
    if ok { u32::from_str_radix(text, 16).ok() } else { None }
}

fn hex16(text: &str) -> Option<u16> {
    hex(text, 4..=4).and_then(|n| u16::try_from(n).ok())
}

fn hex8(text: &str, digits: std::ops::RangeInclusive<usize>) -> Option<u8> {
    hex(text, digits).and_then(|n| u8::try_from(n).ok())
}

/// `10EC-0295`. A colon between the halves is accepted when reading.
fn id_pair(text: &str) -> Option<(u16, u16)> {
    let (vendor, device) = text.trim().split_once(['-', ':'])?;
    Some((hex16(vendor)?, hex16(device)?))
}

/// Vendor and device of a PCI function or of a sound codec. Text: `10EC-0295`.
/// Always compare both halves: device `1636` exists at Intel and at AMD.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PciId {
    pub vendor: u16,
    pub device: u16,
}

impl PciId {
    pub const fn new(vendor: u16, device: u16) -> Self {
        PciId { vendor, device }
    }

    /// Splits the 32-bit value that HD Audio codecs use: vendor in the high half.
    pub const fn from_hda(value: u32) -> Self {
        PciId { vendor: (value >> 16) as u16, device: value as u16 }
    }
}

impl fmt::Display for PciId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04X}-{:04X}", self.vendor, self.device)
    }
}

impl FromStr for PciId {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let (vendor, device) = id_pair(text).ok_or_else(|| ParseError::new("PCI id", text))?;
        Ok(PciId { vendor, device })
    }
}

/// Vendor and product of a USB device. Text: `0BDA-8153`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UsbId {
    pub vendor: u16,
    pub product: u16,
}

impl UsbId {
    pub const fn new(vendor: u16, product: u16) -> Self {
        UsbId { vendor, product }
    }
}

impl fmt::Display for UsbId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04X}-{:04X}", self.vendor, self.product)
    }
}

impl FromStr for UsbId {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let (vendor, product) = id_pair(text).ok_or_else(|| ParseError::new("USB id", text))?;
        Ok(UsbId { vendor, product })
    }
}

/// The id of a device that may sit on different buses. A USB id and a PCI id with
/// the same digits are different things, so the kind is part of the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HwId {
    Pci(PciId),
    Usb(UsbId),
    /// A sound chip on the HD Audio bus.
    Codec(PciId),
}

impl HwId {
    pub fn pci(self) -> Option<PciId> {
        if let HwId::Pci(id) = self { Some(id) } else { None }
    }

    pub fn usb(self) -> Option<UsbId> {
        if let HwId::Usb(id) = self { Some(id) } else { None }
    }

    pub fn codec(self) -> Option<PciId> {
        if let HwId::Codec(id) = self { Some(id) } else { None }
    }
}

/// Who built the board or card around a chip.
///
/// The one-string forms put the halves in different orders for PCI and for HD
/// Audio, so files store the two halves by name: `{"vendor":"144D","device":"A811"}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SubsystemId {
    #[serde(with = "hex16_text")]
    pub vendor: u16,
    #[serde(with = "hex16_text")]
    pub device: u16,
}

impl SubsystemId {
    pub const fn new(vendor: u16, device: u16) -> Self {
        SubsystemId { vendor, device }
    }

    /// Windows and the reference tables write PCI subsystems as device, then vendor: `A811144D`.
    pub fn to_pci_legacy(self) -> String {
        format!("{:04X}{:04X}", self.device, self.vendor)
    }

    /// Reads the PCI form: device first, then vendor.
    pub fn from_pci_legacy(text: &str) -> Result<Self, ParseError> {
        match hex(text, 8..=8) {
            Some(value) => Ok(SubsystemId { vendor: value as u16, device: (value >> 16) as u16 }),
            None => Err(ParseError::new("PCI subsystem id", text)),
        }
    }

    /// HD Audio writes the vendor first: `10431A00`.
    pub fn to_hda_legacy(self) -> String {
        format!("{:04X}{:04X}", self.vendor, self.device)
    }

    /// Splits the 32-bit value that HD Audio codecs use: vendor in the high half.
    pub const fn from_hda(value: u32) -> Self {
        SubsystemId { vendor: (value >> 16) as u16, device: value as u16 }
    }
}

mod hex16_text {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &u16, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{value:04X}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
        let text = String::deserialize(deserializer)?;
        super::hex16(&text).ok_or_else(|| serde::de::Error::custom(super::ParseError::new("hex number", &text)))
    }
}

/// Place of a PCI function as the running system numbers it. Text: `0000:00:1f.3`.
/// The segment has more than 16 bits because Linux gives drives behind Intel VMD
/// segments from `10000` up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PciAddress {
    pub segment: u32,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl fmt::Display for PciAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04x}:{:02x}:{:02x}.{:x}", self.segment, self.bus, self.device, self.function)
    }
}

impl FromStr for PciAddress {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let parse = || {
            let (segment, rest) = text.split_once(':')?;
            let (bus, rest) = rest.split_once(':')?;
            let (device, function) = rest.split_once('.')?;
            Some(PciAddress {
                segment: hex(segment, 4..=8)?,
                bus: hex8(bus, 2..=2)?,
                device: hex8(device, 2..=2).filter(|d| *d < 32)?,
                function: hex8(function, 1..=1).filter(|f| *f < 8)?,
            })
        };
        parse().ok_or_else(|| ParseError::new("PCI address", text))
    }
}

/// UEFI path of a PCI function: `PciRoot(0x0)/Pci(0x2,0x0)`. OpenCore uses it to
/// find the device, so a value exists only if every step is known.
/// Sorts by number, which gives the "lowest PCI path" that some rules need.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PciDevicePath {
    root: u32,
    steps: Vec<(u8, u8)>,
}

impl PciDevicePath {
    /// `root` is the `_UID` of the root bridge. `steps` are (device, function)
    /// pairs from the root to the device. `None` if the steps cannot exist.
    pub fn new(root: u32, steps: Vec<(u8, u8)>) -> Option<Self> {
        let ok = (1..=32).contains(&steps.len()) && steps.iter().all(|(d, f)| *d < 32 && *f < 8);
        ok.then_some(PciDevicePath { root, steps })
    }

    pub fn root(&self) -> u32 {
        self.root
    }

    pub fn steps(&self) -> &[(u8, u8)] {
        &self.steps
    }
}

impl fmt::Display for PciDevicePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PciRoot({:#x})", self.root)?;
        self.steps.iter().try_for_each(|(device, function)| write!(f, "/Pci({device:#x},{function:#x})"))
    }
}

impl FromStr for PciDevicePath {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let parse = || {
            let mut parts = text.trim().split('/');
            let root = parts.next()?.strip_prefix("PciRoot(0x")?.strip_suffix(')')?;
            let steps = parts.map(|part| {
                let (device, function) = part.strip_prefix("Pci(0x")?.strip_suffix(')')?.split_once(",0x")?;
                Some((hex8(device, 1..=2)?, hex8(function, 1..=2)?))
            });
            PciDevicePath::new(hex(root, 1..=8)?, steps.collect::<Option<Vec<_>>>()?)
        };
        parse().ok_or_else(|| ParseError::new("PCI device path", text))
    }
}

/// Absolute ACPI name: `\_SB.PCI0.LPC`. ACPI fills short names with `_`, so
/// `LPC_` and `LPC` are the same. We store the short form and compare whole
/// names, never text endings.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AcpiPath(String);

impl AcpiPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The names from the root, each filled to four characters as in the tables.
    pub fn segments(&self) -> impl Iterator<Item = [u8; 4]> + '_ {
        self.0.trim_start_matches('\\').split('.').map(|name| {
            let mut segment = [b'_'; 4];
            segment.iter_mut().zip(name.bytes()).for_each(|(to, from)| *to = from);
            segment
        })
    }

    /// True if this is `parent` itself or something below it.
    pub fn is_within(&self, parent: &AcpiPath) -> bool {
        let mut own = self.segments();
        parent.segments().all(|segment| own.next() == Some(segment))
    }
}

impl fmt::Display for AcpiPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for AcpiPath {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let trimmed = text.trim();
        let names = trimmed.strip_prefix('\\').unwrap_or(trimmed);
        let valid = |name: &str| {
            (1..=4).contains(&name.len())
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        };
        if names.len() > 250 || !names.split('.').all(valid) {
            return Err(ParseError::new("ACPI path", text));
        }
        let short = names.split('.').map(|name| match name.trim_end_matches('_') {
            "" => "_",
            short => short,
        });
        Ok(AcpiPath(format!("\\{}", short.collect::<Vec<_>>().join("."))))
    }
}

/// Names one device inside one profile. Stable while the hardware stays the same.
/// Never use a display name instead: two equal cards would become one.
///
/// Make keys only with the functions below. Windows instance ids and drive serial
/// numbers must never get in here.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceKey(String);

impl DeviceKey {
    /// `pci:0000:00:02.0`
    pub fn pci(address: PciAddress) -> Self {
        DeviceKey(format!("pci:{address}"))
    }

    /// `usb:1-4.2`, the bus and the ports on the way to the device.
    pub fn usb(bus: u16, ports: &[u8]) -> Self {
        let ports: Vec<_> = ports.iter().map(u8::to_string).collect();
        DeviceKey(format!("usb:{bus}-{}", ports.join(".")))
    }

    /// The processor. There is one key for all sockets.
    pub fn cpu() -> Self {
        DeviceKey("cpu".into())
    }

    /// Something that belongs to another device, such as a drive on a controller,
    /// a codec on a sound controller or an input device: `pci:0000:01:00.0/drive.0`.
    pub fn child(parent: &DeviceKey, kind: ChildKind, number: u16) -> Self {
        DeviceKey(format!("{parent}/{}", kind.numbered(number)))
    }

    /// Something without a known parent: `input.3`.
    pub fn numbered(kind: ChildKind, number: u16) -> Self {
        DeviceKey(kind.numbered(number))
    }

    /// A device of an imported report, which has no address: `imported:7`.
    pub fn imported(number: u16) -> Self {
        DeviceKey(format!("imported:{number}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The kinds of device that have no address of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildKind {
    Drive,
    Codec,
    Input,
    Other,
}

impl ChildKind {
    fn numbered(self, number: u16) -> String {
        let name = match self {
            ChildKind::Drive => "drive",
            ChildKind::Codec => "codec",
            ChildKind::Input => "input",
            ChildKind::Other => "device",
        };
        format!("{name}.{number}")
    }
}

impl fmt::Display for DeviceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for DeviceKey {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        // Lower case letters only. Anything richer is not one of our keys.
        let ok = (1..=160).contains(&text.len())
            && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b":.-/".contains(&b));
        if ok { Ok(DeviceKey(text.to_owned())) } else { Err(ParseError::new("device key", text)) }
    }
}

/// The name of a Mac model: `iMac19,1`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MacModelId(String);

impl MacModelId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Mac Pro models only. `iMacPro1,1` is not one of them.
    pub fn is_mac_pro(&self) -> bool {
        self.0.starts_with("MacPro")
    }

    pub fn is_laptop(&self) -> bool {
        self.0.starts_with("MacBook")
    }
}

impl fmt::Display for MacModelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for MacModelId {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let digits = |t: &str| (1..=2).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit());
        let ok = text.split_once(',').is_some_and(|(left, minor)| {
            let family = left.trim_end_matches(|c: char| c.is_ascii_digit());
            (3..=12).contains(&family.len())
                && family.bytes().all(|b| b.is_ascii_alphabetic())
                && digits(&left[family.len()..])
                && digits(minor)
        });
        if ok { Ok(MacModelId(text.to_owned())) } else { Err(ParseError::new("Mac model", text)) }
    }
}

serde_as_text!(PciId, UsbId, PciAddress, PciDevicePath, AcpiPath, DeviceKey, MacModelId);

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T>(value: &T)
    where
        T: Serialize + for<'de> Deserialize<'de> + PartialEq + fmt::Debug,
    {
        let json = serde_json::to_string(value).unwrap();
        assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
    }

    #[test]
    fn ids_have_one_text_form() {
        let id = PciId::new(0x10ec, 0x295);
        assert_eq!(id.to_string(), "10EC-0295");
        assert_eq!("10ec:0295".parse(), Ok(id));
        assert_eq!(serde_json::to_string(&HwId::Usb(UsbId::new(0xbda, 0x8153))).unwrap(), r#"{"usb":"0BDA-8153"}"#);
        for bad in ["", "-", "10EC", "10EC0295", "10EC-295", "10EC-+295", "10EC-0295-1", "10EG-0295", "é0EC-0295"] {
            assert!(bad.parse::<PciId>().is_err(), "{bad}");
            assert!(bad.parse::<UsbId>().is_err(), "{bad}");
        }
    }

    #[test]
    fn subsystem_order_differs_between_pci_and_sound() {
        let ssd = SubsystemId::from_pci_legacy("A811144D").unwrap();
        assert_eq!(ssd, SubsystemId::new(0x144d, 0xa811));
        assert_eq!(ssd.to_pci_legacy(), "A811144D");
        let codec = SubsystemId::from_hda(0x1043_1a00);
        assert_eq!(codec, SubsystemId::new(0x1043, 0x1a00));
        assert_eq!(codec.to_hda_legacy(), "10431A00");
        assert_eq!(PciId::from_hda(0x8086_280f), PciId::new(0x8086, 0x280f));
        assert_eq!(serde_json::to_string(&ssd).unwrap(), r#"{"vendor":"144D","device":"A811"}"#);
        round_trip(&ssd);
        assert!(SubsystemId::from_pci_legacy("0xA811144D").is_err());
    }

    #[test]
    fn pci_addresses() {
        let address: PciAddress = "0000:00:1f.3".parse().unwrap();
        assert_eq!((address.device, address.function), (0x1f, 3));
        assert_eq!(address.to_string(), "0000:00:1f.3");
        round_trip(&address);
        let behind_vmd: PciAddress = "10000:e1:00.0".parse().unwrap();
        assert_eq!(behind_vmd.to_string(), "10000:e1:00.0");
        for bad in ["", "00:1f.3", "0000:00:20.0", "0000:00:1f.8", "0000:00:1f", "0000:00:1f.3x"] {
            assert!(bad.parse::<PciAddress>().is_err(), "{bad}");
        }
    }

    #[test]
    fn pci_paths() {
        let path = PciDevicePath::new(0, vec![(0x1c, 4), (0, 0)]).unwrap();
        assert_eq!(path.to_string(), "PciRoot(0x0)/Pci(0x1c,0x4)/Pci(0x0,0x0)");
        assert_eq!("PciRoot(0x0)/Pci(0x1C,0x4)/Pci(0x00,0x0)".parse(), Ok(path.clone()));
        round_trip(&path);
        let bad = [
            "", "PciRoot(0x0)", "PciRoot(0x0)/", "PciRoot(0)/Pci(0x2,0x0)", "PciRoot(0x0)/Pci(0x2)",
            "PciRoot(0x0)/Pci(0x20,0x0)", "PciRoot(0x0)/Pci(0x2,0x8)", "PciRoot(0x0)/USB(0x2,0x0)",
            "PciRoot(0x)/Pci(0x2,0x0)", "PciRoot(0x123456789)/Pci(0x2,0x0)",
        ];
        for text in bad {
            assert!(text.parse::<PciDevicePath>().is_err(), "{text}");
        }
        assert_eq!(PciDevicePath::new(0, vec![]), None);
    }

    #[test]
    fn pci_paths_sort_by_number() {
        let path = |device| PciDevicePath::new(0, vec![(device, 0)]).unwrap();
        // As text, 0x1c would come before 0x2.
        assert!(path(2) < path(0x1c));
    }

    #[test]
    fn acpi_paths_ignore_the_fill_character() {
        let path: AcpiPath = r"\_SB_.PCI0.LPC_".parse().unwrap();
        assert_eq!(path.as_str(), r"\_SB.PCI0.LPC");
        assert_eq!(Ok(path.clone()), "_SB.PCI0.LPC".parse());
        assert_eq!(path.segments().collect::<Vec<_>>(), [*b"_SB_", *b"PCI0", *b"LPC_"]);
        round_trip(&path);
        for bad in ["", "\\", "_SB..PCI0", "_SB.PCI01", "_SB.pci0", "_SB.0PCI", "_SB.PCI0."] {
            assert!(bad.parse::<AcpiPath>().is_err(), "{bad}");
        }
    }

    #[test]
    fn acpi_paths_compare_whole_names() {
        let path = |text: &str| text.parse::<AcpiPath>().unwrap();
        assert!(path("_SB.PCI0.LPC.EC").is_within(&path("_SB.PCI0.LPC")));
        assert!(path("_SB.PCI0").is_within(&path("_SB.PCI0")));
        assert!(!path("_SB.PCI0").is_within(&path("_SB.PCI")));
        assert!(!path("_SB").is_within(&path("_SB.PCI0")));
    }

    #[test]
    fn device_keys() {
        let gpu = DeviceKey::pci("0000:01:00.0".parse().unwrap());
        assert_eq!(gpu.as_str(), "pci:0000:01:00.0");
        assert_eq!(DeviceKey::child(&gpu, ChildKind::Drive, 0).as_str(), "pci:0000:01:00.0/drive.0");
        assert_eq!(DeviceKey::usb(1, &[4, 2]).as_str(), "usb:1-4.2");
        for key in [gpu, DeviceKey::cpu(), DeviceKey::imported(7), DeviceKey::numbered(ChildKind::Input, 3)] {
            round_trip(&key);
        }
        // Looks like a Windows instance id, which can hold a serial number.
        assert!(r"USB\VID_0781&PID_5581\4C53000".parse::<DeviceKey>().is_err());
        assert!("".parse::<DeviceKey>().is_err());
    }

    #[test]
    fn mac_models() {
        for good in ["iMac19,1", "iMacPro1,1", "MacBookPro16,2", "Macmini8,1", "MacPro7,1", "iMac20,2"] {
            assert_eq!(good.parse::<MacModelId>().unwrap().as_str(), good);
        }
        for bad in ["", ",", "iMac", "iMac19", "iMac19,", "19,1", "iMac 19,1", "iMac19,1 ", "iMac19,é"] {
            assert!(bad.parse::<MacModelId>().is_err(), "{bad}");
        }
        assert!("MacPro7,1".parse::<MacModelId>().unwrap().is_mac_pro());
        assert!(!"iMacPro1,1".parse::<MacModelId>().unwrap().is_mac_pro());
    }

    #[test]
    fn errors_do_not_repeat_long_input() {
        let error = "x".repeat(10_000).parse::<PciId>().unwrap_err();
        assert_eq!(error.text.len(), 60);
    }
}
