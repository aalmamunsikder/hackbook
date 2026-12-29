//! Graphics: `DeviceProperties` and start arguments (05, 3.3, 3.4, DP-01, DP-02).
//!
//! What each device does comes only from [`hackbook_types::ResolvedPlan`]. Nothing here
//! looks at where a monitor is plugged in (00, B05). The size of a screen is used, because
//! it stays the same when the cable moves.

use hackbook_types::{
    Bytes, Carrier, ChipsetClass, CpuGeneration, DeviceKey, Evidence, Gpu, GpuFamily, GpuKind, GpuRole, GpuVendor,
    MacRelease, Message, PciId, VideoPort,
};

use crate::draft::{device_path, u32_bytes, why, Draft, IgpuChoice, Why};
use crate::pc::Pc;
use crate::plist::Value;
use crate::tables::{Connector, ConnectorKind, ExtraMemory, IgpuCase, IgpuRole, Tables};
use crate::variants::VariantId;
use crate::{has_bundle, ConfigError, ConfigInput};

/// Where Intel puts its built-in graphics on every processor (Dortania).
const IGPU_PATH: &str = "PciRoot(0x0)/Pci(0x2,0x0)";
const IMEI_PATH: &str = "PciRoot(0x0)/Pci(0x16,0x0)";

pub(crate) fn apply(draft: &mut Draft, input: &ConfigInput, pc: &Pc, tables: &Tables) -> Result<(), ConfigError> {
    let plan = &input.plan.gpu;
    let weg = has_bundle(input.kexts, "WhateverGreen");
    if let Some(unknown) = pc.profile.gpus.iter().find(|gpu| plan.role(&gpu.key).is_none()) {
        return Err(ConfigError::NoRole { device: unknown.key.clone() });
    }

    for (key, role) in &plan.roles {
        let gpu = pc.profile.gpu(key).ok_or(ConfigError::PlanMismatch { what: "graphics devices" })?;
        let built_in = pc.profile.integrated_gpu().is_some_and(|igpu| &igpu.key == key);
        let intel_built_in = gpu.vendor() == GpuVendor::Intel && built_in;
        // The Mac model has no built-in graphics, so they must be off, not only unused (00, B05).
        let model_wants_none = intel_built_in && input.mac.hints.expects_no_igpu && !draft.special.whatever_xe;
        match role {
            GpuRole::Display if model_wants_none => {
                return Err(ConfigError::PlanMismatch { what: "Mac model and built-in graphics" });
            }
            GpuRole::Disabled => {
                if !input.acpi.hints.switched_off.contains(key) {
                    switch_off(draft, input, key, "05.DP-01", "config.graphicsNotSupported")?;
                    // The setting only hides it. Taking its power away needs a table, and code in the firmware.
                    let powered = !input.acpi.hints.powered_off.contains(key);
                    if powered && pc.is_laptop() && gpu.kind.or_unknown() == GpuKind::Discrete {
                        draft.notice(Message::info("config.hiddenGraphicsPower").with("device", key));
                    }
                }
            }
            _ if model_wants_none => switch_off(draft, input, key, "00.B05", "config.modelHasNoBuiltInGraphics")?,
            GpuRole::Display if intel_built_in => built_in_graphics(draft, input, pc, tables, gpu, IgpuRole::Display)?,
            GpuRole::HelperNoScreen | GpuRole::Secondary if intel_built_in => {
                match built_in_graphics(draft, input, pc, tables, gpu, IgpuRole::Headless) {
                    // Another card shows the picture, so nobody needs this device. Running without
                    // settings it could claim a screen that is not there.
                    Err(ConfigError::NoGraphicsRule { .. } | ConfigError::NoGraphicsIdentity { .. }) => {
                        switch_off(draft, input, key, "05.DP-01", "config.helperGraphicsOff")?;
                    }
                    other => other?,
                }
            }
            _ if gpu.vendor() == GpuVendor::Amd && weg => radeon(draft, input, pc, tables, gpu)?,
            _ => {}
        }
    }
    // From Big Sur on, WhateverGreen has nothing left to do here.
    if weg && input.plan.target.release <= MacRelease::Catalina && has_screen(pc, false, 3840, 2160) {
        draft.argument("-cdfon", why("05.BA-08", "config.highResolution", Evidence::ReferenceOnly))?;
    }
    carry_out_requests(draft, input)
}

