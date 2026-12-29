//! Repairs on a made-up PC: macOS answers from a file, and the drive and the stick are folders. Each test starts itself
//! once more with a home folder of its own, so nothing of the person who runs it is read or changed.

use super::files::NoRepair;
use super::*;
use crate::editor::{newest_opencore, Desk};
use hackbook_efi::Asleep;
use std::path::Path;
use std::process::Command;

const DRIVE: &str = "69A8AF57-A334-4E4E-A7D7-B8D79450E169";
const STICK: &str = "0F0F0F0F-A334-4E4E-A7D7-B8D79450E169";
const TABLES: &str = "ioreg -a -r -c AppleACPIPlatformExpert -d 1";

/// A night in which something on USB woke the PC.
const WOKE: &str = "2026-12-23 23:00:00 +0000 Sleep               \tEntering Sleep state due to 'Software Sleep pid=140':TCPKeepAlive=active Using AC (Charge:0%)
2026-12-24 01:42:00 +0000 Wake                \tWake from Normal Sleep [CDNVA] : due to XHC1/HID Activity Using AC (Charge:0%)
2026-12-24 01:52:00 +0000 Sleep               \tEntering Sleep state due to 'Idle Sleep':TCPKeepAlive=active Using AC (Charge:0%)
2026-12-24 07:20:00 +0000 Wake                \tWake from Normal Sleep [CDNVA] : due to PWRB/UserActivity Assertion Using AC (Charge:0%)
";
struct Pc {
    root: PathBuf,
}

/// `None` in the test that only starts the real one.
fn pc(test: &str) -> Option<Pc> {
    const ROOT: &str = "HACKBOOK_TEST_PC";
    if let Some(root) = std::env::var_os(ROOT) {
        return Some(Pc { root: root.into() });
    }
    let root = std::env::temp_dir().join(format!("hackbook-installed-{test}-{}", std::process::id()));
    fs::create_dir_all(root.join("home")).unwrap();
    let done = Command::new(std::env::current_exe().unwrap()).args([&format!("installed::made_up::{test}"), "--exact"])
        .env_clear().env("HOME", root.join("home")).env(ROOT, &root).env("HACKBOOK_MAC", root.join("mac.json")).env("HACKBOOK_DRIVES", "/nonexistent").output().unwrap();
    fs::remove_dir_all(&root).unwrap();
    let words = String::from_utf8_lossy(&done.stdout);
    assert!(done.status.success() && words.contains("1 passed"), "{words}{}", String::from_utf8_lossy(&done.stderr));
    None
}

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn plist(inside: &str) -> String {
    format!("<plist version=\"1.0\">{inside}</plist>")
}

/// A table of a mainboard whose method `name` lets USB wake the PC.
fn table(name: &[u8; 4]) -> Vec<u8> {
    let code = [&[0x14, 14][..], name, &[2, 0xA4, 0x12, 6, 2, 0x0A, 1, 0x0A, 4]].concat();
    let mut whole = [b"DSDT", &(36 + code.len() as u32).to_le_bytes()[..], &[2, 0], b"ALASKA", b"A M I   ", &[1, 0, 0, 0], b"INTL", &[1, 0, 0, 0], &code].concat();
    whole[9] = whole.iter().fold(0_u8, |sum, byte| sum.wrapping_add(*byte)).wrapping_neg();
    whole
}

fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes.chunks(3).map(|part| {
        let number = part.iter().chain([&0; 2]).take(3).fold(0_u32, |sum, byte| sum << 8 | u32::from(*byte));
        (0..4).map(|at| if at <= part.len() { char::from(SIGNS[(number >> (18 - 6 * at)) as usize & 63]) } else { '=' }).collect::<String>()
    }).collect()
}

impl Pc {
    fn drive(&self) -> PathBuf {
        self.root.join("drive")
    }

    fn stick(&self) -> PathBuf {
        self.root.join("stick")
    }

    fn files(&self, place: &Path, tag: &str) {
        write(&place.join("EFI/OC/OpenCore.efi"), format!("MZ {tag}"));
        write(&place.join("EFI/OC/config.plist"), plist("<dict><key>ACPI</key><dict><key>Add</key><array/><key>Patch</key><array/></dict><key>Misc</key><dict><key>Boot</key><dict><key>LauncherOption</key><string>Disabled</string></dict></dict><key>UEFI</key><dict><key>Quirks</key><dict><key>RequestBootVarRouting</key><false/></dict></dict></dict>"));
    }

    /// `from`: the partition that OpenCore was started from, if it tells. `tables`: as this macOS got them.
    fn macos(&self, stick: bool, from: Option<&str>, tables: &[Vec<u8>]) {
        let part = |id: &str, kind: &str, uuid: &str, place: &Path| format!("<dict><key>DeviceIdentifier</key><string>{id}</string><key>Content</key><string>{kind}</string><key>DiskUUID</key><string>{uuid}</string><key>MountPoint</key><string>{}</string></dict>", place.display());
        let disk = |name: &str, part: String| format!("<dict><key>DeviceIdentifier</key><string>{name}</string><key>Partitions</key><array>{part}</array></dict>");
        let about = |name: &str, bus: &str| plist(&format!("<dict><key>MediaName</key><string>{name}</string><key>BusProtocol</key><string>{bus}</string></dict>"));
        let disks = disk("disk0", part("disk0s1", "EFI", DRIVE, &self.drive())) + &if stick { disk("disk2", part("disk2s1", "DOS_FAT_32", STICK, &self.stick())) } else { String::new() };
        let named: String = tables.iter().enumerate().map(|(at, table)| format!("<key>{}</key><data>{}</data>", if at == 0 { "DSDT".into() } else { format!("SSDT-{at}") }, base64(table))).collect();
        let mut answers = BTreeMap::from([
            ("diskutil list -plist", plist(&format!("<dict><key>AllDisksAndPartitions</key><array>{disks}</array></dict>"))),
            ("diskutil info -plist /", plist("<dict><key>DeviceIdentifier</key><string>disk0s2</string></dict>")),
            ("diskutil info -plist disk0", about("WD Blue SN570", "PCI-Express")),
            ("diskutil info -plist disk2", about("SanDisk Ultra", "USB")),
            ("sysctl -n kern.boottime", format!("{{ sec = {}, usec = 1 }} Thu", RealHost.now() + 60)),
            (TABLES, plist(&format!("<array><dict><key>ACPI Tables</key><dict>{named}</dict></dict></array>"))),
        ]);
        if let Some(from) = from {
            answers.insert("nvram 4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102:boot-path", format!("x\tPciRoot(0x0)/HD(1,GPT,{from},0x28,0x64000)/x"));
        }
        write(&self.root.join("mac.json"), serde_json::to_vec(&answers).unwrap());
    }

    /// Any drives: name, on a cable, partition, and its folder if it is open. macOS itself is on the one with the number `home`.
    fn drives(&self, home: usize, from: Option<&str>, all: &[(&str, bool, &str, Option<&Path>)]) {
        let disks: String = all.iter().enumerate().map(|(at, (_, _, uuid, folder))| {
            let open = folder.map(|folder| format!("<key>MountPoint</key><string>{}</string>", folder.display())).unwrap_or_default();
            format!("<dict><key>DeviceIdentifier</key><string>disk{at}</string><key>Partitions</key><array><dict><key>DeviceIdentifier</key><string>disk{at}s1</string><key>Content</key><string>EFI</string><key>DiskUUID</key><string>{uuid}</string>{open}</dict></array></dict>")
        }).collect();
        let mut answers = BTreeMap::from([
            ("diskutil list -plist".to_owned(), plist(&format!("<dict><key>AllDisksAndPartitions</key><array>{disks}</array></dict>"))),
            ("pmset -g log".to_owned(), WOKE.to_owned()),
            ("diskutil info -plist /".to_owned(), plist(&format!("<dict><key>DeviceIdentifier</key><string>disk{home}s2</string></dict>"))),
            ("sysctl -n kern.boottime".to_owned(), format!("{{ sec = {}, usec = 1 }} Thu", RealHost.now() + 60)),
            (TABLES.to_owned(), plist(&format!("<array><dict><key>ACPI Tables</key><dict><key>DSDT</key><data>{}</data></dict></dict></array>", base64(&table(b"GPRW"))))),
        ]);
        for (at, (name, cable, ..)) in all.iter().enumerate() {
            answers.insert(format!("diskutil info -plist disk{at}"), plist(&format!("<dict><key>MediaName</key><string>{name}</string><key>BusProtocol</key><string>{}</string></dict>", if *cable { "USB" } else { "PCI-Express" })));
        }
        if let Some(from) = from {
            answers.insert("nvram 4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102:boot-path".into(), format!("x\tPciRoot(0x0)/HD(1,GPT,{from},0x28,0x64000)/x"));
        }
        write(&self.root.join("mac.json"), serde_json::to_vec(&answers).unwrap());
    }

    /// Both have startup files, and macOS was started from the drive.
    fn ready(self) -> (Pc, Home) {
        self.files(&self.drive(), "of the drive");
        self.files(&self.stick(), "of the stick");
        self.macos(true, Some(DRIVE), &[table(b"GPRW")]);
        let home = Home::open().unwrap();
        (self, home)
    }

