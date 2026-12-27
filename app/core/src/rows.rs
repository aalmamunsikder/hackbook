//! The rows of the check page, and what will not work.

use crate::drives::{may_not_show_in, MAY_NOT_SHOW};
use crate::pc::{mac, Pc};
use crate::report::{Note, Part, PartKind, Tone};
use crate::versions::Release;
use crate::words::{listed, short, Question};
use hackbook_types::{
    AudioRole, DeviceCategory, DeviceKey, DeviceVerdict, DeepSleep, FormFactor, GpuKind, GpuRole, GraphicsDriver, Message, Need, NetKind, NetworkDevice, Stability, SupportCell, SupportPath, Tri,
};
use serde::Serialize;

pub(crate) const NO_INTERNET: [&str; 3] = ["compat.release.noInternet", "compat.release.noInternetInInstaller", "compat.release.internetNotSure"];
/// What a version means for the Wi-Fi.
pub(crate) const WIFI: [&str; 6] = [
    "compat.release.wifiRemoved",
    "compat.release.wifiPatched",
    "compat.release.intelWifiAfterwards",
    "compat.release.intelWifiInstallerOpen",
    "compat.release.intelWifiOpen",
    "compat.release.intelWifi",
];

pub(crate) const OLD_SOUND: &str = "compat.release.oldLaptopSound";
pub(crate) const UNSTABLE: &str = "May be unstable";
const NO_DRIVER: &str = "No macOS driver";

/// The model of a row that this PC does not need.
pub(crate) const NOT_HERE: &str = "Not in this PC";
/// The model of the row about sleep if the firmware has none that macOS can use.
pub(crate) const NO_DEEP_SLEEP: &str = "No deep sleep found";

/// What will not work with macOS and has no row of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Missing {
    pub title: String,
    pub body: String,
    /// "Will not work", or "Stays off" if it is only a graphics card that macOS leaves alone.
    pub answer: &'static str,
    /// In the middle of a sentence: "Bluetooth", "the card reader".
    pub names: Vec<String>,
    /// The ones of them that will not work, and the cards that only stay off.
    #[serde(skip)]
    pub dead: Vec<String>,
    #[serde(skip)]
    pub off: Vec<String>,
}

impl Pc {
    pub(crate) fn parts(&self, main: Option<Release>) -> Vec<Part> {
        let mut rows = vec![self.cpu(main), self.gpu(main), self.drive_part(main), self.sound(main), self.network(NetKind::Ethernet, main), self.network(NetKind::WiFi, main)];
        if let Some(sleep) = main.and_then(|_| self.sleep()) {
            // A socket that the laptop does not have makes room for it.
            rows.retain(|row| row.kind != PartKind::Cable || row.model != NOT_HERE);
            rows.push(sleep);
        }
        rows
    }

    /// Only about a laptop, and only if the firmware says it. It stops nothing and changes no file.
    /// Source: Dortania's OpenCore Post-Install, "Fixing Sleep": macOS sleeps with an "S3 call" to the devices.
    fn sleep(&self) -> Option<Part> {
        if !self.is_laptop() {
            return None;
        }
        let (model, answer, title, first) = match self.profile().firmware.deep_sleep.or_unknown() {
            DeepSleep::NotFound => (
                NO_DEEP_SLEEP, "With limits", "This laptop may not sleep in macOS",
                "It seems to have only the light sleep of Windows, and macOS needs deep sleep. Shut it down instead of closing the lid.",
            ),
            DeepSleep::LightPreferred => (
                "Made for light sleep", "Not sure", "Sleep may not work in macOS",
                "This laptop prefers the light sleep of Windows, and macOS needs deep sleep. If it does not wake up, shut it down instead of closing the lid.",
            ),
            DeepSleep::Found | DeepSleep::Unknown => return None,
        };
        let body = format!("{first} Some BIOSes can turn deep sleep on, and the guide shows you how. You can continue now.");
        Some(part(PartKind::Sleep, "Sleep", model.into(), answer.into(), Tone::Care, Question::new(title, body)))
    }

