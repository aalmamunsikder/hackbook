//! `Kernel` and `ACPI`: kexts, patches, processor and quirks (05, 3.7 to 3.9).

use hackbook_types::{
    AcpiPlan, Bytes, CpuCodename, CpuGeneration, CpuVendor, Evidence, KernelQuirk, KernelRange, KextPlan, MacRelease,
    Message, Need, SkuLine, Tri,
};

use crate::aquantia::NetworkPatchError;
use crate::draft::{why, Draft, Why};
use crate::needs::{loads, CLOCK_KEXT};
use crate::pc::Pc;
use crate::schema::{self, AcpiAdd, AcpiDelete, AcpiPatch, KernelAdd, KernelBlock};
use crate::tables::{Maker, Tables};
use crate::{ConfigError, ConfigInput};

/// The ACPI crate owns the content. We only write it down (00, 6.1).
pub(crate) fn acpi(draft: &mut Draft, plan: &AcpiPlan) {
    let acpi = &mut draft.config.ACPI;
    let waiting = plan.waiting.iter();
    let tables = plan.tables.iter().map(|table| (table, true)).chain(waiting.clone().map(|repair| (&repair.table, false)));
    acpi.Add = tables.map(|(table, on)| AcpiAdd {
        Comment: table.comment.clone(),
        Enabled: on,
        Path: table.file_name.to_string(),
    }).collect();
    acpi.Delete = plan.deletes.iter().map(|delete| AcpiDelete {
        All: delete.all,
        Comment: delete.comment.clone(),
        Enabled: true,
        OemTableId: delete.table.oem_table_id.into(),
        TableLength: delete.table.length.into(),
        TableSignature: delete.table.signature.into(),
    }).collect();
    let patches = plan.patches.iter().map(|patch| (patch, true)).chain(waiting.flat_map(|repair| &repair.patches).map(|patch| (patch, false)));
    acpi.Patch = patches.map(|(patch, on)| AcpiPatch {
        Base: patch.base.as_ref().map(ToString::to_string).unwrap_or_default(),
        BaseSkip: patch.base_skip.into(),
        Comment: patch.comment.clone(),
        Count: patch.count.into(),
        Enabled: on,
        Find: patch.find.clone(),
        Limit: patch.limit.into(),
        Mask: patch.mask.clone(),
        OemTableId: patch.table.oem_table_id.into(),
        Replace: patch.replace.clone(),
        ReplaceMask: patch.replace_mask.clone(),
        Skip: patch.skip.into(),
        TableLength: patch.table.length.into(),
        TableSignature: patch.table.signature.into(),
    }).collect();
    let quirks = plan.quirks;
    acpi.Quirks = schema::AcpiQuirks {
        FadtEnableReset: quirks.fadt_enable_reset,
        NormalizeHeaders: quirks.normalize_headers,
        RebaseRegions: quirks.rebase_regions,
        ResetHwSig: quirks.reset_hw_sig,
        ResetLogoStatus: quirks.reset_logo_status,
        SyncTableIds: quirks.sync_table_ids,
    };
    // The plan has the reasons for every rule. The build can still be explained from there.
    let evidence = plan.results.iter().map(|result| result.evidence).min().unwrap_or(Evidence::Verified);
    if *acpi != schema::Acpi::default() {
        draft.note("ACPI", why("06", "config.fromAcpiPlan", evidence));
    }
}

fn limits(range: &KernelRange) -> (String, String) {
    let text = |limit: Option<hackbook_types::DarwinVersion>| limit.map(|v| v.to_string()).unwrap_or_default();
    (text(range.min), text(range.max))
}

pub(crate) fn kexts(draft: &mut Draft, plan: &KextPlan) {
    for kext in &plan.ordered {
        let (min, max) = limits(&kext.kernel);
        draft.config.Kernel.Add.push(KernelAdd {
            Arch: "Any".to_owned(),
            BundlePath: kext.bundle_path.to_string(),
            Comment: String::new(),
            Enabled: true,
            ExecutablePath: kext.executable_path.as_ref().map(ToString::to_string).unwrap_or_default(),
            MaxKernel: max,
            MinKernel: min,
            PlistPath: kext.plist_path.to_string(),
        });
    }
    if let Some(evidence) = plan.ordered.iter().map(|kext| kext.evidence).min() {
        draft.note("Kernel/Add", why("04", "config.fromKextPlan", evidence));
    }
}

