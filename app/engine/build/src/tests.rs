//! 07, section 10.3, and the rules around it. All data is made up.

mod faults;
mod from_fetch;
mod places;
mod world;

use std::fs;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use hackbook_types::*;

use crate::*;
use world::*;

fn problems(result: Result<BuildResult, BuildStopped>) -> Vec<(ProblemKind, String)> {
    match result.map_err(|stopped| stopped.error) {
        Err(BuildError::Check(problems)) => {
            problems.into_iter().map(|p| (p.kind, p.path.map(|path| path.to_string()).unwrap_or_default())).collect()
        }
        other => panic!("expected problems, got {other:?}"),
    }
}

fn error(result: Result<BuildResult, BuildStopped>) -> BuildError {
    result.unwrap_err().error
}

#[test]
fn a_build_has_exactly_the_planned_files() {
    let world = World::new();
    let result = world.build().unwrap();
    let info = &result.build.info;
    let paths: Vec<_> = info.tree.entries().iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "EFI/BOOT/BOOTx64.efi",
            "EFI/OC/ACPI/SSDT-EC.aml",
            "EFI/OC/Drivers/HfsPlus.efi",
            "EFI/OC/Drivers/OpenRuntime.efi",
            "EFI/OC/Kexts/Input.kext/Contents/Info.plist",
            "EFI/OC/Kexts/Input.kext/Contents/MacOS/Input",
            "EFI/OC/Kexts/Input.kext/Contents/PlugIns/Mouse.kext/Contents/Info.plist",
            "EFI/OC/Kexts/Input.kext/Contents/PlugIns/Mouse.kext/Contents/MacOS/Mouse",
            "EFI/OC/Kexts/Input.kext/Contents/PlugIns/Unused.kext/Contents/MacOS/Unused",
            "EFI/OC/Kexts/Lilu.kext/Contents/Info.plist",
            "EFI/OC/Kexts/Lilu.kext/Contents/MacOS/Lilu",
            "EFI/OC/Kexts/UTBMap.kext/Contents/Info.plist",
            "EFI/OC/OpenCore.efi",
            "EFI/OC/Tools/Shell.efi",
            "EFI/OC/config.plist",
            "Licences/OpenCore.txt",
            "START HERE.html",
            "com.apple.recovery.boot/.contentDetails",
        ]
    );
    // The folder holds these files, the manifest and the marker, and nothing else.
    assert_eq!(contents(&result.build.folder).len(), paths.len() + 2);
    assert_eq!(world.folder.names().len(), 1);
    assert_eq!((info.catalogue_sequence, info.components.len()), (Some(42), 5));
    assert_eq!(result.checks.len(), 12, "{:?}", result.checks);
    // Nothing was tested on real hardware, so no result may say so.
    assert!(result.checks.iter().all(|check| check.evidence != Evidence::HardwareTested));

    let store = world.store();
    assert_eq!(store.finished().unwrap(), [result.build.clone()]);
    store.verify(&result.build).unwrap();
}

#[test]
fn a_finished_mac_needs_no_installer_files() {
    let mut world = World::new();
    world.plan.profile = BuildProfile::Daily;
    world.plan.files.retain(|file| file.kind != FileKind::Guide);
    world.renew_config();
    // The start menu may be stricter then.
    world.change_config("<integer>0</integer>", "<integer>17760515</integer>");
    let result = world.build().unwrap();
    assert!(result.checks.contains(&CheckResult {
        rule: RuleId::from_static("00.C07"),
        evidence: Evidence::Verified,
        needed: false,
    }));
    assert!(result.notices.contains(&Message::warning("build.noLicences")));
}

/// Test 24.
#[test]
fn a_missing_download_stops_the_build() {
    let mut world = World::new();
    let amd = ComponentId::from_static("amd-patches");
    world.parts.parts.remove(&amd);
    let stopped = error(world.build());
    assert_eq!((stopped.code(), &stopped), ("BD-MISSING", &BuildError::MissingPart(amd)));
    assert_eq!(stopped.for_user().data_state, DataState::NothingChanged);

    // The download is there, but not the file that the plan wants from it.
    let mut world = World::new();
    let lilu = ComponentId::from_static("lilu");
    world.parts.parts.get_mut(&lilu).unwrap().1.retain(|path, _| path.first_part() != "Lilu.kext");
    assert_eq!(error(world.build()), BuildError::MissingPart(lilu));
    assert!(world.folder.names().is_empty());
}

#[test]
fn a_damaged_download_stops_the_build() {
    let mut world = World::new();
    world.parts.damaged = Some(path("HfsPlus.efi"));
    let stopped = error(world.build());
    assert_eq!((stopped.code(), stopped), ("DL-UNPACK", BuildError::DamagedPart(ComponentId::from_static("hfs"))));
    assert!(world.folder.names().is_empty());
}

