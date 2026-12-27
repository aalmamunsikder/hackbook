//! Everything that can go wrong on the way, and what the user is told.

use std::any::Any;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use hackbook_acpi::{RawTable, TableSource};
use hackbook_build::{BuildError, DriveKind, Host, Kind, RealHost};
use hackbook_compat::ResolveError;
use hackbook_config::amd::AmdPatchError;
use hackbook_config::ConfigError;
use hackbook_data::HardwareData;
use hackbook_fetch::{FetchError, SendError};
use hackbook_kexts::KextError;
use hackbook_types::*;

use super::firmware;
use super::world::*;
use crate::texts;
use crate::*;

/// What must be true for every error: the user gets words and a next step, "Details" has the
/// causes, and nothing private is in any of its forms.
fn check(error: &PrepareError, pc: &TestPc) -> UserError {
    let user = error.user_error();
    assert!(has_text(&user.message), "no text for {}", user.message.key);
    assert_eq!(user.data_state, DataState::NothingChanged);
    let identity = pc.select().map(|_| pc.identity());
    let details = error.details();
    assert!(!details.is_empty());
    for text in [format!("{error:?}"), format!("{user:?}"), details.join("\n")] {
        if let Ok(identity) = &identity {
            for secret in [identity.serial(), identity.board_serial(), identity.uuid()] {
                assert!(!text.contains(secret), "a private number in {text}");
            }
        }
        assert!(!text.contains("hackbook-prepare-"), "a path in {text}");
    }
    user
}

fn has_text(message: &Message) -> bool {
    let own = texts::fill(message).map(|text| [text.title, text.body, text.next]);
    let compat = hackbook_compat::texts::fill(message).map(|text| [text.title, text.body, text.next]);
    let smbios = hackbook_smbios::texts::fill(message).map(|text| [text.title, text.body, text.next]);
    let found: Vec<_> = [own, compat, smbios].into_iter().flatten().collect();
    // One text, with no gap left open.
    found.len() == 1 && found[0].iter().all(|part| !part.contains(['{', '}']) && !part.contains("? "))
        && !found[0][2].is_empty()
}

fn key_of(error: &PrepareError, pc: &TestPc) -> String {
    check(error, pc).message.key.to_string()
}

// --- what is not offered -----------------------------------------------------

#[test]
fn what_is_not_offered_can_be_planned_but_never_built() {
    for (name, mut pc) in TestPc::all() {
        let net = Net::new();
        // The real support list offers nothing yet.
        pc.data = HardwareData::bundled().unwrap();
        let prepared = pc.plan(&net).unwrap();
        assert!(!prepared.plan().offer.is_offered(), "{name}");
        let before = net.requests();
        let stopped = net.build(&prepared, &Run::quiet()).unwrap_err();
        let PrepareError::NotOffered { release, offer } = &stopped.error else { panic!("{name}: {stopped:?}") };
        assert_eq!((*release, offer), (MacRelease::Sonoma, &prepared.plan().offer));
        assert_eq!(key_of(&stopped.error, &pc), "prepare.notOffered");
        assert_eq!(net.requests(), before, "nothing is downloaded for it");
        assert!(net.target.is_empty() && net.is_tidy());
    }
}

/// Somebody has to make the first test.
#[test]
fn an_untested_macos_is_built_only_after_a_yes() {
    let (mut pc, net) = (TestPc::intel_desktop(), Net::new());
    pc.data = HardwareData::bundled().unwrap();
    pc.untested_accepted = true;
    let prepared = pc.plan(&net).unwrap();
    // The yes does not make it an offered one.
    for offer in [&prepared.plan().offer, &prepared.summary().resolved.offer] {
        assert!(matches!(offer, Offer::NotYet { .. }), "{offer:?}");
    }
    let result = net.build(&prepared, &Run::quiet()).unwrap();
    assert!(result.build.info.untested);
    let warning = result.notices.iter().find(|notice| notice.key.as_str() == "build.untested").unwrap();
    assert!(has_text(warning));

    // A clear no stays a no.
    let mut data = generous_data().clone();
    for row in &mut data.support.rows {
        row.offer = Offer::Never { reason: MessageKey::from_static("compat.offer.test") };
    }
    pc.data = Box::leak(Box::new(data));
    let prepared = pc.plan(&net).unwrap();
    let stopped = net.build(&prepared, &Run::quiet()).unwrap_err();
    assert!(matches!(&stopped.error, PrepareError::NotOffered { offer: Offer::Never { .. }, .. }), "{stopped:?}");
    assert_eq!(key_of(&stopped.error, &pc), "prepare.neverOffered");

    // The person learns the real reason if there are words for it.
    let offer = Offer::Never { reason: MessageKey::from_static("support.tahoeExperimental") };
    let error = PrepareError::NotOffered { release: MacRelease::Tahoe, offer }.user_error();
    assert_eq!((error.message.key.as_str(), error.message.severity), ("support.tahoeExperimental", Severity::Blocker));
}

// --- the ACPI tables ---------------------------------------------------------

/// A picture of the message is often all that we get.
#[test]
fn the_code_of_a_mistake_in_the_tables_has_its_place() {
    let blocked = |notice: Message| {
        let (rule, reason) = (RuleId::from_static("06.R3"), MessageKey::from_static("acpi.reason.scopeFault"));
        let result = AcpiResult { rule, outcome: AcpiOutcome::Blocked, reason, evidence: Evidence::ReferenceOnly, notice: Some(notice) };
        PrepareError::Acpi(vec![result]).user_error().code
    };
    let notice = Message::blocker("acpi.firmwareFault");
    assert_eq!(blocked(notice.clone()), "PR-ACPI");
    assert_eq!(blocked(notice.with("place", "\\_SB.PC00.XYZW")), "PR-ACPI, \\_SB.PC00.XYZW");
}

#[test]
fn without_tables_there_is_no_plan() {
    let (pc, net) = (TestPc::intel_desktop(), Net::new());
    let fetcher = net.fetcher();
    let plan = |tables: &dyn AcpiTables| pc.plan_with(&fetcher, tables, &Run::quiet()).unwrap_err();

    let error = plan(&NoTables);
    assert_eq!(error, PrepareError::PcTables(TablesError::NotRead));
    assert_eq!(key_of(&error, &pc), "prepare.tablesNotRead");
    // An empty list is not "nothing to do".
    let none = PcTables { tables: Vec::new(), source: TableSource::LivePc };
    let error = plan(&none);
    assert!(matches!(&error, PrepareError::Acpi(results) if !results.is_empty()), "{error:?}");
    assert_eq!(key_of(&error, &pc), "acpi.tablesNotRead");
    // Cut off.
    let mut cut = pc.tables.clone();
    cut.tables[0].0.truncate(60);
    assert_eq!(key_of(&plan(&cut), &pc), "acpi.tablesDamaged");
    // A dump of another PC.
    let source = TableSource::ImportedFolder { same_pc: Tri::No };
    assert_eq!(key_of(&plan(&PcTables { source, ..pc.tables.clone() }), &pc), "acpi.otherComputer");
}