/// Every device to switch off must be in the hands of somebody (00, B11).
fn carry_out_requests(draft: &mut Draft, input: &ConfigInput) -> Result<(), ConfigError> {
    for request in &input.plan.disable {
        let device = &request.device;
        let by_acpi = input.acpi.hints.switched_off.contains(device);
        match request.carried_out_by {
            Carrier::Acpi if !by_acpi => return Err(ConfigError::CannotSwitchOff { device: device.clone() }),
            Carrier::Config if by_acpi || input.plan.gpu.role(device) == Some(GpuRole::Disabled) => {}
            // `disable-gpu` is only for graphics. There is no setting for anything else.
            Carrier::Config if request.mandatory => {
                return Err(ConfigError::CannotSwitchOff { device: device.clone() });
            }
            Carrier::Config => {
                draft.notice(Message::warning("config.deviceStaysOn").with("device", device));
            }
            Carrier::Acpi => {}
        }
    }
    Ok(())
}

fn switch_off(
    draft: &mut Draft,
    input: &ConfigInput,
    key: &DeviceKey,
    rule: &'static str,
    reason: &'static str,
) -> Result<(), ConfigError> {
    let fail = || ConfigError::CannotSwitchOff { device: key.clone() };
    let path = graphics_path(input, key).ok_or_else(fail)?;
    // The property is read by WhateverGreen. Without it the device would stay on, and the
    // screen could stay black.
    if !has_bundle(input.kexts, "WhateverGreen") {
        if !["WhateverXe", "NootedRed", "HackbookRadeon"].iter().any(|driver| has_bundle(input.kexts, driver)) {
            return Err(fail());
        }
        // The same values as in Dortania's table for a card that macOS has no driver for. No driver takes it then.
        let hidden = || why("05.GX-04", reason, Evidence::ReferenceOnly);
        draft.property(&path, "class-code", Value::Data([0xff; 4].into()), hidden())?;
        draft.property(&path, "IOName", Value::Text("#display".into()), hidden())?;
        return draft.property(&path, "name", Value::Data(b"#display".as_slice().into()), hidden());
    }
    draft.property(&path, "disable-gpu", Value::Bool(true), why(rule, reason, Evidence::Verified))
}

/// The path of a graphics device. Only Intel's built-in graphics have a usual place.
pub(crate) fn graphics_path(input: &ConfigInput, key: &DeviceKey) -> Option<String> {
    let igpu = input.profile.integrated_gpu().filter(|gpu| &gpu.key == key && gpu.vendor() == GpuVendor::Intel);
    device_path(input.profile, key).or_else(|| igpu.map(|_| IGPU_PATH.to_owned()))
}

/// The path of the device that shows the picture, for the final check.
pub(crate) fn display_path(input: &ConfigInput) -> Option<String> {
    graphics_path(input, &input.plan.gpu.display)
}

fn has_screen(pc: &Pc, internal_only: bool, width: u32, height: u32) -> bool {
    let screens = pc.profile.monitors.iter().filter(|m| !internal_only || m.internal_panel.is_yes());
    screens.filter_map(|m| m.native_resolution.value()).any(|size| size.width >= width && size.height >= height)
}