#[test]
fn only_offered_plans_are_built() {
    let not_yet = Offer::NotYet { reason: SupportMatrix::NOT_LISTED };
    let never = Offer::Never { reason: MessageKey::from_static("example") };
    // A yes does not help against a never.
    for (offer, untested_accepted) in [(not_yet, false), (never.clone(), false), (never, true)] {
        let mut world = World::new();
        world.plan.offer = offer;
        world.plan.untested_accepted = untested_accepted;
        assert_eq!(error(world.build()), BuildError::NotOffered);
        assert!(world.folder.names().is_empty());
    }
}

/// Without this nobody could ever make the first test.
#[test]
fn an_untested_build_needs_a_yes_and_says_so_for_ever() {
    let warning = Message::warning("build.untested").with("release", MacRelease::Sequoia);
    let mut world = World::new();
    let tested = world.build().unwrap();
    assert!(!tested.build.info.untested && !tested.notices.contains(&warning));

    world.plan.offer = Offer::NotYet { reason: SupportMatrix::NOT_LISTED };
    world.plan.untested_accepted = true;
    let result = world.build().unwrap();
    assert!(result.build.info.untested && result.notices.contains(&warning));
    // Also when it is read from the drive later, and in every copy.
    let store = world.store();
    assert!(store.finished().unwrap().contains(&result.build));
    let copy = store.save_copy(&result.build, &quiet_job()).unwrap();
    assert!(copy.build.info.untested && copy.notices.contains(&warning));
    // A folder that does not say it is not a finished build.
    let manifest = result.build.folder.join("build-manifest.json");
    let text = fs::read_to_string(&manifest).unwrap();
    assert!(text.contains("\"untested\": true"), "{text}");
    fs::write(&manifest, text.replace("\"untested\": true,", "")).unwrap();
    assert!(!store.finished().unwrap().iter().any(|build| build.folder == result.build.folder));
}

