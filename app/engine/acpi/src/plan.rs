//! From tables to the finished plan.

use hackbook_types::{
    AcpiHints, AcpiOutcome, AcpiPatch, AcpiPlan, AcpiQuirks, AcpiResult, Bytes, CpuGeneration, CpuVendor, DarwinVersion, DeviceKey, Evidence,
    GeneratedTable, GpuPlan, HardwareProfile, InternetPlan, MacModelId, MacRelease, MacTarget, Offer, ResolvedPlan, Tri, WaitingRepair,
};

use crate::aml::reader::{read, Namespace};
use crate::aml::writer::{int, name, Maker};
use crate::aml::Stop;
use crate::check::{bad_parts, has_moved, in_order, is_for_moved, settled};
use crate::pc::Pc;
use crate::rules::{self, Part};
use crate::simulate::apply;
use crate::table::{has_known_maker, load, LoadError, Loaded, RawTable, Table, TableSource, PATCHED_NAMES};

/// Everything the plan depends on.
#[derive(Clone, Copy, Debug)]
pub struct AcpiInput<'a> {
    /// Every table we could read, in the firmware's order, the DSDT among them.
    pub tables: &'a [RawTable],
    pub source: TableSource,
    /// The user has confirmed that this PC was started from its own boot menu and not
    /// through OpenCore. Needed whenever the tables and the profile can't prove it.
    pub direct_start_confirmed: bool,
    pub profile: &'a HardwareProfile,
    pub resolved: &'a ResolvedPlan,
    /// The chosen Mac model. It sets the USB power values.
    pub model: Option<&'a MacModelId>,
    pub asked: Asked,
    /// The address for a pretended network port, if macOS can use no card inside this PC.
    pub pretend_network: Option<[u8; 6]>,
}

/// Changes that nobody gets without asking. [`AcpiHints`] says which of them fit this PC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// The PC wakes up at once.
    pub stay_asleep: bool,
    /// USB sockets don't work.
    pub usb_hub_off: bool,
}

const TABLES_RULE: &str = "06.R0";
const START_RULE: &str = "06.R0.5";
const PLATFORM_RULE: &str = "06.8.1";
const MARK_RULE: &str = "00.B09";
/// The name that marks a build without any other table.
const MARK: &[u8; 4] = b"HKBK";

/// Plans all ACPI changes for one PC. It never fails: what went wrong is in the
/// results, and a blocked plan contains no tables, patches or deletes.
pub fn plan(input: &AcpiInput) -> AcpiPlan {
    plan_with(input, Maker::OURS, &Stop::never())
}

/// Why nobody can say what is in the tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotRead {
    /// The main one is not there.
    Missing,
    /// They are there, but damaged, too large, or with several main ones. [`plan`] refuses such tables too.
    Damaged,
}

/// Only the change that keeps a PC asleep, for startup files that are finished already. `None` if these tables have no
/// events that could wake it, or if they are changed for that already. The rest of the PC does not matter for it.
pub fn stay_asleep(tables: &[RawTable]) -> Result<Option<AcpiPlan>, NotRead> {
    let Loaded { tables, .. } = load(tables, TableSource::LivePc).map_err(|error| if error == LoadError::NoDsdt { NotRead::Missing } else { NotRead::Damaged })?;
    let stop = Stop::never();
    let ns = read(&tables, &stop).map_err(|_| NotRead::Damaged)?;
    let profile = HardwareProfile::default();
    let nobody = DeviceKey::cpu();
    let resolved = ResolvedPlan {
        target: MacTarget::whole(MacRelease::Sequoia, DarwinVersion::new(24, 0, 0)),
        offer: Offer::Offered,
        gpu: GpuPlan { display: nobody.clone(), roles: Default::default(), cable_move: None },
        install_drive: nobody,
        disable: Vec::new(),
        internet: InternetPlan::NotSolved,
        pending_drive_mode_change: false,
        needs: Default::default(),
        not_working: Vec::new(),
        decisions: Vec::new(),
    };
    let mut parts = vec![rules::wake::rule(&Pc::new(&profile, &resolved, None, &ns, Maker::OURS))];
    keep_only_good(&ns, &mut parts);
    Ok(Some(finish(parts, AcpiHints::default())).filter(|plan| !plan.tables.is_empty()))
}

