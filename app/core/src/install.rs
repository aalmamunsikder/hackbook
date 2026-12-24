//! The install guide for a PC that was really checked. Every fact comes from the check, from the
//! rules or from the finished files. What nobody could find out is said as open.

use crate::advice::Advice;
use crate::drives::{name, size};
use crate::graphics::Driver;
use crate::guide::{how_to_open, keys, line, Guide, Line};
use crate::pc::{mac, Pc};
use crate::rows::{NO_INTERNET, OLD_SOUND, WIFI};
use crate::versions::Release;
use hackbook_types::{DeviceCategory, Drive, Message, NetKind, StorageMode, Tri};

/// These hide a drive from macOS, and Windows needs them as they were.
pub(crate) const SATA: &str = "SATA mode";
pub(crate) const VMD: &str = "Intel VMD";
pub(crate) const SATA_OR_VMD: &str = "SATA mode, RAID or Intel VMD";

fn full(drive: &Drive) -> String {
    format!("{}, {}", name(drive), size(drive))
}

/// The person could take one for the other: the same name, or almost the same size. Also if we
/// don't know the size.
fn look_alike(a: &Drive, b: &Drive) -> bool {
    let close = a.bytes.zip(b.bytes).is_none_or(|(a, b)| a.abs_diff(b) <= a.max(b) / 20);
    name(a) == name(b) || close
}

impl Pc {
    /// How to install this version on this drive. `advice` belongs to the finished files. `whole`: all of macOS is on
    /// the stick.
    pub fn guide(&self, release: Release, drive: &str, advice: &Advice, whole: bool) -> Result<Guide, String> {
        let drives = &self.profile().drives;
        let target = drives.iter().find(|d| d.key.as_str() == drive).ok_or("That drive is not in this PC.")?;
        let others: Vec<&Drive> = drives.iter().filter(|d| d.key != target.key).collect();
        Ok(Guide {
            must: advice.bios.must.clone(),
            good: advice.bios.check.clone(),
            save: advice.bios.save.clone(),
            install: self.install(release, target, &others, whole),
            after: self.after(release, target, &others, advice),
            target: full(target),
            keep: others.iter().map(|d| line(full(d), why_keep(d), None)).collect(),
            undo: self.undo(target),
            bios: how_to_open(&self.maker()),
            key: self.windows_key(),
        })
    }

