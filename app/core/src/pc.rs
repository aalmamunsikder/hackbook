//! The real check. It runs the engine and turns the answer into the parts, words and
//! choices that the screens show. The engine decides; this file only chooses what to show.
//!
//! The rows of the check page are in `rows`, the drives in `drives`, the versions in `offers`.

use crate::report::{Graphics, Part, PartKind, Report, Tone, Verdict};
pub use crate::rows::Missing;
use crate::rows::{note, start, NOT_HERE, NO_DEEP_SLEEP};
use crate::versions::{Choice, Release};
pub use crate::words::Question;
use crate::words::{in_one, listed, no_text, says, short, words_for, words_of, Words};
use hackbook_compat::{assess_with_models, resolve, why_not, ResolveError};
use hackbook_data::HardwareData;
use hackbook_detect::{CoreDoubt, Detection, QuestionCode};
use hackbook_fetch::Catalogue;
use hackbook_prepare::rehearse;
use hackbook_smbios::choose_model;
use hackbook_types::{
    BlockerCode, Choices, CompatReport, Consent, DeviceCategory, DeviceKey, DeviceVerdict, FormFactor, GpuKind, HardwareProfile, MacRelease, Message, ReleaseStatus,
    ReleaseVerdict, ResolvedPlan,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

/// One PC that was really checked.
pub struct Pc {
    pub detection: Detection,
    pub compat: CompatReport,
    /// Versions that macOS allows, but that Hackbook can't make files for today, with the reason.
    pub not_yet: BTreeMap<MacRelease, Message>,
    /// It comes from a saved report, so it may be another PC.
    pub opened: bool,
    /// The number of cores is open, and with it Hackbook could make files for some version.
    asks_cores: bool,
    /// The graphics devices that the person can choose from, with the versions that each can show. Empty without a choice.
    pub(crate) displays: Vec<(DeviceKey, Vec<Release>)>,
}

/// Everything the check and choose screens need.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct View {
    pub report: Report,
    pub verdict: Verdict,
    pub focus: usize,
    pub choices: Vec<Choice>,
    /// The drive to suggest.
    pub drive: Option<String>,
    /// Title and sentence of the result. The sample PCs have their own words.
    pub words: Option<Question>,
    /// Why some versions are missing.
    pub older: Option<Question>,
    /// The pictures show a laptop.
    pub laptop: bool,
    /// The scan could not tell a laptop from a desktop. The answer goes to `Pc::with_shape`.
    pub asks_shape: bool,
    /// The scan could not count the real cores of the processor, and Hackbook needs the number to
    /// make the files. The answer goes to `Pc::with_cores`.
    pub asks_cores: bool,
    /// The number of cores that the person told us, to show and to change with `Pc::with_cores`.
    /// `None` if the scan has counted them or nobody was asked.
    pub cores: Option<Cores>,
    /// Things to know that belong to no single part.
    pub notes: Vec<Question>,
    /// What will not work with macOS and has no row of its own.
    pub missing: Option<Missing>,
    /// What Hackbook can't do yet on this system, to say before the build. `None` for a sample PC
    /// and if nothing can be made.
    pub limit: Option<Question>,
    /// The graphics devices that the person can choose from. Empty if there is nothing to choose. The answer goes to
    /// `Pc::with_display`.
    pub displays: Vec<Display>,
}

/// A graphics device that can show the picture of macOS.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Display {
    pub id: String,
    pub name: String,
    /// "For macOS Sequoia and Tahoe".
    pub text: String,
    /// macOS uses this one now.
    pub now: bool,
}

/// A number of cores that the person told us.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Cores {
    pub count: u16,
    /// "8 cores, as you told us".
    pub text: String,
    /// Why the number is probably wrong. The person has said yes to it all the same.
    pub doubt: Option<String>,
}

impl Cores {
    pub(crate) fn words(&self) -> String {
        if self.count == 1 { "1 core".into() } else { format!("{} cores", self.count) }
    }
}

impl From<Report> for View {
    /// For the sample PCs.
    fn from(report: Report) -> Self {
        let choices = crate::versions::choices(&report);
        let oldest = choices.iter().find(|c| Some(c.id) == report.graphics.oldest);
        Self {
            verdict: report.verdict(),
            focus: report.focus(),
            drive: report.suggested_drive().map(|d| d.id.clone()),
            words: None,
            older: oldest.map(|first| Question {
                title: "Too old for your graphics card".into(),
                body: format!("The {} needs {} or newer.", report.graphics.model, first.name),
            }),
            laptop: false,
            asks_shape: false,
            asks_cores: false,
            cores: None,
            notes: Vec::new(),
            missing: None,
            limit: None,
            displays: Vec::new(),
            choices,
            report,
        }
    }
}

