//! The checks of 07, section 6.3. All must pass, and there is no way around them.
//! They look at what is on the drive, not at what we meant to write.

use std::collections::BTreeMap;
use std::path::Path;

use hackbook_types::{BuildPlan, BuildProfile, Evidence, FileKind, RelPath, RuleId};
use serde::{Deserialize, Serialize};

use crate::config::{ConfigFacts, KextFacts};
use crate::layout::{entry_name, is_inside, BOOT_FILE, ENTRY_NAME_FILE, GUIDE_FILE, OPENCORE_FILE};

const DRIVERS: &str = "EFI/OC/Drivers";
const TOOLS: &str = "EFI/OC/Tools";
const RESOURCES: &str = "EFI/OC/Resources";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProblemKind {
    /// Planned or named in the config, but not there.
    MissingFile,
    /// There, but not planned or not named in the config.
    ExtraFile,
    /// A link, a device or a name that we can't use.
    StrangeFile,
    /// Not the size or the content that it should have.
    ChangedFile,
    WrongFolder,
    /// Two names that Windows and FAT32 can't tell apart.
    NameClash,
    PathTooLong,
    TooLarge,
    /// Not a program for 64-bit UEFI firmware.
    NotAnEfiProgram,
    /// Not a complete ACPI table, or a table that we must never add.
    BadTable,
    /// `config.plist` or an `Info.plist` can't be read.
    Unreadable,
    /// `config.plist` names other kexts than the plan, or in another order, or it switches a table on that
    /// has to wait.
    PlanDiffers,
    /// A kext is not the one that it should be.
    WrongKext,
    /// A kext needs another one that is missing or comes later.
    KextOrder,
    /// Nothing can read the drive format of Apple's installer.
    NoHfsDriver,
    /// Apple's installer would not be allowed to start.
    InstallerBlocked,
    /// The start menu would hide the installer.
    InstallerHidden,
    /// The start menu with pictures has no pictures, fonts or labels.
    NoMenuPictures,
    SampleIdentity,
    /// The guide or the name of the installer in the start menu is wrong.
    BadGuide,
    /// Parts of OpenCore or `ocvalidate` come from another version.
    WrongVersion,
    /// `ocvalidate` found errors.
    ConfigRejected,
}

/// Something that must not be on a stick. This is our mistake, not the user's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub rule: RuleId,
    pub kind: ProblemKind,
    /// Below the root of the stick.
    pub path: Option<RelPath>,
}

impl Problem {
    pub(crate) fn new(rule: &'static str, kind: ProblemKind) -> Self {
        Problem { rule: RuleId::from_static(rule), kind, path: None }
    }

    pub(crate) fn at(rule: &'static str, kind: ProblemKind, path: &RelPath) -> Self {
        Problem { rule: RuleId::from_static(rule), kind, path: Some(path.clone()) }
    }
}

/// A check that was made and passed. `evidence` says how sure we are that the rule
/// is right, not that the PC will start: that needs a test on real hardware.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub rule: RuleId,
    pub evidence: Evidence,
    /// False if the rule is not about this kind of build.
    pub needed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Verdict {
    NoErrors,
    /// How many errors. Never their text: it can quote the serial numbers.
    Errors(u32),
    /// The program is missing or did not finish. This is not a pass.
    CouldNotRun,
}

/// Runs OpenCore's own check program `ocvalidate` (07, 6.3, number 7). The app owns
/// the program file and proves that it is the pinned one.
pub trait ConfigValidator {
    /// `None` if there is no program.
    fn opencore_version(&self) -> Option<String>;
    fn check(&self, config: &Path) -> Verdict;
}

/// The files of the staging folder. Their paths, and the content of those that the
/// checks look into.
#[derive(Default)]
pub(crate) struct Tree {
    pub files: Vec<RelPath>,
    pub content: BTreeMap<String, Vec<u8>>,
}

impl Tree {
    /// Files that the checks read.
    pub fn wants(path: &RelPath) -> bool {
        let text = path.as_str();
        [BOOT_FILE, OPENCORE_FILE, BuildPlan::CONFIG_PATH, ENTRY_NAME_FILE].contains(&text)
            || is_inside(path, BuildPlan::ACPI_FOLDER)
            || (is_inside(path, BuildPlan::KEXT_FOLDER) && text.ends_with(".plist"))
    }

    fn has(&self, path: &str) -> bool {
        self.files.iter().any(|file| file.as_str() == path)
    }

    fn content(&self, path: &str) -> Option<&[u8]> {
        self.content.get(path).map(Vec::as_slice)
    }

