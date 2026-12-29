//! What the person has to know and do once the startup files are ready: on the last page and
//! in `START HERE.html`. The engine decides; this file puts its answers in order.

use crate::graphics::Driver;
use crate::guide::{line, save, Line, PHOTO};
use crate::install::{DVMT, SATA, SATA_OR_VMD, VMD};
use crate::pc::{Pc, CAN_MAKE_STICKS};
use crate::versions::Release;
use crate::words::Question;
use hackbook_config::variants::{Variant, VariantId};
use hackbook_prepare::{try_words, Summary};
use hackbook_types::{BootMode, CpuVendor, DeepSleep, Evidence, GpuRole, GraphicsDriver, Message, MessageKey, Need, RuleId, SecureBoot, Severity, StorageMode, Tri};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advice {
    /// What the person should know about these files.
    pub notes: Vec<Question>,
    pub bios: Bios,
    /// What to do with the folder now, and what is not ready yet.
    pub next: Vec<Line>,
    /// What to use if macOS does not start or a part does not work, in the order to try.
    pub tries: Vec<Try>,
    /// Every number for the sound chip, the usual one first. Files from before Hackbook 1.3 don't have it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bios {
    /// Measured as wrong, or always needed and nobody could measure it.
    pub must: Vec<Line>,
    /// Only if the person sees it. What is measured as right is in neither list.
    pub check: Vec<Line>,
    pub save: Line,
    /// How to open the BIOS by hand.
    pub open: String,
}

/// One alternative. Each changes one thing. What it changes and what the person sees are apart,
/// because files with the change in them do not have the fault.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Try {
    pub id: String,
    /// The name of the change: "Sound settings number 2".
    pub title: String,
    /// What it does, and what to do about it.
    pub body: String,
    /// What the change is for: "Against missing sound." It fits beside files that have it.
    pub purpose: String,
    /// What the person sees when it may help. Only for a change that is not in the files.
    pub symptom: String,
    /// More about it.
    pub symptom_text: String,
    /// It is in the finished files.
    pub used: bool,
}

/// These are in the list of BIOS settings.
const IN_BIOS: [&str; 3] = ["config.cfgLock", "config.turnOffResizableBar", "config.networkNeedsVtd"];

fn has(summary: &Summary, key: &str) -> bool {
    summary.notices.iter().any(|notice| notice.key.as_str() == key)
}

/// `fitting` are the alternatives of the plan without any of them, and `used` the ones in the files.
pub fn advice(pc: &Pc, release: Release, told: &[Question], summary: &Summary, fitting: &[Variant], used: &[VariantId]) -> Advice {
    // The engine tells nothing about parts that no file is for.
    let camera = pc.compat.warnings.iter().filter(|w| w.key.as_str() == "compat.cameraNo");
    let mut notes = notes(pc, release, told, &summary.notices.iter().chain(camera).cloned().collect::<Vec<_>>());
    if let Some(cores) = pc.told_cores() {
        let doubt = cores.doubt.as_ref().map(|doubt| format!(" {doubt}")).unwrap_or_default();
        let body = format!("These files are made for {}, the number that you told us.{doubt} If it is wrong, check this PC again, enter the right number and make the files again.", cores.words());
        notes.push(Question::new("Check the number of cores", body));
    }
    Advice {
        notes,
        bios: bios(pc, summary, used),
        next: next(pc, release),
        tries: tries(fitting, used),
        sounds: summary.kexts.audio.iter().flat_map(|audio| std::iter::once(audio.layout).chain(audio.alternatives.iter().copied())).collect(),
    }
}

/// The number in the name of a try.
fn number_of(id: &str) -> Option<u16> {
    match id.parse() {
        Ok(VariantId::SoundLayout(number)) => Some(number),
        _ => None,
    }
}

impl Advice {
    /// The number of the sound settings in the files, as far as it is known.
    pub fn sound(&self) -> Option<u16> {
        self.tries.iter().filter(|one| one.used).find_map(|one| number_of(&one.id)).or(self.sounds.first().copied())
    }

    /// Every number for the sound chip. Older files know only the first ones, and not the usual one.
    pub fn all_sounds(&self) -> Vec<u16> {
        if self.sounds.is_empty() { self.tries.iter().filter_map(|one| number_of(&one.id)).collect() } else { self.sounds.clone() }
    }