pub(crate) fn data() -> Result<&'static HardwareData, String> {
    HardwareData::bundled().map_err(|e| format!("Hackbook's own data can't be read, so it can't check any PC. {e}"))
}

/// The downloads that this version of Hackbook knows, each with its hash. It comes with the app.
/// `None` means that the file in the app is broken.
pub fn catalogue() -> Option<&'static Catalogue> {
    static CATALOGUE: OnceLock<Option<Catalogue>> = OnceLock::new();
    CATALOGUE.get_or_init(|| Catalogue::parse(include_bytes!("../../engine/fetch/catalogue/catalogue.json")).ok()).as_ref()
}

/// What Hackbook can do on the system that it runs on, for the first page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Here {
    /// It can check this PC.
    pub check: bool,
    /// It can make startup files here.
    pub build: bool,
    /// What the person has to know before they start. `None` if everything works.
    pub note: Option<Question>,
    /// What Hackbook can't do yet on this system. `None` if it can't make files here either.
    pub limit: Option<Question>,
}

/// Hackbook knows how to make a USB stick on this system. Whether the system lets it is found out
/// on the page that asks for the stick.
pub(crate) const CAN_MAKE_STICKS: bool = cfg!(any(target_os = "linux", windows));

/// Nobody should make files and only then learn that they can't use them yet.
fn no_stick(can_make: bool) -> Option<Question> {
    (!can_make).then(|| {
        Question::new(
            "Hackbook makes only the startup files here",
            "It can't make the USB stick on this system yet, and you can't install macOS without one. You can check your PC and make the files now. In Linux, Hackbook can make the stick too.",
        )
    })
}

/// `build` is known by the part that works with this computer.
pub fn here(build: bool) -> Here {
    here_on(cfg!(any(target_os = "linux", windows)), build)
}

fn here_on(check: bool, build: bool) -> Here {
    let note = match (check, build) {
        (true, true) => None,
        (true, false) => Some(Question::new("Hackbook can only check your PC here", "It can't make the startup files on this system yet. For that, open Hackbook in Linux on this PC.")),
        (false, _) => Some(no_check()),
    };
    Here { check, build: check && build, note, limit: if check && build { no_stick(CAN_MAKE_STICKS) } else { None } }
}

fn no_check() -> Question {
    Question::new("Hackbook can't check this PC yet", "The check works only in Linux and Windows for now. Open Hackbook in one of them on the PC that should run macOS.")
}

/// Looks at this PC. Reads only. `root` is `/` outside tests.
pub fn check(root: &Path) -> Result<Pc, String> {
    // The names in a made-up Linux are not possible in Windows, so there the finished answer is in the folder.
    #[cfg(all(windows, debug_assertions))]
    if root != Path::new("/") {
        let saved = std::fs::read(root.join("made-up-pc.json")).map_err(|e| e.to_string())?;
        return from_detection(serde_json::from_slice(&saved).map_err(|e| e.to_string())?);
    }
    #[cfg(windows)]
    let found = {
        let _ = root;
        hackbook_detect::detect_windows().map(with_deep_sleep)
    };
    #[cfg(not(windows))]
    let found = {
        if !here(false).check {
            return Err(in_one(no_check()));
        }
        hackbook_detect::detect_linux(root)
    };
    from_detection(found.map_err(|e| format!("This PC could not be checked. {e}."))?)
}

/// Windows gives every program the tables of the firmware, so no password is needed. What can't be read stays not known.
#[cfg(windows)]
fn with_deep_sleep(mut found: Detection) -> Detection {
    use hackbook_types::{DeepSleep, Fact};
    let tables = hackbook_host::AdminTables::of_this_app().and_then(|admin| admin.ask(&|| false));
    let sleep = tables.map_or(DeepSleep::Unknown, |read| hackbook_acpi::deep_sleep(&read.tables));
    if sleep != DeepSleep::Unknown {
        found.profile.firmware.deep_sleep = Fact::measured(sleep, "acpi");
    }
    found
}

/// Applies the rules of today, also to a report that was saved earlier.
pub fn from_detection(detection: Detection) -> Result<Pc, String> {
    let mut pc = judged(detection)?;
    pc.asks_cores = pc.cores_matter();
    pc.displays = pc.possible_displays();
    Ok(pc)
}

