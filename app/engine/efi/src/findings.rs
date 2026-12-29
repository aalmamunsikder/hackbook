//! What is wrong with the files. Only what can be seen in them, never whether macOS will start.

use crate::edit::{self, entries, kind_of, right_order, EditError, List};
use crate::sleep::cleaned;
use crate::{ats, below, fills_in, kext, mac_model, pattern, text, way, words, At, Editor, KnownDriver, StartLogs, State, APPLE_NVRAM, APPLE_HFS, APPLE_HFS_OLD, OPENCORE_FILE, PICTURE_MENU, SHORT_CRASH};
use hackbook_config::plist::Value as Base;
use hackbook_plist::{Change, Kind, NewValue, Step, Value};
use hackbook_smbios::identity::{check_serial, IdentityError, RANDOM_LEN};
use hackbook_types::MacModelId;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// OpenCore or macOS stops because of it.
    Stop,
    /// Something will not work.
    Problem,
    Advice,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// For [`crate::Edit::Fix`].
    pub id: String,
    pub level: Level,
    pub title: String,
    pub text: String,
    /// The words on the button that repairs it.
    pub fix: Option<&'static str>,
    /// Files of our list that repair it. Hackbook can download them.
    pub get: Vec<String>,
    /// Where the person can look at it.
    pub open: Vec<At>,
}

/// Parts whose keys everybody can choose.
const FREE: [&str; 5] = ["DeviceProperties/Add", "DeviceProperties/Delete", "NVRAM/Add", "NVRAM/Delete", "NVRAM/LegacySchema"];

/// The start of memory needs the driver OpenRuntime for these.
const RUNTIME_QUIRKS: [&str; 7] = ["AvoidRuntimeDefrag", "DisableVariableWrite", "EnableWriteUnprotector", "ProvideCustomSlide", "RebuildAppleMemoryMap", "SetupVirtualMap", "SyncRuntimePermissions"];

pub(crate) struct Misfit {
    pub path: Vec<Step>,
    pub what: What,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum What {
    Missing,
    Unknown,
    WrongType,
}

fn short(file: &str) -> &str {
    let last = file.rsplit('/').next().unwrap_or(file);
    last.strip_suffix(".kext").unwrap_or(last)
}

/// "A", "A and B", "A, B and 3 more"
fn names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        [one, two, rest @ ..] => format!("{one}, {two} and {} more", rest.len()),
    }
}

/// What OpenCore does without the setting: `ConfigurationLib` of OpenCore 1.0.8.
const SCAN_USUAL: i128 = 0x10F_0103;

/// What an installer needs and OpenCore does not look at. The first two bits of `ScanPolicy` switch the limits on.
pub(crate) fn blind_for(policy: i128) -> Vec<&'static str> {
    let off = |limit: i128, kind: i128| policy & limit != 0 && policy & kind == 0;
    [(off(2, 0x20_0000), "USB drives"), (off(1, 0x200), "Apple's older format, which the installer uses")].into_iter().filter(|(blind, _)| *blind).map(|(_, what)| what).collect()
}

