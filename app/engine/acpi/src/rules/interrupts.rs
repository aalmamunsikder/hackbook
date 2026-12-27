//! Sound on laptops up to Broadwell (06, 3.12). macOS wants the timer `PNP0103` to have the
//! interrupts 0, 8 and 11. Older firmware gives them to the clock and its neighbours.

use hackbook_types::{CpuGeneration, Evidence, Tri};

use super::usb_hub::{renamed, renamed_in};
use super::{place, resources, Change, Part, Rename};
use crate::aml::reader::{Node, PathId, Value};
use crate::aml::writer::{buffer, device, eisa, give, in_macos, int, join, macos_only, method, name, otherwise, path, scope, status, when};
use crate::aml::Seg;
use crate::pc::Pc;
use crate::rename::targeted;
use crate::simulate::apply;

const RULE: &str = "06.3.12";
/// Interrupts 0, 2, 8 and 11.
const TAKEN: u16 = 1 | 1 << 2 | 1 << 8 | 1 << 11;
/// Where the timer is if its device does not say so.
const USUAL: [u8; 8] = [0x00, 0x00, 0xD0, 0xFE, 0x00, 0x04, 0x00, 0x00];

pub(crate) fn rule(pc: &Pc) -> Part {
    use CpuGeneration as G;
    let old = matches!(
        pc.generation(),
        // The first two are Clarksfield and Arrandale.
        G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::Haswell | G::Broadwell
    );
    if !pc.is_laptop() || !old {
        return Part::not_needed(RULE, "acpi.reason.interruptsFine");
    }
    build(pc).unwrap_or_else(|| Part::failed(RULE, false, "acpi.reason.interruptsNotCertain", "acpi.oldLaptopSound"))
}

/// The new description of the timer, and one patch for each device that must give something up.
/// `None` if any piece is not certain, because half of it helps nobody.
fn build(pc: &Pc) -> Option<Part> {
    let timers = pc.ns.devices_with(&["PNP0103"]);
    let (body, mut renames) = match timers[..] {
        [] if !pc.ns.may_mention("PNP0103") => (new_timer(pc)?, Vec::new()),
        [timer] => own_timer(pc, timer)?,
        _ => return None,
    };
    // Each pattern must fit the tables as the patches before it leave them.
    let mut tables = pc.ns.tables.to_vec();
    renames.iter().for_each(|rename| apply(&rename.patch, &mut tables));
    for owner in neighbours(pc) {
        for (table, at) in interrupts(pc, owner)? {
            let old: Seg = pc.ns.bytes(table).get(at..at + 4)?.try_into().ok()?;
            let new = without_taken(old);
            if new == old {
                continue;
            }
            let own = String::from_utf8_lossy(&pc.ns.last_name(owner)).trim_end_matches('_').to_owned();
            let comment = format!("Interrupts of {own} for the timer");
            let mut patch = targeted(&tables, table, at, &new, &pc.ns.uses.volatile, &comment)?;
            patch.change = Change::Interrupts;
            apply(&patch.patch, &mut tables);
            renames.push(patch);
        }
    }
    let part = Part::made(RULE, "acpi.reason.interruptsMoved", Evidence::ReferenceOnly);
    Some(Part { renames, ..part.table(pc, "HPET", "HPET", 0, "Interrupts for sound", body) })
}

/// The same item of a resource list without the interrupts that the timer needs.
pub(crate) fn without_taken([item, low, high, next]: Seg) -> Seg {
    let [low, high] = (u16::from_le_bytes([low, high]) & !TAKEN).to_le_bytes();
    [item, low, high, next]
}

/// Interrupts 0, 8 and 11, and the memory of the timer.
fn wanted(memory: [u8; 8]) -> Vec<u8> {
    buffer(&[&[0x22, 0x01, 0x09, 0x86, 0x09, 0x00, 0x01][..], &memory, &[0x79, 0x00]].concat())
}