/// The same without the questions about cores and graphics.
fn judged(detection: Detection) -> Result<Pc, String> {
    let data = data()?;
    let profile = &detection.profile;
    // Asks for a Mac model before anything is shown, so nobody is told yes and refused later.
    let no_model = |plan: &ResolvedPlan| choose_model(profile, plan, data, None).err().and_then(|e| e.no_model());
    let compat = assess_with_models(profile, data, &no_model).map_err(|e| says(&e.message()).body)?;
    let catalogue = catalogue().ok_or("Hackbook's own list of downloads can't be read, so it can't check any PC.")?;
    // The same for the drivers and settings.
    let not_yet = rehearse(profile, &compat, data, catalogue);
    Ok(Pc { detection, compat, not_yet, opened: false, asks_cores: false, displays: Vec::new() })
}

/// The plan for one version and one drive, and what the person has to agree to first.
fn plan(profile: &HardwareProfile, compat: &CompatReport, data: &HardwareData, release: MacRelease, drive: &DeviceKey) -> Result<(ResolvedPlan, BTreeSet<Consent>), ResolveError> {
    let mut choices = Choices { release, pinned: None, install_drive: Some(drive.clone()), display: None, consents: BTreeSet::new() };
    loop {
        match resolve(profile, compat, &choices, data) {
            Err(ResolveError::ConsentRequired(consent)) if choices.consents.insert(consent) => {}
            Err(e) => return Err(e),
            Ok(plan) => return Ok((plan, choices.consents)),
        }
    }
}

/// Warnings that mean this is not the PC to check.
const WRONG_PC: [&str; 2] = ["compat.realMac", "compat.virtualMachine"];
/// Warnings about the whole PC. The others are shown with the part, the drive or the version that they are about.
const ABOUT_THE_PC: [&str; 8] = [
    "compat.legacyStart",
    "compat.repairSystem",
    "compat.server",
    "compat.surface",
    "compat.screenOnCard",
    "compat.keplerUnstable",
    "compat.cameraNo",
    // macOS uses every drive of this kind, not only the one that it is on.
    "compat.drive.samsung970",
];
const OLD_START: &str = "prepare.oldBiosMode";

/// The number of cores decides on the Mac model of some PCs, and on the files for AMD processors.
fn needs_cores(reason: &Message) -> bool {
    let fact = reason.args.get("fact").map(String::as_str);
    reason.key.as_str() == "smbios.missing.cores" || (reason.key.as_str() == "prepare.factMissing" && fact.is_some_and(|fact| fact.contains("cores")))
}

/// The engine asks for some of these, but only the shape and the cores have a place to answer.
fn is_missing_fact(reason: &Message) -> bool {
    reason.key.as_str().starts_with("smbios.missing.") || reason.key.as_str() == "prepare.factMissing"
}

/// The same version in the words of the engine.
pub fn mac(release: Release) -> MacRelease {
    match release {
        Release::HighSierra => MacRelease::HighSierra,
        Release::Mojave => MacRelease::Mojave,
        Release::Catalina => MacRelease::Catalina,
        Release::BigSur => MacRelease::BigSur,
        Release::Monterey => MacRelease::Monterey,
        Release::Ventura => MacRelease::Ventura,
        Release::Sonoma => MacRelease::Sonoma,
        Release::Sequoia => MacRelease::Sequoia,
        Release::Tahoe => MacRelease::Tahoe,
    }
}

impl Pc {
    pub(crate) fn profile(&self) -> &HardwareProfile {
        &self.detection.profile
    }

    /// macOS could run. Whether Hackbook can make the files is another question.
    pub(crate) fn possible(&self, release: Release) -> Option<&ReleaseVerdict> {
        // A blocker stops the PC as a whole, whatever the single versions say.
        let found = self.compat.release(mac(release)).filter(|r| r.status != ReleaseStatus::NotPossible);
        found.filter(|_| self.compat.blockers.is_empty() && self.wrong_pc().is_none())
    }

    pub(crate) fn can_make(&self, release: Release) -> Option<&ReleaseVerdict> {
        self.possible(release).filter(|_| !self.not_yet.contains_key(&mac(release)))
    }

    fn wrong_pc(&self) -> Option<&Message> {
        self.compat.warnings.iter().find(|w| WRONG_PC.contains(&w.key.as_str()))
    }

    /// Every version that can be chosen.
    fn choosable(&self) -> Vec<MacRelease> {
        Release::PREFERRED.into_iter().filter(|r| self.can_make(*r).is_some()).map(mac).collect()
    }