#[test]
fn a_folder_with_a_copy_of_the_tables() {
    let folder = TestFolder::new();
    let read = |same_pc| TableFolder::imported(&folder.0, same_pc).read(&|| false);
    assert_eq!(read(Tri::Yes), Err(TablesError::Empty));
    assert_eq!(TableFolder::live(folder.0.join("no")).read(&|| false), Err(TablesError::NoFolder));

    let table = |signature, number: u8| firmware::table(signature, vec![0x08, b'T', b'E', b'S', b'0' + number, 0]);
    let put = |name: &str, bytes: &[u8]| fs::write(folder.0.join(name), bytes).unwrap();
    put("ssdt10.dat", &table(b"SSDT", 3));
    put("ssdt2.dat", &table(b"SSDT", 2));
    put("SSDT1", &table(b"SSDT", 1));
    put("DSDT.aml", &table(b"DSDT", 0));
    put("README", b"This is not a table.");
    put("report.json", b"{}");
    // The licence of Windows, with a number that must not get into the program.
    put("MSDM", &[&b"MSDM"[..], b"XXXXX-MADE-UP"].concat());
    fs::create_dir(folder.0.join("dynamic")).unwrap();
    fs::write(folder.0.join("dynamic/SSDT4"), table(b"SSDT", 4)).unwrap();
    let found = read(Tri::Unknown).unwrap();
    assert_eq!(found.source, TableSource::ImportedFolder { same_pc: Tri::Unknown });
    let expected = [(b"DSDT", 0), (b"SSDT", 1), (b"SSDT", 2), (b"SSDT", 3)];
    assert_eq!(found.tables, expected.map(|(name, number)| RawTable(table(name, number))));
    assert!(!format!("{:?}", TableFolder::live(&folder.0)).contains("hackbook"));

    assert_eq!(TableFolder::live(&folder.0).read(&|| true), Err(TablesError::Cancelled));
    let count = Cell::new(0);
    let later = || count.replace(count.get() + 1) == 2;
    assert_eq!(TableFolder::live(&folder.0).read(&later), Err(TablesError::Cancelled));

    put("DSDT.aml", &vec![0; (8 << 20) + 1]);
    assert_eq!(read(Tri::Yes), Err(TablesError::TooLarge));
}

/// The flag for the light sleep of Windows is in the FACP, which has no code. It must come through all the same, from the
/// folder of Linux and from a copy.
#[test]
fn the_table_with_the_flags_is_kept() {
    let folder = TestFolder::new();
    let mut flags = vec![0; 208];
    flags[78] = 1 << 5;
    fs::write(folder.0.join("FACP"), firmware::table(b"FACP", flags)).unwrap();
    for (sleep, expected) in [(b"_S0_", DeepSleep::NotFound), (b"_S3_", DeepSleep::LightPreferred)] {
        fs::write(folder.0.join("DSDT"), firmware::table(b"DSDT", [&[8][..], sleep, &[0]].concat())).unwrap();
        for tables in [TableFolder::live(&folder.0), TableFolder::imported(&folder.0, Tri::Yes)] {
            assert_eq!(hackbook_acpi::deep_sleep(&tables.read(&|| false).unwrap().tables), expected);
        }
    }
}

/// Files that have nothing to do with it do not stop anything, and a table is never missing
/// in silence.
#[test]
fn a_folder_with_other_files_in_it() {
    let pc = TestPc::intel_desktop();
    let folder = TestFolder::new();
    let read = || TableFolder::imported(&folder.0, Tri::Yes).read(&|| false);
    let put = |name: &str, bytes: &[u8]| fs::write(folder.0.join(name), bytes).unwrap();
    let table = |signature, number: u8| firmware::table(signature, vec![0x08, b'T', b'E', b'S', b'0' + number, 0]);
    put("DSDT.dat", &table(b"DSDT", 0));
    for (name, bytes) in [
        ("empty.bin", &b""[..]),
        ("photo.dat", b"\x89PNG and so on"),
        ("bios.bin", &[0xFF; 100]),
        ("large.bin", &vec![0x41; (8 << 20) + 9]),
        ("hpet.dat", b"HPET cut off"),
        ("TODO", b"buy milk"),
        ("notes.txt", b"DSDT"),
        ("DSDT.dsl", b"DefinitionBlock"),
    ] {
        put(name, bytes);
        assert_eq!(read().map(|found| found.tables.len()), Ok(1), "{name}");
    }

    // A whole table counts under any name, but only once.
    for name in ["SSDT1.old", "CpuPm", "table.txt"] {
        put(name, &table(b"SSDT", 1));
        assert_eq!(read().unwrap().tables, [(b"DSDT", 0), (b"SSDT", 1)].map(|(kind, number)| RawTable(table(kind, number))));
    }
    put("ssdt1.dat", &table(b"SSDT", 1));
    assert_eq!(read().unwrap().tables.len(), 2);
    for name in ["SSDT1.old", "CpuPm", "table.txt", "ssdt1.dat"] {
        fs::remove_file(folder.0.join(name)).unwrap();
    }

    let long = &table(b"SSDT", 1)[..40];
    for (name, bytes, shown) in [
        ("ssdt2.dat", &b""[..], "SSDT 2"),
        ("SSDT-10-Example.aml", b"not a table", "SSDT 10"),
        ("SSDT-somebody.aml", long, "SSDT"),
        ("APIC.bin", &[0; 50], "APIC"),
        // Only the content says what it is.
        ("somebody.bin", long, "SSDT"),
    ] {
        put(name, bytes);
        let error = PrepareError::from(read().unwrap_err());
        let user = check(&error, &pc);
        assert_eq!((user.message.key.as_str(), user.message.args["file"].as_str()), ("prepare.tableFileNamed", shown));
        assert!(!format!("{error:?} {user:?} {:?}", error.details()).contains("somebody"));
        fs::remove_file(folder.0.join(name)).unwrap();
    }
    // The live tables can be read again by a new scan, so there the plan says it.
    let folder = TestFolder::new();
    fs::write(folder.0.join("SSDT3"), b"SSDT").unwrap();
    assert_eq!(TableFolder::live(&folder.0).read(&|| false).unwrap().tables, [RawTable(b"SSDT".into())]);
    // They have the names that Linux gives them, so an odd one is nothing to look into.
    fs::write(folder.0.join("CpuPm"), table(b"SSDT", 1)).unwrap();
    assert_eq!(TableFolder::live(&folder.0).read(&|| false).unwrap().tables.len(), 1);
}