/// Like [`plan`], but it asks `stopped` again and again and gives up soon after the
/// first yes. `None` then: half a plan is no plan. Tables of a real PC take a moment,
/// but the largest that we accept can take many seconds.
pub fn plan_unless(input: &AcpiInput, stopped: &dyn Fn() -> bool) -> Option<AcpiPlan> {
    let stop = Stop::when(stopped);
    let plan = plan_with(input, Maker::OURS, &stop);
    (!stop.now()).then_some(plan)
}

/// Were these tables changed by a build for OpenCore, ours included? `other_signs` is
/// what the rest of the profile says. Without any sign the answer stays `Unknown`,
/// because no list of table makers is complete. Never read that as "no" (00, B09).
pub fn started_through_opencore(tables: &[RawTable], other_signs: Tri) -> Tri {
    let Ok(loaded) = load(tables, TableSource::LivePc) else { return other_signs };
    match read(&loaded.tables, &Stop::never()) {
        Ok(ns) => patched(&ns, other_signs),
        Err(_) => other_signs,
    }
}

pub(crate) fn patched(ns: &Namespace, other_signs: Tri) -> Tri {
    let new_name = |node: &crate::aml::reader::Node| PATCHED_NAMES.contains(&ns.last_name(node.path));
    if ns.tables.iter().any(has_known_maker) || ns.nodes.iter().any(new_name) { Tri::Yes } else { other_signs }
}

pub(crate) fn plan_with(input: &AcpiInput, maker: Maker, stop: &Stop) -> AcpiPlan {
    let refuse = |reason, notice| finish(vec![Part::failed(TABLES_RULE, true, reason, notice)], AcpiHints::default());
    let Loaded { tables, bad_checksums } = match load(input.tables, input.source) {
        Ok(loaded) => loaded,
        Err(LoadError::NoDsdt) => return refuse("acpi.reason.noMainTable", "acpi.tablesNotRead"),
        Err(LoadError::SeveralDsdts) => return refuse("acpi.reason.severalMainTables", "acpi.tablesDamaged"),
        Err(LoadError::Damaged) => return refuse("acpi.reason.tableCutOff", "acpi.tablesDamaged"),
        Err(LoadError::BadChecksum) => return refuse("acpi.reason.checksum", "acpi.tablesDamaged"),
        Err(LoadError::TooLarge) => return refuse("acpi.reason.tablesTooLarge", "acpi.tablesDamaged"),
    };
    let Ok(original) = read(&tables, stop) else { return refuse("acpi.reason.tablesTooLarge", "acpi.tablesDamaged") };

    let mut parts = vec![source(input, bad_checksums), start(input, &original), platform(input.profile)];
    if parts.iter().any(|part| part.result.outcome == AcpiOutcome::Blocked) {
        return finish(parts, AcpiHints::default());
    }

    // Repairs come first, so that all other rules see the tables without the mistake.
    let repairs = rules::firmware::repairs(&original);
    let mut repaired = tables.clone();
    repairs.iter().flat_map(|part| &part.renames).for_each(|rename| apply(&rename.patch, &mut repaired));
    let scopes = rules::conditions::repair(&original, &mut repaired, maker);
    let Ok(ns) = read(&repaired, stop) else { return refuse("acpi.reason.tablesTooLarge", "acpi.tablesDamaged") };
    let pc = Pc::new(input.profile, input.resolved, input.model, &ns, maker);
    let mut hints = rules::hints::hints(&pc);

    let left = rules::firmware::scopes(&ns);
    parts.push(match scopes.filter(|_| left.result.outcome != AcpiOutcome::Blocked) {
        // A repair of one place says nothing about another one that we could not judge.
        Some(part) => left.result.notice.into_iter().fold(part, Part::notice),
        None => left,
    });
    parts.extend(repairs);
    parts.extend([
        rules::ec::rule(&pc),
        rules::usbx::rule(&pc),
        rules::plug::rule(&pc),
        rules::clock::rule(&pc),
        rules::uncore::rule(&pc),
        rules::pmc::rule(&pc),
        rules::imei::rule(&pc),
        rules::smbus::rule(&pc),
        rules::cmos::rule(&pc),
        rules::yoga::rule(&pc),
    ]);
    parts.extend(rules::backlight::rules(&pc));
    parts.push(rules::surface::rule(&pc));
    let network = parts.len();
    parts.push(rules::pretend_network::rule(&pc, input.pretend_network));
    parts.push(rules::xosi::rule(&pc));
    let hub = parts.len();
    parts.push(rules::usb_hub::rule(&pc, input.asked.usb_hub_off));
    let wake = parts.len();
    parts.push(if input.asked.stay_asleep { rules::wake::rule(&pc) } else { rules::wake::not_asked() });
    let drives = parts.len();
    let (hide, switched_off) = rules::hide_nvme::rule(&pc);
    parts.push(hide);
    let power = parts.len();
    let (graphics, powered_off) = rules::gpu_power::rule(&pc);
    parts.push(graphics);
    parts.push(rules::old_cpu::rule(&pc));
    parts.push(rules::interrupts::rule(&pc));
    parts.push(rules::hints::two_batteries(&pc));
    if parts.iter().all(|part| part.table.is_none()) {
        parts.push(mark(&pc));
    }
    keep_only_good(&original, &mut parts);

    let made = |at: usize| parts.get(at).is_some_and(|part| part.result.outcome == AcpiOutcome::Generated);
    let is_made = |part: Part| part.result.outcome == AcpiOutcome::Generated;
    hints.rhub_disabled = made(hub);
    hints.pretend_network = made(network);
    // A fault that is there anyway is mended without asking.
    let needless = !input.asked.usb_hub_off && made(hub);
    hints.can_hide_hub = !needless && (made(hub) || (!input.asked.usb_hub_off && is_made(rules::usb_hub::rule(&pc, true))));
    hints.can_stay_asleep = if input.asked.stay_asleep { made(wake) } else { is_made(rules::wake::rule(&pc)) };
    if made(drives) {
        hints.switched_off = switched_off;
    }
    if made(power) {
        hints.powered_off = powered_off;
    }
    let waiting = if input.asked.stay_asleep { None } else { waiting(&original, &parts, wake, rules::wake::rule(&pc)) };
    let plan = finish(parts, hints);
    AcpiPlan { waiting: waiting.filter(|_| !plan.is_blocked()), ..plan }
}