fn built_in_graphics(
    draft: &mut Draft,
    input: &ConfigInput,
    pc: &Pc,
    tables: &Tables,
    gpu: &Gpu,
    role: IgpuRole,
) -> Result<(), ConfigError> {
    let case = IgpuCase {
        family: gpu.family.or_unknown(),
        id: gpu.id,
        shape: pc.shape,
        nuc: pc.nuc,
        role,
        release: input.plan.target.release,
        wide_panel: has_screen(pc, true, 1600, 900),
    };
    if draft.special.whatever_xe && input.data.pci_in(hackbook_data::PciGroup::GpuWhateverXe, gpu.id) {
        // WhateverXe chooses everything else itself. This is for a PC that keeps only 60 MB for graphics.
        let path = graphics_path(input, &gpu.key).ok_or_else(|| ConfigError::NoDevicePath { device: gpu.key.clone() })?;
        let memory = || why("05.GX-02", "config.graphicsMemory", Evidence::ReferenceOnly);
        draft.property(&path, "framebuffer-patch-enable", Value::Data(u32_bytes(1)), memory())?;
        return draft.property(&path, "framebuffer-stolenmem", Value::Data([0, 0, 0xc0, 3].into()), memory());
    }
    if case.family == GpuFamily::IronLake && role == IgpuRole::Display {
        // These have no platform id. Most panels of that time use one half of the connection only.
        let path = graphics_path(input, &gpu.key).ok_or_else(|| ConfigError::NoDevicePath { device: gpu.key.clone() })?;
        if !case.wide_panel {
            let panel = || why("05.ILK-1", "config.builtInGraphicsShowThePicture", Evidence::ReferenceOnly);
            draft.property(&path, "framebuffer-patch-enable", Value::Data(u32_bytes(1)), panel())?;
            draft.property(&path, "framebuffer-singlelink", Value::Data(u32_bytes(1)), panel())?;
        }
        return Ok(());
    }
    let row = tables.igpu(&case).ok_or_else(|| ConfigError::NoGraphicsRule { device: gpu.key.clone() })?;
    let spoof = row.spoof_for(gpu.id);
    // The id that macOS will see. Bytes in a file start with the lowest.
    let seen = match spoof.map(|(id, _)| id.0.as_slice()) {
        Some([low, high, ..]) => u16::from_le_bytes([*low, *high]),
        _ => gpu.id.device,
    };
    // Checked before the first change: the caller may go on without this device.
    if tables.needs_other_id(seen, case.release) {
        return Err(ConfigError::NoGraphicsIdentity { device: gpu.key.clone() });
    }
    let path = graphics_path(input, &gpu.key).ok_or_else(|| ConfigError::NoDevicePath { device: gpu.key.clone() })?;

    let reason = match role {
        IgpuRole::Display => "config.builtInGraphicsShowThePicture",
        IgpuRole::Headless => "config.builtInGraphicsHelp",
    };
    let main = Why::with_rule(&row.rule, reason, row.evidence);
    let mut set = |name: &str, bytes: &Bytes, why: Why| draft.property(&path, name, Value::Data(bytes.clone()), why);

    set(&row.platform_key, &row.platform_id, main.clone())?;
    if let Some((id, evidence)) = spoof {
        set("device-id", id, Why { evidence, ..main.clone() })?;
    }
    let mut patched = false;
    for (name, bytes) in &row.extra {
        patched |= name.starts_with("framebuffer-");
        set(name, bytes, Why { evidence: row.extra_evidence(), ..main.clone() })?;
    }
    // Room for the picture when the firmware reserves little. Too small for a 4K screen.
    let ultra_hd = has_screen(pc, false, 3840, 2160);
    if !ultra_hd && row.memory != ExtraMemory::None {
        let memory = why("05.MEM", "config.graphicsMemory", Evidence::ReferenceOnly);
        set("framebuffer-stolenmem", &[0, 0, 0x30, 1].into(), memory.clone())?;
        if row.memory == ExtraMemory::Both {
            set("framebuffer-fbmem", &[0, 0, 0x90, 0].into(), memory)?;
        }
        patched = true;
    }
    if patched {
        set("framebuffer-patch-enable", &u32_bytes(1), main)?;
    }

    let recent = matches!(
        case.family,
        GpuFamily::KabyLake | GpuFamily::AmberLake | GpuFamily::CoffeeLake | GpuFamily::CometLake
    );
    if pc.is_laptop() && recent {
        let name = BACKLIGHT[usize::from(newer_backlight(input))];
        set(name, &u32_bytes(1), why("05.IG-30", "config.backlight", Evidence::ReferenceOnly))?;
    }
    if pc.is_laptop() && ultra_hd {
        let why = why("05.IG-31", "config.highResolution", Evidence::ReferenceOnly);
        set("enable-max-pixel-clock-override", &u32_bytes(1), why)?;
    }

    draft.igpu = Some(IgpuChoice { path, key: row.platform_key.clone(), next: row.next.clone() });
    let coffee = matches!(case.family, GpuFamily::CoffeeLake | GpuFamily::CometLake);
    if role == IgpuRole::Display && !pc.is_laptop() && !pc.nuc && coffee && has_bundle(input.kexts, "WhateverGreen") {
        draft.argument("igfxonln=1", why("05.BA-04", "config.keepScreensOn", Evidence::ReferenceOnly))?;
    }
    if role == IgpuRole::Display && has_bundle(input.kexts, "WhateverGreen") {
        if case.family == GpuFamily::IceLake {
            // Not in the source of WhateverGreen, so it can only be for Apple's driver. It does no harm.
            draft.argument("-noDC9", why("05.BA-14", "config.graphicsStaysAwake", Evidence::Uncertain))?;
        }
        if pc.is_laptop() && pc.profile.gpus.iter().any(|gpu| gpu.kind.or_unknown() == GpuKind::Discrete) {
            // With a second graphics chip, WhateverGreen leaves the brightness alone unless told otherwise.
            draft.argument("applbkl=1", why("05.BA-15", "config.backlight", Evidence::ReferenceOnly))?;
        }
    }
    mixed_generations(draft, pc)
}