pub(crate) fn block(
    draft: &mut Draft,
    identifier: &str,
    kernel: &KernelRange,
    strategy: hackbook_types::BlockStrategy,
    why: Why,
) {
    let (min, max) = limits(kernel);
    let entry = KernelBlock {
        Arch: "Any".to_owned(),
        Comment: format!("Block {identifier}"),
        Enabled: true,
        Identifier: identifier.to_owned(),
        MaxKernel: max,
        MinKernel: min,
        Strategy: match strategy {
            hackbook_types::BlockStrategy::Disable => schema::BlockStrategy::Disable,
            hackbook_types::BlockStrategy::Exclude => schema::BlockStrategy::Exclude,
        },
    };
    if !draft.config.Kernel.Block.contains(&entry) {
        draft.config.Kernel.Block.push(entry);
    }
    draft.note("Kernel/Block", why);
}

/// An entry for `Kernel/Block` that is right only after something was installed in macOS. `comment` is how the
/// helper on the stick finds it.
pub(crate) fn block_later(draft: &mut Draft, identifier: &str, kernel: &KernelRange, ready: bool, comment: &str, why: Why) {
    let (min, max) = limits(kernel);
    draft.config.Kernel.Block.push(KernelBlock {
        Arch: "Any".to_owned(),
        Comment: comment.to_owned(),
        Enabled: ready,
        Identifier: identifier.to_owned(),
        MaxKernel: max,
        MinKernel: min,
        Strategy: schema::BlockStrategy::Exclude,
    });
    draft.note("Kernel/Block", why);
}

/// Which processor macOS gets to see, if it does not know the real one (05, 3.7).
fn pretended_cpu(pc: &Pc, release: MacRelease) -> Result<Option<([u8; 4], Why)>, ConfigError> {
    use CpuCodename as C;
    use CpuGeneration as G;
    use Evidence::{ReferenceOnly, Uncertain, Verified};
    const REASON: &str = "config.processorPosesAsKnownOne";
    /// Comet Lake S, the last desktop processor that Apple used.
    const COMET_LAKE_S: [u8; 4] = [0x55, 0x06, 0x0a, 0x00];
    /// Coffee Lake, for macOS versions that are older than Comet Lake.
    const COFFEE_LAKE: [u8; 4] = [0xeb, 0x06, 0x08, 0x00];
    let row = |bytes, rule, evidence| Ok(Some((bytes, why(rule, REASON, evidence))));

    if release <= MacRelease::Mojave {
        // These versions would not know the processors below either, and could stop at once.
        match pc.generation {
            G::CometLake => return row(COFFEE_LAKE, "05.CE-09", ReferenceOnly),
            // No source names an id for these. That the same one fits is our conclusion. For Ice
            // Lake, Dortania's guide starts with Catalina. For Cannon Lake we found nothing.
            G::CannonLake | G::IceLake | G::TigerLake | G::RocketLake | G::Lakefield | G::AlderLake | G::RaptorLake
            | G::MeteorLake | G::LunarLake | G::ArrowLake | G::PantherLake => return row(COFFEE_LAKE, "05.CE-09", Uncertain),
            _ => {}
        }
    }
    match pc.codename {
        C::HaswellE | C::HaswellEp | C::HaswellEx => return row([0xc3, 0x06, 0x03, 0x00], "05.CE-02", Verified),
        C::BroadwellE | C::BroadwellD => return row([0xd4, 0x06, 0x03, 0x00], "05.CE-03", Verified),
        C::CometLakeU => {
            // Two chips have this name. macOS knows only one, and only CPUID tells which it is.
            match pc.profile.cpu.signature {
                Some(signature) if signature.model == 0xa6 => return row([0xec, 0x06, 0x08, 0x00], "05.CE-04", Verified),
                Some(_) => {}
                // A report of another program does not say it. On the chip that macOS knows, this is its own id.
                None => return row([0xec, 0x06, 0x08, 0x00], "05.CE-04", ReferenceOnly),
            }
        }
        _ => {}
    }
    match pc.generation {
        G::RocketLake | G::AlderLake => return row(COMET_LAKE_S, "05.CE-05", Verified),
        G::RaptorLake => return row(COMET_LAKE_S, "05.CE-06", ReferenceOnly),
        G::Lakefield | G::MeteorLake | G::LunarLake | G::ArrowLake => {
            return row(COMET_LAKE_S, "05.CE-07", ReferenceOnly);
        }
        // Newer than every source we have.
        G::PantherLake => return row(COMET_LAKE_S, "05.CE-07", Uncertain),
        G::TigerLake => return row([0xe5, 0x06, 0x07, 0x00], "05.CE-08", ReferenceOnly),
        _ => {}
    }
    if is_small_intel(pc) {
        return row([0xa9, 0x06, 0x03, 0x00], "05.CE-10", Uncertain);
    }
    Ok(None)
}

