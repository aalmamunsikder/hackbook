//! `Booter`: how OpenCore prepares memory for Apple's loader (05, 3.6).

use hackbook_types::{Evidence, GpuRole, Message, Tri};

use crate::draft::{why, Draft, Why};
use crate::pc::Pc;
use crate::schema::MmioEntry;
use crate::tables::{BooterRow, Maker, Shape, Tables};
use crate::{ConfigError, ConfigInput};

/// The first row that fits, and whether a missing fact could have changed the choice.
fn find_row<'t>(pc: &Pc, tables: &'t Tables) -> Option<(&'t BooterRow, bool)> {
    let mut unsure = false;
    let fits = |row: &&BooterRow| row.classes.contains(&pc.class) || row.generations.contains(&pc.generation);
    for row in tables.booter.iter().filter(fits) {
        let shape = row.shapes.is_empty() || row.shapes.contains(&pc.shape);
        let name = pc.chipset.map(|chipset| chipset.name.as_str()).unwrap_or_default();
        let chipset = row.chipsets.is_empty() || row.chipsets.contains(name);
        let maker = match row.maker {
            Some(_) if pc.maker == Maker::Unknown => Tri::Unknown,
            wanted => wanted.is_none_or(|wanted| wanted == pc.maker).into(),
        };
        let new_core = if row.new_core { pc.new_core } else { Tri::Yes };
        match Tri::from(shape && chipset).and(maker).and(new_core) {
            Tri::Yes => return Some((row, unsure)),
            Tri::No => {}
            Tri::Unknown => unsure = true,
        }
    }
    None
}

pub(crate) fn apply(draft: &mut Draft, input: &ConfigInput, pc: &Pc, tables: &Tables) -> Result<(), ConfigError> {
    let (row, unsure) = find_row(pc, tables).ok_or(ConfigError::UnknownChipset)?;
    let mut limit = pc.class_evidence;
    if unsure || (pc.shape == Shape::Laptop && row.shapes.is_empty() && row.evidence("") != Evidence::Verified) {
        limit = Evidence::Uncertain;
    }
    if pc.class_evidence == Evidence::Uncertain {
        draft.notice(Message::warning("config.chipsetGuessed"));
    }
    let of = |setting: &str| Evidence::weakest([limit, row.evidence(setting)]);

    let quirks = &mut draft.config.Booter.Quirks;
    let old = row.enable_write_unprotector;
    quirks.DevirtualiseMmio = row.devirtualise_mmio;
    quirks.EnableWriteUnprotector = old;
    quirks.RebuildAppleMemoryMap = !old;
    quirks.SyncRuntimePermissions = !old;
    quirks.SetupVirtualMap = row.setup_virtual_map;
    quirks.ProtectUefiServices = row.protect_uefi_services;
    quirks.ProtectMemoryRegions = pc.maker == Maker::Google;
    for (setting, rule) in [
        ("DevirtualiseMmio", "05.BQ-02"),
        ("EnableWriteUnprotector", "05.BQ-04"),
        ("RebuildAppleMemoryMap", "05.BQ-05"),
        ("SetupVirtualMap", "05.BQ-08"),
        ("SyncRuntimePermissions", "05.BQ-09"),
        ("ProtectUefiServices", "05.BQ-10"),
    ] {
        draft.note(&format!("Booter/Quirks/{setting}"), why(rule, "config.memoryForChipset", of(setting)));
    }
    if pc.maker == Maker::Google {
        let why = why("05.BQ-11", "config.chromebook", Evidence::ReferenceOnly);
        draft.note("Booter/Quirks/ProtectMemoryRegions", why);
    }

    for mmio in &row.mmio {
        draft.config.Booter.MmioWhitelist.push(MmioEntry {
            Address: mmio.address,
            Comment: format!("MMIO 0x{:X}", mmio.address),
            Enabled: true,
        });
        draft.note("Booter/MmioWhitelist", Why::with_rule(&mmio.rule, "config.memoryException", mmio.evidence));
    }
    if row.mmio_from_log {
        draft.notice(Message::warning("config.memoryExceptionsMissing"));
    }
    resizable_bar(draft, input, pc);
    Ok(())
}

/// Apple's drivers only know small windows into graphics memory (05, BQ-12).
fn resizable_bar(draft: &mut Draft, input: &ConfigInput, pc: &Pc) {
    let used = pc.profile.discrete_gpus().filter(|gpu| input.plan.gpu.role(&gpu.key) != Some(GpuRole::Disabled));
    let large = used.fold(Tri::No, |found, gpu| found.or(gpu.large_bar.tri()));
    draft.config.Booter.Quirks.ResizeAppleGpuBars = if large.is_yes() { 0 } else { -1 };
    let evidence = if large.is_unknown() { Evidence::Uncertain } else { Evidence::Verified };
    draft.note("Booter/Quirks/ResizeAppleGpuBars", why("05.BQ-12", "config.resizableBar", evidence));
    if !large.is_no() {
        draft.notice(Message::info("config.turnOffResizableBar"));
    }
}