#[test]
fn tables_come_in_the_order_of_their_numbers() {
    let table = |number: u8| firmware::table(b"SSDT", vec![0x08, b'T', b'E', b'S', b'0' + number, 0]);
    let long = ["SSDT-9.dat", "SSDT-99999999999999999998.dat", "SSDT-99999999999999999999.dat", "SSDT-100000000000000000000.dat"];
    for names in [
        ["SSDT-1-X", "SSDT-2-X", "SSDT-10-X", "SSDT-10-Y"],
        ["SSDT", "SSDT1", "SSDT2", "SSDT10"],
        ["SSDT.dat", "ssdt1.dat", "SSDT2.dat", "ssdt10.dat"],
        ["SSDT-00-B.aml", "SSDT-01-A.aml", "SSDT-1-B.aml", "SSDT-02-A.aml"],
        long,
    ] {
        let folder = TestFolder::new();
        for (number, name) in (1..).zip(names) {
            fs::write(folder.0.join(name), table(number)).unwrap();
        }
        let found = TableFolder::imported(&folder.0, Tri::Yes).read(&|| false).unwrap().tables;
        assert_eq!(found, [1, 2, 3, 4].map(|number| RawTable(table(number))), "{names:?}");
    }
}

/// The drive of a Mac takes no names that are not UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn unreadable_files_and_strange_names_in_a_copy() {
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::PermissionsExt;
    let pc = TestPc::intel_desktop();
    let folder = TestFolder::new();
    let read = || TableFolder::imported(&folder.0, Tri::Yes).read(&|| false);
    fs::write(folder.0.join("DSDT"), firmware::table(b"DSDT", Vec::new())).unwrap();
    // Not UTF-8, but a table all the same.
    let strange = OsString::from_vec(b"SSDT-1-\xff.aml".to_vec());
    fs::write(folder.0.join(strange), firmware::table(b"SSDT", Vec::new())).unwrap();
    assert_eq!(read().unwrap().tables.len(), 2);

    let locked = |name: &str| {
        let file = folder.0.join(name);
        fs::write(&file, b"x").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0)).unwrap();
        fs::read(&file).is_err()
    };
    if !(locked("notes.txt") && locked("DSDT.dsl") && locked("README")) {
        return; // The tests run as an administrator.
    }
    assert_eq!(read().unwrap().tables.len(), 2);
    // A password does not help with a copy.
    locked("other.bin");
    assert_eq!(read(), Err(TablesError::BadFile(None)));
    assert_eq!(key_of(&TablesError::BadFile(None).into(), &pc), "prepare.tableFile");
    fs::remove_file(folder.0.join("other.bin")).unwrap();
    locked("SSDT2");
    assert_eq!(key_of(&read().unwrap_err().into(), &pc), "prepare.tableFileNamed");
}

#[cfg(unix)]
#[test]
fn tables_that_only_an_administrator_can_read() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let folder = TestFolder::new();
    let file = folder.0.join("DSDT");
    fs::write(&file, &TestPc::intel_desktop().tables.tables[0].0).unwrap();
    // A link is left out, wherever it leads.
    symlink("/dev/zero", folder.0.join("SSDT1")).unwrap();
    assert_eq!(TableFolder::live(&folder.0).read(&|| false).unwrap().tables.len(), 1);
    fs::set_permissions(&file, fs::Permissions::from_mode(0)).unwrap();
    if fs::read(&file).is_ok() {
        return; // The tests run as an administrator.
    }
    let (pc, net) = (TestPc::intel_desktop(), Net::new());
    let error = pc.plan_with(&net.fetcher(), &TableFolder::live(&folder.0), &Run::quiet()).unwrap_err();
    assert_eq!(error, PrepareError::PcTables(TablesError::NeedsRights));
    assert_eq!(key_of(&error, &pc), "prepare.tablesNeedRights");
}

// --- stopping ----------------------------------------------------------------

/// A run that stops itself at the first event that fits.
fn stops_at(fits: impl Fn(&StepEvent) -> bool + Send + Sync + 'static) -> (Run, Arc<AtomicBool>) {
    let stop: Arc<OnceLock<Stop>> = Arc::default();
    let (own, hit) = (Arc::clone(&stop), Arc::new(AtomicBool::new(false)));
    let seen = Arc::clone(&hit);
    let run = Run::new("test", move |event| {
        if fits(event) {
            seen.store(true, Ordering::Relaxed);
            own.get().unwrap().stop();
        }
    });
    stop.set(run.stopper()).unwrap();
    (run, hit)
}

#[test]
fn every_step_can_be_stopped() {
    let pc = TestPc::amd_desktop();
    for step in Step::ALL {
        for at in [StepState::Running, StepState::Done] {
            let net = Net::new();
            let (run, hit) = stops_at(move |event| event.step == step && event.state == at);
            let result = pc.plan_as(&net, &run).map_err(Stopped::from).and_then(|plan| net.build(&plan, &run));
            assert!(hit.load(Ordering::Relaxed), "{step:?} {at:?}");
            // The folder gets its name right after the last check, and that is not broken off.
            if step == Step::BuildFinish || (step, at) == (Step::BuildCheck, StepState::Done) {
                result.unwrap_or_else(|stopped| panic!("{step:?} {at:?}: {stopped:?}"));
                continue;
            }
            let Err(stopped) = result else { panic!("{step:?} {at:?} was not stopped") };
            assert_eq!(stopped.error, PrepareError::Cancelled, "{step:?} {at:?}");
            assert_eq!(key_of(&stopped.error, &pc), "prepare.cancelled");
            assert!(net.target.is_empty() && net.is_tidy(), "{step:?} {at:?}");
        }
    }
}

#[test]
fn stopping_works_inside_the_long_steps() {
    let pc = TestPc::intel_desktop();
    for step in [Step::Download, Step::Unpack] {
        let net = Net::new();
        let prepared = pc.plan(&net).unwrap();
        let (run, hit) = stops_at(move |event| event.step == step && event.item.is_some());
        let stopped = net.build(&prepared, &run).unwrap_err();
        assert!(hit.load(Ordering::Relaxed), "{step:?}");
        assert_eq!(stopped.error, PrepareError::Cancelled, "{step:?}");
        assert!(net.target.is_empty() && net.is_tidy(), "{step:?}");
        // Not all downloads were asked for.
        assert!(step != Step::Download || net.requests() < prepared.components().len());
        // A new try works.
        net.build(&prepared, &Run::quiet()).unwrap();
    }
    // While the tables are being read.
    struct Slow(Stop);
    impl AcpiTables for Slow {
        fn read(&self, stopped: &dyn Fn() -> bool) -> Result<PcTables, TablesError> {
            assert!(!stopped());
            self.0.stop();
            if stopped() { Err(TablesError::Cancelled) } else { panic!("the stop did not arrive") }
        }
    }
    let (net, run) = (Net::new(), Run::quiet());
    let error = pc.plan_with(&net.fetcher(), &Slow(run.stopper()), &run).unwrap_err();
    assert_eq!(error, PrepareError::Cancelled);
}