/// Pentium and Celeron with the design of Haswell or newer. macOS does not know them.
pub(crate) fn is_small_intel(pc: &Pc) -> bool {
    let small = pc.profile.cpu.sku.as_ref().is_some_and(|sku| sku.line == SkuLine::PentiumCeleron);
    small && !pc.is_amd() && !pc.is_intel_up_to(CpuGeneration::IvyBridge)
}

pub(crate) fn processor(draft: &mut Draft, input: &ConfigInput, pc: &Pc) -> Result<(), ConfigError> {
    use CpuGeneration as G;
    let pretended = pretended_cpu(pc, input.plan.target.release)?;
    let emulate = &mut draft.config.Kernel.Emulate;
    // Asks the processor and not the rule of its id: some of them get the id of another rule.
    let small = is_small_intel(pc);
    emulate.DummyPowerManagement = pc.is_amd() || small;
    if let Some((bytes, reason)) = pretended {
        if reason.evidence == Evidence::Uncertain {
            let release = input.plan.target.release;
            draft.notices.push(Message::warning("config.processorNotProven").with("macos", release));
        }
        let padded = |start: [u8; 4]| start.into_iter().chain([0; 12]).collect::<Vec<u8>>();
        emulate.Cpuid1Data = Bytes(padded(bytes));
        emulate.Cpuid1Mask = Bytes(padded([0xff; 4]));
        draft.note("Kernel/Emulate/Cpuid1Data", reason.clone());
        draft.note("Kernel/Emulate/Cpuid1Mask", reason);
    }
    if pc.is_amd() || small {
        let evidence = if small { Evidence::ReferenceOnly } else { Evidence::Verified };
        draft.note("Kernel/Emulate/DummyPowerManagement", why("05.3.7", "config.noApplePowerManagement", evidence));
    }

    let quirks = &mut draft.config.Kernel.Quirks;
    let mut notes = Vec::new();
    let mut on = |setting: &mut bool, name: &'static str, why: Why| {
        *setting = true;
        notes.push((name, why));
    };
    let locked = "config.lockedProcessorSetting";
    if pc.generation == G::Penryn {
        // It has no such lock (Dortania, page about Penryn).
    } else if pc.is_intel_up_to(G::IvyBridge) {
        on(&mut quirks.AppleCpuPmCfgLock, "AppleCpuPmCfgLock", why("05.KQ-01", locked, Evidence::Verified));
    } else if !pc.is_amd() && input.settings.cfg_lock_off != Tri::Yes {
        on(&mut quirks.AppleXcpmCfgLock, "AppleXcpmCfgLock", why("05.KQ-02", locked, Evidence::Verified));
    }
    if pc.codename.is_hedt() && matches!(pc.generation, G::Haswell | G::Broadwell) {
        let why = why("05.KQ-03", "config.workstationProcessor", Evidence::Verified);
        on(&mut quirks.AppleXcpmExtraMsrs, "AppleXcpmExtraMsrs", why);
    }
    // OpenCore's manual names the server processors of this time, but Dortania does without it on X299.
    let server = pc.chipset.is_some_and(|chipset| chipset.name.starts_with("C62") || chipset.name == "Lewisburg");
    if server && pc.codename.is_hedt() && matches!(pc.generation, G::Skylake | G::CascadeLake) {
        let why = why("05.KQ-03", "config.workstationProcessor", Evidence::ReferenceOnly);
        on(&mut quirks.AppleXcpmExtraMsrs, "AppleXcpmExtraMsrs", why);
    }
    if !pc.is_amd() {
        let why = why("05.KQ-06", "config.deviceIsolation", Evidence::Verified);
        on(&mut quirks.DisableIoMapper, "DisableIoMapper", why);
    }
    let cpu_info = |evidence| why("05.KQ-12", "config.tellMacProcessorSpeed", evidence);
    match pc.generation {
        _ if pc.is_amd() => {
            on(&mut quirks.ProvideCurrentCpuInfo, "ProvideCurrentCpuInfo", cpu_info(Evidence::Verified));
        }
        G::AlderLake => on(&mut quirks.ProvideCurrentCpuInfo, "ProvideCurrentCpuInfo", cpu_info(Evidence::Verified)),
        // Of four configs that people published for Arrow Lake, three have it on. One of those PCs hangs without it.
        G::RaptorLake | G::ArrowLake => {
            on(&mut quirks.ProvideCurrentCpuInfo, "ProvideCurrentCpuInfo", cpu_info(Evidence::ReferenceOnly));
        }
        // They also have two kinds of core. Nobody we read says more.
        G::Lakefield | G::MeteorLake | G::LunarLake | G::PantherLake => {
            on(&mut quirks.ProvideCurrentCpuInfo, "ProvideCurrentCpuInfo", cpu_info(Evidence::Uncertain));
        }
        _ => {}
    }
    if matches!(pc.maker, Maker::Asus | Maker::Hp) {
        let why = why("05.KQ-08", "config.keepBiosSettings", Evidence::ReferenceOnly);
        on(&mut quirks.DisableRtcChecksum, "DisableRtcChecksum", why);
    }
    if pc.maker == Maker::Hp {
        let why = why("05.KQ-09", "config.hpFirmware", Evidence::Verified);
        on(&mut quirks.LapicKernelPanic, "LapicKernelPanic", why);
    }
    for (name, why) in notes {
        draft.note(&format!("Kernel/Quirks/{name}"), why);
    }
    Ok(())
}