/// The places in the list of connectors that are still DisplayPort, and whether their socket was measured as HDMI.
///
/// macOS sends sound only through a connector of the kind HDMI. WhateverGreen makes every DisplayPort one HDMI by
/// itself, whatever the socket is, but only while no `framebuffer-` value changes the list (`hdmiAutopatch` in its
/// `kern_igfx.cpp`). Our memory setting is such a value. Without one there is nothing to do, and this is empty.
pub(crate) fn display_port_places(draft: &Draft, input: &ConfigInput, pc: &Pc, tables: &Tables) -> Vec<(usize, bool)> {
    let Some(igpu) = draft.igpu.as_ref().filter(|_| has_bundle(input.kexts, "WhateverGreen")) else { return Vec::new() };
    let Some(set) = draft.config.DeviceProperties.Add.get(&igpu.path) else { return Vec::new() };
    let Some(Value::Data(platform)) = set.get(&igpu.key) else { return Vec::new() };
    if set.get("framebuffer-patch-enable") != Some(&Value::Data(u32_bytes(1))) {
        return Vec::new();
    }
    let mut list = tables.connectors(platform).to_vec();
    // Another rule may have replaced entries, 12 bytes each: number, bus, two more, four for the kind, the flags.
    // One value can hold several entries, also behind the end of Apple's list.
    for at in 0..6 {
        let Some(Value::Data(all)) = set.get(&format!("framebuffer-con{at}-alldata")) else { continue };
        for (place, bytes) in (at..).zip(all.chunks_exact(12)) {
            let kind = match bytes {
                [_, _, _, _, 0, 4, 0, 0, ..] => ConnectorKind::Dp,
                [_, _, _, _, 0, 8, 0, 0, ..] => ConnectorKind::Hdmi,
                _ => ConnectorKind::Unused,
            };
            let entry = Connector(bytes.get(1).copied().unwrap_or_default(), kind);
            match list.get_mut(place) {
                Some(old) => *old = entry,
                None => list.push(entry),
            }
        }
    }
    let gpu = input.profile.integrated_gpu().filter(|gpu| gpu.vendor() == GpuVendor::Intel);
    let hdmi: Vec<u8> = gpu.iter().flat_map(|gpu| &gpu.hdmi_ports).filter_map(|port| bus_of(*port, pc)).collect();
    let open = list.into_iter().enumerate().filter(|(_, connector)| connector.1 == ConnectorKind::Dp);
    open.map(|(place, connector)| (place, hdmi.contains(&connector.0))).collect()
}

/// The number that Apple's list has for a port, if it is the one of the chipset too (`intel_gmbus.c` of Linux). From
/// the 300 series on, the two differ, so there nobody can say which entry belongs to a socket.
fn bus_of(port: VideoPort, pc: &Pc) -> Option<u8> {
    use {ChipsetClass as C, VideoPort as P};
    match (pc.class, port) {
        (C::IntelOld, P::B) => Some(5),
        (C::IntelOld, P::C) => Some(4),
        (C::IntelOld, P::D) => Some(6),
        (C::IceLake, P::B) => Some(2),
        (C::IceLake, P::Tc1) => Some(9),
        (C::IceLake, P::Tc2) => Some(10),
        (C::IceLake, P::Tc3) => Some(11),
        (C::IceLake, P::Tc4) => Some(12),
        _ => None,
    }
}

