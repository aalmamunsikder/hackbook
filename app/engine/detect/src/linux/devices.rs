//! USB, network, sound, Bluetooth, input devices, readers and the list of ACPI devices.

use std::collections::BTreeMap;

use hackbook_data::{HardwareData, PciGroup, TouchpadGroup, UsbGroup};
use hackbook_types::{
    AcpiDevice, AudioDevice, AudioEndpoint, AudioRole, BluetoothDevice, Bus, ChildKind, DeviceKey, HwId, InputDevice,
    InputKind, NetKind, NetworkDevice, PciId, PeripheralDevice, PeripheralKind, SubsystemId, Tri, UsbConnector,
    UsbController, UsbHostKind, UsbId, UsbPort, UsbSpeed,
};

use super::pci::{nearest_function, Node};
use super::tree::{natural, parse_hex, Tree};
use super::unplug::Unplug;
use crate::clean;

// ---- USB ----------------------------------------------------------------

/// Something plugged into a USB port, or built in and wired to one.
pub(crate) struct UsbDevice {
    /// Folder with all links followed. Empty on Windows.
    pub dir: String,
    pub key: DeviceKey,
    pub id: UsbId,
    pub name: String,
    /// Class, sub class and protocol of each part of the device.
    pub interfaces: Vec<[u32; 3]>,
    pub removable: Tri,
}

impl UsbDevice {
    pub fn has(&self, class: u32, rest: Option<[u32; 2]>) -> bool {
        self.interfaces.iter().any(|[c, s, p]| *c == class && rest.is_none_or(|rest| rest == [*s, *p]))
    }
}

/// `1-4.2` to bus 1 and the ports 4 and 2. `usb1` and `1-4:1.0` are not devices.
pub(super) fn usb_place(name: &str) -> Option<(u16, Vec<u8>)> {
    let (bus, ports) = name.split_once('-')?;
    let ports: Option<Vec<u8>> = ports.split('.').map(|port| port.parse().ok()).collect();
    Some((bus.parse().ok()?, ports?))
}

pub(super) fn usb_devices(tree: &Tree, unplug: &Unplug) -> Vec<UsbDevice> {
    let read = |name: String| {
        let (bus, ports) = usb_place(&name)?;
        let dir = tree.real(&format!("sys/bus/usb/devices/{name}"))?;
        let hex16 = |file: &str| tree.hex(&format!("{dir}/{file}")).and_then(|value| u16::try_from(value).ok());
        let id = UsbId::new(hex16("idVendor")?, hex16("idProduct")?);
        if tree.hex(&format!("{dir}/bDeviceClass")) == Some(9) {
            return None;
        }
        let parts = tree.list(&dir).into_iter().filter(|part| part.starts_with(&format!("{name}:")));
        let interface = |part: String| {
            let value = |file: &str| tree.hex(&format!("{dir}/{part}/{file}"));
            Some([value("bInterfaceClass")?, value("bInterfaceSubClass")?, value("bInterfaceProtocol")?])
        };
        let interfaces = parts.filter_map(interface).collect();
        let text = |file: &str| tree.text(&format!("{dir}/{file}")).and_then(|text| clean::name(&text));
        let (maker, model) = (text("manufacturer"), text("product"));
        let name = if model.is_some() { clean::maker_and_model(maker.as_deref(), model.as_deref()) } else { format!("USB device ({id})") };
        let removable = unplug.answer(tree, &dir);
        Some(UsbDevice { key: DeviceKey::usb(bus, &ports), dir, id, name, interfaces, removable })
    };
    tree.list("sys/bus/usb/devices").into_iter().filter_map(read).collect()
}

/// The device that a folder belongs to: itself or a folder above it.
fn usb_parent<'a>(devices: &'a [UsbDevice], dir: &str) -> Option<&'a UsbDevice> {
    let fits = |device: &&UsbDevice| dir.strip_prefix(device.dir.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    devices.iter().filter(fits).max_by_key(|device| device.dir.len())
}

fn host_kind(node: &Node) -> UsbHostKind {
    match node.interface() {
        0x00 => UsbHostKind::Uhci,
        0x10 => UsbHostKind::Ohci,
        0x20 => UsbHostKind::Ehci,
        0x30 => UsbHostKind::Xhci,
        0x40 => UsbHostKind::Usb4,
        _ => UsbHostKind::Unknown,
    }
}

/// 0xfe is a USB device controller: a PC that plays the part of a stick.
pub(crate) fn is_usb_host(node: &Node) -> bool {
    node.class() == 0x0c03 && node.interface() != 0xfe
}