/// Tests 25 and 26, and the other checks of 07, 6.3. Each case is one mistake.
#[test]
fn every_check_finds_its_mistake() {
    use ProblemKind::*;
    type Change = fn(&mut World);
    let cases: &[(Change, ProblemKind, &str)] = &[
        // Named, but not there.
        (|w| w.change_config("Shell.efi", "Other.efi"), MissingFile, "EFI/OC/Tools/Other.efi"),
        (|w| w.change_config("SSDT-EC.aml", "SSDT-X.aml"), MissingFile, "EFI/OC/ACPI/SSDT-X.aml"),
        (|w| w.change_config(">Lilu.kext<", ">Foo.kext<"), MissingFile, "EFI/OC/Kexts/Foo.kext/Contents/MacOS/Lilu"),
        // OpenCore's file system on the stick ignores case, but we don't rely on it.
        (|w| w.change_config("HfsPlus.efi", "HFSPlus.efi"), MissingFile, "EFI/OC/Drivers/HFSPlus.efi"),
        // There, but not named.
        (
            |w| w.plan.files.push(made("EFI/OC/Drivers/Extra.efi", FileKind::Driver, &efi_program())),
            ExtraFile,
            "EFI/OC/Drivers/Extra.efi",
        ),
        (
            |w| w.plan.files.push(made("EFI/OC/Kexts/Loose.txt", FileKind::Kext, b"x")),
            ExtraFile,
            "EFI/OC/Kexts/Loose.txt",
        ),
        // Switched off counts as not named.
        (
            |w| w.change_config("<true/><key>Path</key><string>Shell", "<false/><key>Path</key><string>Shell"),
            ExtraFile,
            "EFI/OC/Tools/Shell.efi",
        ),
        (|w| w.change_config("<key>ACPI</key>", "<key>Acpi</key>"), Unreadable, "EFI/OC/config.plist"),
        (|w| w.change_config("</plist>", ""), Unreadable, "EFI/OC/config.plist"),
        (
            |w| w.plan.kexts[0].kernel.min = Some(DarwinVersion::new(20, 0, 0)),
            PlanDiffers,
            "EFI/OC/config.plist",
        ),
        (|w| w.plan.kexts[0].identifier = Some("org.example.other".into()), WrongKext, "EFI/OC/Kexts/Lilu.kext"),
        (
            |w| {
                w.plan.kexts.swap(0, 1);
                w.renew_config();
            },
            KextOrder,
            "EFI/OC/Kexts/Input.kext",
        ),
        (|w| w.change_config("HfsPlus.efi", "Other.efi"), NoHfsDriver, ""),
        (|w| w.change_config(">Signed<", ">Disabled<"), InstallerBlocked, ""),
        (|w| w.change_config("<integer>0<", "<integer>17760515<"), InstallerHidden, ""),
        (|w| w.change_config(SERIAL, "W00000000001"), SampleIdentity, ""),
        (|w| w.change_config("AgAAAAAB", "ESIzRFVm"), SampleIdentity, ""),
        (
            |w| w.change_config("00000000-0000-4000-8000-000000000001", "00000000-0000-0000-0000-000000000000"),
            SampleIdentity,
            "",
        ),
        (|w| w.change_config(">Builtin<", ">External<"), NoMenuPictures, "EFI/OC/Resources"),
        (|w| w.plan.tables[0].bytes = vec![1; 40].into(), BadTable, "EFI/OC/ACPI/SSDT-EC.aml"),
        (
            |w| {
                w.plan.tables.clear();
                w.renew_config();
            },
            MissingFile,
            "EFI/OC/ACPI",
        ),
        (
            |w| w.plan.files.retain(|file| file.path.as_str() != "START HERE.html"),
            MissingFile,
            "START HERE.html",
        ),
        (
            |w| w.plan.target.release = MacRelease::Sonoma,
            BadGuide,
            "com.apple.recovery.boot/.contentDetails",
        ),
        (
            |w| w.plan.files.retain(|file| file.path.as_str() != "EFI/BOOT/BOOTx64.efi"),
            MissingFile,
            "EFI/BOOT/BOOTx64.efi",
        ),
        (
            |w| {
                // The 32-bit version of the same file.
                let part = w.parts.parts.get_mut(&ComponentId::from_static("opencore")).unwrap();
                part.1.get_mut(&path("OpenCore.efi")).unwrap()[0x84..0x86].copy_from_slice(&[0x4c, 1]);
            },
            NotAnEfiProgram,
            "EFI/OC/OpenCore.efi",
        ),
        (|w| w.validator.verdict = Verdict::Errors(2), ConfigRejected, ""),
        (|w| w.validator.version = Some("1.0.7"), WrongVersion, ""),
        (|w| w.plan.opencore_version = "1.0.7".into(), WrongVersion, "EFI/OC/OpenCore.efi"),
        // Refused before anything is written.
        (
            |w| w.plan.files.push(made("EFI/OC/Drivers/HFSPLUS.EFI", FileKind::Driver, b"x")),
            NameClash,
            "EFI/OC/Drivers/HFSPLUS.EFI",
        ),
        (
            |w| w.plan.files.push(made("EFI/oc/Resources/a", FileKind::Boot, b"x")),
            NameClash,
            "EFI/oc/Resources/a",
        ),
        (|w| w.plan.files.push(made("EFI/OC/a.txt", FileKind::Driver, b"x")), WrongFolder, "EFI/OC/a.txt"),
        (|w| w.plan.files.push(made("autorun.inf", FileKind::Guide, b"x")), WrongFolder, "autorun.inf"),
    ];
    for (number, (change, kind, path)) in cases.iter().enumerate() {
        let mut world = World::new();
        change(&mut world);
        let result = world.build();
        assert!(result.is_err(), "case {number}, {kind:?}");
        let found = problems(result);
        assert!(found.contains(&(*kind, (*path).to_owned())), "case {number}, {kind:?} {path}: {found:?}");
        assert!(world.folder.names().is_empty(), "case {number}");
    }
}

/// A repair that nobody has asked for waits in the files, and only the table that the plan names may do that.
#[test]
fn a_table_can_wait_switched_off() {
    const WAITS: &str = "EFI/OC/ACPI/SSDT-PRW.aml";
    let world = || {
        let mut world = World::new();
        world.plan.files.push(made(WAITS, FileKind::Acpi, &table()));
        world.renew_config();
        world
    };
    let whole = world();
    let result = whole.build().unwrap();
    assert!(result.build.folder.join(WAITS).is_file());
    let text = fs::read_to_string(result.build.folder.join("EFI/OC/config.plist")).unwrap();
    assert!(text.contains("<false/><key>Path</key><string>SSDT-PRW.aml"));

    let switched = |from: &str, to: &str, name: &str| {
        let mut world = world();
        let entry = |on: &str| format!("<{on}/><key>Path</key><string>{name}");
        world.change_config(&entry(from), &entry(to));
        problems(world.build())
    };
    // On by mistake, and one of the others off.
    assert_eq!(switched("false", "true", "SSDT-PRW.aml"), [(ProblemKind::PlanDiffers, WAITS.to_owned())]);
    assert_eq!(switched("true", "false", "SSDT-EC.aml"), [(ProblemKind::ExtraFile, "EFI/OC/ACPI/SSDT-EC.aml".to_owned())]);
    // It is not in the config at all, or it is damaged.
    let mut lost = world();
    lost.change_config("SSDT-PRW.aml", "SSDT-X.aml");
    assert_eq!(problems(lost.build()), [(ProblemKind::ExtraFile, WAITS.to_owned())]);
    let mut damaged = World::new();
    damaged.plan.files.push(made(WAITS, FileKind::Acpi, &[1; 40]));
    damaged.renew_config();
    assert_eq!(problems(damaged.build()), [(ProblemKind::BadTable, WAITS.to_owned())]);
}

