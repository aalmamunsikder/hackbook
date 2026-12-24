//! Reads the answers of the programs. Pure: text in, values out.

use super::{Drive, Graphics, Sound, Usb};
use plist::Value as Plist;
use serde_json::Value;
use std::collections::BTreeMap;

/// Names come from hardware. They are shown, so they get an end and no signs that nobody can see.
pub fn clean(name: &str) -> Option<String> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(60).collect();
    (!name.is_empty()).then_some(name)
}

/// `15.8.4`
pub fn macos_version(text: &str) -> Option<String> {
    let version = text.trim();
    let right = version.len() <= 12 && version.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    right.then(|| version.to_owned())
}

/// `REL-108-2026-09-28` is OpenCore 1.0.8. The name of the variable stands before it.
pub fn opencore_version(line: &str) -> Option<String> {
    let value = line.split_whitespace().last()?;
    let mut parts = value.split('-');
    let kind = parts.next()?;
    let digits = parts.next()?;
    let right = matches!(kind, "REL" | "DBG" | "NPT") && digits.len() == 3 && digits.bytes().all(|b| b.is_ascii_digit());
    right.then(|| digits.chars().map(String::from).collect::<Vec<_>>().join("."))
}

fn rows<'a>(profile: &'a Value, kind: &str) -> &'a [Value] {
    profile.get(kind).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn word<'a>(row: &'a Value, key: &str) -> Option<&'a str> {
    row.get(key).and_then(Value::as_str)
}

/// Metal is there only while a driver of macOS runs the card.
pub fn graphics(profile: &Value) -> Vec<Graphics> {
    rows(profile, "SPDisplaysDataType").iter().filter_map(|row| {
        let name = word(row, "sppci_model").or_else(|| word(row, "_name")).and_then(clean)?;
        // Older versions say `spdisplays_metal`, newer ones name the family.
        let driver = ["spdisplays_mtlgpufamilysupport", "spdisplays_metalfamily", "spdisplays_metal"].iter()
            .filter_map(|key| word(row, key)).any(|says| !says.contains("notsupported") && !says.contains("not_supported"));
        Some(Graphics { name, driver })
    }).collect()
}

/// `None` only if macOS did not answer.
pub fn sound(profile: &Value) -> Option<Sound> {
    profile.get("SPAudioDataType")?;
    let devices = || rows(profile, "SPAudioDataType").iter().flat_map(|group| rows(group, "_items"));
    let plays = |device: &&Value| device.get("coreaudio_device_output").is_some();
    let own = devices().filter(plays).any(|device| word(device, "coreaudio_device_transport") == Some("coreaudio_device_type_builtin"));
    let now = devices().find(|device| word(device, "coreaudio_default_audio_output_device") == Some("spaudio_yes"));
    let output = now.and_then(|device| {
        // A number is the name of nothing.
        let source = word(device, "coreaudio_output_source").filter(|source| !source.contains("source") && !source.contains("Data Source"));
        source.or_else(|| word(device, "_name")).and_then(clean)
    });
    Some(Sound { own, output })
}

/// The name of the Wi-Fi among all sockets for a network: `en1`.
pub fn wifi_device(ports: &str) -> Option<String> {
    let mut lines = ports.lines();
    lines.by_ref().find(|line| matches!(line.trim(), "Hardware Port: Wi-Fi" | "Hardware Port: AirPort"))?;
    let device = lines.next()?.trim().strip_prefix("Device: ")?;
    (device.len() < 12 && device.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| device.to_owned())
}

/// `Wi-Fi Power (en1): On`
pub fn wifi_on(line: &str) -> Option<bool> {
    match line.trim().rsplit_once(": ")?.1 {
        "On" => Some(true),
        "Off" => Some(false),
        _ => None,
    }
}

/// `None` if there is no chip that answers.
pub fn bluetooth(profile: &Value) -> Option<bool> {
    let row = rows(profile, "SPBluetoothDataType").first()?;
    // Up to macOS 11 it has other names.
    let (chip, state, address) = match row.get("controller_properties") {
        Some(chip) => (chip, "controller_state", "controller_address"),
        None => (row.get("local_device_title")?, "general_power", "general_address"),
    };
    if word(chip, address).is_none_or(|address| address == "NULL") {
        return None;
    }
    Some(word(chip, state)?.eq_ignore_ascii_case("attrib_on"))
}

/// The first two digits of a place are the controller.
pub fn usb(ports: &[u8]) -> Option<Usb> {
    const MOST: usize = 15;
    let list = Plist::from_reader_xml(ports).ok()?.into_array()?;
    let mut controllers = BTreeMap::<u64, usize>::new();
    for port in &list {
        let port = port.as_dictionary()?;
        let Some(place) = port.get("locationID").and_then(Plist::as_unsigned_integer) else { continue };
        // Ports of a hub behind a port have more digits, and don't count.
        if place & 0x000f_ffff == 0 {
            *controllers.entry(place >> 24).or_default() += 1;
        }
    }
    let ports = controllers.values().sum();
    (ports > 0).then(|| Usb { ports, too_many: controllers.values().any(|count| *count > MOST) })
}

fn dictionary(bytes: &[u8]) -> Option<plist::Dictionary> {
    Plist::from_reader_xml(bytes).ok()?.into_dictionary()
}

/// The partition with the running macOS: `disk0s2`. An APFS disk is made up, and its store is the real one.
pub fn home_partition(info: &[u8]) -> Option<String> {
    let info = dictionary(info)?;
    let stores = info.get("APFSPhysicalStores").and_then(Plist::as_array);
    let store = stores.and_then(|stores| stores.first()?.as_dictionary()?.get("APFSPhysicalStore")?.as_string());
    Some(store.or_else(|| info.get("DeviceIdentifier")?.as_string())?.to_owned())
}

/// `disk0s2` is on `disk0`.
pub fn whole_disk(partition: &str) -> Option<String> {
    let number: String = partition.strip_prefix("disk")?.chars().take_while(char::is_ascii_digit).collect();
    (!number.is_empty()).then(|| format!("disk{number}"))
}

/// From the way that OpenCore was started: `.../HD(1,GPT,<uuid>,0x28,0x64000)/\EFI\OC\OpenCore.efi`
pub fn partition_uuid(path: &str) -> Option<String> {
    let uuid = path.split("GPT,").nth(1)?.split([',', ')']).next()?;
    let right = uuid.len() == 36 && uuid.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    right.then(|| uuid.to_ascii_uppercase())
}

/// The disk that has this partition.
pub fn disk_with(list: &[u8], uuid: &str) -> Option<String> {
    let list = dictionary(list)?;
    let disks = list.get("AllDisksAndPartitions")?.as_array()?;
    let found = disks.iter().filter_map(Plist::as_dictionary).find(|disk| {
        let partitions = disk.get("Partitions").and_then(Plist::as_array).into_iter().flatten();
        partitions.filter_map(|part| part.as_dictionary()?.get("DiskUUID")?.as_string()).any(|id| id.eq_ignore_ascii_case(uuid))
    });
    Some(found?.get("DeviceIdentifier")?.as_string()?.to_owned())
}

pub fn drive(info: &[u8]) -> Option<Drive> {
    let info = dictionary(info)?;
    let word = |key: &str| info.get(key).and_then(Plist::as_string);
    let name = word("MediaName").and_then(clean).or_else(|| word("IORegistryEntryName").and_then(clean))?;
    Some(Drive { name: name.trim_end_matches(" Media").to_owned(), usb: word("BusProtocol") == Some("USB") })
}