/// A kernel quirk that a kext asked for.
pub(crate) fn quirk(draft: &mut Draft, quirk: KernelQuirk, reason: Why) {
    let quirks = &mut draft.config.Kernel.Quirks;
    match quirk {
        // Already on for everybody (05, KQ-07).
        KernelQuirk::DisableLinkeditJettison => quirks.DisableLinkeditJettison = true,
        KernelQuirk::ForceAquantiaEthernet => {
            quirks.ForceAquantiaEthernet = true;
            draft.note("Kernel/Quirks/ForceAquantiaEthernet", reason);
            // OpenCore's manual: this quirk needs VT-d on and `DisableIoMapper` off (05, KQ-10).
            if draft.config.Kernel.Quirks.DisableIoMapper {
                draft.config.Kernel.Quirks.DisableIoMapper = false;
                draft.notes.retain(|note| note.path.last().is_none_or(|name| name != "DisableIoMapper"));
            }
            draft.notice(Message::warning("config.networkNeedsVtd"));
        }
    }
}

/// Apple's own driver takes these chips in a PC only with this setting, from macOS 10.15.4 on.
pub(crate) fn aquantia(draft: &mut Draft, input: &ConfigInput, pc: &Pc) -> Result<(), ConfigError> {
    let reason = || why("05.KQ-10", "config.askedByNetwork", Evidence::ReferenceOnly);
    if input.plan.needs.contains(&Need::NetworkPatches) {
        let patches = input.network_patches.ok_or(NetworkPatchError::Missing)?;
        draft.config.Kernel.Patch.extend_from_slice(patches.patches());
        draft.config.Kernel.Quirks.ForceAquantiaEthernet = true;
        draft.note("Kernel/Quirks/ForceAquantiaEthernet", reason());
        draft.note("Kernel/Patch", why("05.KP-09", "config.networkPatches", Evidence::ReferenceOnly));
        return Ok(());
    }
    let inside = |id: hackbook_types::HwId| id.pci().is_some_and(|id| input.data.pci_in(hackbook_data::PciGroup::EthernetAquantia, id));
    let off = |key: &hackbook_types::DeviceKey| input.plan.disable.iter().any(|request| request.device == *key);
    let there = input.profile.network.iter().any(|device| device.id.is_some_and(inside) && !off(&device.key));
    // The patches are for newer versions. These want VT-d, which only Intel has.
    if there && !pc.is_amd() && input.plan.target.release >= MacRelease::Catalina {
        quirk(draft, KernelQuirk::ForceAquantiaEthernet, reason());
    }
    Ok(())
}