    fn inside<'a>(&'a self, folder: &'a str) -> impl Iterator<Item = &'a RelPath> {
        self.files.iter().filter(move |file| is_inside(file, folder))
    }
}

/// Collects results. A rule passes if it adds no problem.
#[derive(Default)]
pub(crate) struct Report {
    pub results: Vec<CheckResult>,
    pub problems: Vec<Problem>,
}

impl Report {
    pub fn rule(&mut self, rule: &'static str, evidence: Evidence, problems: Vec<(ProblemKind, Option<String>)>) {
        self.results.push(CheckResult { rule: RuleId::from_static(rule), evidence, needed: true });
        self.problems.extend(problems.into_iter().map(|(kind, path)| Problem {
            rule: RuleId::from_static(rule),
            kind,
            path: path.and_then(|path| path.parse().ok()),
        }));
    }

    pub fn not_needed(&mut self, rule: &'static str) {
        self.results.push(CheckResult { rule: RuleId::from_static(rule), evidence: Evidence::Verified, needed: false });
    }
}

type Found = Vec<(ProblemKind, Option<String>)>;

/// Everything that can be told from the content of the files. The comparison with
/// the hashes of the plan and `ocvalidate` come from the caller.
pub(crate) fn check_tree(plan: &BuildPlan, tree: &Tree, report: &mut Report) {
    report.rule("07.6.3.1", Evidence::Verified, required_files(tree));
    report.rule("00.B09", Evidence::Verified, tables(plan, tree));
    let config = tree.content(BuildPlan::CONFIG_PATH).and_then(ConfigFacts::read);
    let Some(config) = config else {
        let path = Some(BuildPlan::CONFIG_PATH.to_owned());
        report.rule("07.6.3.2", Evidence::Verified, vec![(ProblemKind::Unreadable, path)]);
        return;
    };
    report.rule("07.6.3.2", Evidence::Verified, named_files(&config, tree));
    report.rule("07.6.3.3", Evidence::Verified, unnamed_files(plan, &config, tree));
    report.rule("07.6.3.4", Evidence::Verified, kexts(plan, &config, tree));
    report.rule("07.6.3.5", Evidence::Verified, start_settings(plan, &config));
    report.rule("07.6.3.8", Evidence::Verified, sample_identity(&config));
    report.rule("00.B08", Evidence::Verified, menu_pictures(&config, tree));
    match entry_name(plan) {
        Some(name) => report.rule("00.C07", Evidence::Verified, guide(&name, tree)),
        None => report.not_needed("00.C07"),
    }
}

fn required_files(tree: &Tree) -> Found {
    let mut found = Found::new();
    for path in [BOOT_FILE, OPENCORE_FILE] {
        match tree.content(path) {
            None => found.push((ProblemKind::MissingFile, Some(path.to_owned()))),
            Some(bytes) if !is_x64_efi(bytes) => found.push((ProblemKind::NotAnEfiProgram, Some(path.to_owned()))),
            Some(_) => {}
        }
    }
    if !tree.has(BuildPlan::CONFIG_PATH) {
        found.push((ProblemKind::MissingFile, Some(BuildPlan::CONFIG_PATH.to_owned())));
    }
    found
}

/// A PE program for x86-64, made for UEFI and not for Windows.
fn is_x64_efi(bytes: &[u8]) -> bool {
    let u16_at = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?));
    let header = || {
        let start = usize::from(u16_at(0x3c)?);
        // The offset has four bytes, and real files need only two.
        let near = u16_at(0x3e)? == 0;
        let signature = bytes.get(start..start.checked_add(4)?)? == b"PE\0\0";
        let machine = u16_at(start.checked_add(4)?)?;
        let magic = u16_at(start.checked_add(24)?)?;
        let subsystem = u16_at(start.checked_add(24 + 68)?)?;
        Some(near && signature && machine == 0x8664 && magic == 0x20b && (10..=13).contains(&subsystem))
    };
    bytes.starts_with(b"MZ") && header() == Some(true)
}

/// Every build needs one of our tables, so that the app can tell later whether the
/// PC was started through its stick (00, B09). None of them may be broken.
fn tables(plan: &BuildPlan, tree: &Tree) -> Found {
    let mut found = Found::new();
    if plan.tables.is_empty() {
        found.push((ProblemKind::MissingFile, Some(BuildPlan::ACPI_FOLDER.to_owned())));
    }
    for path in tree.inside(BuildPlan::ACPI_FOLDER) {
        if !tree.content(path.as_str()).is_some_and(is_good_table) {
            found.push((ProblemKind::BadTable, Some(path.to_string())));
        }
    }
    found
}