    /// The words for this PC. `now` is the version that the message is about.
    pub(crate) fn words_for(&self, message: &Message, now: Option<Release>) -> Option<Words> {
        let words = words_for(message, now.map(mac), &self.choosable())?;
        Some(if self.windows().is_no() { words.without_windows() } else { words })
    }

    pub(crate) fn says(&self, message: &Message, now: Option<Release>) -> Question {
        self.words_for(message, now).map_or_else(|| no_text(message), Words::whole)
    }

    /// Why Hackbook can't make the files for a version.
    pub(crate) fn held_back_by(&self, reason: &Message, release: Option<Release>) -> Question {
        const TITLE: &str = "One detail about this PC is missing";
        if self.asks_cores && needs_cores(reason) {
            return Question::new(TITLE, "The check could not count the cores of the processor, and we won't guess. Tell Hackbook how many it has.");
        }
        if is_missing_fact(reason) {
            return Question::new(
                TITLE,
                "The check did not find everything that we need to make the files, and we won't guess. Check the PC again. If you opened a report, open Hackbook on that PC and check it there.",
            );
        }
        self.says(reason, release)
    }

    /// Nobody is asked for a number that changes nothing: with a usual one, Hackbook can make more
    /// versions than without it.
    fn cores_matter(&self) -> bool {
        let open = self.detection.questions.iter().any(|q| q.code == QuestionCode::CoreCount);
        let helps = |cores| self.with_confirmed_cores(cores).is_ok_and(|told| told.choosable().len() > self.choosable().len());
        open && self.not_yet.values().any(needs_cores) && [2, 4, 8].into_iter().any(helps)
    }

    /// The same PC after the person said how many real cores the processor has. Also changes an
    /// earlier answer. A number that is probably wrong is an error with the question: it goes into
    /// the files, and most people who are wrong give the number of threads.
    pub fn with_cores(&self, cores: u16) -> Result<Pc, String> {
        match self.doubt_about_cores(cores) {
            // An impossible number has its own answer.
            Some(doubt) if self.detection.with_core_count(cores).is_some() => Err(in_one(doubt)),
            _ => self.with_confirmed_cores(cores),
        }
    }

    /// What to ask before this number is used. `None` if nothing speaks against it. After a yes,
    /// use [`Pc::with_confirmed_cores`].
    pub fn doubt_about_cores(&self, cores: u16) -> Option<Question> {
        Some(Question::new(format!("Is {cores} the number of cores?"), self.why_not_cores(cores)?))
    }

    fn why_not_cores(&self, cores: u16) -> Option<String> {
        const RISK: &str = "A wrong number can keep macOS from starting.";
        Some(match self.detection.core_count_doubt(cores)? {
            CoreDoubt::NameSays(named) => format!("The name of this processor says {named} cores. {RISK}"),
            CoreDoubt::Threads { threads, likely: Some(likely) } if likely == threads => {
                format!("This PC has {threads} threads, and this kind of processor usually has one for each core. That would be {likely} cores. {RISK}")
            }
            CoreDoubt::Threads { threads, likely: Some(likely) } => {
                format!("This PC has {threads} threads, and most processors have two for each core. That would be {likely} {}. {RISK}", if likely == 1 { "core" } else { "cores" })
            }
            CoreDoubt::Threads { threads, likely: None } => {
                format!("This PC has {threads} threads. That is not the number of cores, and the two don't seem to fit together here. {RISK}")
            }
        })
    }

    pub(crate) fn told_cores(&self) -> Option<Cores> {
        let mut cores = Cores { count: self.detection.told_core_count()?, text: String::new(), doubt: None };
        cores.text = format!("{}, as you told us", cores.words());
        cores.doubt = self.why_not_cores(cores.count);
        Some(cores)
    }

    /// The same without the question about a number that is probably wrong.
    pub fn with_confirmed_cores(&self, cores: u16) -> Result<Pc, String> {
        let told = self.detection.with_core_count(cores);
        let told = told.ok_or("This processor can't have that many cores. Look for the number of cores, not of threads.")?;
        Ok(Pc { opened: self.opened, ..from_detection(told)? })
    }