/// A controller of which only the place is known, and not its ports.
pub(crate) fn usb_controller(node: &Node) -> UsbController {
    UsbController {
        key: node.function.key.clone(),
        name: node.function.name.clone(),
        id: Some(node.function.id),
        kind: host_kind(node),
        ports: Vec::new(),
        all_ports_known: Tri::Unknown,
    }
}

pub(super) fn usb_controllers(tree: &Tree, nodes: &[Node]) -> Vec<UsbController> {
    let read = |node: &Node| {
        let (ports, all) = usb_ports(tree, &node.dir);
        UsbController { ports, all_ports_known: all, ..usb_controller(node) }
    };
    nodes.iter().filter(|node| is_usb_host(node)).map(read).collect()
}

/// The ports of the hubs inside the controller. An xHCI controller has two of them, for
/// USB 2 and USB 3, and both count from 1. The number on the controller is in ACPI.
fn usb_ports(tree: &Tree, controller: &str) -> (Vec<UsbPort>, Tri) {
    let mut ports = Vec::new();
    let mut complete = true;
    let hubs = tree.list(controller).into_iter().filter(|name| name.strip_prefix("usb").is_some_and(|n| n.parse::<u16>().is_ok()));
    for hub in hubs {
        let bus = hub.trim_start_matches("usb");
        let dir = format!("{controller}/{hub}/{bus}-0:1.0");
        let speed = match tree.text(&format!("{controller}/{hub}/speed")).as_deref() {
            Some("1.5") => UsbSpeed::Low,
            Some("12") => UsbSpeed::Full,
            Some("480") => UsbSpeed::High,
            Some("5000") => UsbSpeed::Super,
            Some("10000" | "20000" | "20000x2") => UsbSpeed::SuperPlus,
            _ => UsbSpeed::Unknown,
        };
        let start = format!("{hub}-port");
        let mut seen = 0;
        for name in tree.list(&dir).into_iter().filter(|name| name.starts_with(&start)) {
            seen += 1;
            let port = format!("{dir}/{name}");
            let in_use = tree.exists(&format!("{port}/device"));
            let kind = tree.text(&format!("{port}/connect_type"));
            // The board has no connector here. Some boards say so although something is built in.
            if kind.as_deref() == Some("not used") && !in_use {
                continue;
            }
            let number = tree.hex(&format!("{port}/firmware_node/adr")).and_then(|adr| u8::try_from(adr).ok()).filter(|n| *n > 0);
            complete &= number.is_some() && !matches!(kind.as_deref(), None | Some("unknown"));
            let own: Option<u8> = name.strip_prefix(&start).and_then(|text| text.parse().ok());
            // Without ACPI the numbers of the USB 3 half would collide with the other half.
            let Some(number) = number.or(own.filter(|_| matches!(speed, UsbSpeed::Low | UsbSpeed::Full | UsbSpeed::High))) else {
                continue;
            };
            let connector = match kind.as_deref() {
                Some("hardwired" | "not used") => UsbConnector::Internal,
                _ if tree.exists(&format!("{port}/connector")) => UsbConnector::TypeC,
                _ => UsbConnector::Unknown,
            };
            ports.push(UsbPort { number, speed, connector, in_use: in_use.into() });
        }
        let expected = tree.number(&format!("{controller}/{hub}/maxchild"));
        complete &= expected.is_some_and(|expected| expected == seen);
    }
    ports.sort_by_key(|port| (port.number, port.speed));
    let count = ports.len();
    ports.dedup_by_key(|port| port.number);
    let all = complete && !ports.is_empty() && count == ports.len();
    (ports, if all { Tri::Yes } else { Tri::Unknown })
}

// ---- network ------------------------------------------------------------

/// What a network interface of the system tells. Its name is not kept, because it can
/// contain the network address.
struct Interface {
    dir: String,
    function: Option<hackbook_types::PciAddress>,
    kind: NetKind,
    link: Tri,
}

fn interfaces(tree: &Tree) -> Vec<Interface> {
    let read = |name: String| {
        let link = format!("sys/class/net/{name}");
        let dir = tree.real(&link)?;
        // Bridges, tunnels and virtual computers have no device behind them.
        if dir.starts_with("sys/devices/virtual/") || !tree.exists(&format!("{dir}/device")) {
            return None;
        }
        let uevent = tree.text(&format!("{dir}/uevent")).unwrap_or_default();
        let has_type = |kind: &str| uevent.lines().any(|line| line.strip_prefix("DEVTYPE=") == Some(kind));
        let kind = if has_type("wlan") || tree.exists(&format!("{dir}/wireless")) || tree.exists(&format!("{dir}/phy80211")) {
            NetKind::WiFi
        } else if has_type("wwan") {
            NetKind::Cellular
        } else {
            NetKind::Unknown
        };
        Some(Interface {
            function: nearest_function(&dir),
            kind,
            // Reading fails while the interface is switched off. Then nobody knows about the cable.
            link: super::switch(tree, &format!("{dir}/carrier")),
            dir,
        })
    };
    tree.list("sys/class/net").into_iter().filter_map(read).collect()
}

