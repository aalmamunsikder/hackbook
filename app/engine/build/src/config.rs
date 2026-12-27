//! Reads the parts of `config.plist` and `Info.plist` that the checks need. The
//! crate `config` writes the file; this is an independent second look at it.

use hackbook_types::{DarwinVersion, KernelRange, RelPath};
use plist::{Dictionary, Value};

/// Deeper than any real file. Protects the reader from a made-up one.
const DEPTH_MAX: usize = 32;

/// Reads an XML property list. Errors carry no text, because the file may hold
/// serial numbers.
pub(crate) fn read_plist(bytes: &[u8]) -> Option<Dictionary> {
    let text = std::str::from_utf8(bytes).ok()?;
    // The reader does not mind a missing end, but OpenCore and macOS might.
    if !text.trim_end().ends_with("</plist>") {
        return None;
    }
    let mut depth = 0_usize;
    for (at, _) in text.match_indices('<') {
        let tag = text.get(at..)?;
        if ["<dict>", "<array>"].iter().any(|open| tag.starts_with(open)) {
            depth = depth.saturating_add(1);
        } else if ["</dict>", "</array>"].iter().any(|close| tag.starts_with(close)) {
            depth = depth.saturating_sub(1);
        }
        if depth > DEPTH_MAX {
            return None;
        }
    }
    Value::from_reader_xml(bytes).ok()?.into_dictionary()
}

fn get<'a>(root: &'a Dictionary, path: &[&str]) -> Option<&'a Value> {
    let (last, folders) = path.split_last()?;
    folders.iter().try_fold(root, |dict, key| dict.get(key)?.as_dictionary())?.get(last)
}

pub(crate) fn text<'a>(root: &'a Dictionary, path: &[&str]) -> Option<&'a str> {
    get(root, path)?.as_string()
}

/// One entry of `Kernel > Add`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KextEntry {
    pub bundle: RelPath,
    pub executable: Option<RelPath>,
    pub plist: RelPath,
    pub kernel: KernelRange,
}

/// What `config.plist` says about files. Only entries that are switched on, unless the name says something else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConfigFacts {
    pub tables: Vec<RelPath>,
    pub tables_off: Vec<RelPath>,
    pub kexts: Vec<KextEntry>,
    pub drivers: Vec<RelPath>,
    pub tools: Vec<RelPath>,
    pub picker_mode: String,
    pub picker_variant: String,
    pub picker_attributes: i128,
    pub dmg_loading: String,
    pub scan_policy: i128,
    /// The identity is empty, or still the one of a sample file. The values
    /// themselves are not kept.
    pub sample_identity: bool,
}

impl ConfigFacts {
    /// `None` if the file is broken or one of these parts is missing or has the wrong type.
    pub fn read(bytes: &[u8]) -> Option<ConfigFacts> {
        let root = read_plist(bytes)?;
        let own = |path: &[&str]| text(&root, path).map(str::to_owned);
        Some(ConfigFacts {
            tables: enabled_paths(&root, &["ACPI", "Add"])?,
            tables_off: paths(entries(&root, &["ACPI", "Add"], false)?)?,
            kexts: enabled(&root, &["Kernel", "Add"])?.into_iter().map(kext_entry).collect::<Option<_>>()?,
            drivers: enabled_paths(&root, &["UEFI", "Drivers"])?,
            tools: enabled_paths(&root, &["Misc", "Tools"])?,
            picker_mode: own(&["Misc", "Boot", "PickerMode"])?,
            picker_variant: own(&["Misc", "Boot", "PickerVariant"])?,
            picker_attributes: get(&root, &["Misc", "Boot", "PickerAttributes"])?.as_signed_integer()?.into(),
            dmg_loading: own(&["Misc", "Security", "DmgLoading"])?,
            scan_policy: get(&root, &["Misc", "Security", "ScanPolicy"])?.as_signed_integer()?.into(),
            sample_identity: has_sample_identity(&root)?,
        })
    }
}

fn enabled<'a>(root: &'a Dictionary, path: &[&str]) -> Option<Vec<&'a Dictionary>> {
    entries(root, path, true)
}

/// The entries of a list that are switched on, or those that are not.
fn entries<'a>(root: &'a Dictionary, path: &[&str], wanted: bool) -> Option<Vec<&'a Dictionary>> {
    let entries = get(root, path)?.as_array()?;
    let entries: Vec<_> = entries
        .iter()
        .map(|entry| {
            let entry = entry.as_dictionary()?;
            Some((entry, entry.get("Enabled")?.as_boolean()?))
        })
        .collect::<Option<_>>()?;
    Some(entries.into_iter().filter(|(_, on)| *on == wanted).map(|(entry, _)| entry).collect())
}

fn enabled_paths(root: &Dictionary, path: &[&str]) -> Option<Vec<RelPath>> {
    paths(enabled(root, path)?)
}

fn paths(entries: Vec<&Dictionary>) -> Option<Vec<RelPath>> {
    entries.into_iter().map(|entry| text(entry, &["Path"])?.parse().ok()).collect()
}

fn kext_entry(entry: &Dictionary) -> Option<KextEntry> {
    let version = |key: &str| match text(entry, &[key])? {
        "" => Some(None),
        text => text.parse::<DarwinVersion>().ok().map(Some),
    };
    let executable = match text(entry, &["ExecutablePath"])? {
        "" => None,
        path => Some(path.parse().ok()?),
    };
    Some(KextEntry {
        bundle: text(entry, &["BundlePath"])?.parse().ok()?,
        executable,
        plist: text(entry, &["PlistPath"])?.parse().ok()?,
        kernel: KernelRange { min: version("MinKernel")?, max: version("MaxKernel")? },
    })
}

/// The values of OpenCore's sample file and of OpCore Simplify's fallback (05, 3.13).
fn has_sample_identity(root: &Dictionary) -> Option<bool> {
    let field = |key: &str| get(root, &["PlatformInfo", "Generic", key]);
    let serial = field("SystemSerialNumber")?.as_string()?;
    let board = field("MLB")?.as_string()?;
    let uuid = field("SystemUUID")?.as_string()?;
    let rom = field("ROM")?.as_data()?;
    Some(
        ["", "W00000000001", "A00000000009"].contains(&serial)
            || ["", "M0000000000000001", "A000000000000000Z"].contains(&board)
            || uuid.bytes().all(|b| matches!(b, b'0' | b'-'))
            || rom.len() != 6
            || rom == [0x11, 0x22, 0x33, 0x44, 0x55, 0x66]
            || rom.iter().all(|byte| *byte == 0),
    )
}

/// What a kext says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KextFacts {
    pub identifier: String,
    pub executable: Option<String>,
    /// Identifiers of kexts that must be loaded before, without those of macOS.
    pub needs: Vec<String>,
}

impl KextFacts {
    pub fn read(bytes: &[u8]) -> Option<KextFacts> {
        let root = read_plist(bytes)?;
        let mut needs = Vec::new();
        for key in ["OSBundleLibraries", "OSBundleLibraries_x86_64"] {
            if let Some(libraries) = root.get(key) {
                needs.extend(libraries.as_dictionary()?.keys().filter(|id| !id.starts_with("com.apple.")).cloned());
            }
        }
        Some(KextFacts {
            identifier: text(&root, &["CFBundleIdentifier"])?.to_owned(),
            executable: text(&root, &["CFBundleExecutable"]).map(str::to_owned),
            needs,
        })
    }
}