    /// "F11", or words for a PC whose maker we don't know.
    /// The key for the list of drives. `None` if we don't know the maker.
    pub fn list_key(&self) -> Option<&'static str> {
        keys(&self.maker()).map(|(_, key)| key)
    }

    fn start_key(&self) -> &'static str {
        self.list_key().unwrap_or("the key for the start-up list")
    }

    /// Any Windows, also one on a drive that is erased: until then it may ask.
    pub(crate) fn windows(&self) -> Tri {
        self.profile().drives.iter().fold(Tri::No, |found, d| found.or(d.holds_windows))
    }

    /// Only if there is a Windows, or nobody could find out.
    pub(crate) fn windows_key(&self) -> Option<Line> {
        let first = match self.windows() {
            Tri::Yes => "",
            Tri::Unknown => "If Windows is on this PC: ",
            Tri::No => return None,
        };
        Some(line("Have your Windows recovery key ready", format!("{first}Windows may ask for it after a change in the BIOS. On your phone, open aka.ms/myrecoverykey and sign in."), None))
    }

    /// What macOS needs from the cable of the monitor. The screen stays black otherwise.
    pub(crate) fn monitor(&self, release: Release) -> Vec<Line> {
        let keys = ["compat.release.cableMove", "compat.release.plugMonitor", "compat.release.vgaOnly"];
        keys.iter().filter_map(|key| self.told(release, &[key])).collect()
    }

    /// The words of the first of these that the rules say about this version.
    pub(crate) fn told(&self, release: Release, keys: &[&str]) -> Option<Line> {
        let problem = self.problem_of(release, keys)?;
        let words = self.says(problem, Some(release));
        Some(line(words.title, words.body, None))
    }

    fn problem_of(&self, release: Release, keys: &[&str]) -> Option<&Message> {
        let problems = &self.possible(release)?.problems;
        keys.iter().find_map(|key| problems.iter().find(|p| p.key.as_str() == *key))
    }

    /// The installer can't use any network of this PC, as far as we know.
    pub fn needs_adapter(&self, release: Release) -> bool {
        self.problem_of(release, &NO_INTERNET).is_some_and(|problem| problem.key.as_str() != "compat.release.internetNotSure")
    }

    /// The installer gets most of macOS from Apple, so this comes first.
    fn internet(&self, release: Release) -> Line {
        const STICK: &str = "Leave the USB stick plugged in the whole time.";
        if let Some(told) = self.told(release, &NO_INTERNET) {
            let not_sure = self.problem_of(release, &["compat.release.internetNotSure"]).is_some();
            let title = if not_sure { "Connect this PC to the internet" } else { "Connect a USB network adapter" };
            return line(title, format!("{} {STICK}", told.detail), None);
        }
        if self.installs_with(NetKind::Ethernet, release) {
            let unstable = self.told(release, &["compat.release.cableUnstable"]).map(|told| format!("{} ", told.detail)).unwrap_or_default();
            let why = if unstable.is_empty() { "The installer downloads macOS from Apple. " } else { &unstable };
            return line("Connect the network cable", format!("{why}{STICK}"), None);
        }
        if self.installs_with(NetKind::WiFi, release) {
            return line(
                "Have your Wi-Fi password ready",
                format!("The installer downloads macOS from Apple. Choose your network at the top right of the installer. A network with a sign-in page, as in a hotel, does not work there. {STICK}"),
                None,
            );
        }
        line("Connect this PC to the internet", format!("The installer downloads macOS from Apple. A USB network adapter made for Mac is the safest way. {STICK}"), None)
    }

    fn installs_with(&self, kind: NetKind, release: Release) -> bool {
        let category = if kind == NetKind::Ethernet { DeviceCategory::Ethernet } else { DeviceCategory::WiFi };
        let works = |key| self.verdict_of(key, category)?.network.get(&mac(release)).map(|network| network.works_in_installer == Tri::Yes);
        self.profile().network.iter().filter(|n| n.kind == kind).any(|n| works(&n.key) == Some(true))
    }

    fn install(&self, release: Release, target: &Drive, others: &[&Drive], whole: bool) -> Vec<Line> {
        let (key, os) = (self.start_key(), release.name());
        let twin = if others.iter().any(|other| look_alike(target, other)) {
            " Another drive of this PC may look almost the same. Turn off the PC and unplug that one first. If you can't, stop here and ask for help."
        } else {
            ""
        };
        // Told before the choice too, but it matters here, in front of a list without the drive.
        let hidden = if self.may_not_show(target, release) {
            " macOS may have no driver for the port that this drive is plugged into. Turn off the PC and try another SATA port. If it still does not show, you need another drive, best an internal NVMe one."
        } else {
            ""
        };
        let mut steps = self.monitor(release);
        steps.push(if whole {
            line("Leave the USB stick plugged in", "All of macOS is on it, so you need no internet. It stays in the PC until you see the desktop.", None)
        } else {
            self.internet(release)
        });
        steps.extend([
            line(
                format!("Turn on the PC and tap {key}"),
                "Tap it again and again as soon as the screen goes dark, until a list appears. If nothing happens, restart and try Esc, F8, F9, F11 or F12. Choose your USB stick. It may have UEFI in front of its name.",
                None,
            ),
            line(
                format!("Choose Install macOS {os}"),
                "Use the arrow keys and press Enter. If you don't see it, press the space bar once. Don't choose Reset NVRAM. A lot of white text is normal. Wait until a window appears.",
                None,
            ),
            line("Open Disk Utility and show every drive", "Choose your language first. In Disk Utility, choose View at the top left, then Show All Devices.", None),
            line(
                format!("Erase {}", full(target)),
                format!("Select its top line. If you can't see this name and size, stop.{hidden} Name it macOS, with the format APFS and the scheme GUID Partition Map.{twin}"),
                None,
            ),
        ]);
        steps.extend(if whole { from_the_stick(os).to_vec() } else { vec![
            line(
                format!("Choose Reinstall macOS {os}"),
                "Close Disk Utility first. The button may also say Install macOS. Apple shows its licence, so read it before you agree. Then pick the drive you just named macOS. This can take an hour or more.",
                None,
            ),
        ] });
        steps.push(line(
                "Let the PC restart a few times",
                format!("Each time, tap {key} and choose the stick again. Then choose the entry without USB or dmg in its name, such as macOS Installer. Don't choose Install macOS {os} again."),
                None,
        ));
        steps
    }

    fn after(&self, release: Release, target: &Drive, others: &[&Drive], advice: &Advice) -> Vec<Line> {
        let key = self.start_key();
        let mut after = vec![
            line("Keep the USB stick in this PC", format!("To start macOS, tap {key} and choose the stick.{}", self.slow_start(target)), None),
            line("Skip two things at first", "Choose Set Up Later for the Apple Account, and leave FileVault off.", None),
        ];
        after.extend(self.told(release, &WIFI));
        after.extend(self.told(release, &["compat.release.tahoeSound", "compat.release.tahoeSoundPatched", OLD_SOUND]));
        let needs = self.plan(mac(release), &target.key).ok().map(|(plan, _)| plan.needs);
        let driver = needs.and_then(|needs| Driver::of(&needs, mac(release)));
        after.extend(driver.into_iter().flat_map(Driver::steps));
        after.push(updates(release));
        after.push(line("Start macOS without the stick", "When everything works, open the stick in macOS and double-click the file Start without the stick.", None));
        let holds = |is: &dyn Fn(&Drive) -> bool| others.iter().any(|d| is(d));
        let system = if holds(&|d| d.holds_windows == Tri::Yes) {
            Some(("Going back to Windows", "Windows"))
        } else if holds(&|d| d.holds_running_os == Tri::Yes) {
            Some(("Going back to the system you use now", "the drive with it"))
        } else {
            None
        };
        after.extend(system.map(|(title, what)| line(title, format!("{}Restart, tap {key} and choose {what} from the list.", change_back(advice)), None)));
        after
    }

    /// macOS cleans up these drives while it starts, and they take long for it.
    fn slow_start(&self, target: &Drive) -> &'static str {
        let nvme = target.controller.as_ref().is_some_and(|key| self.profile().storage.iter().any(|s| s.key == *key && s.mode == StorageMode::Nvme));
        let samsung = target.pci.map_or_else(|| target.model.to_ascii_uppercase().contains("SAMSUNG"), |id| id.vendor == 0x144d);
        if nvme && samsung { " With this Samsung drive, that can take some minutes longer than usual." } else { "" }
    }

    fn undo(&self, target: &Drive) -> String {
        let lost = match (target.holds_windows, target.holds_running_os) {
            (Tri::Yes, _) => "After you erase it, Windows and everything else on that drive is gone.",
            (_, Tri::Yes) => "After you erase it, the system you use now and everything else on that drive is gone.",
            _ => "After you erase it, everything that was on that drive is gone.",
        };
        let key = match self.windows() {
            Tri::Yes => " If Windows asks for a key, type your recovery key.",
            Tri::Unknown => " If Windows is on this PC and asks for a key, type your recovery key.",
            Tri::No => "",
        };
        format!("Until you erase the drive, your files are as before: turn off the PC, take out the stick and change the settings back. {lost}{key}")
    }
}

