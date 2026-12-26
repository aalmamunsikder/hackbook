//! What is wrong with the files. Only what can be seen in them, never whether macOS will start.

use crate::edit::{self, entries, kind_of, new_value, right_order, EditError, List};
use crate::{ats, below, kext, pattern, text, way, words, At, Editor, KnownDriver, StartLogs, State, APPLE_NVRAM, OPENCORE_FILE, PICTURE_MENU};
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
                let (is, it) = if extra.len() == 1 { ("is", "The file is") } else { ("are", "The files are") };
                add(&format!("extra:{folder}"), Level::Advice, format!("{} {is} not in the list", names(&extra.iter().map(|file| short(file).into()).collect::<Vec<_>>())), format!("{it} in the folder {folder}, but OpenCore loads only what is in the list."), Some("Add to the List"), way(list.place()));
            }
        }
        if let Some((_, second, name)) = self.double() {
            add("double", Level::Problem, format!("{name} is there twice"), "Two entries load the same driver for the same versions of macOS. Only one of them is needed.".into(), Some("Remove One"), kext::entry_path(second));
        }
        let order = right_order(&self.now);
        if let Some(place) = order.iter().enumerate().position(|(to, from)| to != *from) {
            let file = entries(&self.now.doc, List::Kexts).get(order[place]).cloned().unwrap_or_default();
            add("order", Level::Stop, "Drivers in the wrong order".into(), format!("{} has to come before the drivers that need it. Otherwise they don't load.", short(&file)), Some("Correct the Order"), way("Kernel/Add"));
        }
        for (needs, who, id) in self.needs() {
            add(&format!("needs:{id}"), Level::Problem, format!("{needs} is missing"), format!("{who} can't work without {needs}. Add it, or switch {who} off."), None, way("Kernel/Add"));
        }
        let on = |name: &str| self.on_kexts().any(|kext| kext.name().eq_ignore_ascii_case(name));
        if on("VirtualSMC") && on("FakeSMC") {
            add("smc", Level::Stop, "Two drivers for the same thing".into(), "VirtualSMC and FakeSMC both answer in the place of a Mac's chip. Use only one of them.".into(), Some("Switch FakeSMC Off"), way("Kernel/Add"));
        }
        if on("NootedRed") && on("WhateverGreen") {
            add("graphics", Level::Stop, "Two drivers for the graphics".into(), "NootedRed and WhateverGreen change the same parts of macOS. For the graphics of an AMD processor, use only NootedRed.".into(), Some("Switch WhateverGreen Off"), way("Kernel/Add"));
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
            let (title, what) = if logs == StartLogs::Off { ("Start logs are off", "OpenCore keeps no file about a start.") } else { ("Start logs are short", "OpenCore writes only mistakes to its file.") };
            let fix = self.downloads_for("logs").is_empty().then_some("Turn On");
            add("logs", Level::Advice, title.into(), format!("{what} If macOS does not start, turn on the full logs: they show how far it came. Turn them off again when everything works."), fix, way("Misc/Debug"));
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
        let model = self.text_in(&generic, "SystemProductName");
        let serial = self.text_in(&generic, "SystemSerialNumber");
        let id = model.parse::<MacModelId>().ok();
        if model.is_empty() {
            add("model", Level::Stop, "No Mac model is set".into(), "macOS needs to know which Mac this PC says it is.".into(), None, generic.clone());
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
        // AppleVTD / DMAR anti-panic audit.
        let dmar_entry = self.items("ACPI/Add").into_iter().find(|(path, _)| {
            self.is_on(path) && self.text_in(path, "Path").to_ascii_uppercase().contains("DMAR")
        });
        if let Some((dmar_path, _)) = dmar_entry {
            let drops_dmar = self.items("ACPI/Delete").into_iter().any(|(path, _)| {
                let mut sig_path = path.clone();
                sig_path.push(Step::Key("TableSignature".into()));
                self.is_on(&path)
                    && matches!(self.get(&sig_path).map(|e| e.value()), Some(Value::Data(sig)) if sig.as_slice() == b"DMAR")
            });
            if !drops_dmar {
                add(
                    "dmar:no-delete",
                    Level::Problem,
                    "OEM DMAR table is not dropped".into(),
                    "A patched DMAR table is enabled in ACPI/Add, but ACPI/Delete does not drop the OEM DMAR table. OpenCore must drop the original DMAR before loading SSDT-DMAR.aml.".into(),
                    None,
                    way("ACPI/Delete"),
                );
            }
            let disable_mapper = matches!(self.at("Kernel/Quirks/DisableIoMapper").map(|e| e.value()), Some(Value::Bool(true)));
            let disable_mapping = matches!(self.at("Kernel/Quirks/DisableIoMapperMapping").map(|e| e.value()), Some(Value::Bool(true)));
            if !disable_mapper && !disable_mapping {
                let file_name = self.text_in(&dmar_path, "Path");
                let full = self.spot.inside(List::Tables.folder(), &file_name);
                let missing_igpu_rmrr = self
                    .file(&full)
                    .and_then(|key| self.now.files.get(key).and_then(Option::as_deref))
                    .is_some_and(|bytes| !dmar_has_igpu_rmrr(bytes));
                if missing_igpu_rmrr {
                    add(
                        "dmar:igpu-rmrr",
                        Level::Problem,
                        "AppleVTD may corrupt Intel iGPU DMA".into(),
                        "DisableIoMapper and DisableIoMapperMapping are both off while SSDT-DMAR.aml has no iGPU (00:02.0) RMRR. On Intel UHD graphics this can cause pixel corruption or kernel panics. Enable DisableIoMapperMapping and preserve the iGPU RMRR in SSDT-DMAR.aml.".into(),
                        Some("Turn On DisableIoMapperMapping"),
                        way("Kernel/Quirks/DisableIoMapperMapping"),
                    );
                }
            }
        }
        // Intel iGPU properties audit (igfxfw / AAPL,GfxYTile / force-online / 2048 MB VRAM).
        let igpu_base = "DeviceProperties/Add/PciRoot(0x0)/Pci(0x2,0x0)";
        if self.at(&format!("{igpu_base}/AAPL,ig-platform-id")).is_some() {
            let stale: Vec<&str> = ["igfxfw", "AAPL,GfxYTile", "force-online"]
                .into_iter()
                .filter(|k| self.at(&format!("{igpu_base}/{k}")).is_some())
                .collect();
            if !stale.is_empty() {
                add(
                    "igpu:stale",
                    Level::Advice,
                    "Intel iGPU has unnecessary legacy properties".into(),
                    format!("{} can increase idle GPU utilization, heat, or artifacts on Intel UHD graphics. Removing them improves thermal and video stability.", stale.join(", ")),
                    Some("Remove Legacy iGPU Properties"),
                    way(igpu_base),
                );
            }
        }
        // Audio driver conflict audit (IOAudioHDA vs AppleALC on macOS Tahoe 26+).
        let has_ioaudiohda = self.items("Kernel/Add").into_iter().any(|(path, _)| {
            self.is_on(&path) && self.text_in(&path, "BundlePath").eq_ignore_ascii_case("IOAudioHDA.kext")
        });
        let has_applealc = self.items("Kernel/Add").into_iter().any(|(path, _)| {
            self.is_on(&path) && self.text_in(&path, "BundlePath").eq_ignore_ascii_case("AppleALC.kext")
        });
        if has_ioaudiohda && has_applealc {
            add(
                "audio:both",
                Level::Problem,
                "IOAudioHDA and AppleALC are both enabled".into(),
                "Running IOAudioHDA and AppleALC at the same time causes HD Audio controller conflicts. Use IOAudioHDA alone on macOS Tahoe 26+, or AppleALC alone on Sequoia 15 and older.".into(),
                None,
                way("Kernel/Add"),
            );
        }
        // OpenUSB4 vs legacy LNLUSB4 conflict audit (Intel 11th Gen–Core Ultra USB4/TB4).
        let has_openusb4 = self.items("Kernel/Add").into_iter().any(|(path, _)| {
            self.is_on(&path) && self.text_in(&path, "BundlePath").eq_ignore_ascii_case("OpenUSB4.kext")
        });
        let has_lnlusb4 = self.items("Kernel/Add").into_iter().any(|(path, _)| {
            self.is_on(&path) && self.text_in(&path, "BundlePath").eq_ignore_ascii_case("LNLUSB4.kext")
        });
        if has_openusb4 && has_lnlusb4 {
            add(
                "usb4:both",
                Level::Problem,
                "OpenUSB4 and legacy LNLUSB4 are both enabled".into(),
                "OpenUSB4.kext replaces LNLUSB4.kext for Intel 11th Gen–Core Ultra Thunderbolt 4 / USB4 controllers. Remove LNLUSB4.kext to avoid driver conflicts.".into(),
                None,
                way("Kernel/Add"),
            );
        }
        // S4 Safe Sleep / HibernationFixup check.
        let has_hibernation_fixup = self.items("Kernel/Add").into_iter().any(|(path, _)| {
            self.is_on(&path) && self.text_in(&path, "BundlePath").eq_ignore_ascii_case("HibernationFixup.kext")
        });
        let power_timeout_panic = matches!(self.at("Kernel/Quirks/PowerTimeoutKernelPanic").map(|e| e.value()), Some(Value::Bool(true)));
        if has_hibernation_fixup && power_timeout_panic {
            add(
                "sleep:power-timeout",
                Level::Advice,
                "PowerTimeoutKernelPanic is on with HibernationFixup".into(),
                "Turning PowerTimeoutKernelPanic off prevents spurious wake timeout kernel panics during S3/S4 sleep transitions on laptops.".into(),
                Some("Turn Off PowerTimeoutKernelPanic"),
                way("Kernel/Quirks/PowerTimeoutKernelPanic"),
            );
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

    /// The drivers that are switched on and in the folder.
    pub(crate) fn on_kexts(&self) -> impl Iterator<Item = &kext::Kext> {
        self.items("Kernel/Add").into_iter().filter(|(path, _)| self.is_on(path)).filter_map(|(path, _)| self.kext(&self.text_in(&path, "BundlePath")))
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
            ("order", _) => edit::reorder(&mut next.doc, &right_order(&self.now))?,
            (two @ ("smc" | "graphics"), _) => {
                let other = if two == "smc" { "FakeSMC" } else { "WhateverGreen" };
                for (path, _) in self.items("Kernel/Add") {
                    if self.kext(&self.text_in(&path, "BundlePath")).is_some_and(|kext| kext.name().eq_ignore_ascii_case(other)) {
                        off(next, &path)?;
                    }
                }
            }
            ("keys", what) => {
                // From the end, so that the numbers of the others stay right.
                for misfit in self.misfits().iter().rev() {
                    let base = || edit::base(&misfit.path).map(new_value).ok_or(EditError::Other);
                    match (what, misfit.what) {
                        ("missing", What::Missing) => set(next, &misfit.path, base()?)?,
                        ("type", What::WrongType) => {
                            let kept = self.get(&misfit.path).and_then(|entry| edit::converted(entry.value(), &misfit.path));
                            set(next, &misfit.path, match kept {
                                Some(kept) => kept,
                                None => base()?,
                            })?;
                        }
                        ("unknown", What::Unknown) => next.doc.apply(&[Change::Remove { path: misfit.path.clone() }])?,
                        _ => {}
                    }
                }
            }
            ("logs", _) => self.log_settings(next, true)?,
            ("menu", "show") => set(next, &way("Misc/Boot/PickerMode"), NewValue::Text("External".into()))?,
            ("menu", _) => {
                set(next, &way("Misc/Boot/PickerMode"), NewValue::Text("Builtin".into()))?;
                self.switch_menu(next, false)?;
            }
            ("vault", _) => set(next, &way("Misc/Security/Vault"), NewValue::Text("Optional".into()))?,
            ("scan", _) => set(next, &way("Misc/Security/ScanPolicy"), NewValue::Integer(0))?,
            ("serial", _) => self.new_numbers(next, random)?,
            ("usb", "old") => self.renew_maps(next),
            ("usb", _) => {
                let model = self.text_in(&way("PlatformInfo/Generic"), "SystemProductName");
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
            ("dmar", "igpu-rmrr") => set(next, &way("Kernel/Quirks/DisableIoMapperMapping"), NewValue::Bool(true))?,
            ("igpu", "stale") => {
                for key in ["igfxfw", "AAPL,GfxYTile", "force-online"] {
                    let p = way(&format!("DeviceProperties/Add/PciRoot(0x0)/Pci(0x2,0x0)/{key}"));
                    if next.doc.get(&p).ok().flatten().is_some() {
                        next.doc.apply(&[Change::Remove { path: p }])?;
                    }
                }
            }
            ("sleep", "power-timeout") => set(next, &way("Kernel/Quirks/PowerTimeoutKernelPanic"), NewValue::Bool(false))?,
            _ => return Err(EditError::NotThere),
        }
        Ok(())
    }
}

/// Returns `true` if a raw `DMAR` table contains an `RMRR` scoped to Intel iGPU `00:02.0`.
fn dmar_has_igpu_rmrr(raw: &[u8]) -> bool {
    if raw.len() < 48 || raw.get(..4) != Some(b"DMAR") {
        return false;
    }
    let Some(len_bytes) = raw.get(4..8).and_then(|s| <[u8; 4]>::try_from(s).ok()) else { return false };
    let total = (u32::from_le_bytes(len_bytes) as usize).min(raw.len());
    let mut at = 48usize;
    while at + 4 <= total {
        let Some(kind_b) = raw.get(at..at + 2).and_then(|s| <[u8; 2]>::try_from(s).ok()) else { break };
        let Some(elen_b) = raw.get(at + 2..at + 4).and_then(|s| <[u8; 2]>::try_from(s).ok()) else { break };
        let kind = u16::from_le_bytes(kind_b);
        let elen = u16::from_le_bytes(elen_b) as usize;
        if elen < 4 || at + elen > total {
            break;
        }
        if kind == 1 && elen >= 32 {
            // RMRR device scopes start at offset 24; single PCI endpoint 00:02.0 has [0x01, 8, _, _, _, 0x00, 0x02, 0x00].
            if let Some(scope) = raw.get(at + 24..at + 32) {
                if scope[0] == 0x01 && scope[1] == 8 && scope[5] == 0x00 && scope[6] == 0x02 && scope[7] == 0x00 {
                    return true;
                }
            }
        }
        at += elen;
    }
    false
}