    /// Answer, colour and note for one device in one version.
    fn device(&self, kind: PartKind, title: &str, model: String, key: &DeviceKey, main: Option<Release>) -> Part {
        let category = match kind {
            PartKind::Cpu => DeviceCategory::Processor,
            PartKind::Gpu => DeviceCategory::Graphics,
            PartKind::Drive => DeviceCategory::Drive,
            PartKind::Sound => DeviceCategory::Audio,
            PartKind::Cable => DeviceCategory::Ethernet,
            PartKind::Wifi => DeviceCategory::WiFi,
            // No device, so nothing has a verdict about it.
            PartKind::Sleep => DeviceCategory::Other,
        };
        let verdict = self.verdict_of(key, category);
        let (answer, tone) = answer(verdict, main);
        let note = verdict.map_or_else(|| Question { title: "Not in our list".into(), body: "Hackbook has no information about this part yet.".into() }, |v| self.says(&v.message, main));
        part(kind, title, model, answer, tone, note)
    }

    fn cpu(&self, main: Option<Release>) -> Part {
        let model = self.profile().cpu.display_name.clone();
        let mut row = self.device(PartKind::Cpu, "Processor", if model.is_empty() { "Not found".into() } else { model }, &DeviceKey::cpu(), main);
        if let Some(problem) = self.problem(main, &["compat.release.processorNotSure"]) {
            (row.answer, row.tone) = ("Not sure".into(), Tone::Care);
            row.note = note(self.says(problem, main));
        }
        if row.answer == NO_DRIVER {
            row.answer = "Not supported".into();
        }
        // An answer of a person stays visible, and so does what speaks against it.
        if let Some(cores) = self.told_cores() {
            row.note.body += &format!(" You told us that it has {}.", cores.words());
            if let Some(doubt) = &cores.doubt {
                row.note.body += &format!(" {doubt}");
            }
        }
        row
    }

    pub(crate) fn gpu(&self, main: Option<Release>) -> Part {
        let Some(gpu) = self.display(main) else {
            return absent(PartKind::Gpu, "Graphics", "Not found", "The scan did not list any graphics. That is a problem with the scan, not with your PC.");
        };
        let mut part = self.device(PartKind::Gpu, "Graphics", short(&gpu.name), &gpu.key, main);
        // What to do with the screen matters more than the general words.
        let about = ["compat.release.cableMove", "compat.release.plugMonitor", "compat.release.secondScreenDark", "compat.release.vgaOnly", "compat.release.rootPatch", "compat.release.driverPackage", "compat.release.slowGraphics", "compat.release.graphicsUntried", "compat.release.communityGraphics"];
        if let Some(problem) = self.problem(main, &about) {
            part.note = note(self.says(problem, main));
        }
        part
    }

    /// Nobody needs these for a version that Hackbook can't make.
    fn problem(&self, main: Option<Release>, keys: &[&str]) -> Option<&Message> {
        let problems = &self.can_make(main?)?.problems;
        keys.iter().find_map(|key| problems.iter().find(|p| p.key.as_str() == *key))
    }