/// How the installer on the second part of the stick is started. Apple's own button always asks for the internet.
pub(crate) fn from_the_stick(os: &str) -> [Line; 2] {
    let command = format!("/Volumes/{}/{}", hackbook_offline::NAME, hackbook_offline::START);
    [
        line("Close Disk Utility and open Terminal", "Choose Utilities at the top of the screen, then Terminal. A window for typing opens.", None),
        line(
            format!("Type {command}"),
            format!("Then press Return. Large and small letters matter. After a minute the installer for macOS {os} opens. Read Apple's licence before you agree, and pick the drive you named macOS. This can take an hour or more."),
            None,
        ),
    ]
}

fn why_keep(drive: &Drive) -> &'static str {
    match (drive.holds_windows, drive.holds_running_os) {
        (Tri::Yes, _) => "It holds Windows and your files.",
        (_, Tri::Yes) => "It holds the system you use now.",
        (Tri::Unknown, _) | (_, Tri::Unknown) => "We could not see what is on it.",
        (Tri::No, Tri::No) => "Its files stay as they are.",
    }
}

fn updates(release: Release) -> Line {
    if release.gets_updates() {
        line(format!("Stay on {} for now", release.name()), "Skip the upgrade to a newer macOS when it is offered.", None)
    } else {
        line("Don't upgrade from inside macOS", format!("{} gets no security updates. For a newer version, make new startup files and a new stick.", release.name()), None)
    }
}

/// What has to be as before, so that Windows starts.
fn change_back(advice: &Advice) -> String {
    let is_in = |lines: &[Line], titles: &[&str]| lines.iter().find(|l| titles.contains(&l.title.as_str())).map(|l| l.title.clone());
    match (is_in(&advice.bios.must, &[SATA, VMD]), is_in(&advice.bios.check, &[SATA_OR_VMD])) {
        (Some(setting), _) => format!("First change {setting} back in the BIOS. "),
        (None, Some(_)) => "If you changed the SATA mode or Intel VMD, change it back first. ".into(),
        (None, None) => String::new(),
    }
}