/// The finished repair that nobody has asked for. Only if the same plan is still good with it, and if everything else stays
/// exactly as it is without it. Then somebody can switch it on later without a new build.
fn waiting(original: &Namespace, parts: &[Part], at: usize, mut repair: Part) -> Option<WaitingRepair> {
    if repair.result.outcome != AcpiOutcome::Generated {
        return None;
    }
    // In the files it comes after all other patches, so it is checked there.
    repair.renames.iter_mut().for_each(|rename| rename.order = u8::MAX);
    let mut table = repair.table.clone()?;
    let patches: Vec<_> = repair.renames.iter().map(|rename| rename.patch.clone()).collect();
    let mut with = parts.to_vec();
    *with.get_mut(at)? = repair;
    if !bad_parts(original, &with).is_empty() {
        return None;
    }
    let (with, without) = (finish(with, AcpiHints::default()), finish(parts.to_vec(), AcpiHints::default()));
    let others = with.tables.iter().filter(|other| other.file_name != table.file_name);
    if !others.eq(&without.tables) || with.patches != [&without.patches[..], &patches[..]].concat() || with.deletes != without.deletes {
        return None;
    }
    // Words that are right whether it is on or off.
    table.comment += ". Only for a PC that wakes up by itself";
    let patches = patches.into_iter().map(|patch| AcpiPatch { comment: format!("{}, only together with {}", patch.comment, table.file_name), ..patch }).collect();
    Some(WaitingRepair { table, patches })
}

/// Takes back every part that the final check refuses, with all that belongs to it.
pub(crate) fn keep_only_good(original: &Namespace, parts: &mut [Part]) {
    // Each round takes back at least one part, so this ends.
    for _ in 0..=parts.len() {
        let bad = bad_parts(original, parts);
        if bad.is_empty() {
            return;
        }
        for at in bad {
            if let Some(part) = parts.get_mut(at) {
                let rule = part.result.rule.clone();
                let notice = if part.essential { "acpi.ownResultWrong" } else { "acpi.optionalLeftOut" };
                *part = Part::failed(TABLES_RULE, part.essential, "acpi.reason.ownCheckFailed", notice);
                part.result.rule = rule;
            }
        }
    }
}