impl Editor {
    pub fn findings(&self) -> Vec<Finding> {
        let mut found = Vec::new();
        let mut add = |id: &str, level, title: String, text: String, fix, open: Vec<Step>| {
            found.push(Finding { id: id.to_owned(), level, title, text, fix, get: Vec::new(), open: ats(&open) });
        };
        if self.version().is_none() && self.newer().is_none() {
            add("version", Level::Advice, "Another version of OpenCore".into(), "Hackbook knows the settings of OpenCore 1.0.8. These files have another version, or a special one, so the names of the settings are not checked.".into(), None, Vec::new());
        }

        // Files.
        for list in List::ALL {
            let folder = list.folder();
            let listed = entries(&self.now.doc, list);
            let entry = |index: usize| below(&way(list.place()), index);
            let mut missing: Vec<(usize, String)> = Vec::new();
            for (index, file) in listed.iter().enumerate().filter(|(index, _)| self.is_on(&entry(*index))) {
                if !self.is_there(list, file, &entry(index)) {
                    missing.push((index, if file.is_empty() { "An entry without a name".into() } else { short(file).into() }));
                }
            }
            if let Some((index, _)) = missing.first() {
                let who = names(&missing.iter().map(|(_, name)| name.clone()).collect::<Vec<_>>());
                let (is, it) = if missing.len() == 1 { ("is", "It") } else { ("are", "They") };
                let (level, rest) = match list {
                    List::Kexts => (Level::Stop, "OpenCore stops the start of macOS because of that."),
                    // Only the variant with full logs has these messages, and so stops at them.
                    List::Drivers if self.stops_at_mistakes() => (Level::Stop, "OpenCore stops there and shows no start menu."),
                    _ => (Level::Problem, "OpenCore shows a mistake and goes on without."),
                };
                add(&format!("missing:{folder}"), level, format!("{who} {is} missing"), format!("{it} {} switched on, but the file is not in the folder {folder}. {rest}", if missing.len() == 1 { "is" } else { "are" }), Some("Switch Off"), entry(*index));
            }
            let extra = self.not_listed(list, &listed);
            if !extra.is_empty() && list != List::Tools {
                let (is, it, off) = if extra.len() == 1 { ("is", "The file is", "It is added switched off, so turn it on if this PC needs it.") } else { ("are", "The files are", "They are added switched off, so turn on those that this PC needs.") };
                add(&format!("extra:{folder}"), Level::Advice, format!("{} {is} not in the list", names(&extra.iter().map(|file| short(file).into()).collect::<Vec<_>>())), format!("{it} in the folder {folder}, but OpenCore loads only what is in the list. {off}"), Some("Add to the List"), way(list.place()));
            }
        }
        if let Some((_, second, name)) = self.double() {
            add("double", Level::Problem, format!("{name} is there twice"), "Two entries load the same driver for the same versions of macOS. Only one of them is needed.".into(), Some("Remove One"), kext::entry_path(second));
        }
        let blanks = self.blanks();
        if let Some((first, ..)) = blanks.first() {
            let mut who: Vec<String> = blanks.iter().map(|(.., name)| name.clone()).collect();
            who.dedup();
            let (is, text) = if who.len() == 1 { ("is", "Its entry doesn't say where its files are, so macOS starts without it.") } else { ("are", "Their entries don't say where their files are, so macOS starts without them.") };
            add("blank", Level::Problem, format!("{} {is} not used", names(&who)), format!("{text} Hackbook can fill that in from the folder Kexts."), Some("Fill It In"), first[..first.len() - 1].to_vec());
        }
        let wrong = |sound: bool| right_order(&self.now, sound).into_iter().enumerate().find(|(to, from)| to != from).map(|(_, from)| from);
        if let Some(first) = wrong(false) {
            let file = entries(&self.now.doc, List::Kexts).get(first).cloned().unwrap_or_default();
            add("order", Level::Stop, "Drivers in the wrong order".into(), format!("{} has to come before the drivers that need it. Otherwise they don't load.", short(&file)), Some("Correct the Order"), way("Kernel/Add"));
        } else if wrong(true).is_some() {
            // Not `order:`, because it is never the reason for a stopped start.
            add("sound", Level::Advice, "Sound over the screen cable may be missing".into(), "A screen on HDMI or DisplayPort has sound only if AppleALC comes after NootedRed in the list.".into(), Some("Correct the Order"), way("Kernel/Add"));
        }
        for (needs, who, id) in self.needs() {
            add(&format!("needs:{id}"), Level::Problem, format!("{needs} is missing"), format!("{who} can't work without {needs}. Add it, or switch {who} off."), None, way("Kernel/Add"));
        }
        let on = |name: &str| self.on_kexts().any(|kext| kext.name().eq_ignore_ascii_case(name));
        if on("VirtualSMC") && on("FakeSMC") {
            add("smc", Level::Stop, "Two drivers for the same thing".into(), "VirtualSMC and FakeSMC both answer in the place of a Mac's chip. Use only one of them.".into(), Some("Switch FakeSMC Off"), way("Kernel/Add"));
        }
        if on("IntelBTPatcher") && on("RealtekBTPatcher") {
            add("bluetooth", Level::Stop, "Two drivers for the same thing".into(), "IntelBTPatcher and RealtekBTPatcher change the same part of macOS, and it may stop while it starts. Use only one of them. With a chip from Intel, that is IntelBTPatcher.".into(), Some("Switch RealtekBTPatcher Off"), way("Kernel/Add"));
        }
        if on("NootedRed") && on("WhateverGreen") {
            add("graphics", Level::Stop, "Two drivers for the graphics".into(), "NootedRed and WhateverGreen change the same parts of macOS. For the graphics of an AMD processor, use only NootedRed.".into(), Some("Switch WhateverGreen Off"), way("Kernel/Add"));
        }
        if on("HackbookRadeon") && on("NootRX") {
            add("graphics", Level::Stop, "Two drivers for the graphics".into(), "HackbookRadeon and NootRX change the same parts of macOS. Use only one of them.".into(), None, way("Kernel/Add"));
        }

        // Drivers of OpenCore.
        let efi_on = |name: &str| {
            let listed = entries(&self.now.doc, List::Drivers);
            listed.iter().enumerate().any(|(index, file)| short(file).to_ascii_lowercase().starts_with(name) && self.is_on(&below(&way("UEFI/Drivers"), index)))
        };
        let quirk = |name: &str| matches!(self.at(&format!("Booter/Quirks/{name}")).map(|entry| entry.value()), Some(Value::Bool(true)));
        if !efi_on("openruntime") && RUNTIME_QUIRKS.iter().any(|name| quirk(name)) {
            add("runtime", Level::Stop, "OpenRuntime is missing".into(), "The repairs for the memory need the driver OpenRuntime.efi, and it has to be from the same OpenCore.".into(), None, way("UEFI/Drivers"));
        }
        if !efi_on("openhfsplus") && !efi_on("hfsplus") {
            add("hfs", Level::Advice, "The installer may stay hidden".into(), "No driver reads Apple's older format. Without OpenHfsPlus.efi or HfsPlus.efi, the start menu doesn't show an installer of macOS.".into(), None, way("UEFI/Drivers"));
        }
        if self.runs_out_of_commands() {
            let fix = self.has_old_hfs().then_some("Use the Other One");
            add("processor", Level::Problem, format!("{APPLE_HFS} may not run on this processor"), format!("It needs a command (RDRAND) that this processor doesn't report. OpenCore then stops before the start menu. {APPLE_HFS_OLD} does the same and runs on every processor."), fix, way("UEFI/Drivers"));
        }

        // The menu with pictures. Older versions need other pictures.
        let wants = self.text("Misc/Boot/PickerMode").as_deref() == Some("External");
        if wants && !efi_on("opencanopy") {
            add("menu", Level::Advice, "The start menu has no pictures".into(), "The settings ask for a menu with pictures, but the driver OpenCanopy.efi is not in use. OpenCore shows a list of words.".into(), Some("Use the List of Words"), way("Misc/Boot"));
        } else if wants && self.version().is_some() && !self.has_pictures() {
            add("menu", Level::Advice, "The start menu has no pictures".into(), "Files for the chosen look are missing, so OpenCore shows a list of words.".into(), Some("Use the List of Words"), way("Misc/Boot"));
        } else if !wants && efi_on("opencanopy") && self.has_pictures() {
            add("menu:show", Level::Advice, "The pictures of the start menu are off".into(), "The driver OpenCanopy.efi and its pictures are there, but the settings ask for a list of words.".into(), Some("Show Pictures"), way("Misc/Boot"));
        }

        // Without a log nobody can say why macOS does not start.
        let logs = self.start_logs();
        if matches!(logs, StartLogs::Off | StartLogs::Mistakes) && self.can_change() {
            let (title, what) = if logs == StartLogs::Off { ("Start logs are off", "OpenCore keeps no file about a start. That is right for a drive that starts well.") } else { ("Start logs are short", "OpenCore writes only mistakes to its file.") };
            let fix = self.downloads_for("logs").is_empty().then_some("Turn On");
            add("logs", Level::Advice, title.into(), format!("{what} If macOS does not start, turn on the full logs: they show how far it came. Turn them off again when everything works."), fix, way("Misc/Debug"));
        }
        // Files that older versions of Hackbook have made have both on.
        if self.loses_reports() {
            add("reports", Level::Advice, "Crash reports are not saved".into(), "If macOS crashes, OpenCore should save the reason to a file. With shorter crash text it can't, because it needs the whole text.".into(), Some("Save Them"), way(SHORT_CRASH));
        }

        // Names and kinds of the settings.
        if self.version().is_some() {
            let misfits = self.misfits();
            for (what, id, level, one, many, body, fix) in [
                (What::Missing, "keys:missing", Level::Problem, "A setting is missing", "settings are missing", "OpenCore 1.0.8 expects them. Hackbook can add them with their usual values:", Some("Add Them")),
                (What::WrongType, "keys:type", Level::Problem, "A setting has the wrong form", "settings have the wrong form", "OpenCore ignores them. Hackbook keeps what they say where that is clear, and puts the usual values in the other places:", Some("Repair Them")),
                (What::Unknown, "keys:unknown", Level::Advice, "A setting that OpenCore doesn't know", "settings that OpenCore doesn't know", "They may come from another version. OpenCore ignores them:", Some("Remove Them")),
            ] {
                let these: Vec<&Misfit> = misfits.iter().filter(|misfit| misfit.what == what).collect();
                if let Some(first) = these.first() {
                    let title = if these.len() == 1 { one.to_owned() } else { format!("{} {many}", these.len()) };
                    let list: Vec<String> = these.iter().map(|misfit| self.place_words(&misfit.path)).collect();
                    let open = first.path.split_last().map(|(_, above)| above.to_vec()).unwrap_or_default();
                    add(id, level, title, format!("{body} {}.", names(&list)), fix, open);
                }
            }
        }

        let lost = self.lost_patches();
        if let Some((first, _)) = lost.first() {
            let patches = if lost.len() == 1 { "A patch for a table no longer finds it".to_owned() } else { format!("{} patches for tables no longer find them", lost.len()) };
            add("headers", Level::Problem, patches, "The setting “Clean table names” (NormalizeHeaders) is on, so OpenCore writes ? in place of every sign in these names that can't be printed. A patch then has to name the table in the same way.".into(), Some("Correct the Names"), first[..first.len() - 1].to_vec());
        }

        if self.half_asleep() {
            add("sleep", Level::Problem, "Only a part of the sleep repair is on".into(), "The table SSDT-PRW.aml and the patches for GPRW and UPRW belong together. With only some of them, the PC may not sleep or wake up as it should.".into(), Some("Switch All of It Off"), way("ACPI/Patch"));
        }

        // Rules of the house.
        let vault = self.text("Misc/Security/Vault");
        if vault.is_none() && self.at("Misc/Security/Vault").is_none() && !self.spot.sealed() {
            add("vault", Level::Stop, "OpenCore waits for a seal".into(), "The setting “Seal the files” (Vault) is missing. OpenCore then expects a seal, finds none and stops at once.".into(), Some("Switch Off"), way("Misc/Security"));
        } else if matches!(vault.as_deref(), Some("Secure" | "Basic")) && !self.spot.sealed() {
            add("vault", Level::Stop, "OpenCore waits for a seal".into(), "The setting “Seal the files” is on, but there is no seal in the folder. OpenCore then stops at once.".into(), Some("Switch Off"), way("Misc/Security/Vault"));
        }
        // Without the setting, OpenCore looks only at drives inside the PC and at a few kinds of partitions.
        let policy = self.at("Misc/Security/ScanPolicy").map(|entry| entry.value());
        if policy.is_none() || matches!(policy, Some(Value::Integer(policy)) if policy != 0) {
            let blind = blind_for(if let Some(Value::Integer(policy)) = policy { policy } else { SCAN_USUAL });
            let place = way("Misc/Security/ScanPolicy");
            if blind.is_empty() {
                add("scan", Level::Advice, "Not all drives are shown".into(), "OpenCore looks only at some kinds of drives. If macOS is not in the start menu, this can be the reason.".into(), Some("Show All"), place);
            } else {
                add("scan", Level::Problem, "The start menu leaves out the installer".into(), format!("OpenCore doesn't look at {}. So an installer of macOS on a USB drive is not in the start menu.", blind.join(" and ")), Some("Show All"), place);
            }
        }
        let generic = way("PlatformInfo/Generic");
        let model = mac_model(&self.now.doc);
        let serial = self.text_in(&generic, "SystemSerialNumber");
        let id = model.parse::<MacModelId>().ok();
        if model.is_empty() {
            add("model", Level::Stop, "No Mac model is set".into(), "macOS needs to know which Mac this PC says it is.".into(), None, if fills_in(&self.now.doc) { generic } else { way("PlatformInfo") });
        } else if !fills_in(&self.now.doc) {
            // OpenCore does not look at the numbers in this group.
        } else if self.has_sample_numbers() {
            add("serial", Level::Problem, "There is no serial number yet".into(), "The numbers are empty or come from the sample of OpenCore. iMessage and FaceTime don't work with them.".into(), Some("Make New Ones"), generic.clone());
        } else if id.is_some_and(|id| matches!(check_serial(&id, &serial), Err(IdentityError::Invalid { .. }))) {
            add("serial", Level::Advice, "The serial number doesn't fit".into(), format!("It is not one of the {model}. If iMessage works, leave it. New numbers make this PC a new Mac for Apple."), Some("Make New Ones"), generic);
        }
        let map = |list: &[String]| names(&list.iter().map(|file| short(file).to_owned()).collect::<Vec<_>>());
        let old = self.old_maps();
        if !old.is_empty() {
            add("usb:old", Level::Problem, "The USB map does not work in macOS Tahoe".into(), format!("{} names the ports only in the way of older versions. macOS Tahoe reads other names and leaves the USB sockets off. The repair adds them, and older versions go on as before.", map(&old)), Some("Add Them"), way("Kernel/Add"));
        }
        let others = self.maps_for_others(&model);
        if !others.is_empty() {
            add("usb:model", Level::Problem, "The USB map is for another Mac".into(), format!("macOS uses {} only if the PC says it is the Mac model that is named in it. This PC says it is {model}.", map(&others)), Some("Use It for This Model"), way("Kernel/Add"));
        }
        if self.at(&format!("NVRAM/Add/{APPLE_NVRAM}/boot-args")).is_some() && !self.clears_boot_args() {
            add("bootargs", Level::Advice, "Changed start options may not count".into(), "The PC keeps the old options, because they are not cleared at the start.".into(), Some("Clear Them at the Start"), way("NVRAM/Delete"));
        }
        for finding in &mut found {
            finding.get = self.downloads_for(&finding.id);
        }
        found.sort_by_key(|finding| finding.level);
        found
    }