#[test]
fn a_stopped_run_sends_the_end_of_its_step() {
    let (run, events) = watched();
    run.stopper().stop();
    let pc = TestPc::intel_desktop();
    assert_eq!(pc.plan_as(&Net::new(), &run).unwrap_err(), PrepareError::Cancelled);
    let events = events.lock().unwrap();
    let states: Vec<_> = events.iter().map(|event| (event.step, event.state)).collect();
    assert_eq!(states, [(Step::Choices, StepState::Running), (Step::Choices, StepState::Cancelled)]);
}

// --- downloads ---------------------------------------------------------------

#[test]
fn failed_downloads_keep_their_cause() {
    let pc = TestPc::intel_desktop();
    let mut net = Net::new();
    let prepared = pc.plan(&net).unwrap();
    net.server.files.retain(|url, _| !url.ends_with("/lilu"));
    let stopped = net.build(&prepared, &Run::quiet()).unwrap_err();
    let PrepareError::Download(failure) = &stopped.error else { panic!("{stopped:?}") };
    assert_eq!((failure.name.as_deref(), &failure.error), (Some("lilu"), &FetchError::Gone));
    assert_eq!(key_of(&stopped.error, &pc), "fetch.gone");
    assert_eq!(stopped.error.details(), ["a download failed", "the file is not at any of its addresses"]);
    assert!(net.target.is_empty() && net.is_tidy());

    // Another file at the same address.
    let mut net = Net::new();
    for (_, bytes) in net.server.files.iter_mut().filter(|(url, _)| url.ends_with("/lilu")) {
        bytes[40] ^= 1;
    }
    let stopped = net.build(&prepared, &Run::quiet()).unwrap_err();
    assert_eq!(key_of(&stopped.error, &pc), "fetch.wrongHash");
    assert!(net.target.is_empty());

    let mut net = Net::new();
    net.server.on_request = Box::new(|_| Err(SendError::Tls));
    assert_eq!(key_of(&net.build(&prepared, &Run::quiet()).unwrap_err().error, &pc), "fetch.tls");
}

#[test]
fn a_file_that_the_catalogue_does_not_have() {
    let pc = TestPc::intel_desktop();
    let without = |id: &'static str| {
        Net::with(move |json| json["components"].as_array_mut().unwrap().retain(|item| item["id"] != id))
    };
    let error = pc.plan(&without("hfsplus")).unwrap_err();
    let target = path("EFI/OC/Drivers/HfsPlus.efi");
    assert_eq!(error, PrepareError::MissingFile { path: target.clone(), cause: MissingCause::NotInCatalogue });
    let user = check(&error, &pc);
    assert_eq!(user.message.key.as_str(), "prepare.installerDriver");
    assert_eq!(error.details().last().unwrap(), "no download in the catalogue has it");
    // Two downloads have it: we do not pick one.
    let twice = Net::with(|json| {
        for item in json["components"].as_array_mut().unwrap() {
            if item["id"] == "hfspluslegacy" {
                item["payload"]["output"] = "HfsPlus.efi".into();
            }
        }
    });
    let cause = MissingCause::Ambiguous("hfsplus, hfspluslegacy".into());
    assert_eq!(pc.plan(&twice).unwrap_err(), PrepareError::MissingFile { path: target, cause });
    // OpenCore's own files never come from somebody else.
    let fake = Net::with(|json| {
        for item in json["components"].as_array_mut().unwrap() {
            if crate::catalogue::is_opencore(&item["id"].as_str().unwrap().parse().unwrap()) {
                let rules = item["payload"]["extract"].as_array_mut().unwrap();
                rules.retain(|rule| rule["output"] != "OpenCore.efi");
            }
            if item["id"] == "hfspluslegacy" {
                item["payload"]["output"] = "OpenCore.efi".into();
            }
        }
    });
    let cause = MissingCause::NotInCatalogue;
    let target = path("EFI/OC/OpenCore.efi");
    assert_eq!(pc.plan(&fake).unwrap_err(), PrepareError::MissingFile { path: target, cause });

    let error = pc.plan(&without("whatevergreen")).unwrap_err();
    assert!(matches!(&error, PrepareError::Kexts(KextError::NotYet { .. })), "{error:?}");
    assert_eq!(key_of(&error, &pc), "kexts.missing.graphics");
}

/// The app has only an empty list today. That is one clear error, not a missing kext.
#[test]
fn the_empty_catalogue_of_today() {
    let mut net = Net::new();
    net.catalogue = hackbook_fetch::Catalogue::built_in().unwrap();
    for (_, pc) in TestPc::all() {
        assert_eq!(key_of(&pc.plan(&net).unwrap_err(), &pc), "fetch.catalogue");
    }
}

#[test]
fn a_catalogue_that_changed_after_the_plan() {
    let pc = TestPc::intel_desktop();
    let prepared = pc.plan(&Net::new()).unwrap();
    let newer = Net::with(|json| json["sequence"] = 8.into());
    let stopped = newer.build(&prepared, &Run::quiet()).unwrap_err();
    assert_eq!(stopped.error, PrepareError::OtherCatalogue);
    assert_eq!(key_of(&stopped.error, &pc), "prepare.otherCatalogue");
    assert_eq!(newer.requests(), 0);
}

/// The catalogue says one thing about a kext, and the file another.
#[test]
fn a_kext_that_is_not_the_one_of_the_plan() {
    let pc = TestPc::intel_desktop();
    let net = Net::with(|json| {
        for item in json["components"].as_array_mut().unwrap() {
            if item["id"] == "nvmefix" {
                item["payload"]["kexts"][0]["bundleVersion"] = "9.9.9".into();
            }
        }
    });
    let prepared = pc.plan(&net).unwrap();
    let stopped = net.build(&prepared, &Run::quiet()).unwrap_err();
    let broken = |name: &str| name == "NVMeFix.kext";
    assert!(
        matches!(&stopped.error, PrepareError::Kexts(KextError::Broken { name, .. }) if broken(name)),
        "{stopped:?}"
    );
    assert_eq!(key_of(&stopped.error, &pc), "kexts.broken");
    assert!(net.target.is_empty() && net.is_tidy());
}

// --- AMD ---------------------------------------------------------------------

