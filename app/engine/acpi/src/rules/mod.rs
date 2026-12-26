//! One file for each addition (06, R5). A rule looks at the PC and gives one or more
//! [`Part`]s. A part is all or nothing: its table, renames and deletes stay together.

pub(crate) mod backlight;
pub(crate) mod clock;
pub(crate) mod cmos;
pub(crate) mod conditions;
pub(crate) mod ec;
pub(crate) mod firmware;
pub(crate) mod gpu_power;
pub(crate) mod hide_nvme;
pub(crate) mod hints;
pub(crate) mod imei;
pub(crate) mod interrupts;
pub(crate) mod laptop_extras;
pub(crate) mod old_cpu;
pub(crate) mod plug;
pub(crate) mod pmc;
pub(crate) mod pretend_network;
pub(crate) mod smbus;
pub(crate) mod surface;
pub(crate) mod uncore;
pub(crate) mod usb_hub;
pub(crate) mod wake;
pub(crate) mod usbx;
pub(crate) mod xosi;
pub(crate) mod yoga;

use hackbook_types::{
    AcpiDelete, AcpiOutcome, AcpiPatch, AcpiResult, Bytes, Evidence, GeneratedTable, Message, MessageKey, RuleId,
};

use crate::aml::reader::PathId;
use crate::aml::writer::table;
use crate::aml::Path;
use crate::pc::Pc;

/// What a patch changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// One name gets another one of the same length.
    Name,
    /// The four bytes are an interrupt item of a resource list and the byte after it.
    Interrupts,
    /// The start of a block of the main table: its length, or the whole condition. `at` is
    /// the place of the first byte that changes.
    Block { at: usize },
    /// The start of a scope of the main table, which becomes a condition that is never true. What was
    /// in it, up to `end`, is in our own table or was never there.
    Aside { at: usize, end: usize },
    /// One number, at this place of this table.
    Value { table: usize, at: usize },
}

/// A patch and what we know about it.
#[derive(Clone, Debug)]
pub(crate) struct Rename {
    pub patch: AcpiPatch,
    /// Where the name, or whatever changes, starts inside the pattern.
    pub name_at: usize,
    /// Lower numbers are applied first.
    pub order: u8,
    /// Something in the tables or in our own table must have this path afterwards.
    pub replacement: Option<Path>,
    pub change: Change,
}

/// The result of one rule with everything that belongs to it.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub result: AcpiResult,
    pub table: Option<GeneratedTable>,
    pub renames: Vec<Rename>,
    pub deletes: Vec<AcpiDelete>,
    /// Without it macOS does not start.
    pub essential: bool,
}

impl Part {
    fn new(rule: &'static str, outcome: AcpiOutcome, reason: &'static str, evidence: Evidence) -> Part {
        let (rule, reason) = (RuleId::from_static(rule), MessageKey::from_static(reason));
        let result = AcpiResult { rule, outcome, reason, evidence, notice: None };
        Part { result, table: None, renames: Vec::new(), deletes: Vec::new(), essential: false }
    }

    pub fn not_needed(rule: &'static str, reason: &'static str) -> Part {
        Part::new(rule, AcpiOutcome::NotNeeded, reason, Evidence::Verified)
    }

    pub fn present(rule: &'static str, reason: &'static str) -> Part {
        Part::new(rule, AcpiOutcome::AlreadyPresent, reason, Evidence::Verified)
    }

    pub fn made(rule: &'static str, reason: &'static str, evidence: Evidence) -> Part {
        Part::new(rule, AcpiOutcome::Generated, reason, evidence)
    }

    /// Needed, but not possible. Essential things stop the build, others only warn.
    pub fn failed(rule: &'static str, essential: bool, reason: &'static str, notice: &'static str) -> Part {
        let (outcome, notice) = if essential {
            (AcpiOutcome::Blocked, Message::blocker(notice))
        } else {
            (AcpiOutcome::SkippedOptional, Message::warning(notice))
        };
        Part { essential, ..Part::new(rule, outcome, reason, Evidence::Verified) }.notice(notice)
    }

    pub fn evidence(mut self, evidence: Evidence) -> Part {
        self.result.evidence = evidence;
        self
    }

    pub fn notice(mut self, notice: Message) -> Part {
        self.result.notice = Some(notice);
        self
    }

    pub fn essential(mut self, essential: bool) -> Part {
        self.essential = essential;
        self
    }

    /// Adds the table `SSDT-<file>.aml`.
    pub fn table(mut self, pc: &Pc, file: &str, id: &str, revision: u32, comment: &str, body: Vec<u8>) -> Part {
        let bytes = Bytes(table(pc.maker, id, revision, body));
        // The names are our own and always valid. If not, the part has no table, and
        // the check at the end refuses it.
        self.table = format!("SSDT-{file}.aml").parse().ok().map(|file_name| GeneratedTable {
            file_name,
            comment: comment.to_owned(),
            bytes,
        });
        self
    }
}

/// The items of a resource list: the first byte of each, and where its contents are. A damaged
/// list ends where the damage starts.
fn resources(data: &[u8]) -> Vec<(u8, std::ops::Range<usize>)> {
    let (mut found, mut at) = (Vec::new(), 0);
    while let Some(tag) = data.get(at).copied().filter(|tag| *tag >= 0x80 || *tag >> 3 != 0x0f) {
        // Small items say their length in the first byte, large ones in the next two.
        let (start, length) = match data.get(at + 1..at + 3) {
            Some(&[low, high]) if tag >= 0x80 => (at + 3, usize::from(u16::from_le_bytes([low, high]))),
            _ if tag >= 0x80 => break,
            _ => (at + 1, usize::from(tag & 7)),
        };
        if data.len() < start + length {
            break;
        }
        found.push((tag, start..start + length));
        at = start + length;
    }
    found
}

/// `path`, or the root if there is no such place, for a table that needs a parent.
fn place(pc: &Pc, id: PathId) -> Path {
    pc.ns.path_of(id)
}