    /// More answers of macOS beside those that are there.
    fn also(&self, more: &[(&str, &str)]) {
        let file = self.root.join("mac.json");
        let mut answers: BTreeMap<String, String> = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        answers.extend(more.iter().map(|(name, answer)| ((*name).to_owned(), (*answer).to_owned())));
        write(&file, serde_json::to_vec(&answers).unwrap());
    }

    fn answer(&self, name: &str) -> String {
        serde_json::from_slice::<BTreeMap<String, String>>(&fs::read(self.root.join("mac.json")).unwrap()).unwrap()[name].clone()
    }

    /// macOS hides the files on the drive until somebody types the password. `opens`: the partition is fine.
    fn closed(&self, opens: bool) {
        let (list, place) = (self.answer("diskutil list -plist"), self.drive().display().to_string());
        let hidden = list.replace(&place, "");
        let mount = "osascript -e do shell script \"/usr/sbin/diskutil mount disk0s1\" with prompt \"Hackbook wants to open the startup files of this PC.\" with administrator privileges";
        self.also(&[("diskutil list -plist", &hidden), (mount, "open"), ("open diskutil list -plist", if opens { &list } else { &hidden }),
            ("open diskutil info -plist disk0s1", &plist(&if opens { format!("<dict><key>MountPoint</key><string>{place}</string></dict>") } else { "<dict/>".into() }))]);
        let _ = fs::remove_file(self.root.join("mac.open"));
    }

    fn config(&self, place: &Path) -> String {
        fs::read_to_string(place.join("EFI/OC/config.plist")).unwrap()
    }

    /// The table and its patch are there and on.
    fn sleeps(&self, place: &Path) -> bool {
        matches!(self.asleep(place), Asleep::InUse(plan) if plan.patches.len() == 1)
    }

    fn asleep(&self, place: &Path) -> Asleep {
        let desk = Desk::default();
        desk.open_used(place, "", "", false).unwrap();
        desk.asleep().unwrap()
    }

    /// The repair for sleep is in the files, but switched off, as a build in Windows or Linux leaves it.
    fn waits(&self, place: &Path) {
        let hackbook_types::AcpiPlan { tables, patches, .. } = hackbook_acpi::stay_asleep(&[hackbook_acpi::RawTable(table(b"GPRW"))]).unwrap().unwrap();
        let desk = Desk::default();
        desk.open_used(place, "", "", false).unwrap();
        desk.keep_asleep(&hackbook_types::AcpiPlan { tables, patches, ..Default::default() }).unwrap();
        desk.save_plain("Made up").unwrap();
        let on = self.config(place);
        assert_eq!(on.matches("<true/>").count(), 2, "{on}");
        write(&place.join("EFI/OC/config.plist"), on.replace("<true/>", "<false/>"));
        assert!(matches!(self.asleep(place), Asleep::Waiting(_)));
    }

    /// macOS Sequoia: something on USB wakes the PC, and nobody gets the tables of the firmware.
    fn restless(&self, stick: bool, from: &str) {
        self.macos(stick, Some(from), &[]);
        self.also(&[("pmset -g log", WOKE), (TABLES, &plist("<array><dict><key>IOClass</key><string>AppleACPIPlatformExpert</string></dict></array>"))]);
    }

    /// Every file below a folder, byte by byte.
    fn all(&self, place: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut found = BTreeMap::new();
        let mut folders = vec![place.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() { folders.push(path) } else { found.insert(path.clone(), fs::read(path).unwrap()); }
            }
        }
        found
    }
}

/// OpenCore has renamed the methods in the running macOS, so nobody can make the same table from its tables again.
#[test]
fn the_sleep_that_helped_goes_on_the_drive() {
    let Some(pc) = pc("the_sleep_that_helped_goes_on_the_drive") else { return };
    let (pc, home) = pc.ready();
    let before = pc.config(&pc.drive());
    home.look();
    home.repair(Problem::Sleep);
    let done = home.change(Problem::Sleep, Change::StayAsleep).unwrap();
    assert!(done.stick && done.place == STICK && pc.sleeps(&pc.stick()) && pc.config(&pc.drive()) == before);
    let own = fs::read(pc.stick().join("EFI/OC/ACPI/SSDT-PRW.aml")).unwrap();
    pc.macos(true, Some(STICK), &[table(b"XPRW"), own.clone()]);
    home.look();
    assert_eq!(home.asleep(), Err(NoRepair::Nothing));
    let view = home.repair(Problem::Sleep);
    assert_eq!((view.title.as_str(), &view.cards[0].act), ("Did it help?", &Do::Drive));
    let saved = home.known();
    // An older Hackbook has not kept the table. Then the stick still has it.
    for keeps_table in [true, false] {
        pc.files(&pc.drive(), "of the drive");
        let _ = fs::remove_dir_all(pc.drive().join("EFI/OC/ACPI"));
        let mut known = saved.clone();
        if !keeps_table {
            known.tries.get_mut(&Problem::Sleep).unwrap()[0].plan = None;
        }
        home.keep(&known).unwrap();
        home.change_drive(Problem::Sleep).unwrap();
        assert!(pc.sleeps(&pc.drive()) && fs::read(pc.drive().join("EFI/OC/ACPI/SSDT-PRW.aml")).unwrap() == own, "{keeps_table}");
        let patches = |place: &Path| pc.config(place).split("<key>Patch</key>").nth(1).unwrap().split("</array>").next().unwrap().split_whitespace().collect::<String>();
        assert_eq!(patches(&pc.drive()), patches(&pc.stick()), "{keeps_table}");
    }
}

/// The whole way in macOS Sequoia, which does not give out the tables. The build has left the repair in the files.
#[test]
fn a_waiting_repair_for_sleep_is_switched_on() {
    let Some(pc) = pc("a_waiting_repair_for_sleep_is_switched_on") else { return };
    let (pc, home) = pc.ready();
    [pc.stick(), pc.drive()].iter().for_each(|place| pc.waits(place));
    pc.restless(true, DRIVE);
    home.look();
    assert_eq!(home.asleep(), Err(NoRepair::NotGiven));
    let (drive, stick) = (pc.all(&pc.drive()), pc.all(&pc.stick()));
    let view = home.repair(Problem::Sleep);
    assert_eq!((view.cards.len(), &view.cards[0].act, view.cards[0].button), (1, &Do::Change { change: Change::StayAsleep }, "Put on the Stick..."));
    let done = home.change(Problem::Sleep, Change::StayAsleep).unwrap();
    assert!(pc.sleeps(&pc.stick()) && pc.all(&pc.drive()) == drive);
    // Two words are other ones, and nothing else on the stick.
    let now = pc.all(&pc.stick());
    let config = pc.stick().join("EFI/OC/config.plist");
    assert!(now.keys().eq(stick.keys()) && now.iter().all(|(path, bytes)| *path == config || stick[path] == *bytes));
    let old = String::from_utf8(stick[&config].clone()).unwrap();
    assert_eq!((old.matches("<false/>").count() - pc.config(&pc.stick()).matches("<false/>").count(), old.replace("<false/>", "<true/>")), (2, pc.config(&pc.stick()).replace("<false/>", "<true/>")));
    home.forget_gone();
    assert_eq!(home.known().tries[&Problem::Sleep], [done]);

    // It did not help: the files are exactly those from before. The question is gone, and the change is offered again.
    home.solved(Problem::Sleep, false).unwrap();
    assert_eq!(pc.all(&pc.stick()), stick);
    assert!(home.known().tries.is_empty() && home.repair(Problem::Sleep).cards.len() == 1);

    // It helped, so it goes on the drive too. There it only has to be switched on, or files from an older Hackbook get all of it.
    home.change(Problem::Sleep, Change::StayAsleep).unwrap();
    pc.restless(true, STICK);
    home.look();
    let saved = home.known();
    for (waits, keeps_plan) in [(true, true), (true, false), (false, true), (false, false)] {
        fs::remove_dir_all(pc.drive().join("EFI")).unwrap();
        pc.files(&pc.drive(), "of the drive");
        if waits {
            pc.waits(&pc.drive());
        }
        let mut known = saved.clone();
        if !keeps_plan {
            known.tries.get_mut(&Problem::Sleep).unwrap()[0].plan = None;
        }
        home.keep(&known).unwrap();
        home.change_drive(Problem::Sleep).unwrap();
        assert!(pc.sleeps(&pc.drive()), "{waits} {keeps_plan}");
        home.change_drive(Problem::Sleep).unwrap();
        assert_eq!(pc.config(&pc.drive()).matches("SSDT-PRW.aml").count(), 1);
    }
    // Something still wakes the PC. The repair is in use, so it is not offered again, and not on the drive alone either.
    home.solved(Problem::Sleep, true).unwrap();
    for stick in [true, false] {
        pc.restless(stick, DRIVE);
        home.look();
        let view = home.repair(Problem::Sleep);
        assert!(view.cards.is_empty() && view.text.contains("set to keep it asleep already"), "{}", view.text);
        assert_eq!(home.change(Problem::Sleep, Change::StayAsleep).unwrap_err().title, "The files have this change already");
    }
}