#[test]
fn a_path_can_be_too_long_for_opencore() {
    let longest = "EFI/OC/Resources/".to_owned() + &"x".repeat(191 - "Resources/".len());
    for (name, fits) in [(longest.clone(), true), (longest + "x", false)] {
        let mut world = World::new();
        world.plan.files.push(made(&name, FileKind::Resource, b"x"));
        let result = world.build();
        assert_eq!(result.is_ok(), fits, "{name}");
        if !fits {
            assert_eq!(problems(result), [(ProblemKind::PathTooLong, name)]);
        }
    }
}

#[test]
fn a_menu_with_pictures_needs_all_of_them() {
    // A look in two folders, as Hackbook used it up to 1.3.1.
    let icons = ["Cursor", "Selected", "Selector", "SetDefault", "Left", "Right", "ShutDown", "Restart", "BtnFocus", "Password", "Dot", "Enter", "Lock", "HardDrive", "ExtHardDrive"];
    let mut pictures = icons.map(|name| format!("Image/Blackosx/BsxM1/{name}.icns")).to_vec();
    pictures.extend(["1x.bin", "1x.png", "2x.bin", "2x.png"].map(|name| format!("Font/Font_{name}")));
    // Without each one, with all of them, and without the driver.
    for left_out in 0..=pictures.len() + 1 {
        let mut world = World::new();
        for (number, name) in pictures.iter().enumerate() {
            if number != left_out {
                world.plan.files.push(made(&format!("EFI/OC/Resources/{name}"), FileKind::Resource, b"x"));
            }
        }
        if left_out <= pictures.len() {
            world.plan.files.push(made("EFI/OC/Drivers/OpenCanopy.efi", FileKind::Driver, b"x"));
        }
        world.renew_config();
        world.change_config(">Builtin<", ">External<");
        world.change_config(">Auto<", ">Blackosx\\BsxM1<");
        assert_eq!(world.build().is_ok(), left_out == pictures.len(), "{left_out}");
    }
    let mut world = World::new();
    world.plan.files.push(made("EFI/OC/Drivers/OpenCanopy.efi", FileKind::Driver, b"x"));
    world.renew_config();
    assert_eq!(problems(world.build()), [(ProblemKind::NoMenuPictures, "EFI/OC/Resources".to_owned())]);
}

/// Without `ocvalidate` nobody knows whether the config is right. Unknown is not yes.
#[test]
fn there_is_no_build_without_the_check_program() {
    let mut world = World::new();
    world.validator.version = None;
    assert_eq!(error(world.build()), BuildError::NoValidator);
    world.validator.version = Some("1.0.8");
    world.validator.verdict = Verdict::CouldNotRun;
    let stopped = error(world.build());
    assert_eq!((stopped.code(), &stopped), ("BD-CHECKER", &BuildError::CheckerDidNotRun), "nothing is missing");
    assert!(world.folder.names().is_empty());
}

/// Somebody changes the staging folder while the build runs.
#[test]
fn changes_from_outside_are_noticed() {
    type Meddle = fn(&std::path::Path);
    let cases: [(Meddle, ProblemKind); 4] = [
        (|efi| fs::write(efi.join("OC/OpenCore.efi"), b"x").unwrap(), ProblemKind::ChangedFile),
        (|efi| fs::remove_file(efi.join("OC/Drivers/HfsPlus.efi")).unwrap(), ProblemKind::MissingFile),
        (|efi| fs::write(efi.join("OC/new"), b"x").unwrap(), ProblemKind::ExtraFile),
        // Windows makes a file `a` with something hidden behind it.
        (|efi| fs::write(efi.join("OC/a:b"), b"x").unwrap(), if cfg!(windows) { ProblemKind::ExtraFile } else { ProblemKind::StrangeFile }),
    ];
    for (meddle, kind) in cases {
        let world = World::new();
        let built = world.build().unwrap().build;
        meddle(&built.folder.join("EFI"));
        let found = world.store().verify(&built).unwrap_err();
        assert!(matches!(&found, BuildError::Check(all) if all.len() == 1 && all[0].kind == kind), "{found:?}");
        // A changed build is not copied either.
        let copies = TestFolder::new();
        let store = BuildFolder::open(&RealHost, &copies.0).unwrap();
        if matches!(kind, ProblemKind::ChangedFile | ProblemKind::MissingFile) {
            store.save_copy(&built, &quiet_job()).unwrap_err();
            assert!(copies.names().is_empty());
        } else {
            // Files that we don't know are left behind.
            let copy = store.save_copy(&built, &quiet_job()).unwrap().build;
            store.verify(&copy).unwrap();
        }
    }
}