    /// The files of our list that are missing. OpenCore's own have to be from the same version.
    fn downloads_for(&self, id: &str) -> Vec<String> {
        let (list, files): (List, Vec<String>) = match id.split_once(':').unwrap_or((id, "")) {
            ("missing", folder) => {
                let Some(list) = [List::Kexts, List::Drivers].into_iter().find(|list| list.folder() == folder) else { return Vec::new() };
                let entry = |index: usize| below(&way(list.place()), index);
                let listed = entries(&self.now.doc, list).into_iter().enumerate();
                let gone = listed.filter(|(index, file)| self.is_on(&entry(*index)) && !self.is_there(list, file, &entry(*index)));
                (list, gone.map(|(_, file)| file.split('/').next().unwrap_or_default().to_owned()).collect())
            }
            ("needs", library) => (List::Kexts, vec![format!("{}.kext", library.rsplit('.').next().unwrap_or(library))]),
            ("runtime", _) => (List::Drivers, vec!["OpenRuntime.efi".into()]),
            ("hfs", _) => (List::Drivers, vec!["OpenHfsPlus.efi".into()]),
            ("processor", _) => (List::Drivers, vec![APPLE_HFS_OLD.into()]),
            ("menu", "") => (List::Drivers, vec![PICTURE_MENU.into()]),
            ("logs", _) => {
                let better = self.opencore().is_some_and(|now| !now.logs && self.known.opencore.iter().any(|known| known.logs && known.version == now.version));
                return if better { vec![OPENCORE_FILE.into()] } else { Vec::new() };
            }
            _ => return Vec::new(),
        };
        let fits = |known: &&KnownDriver| known.list == list && self.fits(known);
        let missing = |known: &&KnownDriver| files.iter().any(|file| file.eq_ignore_ascii_case(&known.file)) && self.version_of(known).is_none();
        self.known.drivers.iter().filter(fits).filter(missing).map(|known| known.file.clone()).collect()
    }

