//! Lets the firmware switch on devices that it offers to Windows only, such as I2C
//! touchpads (R5.10). It renames `_OSI` everywhere, so it is strict: every place that
//! would change must be a name that we have read.

use std::collections::HashSet;
use std::ops::Range;

use hackbook_types::{AcpiPatch, Bus, Bytes, Evidence, InputKind, Message};

use super::{Change, Part, Rename};
use crate::aml::reader::{segment_places, OsiUse};
use crate::aml::writer::{arg, give, in_macos, join, method, scope, text, when};
use crate::aml::{Path, Seg};
use crate::pc::Pc;
use crate::reference_data::OSI_STRINGS;
use crate::simulate::{apply, places};

const RULE: &str = "06.R5.10";
const NAME: &Seg = b"XOSI";

pub(crate) fn rule(pc: &Pc) -> Part {
    if !pc.is_laptop() || !has_i2c_touch(pc) {
        return Part::not_needed(RULE, "acpi.reason.noI2cTouch");
    }
    let is_windows = |one: &&OsiUse| one.text.as_ref().is_some_and(|text| text.starts_with("Windows"));
    if !pc.ns.uses.osi.iter().any(|one| is_windows(&one)) {
        return Part::not_needed(RULE, "acpi.reason.firmwareDoesNotAsk");
    }
    let failed = |reason| Part::failed(RULE, false, reason, "acpi.touchpadLater");
    // Outside a method, the firmware would ask before our table is there.
    if pc.ns.uses.osi.iter().any(|one| !one.in_method) {
        return failed("acpi.reason.asksTooEarly");
    }
    if !pc.is_free(&Path(vec![*NAME])) {
        return failed("acpi.reason.nameNotCertain");
    }
    let asked = |known: &&str| pc.ns.uses.osi.iter().any(|one| one.text.as_deref() == Some(*known));
    let answers: Vec<&str> = OSI_STRINGS.into_iter().filter(|known| asked(&known)).collect();
    if answers.is_empty() {
        return failed("acpi.reason.unknownWindows");
    }
    let Some(renames) = renames(pc) else { return failed("acpi.reason.noSafePattern") };
    // It is made for Windows, so nobody knows whether this touchpad then works in macOS.
    let part = Part::made(RULE, "acpi.reason.windowsAnswerAdded", Evidence::Verified)
        .notice(Message::info("acpi.touchpadNotSure"));
    Part { renames, ..part }.table(
        pc,
        "XOSI",
        "XOSI",
        0,
        "Lets the firmware switch on the touchpad for macOS",
        scope(&Path::default(), answer(&answers)),
    )
}

fn has_i2c_touch(pc: &Pc) -> bool {
    let is_touch = |kind| matches!(kind, InputKind::Touchpad | InputKind::Touchscreen);
    pc.profile.input.iter().any(|device| device.transport == Bus::I2c && is_touch(device.kind))
        || !pc.i2c_touch_devices().is_empty()
        || pc.ns.may_mention("PNP0C50")
        || pc.ns.may_mention("ACPI0C50")
}

/// For macOS: true for the Windows versions that this firmware asks for. For every
/// other system: its own answer.
fn answer(known: &[&str]) -> Vec<u8> {
    let tests = known.iter().map(|one| [vec![0x93, arg(0)], text(one)].concat());
    let any = tests.reduce(|left, right| [vec![0x91], left, right].concat()).unwrap_or_else(|| vec![0]);
    let own = give([b"_OSI".to_vec(), vec![arg(0)]].concat());
    method(*NAME, 1, join([when(in_macos(), give(any)), own]))
}

/// `_OSI` to `XOSI`. The same letters can also arise where one name ends in `_` and
/// the next one is `OSID` or `OSIF`. Then those are renamed first.
fn renames(pc: &Pc) -> Option<Vec<Rename>> {
    let names = Places::of(pc);
    let mut tables = pc.ns.tables.to_vec();
    let mut renames = Vec::new();
    let main = rename(b"_OSI", NAME, Some(Path(vec![*NAME])));
    for (from, to) in [(b"OSID", b"XSID"), (b"OSIF", b"XSIF")] {
        let crosses = |(at, table): (usize, &crate::table::Table)| {
            let hits = places(&main.patch, table).into_iter().filter(|hit| !names.contains(&(at, *hit)));
            hits.into_iter().any(|hit| {
                names.contains(&(at, hit + 1)) && table.bytes.get(hit + 1..hit + 5) == Some(&from[..])
            })
        };
        if tables.iter().enumerate().any(crosses) {
            let taken = names.names.iter().any(|(at, place)| pc.ns.bytes(*at).get(*place..place + 4) == Some(&to[..]));
            let first = rename(from, to, None);
            if taken || !only_names(&first, &tables, &names) {
                return None;
            }
            apply(&first.patch, &mut tables);
            renames.push(first);
        }
    }
    if !only_names(&main, &tables, &names) {
        return None;
    }
    renames.push(main);
    Some(renames)
}

/// Where names are, and where nothing matters.
struct Places<'n> {
    names: HashSet<(usize, usize)>,
    dead: &'n [(usize, Range<usize>)],
}

impl<'n> Places<'n> {
    fn of(pc: &Pc<'n>) -> Self {
        Places { names: segment_places(pc.ns), dead: &pc.ns.dead }
    }

    fn contains(&self, place: &(usize, usize)) -> bool {
        self.names.contains(place) || self.dead.iter().any(|(table, area)| *table == place.0 && area.contains(&place.1))
    }
}

fn only_names(rename: &Rename, tables: &[crate::table::Table], names: &Places) -> bool {
    let hits = tables.iter().enumerate().flat_map(|(at, table)| {
        places(&rename.patch, table).into_iter().map(move |hit| (at, hit + rename.name_at))
    });
    hits.into_iter().all(|hit| names.contains(&hit))
}

/// Another name for everything that has this one. `None` if the letters also stand elsewhere, or
/// if somebody has the new name already.
pub(super) fn everywhere(pc: &Pc, from: &Seg, to: &Seg) -> Option<Rename> {
    let one = Rename { order: 1, ..rename(from, to, None) };
    let new = |table: &crate::table::Table| table.bytes.windows(4).any(|four| four == to);
    (only_names(&one, pc.ns.tables, &Places::of(pc)) && !pc.ns.tables.iter().any(new)).then_some(one)
}

fn rename(from: &Seg, to: &Seg, replacement: Option<Path>) -> Rename {
    let text = |name: &Seg| String::from_utf8_lossy(name).into_owned();
    let patch = AcpiPatch {
        comment: format!("{} to {}", text(from), text(to)),
        find: Bytes::from(*from),
        replace: Bytes::from(*to),
        ..AcpiPatch::default()
    };
    Rename { patch, name_at: 0, order: 2, replacement, change: Change::Name }
}