    /// The graphics devices with the versions that each of them can really show. Empty if there are not two of them.
    fn possible_displays(&self) -> Vec<(DeviceKey, Vec<Release>)> {
        const MOST: usize = 4;
        let shows = |pc: &Pc, key: &DeviceKey| -> Vec<Release> {
            let display = |r: &Release| pc.can_make(*r).and_then(|verdict| verdict.gpu_plan.as_ref()).is_some_and(|plan| plan.display == *key);
            let mut all: Vec<_> = Release::PREFERRED.into_iter().filter(display).collect();
            all.sort();
            all
        };
        let gpus = &self.profile().gpus;
        if !(2..=MOST).contains(&gpus.len()) || self.wrong_pc().is_some() {
            return Vec::new();
        }
        let found = gpus.iter().filter_map(|gpu| {
            let mut wish = self.detection.clone();
            wish.profile.chosen_display = Some(gpu.key.clone());
            let releases = shows(&judged(wish).ok()?, &gpu.key);
            (!releases.is_empty()).then(|| (gpu.key.clone(), releases))
        });
        Some(found.collect::<Vec<_>>()).filter(|found| found.len() > 1).unwrap_or_default()
    }

    /// The same PC after the person chose the graphics device for the picture. The key is one of [`View::displays`].
    pub fn with_display(&self, key: &str) -> Result<Pc, String> {
        let (key, _) = self.displays.iter().find(|(known, _)| known.as_str() == key).ok_or("macOS can't use these graphics on this PC.")?;
        let mut detection = self.detection.clone();
        detection.profile.chosen_display = Some(key.clone());
        Ok(Pc { opened: self.opened, ..from_detection(detection)? })
    }

    fn displays_in_words(&self, main: Option<Release>) -> Vec<Display> {
        let now = self.display(main).map(|gpu| &gpu.key);
        let one = |(key, releases): &(DeviceKey, Vec<Release>)| {
            let gpu = self.profile().gpus.iter().find(|gpu| gpu.key == *key)?;
            let (first, last) = (releases.first()?, releases.last()?);
            let whole = Release::PREFERRED.into_iter().filter(|r| r >= first && r <= last).count() == releases.len();
            let versions = match releases.as_slice() {
                [one] => one.name().to_owned(),
                [_, _, _, ..] if whole => format!("{} to {}", first.name(), last.name()),
                all => crate::words::listed(&all.iter().map(|r| r.name().to_owned()).collect::<Vec<_>>()),
            };
            Some(Display { id: key.as_str().to_owned(), name: short(&gpu.name), text: format!("For macOS {versions}"), now: now == Some(key) })
        };
        self.displays.iter().filter_map(one).collect()
    }

    pub fn is_laptop(&self) -> bool {
        matches!(self.profile().form_factor.or_unknown(), FormFactor::Laptop | FormFactor::Tablet)
    }

    fn asks_shape(&self) -> bool {
        self.wrong_pc().is_none() && self.profile().form_factor.or_unknown() == FormFactor::Unknown
    }

    /// The same PC after the person said what kind it is.
    pub fn with_shape(&self, shape: FormFactor) -> Result<Pc, String> {
        if shape == FormFactor::Unknown {
            return Err("Choose what kind of PC this is.".into());
        }
        Ok(Pc { opened: self.opened, ..from_detection(self.detection.with_form_factor(shape))? })
    }

    /// The version to choose first.
    pub(crate) fn main_release(&self) -> Option<Release> {
        self.best().or_else(|| Release::PREFERRED.into_iter().find(|r| self.can_make(*r).is_some()))
    }

    /// The version that the list of parts is about.
    pub(crate) fn shown(&self) -> Option<Release> {
        self.main_release().or_else(|| Release::PREFERRED.into_iter().find(|r| self.possible(*r).is_some()))
    }

    /// macOS could run, but Hackbook can't make the files for any version. This is why.
    fn held_back(&self) -> Option<&Message> {
        let shown = self.shown().filter(|_| self.main_release().is_none())?;
        // What the person can answer comes before what only a newer Hackbook solves.
        let cores = || Release::PREFERRED.into_iter().filter(|r| self.possible(*r).is_some()).filter_map(|r| self.not_yet.get(&mac(r))).find(|m| needs_cores(m));
        self.asks_cores.then(cores).flatten().or(self.not_yet.get(&mac(shown)))
    }

    /// The part that keeps every version from running, and whether the person can change that.
    /// `None` if it is about the PC as a whole.
    fn in_the_way(&self) -> Option<(PartKind, bool)> {
        use BlockerCode as B;
        let message = self.stopped_by().filter(|_| self.wrong_pc().is_none() && self.held_back().is_none())?;
        if let Some(reason) = message.args.get("reason") {
            return match reason.strip_prefix("smbios.noModel.")? {
                "firstGeneration" | "smallProcessor" => Some((PartKind::Cpu, false)),
                "partsDoNotFit" | "macosTooNew" | "macosTooOld" => None,
                _ => Some((PartKind::Gpu, false)),
            };
        }
        let blocker = self.compat.blockers.iter().find(|b| b.message == *message)?;
        let kind = match blocker.code {
            B::StartedThroughOpenCore => return None,
            B::CpuFeaturesUnknown | B::CpuNotSupported | B::CpuTooOld => PartKind::Cpu,
            B::NoGpuInReport | B::GpuNotKnown | B::PanelWiringNotKnown | B::NoSupportedGpu | B::LaptopPanelGpuUnsupported => PartKind::Gpu,
            B::NoStorageInReport | B::IntelVmdOn | B::IntelRaidOn | B::NoUsableDrive | B::DriveTooSmall | B::ProblemDrivePresent => PartKind::Drive,
        };
        Some((kind, blocker.user_fixable))
    }