    fn runs_out_of_commands(&self) -> bool {
        let is_on = |(index, file): (usize, String)| file.eq_ignore_ascii_case(APPLE_HFS) && self.is_on(&below(&way("UEFI/Drivers"), index));
        self.known.no_rdrand && entries(&self.now.doc, List::Drivers).into_iter().enumerate().any(is_on)
    }

    fn has_old_hfs(&self) -> bool {
        self.file(&self.spot.inside(List::Drivers.folder(), APPLE_HFS_OLD)).is_some()
    }

    /// The patches that are on and name a table as it was before `NormalizeHeaders`, with the name as OpenCore sees it
    /// then: `AcpiNormalizeTableHeaders` of OpenCore 1.0.8. A name of zeros stands for every table.
    fn lost_patches(&self) -> Vec<(Vec<Step>, Vec<u8>)> {
        self.unclean_names(|entry| self.is_on(entry))
    }

    pub(crate) fn cleans_names(&self) -> bool {
        matches!(self.at("ACPI/Quirks/NormalizeHeaders").map(|entry| entry.value()), Some(Value::Bool(true)))
    }

    /// The same for the patches that `wanted` chooses, also if they are off.
    pub(crate) fn unclean_names(&self, wanted: impl Fn(&[Step]) -> bool) -> Vec<(Vec<Step>, Vec<u8>)> {
        if !self.cleans_names() {
            return Vec::new();
        }
        self.items("ACPI/Patch").into_iter().filter(|(entry, _)| wanted(entry)).filter_map(|(entry, _)| {
            let path = below(&entry, "OemTableId");
            let Some(Value::Data(old)) = self.get(&path).map(|entry| entry.value()) else { return None };
            let new = cleaned(&old);
            (new[..] != old[..]).then_some((path, new))
        }).collect()
    }