/// Whether a PCI id is in the tables, and as what.
fn listed_kind(id: PciId, data: &HardwareData) -> Option<NetKind> {
    use PciGroup as G;
    let wired = [G::EthernetIntelMausi, G::EthernetIntelI225, G::EthernetIntelIgb, G::EthernetIntelX500, G::EthernetBroadcom57xx,
        G::EthernetRealtek8100, G::EthernetRealtek8111, G::EthernetRealtek812x, G::EthernetAtherosE2200, G::EthernetAquantia];
    let wireless = [G::WifiIntel, G::WifiBroadcom, G::WifiAtheros, G::WifiRtw88, G::WifiRtw89];
    if wired.iter().any(|group| data.pci_in(*group, id)) {
        Some(NetKind::Ethernet)
    } else {
        wireless.iter().any(|group| data.pci_in(*group, id)).then_some(NetKind::WiFi)
    }
}

pub(crate) fn pci_net_kind(id: PciId, class: u16, data: &HardwareData) -> NetKind {
    listed_kind(id, data).unwrap_or(match class {
        0x0200 => NetKind::Ethernet,
        0x0280 => NetKind::WiFi,
        0x0d40 | 0x0d41 => NetKind::Cellular,
        _ => NetKind::Unknown,
    })
}

pub(crate) fn is_usb_wifi(id: UsbId, data: &HardwareData) -> bool {
    [UsbGroup::WifiRtw88, UsbGroup::WifiRtw89, UsbGroup::WifiOther].iter().any(|group| data.usb_in(*group, id))
}

pub(super) fn network(tree: &Tree, nodes: &[Node], usb: &[UsbDevice], data: &HardwareData) -> Vec<NetworkDevice> {
    let interfaces = interfaces(tree);
    let mut found = Vec::new();
    for node in nodes {
        let own: Vec<&Interface> = interfaces.iter().filter(|i| i.function == Some(node.address) && usb_parent(usb, &i.dir).is_none()).collect();
        if !(node.class() >> 8 == 0x02 || matches!(node.class(), 0x0d40 | 0x0d41) || !own.is_empty()) {
            continue;
        }
        let told = own.iter().map(|i| i.kind).find(|kind| *kind != NetKind::Unknown);
        let kind = told.unwrap_or_else(|| pci_net_kind(node.function.id, node.class(), data));
        found.push(NetworkDevice {
            name: node.function.name.clone(),
            subsystem: node.function.subsystem,
            removable: node.function.removable,
            link: join_links(own.iter().map(|i| i.link)),
            ..NetworkDevice::new(node.function.key.clone(), kind, HwId::Pci(node.function.id))
        });
    }
    for device in usb {
        let own: Vec<&Interface> = interfaces.iter().filter(|i| i.dir.starts_with(&format!("{}/", device.dir))).collect();
        let wifi = is_usb_wifi(device.id, data);
        if own.is_empty() && !wifi {
            continue;
        }
        let told = own.iter().map(|i| i.kind).find(|kind| *kind != NetKind::Unknown);
        found.push(NetworkDevice {
            name: device.name.clone(),
            // Everything else that makes a network interface on USB behaves like a cable.
            ..NetworkDevice::new(device.key.clone(), told.unwrap_or(if wifi { NetKind::WiFi } else { NetKind::Ethernet }), HwId::Usb(device.id))
        });
        if let Some(last) = found.last_mut() {
            last.removable = device.removable;
            last.link = join_links(own.iter().map(|i| i.link));
        }
    }
    found
}

/// Yes if any is connected. No only if at least one says so and none is unknown.
fn join_links(links: impl Iterator<Item = Tri>) -> Tri {
    links.reduce(Tri::or).unwrap_or(Tri::Unknown)
}

// ---- sound --------------------------------------------------------------

/// One sound chip on the HD Audio bus, from either of the two places that list it.
struct Codec {
    controller: Option<hackbook_types::PciAddress>,
    number: u16,
    id: PciId,
    subsystem: Option<SubsystemId>,
    revision: Option<u32>,
    name: String,
    endpoints: Vec<AudioEndpoint>,
}