#[test]
fn amd_patches_are_needed_and_checked() {
    let (mut pc, net) = (TestPc::amd_desktop(), Net::new());
    // Not downloaded yet: planning alone does not use the network.
    let error = pc.plan_with(&net.fetcher(), &pc.tables, &Run::quiet()).unwrap_err();
    assert_eq!(error, PrepareError::MissingFile { path: path("amd-vanilla"), cause: MissingCause::NotDownloaded });
    assert_eq!(check(&error, &pc).action.as_str(), "tryAgain");
    assert_eq!(net.requests(), 0);
    // The list in the program is not for this file, and is empty today.
    pc.extras.amd_index = None;
    let error = pc.plan(&net).unwrap_err();
    let PrepareError::Config { cause, .. } = &error else { panic!("{error:?}") };
    assert_eq!(**cause, ConfigError::AmdPatches(AmdPatchError::AnotherFile));
    assert_eq!(key_of(&error, &pc), "prepare.amdPatches");
    assert_eq!(error.details().last().unwrap(), "this is not the file with AMD patches that we know");

    let without = Net::with(|json| json["components"].as_array_mut().unwrap().retain(|i| i["id"] != "amd-vanilla"));
    assert_eq!(key_of(&pc.plan(&without).unwrap_err(), &pc), "prepare.amdPatches");
}

// --- choices, identity and our own mistakes -----------------------------------

#[test]
fn an_identity_for_another_mac() {
    let (pc, net) = (TestPc::intel_desktop(), Net::new());
    let model = pc.select().unwrap().mac.model;
    let other: MacModelId = "MacBookAir9,1".parse().unwrap();
    assert_ne!(model, other);
    let (report, identity) = (pc.report(), identity(&other));
    let fetcher = net.fetcher();
    let input = PlanInput {
        selection: pc.selection(&report),
        identity: &identity,
        tables: &pc.tables,
        direct_start_confirmed: false,
        untested_accepted: false,
        files: &fetcher,
        extras: &pc.extras,
        build: pc.build,
        papers: &pc.papers,
    };
    let error = crate::plan(&input, &Run::quiet()).unwrap_err();
    assert_eq!(error, PrepareError::OtherIdentity { chosen: model, identity: other });
    assert_eq!(key_of(&error, &pc), "prepare.otherIdentity");
    assert!(!format!("{error:?} {:?}", error.details()).contains(identity.serial()));
}

#[test]
fn choices_that_give_no_plan() {
    let net = Net::new();
    let mut pc = TestPc::intel_desktop();
    pc.choices.install_drive = None;
    let error = pc.select().unwrap_err();
    assert!(matches!(&error, PrepareError::Choices { cause: ResolveError::NoDriveChosen, .. }), "{error:?}");
    assert_eq!(key_of(&error, &pc), "compat.choice.noDrive");

    let mut pc = TestPc::intel_desktop();
    pc.papers.guide = None;
    let cause = MissingCause::NotGiven;
    assert_eq!(pc.plan(&net).unwrap_err(), PrepareError::MissingFile { path: path("START HERE.html"), cause });

    let mut pc = TestPc::intel_desktop();
    pc.profile.firmware.boot_mode = Fact::measured(BootMode::Legacy, "test");
    assert_eq!(key_of(&pc.plan(&net).unwrap_err(), &pc), "prepare.oldBiosMode");
}

#[test]
fn our_own_mistakes_keep_their_cause() {
    let pc = TestPc::intel_desktop();
    let error = PrepareError::choices(ResolveError::Internal("two displays"), &pc.profile);
    let user = check(&error, &pc);
    assert_eq!((user.message.key.as_str(), user.action.as_str()), ("compat.choice.internal", "saveReport"));
    assert_eq!(error.details().last().unwrap(), "the plan contradicts itself: two displays");

    // An entry that nobody can read is not left out in silence.
    let net = Net::with(|json| {
        for item in json["components"].as_array_mut().unwrap() {
            if item["id"] == "intelmausi" {
                item["payload"]["kexts"][0]["pciMatches"] = serde_json::json!(["0x15bc8086 nonsense"]);
            }
        }
    });
    let error = pc.plan(&net).unwrap_err();
    let cause = InternalCause::DeviceList(path("IntelMausi.kext"));
    assert_eq!(error, PrepareError::Internal { step: Step::Kexts, cause });
    assert_eq!(key_of(&error, &pc), "prepare.ourMistake");
    assert_eq!(error.details()[0], "a mistake in this program, in the step kexts");

    let mut pc = TestPc::intel_desktop();
    pc.papers.licences.insert(path("opencore.TXT"), Vec::new());
    let error = pc.plan(&Net::new()).unwrap_err();
    assert!(
        matches!(&error, PrepareError::Internal { step: Step::PlanCheck, cause: InternalCause::SamePlace(_) }),
        "{error:?}"
    );
}

// --- the folder ---------------------------------------------------------------

#[test]
fn a_bad_folder_is_noticed_before_any_download() {
    let (pc, mut net) = (TestPc::intel_desktop(), Net::new());
    let prepared = pc.plan(&net).unwrap();
    net.target.0.push("not-there");
    let stopped = net.build(&prepared, &Run::quiet()).unwrap_err();
    net.target.0.pop();
    assert!(matches!(&stopped.error, PrepareError::Build(BuildError::Folder(_))), "{stopped:?}");
    assert_eq!(key_of(&stopped.error, &pc), "build.folderRefused");
    assert_eq!(net.requests(), 0);
}

#[test]
fn without_the_check_program_there_is_no_folder() {
    let pc = TestPc::intel_desktop();
    let net = Net::with(|json| {
        for item in json["components"].as_array_mut().unwrap().iter_mut().filter(|item| crate::catalogue::is_opencore(&item["id"].as_str().unwrap().parse().unwrap())) {
            item["payload"]["extract"].as_array_mut().unwrap().retain(|rule| rule["output"] != "ocvalidate");
        }
    });
    let stopped = net.build(&pc.plan(&net).unwrap(), &Run::quiet()).unwrap_err();
    assert_eq!(stopped.error, PrepareError::Build(BuildError::NoValidator));
    check(&stopped.error, &pc);
    assert!(net.target.is_empty() && net.is_tidy());
}

#[cfg(unix)]
#[test]
fn old_temporary_files_go_and_links_are_not_followed() {
    let (pc, net) = (TestPc::intel_desktop(), Net::new());
    let prepared = pc.plan(&net).unwrap();
    let folder = net.data.0.join("unpacked");
    fs::create_dir_all(folder.join("0123456789abcdef-7/lilu")).unwrap();
    fs::create_dir(folder.join("something else")).unwrap();
    net.build(&prepared, &Run::quiet()).unwrap();
    let left: Vec<_> = fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(left, ["something else"], "only our own names are removed");

    fs::remove_dir_all(&folder).unwrap();
    let elsewhere = TestFolder::new();
    std::os::unix::fs::symlink(&elsewhere.0, &folder).unwrap();
    let stopped = net.build(&prepared, &Run::quiet()).unwrap_err();
    assert_eq!(stopped.error, PrepareError::TemporaryFolder(io::ErrorKind::NotADirectory));
    check(&stopped.error, &pc);
    assert!(elsewhere.is_empty());
}