    /// The drivers that are switched on and in the folder.
    pub(crate) fn on_kexts(&self) -> impl Iterator<Item = &kext::Kext> {
        self.items("Kernel/Add").into_iter().filter(|(path, _)| self.is_on(path)).filter_map(|(path, _)| self.kext(&self.text_in(&path, "BundlePath")))
    }

    /// The empty paths of drivers that are on, with what belongs there and the name of the driver. OpenCore
    /// skips an entry without the first one, and leaves the program out without the second one.
    fn blanks(&self) -> Vec<(Vec<Step>, String, String)> {
        self.items("Kernel/Add").into_iter().filter(|(entry, _)| self.is_on(entry)).filter_map(|(entry, _)| Some((self.kext(&self.text_in(&entry, "BundlePath"))?, entry))).flat_map(|(kext, entry)| {
            // Many drivers have no program.
            let program = kext.executable.clone().filter(|file| self.file(&self.spot.inside("Kexts", &format!("{}/{file}", kext.path))).is_some());
            let paths = [("PlistPath", Some(kext.plist.clone())), ("ExecutablePath", program)];
            paths.into_iter().filter_map(|(key, file)| self.text_in(&entry, key).is_empty().then_some((below(&entry, key), file?, kext.name().to_owned()))).collect::<Vec<_>>()
        }).collect()
    }