pub(super) fn audio(tree: &Tree, nodes: &[Node], usb: &[UsbDevice]) -> Vec<AudioDevice> {
    let mut codecs = codecs_from_proc(tree);
    // The bus also lists chips whose sound card did not start.
    for codec in codecs_from_bus(tree) {
        if !codecs.iter().any(|known| (known.controller, known.number) == (codec.controller, codec.number)) {
            codecs.push(codec);
        }
    }
    codecs.sort_by_key(|codec| (codec.controller.is_none(), codec.controller, codec.number));
    let mut found: Vec<AudioDevice> = Vec::new();
    for codec in codecs {
        let controller = codec.controller.map(DeviceKey::pci).filter(|key| nodes.iter().any(|node| &node.function.key == key));
        let role = codec_role(codec.id);
        let key = match &controller {
            Some(parent) => DeviceKey::child(parent, ChildKind::Codec, codec.number),
            None => DeviceKey::numbered(ChildKind::Codec, found.len() as u16),
        };
        found.push(AudioDevice {
            key,
            name: codec.name,
            bus: Bus::HdAudio,
            id: Some(HwId::Codec(codec.id)),
            subsystem: codec.subsystem,
            revision: codec.revision,
            controller,
            role,
            endpoints: if role == AudioRole::DisplayAudio { vec![AudioEndpoint::Display] } else { codec.endpoints },
        });
    }
    found.extend(dsp_microphones(tree, nodes));
    found.extend(usb_sound(usb));
    found
}

pub(crate) fn usb_sound(usb: &[UsbDevice]) -> impl Iterator<Item = AudioDevice> + '_ {
    usb.iter().filter(|device| device.has(0x01, None)).map(|device| AudioDevice {
        key: device.key.clone(),
        name: device.name.clone(),
        bus: Bus::Usb,
        id: Some(HwId::Usb(device.id)),
        subsystem: None,
        revision: None,
        controller: None,
        role: AudioRole::Usb,
        endpoints: Vec::new(),
    })
}

/// Makers of graphics devices only make codecs for HDMI and DisplayPort.
pub(crate) fn codec_role(id: PciId) -> AudioRole {
    match id.vendor {
        0x8086 | 0x10de | 0x1002 => AudioRole::DisplayAudio,
        _ => AudioRole::AnalogueCodec,
    }
}

/// `/proc/asound/card0/codec#2`: one text for each codec, with all its connections.
fn codecs_from_proc(tree: &Tree) -> Vec<Codec> {
    let mut found = Vec::new();
    for card in tree.list("proc/asound").into_iter().filter(|name| name.strip_prefix("card").is_some_and(|n| n.parse::<u16>().is_ok())) {
        let controller = tree.real(&format!("sys/class/sound/{card}")).as_deref().and_then(nearest_function);
        for name in tree.list(&format!("proc/asound/{card}")) {
            let Some(number) = name.strip_prefix("codec#").and_then(|number| number.parse().ok()) else {
                continue;
            };
            let text = tree.long_text(&format!("proc/asound/{card}/{name}")).unwrap_or_default();
            let value = |key: &str| text.lines().find_map(|line| line.strip_prefix(key)).map(str::trim);
            let Some(id) = value("Vendor Id:").and_then(parse_hex) else {
                continue;
            };
            found.push(Codec {
                controller,
                number,
                id: PciId::from_hda(id),
                subsystem: value("Subsystem Id:").and_then(parse_hex).filter(|id| *id != 0).map(SubsystemId::from_hda),
                revision: value("Revision Id:").and_then(parse_hex),
                name: clean::text(value("Codec:").unwrap_or("Sound chip")),
                endpoints: endpoints(&text),
            });
        }
    }
    found
}

/// `Pin Default 0x90170110: [Fixed] Speaker at Int N/A` says what a pin is wired to.
fn endpoints(text: &str) -> Vec<AudioEndpoint> {
    let mut found = Vec::new();
    for line in text.lines() {
        let Some((_, rest)) = line.trim_start().strip_prefix("Pin Default ").and_then(|line| line.split_once(": [")) else {
            continue;
        };
        let Some((_, what)) = rest.split_once("] ").filter(|(wiring, _)| *wiring != "N/A") else {
            continue;
        };
        let what = what.split(" at ").next().unwrap_or_default();
        let endpoint = match what {
            "Speaker" => AudioEndpoint::Speaker,
            "HP Out" => AudioEndpoint::Headphone,
            "Line Out" => AudioEndpoint::LineOut,
            "Mic" => AudioEndpoint::Microphone,
            "Line In" => AudioEndpoint::LineIn,
            "SPDIF Out" | "SPDIF In" => AudioEndpoint::Spdif,
            "Digital Out" => AudioEndpoint::Display,
            _ => AudioEndpoint::Other,
        };
        if !found.contains(&endpoint) {
            found.push(endpoint);
        }
    }
    found.sort();
    found
}