/// Puts the parts together. A blocked plan has no files that somebody could use.
fn finish(parts: Vec<Part>, hints: AcpiHints) -> AcpiPlan {
    let renames = in_order(&parts);
    let for_opencore = renames.iter().filter(|(_, rename)| !is_for_moved(rename));
    let patches = for_opencore.map(|(_, rename)| rename.patch.clone()).collect();
    let mut plan = AcpiPlan { patches, quirks: AcpiQuirks::default(), hints, ..AcpiPlan::default() };
    for part in parts {
        // OpenCore does not change the tables that it adds.
        let after = part.table.as_ref().filter(|_| has_moved(&part)).and_then(|table| Table::read(&table.bytes));
        let after = after.map(|table| Bytes(settled(&table, &renames).0.bytes));
        plan.tables.extend(part.table.map(|table| GeneratedTable { bytes: after.unwrap_or(table.bytes.clone()), ..table }));
        plan.deletes.extend(part.deletes);
        plan.results.push(part.result);
    }
    if plan.is_blocked() {
        plan.tables.clear();
        plan.deletes.clear();
        plan.patches.clear();
        plan.hints.rhub_disabled = false;
        plan.hints.pretend_network = false;
        plan.hints.can_hide_hub = false;
        plan.hints.can_stay_asleep = false;
        plan.hints.switched_off.clear();
        plan.hints.powered_off.clear();
    }
    plan
}

/// R0.2 and R0.4.
fn source(input: &AcpiInput, bad_checksums: bool) -> Part {
    let same_pc = match input.source {
        TableSource::LivePc => Tri::Yes,
        TableSource::ImportedFolder { same_pc } => same_pc,
    };
    match same_pc {
        Tri::No => Part::failed(TABLES_RULE, true, "acpi.reason.otherComputer", "acpi.otherComputer"),
        Tri::Unknown => Part::failed(TABLES_RULE, false, "acpi.reason.computerNotCompared", "acpi.checkComputer"),
        // Some firmware ships like that, and OpenCore repairs the sum.
        Tri::Yes if bad_checksums => {
            Part::failed(TABLES_RULE, false, "acpi.reason.checksum", "acpi.tablesUnusual")
        }
        Tri::Yes => Part::not_needed(TABLES_RULE, "acpi.reason.tablesRead"),
    }
}

/// R0.5 and 00 B09. Patching patched tables again gives wrong results.
fn start(input: &AcpiInput, ns: &Namespace) -> Part {
    match patched(ns, input.profile.started_through_opencore) {
        Tri::Yes => Part::failed(START_RULE, true, "acpi.reason.alreadyPatched", "acpi.alreadyPatched"),
        Tri::Unknown if !input.direct_start_confirmed => {
            Part::failed(START_RULE, true, "acpi.reason.startNotKnown", "acpi.confirmDirectStart")
        }
        Tri::Unknown => {
            Part::not_needed(START_RULE, "acpi.reason.startConfirmedByUser").evidence(Evidence::Uncertain)
        }
        Tri::No => Part::not_needed(START_RULE, "acpi.reason.startedDirectly"),
    }
}

/// Why no tables of this PC could give a plan. `None` if it depends on the tables. So a PC can
/// be told before anybody reads them.
pub fn refused_without_tables(profile: &HardwareProfile) -> Option<AcpiResult> {
    Some(platform(profile).result).filter(|result| result.outcome == AcpiOutcome::Blocked)
}

/// Processors that we know nothing about.
fn platform(profile: &HardwareProfile) -> Part {
    let (generation, cpu) = (profile.cpu.generation(), &profile.cpu);
    let vendor = match generation.vendor() {
        CpuVendor::Other => cpu.vendor.or_unknown(),
        vendor => vendor,
    };
    let unknown = vendor == CpuVendor::Other || (vendor == CpuVendor::Intel && generation == CpuGeneration::Unknown);
    if unknown {
        return Part::failed(PLATFORM_RULE, true, "acpi.reason.processorNotKnown", "acpi.processorNotKnown");
    }
    Part::not_needed(PLATFORM_RULE, "acpi.reason.platformCovered")
}

/// A table that does nothing, for a PC that needs no other. By its maker we recognise
/// later that Windows was started through our menu (00, B09).
fn mark(pc: &Pc) -> Part {
    if !pc.is_free(&crate::aml::Path(vec![*MARK])) {
        return Part::failed(MARK_RULE, true, "acpi.reason.nameNotCertain", "acpi.ownResultWrong");
    }
    let part = Part::made(MARK_RULE, "acpi.reason.markAdded", Evidence::Uncertain).essential(true);
    part.table(pc, "HACKBOOK", "HACKBOOK", 0, "Mark of the app, without any effect", name(*MARK, int(1)))
}