#[test]
fn a_copy_is_a_build_of_its_own() {
    let world = World::new();
    let built = world.build().unwrap().build;
    let copies = TestFolder::new();
    fs::write(copies.0.join("holiday.txt"), b"mine").unwrap();
    let store = BuildFolder::open(&RealHost, &copies.0).unwrap();
    let copy = store.save_copy(&built, &quiet_job()).unwrap().build;
    store.verify(&copy).unwrap();
    assert_eq!(copy.info.tree, built.info.tree);
    assert_ne!(copy.info.id, built.info.id);
    assert_eq!(copies.names().len(), 2);
    assert_eq!(fs::read(copies.0.join("holiday.txt")).unwrap(), b"mine");
}

/// The drive or another program changes a file of the copy while we are writing.
#[test]
fn a_copy_is_read_back() {
    let world = World::new();
    let built = world.build().unwrap().build;
    let copies = TestFolder::new();
    let host = TestHost { spoil: Some("EFI/OC/OpenCore.efi"), ..TestHost::default() };
    let store = BuildFolder::open(&host, &copies.0).unwrap();
    let found = problems(store.save_copy(&built, &quiet_job()));
    assert_eq!(found, [(ProblemKind::ChangedFile, "EFI/OC/OpenCore.efi".to_owned())]);
    assert!(copies.names().is_empty());
    // The same for a new build.
    let found = problems(world.build_on(&host));
    assert!(found.contains(&(ProblemKind::ChangedFile, "EFI/OC/OpenCore.efi".to_owned())), "{found:?}");
}

/// Opening a pipe for reading waits until somebody writes, so maybe for ever. A link
/// could lead to one.
#[cfg(target_os = "linux")]
#[test]
fn pipes_and_links_in_a_build_do_not_hold_us() {
    use rustix::fs::{mknodat, FileType, Mode, CWD};
    use std::path::Path;
    let make: [fn(&Path); 2] = [
        |place| mknodat(CWD, place, FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).unwrap(),
        |place| {
            let pipe = place.with_extension("pipe");
            mknodat(CWD, &pipe, FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).unwrap();
            std::os::unix::fs::symlink(&pipe, place).unwrap();
        },
    ];
    for name in ["build-manifest.json", ".hackbook-build", "EFI/OC/OpenCore.efi"] {
        for make in make {
            let world = World::new();
            let built = world.build().unwrap().build;
            let copies = TestFolder::new();
            let place = built.folder.join(name);
            fs::remove_file(&place).unwrap();
            make(&place);
            let (folder, target) = (world.folder.0.clone(), copies.0.clone());
            let (done, wait) = std::sync::mpsc::channel();
            // If this hangs, the test fails and does not hang too.
            std::thread::spawn(move || {
                let store = BuildFolder::open(&RealHost, &folder).unwrap();
                let copy = BuildFolder::open(&RealHost, &target).unwrap().save_copy(&built, &quiet_job());
                let cleaned = store.clean_up().unwrap();
                let finished = store.finished().unwrap().len();
                done.send((finished, store.verify(&built).is_ok(), copy.is_ok(), cleaned)).unwrap();
            });
            let in_efi = name.starts_with("EFI");
            let answer = wait.recv_timeout(std::time::Duration::from_secs(20));
            let (finished, intact, copied, cleaned) = answer.expect(name);
            assert_eq!((finished, cleaned), (usize::from(in_efi), CleanUp::default()), "{name}");
            assert!(!intact, "{name}");
            // The copy takes only the files for the stick, and they are fine in two cases.
            assert_eq!(copied, !in_efi, "{name}");
        }
    }
}

/// Test 27.
#[test]
fn a_taken_name_is_never_reused() {
    let world = World::new();
    let host = |random: &[u64]| TestHost {
        now: Some(1_800_000_000),
        random: Mutex::new(random.iter().copied().collect()),
        ..TestHost::default()
    };
    let first = world.build_on(&host(&[1, 7])).unwrap().build;
    assert!(first.folder.ends_with("2027-01-15-080000-00000007"), "{:?}", first.folder);
    let before = contents(&first.folder);
    // An empty folder is not replaced either.
    fs::create_dir(world.folder.0.join("2027-01-15-080000-00000008")).unwrap();
    // The names for staging can be taken too.
    let foreign = world.folder.0.join(".staging-0000000000000001");
    fs::create_dir(&foreign).unwrap();
    let second = world.build_on(&host(&[1, 2, 7, 8, 9])).unwrap().build;
    assert!(second.folder.ends_with("2027-01-15-080000-00000009"), "{:?}", second.folder);
    assert_eq!(contents(&first.folder), before);
    assert_eq!(world.store().finished().unwrap(), [first, second]);
    assert!(foreign.is_dir());
}

#[test]
fn a_taken_lock_name_is_never_reused() {
    let world = World::new();
    let lock = world.folder.0.join(".staging-0000000000000001.lock");
    fs::write(&lock, b"").unwrap();
    let host = TestHost { random: Mutex::new([1, 2].into()), ..TestHost::default() };
    let built = world.build_on(&host).unwrap().build;
    assert_eq!(built.info.id, "0000000000000002");
    assert!(lock.is_file());
}