/// `hdaudioC0D0` with the old driver, `ehdaudio0D2` with the new one.
fn codecs_from_bus(tree: &Tree) -> Vec<Codec> {
    let read = |name: String| {
        let (_, number) = name.strip_prefix("hdaudio").or_else(|| name.strip_prefix("ehdaudio"))?.rsplit_once('D')?;
        let dir = tree.real(&format!("sys/bus/hdaudio/devices/{name}"))?;
        let hex = |file: &str| tree.hex(&format!("{dir}/{file}"));
        let text = |file: &str| tree.text(&format!("{dir}/{file}")).unwrap_or_default();
        Some(Codec {
            controller: nearest_function(&dir),
            number: number.parse().ok()?,
            id: PciId::from_hda(hex("vendor_id")?),
            subsystem: hex("subsystem_id").filter(|id| *id != 0).map(SubsystemId::from_hda),
            revision: hex("revision_id"),
            name: clean::text(&format!("{} {}", text("vendor_name"), text("chip_name"))),
            endpoints: Vec::new(),
        })
    };
    tree.list("sys/bus/hdaudio/devices").into_iter().filter_map(read).collect()
}

/// Laptops with digital microphones on Intel Smart Sound or on AMD's own unit. Linux
/// makes a helper device named `dmic-codec` only if there are any.
fn dsp_microphones(tree: &Tree, nodes: &[Node]) -> Option<AudioDevice> {
    if !tree.list("sys/bus/platform/devices").iter().any(|name| name.starts_with("dmic-codec")) {
        return None;
    }
    let intel = |node: &&Node| node.function.id.vendor == 0x8086 && matches!(node.class(), 0x0401 | 0x0403) && node.address.bus == 0;
    let amd = |node: &&Node| node.function.id == PciId::new(0x1022, 0x15e2);
    let (node, bus) = match (nodes.iter().find(amd), nodes.iter().find(intel)) {
        (Some(node), _) => (node, Bus::AmdAcp),
        (None, Some(node)) => (node, Bus::IntelSst),
        (None, None) => return None,
    };
    Some(AudioDevice {
        key: DeviceKey::child(&node.function.key, ChildKind::Other, 0),
        name: "Built-in microphones".into(),
        bus,
        id: Some(HwId::Pci(node.function.id)),
        subsystem: node.function.subsystem,
        revision: None,
        controller: Some(node.function.key.clone()),
        role: AudioRole::DspMicrophones,
        endpoints: vec![AudioEndpoint::Microphone],
    })
}

// ---- Bluetooth, readers -------------------------------------------------

/// Some numbers of Realtek are Wi-Fi sticks as well, with and without Bluetooth. For those only the class counts.
pub(crate) fn is_listed_bluetooth(id: UsbId, data: &HardwareData) -> bool {
    use UsbGroup::{BluetoothAtheros, BluetoothBroadcom, BluetoothIntel, BluetoothOther, BluetoothRealtek};
    let listed = [BluetoothIntel, BluetoothBroadcom, BluetoothAtheros, BluetoothRealtek, BluetoothOther];
    listed.iter().any(|group| data.usb_in(*group, id)) && !is_usb_wifi(id, data)
}

pub(crate) fn usb_radios(usb: &[UsbDevice], data: &HardwareData) -> Vec<BluetoothDevice> {
    let is_radio = |device: &&UsbDevice| device.has(0xe0, Some([1, 1])) || is_listed_bluetooth(device.id, data);
    let radio = |device: &UsbDevice| BluetoothDevice {
        key: device.key.clone(),
        name: device.name.clone(),
        bus: Bus::Usb,
        id: Some(HwId::Usb(device.id)),
        removable: device.removable,
    };
    usb.iter().filter(is_radio).map(radio).collect()
}

/// A radio that is not on USB. It still has to be shown.
pub(crate) fn other_radio(number: usize) -> BluetoothDevice {
    BluetoothDevice {
        key: DeviceKey::numbered(ChildKind::Other, 100 + number as u16),
        name: "Bluetooth radio".into(),
        bus: Bus::Other,
        id: None,
        removable: Tri::No,
    }
}

pub(super) fn bluetooth(tree: &Tree, usb: &[UsbDevice], data: &HardwareData) -> Vec<BluetoothDevice> {
    let mut found = usb_radios(usb, data);
    // Tablets and some laptops connect the radio in another way.
    for name in tree.list("sys/class/bluetooth").into_iter().filter(|name| name.starts_with("hci") && !name.contains(':')) {
        let Some(dir) = tree.real(&format!("sys/class/bluetooth/{name}")) else {
            continue;
        };
        if usb_parent(usb, &dir).is_none() && !dir.starts_with("sys/devices/virtual/") {
            found.push(other_radio(found.len()));
        }
    }
    found
}