/// An entry of `Kernel/Patch` for a kext that we add.
pub(crate) fn patch(draft: &mut Draft, comment: &str, identifier: &str, bytes: (&Bytes, &Bytes), kernel: &KernelRange, why: Why) {
    let (min, max) = limits(kernel);
    draft.config.Kernel.Patch.push(schema::KernelPatch {
        Arch: "Any".to_owned(),
        Comment: comment.to_owned(),
        Count: 1,
        Enabled: true,
        Find: bytes.0.clone(),
        Identifier: identifier.to_owned(),
        MaxKernel: max,
        MinKernel: min,
        Replace: bytes.1.clone(),
        ..schema::KernelPatch::default()
    });
    draft.note("Kernel/Patch", why);
}

/// The real cores of one processor. The patches need the exact number (05, KP-02).
pub(crate) fn cores_per_package(pc: &Pc) -> Result<u16, ConfigError> {
    let missing = ConfigError::MissingFact { fact: "number of processor cores" };
    let cores = pc.physical_cores().ok_or(missing.clone())?;
    let packages = pc.profile.cpu.topology.packages.value().copied().unwrap_or(1);
    if packages == 0 || cores % packages != 0 { Err(missing) } else { Ok(cores / packages) }
}

/// OpCore Simplify adds these beside ForgedInvariant on Intel: until the kext has loaded, the clocks still run apart.
pub(crate) fn clock_patches(draft: &mut Draft, input: &ConfigInput, pc: &Pc) -> Result<(), ConfigError> {
    // Without the kext, nothing would bring the clocks together later.
    let kext = loads(input.kexts, CLOCK_KEXT, &input.plan.target);
    if pc.is_amd() || !kext || !input.plan.needs.contains(&Need::ClockPatches) {
        return Ok(());
    }
    let patches = input.amd_patches.ok_or(ConfigError::AmdPatchesMissing)?;
    draft.config.Kernel.Patch.extend(patches.for_old_intel());
    draft.note("Kernel/Patch", why("05.KP-13", "config.clockPatches", Evidence::ReferenceOnly));
    Ok(())
}

/// The comment of the patches below. A variant finds them by it.
pub(crate) const THREADS: &str = "Threads in a package as the processor counts them, not 128";

