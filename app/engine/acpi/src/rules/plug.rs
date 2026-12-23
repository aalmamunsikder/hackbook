//! Processor power management (R5.3).

use hackbook_types::{CpuGeneration as G, CpuVendor, DarwinVersion, Evidence, Message, Tri};

use super::{place, Part};
use crate::aml::eval::number_in;
use crate::aml::reader::{Kind, PathId};
use crate::aml::writer::{int, join, macos_only, macos_properties, name, processor, scope, text};
use crate::aml::{Path, Seg};
use crate::pc::Pc;
use crate::table::madt_processors;

const RULE: &str = "06.R5.3";
/// macOS 12.3. From here on macOS manages the processor without our table.
const NOT_REQUIRED_FROM: DarwinVersion = DarwinVersion::new(21, 4, 0);

pub(crate) fn rule(pc: &Pc) -> Part {
    let intel = pc.cpu_vendor() == CpuVendor::Intel;
    if intel
        && matches!(
            pc.generation(),
            G::Penryn | G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::IntelAtom
        )
    {
        return Part::not_needed(RULE, "acpi.reason.plugOnlyForNewer");
    }
    let declared: Vec<_> = pc.ns.nodes.iter().filter(|n| matches!(n.kind, Kind::Processor { .. })).collect();
    let as_devices = pc.ns.devices_with(&["ACPI0007"]);
    if !intel && !declared.is_empty() {
        return Part::not_needed(RULE, "acpi.reason.plugOnlyForIntel");
    }
    if declared.is_empty() && !as_devices.is_empty() {
        return new_processors(pc, &as_devices, intel);
    }
    let essential = intel && pc.resolved.target.first_boot < NOT_REQUIRED_FROM;
    let failed = |reason| {
        Part::failed(RULE, essential, reason, if essential { "acpi.processors" } else { "acpi.powerManagement" })
    };
    if declared.is_empty() {
        return failed("acpi.reason.noProcessors");
    }
    let Some(first) = first_processor(pc) else { return failed("acpi.reason.noProcessors") };
    match pc.has_member(first, b"_DSM") {
        Tri::No => {}
        Tri::Yes => return Part::present(RULE, "acpi.reason.plugPresent"),
        Tri::Unknown => return failed("acpi.reason.nameNotCertain"),
    }
    Part::made(RULE, "acpi.reason.plugAdded", Evidence::Verified).essential(essential).table(
        pc,
        "PLUG",
        "CPUPLUG",
        0x3000,
        "Processor power management for macOS",
        scope(&place(pc, first), plugin_type()),
    )
}

fn plugin_type() -> Vec<u8> {
    macos_properties(vec![text("plugin-type"), int(1)])
}

/// The processor object of the first thread that is switched on. Without that list,
/// or without a match, the lowest number.
fn first_processor(pc: &Pc) -> Option<PathId> {
    let certain = pc.ns.nodes.iter().filter(|node| pc.ns.fixed(node.path).is_some());
    let mut objects: Vec<(u32, PathId)> = certain
        .filter_map(|node| if let Kind::Processor { id } = node.kind { Some((id.into(), node.path)) } else { None })
        .collect();
    objects.sort_by_key(|(id, _)| *id);
    let madt = pc.ns.tables.iter().find(|table| table.signature == *b"APIC").map(madt_processors);
    let enabled = madt.unwrap_or_default().into_iter().find(|(_, enabled)| *enabled).map(|(id, _)| id);
    let matching = enabled.and_then(|wanted| objects.iter().find(|(id, _)| *id == wanted));
    matching.or(objects.first()).map(|(_, path)| *path)
}

/// The firmware describes the processors as devices, which macOS does not
/// recognise. So we add processor objects that exist only for macOS.
fn new_processors(pc: &Pc, devices: &[PathId], intel: bool) -> Part {
    let failed = |reason| Part::failed(RULE, true, reason, "acpi.processors");
    if pc.ns.may_mention("ACPI0007") {
        return failed("acpi.reason.processorNumbers");
    }
    let Some(mut numbers) = devices.iter().map(|id| number_in(pc.ns, *id, b"_UID")).collect::<Option<Vec<_>>>() else {
        return failed("acpi.reason.processorNumbers");
    };
    numbers.sort_unstable();
    let distinct = numbers.windows(2).all(|pair| pair[0] != pair[1]);
    let numbers: Vec<u8> = numbers.into_iter().filter(|n| *n <= 254).filter_map(|n| n.try_into().ok()).collect();
    if !distinct || numbers.is_empty() {
        return failed("acpi.reason.processorNumbers");
    }
    let Some(names) = free_names(pc, numbers.len()) else { return failed("acpi.reason.nameNotCertain") };
    let objects = numbers.iter().zip(&names).enumerate().map(|(at, (number, own))| {
        let head = [name(*b"_HID", text("ACPI0007")), name(*b"_UID", int((*number).into())), macos_only(15)];
        let plug = if at == 0 && intel { plugin_type() } else { Vec::new() };
        processor(*own, *number, 0x0510, 6, join(head.into_iter().chain([plug])))
    });
    let body = scope(&Path(vec![*b"_SB_"]), join(objects));
    let part = if intel {
        Part::made(RULE, "acpi.reason.processorsAdded", Evidence::Verified)
    } else {
        // Close to what other tools make for B550 and A520, but nobody has tried ours.
        let part = Part::made(RULE, "acpi.reason.processorsAddedAmd", Evidence::Uncertain);
        part.notice(Message::warning("acpi.processorsExperimental"))
    };
    part.essential(true).table(pc, "PLUG-ALT", "CPUPLUG", 0x3000, "Processor objects for macOS", body)
}

/// The first family of names in `\_SB` that nothing uses yet.
fn free_names(pc: &Pc, count: usize) -> Option<Vec<Seg>> {
    [b"CP", b"PR", b"C0", b"P0", b"CX", b"PX"].into_iter().find_map(|family| {
        let names = (0..count).map(|at| {
            let digits = format!("{at:02X}");
            [&family[..], digits.as_bytes()].concat().try_into().ok()
        });
        let names: Vec<Seg> = names.collect::<Option<_>>()?;
        names.iter().all(|name| pc.is_free(&Pc::system_path(name))).then_some(names)
    })
}