/// Somebody has put the files from before back. The table is still in the folder, but it is off, so nobody is asked about it.
#[test]
fn a_repair_for_sleep_that_is_off_again_is_no_question() {
    let Some(pc) = pc("a_repair_for_sleep_that_is_off_again_is_no_question") else { return };
    let (pc, home) = pc.ready();
    pc.waits(&pc.stick());
    let old = pc.config(&pc.stick());
    pc.restless(true, DRIVE);
    home.repair(Problem::Sleep);
    home.change(Problem::Sleep, Change::StayAsleep).unwrap();
    write(&pc.stick().join("EFI/OC/config.plist"), old);
    home.forget_gone();
    assert!(home.known().tries.is_empty() && !home.repair(Problem::Sleep).asks);
}

/// Neither the files nor macOS have what is needed. Then there is no button, and the way that works is there instead.
#[test]
fn a_repair_for_sleep_that_can_not_work_is_not_offered() {
    let Some(pc) = pc("a_repair_for_sleep_that_can_not_work_is_not_offered") else { return };
    let (pc, home) = pc.ready();
    let look = |stick: bool| {
        pc.restless(stick, DRIVE);
        home.look();
        home.repair(Problem::Sleep)
    };
    let change = || home.change(Problem::Sleep, Change::StayAsleep).unwrap_err();
    let agent = || home.plan(&Wish::Repair { problem: Problem::Sleep, what: "stayAsleep".into() }).err().unwrap();
    let before = [pc.all(&pc.drive()), pc.all(&pc.stick())];
    for stick in [true, false] {
        let view = look(stick);
        assert!(view.cards.is_empty() && view.text.contains("does not give out"), "{}", view.text);
        let steps = view.steps.iter().map(|step| format!("{} {}", step.title, step.detail)).collect::<String>();
        assert!(["Windows or Linux", "1.5.0 or newer", "USB stick", "look here again", "F12", "not in the menu of OpenCore"].iter().all(|word| steps.contains(word)), "{steps}");
        // An old window can still ask for it. Nobody has read any tables, so nobody says that nothing is in them.
        let refused = change();
        assert_eq!(refused.title, "This macOS does not give out what is needed");
        assert!(refused.body.contains("1.5.0 or newer") && refused.body.contains("not in the menu of OpenCore") && !refused.body.contains("found nothing"));
        assert!(agent().title == "This repair is not offered now" && agent().body.contains("does not give out") && agent().body.contains("find_repair"), "{}", agent().body);
    }
    // Tables that were really read, and have nothing.
    pc.also(&[(TABLES, &plist(&format!("<array><dict><key>ACPI Tables</key><dict><key>DSDT</key><data>{}</data></dict></dict></array>", base64(&table(b"ABCD")))))]);
    home.look();
    assert!(home.repair(Problem::Sleep).text.contains("no switch for it") && change().title == "This PC needs another repair");
    // Older versions give them out, so files from an older Hackbook get the repair as before.
    pc.also(&[(TABLES, &plist(&format!("<array><dict><key>ACPI Tables</key><dict><key>DSDT</key><data>{}</data></dict></dict></array>", base64(&table(b"GPRW")))))]);
    assert_eq!(home.repair(Problem::Sleep).cards.len(), 1);

    // The files on the drive are closed. Nobody is asked for a password, and nothing is said that nobody knows.
    look(false);
    pc.waits(&pc.drive());
    pc.closed(true);
    let view = home.repair(Problem::Sleep);
    assert!(view.cards.is_empty() && view.text.contains("are closed") && !pc.root.join("mac.open").exists(), "{}", view.text);
    assert!(agent().body.contains("are closed"));
    home.open_files(&Desk::default()).unwrap();
    assert_eq!(home.repair(Problem::Sleep).cards[0].button, "Change the Files...");
    assert_eq!([pc.all(&pc.stick())], before[1..]);
}

/// macOS did give out tables, but nobody can read them. A build may refuse the same ones, so nothing is promised.
#[test]
fn tables_that_are_damaged_are_called_so() {
    let Some(pc) = pc("tables_that_are_damaged_are_called_so") else { return };
    let (pc, home) = pc.ready();
    let damaged = || {
        pc.macos(false, Some(DRIVE), &[table(b"GPRW")[..40].to_vec()]);
        pc.also(&[("pmset -g log", WOKE)]);
        home.look();
    };
    damaged();
    let before = pc.all(&pc.drive());
    assert_eq!(home.asleep(), Err(NoRepair::NotReadable));
    let view = home.repair(Problem::Sleep);
    assert!(view.cards.is_empty() && view.text.contains("damaged or unusual") && !view.text.contains("does not give out") && !view.text.contains("no switch"), "{}", view.text);
    let last = view.steps.last().unwrap();
    assert!(view.steps.len() == 4 && last.title.starts_with("Or build") && last.detail.contains("Perhaps") && last.detail.contains("not in the menu of OpenCore"), "{}", last.detail);
    let refused = home.change(Problem::Sleep, Change::StayAsleep).unwrap_err();
    assert_eq!(refused.title, "Hackbook can't read the hardware tables of this PC");
    assert!(refused.body.contains("Perhaps") && !refused.body.contains("only Windows and Linux"));
    let agent = home.plan(&Wish::Repair { problem: Problem::Sleep, what: "stayAsleep".into() }).err().unwrap();
    assert!(agent.body.contains("damaged or unusual"), "{}", agent.body);
    assert_eq!(pc.all(&pc.drive()), before);
    // What waits in the files needs no tables, and as long as the files are closed it can be there.
    pc.waits(&pc.drive());
    assert_eq!(home.repair(Problem::Sleep).cards.len(), 1);
    pc.closed(true);
    let view = home.repair(Problem::Sleep);
    assert!(view.cards.is_empty() && view.text.contains("are closed"), "{}", view.text);
}

/// Somebody has removed the table that waited. Its patches are off and do nothing, so the way is the one of old files.
#[test]
fn patches_without_the_table_are_not_in_the_way() {
    let Some(pc) = pc("patches_without_the_table_are_not_in_the_way") else { return };
    let (pc, home) = pc.ready();
    pc.waits(&pc.stick());
    let desk = Desk::default();
    desk.open_used(&pc.stick(), "", "", false).unwrap();
    desk.edit(&hackbook_efi::Edit::Remove { path: desk.way_to("ACPI/Add/0").unwrap() }).unwrap();
    desk.save_plain("Tidied").unwrap();
    assert!(!pc.stick().join("EFI/OC/ACPI/SSDT-PRW.aml").exists() && pc.config(&pc.stick()).contains("GPRW to XPRW"));
    pc.restless(true, DRIVE);
    home.look();
    let view = home.repair(Problem::Sleep);
    assert!(view.cards.is_empty() && view.text.contains("does not give out"), "{}", view.text);
    // An older macOS gives out the tables.
    pc.macos(true, Some(DRIVE), &[table(b"GPRW")]);
    let before = pc.all(&pc.stick());
    assert_eq!(home.repair(Problem::Sleep).cards.len(), 1);
    home.change(Problem::Sleep, Change::StayAsleep).unwrap();
    assert!(pc.sleeps(&pc.stick()));
    assert_eq!(pc.config(&pc.stick()).matches("GPRW to XPRW").count(), 1);
    home.solved(Problem::Sleep, false).unwrap();
    assert_eq!(pc.all(&pc.stick()), before);
}

/// The table without its patch would do harm. Hackbook neither completes nor removes what somebody has changed by hand.
#[test]
fn a_part_of_the_repair_for_sleep_stays_as_it_is() {
    let Some(pc) = pc("a_part_of_the_repair_for_sleep_stays_as_it_is") else { return };
    let (pc, home) = pc.ready();
    pc.waits(&pc.stick());
    let old = pc.config(&pc.stick());
    let half = old.replacen("<false/>", "<true/>", 1);
    let gone = old.replace("XPRW", "ZZZZ").replace("R1BSV", "R1BSW");
    assert!(half != old && gone != old);
    // macOS gives the tables here, and even that is no reason to add a second one.
    pc.also(&[("pmset -g log", WOKE)]);
    for config in [half, gone] {
        write(&pc.stick().join("EFI/OC/config.plist"), &config);
        home.look();
        let before = pc.all(&pc.stick());
        let view = home.repair(Problem::Sleep);
        let last = view.steps.last().unwrap();
        assert!(view.cards.is_empty() && last.title.starts_with("Or build") && last.detail.contains("not in the menu of OpenCore") && last.detail.contains("1.5.0 or newer"), "{}", last.detail);
        let refused = home.change(Problem::Sleep, Change::StayAsleep).unwrap_err();
        assert!(refused.title == "Hackbook leaves these files as they are" && refused.body.contains("build again"), "{}", refused.body);
        assert_eq!(pc.all(&pc.stick()), before);
    }
    // The same on the drive, after the change has helped on the stick.
    write(&pc.stick().join("EFI/OC/config.plist"), old);
    home.repair(Problem::Sleep);
    home.change(Problem::Sleep, Change::StayAsleep).unwrap();
    pc.waits(&pc.drive());
    write(&pc.drive().join("EFI/OC/config.plist"), pc.config(&pc.drive()).replacen("<false/>", "<true/>", 1));
    let before = pc.all(&pc.drive());
    assert_eq!(home.change_drive(Problem::Sleep).unwrap_err().title, "Hackbook leaves these files as they are");
    assert_eq!(pc.all(&pc.drive()), before);
}