    fn drive_part(&self, main: Option<Release>) -> Part {
        let all = &self.profile().drives;
        if all.is_empty() {
            return absent(PartKind::Drive, "Drives", "Not found", "The scan did not list any drives. Add one if this PC has none, then check again.");
        }
        // Two long names do not fit in one line.
        let names = match listed(&all.iter().map(|d| d.model.clone()).collect::<Vec<_>>()) {
            names if names.chars().count() <= 42 || all.len() == 1 => names,
            _ => format!("{} and {} more", all[0].model, all.len() - 1),
        };
        let row = |answer: &str, tone, q, caution| {
            let mut row = part(PartKind::Drive, "Drives", names.clone(), answer.into(), tone, q);
            row.note.caution = caution;
            row
        };
        let some = |count, every: &'static str, one: &'static str, many: &'static str| match count {
            n if n == all.len() => every,
            1 => one,
            _ => many,
        };
        let warning = |key: &str| self.compat.warnings.iter().find(|w| w.key.as_str() == key).map(|w| (w, self.says(w, main)));
        let hidden = all.iter().filter(|d| d.behind_vmd_or_raid == Tri::Yes).count();
        if hidden > 0 {
            let q = warning("compat.driveHidden").map_or_else(|| Question::new("Back up your files first", "A BIOS setting hides a drive from macOS. Changing it can stop Windows from starting until you change it back."), |(_, q)| q);
            // Without another drive, nothing can be made before the change.
            let all_hidden = if self.main_release().is_some() { "Change later" } else { "Change first" };
            return row(some(hidden, all_hidden, "One is hidden", "Some are hidden"), Tone::Care, q, true);
        }
        if self.usable().is_empty() && self.main_release().is_some() {
            return row("Not usable", Tone::Bad, Question::new("macOS needs another drive", "None of the drives in this PC can take macOS. Another internal SSD solves this."), false);
        }
        // What Hackbook does to a drive is said before what may go wrong with others.
        if let Some((w, q)) = warning("compat.driveKeptAway") {
            return row(some(w.devices.len(), NO_DRIVER, "One stays hidden", "Some stay hidden"), Tone::Care, q, false);
        }
        if let Some((_, q)) = warning("compat.driveModeSeen") {
            return row("Not sure", Tone::Care, q, true);
        }
        if let Some((_, q)) = warning("compat.driveModeNotKnown") {
            return row("Not sure", Tone::Care, q, false);
        }
        if let Some((w, q)) = warning(MAY_NOT_SHOW).filter(|_| main.is_some_and(may_not_show_in)) {
            return row(some(w.devices.len(), "Not sure", "One may not show", "Some may not show"), Tone::Care, q, true);
        }
        // One drive without a driver says nothing about the others.
        let unusable: Vec<_> = all.iter().filter_map(|d| self.verdict_of(&d.key, DeviceCategory::Drive)).filter(|v| v.known && v.support.is_empty()).collect();
        if let Some(first) = unusable.first().filter(|_| unusable.len() < all.len()) {
            return row(some(unusable.len(), NO_DRIVER, "One can't be used", "Some can't be used"), Tone::Care, self.says(&first.message, main), false);
        }
        let first = all.iter().filter_map(|d| self.verdict_of(&d.key, DeviceCategory::Drive)).max_by_key(|v| rank(answer(Some(v), main).1));
        let (answer, tone) = answer(first, main);
        if let Some(note) = all.iter().find_map(|d| self.drive_note(d, main)).filter(|_| tone == Tone::Good) {
            return row("Needs a look", Tone::Care, Question::new(note.title, note.body), true);
        }
        let q = match first {
            Some(v) if all.len() == 1 || tone != Tone::Good => self.says(&v.message, main),
            _ => Question::new("macOS should work with all your drives", "You choose the drive for macOS in the next step. It will be erased, so a separate drive is best."),
        };
        row(&answer, tone, q, false)
    }

    pub(crate) fn sound_chip(&self) -> Option<&hackbook_types::AudioDevice> {
        self.profile().audio.iter().find(|a| a.role == AudioRole::AnalogueCodec)
    }

    pub(crate) fn sound(&self, main: Option<Release>) -> Part {
        let Some(chip) = self.sound_chip() else {
            return absent(PartKind::Sound, "Sound", "Chip not found", "Your system does not show the sound chip of this PC, so Hackbook can't tell whether the speakers will work. A USB headset is a safe backup.");
        };
        let mut row = self.device(PartKind::Sound, "Sound", short(&chip.name), &chip.key, main);
        if let Some(problem) = self.problem(main, &["compat.release.tahoeSound", "compat.release.tahoeSoundPatched", OLD_SOUND]) {
            row.note = note(self.says(problem, main));
            if problem.key.as_str() == OLD_SOUND {
                (row.answer, row.tone) = ("Not sure".into(), Tone::Care);
            }
        }
        row
    }

    pub(crate) fn network(&self, kind: NetKind, main: Option<Release>) -> Part {
        let (part_kind, title) = if kind == NetKind::Ethernet { (PartKind::Cable, "Network cable") } else { (PartKind::Wifi, "Wi-Fi") };
        let internet = self.problem(main, &NO_INTERNET);
        let mut row = match self.best_network(kind, main) {
            Some((device, (answer, tone))) => {
                let mut row = self.device(part_kind, title, short(&device.name), &device.key, main);
                (row.answer, row.tone) = (answer, tone);
                row
            }
            // The scan found an adapter, but not what it is for.
            None if self.unknown_network().is_some() => {
                let name = self.unknown_network().map(|n| short(&n.name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Network adapter".into());
                let q = Question::new("We don't know this network adapter", format!("Hackbook can't tell what {name} is for, or whether macOS has a driver for it."));
                part(part_kind, title, name, "Not known".into(), Tone::Plain, q)
            }
            None if kind == NetKind::Ethernet && internet.is_some() => part(part_kind, title, "No socket found".into(), "Adapter needed".into(), Tone::Care, Question::new("", "")),
            None => absent(part_kind, title, NOT_HERE, "Nothing to do."),
        };
        let about = if kind == NetKind::Ethernet { internet.or(self.problem(main, &["compat.release.cableUnstable"])) } else { self.problem(main, &WIFI) };
        if let Some(problem) = about {
            row.note = note(self.says(problem, main));
        }
        row
    }

    /// The best device of this kind, because one that works is enough.
    pub(crate) fn best_network(&self, kind: NetKind, main: Option<Release>) -> Option<(&NetworkDevice, (String, Tone))> {
        let devices = self.profile().network.iter().filter(|n| n.kind == kind);
        devices.map(|n| (n, self.network_answer(n, main))).min_by_key(|(_, (_, tone))| rank(*tone))
    }

    pub(crate) fn unknown_network(&self) -> Option<&NetworkDevice> {
        self.profile().network.iter().find(|n| n.kind == NetKind::Unknown)
    }

    fn network_answer(&self, device: &NetworkDevice, main: Option<Release>) -> (String, Tone) {
        let category = if device.kind == NetKind::Ethernet { DeviceCategory::Ethernet } else { DeviceCategory::WiFi };
        let verdict = self.verdict_of(&device.key, category);
        let network = main.and_then(|r| verdict?.network.get(&mac(r)));
        match network.map(|n| (n.works_in_installer, n.works_in_macos)) {
            Some((Tri::Yes, Tri::Yes)) if verdict.is_some_and(|v| v.message.key.as_str() == "compat.device.cableUnstable") => (UNSTABLE.into(), Tone::Care),
            Some((Tri::Yes, Tri::Yes)) => answer(verdict, main),
            Some((_, Tri::Yes)) => ("After installing".into(), Tone::Care),
            Some((_, Tri::No)) => ("Will not work".into(), Tone::Bad),
            Some((_, Tri::Unknown)) => ("Not known".into(), Tone::Plain),
            None => answer(verdict, main),
        }
    }

    /// Whether macOS has a way to use this graphics device in this version, whatever else is in the PC.
    fn could_show(&self, key: &DeviceKey, release: Release) -> bool {
        self.verdict_of(key, DeviceCategory::Graphics).is_some_and(|verdict| verdict.support.contains_key(&mac(release)))
    }

    /// The only driver has a licence that forbids what Hackbook does.
    fn has_closed_driver(&self, key: &DeviceKey, release: Release) -> bool {
        let cell = self.verdict_of(key, DeviceCategory::Graphics).and_then(|verdict| verdict.support.get(&mac(release)));
        cell.is_some_and(|cell| cell.needs.contains(&Need::GraphicsDriver(GraphicsDriver::NootRx)))
    }

    fn has_built_in_screen(&self) -> bool {
        let profile = self.profile();
        profile.has_internal_panel.is_yes() || matches!(profile.form_factor.or_unknown(), FormFactor::Laptop | FormFactor::Tablet | FormFactor::AllInOne)
    }

    /// Bluetooth has no row, so its experiment is told with the notes about the PC. One chip that is none is enough.
    pub(crate) fn young_bluetooth(&self, main: Option<Release>) -> Option<Question> {
        let release = mac(main?);
        let radios = self.compat.devices.iter().filter(|d| d.category == DeviceCategory::Bluetooth);
        let mut cells = radios.filter_map(|d| Some((d, d.support.get(&release)?))).peekable();
        let first = cells.peek()?.0;
        cells.all(|(_, cell)| cell.stability == Stability::Experimental).then(|| self.says(&first.message, main))
    }

    /// What has no row of its own and will not work in this version. A part that nobody knows is not in it.
    pub(crate) fn missing(&self, main: Option<Release>) -> Option<Missing> {
        let release = main?;
        let verdict = self.can_make(release)?;
        let kinds = [(DeviceCategory::Bluetooth, "Bluetooth"), (DeviceCategory::CardReader, "the card reader"), (DeviceCategory::FingerprintReader, "the fingerprint reader")];
        let mut names = Vec::new();
        for (category, name) in kinds {
            let mut found = self.compat.devices.iter().filter(|d| d.category == category).peekable();
            // One that works is enough.
            if found.peek().is_some() && found.all(|d| d.known && !d.support.contains_key(&mac(release))) {
                names.push(name.to_owned());
            }
        }
        let off = |gpu: &&hackbook_types::Gpu| {
            let off = verdict.gpu_plan.as_ref().and_then(|plan| plan.role(&gpu.key)) == Some(GpuRole::Disabled);
            off && gpu.kind.or_unknown() == GpuKind::Discrete
        };
        // A card that macOS could use in this version, but leaves alone, has its own reason.
        let (able, not): (Vec<_>, Vec<_>) = self.profile().gpus.iter().filter(off).partition(|gpu| self.could_show(&gpu.key, release));
        let called = |gpu: &&hackbook_types::Gpu| format!("the {}", short(&gpu.name));
        names.extend(not.iter().map(called));
        let off: Vec<String> = able.iter().map(called).collect();
        let mut body = Vec::new();
        if !names.is_empty() {
            body.push(format!("{} will not work in macOS {}.", start(&listed(&names)), release.name()));
        }
        if !off.is_empty() {
            let stays = if off.len() == 1 { "stays" } else { "stay" };
            let shows = self.display(main).map(|gpu| short(&gpu.name)).unwrap_or_default();
            let why = if self.displays.len() > 1 {
                format!("because macOS uses the {shows} for the screen.")
            } else if able.iter().all(|gpu| self.has_closed_driver(&gpu.key, release)) {
                format!("because the licence of {} driver does not let Hackbook use it. macOS uses the {shows} for the screen.", if off.len() == 1 { "its" } else { "their" })
            } else if self.has_built_in_screen() {
                format!("because the built-in screen hangs on the {shows}, and macOS can't switch between the two.")
            } else {
                format!("because macOS uses the {shows} for the screen.")
            };
            body.push(format!("{} {stays} off in macOS {}, {why}", start(&listed(&off)), release.name()));
        }
        if body.is_empty() {
            return None;
        }
        body.push("Nothing changes in the system you use now.".into());
        let (title, answer) = if names.is_empty() { ("What stays off", "Stays off") } else { ("What will not work", "Will not work") };
        let dead = names.clone();
        names.extend(off.iter().cloned());
        Some(Missing { off, dead, title: title.into(), body: body.join(" "), answer, names })
    }
}

/// The start of a sentence.
pub(crate) fn start(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn rank(tone: Tone) -> u8 {
    match tone {
        Tone::Good => 0,
        Tone::Care => 1,
        Tone::Plain => 2,
        Tone::Bad => 3,
    }
}

fn answer(verdict: Option<&DeviceVerdict>, main: Option<Release>) -> (String, Tone) {
    let Some(verdict) = verdict.filter(|v| v.known) else { return ("Not known".into(), Tone::Plain) };
    match main {
        // No version is possible. This is what the best one for this part would say.
        None => verdict.support.values().map(in_version).min_by_key(|(_, tone)| rank(*tone)).unwrap_or((NO_DRIVER.into(), Tone::Bad)),
        Some(_) if verdict.support.is_empty() => (NO_DRIVER.into(), Tone::Bad),
        Some(release) => verdict.support.get(&mac(release)).map_or_else(|| (format!("Not in {}", release.name()), Tone::Care), in_version),
    }
}

fn in_version(cell: &SupportCell) -> (String, Tone) {
    match cell {
        cell if cell.stability == Stability::Experimental => ("Experimental".into(), Tone::Care),
        cell if matches!(cell.path, SupportPath::RootPatch | SupportPath::PostInstall) => ("Needs extra steps".into(), Tone::Care),
        cell if cell.stability == Stability::Community || cell.renderer_limited => ("With limits".into(), Tone::Care),
        _ => ("Should work".into(), Tone::Good),
    }
}

pub(crate) fn note(q: Question) -> Note {
    Note { title: q.title, body: q.body, caution: false }
}

fn part(kind: PartKind, title: &str, model: String, answer: String, tone: Tone, q: Question) -> Part {
    Part { kind, title: title.into(), model, answer, tone, note: note(q) }
}

fn absent(kind: PartKind, title: &str, model: &str, body: &str) -> Part {
    part(kind, title, model.into(), "Not found".into(), Tone::Plain, Question { title: model.into(), body: body.into() })
}