    /// The files have this number now.
    pub fn use_sound(&mut self, number: u16) {
        let sound = |number| Variant { id: VariantId::SoundLayout(number), rule: RuleId::from_static("05.V-06"), symptom: MessageKey::from_static("config.symptom.noSound"), evidence: Evidence::Verified };
        let all = self.all_sounds();
        let at = self.tries.iter().position(|one| number_of(&one.id).is_some());
        self.tries.retain(|one| number_of(&one.id).is_none());
        let in_use = self.tries.iter().filter(|one| one.used).count();
        // The usual number is no try. Files that don't know it have it as one.
        if self.sounds.first() != Some(&number) {
            self.tries.splice(in_use..in_use, one(&sound(number), true));
        }
        let after = all.iter().skip_while(|other| **other != number).skip(1);
        let others: Vec<Try> = after.take(SOUNDS).filter_map(|other| one(&sound(*other), false)).collect();
        let at = at.unwrap_or(usize::MAX).clamp(self.tries.iter().filter(|one| one.used).count(), self.tries.len());
        self.tries.splice(at..at, others);
    }
}

/// The person has to get something before the installation, so nobody may miss these.
const TO_GET: [&str; 9] = [
    "kexts.netNone",
    "kexts.netNoneInstalling",
    "kexts.netUnsure",
    "kexts.cableOnlyUnstable",
    "kexts.wifiRemovedByApple",
    "kexts.wifiRemovedTry",
    "kexts.wifiAfterPatches",
    "kexts.wifiAfterwards",
    "kexts.wifiMaybeAfterwards",
];
/// Nobody can do anything about these.
const NOTHING_TO_DO: [&str; 2] = ["smbios.uncertain", "smbios.placeholderBoardCode"];

/// The notices of the engine: first what to get, then the warnings, and last what only informs. What the person has read before in the same words is left out.
pub(crate) fn notes(pc: &Pc, release: Release, told: &[Question], notices: &[Message]) -> Vec<Question> {
    let mut notices: Vec<_> = notices.iter().filter(|n| !IN_BIOS.contains(&n.key.as_str())).collect();
    let to_get = |n: &Message| n.severity >= Severity::Warning && TO_GET.contains(&n.key.as_str());
    notices.sort_by_key(|n| (NOTHING_TO_DO.contains(&n.key.as_str()), std::cmp::Reverse((n.severity == Severity::Blocker, to_get(n), n.severity))));
    let mut notes = Vec::new();
    for note in notices.into_iter().map(|n| pc.says(n, Some(release))) {
        if !told.contains(&note) && !notes.contains(&note) {
            notes.push(note);
        }
    }
    notes
}