/// Card readers and fingerprint readers.
pub(crate) fn readers(nodes: &[Node], usb: &[UsbDevice], data: &HardwareData) -> Vec<PeripheralDevice> {
    let is_reader = |node: &&Node| node.class() == 0x0805 || data.pci_in(PciGroup::CardReaderRealtek, node.function.id);
    let on_pci = nodes.iter().filter(is_reader).map(|node| PeripheralDevice {
        key: node.function.key.clone(),
        name: node.function.name.clone(),
        kind: PeripheralKind::CardReader,
        bus: Bus::Pci,
        id: Some(HwId::Pci(node.function.id)),
        subsystem: node.function.subsystem,
        pci: Some(node.function.key.clone()),
        acpi_hid: None,
    });
    let on_usb = usb.iter().filter_map(|device| {
        let kind = if data.usb_in(UsbGroup::CardReaderRealtek, device.id) {
            PeripheralKind::CardReader
        } else if data.usb_in(UsbGroup::Fingerprint, device.id) || device.name.to_lowercase().contains("fingerprint") {
            PeripheralKind::FingerprintReader
        } else {
            return None;
        };
        Some(PeripheralDevice {
            key: device.key.clone(),
            name: device.name.clone(),
            kind,
            bus: Bus::Usb,
            id: Some(HwId::Usb(device.id)),
            subsystem: None,
            pci: None,
            acpi_hid: None,
        })
    });
    on_pci.chain(on_usb).collect()
}

// ---- input --------------------------------------------------------------

/// The bits of `capabilities/key` and its neighbours: groups of 64, the highest first.
struct Bits(Vec<u64>);

impl Bits {
    fn read(tree: &Tree, path: &str) -> Bits {
        let text = tree.text(path).unwrap_or_default();
        Bits(text.split_whitespace().rev().map(|word| u64::from_str_radix(word, 16).unwrap_or(0)).collect())
    }

    fn has(&self, bit: usize) -> bool {
        self.0.get(bit / 64).is_some_and(|word| word >> (bit % 64) & 1 == 1)
    }
}

/// What kind of device it is, by what it can send. `None` for buttons, lid switches,
/// remote controls and extra keys.
fn input_kind(tree: &Tree, dir: &str) -> Option<InputKind> {
    let bits = |file: &str| Bits::read(tree, &format!("{dir}/{file}"));
    let (keys, rel, abs, props) = (bits("capabilities/key"), bits("capabilities/rel"), bits("capabilities/abs"), bits("properties"));
    let (touch, finger, pen, left_button) = (0x14a, 0x145, 0x140, 0x110);
    let (direct, stick) = (props.has(1), props.has(5));
    // Escape, the digits and the first rows of letters. A mouse with extra keys lacks them.
    if (1..=31).all(|key| keys.has(key)) {
        Some(InputKind::Keyboard)
    } else if abs.has(0) && abs.has(1) && keys.has(finger) && !keys.has(pen) && !direct {
        Some(InputKind::Touchpad)
    } else if abs.has(0) && abs.has(1) && direct && keys.has(touch) && !keys.has(pen) {
        Some(InputKind::Touchscreen)
    } else if rel.has(0) && rel.has(1) && (stick || keys.has(left_button)) {
        Some(if stick { InputKind::Trackpoint } else { InputKind::Mouse })
    } else {
        None
    }
}

