//! Sound, network and drive controllers: `DeviceProperties` (05, 3.5).

use hackbook_types::{ConfigRequest, Evidence, Message, NetKind};

use crate::draft::{device_path, property_value, u32_bytes, why, Draft, Why};
use crate::pc::Pc;
use crate::plist::Value;
use crate::tables::Tables;
use crate::{ConfigError, ConfigInput};

pub(crate) fn apply(draft: &mut Draft, input: &ConfigInput, pc: &Pc, tables: &Tables) -> Result<(), ConfigError> {
    let latest = input.plan.target.assumed_latest;
    // Sorted by place, so that the order in the profile does not show in the decisions.
    let mut network: Vec<_> = pc
        .profile
        .network
        .iter()
        .filter(|device| matches!(device.kind, NetKind::Ethernet | NetKind::WiFi))
        .filter_map(|device| pc.profile.pci_function(device.pci.as_ref()?))
        .filter_map(|function| Some((function.path.as_ref()?.to_string(), function)))
        .collect();
    network.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, function) in network {
        if let Some(row) = tables.properties(function.id, latest) {
            for (name, value) in &row.set {
                let why = Why::with_rule(&row.rule, "config.networkPoseAsSibling", row.evidence);
                draft.property(&path, name, property_value(value), why)?;
            }
        }
        if function.acpi.as_ref().and_then(|place| place.exact()).is_none() {
            built_in(draft, &path, "05.DP-03")?;
        }
    }
    let storage = pc.profile.storage.iter().filter_map(|controller| pc.profile.pci_function(&controller.key));
    let unnamed = storage.filter(|function| function.acpi.as_ref().and_then(|place| place.exact()).is_none());
    let mut paths: Vec<_> = unnamed.filter_map(|function| Some(function.path.as_ref()?.to_string())).collect();
    paths.sort();
    for path in paths {
        built_in(draft, &path, "05.DP-04")?;
    }
    sound(draft, input, input.kexts.audio.as_ref().map(|audio| audio.layout))
}

/// Without a name in the firmware's tables, macOS takes a device for a removable one.
fn built_in(draft: &mut Draft, path: &str, rule: &'static str) -> Result<(), ConfigError> {
    draft.property(path, "built-in", Value::Data([1].into()), why(rule, "config.builtIn", Evidence::ReferenceOnly))
}

/// The kext crate chose the layout. Here it only gets its place: the sound controller, or a
/// start argument if we don't know where that is. Never both.
pub(crate) fn sound(draft: &mut Draft, input: &ConfigInput, layout: Option<u16>) -> Result<(), ConfigError> {
    let (Some(audio), Some(layout)) = (&input.kexts.audio, layout) else { return Ok(()) };
    if !input.kexts.has(&audio.driver) {
        return Err(ConfigError::PlanMismatch { what: "sound driver" });
    }
    let place = audio.controller.as_ref().and_then(|key| device_path(input.profile, key));
    let why = why("05.DP-10", "config.soundLayout", audio.evidence);
    match place {
        Some(path) => draft.property(&path, "layout-id", Value::Data(u32_bytes(layout.into())), why),
        None => draft.argument(&format!("alcid={layout}"), why),
    }
}

/// A property that a kext asked for.
pub(crate) fn requested(
    draft: &mut Draft,
    input: &ConfigInput,
    request: &ConfigRequest,
    device: &hackbook_types::DeviceKey,
    name: &str,
    value: Value,
) -> Result<(), ConfigError> {
    let path = device_path(input.profile, device);
    let path = path.ok_or_else(|| ConfigError::NoDevicePath { device: device.clone() })?;
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_graphic()) || name.starts_with('#') {
        return Err(ConfigError::BadRequest { kext: request.kext.clone(), rule: request.rule.clone() });
    }
    draft.property(&path, name, value, Why::with_rule(&request.rule, "config.askedByKext", request.evidence))
}

/// What the PC's own settings should be, if we could not see them.
pub(crate) fn firmware_notices(draft: &mut Draft, input: &ConfigInput, pc: &Pc) {
    if !pc.is_amd() && input.settings.cfg_lock_off.is_unknown() {
        draft.notice(Message::info("config.cfgLock"));
    }
}