    /// One USB stick can hold Wi-Fi and Bluetooth, so the key alone is not enough.
    pub(crate) fn verdict_of(&self, key: &DeviceKey, category: DeviceCategory) -> Option<&DeviceVerdict> {
        self.compat.device(key, category)
    }

    pub(crate) fn plan(&self, release: MacRelease, drive: &DeviceKey) -> Result<(ResolvedPlan, BTreeSet<Consent>), ResolveError> {
        let data = data().map_err(|_| ResolveError::Internal("no data"))?;
        plan(self.profile(), &self.compat, data, release, drive)
    }

    /// A drive of this PC and a version that Hackbook can make files for, or a clear no.
    fn fitting(&self, release: Release, drive: &str) -> Result<&DeviceKey, String> {
        let drive = self.profile().drives.iter().find(|d| d.key.as_str() == drive).ok_or("That drive is not in this PC.")?;
        if self.possible(release).is_none() {
            return Err("This PC can't run that version of macOS.".into());
        }
        self.not_yet.get(&mac(release)).map_or(Ok(&drive.key), |reason| Err(in_one(self.held_back_by(reason, Some(release)))))
    }

    /// The choices in the form of the engine, with every yes that they need. Only for a person who
    /// has answered [`Pc::questions`].
    pub(crate) fn choices_for(&self, release: Release, drive: &str) -> Result<Choices, String> {
        let drive = self.fitting(release, drive)?;
        let (_, consents) = self.plan(mac(release), drive).map_err(|e| in_one(self.says(&e.message(self.profile()), Some(release))))?;
        Ok(Choices { release: mac(release), pinned: None, install_drive: Some(drive.clone()), display: None, consents })
    }

    /// What the person has to agree to before this version goes on this drive.
    pub fn questions(&self, release: Release, drive: &str) -> Result<Vec<Question>, String> {
        let drive = self.fitting(release, drive)?;
        let says = |message: &Message| self.says(message, Some(release));
        let (plan, consents) = self.plan(mac(release), drive).map_err(|e| in_one(says(&e.message(self.profile()))))?;
        choose_model(self.profile(), &plan, data()?, None).map_err(|e| in_one(says(&e.message())))?;
        let asked = |consent: &Consent| {
            let fits = |r: &&hackbook_types::ConsentRequest| r.consent == *consent && (r.releases.is_empty() || r.releases.contains(&mac(release))) && (r.devices.is_empty() || r.devices.contains(drive));
            let same = self.compat.consents.iter().find(fits).map(|r| says(&r.message));
            same.unwrap_or_else(|| says(&ResolveError::ConsentRequired(*consent).message(self.profile())))
        };
        Ok(consents.iter().map(asked).collect())
    }

    pub fn view(&self) -> View {
        let main = self.shown();
        let mut report = Report {
            format: Report::FORMAT,
            pc: self.name(),
            summary: self.summary(main),
            maker: self.maker(),
            graphics: Graphics { model: self.gpu_name(main), oldest: Release::PREFERRED.into_iter().filter(|r| self.can_make(*r).is_some()).min() },
            storage: self.storage(main),
            parts: self.parts(main),
            drives: self.drives(main),
        };
        let (verdict, mut focus) = (report.verdict(), report.focus());
        let missing = self.missing(main);
        let mut words = self.words(verdict, main, &report.parts, missing.as_ref());
        if verdict == Verdict::Blocked {
            let part = self.in_the_way().and_then(|(kind, fixable)| Some((report.parts.iter().position(|p| p.kind == kind)?, fixable)));
            // Why nothing can be made belongs to Hackbook and not to a part, so the words above say it all.
            let next = self.stopped_by().filter(|_| self.held_back().is_none()).and_then(|m| self.words_for(m, None)).map(|t| t.next);
            let next = next.filter(|next| !next.is_empty());
            if let Some((at, fixable)) = part {
                focus = at;
                report.parts[at].stand_in_the_way(fixable);
                if let Some(body) = next {
                    report.parts[at].note = note(Question::new("What you can do", body));
                }
            } else if let Some(next) = next {
                words.body += &format!(" {next}");
            }
        }
        let choices = self.choices();
        // The words above say it already then.
        let told = |w: &&Message| w.key.as_str() == "compat.legacyStart" && self.held_back().is_some_and(|reason| reason.key.as_str() == OLD_START);
        View {
            verdict,
            focus,
            drive: report.suggested_drive().map(|d| d.id.clone()),
            words: Some(words),
            older: self.older(&choices),
            laptop: self.is_laptop(),
            asks_shape: self.asks_shape(),
            asks_cores: self.asks_cores,
            cores: self.told_cores(),
            notes: self.compat.warnings.iter().filter(|w| ABOUT_THE_PC.contains(&w.key.as_str()) && !told(w)).map(|w| self.says(w, main)).chain(self.young_bluetooth(main)).collect(),
            missing,
            limit: if verdict == Verdict::Blocked { None } else { no_stick(CAN_MAKE_STICKS) },
            displays: self.displays_in_words(main),
            choices,
            report,
        }
    }