/// A timer that only macOS sees.
fn new_timer(pc: &Pc) -> Option<Vec<u8>> {
    let lpc = pc.lpc?.path;
    let members = [name(*b"_HID", eisa("PNP0103")), name(*b"_CID", eisa("PNP0C01")), name(*b"_CRS", wanted(USUAL)), macos_only(15)];
    pc.is_free(&pc.child_path(lpc, b"HPET")).then(|| scope(&place(pc, lpc), device(*b"HPET", join(members))))
}

/// The timer gets a second description for macOS. Other systems still see its own.
fn own_timer(pc: &Pc, timer: PathId) -> Option<(Vec<u8>, Vec<Rename>)> {
    pc.ns.fixed(timer)?;
    let memory = buffers(pc, timer).into_iter().find_map(|node| {
        let Value::Buffer(area) = &node.value else { return None };
        let data = pc.ns.bytes(node.table).get(area.clone())?;
        let item = resources(data).into_iter().find(|(tag, _)| *tag == 0x86)?.1;
        data.get(item)?.get(1..9)?.try_into().ok()
    });
    let resources = renamed(pc, timer, b"_CRS", b"XCRS", "Resources of the timer to XCRS")?;
    let others = path(&pc.child_path(timer, b"XCRS"));
    let answer = join([when(in_macos(), give(wanted(memory.unwrap_or(USUAL)))), otherwise(give(others))]);
    let mut body = method(*b"_CRS", 0, answer);
    // The status often stands right before the resources, so its pattern can reach into their new name.
    let mut tables = pc.ns.tables.to_vec();
    apply(&resources.patch, &mut tables);
    let mut renames = vec![resources];
    match pc.has_member(timer, b"_STA") {
        Tri::No => {}
        Tri::Yes => {
            renames.push(renamed_in(&tables, pc, timer, b"_STA", b"XSTA", "Status of the timer to XSTA")?);
            body.extend(status(int(15), path(&pc.child_path(timer, b"XSTA"))));
        }
        Tri::Unknown => return None,
    }
    Some((scope(&place(pc, timer), body), renames))
}

/// Interrupt controller, old timer and clock.
fn neighbours(pc: &Pc) -> Vec<PathId> {
    const NAMES: [&Seg; 7] = [b"PIC_", b"IPIC", b"TMR_", b"TIMR", b"RTC_", b"RTC0", b"RTC1"];
    let by_id = pc.ns.devices_with(&["PNP0100", "PNP0B00"]);
    pc.ns.device_paths().filter(|id| by_id.contains(id) || NAMES.contains(&&pc.ns.last_name(*id))).collect()
}

/// Lists of bytes that belong to the device and always exist.
fn buffers<'a>(pc: &'a Pc, owner: PathId) -> Vec<&'a Node> {
    let own = |node: &&Node| pc.ns.parent(node.path) == Some(owner) && !node.conditional;
    pc.ns.nodes.iter().filter(own).filter(|node| matches!(node.value, Value::Buffer(_))).collect()
}

/// Table and place of every interrupt item. Code may choose between lists of the device, so all
/// of them count. `None` if code puts the list together itself.
fn interrupts(pc: &Pc, owner: PathId) -> Option<Vec<(usize, usize)>> {
    let known = buffers(pc, owner);
    let own = pc.ns.child(owner, b"_CRS").filter(|id| pc.ns.at(*id).next().is_some());
    if own.is_some() && known.is_empty() {
        return None;
    }
    let places = |node: &&Node| {
        let Value::Buffer(area) = &node.value else { return Vec::new() };
        interrupt_items(pc.ns.bytes(node.table).get(area.clone()).unwrap_or_default())
            .into_iter()
            .map(|at| (node.table, area.start + at))
            .collect()
    };
    Some(known.iter().flat_map(places).collect())
}

/// Where the items `IRQNoFlags` start in a resource list.
pub(crate) fn interrupt_items(data: &[u8]) -> Vec<usize> {
    let items = resources(data).into_iter();
    items.filter(|(tag, area)| *tag == 0x22 && area.len() == 2).map(|(_, area)| area.start - 1).collect()
}