pub(super) fn input(tree: &Tree, usb: &[UsbDevice], portable: Tri, data: &HardwareData) -> Vec<InputDevice> {
    // The device itself comes first, so that several parts of one device end up together.
    let mut found: Vec<(String, InputDevice, Option<DeviceKey>)> = Vec::new();
    for name in tree.list("sys/class/input").into_iter().filter(|name| name.strip_prefix("input").is_some_and(|n| n.parse::<u32>().is_ok())) {
        let Some(dir) = tree.real(&format!("sys/class/input/{name}")) else {
            continue;
        };
        let bus = tree.hex(&format!("{dir}/id/bustype")).unwrap_or(0);
        let Some(kind) = input_kind(tree, &dir).filter(|_| !dir.starts_with("sys/devices/virtual/")) else {
            continue;
        };
        let parts: Vec<&str> = dir.split('/').collect();
        let up_to = |test: &dyn Fn(&str) -> bool| {
            let at = parts.iter().rposition(|part| test(part))?;
            Some((parts.get(at).copied()?, parts.get(..=at)?.join("/")))
        };
        let usb_device = usb_parent(usb, &dir).filter(|_| bus == 0x03);
        // `i2c-SYNA7DB5:00` on the adapter `i2c-1`. The adapter tells whether it is SMBus.
        let i2c = up_to(&|part| part.strip_prefix("i2c-").is_some_and(|name| name.contains(':')) || is_i2c_address(part));
        let adapter = up_to(&|part| part.strip_prefix("i2c-").is_some_and(|number| number.parse::<u16>().is_ok()));
        let on_smbus = adapter.is_some_and(|(_, dir)| tree.text(&format!("{dir}/name")).is_some_and(|name| name.to_lowercase().contains("smbus")));
        let serio = up_to(&|part| part.strip_prefix("serio").is_some_and(|number| number.parse::<u16>().is_ok()));

        let transport = match bus {
            0x03 => Bus::Usb,
            0x05 => Bus::Other,
            0x18 | 0x1d if on_smbus => Bus::Smbus,
            0x18 | 0x1d => Bus::I2c,
            0x11 => Bus::Ps2,
            _ => continue,
        };
        let place = match (&i2c, &serio, usb_device) {
            (_, _, Some(device)) => device.dir.clone(),
            (Some((_, dir)), _, _) => dir.clone(),
            (None, Some((_, dir)), _) => dir.clone(),
            _ => dir.clone(),
        };
        let node = |file: &str| tree.text(&format!("{place}/firmware_node/{file}"));
        let acpi_hid = match transport {
            Bus::Ps2 => tree.text(&format!("{place}/firmware_id")).as_deref().and_then(ps2_hid),
            Bus::I2c => node("hid").filter(|hid| is_hid(hid)),
            Bus::Smbus => node("hid").filter(|hid| is_hid(hid)).or_else(|| ps2_name(tree).filter(|_| kind == InputKind::Touchpad)),
            _ => None,
        };
        let hex16 = |file: &str| tree.hex(&format!("{dir}/id/{file}")).and_then(|value| u16::try_from(value).ok()).filter(|value| *value != 0);
        let id = hex16("vendor").zip(hex16("product")).filter(|_| matches!(transport, Bus::Usb | Bus::I2c));
        let id = id.map(|(vendor, product)| UsbId::new(vendor, product));
        let group = acpi_hid.as_ref().and_then(|hid| data.touchpads.get(&hid.to_ascii_uppercase()));
        let device = InputDevice {
            key: DeviceKey::numbered(ChildKind::Input, 0),
            name: if bus == 0x05 { clean::BLUETOOTH_DEVICE.into() } else { clean::text(&tree.text(&format!("{dir}/name")).unwrap_or_default()) },
            kind,
            transport,
            acpi_hid,
            id: id.map(HwId::Usb),
            acpi_path: node("path").and_then(|path| path.parse().ok()).filter(|_| transport != Bus::Usb),
            internal: match transport {
                Bus::I2c | Bus::Smbus => Tri::Yes,
                // Desktops have a round PS/2 connector outside. Laptops have the keyboard on it.
                Bus::Ps2 => portable,
                Bus::Usb => usb_device.map_or(Tri::Unknown, |device| match device.removable {
                    Tri::Yes => Tri::No,
                    Tri::No => Tri::Yes,
                    Tri::Unknown => Tri::Unknown,
                }),
                _ => Tri::No,
            },
            smbus_capable: match (kind, transport, group) {
                (InputKind::Touchpad, Bus::Smbus, _) => Tri::Yes,
                (InputKind::Touchpad, Bus::Ps2, Some(TouchpadGroup::ElanSmbus | TouchpadGroup::SynapticsRmi)) => Tri::Yes,
                (InputKind::Touchpad, Bus::Ps2, _) => Tri::Unknown,
                _ => Tri::No,
            },
        };
        found.push((place, device, usb_device.map(|device| device.key.clone())));
    }
    // One touchpad shows up twice: as a touchpad and as a simple mouse for old programs.
    let pads: Vec<String> = found.iter().filter(|(_, device, _)| device.kind == InputKind::Touchpad).map(|(place, _, _)| place.clone()).collect();
    found.retain(|(place, device, _)| device.kind != InputKind::Mouse || !pads.contains(place));
    found.sort_by_key(|(place, device, _)| (device.kind, device.transport, natural(place), device.name.clone()));
    found.dedup_by(|b, a| (&a.0, a.1.kind) == (&b.0, b.1.kind));

    let mut loose = 0;
    let mut numbers: BTreeMap<DeviceKey, u16> = BTreeMap::new();
    let with_key = |(_, mut device, parent): (String, InputDevice, Option<DeviceKey>)| {
        device.key = match parent {
            Some(parent) => {
                let number = numbers.entry(parent.clone()).or_default();
                *number += 1;
                DeviceKey::child(&parent, ChildKind::Input, *number - 1)
            }
            None => {
                loose += 1;
                DeviceKey::numbered(ChildKind::Input, loose - 1)
            }
        };
        device
    };
    found.into_iter().map(with_key).collect()
}