/// Between making and locking the lock file, a clean-up in another window can take it
/// for a left-over and remove it. A lock without a file protects nothing.
#[test]
fn a_lock_file_that_was_removed_is_not_used() {
    let world = World::new();
    let host = TestHost { random: Mutex::new([1, 2, 3].into()), lost_locks: 2.into(), ..TestHost::default() };
    let built = world.build_on(&host).unwrap().build;
    assert_eq!(built.info.id, "0000000000000003");
    assert_eq!(world.folder.names().len(), 1);
}

/// 07, 6.2, step 4: every folder is flushed before the rename, the inner ones first.
#[test]
fn folder_names_are_flushed() {
    let world = World::new();
    let host = TestHost::default();
    let built = world.build_on(&host).unwrap().build;
    let mut synced = host.synced.lock().unwrap().clone();
    assert_eq!(synced.pop().as_ref(), Some(&world.folder.0));
    let staging = world.folder.0.join(format!(".staging-{}", built.info.id));
    assert_eq!(synced.last(), Some(&staging));
    for entry in built.info.tree.entries() {
        let at = |folder: &std::path::Path| synced.iter().position(|path| path == folder);
        let file = staging.join(entry.path.as_str());
        let folders: Vec<_> = file.ancestors().skip(1).take_while(|path| path.starts_with(&staging)).collect();
        assert!(folders.iter().all(|folder| at(folder).is_some()), "{}", entry.path);
        assert!(folders.windows(2).all(|pair| at(pair[0]) < at(pair[1])), "{}", entry.path);
    }
}

/// Test 29.
#[test]
fn serial_numbers_stay_in_the_config() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let listener = Arc::clone(&sent);
    let job = Job::new("job", move |event| listener.lock().unwrap().push(event.clone()));
    let world = World::new();
    let result = world.build_as(&RealHost, &job).unwrap();
    for (path, bytes) in contents(&result.build.folder) {
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(text.contains(SERIAL), path.ends_with("EFI/OC/config.plist"), "{path:?}");
    }
    let user = world.folder.0.to_string_lossy().into_owned();
    let manifest = fs::read_to_string(result.build.folder.join("build-manifest.json")).unwrap();
    let mut texts = vec![
        manifest,
        serde_json::to_string(&*sent.lock().unwrap()).unwrap(),
        serde_json::to_string(&job.snapshot()).unwrap(),
        format!("{result:?}"),
    ];
    for change in [(SERIAL, "MADEUPSERIAL</string"), ("Shell.efi", "MADEUPSERIAL.efi\0")] {
        let mut broken = World::new();
        broken.change_config(change.0, change.1);
        let error = error(broken.build());
        texts.push(format!("{error} {error:?} {:?}", error.for_user()));
    }
    for text in texts {
        assert!(!text.contains(SERIAL) && !text.contains(&user), "{text}");
    }
}

#[cfg(unix)]
#[test]
fn only_the_user_can_read_a_build() {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new();
    let folder = world.build().unwrap().build.folder;
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(mode(&folder.join("EFI/OC")), 0o700);
    assert_eq!(mode(&folder.join("EFI/OC/config.plist")), 0o600);

    // A file system that can't do this is refused before the config is written.
    let world = World::new();
    let host = TestHost { private: Some(Tri::No), ..TestHost::default() };
    assert_eq!(error(world.build_on(&host)), BuildError::Folder(FolderProblem::NotPrivate));
    assert!(world.folder.names().is_empty());
}

#[test]
fn free_space_is_checked_first() {
    let world = World::new();
    let host = TestHost { free: Some(Some(64 << 20)), ..TestHost::default() };
    let stopped = error(world.build_on(&host));
    assert_eq!(stopped.code(), "DL-SPACE");
    let missing: u64 = stopped.for_user().message.args["bytes"].parse().unwrap();
    assert!((1..1 << 20).contains(&missing), "{missing}");
    assert!(world.folder.names().is_empty());

    // Not known is neither enough nor too little, so the result says it.
    let host =
        TestHost { free: Some(None), drive: Some(DriveKind::Unknown), private: Some(Tri::Unknown), ..TestHost::default() };
    let notices = world.build_on(&host).unwrap().notices;
    let keys: Vec<_> = notices.iter().map(|notice| notice.key.as_str()).collect();
    assert_eq!(keys, ["build.spaceUnknown", "build.driveUnknown", "build.privacyUnknown"]);
}