fn is_good_table(bytes: &[u8]) -> bool {
    let length = bytes.get(4..8).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
    let sum = bytes.iter().fold(0_u8, |sum, byte| sum.wrapping_add(*byte));
    bytes.len() >= 36 && length.and_then(|n| usize::try_from(n).ok()) == Some(bytes.len()) && sum == 0
        && !bytes.starts_with(b"DSDT")
}

/// Every name in the config leads to a file, in the same upper and lower case.
fn named_files(config: &ConfigFacts, tree: &Tree) -> Found {
    let mut paths: Vec<String> = Vec::new();
    for (folder, names) in
        [(BuildPlan::ACPI_FOLDER, &config.tables), (DRIVERS, &config.drivers), (TOOLS, &config.tools)]
    {
        paths.extend(names.iter().map(|name| format!("{folder}/{name}")));
    }
    for kext in &config.kexts {
        let bundle = format!("{}/{}", BuildPlan::KEXT_FOLDER, kext.bundle);
        paths.extend(kext.executable.iter().map(|executable| format!("{bundle}/{executable}")));
        paths.push(format!("{bundle}/{}", kext.plist));
    }
    paths.into_iter().filter(|path| !tree.has(path)).map(|path| (ProblemKind::MissingFile, Some(path))).collect()
}

/// Every file is named in the config. A plug-in that the plan does not use may stay
/// inside its parent: OpenCore loads only what the config names. A table that is switched
/// off is right only if the plan wants it that way.
fn unnamed_files(plan: &BuildPlan, config: &ConfigFacts, tree: &Tree) -> Found {
    let mut found = Found::new();
    let waits = |path: &RelPath| {
        let off = config.tables_off.iter().any(|name| name.under(BuildPlan::ACPI_FOLDER).as_ref() == Ok(path));
        off && plan.files.iter().any(|file| file.kind == FileKind::Acpi && file.path == *path)
    };
    for (folder, names) in
        [(BuildPlan::ACPI_FOLDER, &config.tables), (DRIVERS, &config.drivers), (TOOLS, &config.tools)]
    {
        let extra = tree.inside(folder).filter(|path| {
            let name = path.as_str().get(folder.len().saturating_add(1)..);
            // What a shell does is in a file beside it.
            let of_a_shell = folder == TOOLS && !names.is_empty() && name.is_some_and(|name| name.ends_with(".nsh"));
            !names.iter().any(|known| Some(known.as_str()) == name) && !waits(path) && !of_a_shell
        });
        found.extend(extra.map(|path| (ProblemKind::ExtraFile, Some(path.to_string()))));
    }
    // It must not be switched on by mistake either.
    let on = plan.files.iter().filter(|file| {
        file.kind == FileKind::Acpi && config.tables.iter().any(|name| name.under(BuildPlan::ACPI_FOLDER).as_ref() == Ok(&file.path))
    });
    found.extend(on.map(|file| (ProblemKind::PlanDiffers, Some(file.path.to_string()))));
    let extra = tree.inside(BuildPlan::KEXT_FOLDER).filter(|path| {
        !config.kexts.iter().any(|kext| is_inside(path, &format!("{}/{}", BuildPlan::KEXT_FOLDER, kext.bundle)))
    });
    found.extend(extra.map(|path| (ProblemKind::ExtraFile, Some(path.to_string()))));
    found
}

/// The kexts are the planned ones, in the planned order, and each one comes after
/// the kexts that it needs. This also puts Lilu before its plug-ins.
fn kexts(plan: &BuildPlan, config: &ConfigFacts, tree: &Tree) -> Found {
    let mut found = Found::new();
    let same = plan.kexts.len() == config.kexts.len()
        && plan.kexts.iter().zip(&config.kexts).all(|(planned, entry)| {
            planned.bundle_path == entry.bundle
                && planned.executable_path == entry.executable
                && planned.plist_path == entry.plist
                && planned.kernel == entry.kernel
        });
    if !same {
        found.push((ProblemKind::PlanDiffers, Some(BuildPlan::CONFIG_PATH.to_owned())));
    }
    let mut loaded: Vec<String> = Vec::new();
    for kext in &config.kexts {
        let bundle = format!("{}/{}", BuildPlan::KEXT_FOLDER, kext.bundle);
        let Some(bytes) = tree.content(&format!("{bundle}/{}", kext.plist)) else { continue };
        let Some(facts) = KextFacts::read(bytes) else {
            found.push((ProblemKind::Unreadable, Some(bundle)));
            continue;
        };
        let planned = plan.kexts.iter().find(|planned| planned.bundle_path == kext.bundle);
        let expected = planned.and_then(|planned| planned.identifier.as_ref());
        let file_name = kext.executable.as_ref().and_then(|path| path.as_str().rsplit('/').next());
        let wrong_program = file_name.is_some() && facts.executable.as_deref() != file_name;
        if wrong_program || expected.is_some_and(|id| *id != facts.identifier) {
            found.push((ProblemKind::WrongKext, Some(bundle.clone())));
        }
        if facts.needs.iter().any(|need| !loaded.contains(need)) {
            found.push((ProblemKind::KextOrder, Some(bundle)));
        }
        loaded.push(facts.identifier);
    }
    found
}