/// An agent gets the same: only the stick first, then the drive.
#[test]
fn an_agent_switches_the_waiting_repair_on() {
    let Some(pc) = pc("an_agent_switches_the_waiting_repair_on") else { return };
    let (pc, home) = pc.ready();
    [pc.stick(), pc.drive()].iter().for_each(|place| pc.waits(place));
    let sleep = |what: &str| home.plan(&Wish::Repair { problem: Problem::Sleep, what: what.into() }).unwrap();
    pc.restless(true, DRIVE);
    home.look_again();
    let (before, plan) = (pc.all(&pc.stick()), sleep("stayAsleep"));
    assert!(plan.changes.len() == 2 && pc.all(&pc.stick()) == before, "{:?}", plan.changes);
    home.act(&plan).unwrap();
    assert!(pc.sleeps(&pc.stick()) && !pc.sleeps(&pc.drive()));
    pc.restless(true, STICK);
    home.look_again();
    home.act(&sleep("onTheDrive")).unwrap();
    assert!(pc.sleeps(&pc.drive()));
}

#[test]
fn opencore_goes_in_front_on_the_drive_only() {
    let Some(pc) = pc("opencore_goes_in_front_on_the_drive_only") else { return };
    let (pc, home) = pc.ready();
    let before = pc.config(&pc.stick());
    home.look();
    home.repair(Problem::Windows);
    let done = home.change(Problem::Windows, Change::First).unwrap();
    assert!(!done.stick && done.drive == "WD Blue SN570" && pc.config(&pc.stick()) == before);
    let config = pc.config(&pc.drive());
    assert!(config.contains("<string>Full</string>") && config.contains("<true/>") && !config.contains("<false/>"), "{config}");
    // Without files on the drive it is refused.
    fs::remove_dir_all(pc.drive().join("EFI")).unwrap();
    pc.macos(true, Some(STICK), &[]);
    assert_eq!(home.change(Problem::Windows, Change::First).unwrap_err().title, "The drive has no startup files yet");
    assert_eq!(pc.config(&pc.stick()), before);
}

/// The person has agreed to one place, and the stick has come or gone since then.
#[test]
fn a_change_goes_only_where_the_page_said() {
    let Some(pc) = pc("a_change_goes_only_where_the_page_said") else { return };
    let (pc, home) = pc.ready();
    let before = [pc.config(&pc.drive()), pc.config(&pc.stick())];
    let same = || [pc.config(&pc.drive()), pc.config(&pc.stick())] == before;
    let change = || home.change(Problem::Sleep, Change::StayAsleep);
    home.repair(Problem::Sleep);
    pc.macos(false, Some(DRIVE), &[table(b"GPRW")]);
    assert_eq!(change().unwrap_err().title, "SanDisk Ultra is not there any more");
    assert!(same());
    home.repair(Problem::Sleep);
    pc.macos(true, Some(DRIVE), &[table(b"GPRW")]);
    assert_eq!(change().unwrap_err().title, "There is a USB stick now");
    assert!(same() && home.known().tries.is_empty());
    // The page is there anew.
    home.repair(Problem::Sleep);
    assert!(change().unwrap().stick && !same());
}

#[test]
fn a_setting_for_the_sound_that_did_not_help() {
    let Some(pc) = pc("a_setting_for_the_sound_that_did_not_help") else { return };
    let (pc, home) = pc.ready();
    let tried = Try { change: Change::Sound { number: 11 }, at: 5, stick: true, drive: "SanDisk Ultra".into(), place: String::new(), failed: false, plan: None };
    home.change_known(|known| known.tries.insert(Problem::Sound, vec![tried]).map_or((), drop)).unwrap();
    home.solved(Problem::Sound, false).unwrap();
    let known = home.known();
    assert!(known.tries[&Problem::Sound][0].failed && !known.told[&Id::Sound].works);
    let view = home.repair(Problem::Sound);
    // macOS runs without it, so nobody knows if it works.
    assert!(!view.asks && view.said_no && !view.drive, "{}", view.title);
    // It works after all, for example in another socket. The change has to go on the drive like after a first yes.
    pc.macos(true, Some(STICK), &[]);
    home.look();
    let view = home.repair(Problem::Sound);
    assert!(!view.asks && view.said_no && view.drive);
    let sound = "<dict><key>DeviceProperties</key><dict><key>Add</key><dict><key>PciRoot(0x0)/Pci(0x1f,0x3)</key><dict><key>layout-id</key><data>AQAAAA==</data></dict></dict></dict>";
    write(&pc.drive().join("EFI/OC/config.plist"), pc.config(&pc.drive()).replacen("<dict>", sound, 1));
    home.change_drive(Problem::Sound).unwrap();
    assert!(pc.config(&pc.drive()).contains("CwAAAA=="), "number 11 is on the drive");
    // The same answer can come from the music on the first page.
    home.tell(Id::Sound, true).unwrap();
    let view = home.repair(Problem::Sound);
    assert!(view.asks && view.drive && !view.said_no, "{}", view.title);
    home.solved(Problem::Sound, true).unwrap();
    assert!(home.known().tries.is_empty() && !home.repair(Problem::Sound).said_no);
}

#[test]
fn the_files_of_the_stick_go_on_the_drive() {
    let Some(pc) = pc("the_files_of_the_stick_go_on_the_drive") else { return };
    let (pc, home) = pc.ready();
    write(&pc.drive().join("EFI/Microsoft/Boot/BCD"), "Windows");
    let start = |place: &Path| fs::read_to_string(place.join("EFI/OC/OpenCore.efi")).unwrap();
    home.look();
    assert_eq!(home.update_drive().unwrap_err().title, "Start macOS from the stick first");
    assert_eq!(start(&pc.drive()), "MZ of the drive");
    pc.macos(true, Some(STICK), &[]);
    home.look();
    // A change after this start: nobody knows yet if macOS starts with it.
    let stick = || {
        let desk = Desk::default();
        home.open_files(&desk).unwrap();
        home.backups(&desk).unwrap().stick.unwrap().started
    };
    assert_eq!(stick(), Some(true));
    let mut booted = home.last().booted.unwrap();
    home.seen.lock().unwrap().as_mut().unwrap().booted = Some(booted - 120);
    write(&pc.stick().join("EFI/OC/config.plist"), pc.config(&pc.stick()).replace("<key>ACPI</key>", "<key>DeviceProperties</key><dict><key>Add</key><dict><key>PciRoot(0x0)/Pci(0x1f,0x3)</key><dict><key>layout-id</key><data>CwAAAA==</data></dict></dict></dict><key>ACPI</key>"));
    home.change(Problem::Sound, Change::Sound { number: 12 }).unwrap();
    assert_eq!((stick(), home.update_drive().unwrap_err().title.as_str()), (Some(false), "Start macOS from the stick first"));
    assert_eq!(start(&pc.drive()), "MZ of the drive");
    booted += 120;
    home.seen.lock().unwrap().as_mut().unwrap().booted = Some(booted);
    assert_eq!(stick(), Some(true));
    // The drive goes on putting OpenCore in front of Windows.
    home.change(Problem::Windows, Change::First).unwrap();
    home.update_drive().unwrap();
    assert!(pc.config(&pc.drive()).contains("<string>Full</string>") && pc.config(&pc.stick()).contains("<string>Disabled</string>"));
    assert_eq!((start(&pc.drive()), start(&pc.stick())), ("MZ of the stick".into(), "MZ of the stick".into()));
    assert_eq!(fs::read_to_string(pc.drive().join("EFI/Microsoft/Boot/BCD")).unwrap(), "Windows");
    let desk = Desk::default();
    home.open_files(&desk).unwrap();
    let view = home.backups(&desk).unwrap();
    assert_eq!(view.list[1].title, "Before the files of the stick");
    assert_eq!(view.stick.map(|stick| (stick.same, stick.started)), Some((true, Some(true))));
}

/// Without `boot-path` nobody knows which files were used, and Hackbook must not say that they were not.
#[test]
fn a_start_that_nobody_can_place() {
    let Some(pc) = pc("a_start_that_nobody_can_place") else { return };
    let (pc, home) = pc.ready();
    home.look();
    home.repair(Problem::Sleep);
    home.change(Problem::Sleep, Change::StayAsleep).unwrap();
    pc.macos(true, None, &[table(b"XPRW")]);
    home.look();
    let view = home.repair(Problem::Sleep);
    assert_eq!((view.title.as_str(), &view.cards[0].act), ("Did it help?", &Do::Drive));
    let desk = Desk::default();
    home.open_files(&desk).unwrap();
    let view = home.backups(&desk).unwrap();
    assert!(view.list.iter().all(|one| one.started != Some(false)) && view.stick.unwrap().started.is_none());
}

/// Only files that Hackbook knows have a version, and those of this test are made up.
#[test]
fn the_opencore_in_the_files_is_seen_anew() {
    let Some(pc) = pc("the_opencore_in_the_files_is_seen_anew") else { return };
    let (pc, home) = pc.ready();
    home.look();
    home.change_known(|known| known.in_files = Some(InFiles { opencore: newest_opencore(), at: u64::MAX })).unwrap();
    let waits = |home: &Home| home.ready()[0].text.contains("Restart once");
    home.seen.lock().unwrap().as_mut().unwrap().opencore = Some("1.0.0".into());
    assert!(waits(&home));
    // Files from elsewhere say nothing about those of this PC.
    let desk = Desk::default();
    pc.files(&pc.root.join("other"), "from elsewhere");
    desk.open_folder(&pc.root.join("other")).unwrap();
    assert!(!home.has_used(&desk));
    home.open_files(&desk).unwrap();
    assert!(home.has_used(&desk) && !waits(&home));
}