    /// Whether everything that an entry names is in the folder.
    pub(crate) fn is_there(&self, list: List, file: &str, entry: &[Step]) -> bool {
        if file.is_empty() {
            return false;
        }
        let whole = self.spot.inside(list.folder(), file);
        if list != List::Kexts {
            return self.file(&whole).is_some();
        }
        let inside = |key: &str| {
            let name = self.text_in(entry, key);
            name.is_empty() || self.file(&format!("{whole}/{}", name.replace('\\', "/"))).is_some()
        };
        self.has_folder(&whole) && inside("ExecutablePath") && inside("PlistPath")
    }

    /// Files in the folder that no entry names. Hidden ones of macOS don't count.
    pub(crate) fn not_listed(&self, list: List, listed: &[String]) -> Vec<String> {
        let folder = self.spot.inside(list.folder(), "");
        let mut found: Vec<String> = self.now.files.keys().filter_map(|file| {
            let file = file.strip_prefix(&folder)?;
            let top = if list == List::Kexts { file.split('/').next()? } else { file };
            (!top.starts_with('.') && !top.contains('/') && top.to_ascii_lowercase().ends_with(list.ending())).then(|| top.to_owned())
        }).collect();
        found.dedup();
        found.retain(|file| !listed.iter().any(|known| known.eq_ignore_ascii_case(file)));
        // A folder that only looks like a driver has nothing to load.
        found.retain(|file| list != List::Kexts || self.kext(file).is_some());
        found
    }

    /// Two entries for one driver and the same versions.
    fn double(&self) -> Option<(usize, usize, String)> {
        let range = |path: &[Step]| (self.text_in(path, "MinKernel"), self.text_in(path, "MaxKernel"));
        let entries: Vec<(usize, String, _)> = self.items("Kernel/Add").iter().enumerate().filter(|(_, (path, _))| self.is_on(path)).filter_map(|(index, (path, _))| {
            let file = self.text_in(path, "BundlePath");
            let name = self.kext(&file).map(|kext| kext.identifier.clone()).filter(|id| !id.is_empty()).unwrap_or_else(|| file.to_ascii_lowercase());
            (!name.is_empty()).then(|| (index, name, (range(path), file)))
        }).collect();
        entries.iter().enumerate().find_map(|(at, (second, name, (its, file)))| {
            let first = entries[..at].iter().find(|(_, other, (range, _))| other == name && range == its)?;
            Some((first.0, *second, short(file).to_owned()))
        })
    }