fn start_settings(plan: &BuildPlan, config: &ConfigFacts) -> Found {
    let mut found = Found::new();
    const HFS: [&str; 3] = ["HfsPlus.efi", "HfsPlusLegacy.efi", "OpenHfsPlus.efi"];
    if !config.drivers.iter().any(|driver| HFS.contains(&driver.as_str())) {
        found.push((ProblemKind::NoHfsDriver, None));
    }
    if !["Signed", "Any"].contains(&config.dmg_loading.as_str()) {
        found.push((ProblemKind::InstallerBlocked, None));
    }
    if plan.profile == BuildProfile::Install && config.scan_policy != 0 {
        found.push((ProblemKind::InstallerHidden, None));
    }
    found
}

fn sample_identity(config: &ConfigFacts) -> Found {
    if config.sample_identity { vec![(ProblemKind::SampleIdentity, None)] } else { Found::new() }
}

/// Without one of these OpenCanopy gives up, and OpenCore shows its text menu: `GuiApp.c` and
/// `OcBootManagementLib.c` of OpenCore 1.0.8.
pub const MENU_PICTURES: [&str; 15] = [
    "Cursor", "Selected", "Selector", "SetDefault", "Left", "Right", "ShutDown", "Restart", "BtnFocus", "Password", "Dot", "Enter", "Lock",
    "HardDrive", "ExtHardDrive",
];
/// The bit in `PickerAttributes` that draws the names of the systems from files.
pub const LABELS_FROM_FILES: i128 = 4;

/// OpenCanopy draws the start menu from files. Without them the menu would look different
/// from what the user has chosen and what our guide says (00, B08).
fn menu_pictures(config: &ConfigFacts, tree: &Tree) -> Found {
    let driver = config.drivers.iter().any(|driver| driver.as_str() == "OpenCanopy.efi");
    let wanted = config.picker_mode == "External";
    if !driver && !wanted {
        return Found::new();
    }
    let has = |folder: &str, ending: &str| tree.inside(folder).any(|file| file.as_str().ends_with(ending));
    // `Auto` and `Default` choose a set of icons by themselves. Any other text names
    // the folder of a set, with OpenCore's separator.
    let image = match config.picker_variant.as_str() {
        "Auto" | "Default" => format!("{RESOURCES}/Image"),
        variant => format!("{RESOURCES}/Image/{}", variant.replace('\\', "/")),
    };
    let icons = match config.picker_variant.as_str() {
        // OpenCore chooses the folder by the colour behind the menu.
        "Auto" => has(&image, ".icns"),
        "Default" => MENU_PICTURES.iter().all(|name| has(&image, &format!("/GoldenGate/{name}.icns"))),
        _ => MENU_PICTURES.iter().all(|name| tree.has(&format!("{image}/{name}.icns"))),
    };
    // A screen with very fine dots takes the font with 2x.
    let font = ["1x.bin", "1x.png", "2x.bin", "2x.png"].iter().all(|name| tree.has(&format!("{RESOURCES}/Font/Font_{name}")));
    let labels = config.picker_attributes & LABELS_FROM_FILES == 0 || has(&format!("{RESOURCES}/Label"), ".lbl") && has(&format!("{RESOURCES}/Label"), ".l2x");
    let complete = icons && font && labels;
    if driver && wanted && complete {
        return Found::new();
    }
    vec![(ProblemKind::NoMenuPictures, Some(RESOURCES.to_owned()))]
}

fn guide(name: &str, tree: &Tree) -> Found {
    let mut found = Found::new();
    if !tree.has(GUIDE_FILE) {
        found.push((ProblemKind::MissingFile, Some(GUIDE_FILE.to_owned())));
    }
    match tree.content(ENTRY_NAME_FILE) {
        None => found.push((ProblemKind::MissingFile, Some(ENTRY_NAME_FILE.to_owned()))),
        Some(text) if text != name.as_bytes() => found.push((ProblemKind::BadGuide, Some(ENTRY_NAME_FILE.to_owned()))),
        Some(_) => {}
    }
    found
}