/// An antivirus program holds the new folder until `free` is set.
struct Busy {
    free: AtomicBool,
}

impl Host for Busy {
    fn kind(&self, path: &Path) -> io::Result<Option<Kind>> {
        RealHost.kind(path)
    }
    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Kind)>> {
        RealHost.list(folder)
    }
    fn read(&self, path: &Path, limit: u64) -> io::Result<Vec<u8>> {
        RealHost.read(path, limit)
    }
    fn create_folder(&self, path: &Path) -> io::Result<()> {
        RealHost.create_folder(path)
    }
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        RealHost.write_new(path, bytes)
    }
    fn sync_folder(&self, path: &Path) -> io::Result<()> {
        RealHost.sync_folder(path)
    }
    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        if self.free.load(Ordering::Relaxed) {
            RealHost.rename_new(from, to)
        } else {
            Err(io::ErrorKind::ResourceBusy.into())
        }
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        RealHost.replace(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        RealHost.remove_file(path)
    }
    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        RealHost.remove_folder(path)
    }
    fn lock(&self, path: &Path, new: bool) -> io::Result<Box<dyn Any + Send>> {
        RealHost.lock(path, new)
    }
    fn free_bytes(&self, folder: &Path) -> Option<u64> {
        RealHost.free_bytes(folder)
    }
    fn drive_kind(&self, folder: &Path) -> DriveKind {
        RealHost.drive_kind(folder)
    }
    fn is_drive_root(&self, folder: &Path) -> Tri {
        RealHost.is_drive_root(folder)
    }
    fn is_private(&self, folder: &Path) -> Tri {
        RealHost.is_private(folder)
    }
    fn now(&self) -> u64 {
        RealHost.now()
    }
    fn random(&self) -> u64 {
        RealHost.random()
    }
    fn pause(&self, _: Duration) {}
}

#[test]
fn a_folder_that_another_program_holds_can_be_finished_later() {
    let (pc, net) = (TestPc::intel_desktop(), Net::new());
    let prepared = pc.plan(&net).unwrap();
    let (fetcher, host) = (net.fetcher(), Busy { free: AtomicBool::new(false) });
    let workshop = Workshop {
        fetcher: &fetcher,
        host: &host,
        folder: &net.target.0,
        validator: &validator,
        app_version: "0.1.0",
    };
    let stopped = crate::build(&prepared, &workshop, &Run::quiet()).unwrap_err();
    assert_eq!(stopped.error, PrepareError::Build(BuildError::Locked));
    assert_eq!(key_of(&stopped.error, &pc), "build.locked");
    // The folder is away for a moment. The finished work is not lost. Windows doesn't let anybody
    // move a folder with an open file inside.
    #[cfg(unix)]
    let stopped = {
        let away = net.target.0.with_extension("away");
        fs::rename(&net.target.0, &away).unwrap();
        let stopped = finish_kept(*stopped.kept.unwrap(), &host, &net.target.0, &Run::quiet()).unwrap_err();
        fs::rename(&away, &net.target.0).unwrap();
        assert!(matches!(&stopped.error, PrepareError::Build(BuildError::Folder(_))), "{stopped:?}");
        stopped
    };
    host.free.store(true, Ordering::Relaxed);
    let result = finish_kept(*stopped.kept.unwrap(), &host, &net.target.0, &Run::quiet()).unwrap();
    assert!(result.build.folder.join(BuildPlan::CONFIG_PATH).is_file());
}

/// The unfinished folder has the serial numbers inside.
#[test]
fn a_folder_that_nobody_wants_any_more_is_removed() {
    let (pc, net) = (TestPc::intel_desktop(), Net::new());
    let prepared = pc.plan(&net).unwrap();
    let (fetcher, host) = (net.fetcher(), Busy { free: AtomicBool::new(false) });
    let workshop =
        Workshop { fetcher: &fetcher, host: &host, folder: &net.target.0, validator: &validator, app_version: "0.1.0" };
    let kept = || *crate::build(&prepared, &workshop, &Run::quiet()).unwrap_err().kept.unwrap();
    let names = || fs::read_dir(&net.target.0).unwrap().count();

    // Stopped before it begins, and at each of its steps.
    let run = Run::quiet();
    run.stopper().stop();
    let stopped = finish_kept(kept(), &host, &net.target.0, &run).unwrap_err();
    assert!(stopped.error == PrepareError::Cancelled && stopped.kept.is_none() && net.target.is_empty());
    for (step, state) in [(Step::Folder, StepState::Done), (Step::BuildCheck, StepState::Running)] {
        let (run, hit) = stops_at(move |event| (event.step, event.state) == (step, state));
        let stopped = finish_kept(kept(), &host, &net.target.0, &run).unwrap_err();
        assert!(hit.load(Ordering::Relaxed) && stopped.error == PrepareError::Cancelled && stopped.kept.is_none());
        assert!(net.target.is_empty(), "{step:?}");
    }

    // A build that still waits is not touched by the next one, but one that nobody holds is.
    let waiting = kept();
    host.free.store(true, Ordering::Relaxed);
    net.build(&prepared, &Run::quiet()).unwrap();
    assert_eq!(names(), 3, "the waiting folder, its lock and the new build");
    drop(waiting);
    net.build(&prepared, &Run::quiet()).unwrap();
    assert_eq!(names(), 2, "two builds and nothing else");
}

// --- words ---------------------------------------------------------------------

#[test]
fn every_settings_error_has_words() {
    use ConfigError as E;
    let pc = TestPc::intel_desktop();
    let device = pc.profile.gpus[0].key.clone();
    let (kext, rule) = (KextId::from_static("Example"), RuleId::from_static("05.X"));
    let errors = [
        E::LegacyFirmware,
        E::UnknownProcessor,
        E::UnknownChipset,
        E::MissingFact { fact: "number of processor cores" },
        E::OpenCoreVersion,
        E::PlanMismatch { what: "test" },
        E::AcpiBlocked,
        E::NoRole { device: device.clone() },
        E::NoGraphicsRule { device: device.clone() },
        E::NoGraphicsIdentity { device: device.clone() },
        E::KextCannotLoad { kext: kext.clone() },
        E::CannotSwitchOff { device: device.clone() },
        E::NoDevicePath { device: device.clone() },
        E::Conflict { key_path: "A/B".into(), rule: rule.clone() },
        E::ForbiddenArgument { rule: rule.clone() },
        E::TooManyArguments { bytes: 9999 },
        E::BadRequest { kext, rule },
        E::AmdPatchesMissing,
        E::AmdPatches(AmdPatchError::NoPatchForKernel { kernel: "25.0.0".parse().unwrap() }),
        E::Identity { field: "serial" },
        E::VariantDoesNotFit { id: hackbook_config::variants::VariantId::PciAddresses },
        E::ChecksFailed(Vec::new()),
        E::Tables { problem: "test".into() },
        E::NotWritable,
    ];
    for error in errors {
        let text = error.to_string();
        let error = PrepareError::config(error, &pc.profile);
        check(&error, &pc);
        assert!(error.details().contains(&text), "{error:?} lost its cause");
    }
    let named = PrepareError::config(E::NoGraphicsRule { device }, &pc.profile).user_error();
    assert_eq!(named.message.args["device"], "Example graphics");
    for error in [TablesError::NoFolder, TablesError::TooLarge, TablesError::Disk(io::ErrorKind::Other)] {
        check(&error.into(), &pc);
    }
    for kind in [io::ErrorKind::StorageFull, io::ErrorKind::Other] {
        check(&PrepareError::TemporaryFolder(kind), &pc);
    }
}