/// The values from before come back for each power source, whatever the person answers and whoever refuses the password.
#[test]
fn hibernation_goes_off_and_comes_back() {
    let Some(pc) = pc("hibernation_goes_off_and_comes_back") else { return };
    let (pc, home) = pc.ready();
    let custom = |[mode, standby, charger]: [u8; 3]| format!("Battery Power:\n standbydelaylow      10800\n standby              {standby}\n hibernatemode        {mode}\nAC Power:\n standby              0\n hibernatemode        {charger}\n");
    let (on, off) = (custom([25, 1, 3]), custom([0, 0, 0]));
    let script = |settings: &str| format!("osascript -e do shell script \"/usr/bin/pmset {settings}\" with prompt \"Hackbook wants to change how this PC sleeps.\" with administrator privileges");
    let (change, back) = (script("-b hibernatemode 0 standby 0 -c hibernatemode 0"), script("-b hibernatemode 25 standby 1 -c hibernatemode 3"));
    pc.also(&[("pmset -g custom", &on), ("sysctl -n kern.boottime", "{ sec = 1000, usec = 1 } Thu")]);
    let before = [pc.config(&pc.drive()), pc.config(&pc.stick())];
    home.look();
    assert_eq!(home.hibernation(Answer::Undo).unwrap_err().title, "There is nothing to undo");
    assert!(home.repair(Problem::Sleep).no_wake);
    assert_eq!(home.no_wake().cards.len(), 1);
    // The password was not typed, so nothing is remembered as changed.
    assert_eq!(home.hibernation(Answer::TurnOff).unwrap_err().title, "The sleep settings were not changed");
    assert_eq!(home.known().no_hibernation, None);
    pc.also(&[(&change, "off"), ("off pmset -g custom", &off)]);
    home.hibernation(Answer::TurnOff).unwrap();
    let kept = home.known().no_hibernation.unwrap();
    assert_eq!(serde_json::to_string(&kept.before).unwrap(), r#"{"battery":{"hibernatemode":25,"standby":1},"charger":{"hibernatemode":3}}"#);
    assert!(home.repair(Problem::Sleep).waits);
    // The password for the way back was not typed: the change and its way back are both still there.
    assert!(home.hibernation(Answer::DidNotHelp).is_err());
    assert_eq!(home.known().no_hibernation, Some(kept));
    pc.also(&[(&back, "on"), ("on pmset -g custom", &on)]);
    home.hibernation(Answer::DidNotHelp).unwrap();
    assert_eq!(home.no_wake().title, "Something else keeps it from waking up");
    // Once more, and this time it helps. Undo is still there after that.
    home.hibernation(Answer::TurnOff).unwrap();
    home.hibernation(Answer::Helped).unwrap();
    assert!(home.repair(Problem::Sleep).cards.iter().any(|card| card.act == Do::Undo));
    home.hibernation(Answer::Undo).unwrap();
    assert_eq!(home.known().no_hibernation, None);
    assert!(home.repair(Problem::Sleep).cards.is_empty());
    assert_eq!([pc.config(&pc.drive()), pc.config(&pc.stick())], before);
}

/// An update of macOS turns one setting on again, and the person changes it once more. Undo still knows all values from the
/// beginning. A macOS that takes only one of them says so, and Undo is there for that one.
#[test]
fn a_second_change_forgets_nothing_of_the_first() {
    let Some(pc) = pc("a_second_change_forgets_nothing_of_the_first") else { return };
    let (pc, home) = pc.ready();
    let custom = |[mode, standby]: [u8; 2]| format!("AC Power:\n standby              {standby}\n hibernatemode        {mode}\n");
    let script = |settings: &str| format!("osascript -e do shell script \"/usr/bin/pmset {settings}\" with prompt \"Hackbook wants to change how this PC sleeps.\" with administrator privileges");
    let (both, one, back) = (script("-c hibernatemode 0 standby 0"), script("-c standby 0"), script("-c hibernatemode 25 standby 1"));
    let undo = |home: &Home| home.repair(Problem::Sleep).cards.iter().filter(|card| card.act == Do::Undo).map(|card| card.title.clone()).collect::<Vec<_>>();
    // macOS takes only the first one.
    pc.also(&[("pmset -g custom", &custom([25, 1])), (&both, "half"), ("half pmset -g custom", &custom([0, 1])), ("sysctl -n kern.boottime", "{ sec = 1000, usec = 1 } Thu")]);
    home.look();
    assert_eq!(home.hibernation(Answer::TurnOff).unwrap_err().title, "Only a part of the sleep settings was changed");
    assert_eq!(undo(&home), ["Only a part of the change is left"]);
    assert_eq!(home.no_wake().cards.len(), 2);
    let first = home.known().no_hibernation.unwrap().before;
    // The same is on the PC after an update has turned one of them on again. A refused password changes nothing.
    assert_eq!(home.hibernation(Answer::TurnOff).unwrap_err().title, "The sleep settings were not changed");
    assert_eq!(home.known().no_hibernation.unwrap().before, first);
    pc.also(&[(&one, "off"), ("off pmset -g custom", &custom([0, 0]))]);
    home.hibernation(Answer::TurnOff).unwrap();
    assert_eq!((undo(&home), home.known().no_hibernation.unwrap().before), (vec!["macOS sleeps without hibernating".to_owned()], first));
    pc.also(&[(&back, "on"), ("on pmset -g custom", &custom([25, 1]))]);
    home.hibernation(Answer::Undo).unwrap();
    assert_eq!((home.known().no_hibernation, undo(&home).len()), (None, 0));
}

/// An agent gets the same as the buttons, and its code belongs to exactly what the person has seen.
#[test]
fn an_agent_does_what_the_buttons_do() {
    let Some(pc) = pc("an_agent_does_what_the_buttons_do") else { return };
    let (pc, home) = pc.ready();
    let macos = |stick: bool, from: &str, table: Vec<u8>| {
        pc.macos(stick, Some(from), &[table]);
        pc.also(&[("pmset -g log", WOKE)]);
    };
    macos(true, DRIVE, table(b"GPRW"));
    let before = [pc.config(&pc.drive()), pc.config(&pc.stick())];
    let same = || [pc.config(&pc.drive()), pc.config(&pc.stick())] == before;
    let sleep = |what: &str| Wish::Repair { problem: Problem::Sleep, what: what.into() };
    let code = |wish: &Wish| home.plan(wish).unwrap().code;
    let refused = |wish: &Wish| home.plan(wish).err().unwrap().title;
    home.look_again();
    let plan = home.plan(&sleep("stayAsleep")).unwrap();
    assert!(plan.place.as_deref() == Some("SanDisk Ultra") && !plan.changes.is_empty() && !plan.password && same());
    home.look_again();
    assert_eq!(code(&sleep("stayAsleep")), plan.code);
    // Other files, another start and no stick: each time the person has seen something else.
    let kept = pc.config(&pc.stick());
    write(&pc.stick().join("EFI/OC/config.plist"), kept.replace("<false/>", "<true/>"));
    assert_ne!(code(&sleep("stayAsleep")), plan.code);
    write(&pc.stick().join("EFI/OC/config.plist"), kept);
    assert_eq!(code(&sleep("stayAsleep")), plan.code);
    macos(false, DRIVE, table(b"GPRW"));
    let on_drive = home.plan(&sleep("stayAsleep")).unwrap();
    assert!(on_drive.code != plan.code && on_drive.place.as_deref() == Some("WD Blue SN570") && same());
    macos(true, DRIVE, table(b"GPRW"));
    pc.also(&[("sysctl -n kern.boottime", &format!("{{ sec = {}, usec = 1 }} Thu", RealHost.now() - 5000))]);
    home.look_again();
    let plan = home.plan(&sleep("stayAsleep")).unwrap();
    assert!(plan.code != on_drive.code && same());
    // Nothing is offered that the page does not have.
    for what in ["onTheDrive", "sound:11", "openCoreFirst", ""] {
        assert_eq!(refused(&sleep(what)), "This repair is not offered now", "{what}");
    }
    assert_eq!(refused(&Wish::Tell { about: About::Sleep, works: true }), "There is no question about this now");

    home.act(&plan).unwrap();
    assert!(pc.sleeps(&pc.stick()) && pc.config(&pc.drive()) == before[0]);
    assert_eq!(refused(&sleep("stayAsleep")), "This repair is not offered now");
    assert_eq!(home.tried(Problem::Sleep)[0], Tried { what: "stayAsleep".into(), when: "today".into(), place: Some("SanDisk Ultra".into()), helped: None });
    // It can't have helped before a start with it, and after that it has to go on the drive too.
    let helped = Wish::Tell { about: About::Sleep, works: true };
    assert_eq!(refused(&helped), "macOS does not run with the change yet");
    macos(true, STICK, table(b"XPRW"));
    home.look_again();
    assert_eq!(refused(&helped), "The change is only on the stick");
    let plan = home.plan(&sleep("onTheDrive")).unwrap();
    assert!(plan.place.as_deref() == Some("WD Blue SN570") && pc.config(&pc.drive()) == before[0]);
    home.act(&plan).unwrap();
    assert!(pc.sleeps(&pc.drive()) && home.tried(Problem::Sleep).is_empty());

    // A change that did not help goes back.
    let (first, now) = (Wish::Repair { problem: Problem::Windows, what: "openCoreFirst".into() }, pc.config(&pc.drive()));
    home.act(&home.plan(&first).unwrap()).unwrap();
    assert_ne!(pc.config(&pc.drive()), now);
    let no = Wish::Tell { about: About::Windows, works: false };
    let plan = home.plan(&no).unwrap();
    assert!(plan.place.is_some() && pc.config(&pc.drive()) != now);
    home.act(&plan).unwrap();
    assert_eq!((pc.config(&pc.drive()), refused(&no).as_str()), (now, "There is no question about this now"));

    // What only the person knows. A second answer has another code.
    let account = Wish::Tell { about: About::Account, works: true };
    let plan = home.plan(&account).unwrap();
    assert!(!home.known().told.contains_key(&Id::Account));
    home.act(&plan).unwrap();
    assert!(home.known().told[&Id::Account].works && code(&account) != plan.code);
    assert_eq!(refused(&Wish::Tell { about: About::Start, works: true }), "Hackbook knows this already");
}

/// Both ways between the stick and the drive, only when the page has a button for it.
#[test]
fn an_agent_copies_between_stick_and_drive() {
    let Some(pc) = pc("an_agent_copies_between_stick_and_drive") else { return };
    let (pc, home) = pc.ready();
    let start = |place: &Path| fs::read_to_string(place.join("EFI/OC/OpenCore.efi")).unwrap();
    home.look_again();
    assert_eq!(home.plan(&Wish::Drive).err().unwrap().title, "Start macOS from the stick first");
    let plan = home.plan(&Wish::Stick).unwrap();
    assert_eq!((plan.title.as_str(), plan.place.as_deref(), start(&pc.stick()).as_str()), ("Put the files of WD Blue SN570 on SanDisk Ultra", Some("SanDisk Ultra"), "MZ of the stick"));
    pc.files(&pc.drive(), "of the drive, changed");
    assert_ne!(home.plan(&Wish::Stick).unwrap().code, plan.code);
    pc.macos(true, Some(STICK), &[]);
    home.look_again();
    let plan = home.plan(&Wish::Drive).unwrap();
    assert_eq!(start(&pc.drive()), "MZ of the drive, changed");
    home.act(&plan).unwrap();
    assert_eq!(start(&pc.drive()), "MZ of the stick");
    assert_eq!([Wish::Drive, Wish::Stick].map(|wish| home.plan(&wish).err().unwrap().title), ["Both have the same files", "Both have the same files"]);
    pc.macos(false, Some(DRIVE), &[]);
    home.look_again();
    assert_eq!(home.plan(&Wish::Stick).err().unwrap().title, "The stick is not there");
}

/// The start menu of the stick waits for ever and it keeps a log, the drive does neither. Both still count as the same.
#[test]
fn the_wait_and_the_log_belong_to_stick_and_drive() {
    let Some(pc) = pc("the_wait_and_the_log_belong_to_stick_and_drive") else { return };
    let (pc, home) = pc.ready();
    let settings = |wait: u8, target: u8, more: &str| plist(&format!("<dict><key>Misc</key><dict><key>Boot</key><dict><key>ShowPicker</key><true/><key>Timeout</key><integer>{wait}</integer></dict><key>Debug</key><dict><key>Target</key><integer>{target}</integer></dict></dict>{more}</dict>"));
    let put = |place: &Path, config: &str| write(&place.join("EFI/OC/config.plist"), config);
    let look = || {
        let desk = Desk::default();
        home.open_files(&desk).unwrap();
        (home.backups(&desk).unwrap(), startup(&desk).unwrap(), desk)
    };
    let same = || look().0.stick.unwrap().same;
    put(&pc.stick(), &settings(0, 67, ""));
    let old = settings(9, 1, "");
    put(&pc.drive(), &old);
    pc.macos(true, Some(STICK), &[]);
    home.look_again();
    assert!(!same());

    // To the drive. A second time there is nothing to do.
    let plan = home.plan(&Wish::Drive).unwrap();
    assert!(plan.know.iter().any(|line| line.contains("20 seconds")));
    home.act(&plan).unwrap();
    assert_eq!((pc.config(&pc.drive()), pc.config(&pc.stick())), (settings(20, 3, ""), settings(0, 67, "")));
    let (view, page, desk) = look();
    assert!(view.stick.unwrap().same && page.wait == Some(20) && !page.logs);
    assert_eq!([Wish::Drive, Wish::Stick].map(|wish| home.plan(&wish).err().unwrap().title), ["Both have the same files", "Both have the same files"]);

    // The way back is exact.
    desk.restore(view.list[1].id.as_deref().unwrap()).unwrap();
    assert_eq!(pc.config(&pc.drive()), old);

    // The file on the stick has copied them, and macOS has written the settings in its own way. A real change still counts.
    let name = "<key>DeviceProperties</key><dict/>";
    put(&pc.drive(), &settings(20, 3, "").replace("><", ">\n  <"));
    fs::copy(pc.stick().join("EFI/OC/OpenCore.efi"), pc.drive().join("EFI/OC/OpenCore.efi")).unwrap();
    assert!(same());
    put(&pc.drive(), &settings(20, 3, name));
    assert!(!same());

    // Back to the stick, which waits and keeps logs again.
    home.act(&home.plan(&Wish::Stick).unwrap()).unwrap();
    assert_eq!((pc.config(&pc.stick()), pc.config(&pc.drive())), (settings(0, 67, name), settings(20, 3, name)));
    assert!(same());
    // What the person has chosen goes along.
    put(&pc.drive(), &settings(5, 65, ""));
    assert!(!same());
    home.update_stick(&look().2).unwrap();
    assert_eq!(pc.config(&pc.stick()), settings(5, 65, ""));

    // Also a menu or a log that is off. The person hears before that the stick is without it.
    let hears = |config: &str| {
        put(&pc.drive(), config);
        home.plan(&Wish::Stick).unwrap().know.join(" ")
    };
    let words = hears(&settings(20, 3, name));
    assert!(words.contains("the stick waits for ever") && words.contains("The stick writes a start log"), "{words}");
    let words = hears(&settings(20, 0, ""));
    assert!(words.contains("the stick waits for ever") && words.contains("The stick writes no start log"), "{words}");
    let no_menu = |wait, target| settings(wait, target, "").replace("<key>ShowPicker</key><true/>", "<key>ShowPicker</key><false/>");
    let words = hears(&no_menu(20, 3));
    assert!(words.contains("the stick shows none either") && !words.contains("for ever"), "{words}");
    home.update_stick(&look().2).unwrap();
    assert_eq!(pc.config(&pc.stick()), no_menu(0, 67));
    // With a seal the settings stay as they are.
    write(&pc.drive().join("EFI/OC/vault.plist"), "seal");
    let words = hears(&settings(20, 3, name));
    assert!(words.contains("exactly as they are") && !words.contains("for ever"), "{words}");
}

/// The settings for sleep: only what the page offers, and the password is macOS's own business.
#[test]
fn an_agent_changes_how_macos_sleeps() {
    let Some(pc) = pc("an_agent_changes_how_macos_sleeps") else { return };
    let (pc, home) = pc.ready();
    let custom = |mode: u8| format!("AC Power:\n hibernatemode        {mode}\n");
    let script = |mode: u8| format!("osascript -e do shell script \"/usr/bin/pmset -c hibernatemode {mode}\" with prompt \"Hackbook wants to change how this PC sleeps.\" with administrator privileges");
    pc.also(&[("pmset -g custom", &custom(3)), ("sysctl -n kern.boottime", "{ sec = 1000, usec = 1 } Thu")]);
    home.look_again();
    let wish = |what: &str| Wish::Repair { problem: Problem::Sleep, what: what.into() };
    let off = home.plan(&wish("noHibernation")).unwrap();
    assert!(off.password && off.place.is_none() && off.know.iter().any(|line| line.contains("hibernatemode")));
    let no = home.act(&off).unwrap_err();
    assert_eq!((no.kind, no.title.as_str()), (FailureKind::NoPassword, "The sleep settings were not changed"));
    assert!(home.tried(Problem::Sleep).is_empty());
    pc.also(&[(&script(0), "off"), ("off pmset -g custom", &custom(0)), (&script(3), "on"), ("on pmset -g custom", &custom(3))]);
    home.act(&home.plan(&wish("noHibernation")).unwrap()).unwrap();
    assert_eq!(home.tried(Problem::Sleep), [Tried { what: "noHibernation".into(), when: "today".into(), place: None, helped: None }]);
    assert_eq!(home.plan(&Wish::Tell { about: About::Sleep, works: true }).err().unwrap().title, "Nobody can say it yet");
    home.act(&home.plan(&wish("undoNoHibernation")).unwrap()).unwrap();
    assert!(home.tried(Problem::Sleep).is_empty() && home.plan(&wish("undoNoHibernation")).is_err());
}

/// Waits until the other one asks for the password.
fn window_opens(home: &Home, asks: &Path) {
    let end = Instant::now() + Duration::from_secs(20);
    while home.only_window().is_ok() {
        if Instant::now() > end {
            // Otherwise the other one waits for ever.
            fs::remove_file(asks).unwrap();
            panic!("nobody has kept the window for the password");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The window for the password is open for minutes. What the window and other agents do meanwhile is not lost, and nobody opens
/// a second one.
#[test]
fn nothing_is_lost_while_somebody_types_the_password() {
    let Some(pc) = pc("nothing_is_lost_while_somebody_types_the_password") else { return };
    let (pc, home) = pc.ready();
    let custom = |mode: u8| format!("AC Power:\n hibernatemode        {mode}\n");
    let script = |mode: u8| format!("osascript -e do shell script \"/usr/bin/pmset -c hibernatemode {mode}\" with prompt \"Hackbook wants to change how this PC sleeps.\" with administrator privileges");
    pc.also(&[("pmset -g custom", &custom(3)), ("sysctl -n kern.boottime", "{ sec = 1000, usec = 1 } Thu"), (&script(3), "on"), ("on pmset -g custom", &custom(3))]);
    home.look();
    let other = Home::open().unwrap();
    other.look();
    let asks = pc.root.join("mac.asks");
    let mut kept = 0;
    // First the person closes the window. Then they type the password, for the change and for the way back.
    for (answer, typed) in [(Answer::TurnOff, false), (Answer::TurnOff, true), (Answer::Undo, true)] {
        if typed {
            pc.also(&[(&script(0), "off"), ("off pmset -g custom", &custom(0))]);
        }
        write(&asks, "");
        std::thread::scope(|scope| {
            let waits = scope.spawn(|| home.hibernation(answer));
            window_opens(&other, &asks);
            assert_eq!(other.hibernation(Answer::TurnOff).unwrap_err().title, "macOS asks for the password already");
            other.repair(Problem::Windows);
            if kept == 0 {
                other.change(Problem::Windows, Change::First).unwrap();
            }
            other.tell([Id::Account, Id::Sound, Id::Start][kept], true).unwrap();
            fs::remove_file(&asks).unwrap();
            assert_eq!(waits.join().unwrap().is_ok(), typed);
        });
        kept += 1;
        let known = home.known();
        assert_eq!((known.told.len(), known.tries.len()), (kept, 1), "{answer:?}");
        assert_eq!(known.no_hibernation.is_some(), kept == 2, "{answer:?}");
    }
    // The same for the startup files, which are closed at first.
    pc.closed(true);
    write(&asks, "");
    std::thread::scope(|scope| {
        let waits = scope.spawn(|| home.folder_of_files());
        window_opens(&other, &asks);
        assert_eq!(other.folder_of_files().unwrap_err().title, "macOS asks for the password already");
        fs::remove_file(&asks).unwrap();
        assert_eq!(waits.join().unwrap(), Ok(pc.drive()));
    });
}

/// The window and several agents are programs of their own, and each of them looks and writes.
#[test]
fn everybody_remembers_at_the_same_time() {
    let Some(pc) = pc("everybody_remembers_at_the_same_time") else { return };
    let _pc = pc.ready();
    std::thread::scope(|scope| for part in 0..4 {
        scope.spawn(move || {
            let home = Home::open().unwrap();
            for at in 0..40 {
                home.change_known(|known| {
                    known.deeds += 1;
                    known.boots.push(Boot { at: part * 1000 + at, place: None });
                }).unwrap();
            }
        });
    });
    let known = Home::open().unwrap().known();
    assert_eq!((known.deeds, known.boots.len()), (160, 160));
}

/// The person has said yes once. After the change was taken back, the same code would do again what they did not want.
#[test]
fn a_code_works_only_once() {
    let Some(pc) = pc("a_code_works_only_once") else { return };
    let (pc, home) = pc.ready();
    let before = pc.config(&pc.drive());
    let first = Wish::Repair { problem: Problem::Windows, what: "openCoreFirst".into() };
    home.look_again();
    let (plan, late) = (home.plan(&first).unwrap(), home.plan(&first).unwrap());
    assert_eq!(plan.code, late.code);
    home.act(&plan).unwrap();
    // Another agent had the same plan, and the first one was faster.
    assert_eq!(home.act(&late).unwrap_err().title, "Something else was done in between");
    home.act(&home.plan(&Wish::Tell { about: About::Windows, works: false }).unwrap()).unwrap();
    assert_eq!(pc.config(&pc.drive()), before);
    assert_ne!(home.plan(&first).unwrap().code, plan.code);
    assert!(home.act(&plan).is_err() && pc.config(&pc.drive()) == before);
}

/// The password was typed, but the partition does not open. Nobody may be asked for the password again and again.
#[test]
fn a_partition_that_does_not_open_is_not_a_missing_password() {
    let Some(pc) = pc("a_partition_that_does_not_open_is_not_a_missing_password") else { return };
    let (pc, home) = pc.ready();
    pc.closed(false);
    let no = home.folder_of_files().unwrap_err();
    assert_eq!((no.kind, no.title.as_str()), (FailureKind::Other, "macOS could not open the startup files"));
    pc.closed(true);
    assert_eq!(home.folder_of_files(), Ok(pc.drive()));
    // Closed again, and this time nobody types anything.
    pc.macos(true, Some(DRIVE), &[]);
    let list = pc.answer("diskutil list -plist");
    pc.also(&[("diskutil list -plist", &list.replace(&pc.drive().display().to_string(), ""))]);
    fs::remove_file(pc.root.join("mac.open")).unwrap();
    assert_eq!(home.folder_of_files().unwrap_err().kind, FailureKind::NoPassword);
}

/// "Go Back" in Backups, the same by an agent, or other files on the stick: then nobody is asked if the change helped.
#[test]
fn a_change_that_is_gone_is_no_question() {
    let Some(pc) = pc("a_change_that_is_gone_is_no_question") else { return };
    let (pc, home) = pc.ready();
    home.look();
    let back = |place: &Path| {
        let desk = Desk::default();
        desk.open_folder(place).unwrap();
        desk.restore(&desk.versions().unwrap()[0].id).unwrap();
        home.forget_gone();
    };
    // On the drive, with a table.
    pc.macos(false, Some(DRIVE), &[table(b"GPRW")]);
    home.repair(Problem::Sleep);
    assert!(!home.change(Problem::Sleep, Change::StayAsleep).unwrap().stick && pc.sleeps(&pc.drive()));
    home.forget_gone();
    assert!(home.repair(Problem::Sleep).asks, "it is still there");
    assert_eq!(home.copy_before(false).unwrap().0, None);
    back(&pc.drive());
    assert!(!pc.sleeps(&pc.drive()) && home.known().tries.is_empty() && !home.repair(Problem::Sleep).asks);
    // Two on the stick. The first one did not help, and nobody shall offer it again.
    pc.macos(true, Some(DRIVE), &[table(b"GPRW")]);
    write(&pc.stick().join("EFI/OC/config.plist"), pc.config(&pc.stick()).replacen("<dict>", "<dict><key>DeviceProperties</key><dict><key>Add</key><dict><key>PciRoot(0x0)/Pci(0x1f,0x3)</key><dict><key>layout-id</key><data>AQAAAA==</data></dict></dict></dict>", 1));
    home.repair(Problem::Sound);
    home.change(Problem::Sound, Change::Sound { number: 11 }).unwrap();
    home.solved(Problem::Sound, false).unwrap();
    home.change(Problem::Sound, Change::Sound { number: 12 }).unwrap();
    assert_eq!(home.copy_before(true).unwrap().0, Some(pc.stick()));
    back(&pc.stick());
    let left = |home: &Home| home.known().tries.get(&Problem::Sound).into_iter().flatten().map(|tried| (tried.change.clone(), tried.failed)).collect::<Vec<_>>();
    assert_eq!(left(&home), [(Change::Sound { number: 11 }, true)]);
    // The files of the drive take the place of the ones on the stick.
    home.change(Problem::Sound, Change::Sound { number: 13 }).unwrap();
    let desk = Desk::default();
    home.open_files(&desk).unwrap();
    home.update_stick(&desk).unwrap();
    assert_eq!(left(&home).len(), 1);
}

/// Headphones usually carry the name of their owner, and what an agent reads goes to its company.
#[test]
fn an_agent_does_not_hear_whose_headphones_these_are() {
    let Some(pc) = pc("an_agent_does_not_hear_whose_headphones_these_are") else { return };
    let (pc, home) = pc.ready();
    let detail = |view: Overview| view.rows.into_iter().find(|row| row.id == Id::Sound).unwrap().detail;
    for (way, name, said) in [("bluetooth", "Jane’s AirPods Pro", "It goes to a Bluetooth device. Do you hear it?"), ("hdmi", "Jane’s screen", "It goes to a screen. Do you hear it?"), ("airplay", "Jane’s room", "It goes to another device. Do you hear it?"), ("usb", "Jane’s adapter", "It goes to another device. Do you hear it?")] {
        let profile = format!(r#"{{"SPAudioDataType": [{{"_items": [{{"_name": "{name}", "coreaudio_default_audio_output_device": "spaudio_yes", "coreaudio_device_output": 2, "coreaudio_device_transport": "coreaudio_device_type_{way}"}}]}}]}}"#);
        pc.also(&[("system_profiler -json SPDisplaysDataType SPAudioDataType SPBluetoothDataType", &profile)]);
        assert_eq!(detail(home.look_without_names()), said);
        assert!(detail(home.look()).contains(name), "the person sees it");
    }
}

/// Another program changes the files at this moment. The way back to an earlier version stays open for the next try.
#[test]
fn damaged_files_can_be_repaired_after_a_moment() {
    let Some(pc) = pc("damaged_files_can_be_repaired_after_a_moment") else { return };
    let (pc, home) = pc.ready();
    home.look();
    let (desk, good) = (Desk::default(), pc.config(&pc.drive()));
    home.open_files(&desk).unwrap();
    write(&pc.drive().join("EFI/OC/config.plist"), "damaged");
    let first = desk.open_folder(&pc.drive()).unwrap().broken.unwrap().versions[0].id.clone();
    fn locks(folder: &Path, found: &mut Vec<File>) {
        for one in fs::read_dir(folder).unwrap().map(|one| one.unwrap().path()) {
            if one.is_dir() {
                locks(&one, found);
            } else if one.extension().is_some_and(|end| end == "lock") {
                found.push(File::open(one).unwrap());
            }
        }
    }
    let mut busy = Vec::new();
    locks(&pc.root, &mut busy);
    busy.retain(|file| file.try_lock().is_ok());
    assert!(!busy.is_empty());
    assert_eq!(desk.repair(&first).err().unwrap().title, "Hackbook is changing these files already");
    drop(busy);
    desk.repair(&first).unwrap();
    assert_eq!(pc.config(&pc.drive()), good);
}

const OTHER: &str = "1A1A1A1A-A334-4E4E-A7D7-B8D79450E169";

/// Nobody can say which of two sticks is meant, so nothing is written to one of them, and nothing to the drive instead.
#[test]
fn two_sticks_are_no_guess() {
    let Some(pc) = pc("two_sticks_are_no_guess") else { return };
    let other = pc.root.join("other");
    pc.files(&other, "of the other stick");
    let (pc, home) = pc.ready();
    let all = [pc.all(&pc.drive()), pc.all(&pc.stick()), pc.all(&other)];
    let now = || [pc.all(&pc.drive()), pc.all(&pc.stick()), pc.all(&other)];
    let start = |from: &str| pc.drives(0, Some(from), &[("WD Blue SN570", false, DRIVE, Some(&pc.drive())), ("SanDisk Ultra", true, STICK, Some(&pc.stick())), ("Kingston DT", true, OTHER, Some(&other))]);
    start(DRIVE);
    home.look();
    home.repair(Problem::Sleep);
    let refused = home.change(Problem::Sleep, Change::StayAsleep).unwrap_err();
    assert!(refused.title == "There are two USB sticks with startup files" && refused.body.contains("SanDisk Ultra and Kingston DT"), "{}", refused.body);
    let desk = Desk::default();
    home.open_files(&desk).unwrap();
    let view = home.backups(&desk).unwrap();
    assert!(view.several && view.stick.is_none());
    assert_eq!(home.update_stick(&desk).unwrap_err().title, refused.title);
    assert_eq!(now(), all);
    // The one that has started macOS is meant.
    start(OTHER);
    home.look();
    let view = home.repair(Problem::Sleep);
    assert_eq!(view.goes.unwrap(), super::repairs::Goes { name: Some("Kingston DT".into()), stick: true, back: "The drive keeps its files, so macOS starts from it whatever happens." });
    let done = home.change(Problem::Sleep, Change::StayAsleep).unwrap();
    assert!(done.drive == "Kingston DT" && pc.sleeps(&other) && pc.all(&pc.stick()) == all[1]);
    // It is taken back there, and not on the stick that is alone now.
    pc.macos(true, Some(DRIVE), &[]);
    home.look();
    assert_eq!(home.solved(Problem::Sleep, false).unwrap_err().title, "Kingston DT is not there");
    assert!(pc.sleeps(&other) && pc.all(&pc.stick()) == all[1]);
    start(DRIVE);
    home.solved(Problem::Sleep, false).unwrap();
    assert_eq!(now(), all);
}

/// The page Backups has named one stick, and another one is there when the person presses the button.
#[test]
fn files_go_only_to_the_stick_that_was_named() {
    let Some(pc) = pc("files_go_only_to_the_stick_that_was_named") else { return };
    let (pc, home) = pc.ready();
    let desk = Desk::default();
    home.look();
    home.open_files(&desk).unwrap();
    assert_eq!(home.backups(&desk).unwrap().stick.unwrap().name, "SanDisk Ultra");
    let before = pc.all(&pc.stick());
    pc.drives(0, Some(OTHER), &[("WD Blue SN570", false, DRIVE, Some(&pc.drive())), ("Kingston DT", true, OTHER, Some(&pc.stick()))]);
    home.look();
    assert_eq!(home.update_stick(&desk).unwrap_err().title, "SanDisk Ultra is not there any more");
    assert_eq!(home.update_drive().unwrap_err().title, "SanDisk Ultra is not there any more");
    assert_eq!(pc.all(&pc.stick()), before);
}

/// Windows is on a drive of its own, and OpenCore is there and not beside macOS.
#[test]
fn opencore_is_on_the_drive_of_windows() {
    let Some(pc) = pc("opencore_is_on_the_drive_of_windows") else { return };
    let (pc, home) = pc.ready();
    let windows = pc.root.join("windows");
    pc.files(&windows, "of every day");
    let empty = pc.root.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let start = |from: &str, open: bool| pc.drives(0, Some(from), &[("WD Blue SN570", false, DRIVE, Some(&empty)), ("Samsung SSD 870", false, OTHER, open.then_some(windows.as_path())), ("SanDisk Ultra", true, STICK, Some(&pc.stick()))]);
    start(OTHER, true);
    home.look();
    // After a start from the stick, Hackbook still knows where the files of every day are, also if they are closed.
    start(STICK, false);
    home.change_known(|known| known.boots[0].at -= 1000).unwrap();
    home.look();
    assert!(!home.only_stick() && home.starts_alone() && home.drive_name().as_deref() == Some("Samsung SSD 870"));
    start(STICK, true);
    let desk = Desk::default();
    home.open_files(&desk).unwrap();
    let view = home.backups(&desk).unwrap();
    assert_eq!((view.drive.as_str(), view.on_stick, view.list[0].title.as_str()), ("Samsung SSD 870", false, "On the drive now"));
    home.change(Problem::Windows, Change::First).unwrap();
    assert!(pc.config(&windows).contains("<string>Full</string>") && !empty.join("EFI").exists());
}

/// Nobody has used "Start without the stick" yet. The change helped, and that must be an end.
#[test]
fn a_change_that_helped_when_only_the_stick_starts_macos() {
    let Some(pc) = pc("a_change_that_helped_when_only_the_stick_starts_macos") else { return };
    let (pc, home) = pc.ready();
    fs::remove_dir_all(pc.drive().join("EFI")).unwrap();
    let start = |open: bool| pc.drives(0, Some(STICK), &[("WD Blue SN570", false, DRIVE, open.then_some(pc.drive()).as_deref()), ("SanDisk Ultra", true, STICK, Some(&pc.stick()))]);
    start(true);
    home.look();
    let goes = home.repair(Problem::Sleep).goes.unwrap();
    assert!(goes.stick && goes.back.contains("no other place"), "{}", goes.back);
    home.change(Problem::Sleep, Change::StayAsleep).unwrap();
    home.look();
    let view = home.repair(Problem::Sleep);
    assert!(view.asks && !view.drive && view.cards.iter().all(|card| card.act != Do::Drive), "{}", view.title);
    let known = home.known();
    // The window opens the drive only after the password, and finds nothing there. An agent hears the same.
    assert!(!home.change_drive(Problem::Sleep).unwrap());
    home.solved(Problem::Sleep, true).unwrap();
    assert!(home.known().tries.is_empty() && !pc.drive().join("EFI").exists());
    home.keep(&known).unwrap();
    home.act(&home.plan(&Wish::Tell { about: About::Sleep, works: true }).unwrap()).unwrap();
    assert!(home.known().tries.is_empty() && pc.sleeps(&pc.stick()));
}

/// macOS is on an external SSD. That is the drive of this PC, and no rescue stick.
#[test]
fn macos_on_a_drive_with_a_cable() {
    let Some(pc) = pc("macos_on_a_drive_with_a_cable") else { return };
    let (pc, home) = pc.ready();
    let ssd = [("Samsung T7", true, DRIVE, Some(pc.drive())), ("SanDisk Ultra", true, STICK, Some(pc.stick()))];
    let ssd: Vec<_> = ssd.iter().map(|(name, cable, uuid, folder)| (*name, *cable, *uuid, folder.as_deref())).collect();
    pc.drives(0, Some(DRIVE), &ssd);
    home.look();
    let desk = Desk::default();
    home.open_files(&desk).unwrap();
    let view = home.backups(&desk).unwrap();
    assert_eq!((view.drive.as_str(), view.on_stick, view.stick.unwrap().name.as_str()), ("Samsung T7", false, "SanDisk Ultra"));
    assert!(home.known().rescue.is_none() && home.stick().unwrap().drive.name == "SanDisk Ultra");
    pc.drives(0, Some(DRIVE), &ssd[..1]);
    assert!(home.stick().is_none() && home.starts_alone());
}