/// 07, 6.2, step 6.
#[test]
fn files_held_by_another_program_are_tried_again() {
    let world = World::new();
    let host = TestHost::default();
    host.busy.store(3, Ordering::Relaxed);
    world.build_on(&host).unwrap();
    assert_eq!(host.pauses.load(Ordering::Relaxed), 3);

    let host = TestHost::default();
    host.busy.store(1000, Ordering::Relaxed);
    let stopped = world.build_on(&host).unwrap_err();
    assert_eq!((stopped.error.code(), host.pauses.load(Ordering::Relaxed)), ("BD-LOCKED", 40));
    let kept = stopped.kept.unwrap();
    // It is not offered, and a clean-up of another window leaves it alone.
    let store = world.store();
    assert_eq!(store.finished().unwrap().len(), 1);
    assert_eq!(store.clean_up().unwrap(), CleanUp { running: 1, ..CleanUp::default() });
    // Still held when it is read once more: the work is not thrown away.
    let holding = TestHost::default();
    holding.busy_reads.store(1, Ordering::Relaxed);
    let held = BuildFolder::open(&holding, &world.folder.0).unwrap();
    let stopped = held.try_again(*kept, &quiet_job()).unwrap_err();
    assert_eq!(stopped.error, BuildError::Locked);
    let kept = stopped.kept.unwrap();
    let again = store.try_again(*kept, &quiet_job()).unwrap().build;
    store.verify(&again).unwrap();
    assert_eq!(store.finished().unwrap().len(), 2);
    assert_eq!(world.folder.names().len(), 2);
}

/// Test 28.
#[test]
fn a_window_can_come_back_at_any_time() {
    let sent = Arc::new(Mutex::new(Vec::<JobEvent>::new()));
    let listener = Arc::clone(&sent);
    let job = Job::new("job-1", move |event| listener.lock().unwrap().push(event.clone()));
    World::new().build_as(&RealHost, &job).unwrap();
    // A copy, because the job below goes on sending.
    let sent = sent.lock().unwrap().clone();
    let numbers: Vec<_> = sent.iter().map(|event| event.seq).collect();
    assert_eq!(numbers, (1..=sent.len() as u64).collect::<Vec<_>>());
    for seen in 0..=sent.len() {
        assert_eq!(job.events_after(seen as u64).unwrap(), sent[seen..], "{seen}");
    }
    let snapshot = job.snapshot();
    assert_eq!((snapshot.last_seq, snapshot.finished), (sent.len() as u64, Some(JobOutcome::Done)));
    assert_eq!(snapshot.stages.len(), 5);
    for stage in &snapshot.stages {
        assert_eq!(stage.state, StageState::Done);
        assert!(stage.total.is_none_or(|total| total == stage.done), "{stage:?}");
    }
    for pair in sent.windows(2) {
        assert!(pair[0].stage < pair[1].stage || (pair[0].stage == pair[1].stage && pair[0].done <= pair[1].done));
    }
    assert!(sent.iter().all(|event| !(event.can_cancel && event.stage == Stage::Finish)));

    // Old events are forgotten at some point. The window has to take a snapshot then.
    for _ in 0..600 {
        job.start(Stage::Check, Unit::Bytes, None);
    }
    assert_eq!(job.events_after(0), None);
    let last = job.snapshot().last_seq;
    assert_eq!(job.events_after(last - 1).unwrap().len(), 1);
    assert_eq!(job.events_after(last).unwrap(), []);
}

#[test]
fn progress_is_not_sent_too_often() {
    let job = quiet_job();
    job.start(Stage::Check, Unit::Bytes, Some(5000));
    for _ in 0..5000 {
        job.advance(1, "file");
    }
    let snapshot = job.snapshot();
    assert_eq!(snapshot.stages[0].done, 5000);
    // Ten a second, and this takes much less than a minute.
    assert!(snapshot.last_seq < 600, "{}", snapshot.last_seq);
}

#[test]
fn a_changed_manifest_is_not_offered() {
    let world = World::new();
    let built = world.build().unwrap().build;
    let manifest = built.folder.join("build-manifest.json");
    let good = fs::read_to_string(&manifest).unwrap();
    let hash = built.info.tree.entries()[0].sha256.to_string();
    let other_id = good.replace(&built.info.id, "0000000000000000");
    for bad in [good.replacen(&hash, &"0".repeat(64), 1), good[..good.len() / 2].to_owned(), String::new(), other_id] {
        fs::write(&manifest, bad).unwrap();
        assert_eq!(world.store().finished().unwrap(), []);
    }
    fs::remove_file(&manifest).unwrap();
    assert_eq!(world.store().finished().unwrap(), []);
    fs::write(&manifest, good).unwrap();
    assert_eq!(world.store().finished().unwrap(), [built]);
}

