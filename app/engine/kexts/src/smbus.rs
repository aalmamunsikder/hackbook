//! Touchpads by Synaptics that say hello like an old mouse (PS/2), but answer better over the small
//! internal bus (SMBus). The tables and the drivers both have to know: a table of ours on that bus
//! would only be in the way.

use hackbook_types::{Bus, CpuGeneration, CpuVendor, HardwareProfile, InputDevice, InputKind, Tri};

/// Names of touchpads that Linux moves to SMBus by itself: `smbus_pnp_ids` and `topbuttonpad_pnp_ids` in
/// <https://github.com/torvalds/linux/blob/master/drivers/input/mouse/synaptics.c>, read on 2026-12-26.
/// Mostly ThinkPads, from the T440 to the T14. Names with SYN need no list.
const LISTED: [&str; 64] = [
    "DLL0597", "DLL060D", "LEN0017", "LEN0018", "LEN0019", "LEN0023", "LEN002A", "LEN002B", "LEN002C", "LEN002D",
    "LEN002E", "LEN0033", "LEN0034", "LEN0035", "LEN0036", "LEN0037", "LEN0038", "LEN0039", "LEN0041", "LEN0042",
    "LEN0045", "LEN0046", "LEN0047", "LEN0048", "LEN0049", "LEN004A", "LEN005B", "LEN005E", "LEN006C", "LEN0071",
    "LEN0072", "LEN0073", "LEN007A", "LEN0091", "LEN0092", "LEN0093", "LEN0096", "LEN0097", "LEN0099", "LEN009B",
    "LEN0402", "LEN040F", "LEN0411", "LEN2000", "LEN2001", "LEN2002", "LEN2003", "LEN2004", "LEN2005", "LEN2006",
    "LEN2007", "LEN2008", "LEN2009", "LEN200A", "LEN200B", "LEN200F", "LEN2044", "LEN2054", "LEN2055", "LEN2058",
    "LEN205B", "LEN2068", "TOS01F6", "TOS0213",
];

/// X1 Carbon of 2017 and X280: their red stick is by another maker, and the same list says so.
const OTHER_STICK: [&str; 3] = ["LEN0072", "LEN0073", "LEN0097"];

/// Whether VoodooRMI fits a touchpad on SMBus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverSmbus {
    /// It gets the driver.
    Yes { sure: bool },
    /// It may work, and today's plain driver certainly does, so the person has to ask.
    Perhaps,
}

/// `None` for everything that is not such a touchpad, or that this PC can't reach.
pub fn synaptics_over_smbus(profile: &HardwareProfile, device: &InputDevice) -> Option<OverSmbus> {
    use CpuGeneration as G;
    let on_bus = device.transport == Bus::Smbus;
    if device.kind == InputKind::Keyboard || !(on_bus || device.transport == Bus::Ps2 && !device.smbus_capable.is_no()) {
        return None;
    }
    // On Ivy Bridge and older, these touchpads don't answer (VoodooRMI, issue 33). The bus driver is for Intel only.
    let generation = profile.cpu.generation();
    let old = matches!(generation, G::Penryn | G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge);
    let vendor = if generation == G::Unknown { profile.cpu.vendor.or_unknown() } else { generation.vendor() };
    let controller = smbus_controller(profile);
    if old || vendor == CpuVendor::Amd || controller.is_no() {
        return None;
    }
    let hid = device.acpi_hid.as_deref().map(|hid| hid.trim().to_ascii_uppercase());
    let own = hid.as_deref().is_some_and(|hid| hid.starts_with("SYN"));
    let listed = hid.as_deref().is_some_and(|hid| LISTED.contains(&hid));
    // Linux drives it over SMBus right now.
    let running = on_bus && device.name.starts_with("Synaptics");
    // Up to Broadwell, many boards give this bus no interrupt, and the bus driver can't work without one.
    let early = matches!(generation, G::Haswell | G::Broadwell | G::Unknown);
    // Without a name it may be one of these.
    let other_stick = hid.as_deref().is_none_or(|hid| OTHER_STICK.contains(&hid));
    match (own, listed || running) {
        (true, _) => Some(OverSmbus::Yes { sure: on_bus || device.smbus_capable.is_yes() }),
        (_, true) if early || other_stick => Some(OverSmbus::Perhaps),
        (_, true) => Some(OverSmbus::Yes { sure: on_bus }),
        _ => None,
    }
}

/// A touchpad of this laptop may be driven over SMBus, by VoodooRMI or by VoodooSMBus. Both need the bus for themselves.
pub fn needs_smbus(profile: &HardwareProfile) -> bool {
    let speaks = |device: &InputDevice| device.transport == Bus::Smbus || device.transport == Bus::Ps2 && device.smbus_capable.is_yes();
    let mut pads = profile.input.iter().filter(|device| device.kind != InputKind::Keyboard);
    pads.any(|device| speaks(device) || synaptics_over_smbus(profile, device).is_some())
}

/// A clear no needs the class of every device. Reports from other programs give none, or only that of the graphics.
fn smbus_controller(profile: &HardwareProfile) -> Tri {
    let is_bus = |function: &hackbook_types::PciFunction| function.class.map(|class| class.base_and_sub() == 0x0C05);
    if profile.pci.iter().any(|function| is_bus(function) == Some(true)) {
        Tri::Yes
    } else if profile.pci.is_empty() || profile.pci.iter().any(|function| function.class.is_none()) {
        Tri::Unknown
    } else {
        Tri::No
    }
}