/// Every alternative that a plan offers has words for what the person sees, and for the change.
#[test]
fn every_try_has_words() {
    let net = Net::new();
    let mut count = 0;
    for (name, mut pc) in TestPc::all() {
        for release in MacRelease::ALL {
            pc.choices.release = release;
            let Ok(prepared) = pc.select().and_then(|_| pc.plan(&net)) else { continue };
            for variant in &prepared.summary().variants {
                let words = crate::try_words(variant).unwrap_or_else(|| panic!("{name}: no words for {}", variant.symptom));
                assert!(!words.title.is_empty() && !words.symptom.is_empty() && words.title != words.symptom);
                let all = [&words.title, &words.text, &words.next, &words.purpose, &words.symptom, &words.symptom_text];
                assert!(!all.iter().any(|part| part.contains(['{', '?'])), "{}", variant.id);
                count += 1;
            }
        }
    }
    assert!(count > 50, "{count}");
}

/// Where the settings refuse a PC, the words must say so and lead to a way out. "Our mistake"
/// is only for our mistakes.
#[test]
fn a_refused_pc_gets_fitting_words() {
    use AmdPatchError as A;
    use ConfigError as E;
    let pc = TestPc::intel_desktop();
    let device = pc.profile.gpus[0].key.clone();
    let need = |need| E::NeedNotMet { need };
    let table = [
        (E::NoGraphicsIdentity { device }, "noGraphicsSettings", "goBack"),
        (need(Need::GraphicsDriver(GraphicsDriver::NootedRed)), "graphicsNotReady", "goBack"),
        (need(Need::KabyLakeIdentity), "graphicsNotReady", "goBack"),
        (need(Need::GpuIdentity), "graphicsNotReady", "goBack"),
        (need(Need::RootPatcher), "graphicsNotReady", "goBack"),
        (need(Need::CryptexFixup), "driverNotThere", "goBack"),
        (need(Need::NvmeFix), "driverNotThere", "goBack"),
        (need(Need::AmdKernelPatches), "ourMistake", "saveReport"),
        (need(Need::CometLakeCpuIdentity), "ourMistake", "saveReport"),
        (E::KextCannotLoad { kext: KextId::from_static("AirportItlwm") }, "driverCannotLoad", "goBack"),
        (E::AmdPatches(A::NoPatchForKernel { kernel: "25.0.0".parse().unwrap() }), "amdPatchesNotForThis", "goBack"),
        (E::AmdPatches(A::AnotherFile), "amdPatches", "checkForUpdates"),
        (E::AmdPatches(A::RolesMissing), "amdPatches", "checkForUpdates"),
        (E::NetworkPatches(hackbook_config::aquantia::NetworkPatchError::Missing), "networkPatches", "checkForUpdates"),
        (E::AmdPatches(A::WrongRoles), "amdPatches", "checkForUpdates"),
    ];
    for (error, key, action) in table {
        let error = PrepareError::config(error, &pc.profile);
        let shown = error.user_error();
        assert_eq!(shown.message.key.as_str(), format!("prepare.{key}"), "{error:?}");
        assert_eq!(shown.action.as_str(), action, "{error:?}");
        check(&error, &pc);
    }
}

/// The settings name a device by its key. A person sees its name.
#[test]
fn a_notice_shows_the_name_of_a_device() {
    let pc = TestPc::intel_desktop();
    let notice = |device: &str| {
        let notice = Message::warning("config.deviceStaysOn").with("device", device);
        crate::plan::with_name(notice, &pc.profile).args["device"].clone()
    };
    assert_eq!(notice(pc.profile.gpus[0].key.as_str()), "Example graphics");
    assert_eq!(notice("pci:00:99.9"), "a device");
}

/// Those of the tries are beside them.
fn all_texts() -> impl Iterator<Item = &'static texts::Text> {
    texts::TEXTS.iter().chain(crate::tries::WORDS)
}

/// Every text in quotes in this program text that starts with `start`.
fn keys_in(source: &str, start: &str) -> BTreeSet<String> {
    let parts = source.split('"').filter(|part| part.starts_with(start));
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '.';
    parts.filter(|part| part.chars().all(plain)).map(str::to_owned).collect()
}

/// The program text of a crate beside this one, without its tests. A new file is in it too.
fn source_of(name: &str) -> String {
    fn read(folder: &Path, text: &mut String) {
        let mut entries: Vec<_> = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
        entries.sort();
        for path in entries {
            let name = path.file_name().unwrap().to_str().unwrap();
            if path.is_dir() && name != "tests" {
                read(&path, text);
            } else if name.ends_with(".rs") && name != "tests.rs" {
                let file = fs::read_to_string(&path).unwrap();
                let file = file.split("#[cfg(test)]\nmod tests {").next().unwrap();
                text.extend(file.lines().filter(|line| !line.trim_start().starts_with("//")).flat_map(|line| [line, "\n"]));
            }
        }
    }
    let mut text = String::new();
    read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name).join("src"), &mut text);
    text
}