    /// Drivers that another one needs: "Lilu", "WhateverGreen", id.
    fn needs(&self) -> Vec<(String, String, String)> {
        let on: Vec<&kext::Kext> = self.on_kexts().collect();
        let mut found: Vec<(String, String, String)> = Vec::new();
        for kext in &on {
            for library in kext.libraries.iter().filter(|library| !library.starts_with("com.apple.")) {
                if on.iter().any(|other| other.identifier == *library) || found.iter().any(|(.., id)| id == library) {
                    continue;
                }
                let name = library.rsplit('.').next().unwrap_or(library).to_owned();
                found.push((name, kext.name().to_owned(), library.clone()));
            }
        }
        found
    }

    /// OpenCore stops at the first message about a real mistake. The variant without full logs doesn't have most of them.
    fn stops_at_mistakes(&self) -> bool {
        const MISTAKE: i128 = 0x8000_0000;
        let level = match self.at("Misc/Security/HaltLevel").map(|entry| entry.value()) {
            Some(Value::Integer(level)) => i128::from(level),
            _ => MISTAKE,
        };
        level & MISTAKE != 0 && self.opencore().is_none_or(|known| known.logs)
    }

    fn has_sample_numbers(&self) -> bool {
        let of = |key: &str| self.text_in(&way("PlatformInfo/Generic"), key);
        let (serial, board, uuid) = (of("SystemSerialNumber"), of("MLB"), of("SystemUUID"));
        let made_up = |text: &str| text.is_empty() || (text.contains("00000000") && matches!(text.as_bytes().first(), Some(b'W' | b'M' | b'0')));
        made_up(&serial) || made_up(&board) || uuid.is_empty() || uuid.starts_with("00000000-0000-0000-0000")
    }

    fn clears_boot_args(&self) -> bool {
        self.at(&format!("NVRAM/Delete/{APPLE_NVRAM}")).is_some_and(|list| list.kind() == Kind::Array && list.items().any(|item| text(item).as_deref() == Some("boot-args")))
    }

    /// Settings that don't fit OpenCore 1.0.8. Not asked for other versions.
    pub(crate) fn misfits(&self) -> Vec<Misfit> {
        let mut found = Vec::new();
        self.compare(edit::template(), &mut Vec::new(), &mut found);
        found
    }

    fn compare(&self, base: &Base, path: &mut Vec<Step>, found: &mut Vec<Misfit>) {
        let Some(entry) = self.get(path) else { return };
        if entry.kind() != kind_of(base) || matches!(entry.value(), Value::Unreadable(_)) {
            found.push(Misfit { path: path.clone(), what: What::WrongType });
            return;
        }
        let place = pattern(path);
        match base {
            Base::Dict(dict) if !FREE.contains(&place.as_str()) => {
                for (key, value) in dict {
                    path.push(Step::from(key.as_str()));
                    if self.get(path).is_some() {
                        self.compare(value, path, found);
                    // The sample of OpenCore does not have this one either.
                    } else if pattern(path) != "Misc/Serial/Custom" {
                        found.push(Misfit { path: path.clone(), what: What::Missing });
                    }
                    path.pop();
                }
                for key in entry.keys().filter(|key| !dict.contains_key(*key) && !key.starts_with('#')) {
                    let path = below(path, key);
                    if words::of(&pattern(&path)).is_none() {
                        found.push(Misfit { path, what: What::Unknown });
                    }
                }
            }
            Base::Array(items) => {
                let Some(first) = items.first() else { return };
                for index in 0..entry.len() {
                    path.push(Step::Index(index));
                    self.compare(first, path, found);
                    path.pop();
                }
            }
            _ => {}
        }
    }

