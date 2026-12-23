//! The answers of Windows that come as bytes. Pure functions. They come from drivers, so an
//! answer that is too short, or about another port, counts as none.
//!
//! `system` checks the places of the fields against `windows-sys` when it is compiled.

/// What is on a port (`USB_NODE_CONNECTION_INFORMATION_EX`).
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Connection {
    pub in_use: bool,
    /// Class, subclass and protocol of the device.
    pub class: [u8; 3],
}

/// What a port can do (`USB_NODE_CONNECTION_INFORMATION_EX_V2`).
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Protocols {
    /// USB 1.1 or USB 2.
    pub slow: bool,
    pub usb3: bool,
}

/// How a port is built in (`USB_PORT_CONNECTOR_PROPERTIES`).
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Connector {
    /// A person can plug something in. Windows also says so if the firmware says nothing.
    pub reachable: bool,
    pub type_c: bool,
    /// The port of the same hub that shares the socket.
    pub companion: Option<u8>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

pub fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn units(bytes: &[u8]) -> Vec<u16> {
    bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect()
}

/// One text or a list of texts, each with a zero at its end.
pub fn texts(bytes: &[u8]) -> Vec<String> {
    units(bytes).split(|unit| *unit == 0).filter(|text| !text.is_empty()).map(String::from_utf16_lossy).collect()
}

/// `USB_NODE_INFORMATION` of a hub: how many ports it has.
pub fn port_count(bytes: &[u8]) -> Option<u8> {
    // 0 is a hub. The other kind is one part of a device with several.
    bytes.get(6).copied().filter(|count| *count > 0 && u32_at(bytes, 0) == Some(0))
}

/// `USB_HUB_INFORMATION_EX`: the highest number of a port, only if it is the hub inside a
/// controller.
pub fn highest_port(bytes: &[u8]) -> Option<u8> {
    let highest = u16_at(bytes, 4).filter(|_| u32_at(bytes, 0) == Some(1))?;
    u8::try_from(highest).ok().filter(|highest| *highest > 0)
}

/// Every answer about a port starts with its number.
fn about(bytes: &[u8], port: u8) -> Option<&[u8]> {
    (u32_at(bytes, 0)? == u32::from(port)).then_some(bytes)
}

/// `None` also if the state is one that nobody knows. The field with the serial number of the
/// device is only a position in a list, and it is not read either.
pub fn connection(bytes: &[u8], port: u8) -> Option<Connection> {
    let bytes = about(bytes, port)?;
    // 0 is empty, 1 works. From 2 to 10 something is plugged in that does not work, or not yet.
    let state = u32_at(bytes, 31).filter(|state| *state <= 10)?;
    Some(Connection { in_use: state != 0, class: bytes.get(8..11)?.try_into().ok()? })
}

pub fn protocols(bytes: &[u8], port: u8) -> Option<Protocols> {
    let bits = u32_at(about(bytes, port)?, 8)?;
    Some(Protocols { slow: bits & 0b011 != 0, usb3: bits & 0b100 != 0 })
}

/// `hub` is the path of the hub that was asked. It is only compared.
pub fn connector(bytes: &[u8], port: u8, hub: &[u16]) -> Option<Connector> {
    let bits = u32_at(about(bytes, port)?, 8)?;
    let name = units(bytes.get(16..).unwrap_or_default());
    // On older PCs the other half can be on another controller. It has numbers of its own.
    let companion = u16_at(bytes, 14).filter(|_| same_path(&name, hub));
    Some(Connector {
        reachable: bits & 0b0001 != 0,
        type_c: bits & 0b1000 != 0,
        companion: companion.and_then(|other| u8::try_from(other).ok()).filter(|other| *other != 0 && *other != port),
    })
}

/// Windows writes the same path with `\\?\`, with `\??\` or with nothing in front, and not
/// always with the same capital letters.
fn same_path(a: &[u16], b: &[u16]) -> bool {
    let plain = |path: &[u16]| {
        let end = path.iter().position(|unit| *unit == 0).unwrap_or(path.len());
        let text = String::from_utf16_lossy(path.get(..end).unwrap_or_default()).to_uppercase();
        let start = [r"\\?\", r"\??\", r"\\.\"].into_iter().find_map(|start| text.strip_prefix(start));
        start.unwrap_or(&text).to_owned()
    };
    let (a, b) = (plain(a), plain(b));
    !a.is_empty() && a == b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn numbers(all: &[u32]) -> Vec<u8> {
        all.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    fn connector_bytes(port: u32, bits: u32, companion: u16, hub: &str) -> Vec<u8> {
        let mut bytes = numbers(&[port, 0, bits]);
        bytes.extend([0, 0]);
        bytes.extend(companion.to_le_bytes());
        bytes.extend(wide(hub).iter().flat_map(|unit| unit.to_le_bytes()));
        bytes
    }

    #[test]
    fn hubs() {
        let mut node = numbers(&[0, 0, 0]);
        node[6] = 26;
        assert_eq!(port_count(&node), Some(26));
        node[0] = 1;
        assert_eq!(port_count(&node), None);
        assert_eq!(port_count(&[0; 6]), None);
        assert_eq!(port_count(&[0; 12]), None);
        assert_eq!(highest_port(&numbers(&[1, 26])), Some(26));
        // A hub that was plugged in, no ports, more than there can be, too short.
        for odd in [&numbers(&[3, 4])[..], &numbers(&[1, 0]), &numbers(&[1, 256]), &[1, 0, 0, 0, 4], &[]] {
            assert_eq!(highest_port(odd), None);
        }
    }

    #[test]
    fn connections() {
        let mut bytes = vec![0u8; 35];
        bytes[0] = 7;
        assert_eq!(connection(&bytes, 7), Some(Connection { in_use: false, class: [0; 3] }));
        bytes[31] = 1;
        bytes[8..11].copy_from_slice(&[0xe0, 1, 1]);
        assert_eq!(connection(&bytes, 7), Some(Connection { in_use: true, class: [0xe0, 1, 1] }));
        // About another port, cut off, an unknown state.
        assert_eq!(connection(&bytes, 8), None);
        assert_eq!(connection(&bytes[..34], 7), None);
        bytes[32] = 1;
        assert_eq!(connection(&bytes, 7), None);
        assert_eq!(connection(&[], 7), None);
    }

    #[test]
    fn what_a_port_can_do() {
        assert_eq!(protocols(&numbers(&[3, 16, 0b011, 0]), 3), Some(Protocols { slow: true, usb3: false }));
        assert_eq!(protocols(&numbers(&[3, 16, 0b100, 0]), 3), Some(Protocols { slow: false, usb3: true }));
        assert_eq!(protocols(&numbers(&[4, 16, 0b100, 0]), 3), None);
        assert_eq!(protocols(&numbers(&[3, 16]), 3), None);
    }

    #[test]
    fn connectors() {
        let hub = wide(r"\\?\usb#root_hub30#made-up#{0}");
        let ask = |bytes: &[u8]| connector(bytes, 2, &hub);
        let same = connector_bytes(2, 0b1001, 17, r"USB#ROOT_HUB30#made-up#{0}");
        assert_eq!(ask(&same), Some(Connector { reachable: true, type_c: true, companion: Some(17) }));
        let companion = |bytes: Vec<u8>| ask(&bytes).unwrap().companion;
        // Another hub, no hub, no port, itself, a number that can't be.
        assert_eq!(companion(connector_bytes(2, 1, 17, r"USB#ROOT_HUB20#other#{0}")), None);
        assert_eq!(companion(connector_bytes(2, 1, 17, "")), None);
        for odd in [0, 2, 300] {
            assert_eq!(companion(connector_bytes(2, 1, odd, r"\??\USB#ROOT_HUB30#MADE-UP#{0}")), None);
        }
        assert_eq!(ask(&same[..12]), Some(Connector { reachable: true, type_c: true, companion: None }));
        assert_eq!(ask(&same[..11]), None);
        assert_eq!(connector(&same, 3, &hub), None);
        // Two empty paths are not the same hub.
        assert_eq!(connector(&connector_bytes(2, 0, 3, ""), 2, &[]).unwrap().companion, None);
    }

    #[test]
    fn lists_of_texts() {
        let bytes: Vec<u8> = wide("one").into_iter().chain(wide("two")).chain([0]).flat_map(u16::to_le_bytes).collect();
        assert_eq!(texts(&bytes), ["one", "two"]);
        assert_eq!(texts(&bytes[..5]), ["on"]);
        assert!(texts(&[0]).is_empty());
    }
}