fn bios(pc: &Pc, summary: &Summary, used: &[VariantId]) -> Bios {
    const OFF: Option<&str> = Some("Set to Off");
    const ON: Option<&str> = Some("Set to On");
    let profile = pc.profile();
    let (mut must, mut check) = (Vec::new(), Vec::new());

    if let Some(drive) = profile.drive(&summary.resolved.install_drive).filter(|_| summary.resolved.pending_drive_mode_change) {
        let modes = || profile.storage.iter().map(|c| c.mode);
        let own = drive.controller.as_ref().and_then(|key| profile.storage_controller(key)).map(|c| c.mode);
        let risk = if pc.windows().is_no() { "" } else { " Windows may stop starting until you change it back." };
        if drive.behind_vmd_or_raid != Tri::Yes {
            check.push(line(SATA_OR_VMD, format!("Only if RAID or VMD is on now, because macOS can't see your drive then.{risk}"), Some("Set to AHCI, VMD to Off")));
        } else if own == Some(StorageMode::Vmd) || (own != Some(StorageMode::RaidRst) && modes().any(|m| m == StorageMode::Vmd)) {
            must.push(line(VMD, format!("It hides your drive from macOS now.{risk}"), OFF));
        } else {
            must.push(line(SATA, format!("It says RAID now, and macOS can't see your drive then.{risk}"), Some("Set to AHCI")));
        }
    }
    match profile.firmware.secure_boot.or_unknown() {
        SecureBoot::Enabled | SecureBoot::Unknown => must.push(pc.secure_boot_row()),
        SecureBoot::Disabled | SecureBoot::NotSupported => {}
    }
    match profile.firmware.boot_mode.or_unknown() {
        BootMode::Uefi => check.push(line("CSM or Legacy mode", "An old way to start. Many newer PCs don't have it. If a system on this PC does not start afterwards, turn it on again. Nothing is lost.", OFF)),
        BootMode::Legacy => must.push(line("CSM or Legacy mode", "macOS needs the newer way of starting up, called UEFI. The system you use now was started the old way, so turn this on again when you want to go back to it. Nothing is lost.", OFF)),
        BootMode::Unknown => must.push(line("CSM or Legacy mode", "macOS needs the newer way of starting up, called UEFI. If your usual system does not start afterwards, turn this on again. Nothing is lost.", OFF)),
    }
    // The name on Lenovo's laptops. "Windows and Linux" is the light sleep there and "Linux S3" the deep one.
    // Source: https://docs.lenovocdrt.com/ref/bios/settings/thinkpad/power/ ("Sleep State").
    if pc.is_laptop() && matches!(profile.firmware.deep_sleep.or_unknown(), DeepSleep::NotFound | DeepSleep::LightPreferred) {
        check.push(line("Sleep State", "Linux and Linux S3 both mean deep sleep here, but Windows and Linux is the light one. Nothing is installed. Many laptops don't have this setting.", Some("Set to S3")));
    }
    let driver = Driver::of(&summary.resolved.needs, summary.resolved.target.release);
    if driver == Some(Driver::WhateverXe) {
        check.push(line(DVMT, "Gives the graphics the memory that their driver needs. Many PCs don't have this setting.", Some("Set to 96 MB")));
    }
    // Its author asks for 512 MB at least, and for 1 GB or more to work well.
    if summary.resolved.needs.contains(&Need::GraphicsDriver(GraphicsDriver::NootedRed)) {
        check.push(line("UMA Frame Buffer Size", "Gives the graphics in your processor the memory that their driver needs, 512 MB at least. It can also be called VRAM or iGPU Memory. Many laptops don't have this setting.", Some("Set to 1 GB or more")));
    }
    if has(summary, "config.networkNeedsVtd") {
        must.push(line("VT-d", "Your network adapter works in macOS only with it.", ON));
    }
    let card = |gpu: &&hackbook_types::Gpu| summary.resolved.gpu.role(&gpu.key) != Some(GpuRole::Disabled);
    let cards: Vec<_> = profile.discrete_gpus().filter(card).collect();
    if used.contains(&VariantId::PciAddresses) {
        // The alternative is for a BIOS without this setting. Never both.
        check.push(line("Above 4G Decoding", "These files do its work, and both together don't go well.", OFF));
    } else if !profile.form_factor.or_unknown().is_portable() {
        let amd = profile.cpu.vendor.or_unknown() == CpuVendor::Amd;
        let why = if cards.is_empty() { "Gives the parts of your PC the room they need." } else { "Gives your graphics card the room it needs." };
        // Dortania knows of trouble only on some AMD boards of these two (08, B04).
        let maker = pc.maker().to_lowercase();
        let careful = amd && ["gigabyte", "asrock"].iter().any(|name| maker.contains(name));
        let undo = if careful { " If the network or Windows has trouble afterwards, turn it off again. Then make new files with the change Another place for the parts in memory." } else { "" };
        let list = if amd || driver == Some(Driver::NullMoth) { &mut must } else { &mut check };
        list.push(line("Above 4G Decoding", format!("{why}{undo}"), ON));
    }
    if has(summary, "config.turnOffResizableBar") {
        let on = cards.iter().any(|gpu| gpu.large_bar.tri() == Tri::Yes);
        let (list, now) = if on { (&mut must, "It is on now. ") } else { (&mut check, "") };
        list.push(line("Resizable BAR or Smart Access Memory", format!("{now}macOS does not work well with it. Games in Windows may be a little slower without it."), OFF));
    }
    if has(summary, "config.cfgLock") {
        check.push(line("CFG Lock", "Lets macOS control the speed of the processor. Most PCs don't show this setting, and the files work without it too.", OFF));
    }
    Bios {
        must,
        check,
        save: save(),
        open: format!("{} {PHOTO}", pc.how_to_open()),
    }
}

/// What to do with the finished folder. It depends on this Hackbook and not on the files, so files
/// from before get the words of today.
pub fn next(pc: &Pc, release: Release) -> Vec<Line> {
    let name = release.name();
    let stick = if CAN_MAKE_STICKS {
        line("Make the USB stick next", format!("Hackbook gets macOS {name} from Apple and puts it on the stick with these files. Have a USB stick of 4 GB or more ready. If all of macOS should go on it, so that the installation needs no internet, it has to be one of 16 or 32 GB."), None)
    } else {
        line("The USB stick is still missing", "Hackbook can't make it on this system yet, and without it you can't install macOS. On this PC, Hackbook can make it in Linux.", None)
    };
    let mut next = vec![
        stick,
        line("Keep the folder", format!("It holds what this PC needs to start macOS {name}. Don't share it, because the serial numbers in it are made for this PC."), None),
        line("Don't put the folder on a drive of this PC", "In the wrong place it can keep the system you use now from starting.", None),
        line("Leave the BIOS as it is for now", "Nothing on this PC was changed. You need the BIOS settings only when you start from the stick.", None),
    ];
    next.extend(pc.monitor(release));
    next.extend(pc.windows_key());
    next
}

