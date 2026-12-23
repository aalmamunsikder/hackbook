//! The embedded controller (R5.1). macOS looks for a device named `EC`. We never
//! rename a real one: those bytes also occur inside other names.

use hackbook_types::Evidence;

use super::{place, Part};
use crate::aml::writer::{device, int, join, macos_only, name, scope, status, text};
use crate::pc::Pc;

const RULE: &str = "06.R5.1";
const NAME: &[u8; 4] = b"EC__";

pub(crate) fn rule(pc: &Pc) -> Part {
    let real = pc.embedded_controllers();
    if real.iter().any(|ec| pc.ns.last_name(*ec) == *NAME) {
        return Part::present(RULE, "acpi.reason.ecNamedByFirmware");
    }
    let in_lpc = pc.lpc.map(|lpc| pc.child_path(lpc.path, NAME));
    let Some(target) = in_lpc.into_iter().chain([Pc::system_path(NAME)]).find(|path| pc.is_free(path)) else {
        return Part::failed(RULE, true, "acpi.reason.noPlaceForEc", "acpi.controller");
    };
    // Only on desktops, and only if the firmware does not control the status itself.
    let hidden: Vec<_> = if pc.has_desktop_rules() {
        real.iter().filter(|ec| pc.has_member(**ec, b"_STA").is_no()).collect()
    } else {
        Vec::new()
    };
    let switch_off = hidden.iter().map(|ec| scope(&place(pc, **ec), status(int(0), int(15))));
    let fake = device(*NAME, join([name(*b"_HID", text("ACID0001")), macos_only(15)]));
    let parent = crate::aml::Path(target.0.iter().copied().take(target.0.len().saturating_sub(1)).collect());
    let body = join(switch_off.chain([scope(&parent, fake)]));
    // On desktops macOS still sees a real controller that has its own status.
    let visible = pc.has_desktop_rules() && hidden.len() < real.len();
    let (id, reason) =
        if hidden.is_empty() { ("EC", "acpi.reason.ecAdded") } else { ("ECOFF", "acpi.reason.ecReplaced") };
    Part::made(RULE, reason, if visible { Evidence::Uncertain } else { Evidence::Verified })
        .essential(true)
        .table(pc, "EC", id, 0x1000, "Embedded controller for macOS", body)
}