    pub(crate) fn fix(&self, next: &mut State, id: &str, random: &dyn Fn() -> Option<[u8; RANDOM_LEN]>) -> Result<(), EditError> {
        let set = |next: &mut State, path: &[Step], value: NewValue| edit::put(&mut next.doc, path, value);
        let off = |next: &mut State, entry: &[Step]| edit::put(&mut next.doc, &below(entry, "Enabled"), NewValue::Bool(false));
        let list = |folder: &str| List::ALL.into_iter().find(|list| list.folder() == folder).ok_or(EditError::NotThere);
        match id.split_once(':').unwrap_or((id, "")) {
            ("missing", folder) => {
                let list = list(folder)?;
                for (index, file) in entries(&self.now.doc, list).iter().enumerate() {
                    let entry = below(&way(list.place()), index);
                    if self.is_on(&entry) && !self.is_there(list, file, &entry) {
                        if self.get(&entry).is_some_and(|entry| entry.kind() == Kind::Text) {
                            set(next, &entry, NewValue::Text(format!("#{file}")))?;
                        } else {
                            off(next, &entry)?;
                        }
                    }
                }
            }
            ("extra", folder) => {
                let list = list(folder)?;
                for file in self.not_listed(list, &entries(&self.now.doc, list)) {
                    self.list_file(next, list, &file)?;
                }
            }
            ("double", _) => {
                let (_, second, _) = self.double().ok_or(EditError::NotThere)?;
                next.doc.apply(&[Change::Remove { path: kext::entry_path(second) }])?;
            }
            ("blank", _) => {
                for (path, file, _) in self.blanks() {
                    set(next, &path, NewValue::Text(file))?;
                }
            }
            ("order" | "sound", _) => edit::reorder(&mut next.doc, &right_order(&self.now, true))?,
            (two @ ("smc" | "bluetooth" | "graphics"), _) => {
                let other = match two {
                    "smc" => "FakeSMC",
                    "bluetooth" => "RealtekBTPatcher",
                    _ => "WhateverGreen",
                };
                for (path, _) in self.items("Kernel/Add") {
                    if self.kext(&self.text_in(&path, "BundlePath")).is_some_and(|kext| kext.name().eq_ignore_ascii_case(other)) {
                        off(next, &path)?;
                    }
                }
            }
            ("keys", what) => {
                // From the end, so that the numbers of the others stay right.
                for misfit in self.misfits().iter().rev() {
                    let usual = || edit::usual(&misfit.path).ok_or(EditError::Other);
                    match (what, misfit.what) {
                        ("missing", What::Missing) => set(next, &misfit.path, usual()?)?,
                        ("type", What::WrongType) => {
                            let kept = self.get(&misfit.path).and_then(|entry| edit::converted(entry.value(), &misfit.path));
                            set(next, &misfit.path, match kept {
                                Some(kept) => kept,
                                None => usual()?,
                            })?;
                        }
                        ("unknown", What::Unknown) => next.doc.apply(&[Change::Remove { path: misfit.path.clone() }])?,
                        _ => {}
                    }
                }
            }
            ("logs", _) => self.log_settings(next, true)?,
            ("reports", _) => set(next, &way(SHORT_CRASH), NewValue::Bool(false))?,
            ("menu", "show") => set(next, &way("Misc/Boot/PickerMode"), NewValue::Text("External".into()))?,
            ("menu", _) => {
                set(next, &way("Misc/Boot/PickerMode"), NewValue::Text("Builtin".into()))?;
                self.switch_driver(next, PICTURE_MENU, false)?;
            }
            ("processor", _) => {
                if !self.has_old_hfs() {
                    return Err(EditError::NotThere);
                }
                self.use_old_hfs(next)?;
            }
            ("headers", _) => {
                for (path, name) in self.lost_patches() {
                    set(next, &path, NewValue::Data(name))?;
                }
            }
            ("sleep", _) => self.wake_as_before(next)?,
            ("vault", _) => set(next, &way("Misc/Security/Vault"), NewValue::Text("Optional".into()))?,
            ("scan", _) => set(next, &way("Misc/Security/ScanPolicy"), NewValue::Integer(0))?,
            ("serial", _) => self.new_numbers(next, random)?,
            ("usb", "old") => self.renew_maps(next),
            ("usb", _) => {
                let model = mac_model(&self.now.doc);
                self.maps_for(next, &self.maps_for_others(&model), &model);
            }
            ("bootargs", _) => {
                let list = way(&format!("NVRAM/Delete/{APPLE_NVRAM}"));
                let word = NewValue::Text("boot-args".into());
                match self.get(&list) {
                    Some(entry) if entry.kind() == Kind::Array => next.doc.apply(&[Change::Push { path: list.clone(), at: entry.len(), value: word }])?,
                    _ => set(next, &list, NewValue::Array(vec![word]))?,
                }
            }
            _ => return Err(EditError::NotThere),
        }
        Ok(())
    }
}