/// `2-002c`, a device on adapter 2 that has no ACPI name.
fn is_i2c_address(part: &str) -> bool {
    part.split_once('-').is_some_and(|(adapter, address)| adapter.parse::<u16>().is_ok() && address.len() == 4 && parse_hex(address).is_some())
}

pub(crate) fn is_hid(text: &str) -> bool {
    (4..=8).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// `PNP: SYN1234 PNP0f13` to `SYN1234`: the first name that is not a general one.
fn ps2_hid(text: &str) -> Option<String> {
    let mut names = text.strip_prefix("PNP:")?.split_whitespace();
    names.find(|name| is_hid(name) && !name.starts_with("PNP0F") && !name.starts_with("PNP03")).map(str::to_owned)
}

/// A touchpad that Linux has moved to SMBus has no name there. The PS/2 port that it said hello on keeps it:
/// `PNP: LEN0071 PNP0f13`. The keyboard of a ThinkPad can have the same name, but not the general one for a mouse.
fn ps2_name(tree: &Tree) -> Option<String> {
    let names = tree.list("sys/bus/serio/devices").into_iter().filter_map(|port| tree.text(&format!("sys/bus/serio/devices/{port}/firmware_id")));
    names.filter(|names| names.to_ascii_uppercase().contains("PNP0F")).find_map(|names| ps2_hid(&names))
}

// ---- ACPI ---------------------------------------------------------------

pub(super) fn acpi(tree: &Tree) -> Vec<AcpiDevice> {
    let read = |name: String| {
        let dir = format!("sys/bus/acpi/devices/{name}");
        let text = |file: &str| tree.text(&format!("{dir}/{file}"));
        // `LNX` names are made up by Linux.
        let hid = text("hid").filter(|hid| !hid.starts_with("LNX") && hid.len() <= 16)?;
        // Bit 0: the device is there. Without a status it always is.
        if text("status").and_then(|status| status.parse::<u32>().ok()).is_some_and(|status| status & 1 == 0) {
            return None;
        }
        // `acpi:PNP0A08:PNP0A03:`, the device's own name first.
        let modalias = text("modalias").unwrap_or_default();
        let others = modalias.trim_start_matches("acpi:").split(':').filter(|other| !other.is_empty() && *other != hid);
        let cids = others.take(16).map(clean::text).collect();
        Some(AcpiDevice { cids, uid: text("uid").map(|uid| clean::text(&uid)), path: text("path").and_then(|path| path.parse().ok()), hid: clean::text(&hid) })
    };
    let mut found: Vec<AcpiDevice> = tree.list("sys/bus/acpi/devices").into_iter().filter_map(read).collect();
    found.sort_by(|a, b| (&a.hid, &a.path, &a.uid).cmp(&(&b.hid, &b.path, &b.uid)));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_on_the_usb() {
        assert_eq!(usb_place("1-4.2"), Some((1, vec![4, 2])));
        for other in ["usb1", "1-0:1.0", "1-4:1.0", "1-", "-1", "", "1-300"] {
            assert_eq!(usb_place(other), None, "{other}");
        }
    }

    #[test]
    fn sound_connections() {
        let text = "Node 0x14 [Pin Complex] wcaps 0x40058d: Stereo Amp-Out\n\
            \x20 Pin Default 0x90170110: [Fixed] Speaker at Int N/A\n\
            \x20 Pin Default 0x411111f0: [N/A] Speaker at Ext Rear\n\
            \x20 Pin Default 0x04211020: [Jack] HP Out at Ext Right\n\
            \x20 Pin Default 0x04a11030: [Jack] Mic at Ext Right\n\
            \x20 Pin Default 0x90a60130: [Fixed] Mic at Int N/A\n  Pin Default\n  Pin Default 0x1: [\n";
        assert_eq!(endpoints(text), [AudioEndpoint::Speaker, AudioEndpoint::Headphone, AudioEndpoint::Microphone]);
        assert_eq!(endpoints(""), []);
    }

    #[test]
    fn names_of_ps2_devices() {
        assert_eq!(ps2_hid("PNP: SYN1234 PNP0f13").as_deref(), Some("SYN1234"));
        assert_eq!(ps2_hid("PNP: PNP0F13 PNP0303"), None);
        assert_eq!(ps2_hid("SYN1234"), None);
    }
}