/// Every message that a user can see from the crates without texts of their own.
#[test]
fn every_notice_has_words() {
    let mut keys = BTreeSet::new();
    // Here all other keys are reasons of single decisions, and those have a word for it.
    for (name, reasons) in [("acpi", "acpi.reason."), ("kexts", "kexts.why."), ("build", "build.stage.")] {
        let found = keys_in(&source_of(name), &format!("{name}."));
        assert!(found.len() > 15, "{name}: {found:?}");
        keys.extend(found.into_iter().filter(|key| !key.starts_with(reasons)));
    }
    // The reasons in `config` look like its notices, so there only messages count. Each one
    // must name its key right there, or this test would not see it.
    let config = source_of("config");
    let mut messages = 0;
    for rest in config.split("Message::").skip(1) {
        let statement = rest.split(';').next().unwrap();
        if ["new(", "info(", "warning(", "blocker("].iter().any(|start| statement.starts_with(start)) {
            // The offered drivers have their keys in one table.
            let table = statement.contains("extra.row()");
            let found = keys_in(if table { &config } else { statement }, if table { "config.change.driver" } else { "config." });
            assert!(!table || found.len() > 10, "{found:?}");
            assert!(table || found.len() == 1, "no key, or more than one: {statement}");
            keys.extend(found);
            messages += 1;
        }
    }
    // A symptom is only a key, because the app asks "What do you see?" with it.
    let symptoms = keys_in(&config, "config.symptom.");
    assert!(symptoms.len() > 5, "{symptoms:?}");
    keys.extend(symptoms);
    assert!(messages > 10 && keys.len() > 80, "{messages} {}", keys.len());
    // A gap that no message of the crate fills would stay a question mark.
    for name in ["acpi", "kexts", "config", "build"] {
        let source = source_of(name);
        for text in texts::TEXTS.iter().filter(|text| keys.contains(text.key) && text.key.starts_with(&format!("{name}."))) {
            for gap in [text.title, text.body, text.next].iter().flat_map(|part| part.split('{').skip(1)) {
                let gap = gap.split('}').next().unwrap();
                assert!(source.contains(&format!(".with(\"{gap}\"")), "{}: nobody fills {gap}", text.key);
            }
        }
    }
    let missing: Vec<_> = keys.iter().filter(|key| !all_texts().any(|text| text.key == key.as_str())).collect();
    assert!(missing.is_empty(), "no words for {missing:?}");
}

/// The texts ask only for what the messages bring.
#[test]
fn the_notices_of_real_plans_can_be_shown() {
    let mut seen = BTreeSet::new();
    for (name, mut pc) in TestPc::all() {
        pc.network(4, NetKind::WiFi, "8086-34F0");
        pc.network(5, NetKind::Ethernet, "1D6A-07B1");
        for kext in ["itlwm", "NotAKext", "BrightnessKeys"] {
            pc.extras.kexts.add.insert(kext.parse().unwrap());
        }
        for kext in ["Lilu", "AppleALC"] {
            pc.extras.kexts.remove.insert(kext.parse().unwrap());
        }
        for release in MacRelease::ALL {
            pc.choices.release = release;
            let net = Net::new();
            let Ok(prepared) = pc.select().and_then(|_| pc.plan(&net)) else { continue };
            for notice in &prepared.summary().notices {
                let own = texts::fill(notice).map(|text| format!("{} {} {}", text.title, text.body, text.next));
                let smbios = hackbook_smbios::texts::fill(notice).map(|text| format!("{} {} {}", text.title, text.body, text.next));
                let text = own.or(smbios).unwrap_or_else(|| panic!("{name}, {release}: no words for {}", notice.key));
                assert!(!text.contains(['{', '}']) && !text.contains(" ?") && !text.contains("? "), "{}: {text}", notice.key);
                seen.insert(notice.key.to_string());
            }
        }
    }
    assert!(seen.len() > 10, "{seen:?}");
}

/// The crates below have no texts, so a new error there must get its words here.
#[test]
fn every_error_of_the_other_crates_has_words() {
    let after = |source: &str, mark: &str| -> BTreeSet<String> {
        source.split(mark).skip(1).filter_map(|rest| rest.split('"').next()).map(str::to_owned).collect()
    };
    let mut keys = keys_in(include_str!("../../../fetch/src/error.rs"), "fetch.");
    // Only with the feature `recovery`, which this app does not use.
    keys.retain(|key| !key.starts_with("fetch.apple"));
    keys.extend(keys_in(include_str!("../../../build/src/error.rs"), "build."));
    for source in [
        include_str!("../../../kexts/src/lib.rs"),
        include_str!("../../../kexts/src/choose.rs"),
        include_str!("../../../kexts/src/missing.rs"),
        include_str!("../../../kexts/src/network.rs"),
        include_str!("../../../kexts/src/usb.rs"),
        include_str!("../../../kexts/src/sound.rs"),
        include_str!("../../../acpi/src/rules/hide_nvme.rs"),
    ] {
        keys.extend(after(source, "Message::blocker(\""));
    }
    keys.extend(keys_in(include_str!("../error.rs"), "prepare."));
    assert!(keys.len() > 60, "{keys:?}");
    for key in keys {
        let key: MessageKey = key.parse().unwrap();
        assert!(texts::text(&key).is_some_and(|text| !text.next.is_empty()), "no text for {key}");
    }
}

#[test]
fn every_step_has_a_name_and_words() {
    let mut names = BTreeSet::new();
    for step in Step::ALL {
        assert!(names.insert(step.name()));
        assert_eq!(serde_json::to_value(step).unwrap(), step.name());
        assert_eq!(step.message().as_str(), format!("prepare.step.{}", step.name()));
        assert!(texts::text(&step.message()).is_some(), "{step:?}");
    }
    assert!(Step::ALL.is_sorted(), "the order in which they run");
}

/// The restarts came after each start, not at once, and the first one hours after the driver was added. So
/// a PC that starts is no sign yet that all is well.
#[test]
fn the_young_wifi_driver_says_when_the_restarts_came() {
    let words = |key: &str| texts::text(&key.parse().unwrap()).unwrap();
    for key in ["kexts.wifiRemovedTry", "config.change.driverSimpleBcm"] {
        assert!(words(key).body.contains("one person reports") && words(key).body.contains("one or two minutes after each start"), "{key}");
    }
    let next = words("config.change.driverSimpleBcm").next;
    assert!(next.contains("restarts by itself") && next.contains("the files from before"), "{next}");
}

/// The same rules as for the texts of `hackbook-compat`.
#[test]
fn the_words_are_plain() {
    let jargon = ["kext", "smbios", "acpi", "efi", "dsdt", "ssdt", "pci", "codename", "plist", "ocvalidate"];
    let mut keys = BTreeSet::new();
    for text in all_texts() {
        assert!(keys.insert(text.key), "{} is there twice", text.key);
        assert!(text.key.parse::<MessageKey>().is_ok(), "{}", text.key);
        assert!(!text.title.is_empty() && text.title.len() <= 70 && !text.body.is_empty(), "{}", text.key);
        let all = format!("{} {} {}", text.title, text.body, text.next);
        assert!(all.is_ascii() && !all.trim_end().contains("  "), "{}", text.key);
        let lower = all.to_lowercase();
        let words: Vec<_> = lower.split(|c: char| !c.is_alphanumeric()).collect();
        assert!(!jargon.iter().any(|word| words.contains(word)), "{} has a difficult word", text.key);
        for part in [text.body, text.next] {
            assert!(part.is_empty() || part.ends_with(['.', '?', '!']), "{}", text.key);
        }
        assert_eq!(all.matches('{').count(), all.matches('}').count(), "{}", text.key);
    }
    for other in hackbook_compat::texts::TEXTS.iter().map(|t| t.key).chain(hackbook_smbios::texts::TEXTS.iter().map(|t| t.key)) {
        assert!(!keys.contains(other), "{other} has two texts");
    }
}
