//! The embedded controller (R5.1). macOS looks for a device named `EC`. We never
//! rename a real one: those bytes also occur inside other names.

use hackbook_types::Evidence;

use super::usb_hub::answers;
use super::Part;
use crate::aml::eval::is_present;
use crate::aml::writer::{device, join, macos_only, name, scope, text};
use crate::pc::Pc;

const RULE: &str = "06.R5.1";
const NAME: &[u8; 4] = b"EC__";

pub(crate) fn rule(pc: &Pc) -> Part {
    let real = pc.embedded_controllers();
    // On a desktop, Apple's driver may stop at a real one, whatever its name is.
    if !pc.has_desktop_rules() && real.iter().any(|ec| pc.ns.last_name(*ec) == *NAME) {
        return Part::present(RULE, "acpi.reason.ecNamedByFirmware");
    }
    let in_lpc = pc.lpc.map(|lpc| pc.child_path(lpc.path, NAME));
    let Some(target) = in_lpc.into_iter().chain([Pc::system_path(NAME)]).find(|path| pc.is_free(path)) else {
        return Part::failed(RULE, true, "acpi.reason.noPlaceForEc", "acpi.controller");
    };
    // Only on desktops, and only those that are not off already.
    let seen = real.iter().filter(|ec| pc.has_desktop_rules() && !is_present(pc.ns, **ec, &[]).is_no());
    let seen: Vec<_> = seen.collect();
    let (hidden, renames): (Vec<_>, Vec<_>) = seen.iter().filter_map(|ec| answers(pc, **ec, 0)).unzip();
    let fake = device(*NAME, join([name(*b"_HID", text("ACID0001")), macos_only(15)]));
    let parent = crate::aml::Path(target.0.iter().copied().take(target.0.len().saturating_sub(1)).collect());
    // macOS still sees one that we could not switch off.
    let visible = hidden.len() < seen.len();
    let (id, reason) =
        if hidden.is_empty() { ("EC", "acpi.reason.ecAdded") } else { ("ECOFF", "acpi.reason.ecReplaced") };
    let body = join(hidden.into_iter().chain([scope(&parent, fake)]));
    let part = Part::made(RULE, reason, if visible { Evidence::Uncertain } else { Evidence::Verified }).essential(true);
    let part = Part { renames: renames.into_iter().flatten().collect(), ..part };
    part.table(pc, "EC", id, 0x1000, "Embedded controller for macOS", body)
}