    pub fn name(&self) -> String {
        let name = self.profile().board.display_name.trim();
        if name.is_empty() { "This PC".into() } else { name.into() }
    }

    pub(crate) fn maker(&self) -> String {
        let board = &self.profile().board;
        let maker = board.board_manufacturer.as_ref().or(board.system_manufacturer.as_ref()).cloned().unwrap_or_default();
        if maker.starts_with("Micro-Star") { "MSI".into() } else { maker }
    }

    pub(crate) fn display(&self, main: Option<Release>) -> Option<&hackbook_types::Gpu> {
        let plan = main.and_then(|r| self.possible(r)).and_then(|r| r.gpu_plan.as_ref());
        let gpus = &self.profile().gpus;
        plan.and_then(|plan| gpus.iter().find(|g| g.key == plan.display)).or_else(|| self.blamed_gpu()).or(gpus.first())
    }

    /// The graphics that the headline speaks about if nothing can run.
    fn blamed_gpu(&self) -> Option<&hackbook_types::Gpu> {
        let gpus = &self.profile().gpus;
        let message = self.stopped_by()?;
        let Some(reason) = message.args.get("reason") else {
            let blocker = self.compat.blockers.iter().find(|b| b.message == *message)?;
            return gpus.iter().find(|g| blocker.devices.contains(&g.key));
        };
        reason.starts_with("smbios.").then(|| gpus.iter().find(|g| g.kind.or_unknown() == GpuKind::Integrated)).flatten()
    }

    fn gpu_name(&self, main: Option<Release>) -> String {
        self.display(main).map(|g| short(&g.name)).unwrap_or_default()
    }

    fn summary(&self, main: Option<Release>) -> String {
        let bare = |name: &str| {
            let name = name.trim_start_matches("Intel ").trim_start_matches("AMD ").trim_start_matches("NVIDIA ");
            name.replace(" Graphics", "")
        };
        let parts = [bare(&self.profile().cpu.display_name), bare(&self.gpu_name(main))];
        parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ")
    }

    /// The first thing that keeps every version from running.
    fn stopped_by(&self) -> Option<&Message> {
        self.wrong_pc().or_else(|| why_not(&self.compat))
    }

    fn words(&self, verdict: Verdict, main: Option<Release>, parts: &[Part], missing: Option<&Missing>) -> Question {
        if verdict == Verdict::Blocked {
            if let Some(reason) = self.held_back() {
                let why = self.held_back_by(reason, main);
                // The reasons that the person can do something about.
                if reason.key.as_str() == OLD_START || is_missing_fact(reason) {
                    return why;
                }
                // What to do next would be another version, and there is none.
                let why = words_of(reason).map_or(why.body, |t| format!("{}. {}", t.title, t.body));
                return Question::new(
                    "Hackbook can't set up this PC yet",
                    format!("Your PC may be fine for macOS. The problem is on our side. {why} Look for a newer version of Hackbook later."),
                );
            }
            // What to do about it stands below, with the part that was in the way.
            let text = self.stopped_by().and_then(words_of);
            let mut words = text.map_or_else(|| Question::new("macOS can't run on this PC", "No version fits these parts."), |t| Question::new(t.title, t.body));
            // Many people know that a card with this name works, or one with nearly the same name.
            let blocked = |d: &&DeviceVerdict| self.compat.blockers.iter().any(|b| b.devices.contains(&d.device));
            let explained = |d: &&DeviceVerdict| hackbook_compat::WHY_NEVER.contains(&d.message.key.as_str());
            if let Some(chip) = self.compat.devices.iter().filter(blocked).find(explained).and_then(|d| words_of(&d.message)) {
                words.body += &format!(" {}", chip.body);
            }
            return words;
        }
        let body = outlook(parts, missing);
        let experiment = main.and_then(|r| self.possible(r)).is_some_and(|r| r.status == ReleaseStatus::Experimental);
        if experiment {
            Question::new("macOS would be an experiment on this PC", body)
        } else if verdict == Verdict::OneChange {
            Question::new("macOS should work after one change", "You make the change later. Hackbook shows you how.")
        } else {
            Question::new("This PC should be able to run macOS", body)
        }
    }
}