/// `ProvideCurrentCpuInfo` of OpenCore 1.0.8 tells macOS that a processor with two kinds of core has 128 threads
/// in a package. macOS divides the number that the processor itself gives by this one, and a smaller number,
/// as many laptops have it, makes zero and stops the start. OpenCore wrote the right number in December 2026,
/// after 1.0.8 (its commit 8087e27d). It carries out our patches after its own, so these turn its 128
/// into the same bytes that the newer OpenCore writes. In a newer one, they find nothing.
pub(crate) fn thread_numbers(draft: &mut Draft, pc: &Pc) {
    let topology = &pc.profile.cpu.topology;
    // The same question that OpenCore asks. What nobody counted may be such a processor.
    let two_kinds = match (topology.logical_processors, pc.physical_cores()) {
        (Some(threads), Some(cores)) => threads % cores != 0,
        _ => topology.efficiency_cores != Some(0) && has_two_kinds(pc.generation),
    };
    if pc.is_amd() || !two_kinds || !draft.config.Kernel.Quirks.ProvideCurrentCpuInfo {
        return;
    }
    let reason = || why("05.KQ-16", "config.threadNumbers", Evidence::ReferenceOnly);
    let number = match topology.thread_numbers {
        // Then OpenCore 1.0.8 is right.
        Some(128) => return,
        Some(number) if topology.logical_processors.is_none_or(|threads| threads <= u16::from(number)) => number,
        // The newer OpenCore changes nothing on such a processor.
        Some(_) => {
            draft.config.Kernel.Quirks.ProvideCurrentCpuInfo = false;
            draft.notes.retain(|note| note.path.last().is_none_or(|name| name != "ProvideCurrentCpuInfo"));
            return;
        }
        None => {
            draft.notice(Message::warning("config.threadNumbersUnknown"));
            return;
        }
    };
    // `mov eax, 128` or `mov edx, 128`, and from macOS 12 to 13.2 `mov al, 128` or `mov dl, 128`. The ranges are
    // those of the AMD patches for the same place. The first bytes also stand elsewhere in the kernel, so
    // the search starts at the function and ends soon after: in macOS 15.4, the place is 8181 bytes behind it.
    let long: (&[u8], &[u8], usize) = (&[0xb8, 0x80, 0, 0, 0, 0x89], &[0xfd, 0xff, 0xff, 0xff, 0xff, 0xff], 1);
    let short: (&[u8], &[u8], usize) =
        (&[0xc1, 0xe8, 0x1a, 0x90, 0xb0, 0x80, 0x89], &[0xff, 0xfd, 0xff, 0xff, 0xfd, 0xff, 0xff], 5);
    for ((find, mask, at), min, max) in [(long, "18.0.0", "20.99.99"), (short, "21.0.0", "22.3.99"), (long, "22.4.0", "")] {
        let only = |byte: u8| Bytes((0..find.len()).map(|place| if place == at { byte } else { 0 }).collect());
        draft.config.Kernel.Patch.push(schema::KernelPatch {
            Arch: "x86_64".to_owned(),
            Base: "_cpuid_set_info".to_owned(),
            Comment: THREADS.to_owned(),
            Count: 1,
            Enabled: true,
            Find: Bytes(find.to_vec()),
            Identifier: "kernel".to_owned(),
            Limit: 0x4000,
            Mask: Bytes(mask.to_vec()),
            MaxKernel: max.to_owned(),
            MinKernel: min.to_owned(),
            Replace: only(number),
            ReplaceMask: only(0xff),
            ..schema::KernelPatch::default()
        });
    }
    draft.note("Kernel/Patch", reason());
}

fn has_two_kinds(generation: CpuGeneration) -> bool {
    use CpuGeneration as G;
    matches!(generation, G::Lakefield | G::AlderLake | G::RaptorLake | G::MeteorLake | G::LunarLake | G::ArrowLake | G::PantherLake)
}

pub(crate) fn amd_patches(draft: &mut Draft, input: &ConfigInput, pc: &Pc, tables: &Tables) -> Result<(), ConfigError> {
    if pc.vendor != CpuVendor::Amd {
        return Ok(());
    }
    use hackbook_types::ChipsetClass as C;
    let patches = input.amd_patches.ok_or(ConfigError::AmdPatchesMissing)?;
    let new = matches!(pc.class, C::Amd600 | C::Amd800 | C::AmdHedtModern)
        || matches!(pc.generation, CpuGeneration::Zen4 | CpuGeneration::Zen5);
    let usb4 = pc.profile.pci.iter().any(|function| tables.is_amd_usb4(function.id));
    let target = &input.plan.target;
    draft.config.Kernel.Patch = patches.for_pc(cores_per_package(pc)?, new || usb4, target)?;
    // The authors claim macOS 26, but nobody showed us a PC with it (05, KP-08).
    let evidence = if target.release == MacRelease::Tahoe { Evidence::Uncertain } else { Evidence::Verified };
    draft.note("Kernel/Patch", why("05.KP-01", "config.amdPatches", evidence));
    if new || usb4 {
        draft.note("Kernel/Patch", why("05.KP-07", "config.amdPluggablePorts", Evidence::ReferenceOnly));
    }
    Ok(())
}
