//! The install guide for a PC that was really checked. Every fact comes from the check, from the
//! rules or from the finished files. What nobody could find out is said as open.

use crate::advice::Advice;
use crate::drives::{name, names, size, LINUX, WINDOWS};
use crate::graphics::Driver;
use crate::guide::{THINKPAD, has_os_type, how_to_open, keys_for, line, other_list_keys, save, save_and_start, secure_boot, trouble, way, Guide, Keys, Line, Way, ERASED, SECURE_BOOT};
use crate::pc::{data, mac, Pc};
use crate::rows::{NO_INTERNET, OLD_SOUND, WIFI};
use crate::versions::Release;
use hackbook_data::PciGroup;
use hackbook_types::{DeviceCategory, Drive, GpuKind, GpuVendor, Message, NetKind, Origin, SecureBoot, StorageMode, Tri};

/// These hide a drive from macOS, and Windows needs them as they were.
pub(crate) const SATA: &str = "SATA mode";
pub(crate) const VMD: &str = "Intel VMD";
pub(crate) const SATA_OR_VMD: &str = "SATA mode, RAID or Intel VMD";
/// The files for some graphics need more than the usual number.
pub(crate) const DVMT: &str = "DVMT Pre-Allocated";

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
        let must = self.must(target, &advice.bios.must);
        let mut way = self.way_into_the_bios().0;
        way.direct = must.iter().any(|line| [SATA, VMD].contains(&line.title.as_str()));
        if way.direct {
            way.save = save_and_start(&way);
        }
        Ok(Guide {
            must,
            good: advice.bios.check.clone(),
            trouble: self.trouble(release, target, advice),
            save: if way.direct { way.save.clone() } else { save() },
            install: self.install(release, target, &others, whole),
            after: self.after(release, target, &others, advice),
            target: full(target),
            keep: others.iter().map(|d| line(full(d), self.why_keep(d, target), None)).collect(),
            undo: self.undo(target),
            bios: self.how_to_open(),
            key: self.windows_key(),
            way: Some(way),
            gone: target.holds_running_os == Tri::Yes,
        })
    }

    /// The way into the BIOS, and what to have ready before. It needs no finished files.
    pub fn way_into_the_bios(&self) -> (Way, Option<Line>) {
        (way(self.keys(), self.is_laptop(), self.secure_boot_is_on()), self.windows_key())
    }

    /// At the last check. `None` if nobody could tell, also if this PC has nothing of that name.
    fn secure_boot_is_on(&self) -> Option<bool> {
        match self.profile().firmware.secure_boot.or_unknown() {
            SecureBoot::Enabled => Some(true),
            SecureBoot::Disabled => Some(false),
            SecureBoot::NotSupported | SecureBoot::Unknown => None,
        }
    }

    /// What this PC still has to change. The list is from the build, and the person may have been in the BIOS since then.
    fn must(&self, target: &Drive, list: &[Line]) -> Vec<Line> {
        let mut list = list.to_vec();
        if target.behind_vmd_or_raid == Tri::No {
            list.retain(|l| ![SATA, VMD].contains(&l.title.as_str()));
        }
        let at = list.iter().position(|l| l.title == SECURE_BOOT);
        match (self.profile().firmware.secure_boot.or_unknown(), at) {
            (SecureBoot::Disabled | SecureBoot::NotSupported, Some(at)) => drop(list.remove(at)),
            (SecureBoot::Enabled | SecureBoot::Unknown, Some(at)) => list[at] = self.secure_boot_row(),
            (SecureBoot::Enabled, None) => list.insert(0, self.secure_boot_row()),
            _ => {}
        }
        list
    }

    /// The row about Secure Boot, for a PC on which it is on or nobody could see it.
    pub(crate) fn secure_boot_row(&self) -> Line {
        secure_boot(self.secure_boot_is_on(), has_os_type(self.keys(), self.is_laptop()))
    }

    /// Some laptops name the maker of the board, and nobody knows it.
    fn keys(&self) -> Option<Keys> {
        let board = &self.profile().board;
        let system = board.system_manufacturer.clone().unwrap_or_default();
        let thinkpad = if board.display_name.contains(THINKPAD) { THINKPAD.to_owned() } else { String::new() };
        [thinkpad, self.maker(), system].iter().find_map(|maker| keys_for(maker, self.is_laptop()))
    }

    pub(crate) fn how_to_open(&self) -> String {
        how_to_open(self.keys(), self.is_laptop())
    }

    /// More settings for a PC that stops. Not what the lists of the files have already.
    fn trouble(&self, release: Release, target: &Drive, advice: &Advice) -> Vec<Line> {
        let mut lines = trouble(has_os_type(self.keys(), self.is_laptop()));
        let plan = self.plan(mac(release), &target.key).ok();
        let shown_by = plan.and_then(|(plan, _)| self.profile().gpus.iter().find(|gpu| gpu.key == plan.gpu.display));
        let listed = |title| advice.bios.must.iter().chain(&advice.bios.check).any(|l| l.title == title);
        if shown_by.is_some_and(|gpu| gpu.vendor() == GpuVendor::Intel && gpu.kind.or_unknown() != GpuKind::Discrete) && !listed(DVMT) {
            lines.push(line(DVMT, "Gives the graphics in your processor the memory that macOS expects. Many PCs don't have this setting.", Some("Set to 64 MB")));
        }
        if self.has_thunderbolt() {
            lines.push(line("Thunderbolt", "Only for the installation. Turn it on again when macOS runs.", Some("Set to Off")));
        }
        lines
    }

    fn has_thunderbolt(&self) -> bool {
        let listed = |id| data().is_ok_and(|data| data.pci_in(PciGroup::ThunderboltBridge, id) || data.pci_in(PciGroup::AmdUsb4, id));
        self.profile().pci.iter().any(|part| listed(part.id) || ["Thunderbolt", "USB4"].iter().any(|word| part.name.contains(word)))
    }

    /// The key for the list of drives. `None` if we don't know the maker.
    pub fn list_key(&self) -> Option<&'static str> {
        self.keys().map(|keys| keys.list[0])
    }

    /// "F11", or words for a PC whose maker we don't know.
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

    /// Without a cable that works in the installer, a stick with all of macOS is the surer way. Wi-Fi often goes wrong there.
    pub fn better_offline(&self, release: Release) -> bool {
        !self.installs_with(NetKind::Ethernet, release)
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
                format!("Tap it again and again as soon as the screen goes dark, until a list appears. {} Choose your USB stick. It may have UEFI in front of its name.", other_list_keys(self.keys())),
                None,
            ),
            line(
                format!("Choose Install macOS {os}"),
                "Use the arrow keys and press Enter. Don't choose Reset NVRAM. White text for some minutes is normal, also with the word failed. If it stands still for 10 minutes, take a photo of it.",
                None,
            ),
            line("Open Disk Utility and show every drive", "Choose your language and the arrow. Select Disk Utility, then Continue. At the top left of its window, choose View, then Show All Devices.", None),
            // Two steps, so that nobody looks for the drive and the button in the same long text.
            line(
                format!("Find {}", full(target)),
                format!("Select its top line on the left. The name can end in Media, and the size can differ a little. If you can't see it, stop.{hidden}{twin}"),
                None,
            ),
            line(
                format!("Erase {}", full(target)),
                format!("{ERASED} Choose Erase at the top. Name it macOS, with the format APFS and the scheme GUID Partition Map. Then choose Erase and Done."),
                None,
            ),
        ]);
        steps.extend(if whole { from_the_stick(os).to_vec() } else { vec![
            line(
                format!("Choose Reinstall macOS {os}"),
                "Close Disk Utility first. The button may also say Install macOS. Choose Continue and wait, because the button can stay gray for a minute or longer. Apple shows its licence and asks twice. Read it before you agree. Then click the drive macOS and choose Continue. This can take several hours, and the time shown jumps. If it stops with an error such as PKDownloadError, the internet was gone for a moment. Choose OK and do this step again. The download then begins again.",
                None,
            ),
        ] });
        steps.push(line(
                "Let the PC restart a few times",
                format!("Each time, tap {key} and choose the stick again. In the menu, macOS Installer is usually chosen already, so press Enter. When it is gone, take macOS. Don't choose Install macOS {os}, Recovery or Reset NVRAM."),
                None,
        ));
        steps
    }

    fn after(&self, release: Release, target: &Drive, others: &[&Drive], advice: &Advice) -> Vec<Line> {
        let key = self.start_key();
        let needs = self.plan(mac(release), &target.key).ok().map(|(plan, _)| plan.needs);
        let driver = needs.and_then(|needs| Driver::of(&needs, mac(release)));
        // OpenCore Legacy Patcher refuses a system in which a loaded update waits (its FAQ, "SystemVersion.plist build version mismatch").
        let loaded = match driver {
            Some(Driver::Patches { .. }) => "For updates, turn off the automatic download too, because a downloaded update gets in the way of the repair for your graphics.",
            _ => "For updates, choose Only Download Automatically.",
        };
        let mut after = vec![
            line("Keep the USB stick in this PC", format!("To start macOS, tap {key}, choose the stick, and then macOS.{}", self.slow_start(target)), None),
            line("Skip three things at first", format!("Choose Set Up Later for the Apple Account, and leave FileVault off. {loaded}"), None),
        ];
        if !others.is_empty() {
            after.push(line(
                "If a disk is not readable, choose Ignore",
                "Never choose Initialize. It leads to erasing a drive that macOS can't read.",
                None,
            ));
        }
        // The words from the check are about the time before. Here macOS runs already.
        let heliport = self.problem_of(release, &WIFI).is_some_and(|problem| problem.key.as_str() == "compat.release.intelWifiAfterwards");
        after.extend(if heliport {
            Some(line("Connect to Wi-Fi with HeliPort", "Get this small free app with a cable or an iPhone, from github.com/OpenIntelWireless/HeliPort. Then choose your network in it.", None))
        } else {
            self.told(release, &WIFI)
        });
        after.extend(self.told(release, &["compat.release.tahoeSound", "compat.release.tahoeSoundPatched", OLD_SOUND]));
        if release == Release::Tahoe {
            // Several reports in github.com/acidanthera/bugtracker/issues/2499.
            after.push(line("Look at FileVault again after you sign in", "Tahoe can turn it on by itself with an Apple Account, and then the start may refuse the right password. In System Settings, open Privacy & Security and turn FileVault off.", None));
        }
        after.extend(driver.into_iter().flat_map(Driver::steps));
        after.push(updates(release));
        after.push(line("Start macOS without the stick", "Once everything works, open the file Start without the stick on the stick.", None));
        let stays = |is: &dyn Fn(&Drive) -> bool| others.iter().any(|d| is(d));
        let windows = stays(&|d| d.holds_windows == Tri::Yes);
        // The running system can be the Windows from above.
        let running = stays(&|d| d.holds_running_os == Tri::Yes && !(windows && self.profile().collection.origin == Origin::LiveWindows));
        let system = match (windows, running) {
            (true, true) => Some(("Going back to Windows or the system you use now", "Windows or the drive with your system")),
            (true, false) => Some(("Going back to Windows", WINDOWS)),
            (false, true) => Some(("Going back to the system you use now", "the drive with it")),
            (false, false) => None,
        };
        after.extend(system.map(|(title, what)| line(title, format!("{}Restart, tap {key} and choose {what} from the list.", change_back(advice)), None)));
        after
    }

    fn why_keep(&self, drive: &Drive, target: &Drive) -> String {
        let systems = self.systems_on(drive);
        let what = match (systems.is_empty(), drive.holds_running_os) {
            (false, Tri::Yes) => format!("It holds the system you use now, {} and your files.", systems.join(", ")),
            (false, _) => format!("It holds {} and your files.", names(&systems)),
            (true, Tri::Yes) => "It holds the system you use now.".into(),
            (true, _) if drive.holds_windows == Tri::Unknown || drive.holds_running_os == Tri::Unknown => "We could not see what is on it.".into(),
            (true, _) => "Its files stay as they are.".into(),
        };
        let lost = self.starts_from(target);
        let hit = drive.has_start_area == Tri::No && ((lost.contains(&WINDOWS) && drive.holds_windows == Tri::Yes) || (lost.contains(&LINUX) && drive.holds_running_os == Tri::Yes));
        if hit { format!("{what} But it starts from the drive that you erase, so it needs a repair afterwards.") } else { what }
    }

    /// Beside the one that runs now.
    pub(crate) fn other_system(&self) -> Option<&'static str> {
        let known = self.profile().drives.iter().flat_map(|d| self.systems_on(d)).collect::<Vec<_>>();
        [WINDOWS, LINUX].into_iter().find(|name| known.contains(name))
    }

    /// macOS cleans up these drives while it starts, and they take long for it.
    fn slow_start(&self, target: &Drive) -> &'static str {
        let nvme = target.controller.as_ref().is_some_and(|key| self.profile().storage.iter().any(|s| s.key == *key && s.mode == StorageMode::Nvme));
        let samsung = target.pci.map_or_else(|| target.model.to_ascii_uppercase().contains("SAMSUNG"), |id| id.vendor == 0x144d);
        if nvme && samsung { " With this Samsung drive, that can take some minutes longer than usual." } else { "" }
    }

    fn undo(&self, target: &Drive) -> String {
        // The system that runs now can be the Windows that is on this drive.
        let runs_windows = target.holds_windows == Tri::Yes && self.profile().collection.origin == Origin::LiveWindows;
        let mut gone = self.systems_on(target);
        match target.holds_running_os {
            Tri::Yes if runs_windows => gone.insert(0, WINDOWS),
            Tri::Yes => gone.push("the system you use now"),
            _ => {}
        }
        let lost = if gone.is_empty() {
            "After you erase it, everything that was on that drive is gone.".to_owned()
        } else {
            format!("After you erase it, {} and everything else on that drive is gone.", gone.join(", "))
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
            format!("Then press Return. Large and small letters matter. Lines with the word failed are normal here. After a minute the installer for macOS {os} opens. Choose Continue. Apple shows its licence and asks twice. Read it before you agree. Then click the drive macOS and choose Continue."),
            None,
        ),
    ]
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