/// What to expect of the parts. It says that all of them should work only if nothing speaks against it.
fn outlook(parts: &[Part], missing: Option<&Missing>) -> String {
    let name = |p: &&Part| match p.kind {
        PartKind::Cpu => "the processor",
        PartKind::Gpu => "the graphics",
        PartKind::Drive => "the drives",
        PartKind::Sound => "the sound",
        PartKind::Cable => "the network cable",
        PartKind::Wifi => "Wi-Fi",
        PartKind::Sleep => "sleep",
    };
    let limits: Vec<_> = parts.iter().filter(|p| matches!(p.tone, Tone::Care | Tone::Bad)).collect();
    let unknown: Vec<_> = parts.iter().filter(|p| p.tone == Tone::Plain && p.model != NOT_HERE).map(|p| name(&p).to_owned()).collect();
    let mut says = Vec::new();
    match limits.as_slice() {
        [] => {}
        [one] if one.kind == PartKind::Sleep && one.model == NO_DEEP_SLEEP && unknown.is_empty() && missing.is_none() => says.push("Everything should work except sleep.".into()),
        [one] => {
            let verb = if matches!(one.kind, PartKind::Gpu | PartKind::Drive) { "need" } else { "needs" };
            says.push(format!("{} {verb} attention.", start(name(one))));
        }
        many => says.push(format!("{} parts need attention.", ["Two", "Three", "Four", "Five", "Six", "Seven"][many.len().min(7) - 2])),
    }
    if !unknown.is_empty() {
        says.push(format!("We can't tell yet about {}.", listed(&unknown)));
    }
    if let Some(missing) = missing {
        let mut about = |names: &[String], what: &str| {
            if !names.is_empty() {
                says.push(format!("{} {what}.", start(&listed(names))));
            }
        };
        about(&missing.dead, "will not work");
        about(&missing.off, if missing.off.len() == 1 { "stays off" } else { "stay off" });
    }
    if says.is_empty() {
        says.push("Every part in the list should work.".into());
    }
    says.push("This is a prediction, not a test result.".into());
    says.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::Note;

    #[test]
    fn a_system_without_a_check_says_so_before_the_start() {
        for build in [true, false] {
            let here = here_on(false, build);
            assert!(!here.check && !here.build);
            assert_eq!(here.note, Some(no_check()));
        }
    }

    #[test]
    fn a_laptop_without_deep_sleep_is_told_in_one_sentence() {
        let row = |kind, model: &str, tone| Part { kind, title: String::new(), model: model.into(), answer: String::new(), tone, note: Note { title: String::new(), body: String::new(), caution: false } };
        let says = |gpu, model: &str| outlook(&[row(PartKind::Cpu, "", Tone::Good), row(PartKind::Gpu, "", gpu), row(PartKind::Sleep, model, Tone::Care)], None);
        assert_eq!(says(Tone::Good, NO_DEEP_SLEEP), "Everything should work except sleep. This is a prediction, not a test result.");
        // Not everything: the graphics are not known, or nobody can tell about the sleep.
        assert!(says(Tone::Plain, NO_DEEP_SLEEP).starts_with("Sleep needs attention. We can't tell yet about the graphics."));
        assert!(says(Tone::Good, "Made for light sleep").starts_with("Sleep needs attention."));
        assert!(says(Tone::Bad, NO_DEEP_SLEEP).starts_with("Two parts need attention."));
    }

    #[test]
    fn a_missing_stick_is_told_only_where_hackbook_cannot_make_one() {
        assert_eq!(no_stick(true), None);
        assert!(no_stick(false).unwrap().body.contains("can't make the USB stick on this system yet"));
        assert_eq!(here_on(true, true).limit.is_none(), CAN_MAKE_STICKS);
        assert_eq!(here_on(true, false).limit, None);
    }
}