/// Brings back what WhateverGreen does without our changes: for the sockets that were measured, or for all if the
/// person asks for it. Comes after the other variants, because some of them bring another list.
pub(crate) fn hdmi_sockets(draft: &mut Draft, input: &ConfigInput, pc: &Pc, tables: &Tables) -> Result<(), ConfigError> {
    let all = input.variants.contains(&VariantId::HdmiSockets);
    let places = display_port_places(draft, input, pc, tables);
    let Some(path) = draft.igpu.as_ref().map(|igpu| igpu.path.clone()) else { return Ok(()) };
    for (place, measured) in places.into_iter().filter(|(_, measured)| *measured || all) {
        let (rule, reason) = if measured { ("05.IG-32", "config.hdmiSocket") } else { ("05.V-14", "config.triedAlternative") };
        let why = || why(rule, reason, Evidence::ReferenceOnly);
        draft.property(&path, &format!("framebuffer-con{place}-enable"), Value::Data(u32_bytes(1)), why())?;
        draft.property(&path, &format!("framebuffer-con{place}-type"), Value::Data([0, 8, 0, 0].into()), why())?;
    }
    Ok(())
}

/// The two repairs of WhateverGreen for the light of a panel. Never both: then the brightness can't be changed at all.
pub(crate) const BACKLIGHT: [&str; 2] = ["enable-backlight-registers-fix", "enable-backlight-registers-alternative-fix"];

/// The first one stops working with macOS 13.4 (05, IG-30). The second one gives up with macOS 26.7 and with 15.8.2 at
/// the latest, and the first one works again there (github.com/acidanthera/bugtracker/issues/2560: four laptops, no word of
/// the makers yet). A new installation gets the newest version of its release, so Sequoia and Tahoe need the first one.
/// Nobody knows where exactly in 15.x it changed, so the other one can be tried.
fn newer_backlight(input: &ConfigInput) -> bool {
    let target = &input.plan.target;
    (target.assumed_latest.major, target.assumed_latest.minor) >= (22, 5) && target.release < MacRelease::Sequoia
}

/// Processors of 2011 on boards of 2012, and the other way round: macOS must see the
/// board's management chip as the one that belongs to the processor.
fn mixed_generations(draft: &mut Draft, pc: &Pc) -> Result<(), ConfigError> {
    let (board, seen) = match pc.generation {
        CpuGeneration::SandyBridge => (PciId::new(0x8086, 0x1e3a), 0x1c3a),
        CpuGeneration::IvyBridge => (PciId::new(0x8086, 0x1c3a), 0x1e3a),
        _ => return Ok(()),
    };
    let Some(chip) = pc.profile.pci.iter().find(|function| function.id == board) else { return Ok(()) };
    let path = chip.path.as_ref().map_or_else(|| IMEI_PATH.to_owned(), ToString::to_string);
    let why = why("05.IMEI", "config.boardOfAnotherYear", Evidence::Verified);
    draft.property(&path, "device-id", Value::Data(u32_bytes(seen)), why)
}

const fn is_navi(family: GpuFamily) -> bool {
    use GpuFamily as F;
    matches!(family, F::Navi10 | F::Navi12 | F::Navi14 | F::Navi21 | F::Navi22 | F::Navi23 | F::Navi24)
}

/// Only with WhateverGreen, which reads all of these.
fn radeon(draft: &mut Draft, input: &ConfigInput, pc: &Pc, tables: &Tables, gpu: &Gpu) -> Result<(), ConfigError> {
    if is_navi(gpu.family.or_unknown()) {
        draft.argument("agdpmod=pikera", why("05.BA-03", "config.naviPicture", Evidence::Verified))?;
        if input.plan.target.release == MacRelease::Tahoe {
            draft.notice(Message::warning("config.naviOnTahoe").with("device", gpu.name.as_str()));
        }
    }
    if let Some(accepted) = input.data.gpu_identities.get(&gpu.id) {
        let path = device_path(pc.profile, &gpu.key);
        let path = path.ok_or_else(|| ConfigError::NoDevicePath { device: gpu.key.clone() })?;
        let reason = why("05.DP-02", "config.graphicsPoseAsSibling", Evidence::ReferenceOnly);
        draft.property(&path, "device-id", Value::Data(u32_bytes(accepted.device.into())), reason.clone())?;
        let name = crate::plain_text(&gpu.name, 64);
        if !name.is_empty() {
            draft.property(&path, "model", Value::Text(name), reason)?;
        }
        draft.argument("-radcodec", why("05.BA-05", "config.videoForSibling", Evidence::Verified))?;
    }
    for row in tables.arguments(gpu.id) {
        draft.argument(&row.argument, Why::with_rule(&row.rule, "config.olderRadeon", row.evidence))?;
    }
    Ok(())
}