/// More of them would be a list that nobody can use. The next ones follow once these were tried.
const SOUNDS: usize = 3;

/// The ones in use first, and then the others in the order of the engine.
fn tries(fitting: &[Variant], used: &[VariantId]) -> Vec<Try> {
    let is_sound = |id: VariantId| matches!(id, VariantId::SoundLayout(_));
    // Of the settings for the sound, only those after the one in use. The others were tried.
    let sound_in_use = fitting.iter().position(|v| is_sound(v.id) && used.contains(&v.id));
    let mut sounds = 0;
    let others = fitting.iter().enumerate().filter(|(at, v)| {
        if used.contains(&v.id) || (is_sound(v.id) && sound_in_use.is_some_and(|tried| *at < tried)) {
            return false;
        }
        sounds += usize::from(is_sound(v.id));
        !is_sound(v.id) || sounds <= SOUNDS
    });
    let in_use = used.iter().filter_map(|id| fitting.iter().find(|v| v.id == *id));
    in_use.map(|v| (v, true)).chain(others.map(|(_, v)| (v, false))).filter_map(|(v, used)| one(v, used)).collect()
}

fn one(variant: &Variant, used: bool) -> Option<Try> {
    let words = try_words(variant)?;
    let body = format!("{} {}", words.text, words.next).trim().to_owned();
    Some(Try { id: variant.id.to_string(), title: words.title, body, purpose: words.purpose, symptom: words.symptom, symptom_text: words.symptom_text, used })
}

/// These two change the same thing, so only one of them can be in the files.
pub(crate) fn same_thing(a: VariantId, b: VariantId) -> bool {
    use VariantId::{SecondScreenA, SecondScreenB, SoundLayout};
    a == b || matches!((a, b), (SoundLayout(_), SoundLayout(_)) | (SecondScreenA, SecondScreenB) | (SecondScreenB, SecondScreenA))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_sound_setting_takes_the_place_of_the_last() {
        let bios = Bios { must: vec![], check: vec![], save: line("a", "b", None), open: String::new() };
        let other = |id: &str, used| Try { id: id.into(), title: String::new(), body: String::new(), purpose: String::new(), symptom: String::new(), symptom_text: String::new(), used };
        let mut advice = Advice { notes: vec![], bios, next: vec![], tries: vec![other("noStartText", true), other("pciAddresses", false), other("freshUsb", false)], sounds: vec![11, 12, 13, 21, 66] };
        let ids = |advice: &Advice| advice.tries.iter().map(|one| format!("{}{}", one.id, if one.used { "*" } else { "" })).collect::<Vec<_>>();
        assert_eq!(advice.sound(), Some(11));
        advice.use_sound(12);
        assert_eq!((advice.sound(), ids(&advice)), (Some(12), ["noStartText*", "soundLayout:12*", "pciAddresses", "freshUsb", "soundLayout:13", "soundLayout:21", "soundLayout:66"].map(String::from).to_vec()));
        advice.use_sound(66);
        assert_eq!((advice.sound(), ids(&advice)), (Some(66), ["noStartText*", "soundLayout:66*", "pciAddresses", "freshUsb"].map(String::from).to_vec()));
        advice.use_sound(11);
        assert_eq!((advice.sound(), advice.tries.iter().filter(|one| one.used).count()), (Some(11), 1));
        // Files from before Hackbook 1.3.
        let old = Advice { sounds: vec![], tries: vec![other("soundLayout:7", true), other("soundLayout:3", false)], ..advice };
        assert_eq!((old.sound(), old.all_sounds()), (Some(7), vec![7, 3]));
    }

    /// Only a few notes are visible at first, so what the person has to get must be one of them.
    #[test]
    fn what_to_get_comes_first_and_what_nobody_can_change_last() {
        let pc = crate::pc::from_detection(serde_json::from_str(include_str!("../tests/desktop.json")).unwrap()).unwrap();
        let warning = |key| Message::warning(key).with("device", "Example").with("macos", "macOS Tahoe").with("model", "MacPro7,1");
        let notices = [warning("smbios.uncertain"), Message::info("kexts.audioTry"), warning("kexts.audioTahoe"), warning("kexts.wifiMaybeAfterwards"), warning("kexts.netNoneInstalling")];
        let titles: Vec<_> = notes(&pc, Release::Tahoe, &[], &notices).into_iter().map(|n| n.title).collect();
        assert_eq!(titles, [
            "Wi-Fi may not work",
            "The installer has no internet with this PC alone",
            "No built-in sound in macOS Tahoe",
            "Sound may need a second try",
            "We had to guess one setting",
        ]);
    }
}