#[test]
fn unpacked_folders_are_a_source() {
    let world = World::new();
    let downloads = TestFolder::new();
    let mut unpacked = UnpackedParts { catalogue_sequence: Some(42), ..UnpackedParts::default() };
    for (id, (_, files)) in &world.parts.parts {
        let folder = downloads.0.join(id.as_str());
        for (name, bytes) in files {
            let file = folder.join(name.as_str());
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, bytes).unwrap();
        }
        unpacked.parts.insert(id.clone(), UnpackedPart { folder, part: world.parts.part(id).unwrap() });
    }
    let build = |parts: &UnpackedParts| {
        world.store().build(BuildInput { parts, ..world.input() }, &quiet_job()).map_err(|stopped| stopped.error)
    };
    build(&unpacked).unwrap();
    let hfs = downloads.0.join("hfs/HfsPlus.efi");
    let id = ComponentId::from_static("hfs");
    // The right content behind a link is not a file of ours.
    #[cfg(unix)]
    {
        fs::rename(&hfs, downloads.0.join("other")).unwrap();
        std::os::unix::fs::symlink(downloads.0.join("other"), &hfs).unwrap();
        assert_eq!(build(&unpacked).unwrap_err(), BuildError::DamagedPart(id.clone()));
        fs::remove_file(&hfs).unwrap();
    }
    fs::write(&hfs, [efi_program(), vec![0]].concat()).unwrap();
    assert_eq!(build(&unpacked).unwrap_err(), BuildError::DamagedPart(id.clone()));
    fs::remove_file(&hfs).unwrap();
    assert_eq!(build(&unpacked).unwrap_err(), BuildError::MissingPart(id));
}

#[test]
fn strange_property_lists_are_refused_without_a_crash() {
    let deep = "<plist><dict><key>a</key>".to_owned() + &"<array>".repeat(100_000);
    let texts: [&[u8]; 8] =
        [b"", b"\xff\xfe", b"bplist00", b"<", b"<plist/>", b"<plist><array/></plist>", b"</dict></dict>", deep.as_bytes()];
    for text in texts {
        assert!(crate::config::ConfigFacts::read(text).is_none());
        assert!(crate::config::KextFacts::read(text).is_none());
    }
}

#[test]
fn dates_are_right() {
    use crate::store::date_and_time;
    for (seconds, text) in [
        (0, "1970-01-01-000000"),
        (951_782_399, "2000-02-28-235959"),
        (951_782_400, "2000-02-29-000000"),
        (951_868_800, "2000-03-01-000000"),
        (1_735_689_599, "2024-12-31-235959"),
        (4_107_542_400, "2100-03-01-000000"),
        (u64::MAX, "9999-12-31-235959"),
    ] {
        assert_eq!(date_and_time(seconds), text);
    }
}

fn edits(puts: &[(&str, &str)], gone: &[&str]) -> EditedFiles {
    EditedFiles {
        opencore: None,
        puts: puts.iter().map(|(path, text)| (path.parse().unwrap(), text.as_bytes().to_vec())).collect(),
        gone: gone.iter().map(|path| path.parse().unwrap()).collect(),
    }
}

/// The changes of a person make a new build. The old one is the way back.
#[test]
fn a_changed_build_is_new_and_the_old_one_stays() {
    let world = World::new();
    let old = world.build().unwrap().build;
    let change = edits(&[("EFI/OC/config.plist", "changed"), ("EFI/OC/Drivers/New.efi", "new")], &["EFI/OC/ACPI/SSDT-EC.aml"]);
    let new = world.store().save_edit(&old, &change, &quiet_job()).unwrap().build;
    assert_eq!(new.info.edited_from.as_ref(), Some(&old.info.id));
    assert_eq!(fs::read(new.folder.join("EFI/OC/config.plist")).unwrap(), b"changed");
    assert_eq!(fs::read(new.folder.join("EFI/OC/Drivers/New.efi")).unwrap(), b"new");
    assert!(!new.folder.join("EFI/OC/ACPI/SSDT-EC.aml").exists());
    assert_eq!(new.info.tree.entries().len(), old.info.tree.entries().len());
    for build in [&old, &new] {
        world.store().verify(build).unwrap();
    }
    // Both are found again, and a copy still says where it came from.
    let found = world.store().finished().unwrap();
    assert!(found.len() == 2 && found.contains(&old) && found.contains(&new));
    assert_eq!(world.store().save_copy(&new, &quiet_job()).unwrap().build.info.edited_from, new.info.edited_from);
}

/// `Lilu.kext` and `LILU.KEXT` are one folder on a stick.
#[test]
fn a_changed_file_replaces_the_one_with_other_letters() {
    let world = World::new();
    let old = world.build().unwrap().build;
    let new = world.store().save_edit(&old, &edits(&[("EFI/OC/Drivers/HFSPLUS.EFI", "new")], &[]), &quiet_job()).unwrap().build;
    let names: Vec<_> = new.info.tree.entries().iter().map(|entry| entry.path.as_str()).filter(|path| path.to_lowercase().ends_with("hfsplus.efi")).collect();
    assert_eq!(names, ["EFI/OC/Drivers/HFSPLUS.EFI"]);
}
