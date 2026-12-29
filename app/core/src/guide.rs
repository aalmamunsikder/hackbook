//! The install guide. It depends on the PC, the version and the chosen drive. [`guide`] is for the
//! sample PCs, and [`crate::pc::Pc::guide`] for a real one.

use crate::report::{Drive, Report, StorageMode};
use crate::versions::Release;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub title: String,
    pub detail: String,
    pub value: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Guide {
    pub must: Vec<Line>,
    pub good: Vec<Line>,
    /// More settings, only for a PC on which macOS does not start.
    pub trouble: Vec<Line>,
    /// The last thing to do in the BIOS.
    pub save: Line,
    pub install: Vec<Line>,
    pub after: Vec<Line>,
    pub target: String,
    /// Drives that must not be erased, and why.
    pub keep: Vec<Line>,
    pub undo: String,
    /// How to open the BIOS by hand.
    pub bios: String,
    /// What to have ready before the BIOS is changed. `None` if no drive holds Windows.
    pub key: Option<Line>,
    /// For the page about the BIOS. A sample PC has none.
    pub way: Option<Way>,
    /// Hackbook itself is on the drive that is erased.
    #[serde(skip)]
    pub gone: bool,
}

/// The way into the BIOS of a real PC, and what was seen there at the last check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Way {
    /// They open the BIOS, the usual one first.
    pub keys: [&'static str; 2],
    /// What to do with the keys.
    pub how: String,
    pub photo: &'static str,
    /// Secure Boot at the last check: on, off, or `None` if nobody could tell.
    pub secure_boot: Option<bool>,
    /// The steps for a PC on which Secure Boot is still on. The first has no detail if we don't know the place.
    pub switch: [Line; 3],
    pub gray: Line,
    /// The last line on the page. Hackbook looks at the PC again after it.
    pub save: Line,
    /// How to start from the stick, once the BIOS is right.
    pub start: String,
    /// After these settings the system of today may not start any more, so the next start has to be the one from the stick.
    pub direct: bool,
    /// Only for paper. Who reads it has left Hackbook, and may see the stick start before anything was installed.
    pub started: &'static str,
}

/// Stands above every list of BIOS settings.
pub(crate) const PHOTO: &str = "Take a photo of each setting first. Off may be called Disabled, and On Enabled.";
pub(crate) const STARTED: &str = "If a start menu with macOS appears instead of your usual system, the stick works. Turn off the PC, take out the stick and turn it on again to come back to your usual system.";

/// The last line of every list of BIOS settings.
pub(crate) fn save() -> Line {
    line("Save and exit", "Usually with F10. The PC then restarts.\nChanged something by mistake? Choose to exit without saving.", None)
}

pub(crate) fn line(title: impl Into<String>, detail: impl Into<String>, value: Option<&str>) -> Line {
    Line { title: title.into(), detail: detail.into(), value: value.map(str::to_owned) }
}

/// People install again over an older macOS, or have files on another part of the drive.
pub(crate) const ERASED: &str = "Everything on this drive is erased, also an older macOS. If you still need any of it, stop and copy it first.";

fn full(d: &Drive) -> String {
    format!("{}, {}", d.name, d.size)
}

/// The keys of one maker. The first ones are from its own support pages. The second one is for a model where the first
/// does nothing. Where the pages name none, it is a key that others use, so the words only say "often" or "try".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    pub maker: &'static str,
    pub bios: [&'static str; 2],
    /// For the list of drives to start from.
    pub list: [&'static str; 2],
}

/// Lenovo's laptops for offices have other keys than its other ones, so they count as a maker here.
pub(crate) const THINKPAD: &str = "ThinkPad";

/// `None` if we don't know the maker.
pub fn keys_for(maker: &str, laptop: bool) -> Option<Keys> {
    let maker = maker.to_lowercase().replace("hewlett-packard", "hp");
    // The maker, and the keys of a desktop and of a laptop: for the BIOS, and for the list.
    let (name, desktop, portable) = [
        ("MSI", [["Delete", "F2"], ["F11", "F12"]], [["Delete", "F2"], ["F11", "F12"]]),
        ("ASUS", [["Delete", "F2"], ["F8", "Esc"]], [["F2", "Delete"], ["Esc", "F8"]]),
        ("Gigabyte", [["Delete", "F2"], ["F12", "Esc"]], [["F2", "Delete"], ["F12", "Esc"]]),
        ("ASRock", [["F2", "Delete"], ["F11", "F8"]], [["F2", "Delete"], ["F11", "F8"]]),
        ("Acer", [["Delete", "F2"], ["F12", "Esc"]], [["F2", "Delete"], ["F12", "Esc"]]),
        ("Dell", [["F2", "F12"], ["F12", "Esc"]], [["F2", "F12"], ["F12", "Esc"]]),
        // docs.lenovocdrt.com/ref/bios/startup_menu: "F1 to enter the BIOS Setup Utility", "F12 to choose a temporary startup device".
        (THINKPAD, [["F1", "Enter"], ["F12", "Fn and F12 together"]], [["F1", "Enter"], ["F12", "Fn and F12 together"]]),
        // samsung.com/us/support/answer/ANS10002820
        ("Samsung", [["F2", "Delete"], ["F10", "Esc"]], [["F2", "Delete"], ["F10", "Esc"]]),
        ("Huawei", [["F2", "Delete"], ["F12", "Esc"]], [["F2", "Delete"], ["F12", "Esc"]]),
        // Its small PCs, the NUCs.
        ("Intel", [["F2", "Delete"], ["F10", "Esc"]], [["F2", "Delete"], ["F10", "Esc"]]),
        ("Lenovo", [["F1", "F2"], ["F12", "Fn and F12 together"]], [["F2", "F1"], ["F12", "Fn and F12 together"]]),
        ("HP", [["F10", "Esc"], ["F9", "Esc"]], [["F10", "Esc"], ["F9", "Esc"]]),
    ]
    .into_iter()
    .find(|(name, ..)| maker.starts_with(&name.to_lowercase()))?;
    let [bios, list] = if laptop { portable } else { desktop };
    Some(Keys { maker: name, bios, list })
}

/// The first keys of a desktop: for the BIOS, and for the list of start-up drives.
pub fn keys(maker: &str) -> Option<(&'static str, &'static str)> {
    keys_for(maker, false).map(|keys| (keys.bios[0], keys.list[0]))
}

/// How to open the BIOS by hand.
pub(crate) fn how_to_open(keys: Option<Keys>, laptop: bool) -> String {
    let Some(Keys { maker, bios: [first, second], .. }) = keys else {
        return "Tap Delete or F2 as soon as the screen goes dark. One of them opens the BIOS on most PCs.".into();
    };
    let kind = if laptop { "laptops" } else { "PCs" };
    format!("Tap {first} as soon as the screen goes dark. This is the usual key for {maker} {kind}. If nothing happens, it is often {second}.")
}

/// What to do if the key for the list of drives does nothing: the second key first, and then what others use.
pub(crate) fn other_list_keys(keys: Option<Keys>) -> String {
    let [first, second] = keys.map_or(["", "Esc"], |keys| keys.list);
    let mut others = vec![second];
    others.extend(["Esc", "F8", "F9", "F11"].into_iter().filter(|key| ![first, second].contains(key)));
    let last = if [first, second].contains(&"F12") { others.pop().unwrap_or_default() } else { "F12" };
    let mut says = format!("If nothing happens, restart and try {} or {last}.", others.join(", "));
    if keys.is_some_and(|keys| keys.maker == "Acer") {
        says += " On some Acer laptops the key works only after you set F12 Boot Menu to Enabled in the BIOS.";
    }
    says
}

/// What to do with the keys that open the BIOS, for the page that shows them.
pub(crate) fn way(keys: Option<Keys>, laptop: bool, secure_boot: Option<bool>) -> Way {
    let [first, second] = keys.map_or(["Delete", "F2"], |keys| keys.bios);
    let place = keys.and_then(|keys| place_of_secure_boot(keys.maker, laptop)).unwrap_or_default();
    let off = if has_os_type(keys, laptop) { "It may be called Disabled. If you see OS Type instead, choose Other OS." } else { "It may be called Disabled." };
    Way {
        keys: [first, second],
        how: format!("Restart the PC. Tap {first} again and again as soon as the screen goes dark. If your usual system starts, restart and try {second}."),
        photo: PHOTO,
        secure_boot,
        switch: [
            line("Look under Boot or Security", place, None),
            line("Set Secure Boot to Off", off, None),
            line("Save and exit, usually with F10", "Without this step, the BIOS forgets the change.", None),
        ],
        gray: line("If the switch is gray", "Some PCs want an administrator password first. Write it down, or you can't open the BIOS again. You can remove it afterwards.", None),
        save: line("Save and exit", "Usually with F10. The PC restarts. Then open Hackbook again.\nChanged something by mistake? Choose to exit without saving.", None),
        start: start_from_the_stick(keys),
        direct: false,
        started: STARTED,
    }
}

fn start_from_the_stick(keys: Option<Keys>) -> String {
    match keys {
        Some(Keys { list: [first, second], .. }) => format!("Tap {first} again and again as soon as the screen goes dark, and choose the USB stick from the list. If no list opens, it is often {second}."),
        None => "Tap F12, F11, F8 or Esc again and again as soon as the screen goes dark. One of them opens a list of drives on most PCs. Choose the USB stick there.".into(),
    }
}

/// For a PC whose Windows needs the drives as they were: nobody can open Hackbook again before the installation.
pub(crate) fn save_and_start(way: &Way) -> Line {
    line("Save and start from the stick", format!("Usually with F10. Your usual system may not start with these settings, so go on right away. {}\nChanged something by mistake? Choose to exit without saving.", way.start), None)
}

/// Where a maker has put Secure Boot, only from its own pages. `None` if it does not say so for this kind of PC.
fn place_of_secure_boot(maker: &str, laptop: bool) -> Option<&'static str> {
    Some(match (maker, laptop) {
        // Its BIOS guide for X570 and B550 (download.msi.com/manual/mb/AMDX570BIOS.pdf, "Windows OS Configuration"), its page
        // "How to Enable Secure Boot and TPM 2.0 on MSI AM4 Motherboards", and its "Statement on Secure Boot" for Settings, Security.
        ("MSI", false) => "On MSI boards: Settings, Advanced, Windows OS Configuration. Or Settings, Security.",
        // asus.com/support/faq/1049829 and 1050047.
        ("ASUS", false) => "On ASUS boards: Advanced Mode, Boot, Secure Boot.",
        ("ASUS", true) => "On ASUS laptops: Advanced Mode, Security, Secure Boot.",
        // gigabyte.com/Support/FAQ/4395, and its board manuals: "configurable only when CSM Support is set to Disabled".
        ("Gigabyte", false) => "On Gigabyte boards: Advanced Mode, Boot. You may see it only after CSM Support is off.",
        // asrock.com/support/faq.asp?id=531 and 548.
        ("ASRock", false) => "On ASRock boards: Security, Secure Boot.",
        // community.acer.com/en/kb/articles/88
        ("Acer", true) => "On Acer laptops: Boot, after you have set a supervisor password under Security.",
        // dell.com/support/kbdoc/000123462, newer and older models.
        ("Dell", _) => "On Dell PCs: Boot Configuration, or a part called Secure Boot.",
        // support.hp.com/us-en/document/ish_6930187-6931079-16
        ("HP", _) => "On many HP PCs: Security, Secure Boot Configuration. At the next start, HP shows a number. Type it and press Enter, or nothing changes. You don't see what you type.",
        // docs.lenovocdrt.com/ref/bios/settings/thinkpad/secureboot
        (THINKPAD, _) => "On ThinkPads: Security, Secure Boot. If you see OS Optimized Defaults, turn that off first.",
        // samsung.com, "How can I start my computer in DOS": Boot, Secure Boot Control.
        ("Samsung", true) => "On Samsung laptops: Boot, Secure Boot Control. Turn Fast BIOS Mode off there too, or the PC does not look at the stick.",
        _ => return None,
    })
}

/// ASUS boards have no plain switch. "Other OS: Secure Boot state is off", "Windows UEFI mode: Secure Boot state is on"
/// (asus.com/support/faq/1049829). Its laptops have Secure Boot Control with Enabled and Disabled (1050047).
pub(crate) fn has_os_type(keys: Option<Keys>, laptop: bool) -> bool {
    !laptop && keys.is_some_and(|keys| keys.maker == "ASUS")
}

/// The row in the list. `None`: nobody could see if it is on.
pub(crate) fn secure_boot(on: Option<bool>, os_type: bool) -> Line {
    let now = if on == Some(true) { "It is on now and would not let the PC start from your stick." } else { "We could not see it. If it is on, the PC does not start from your stick." };
    let named = if os_type { " If you see OS Type there, choose Other OS." } else { "" };
    line(SECURE_BOOT, format!("{now} Look under Boot or Security.{named}"), Some("Set to Off"))
}
pub(crate) const SECURE_BOOT: &str = "Secure Boot";

/// For PCs that stop with the settings above. Nobody needs these if macOS starts.
/// Dortania asks for "Windows 8.1/10 UEFI Mode" as the OS type and says that some boards need Other OS. `os_type`: see [`has_os_type`].
pub(crate) fn trouble(os_type: bool) -> Vec<Line> {
    vec![
        line("Fast Boot", "The PC then looks at all of its parts when it starts. Windows takes a little longer.", Some("Set to Off")),
        line("XHCI Hand-off", "Lets macOS take over the USB ports from the BIOS.", Some("Set to On")),
        if os_type {
            line("OS Type", "On ASUS boards, Other OS turns Secure Boot off. Windows UEFI turns it on, and the PC does not start from your stick then.", Some("Set to Other OS"))
        } else {
            line("OS Type", "Some boards have no Windows UEFI here. Choose Other OS then. Secure Boot must stay off.", Some("Set to Windows UEFI"))
        },
        line("Serial Port", "An old kind of socket that few people still use. It is also called COM Port.", Some("Set to Off")),
    ]
}

pub fn guide(report: &Report, release: Release, target: &Drive) -> Guide {
    let raid = report.storage == StorageMode::Raid;
    let start_key = keys(&report.maker).map_or("the key for the start-up list", |(_, k)| k);
    let mut must = vec![
        line("Secure Boot", "Lets the PC start from your stick", Some("Set to Off")),
        line("CSM or Legacy mode", "Uses the modern way of starting up", Some("Set to Off")),
    ];
    if raid {
        must.insert(0, line("SATA mode", "It says RAID now. This can stop Windows from starting", Some("Set to AHCI")));
    }
    let keep: Vec<Line> = report
        .drives
        .iter()
        .filter(|d| d.id != target.id)
        .map(|d| line(full(d), if d.has_windows { "It holds Windows and your files." } else { "Its files stay as they are." }, None))
        .collect();
    let mut after = vec![line("Keep the USB stick in this PC", format!("To start macOS, tap {start_key}, choose the stick, and then macOS."), None)];
    if release >= Release::Sequoia {
        after.push(line("Connect to Wi-Fi with HeliPort", "Install this small free app, then pick your network in it.", None));
    }
    after.push(if release == Release::Tahoe {
        line("Plug in a USB sound adapter", "The sound sockets on this PC do not work in Tahoe.", None)
    } else if release.gets_updates() {
        line(format!("Stay on {} for now", release.name()), "Skip the upgrade to a newer macOS when it is offered.", None)
    } else {
        line("Don't upgrade from inside macOS", format!("{} gets no security updates. For a newer version, make a new stick.", release.name()), None)
    });
    if !target.has_windows {
        let how = if raid {
            format!("Set SATA mode back to RAID in the BIOS. Then tap {start_key} and choose Windows.")
        } else {
            format!("Restart, tap {start_key} and choose Windows from the list.")
        };
        after.push(line("Going back to Windows", how, None));
    }
    Guide {
        must,
        good: vec![line("Above 4G Decoding", "Gives your graphics card the room it needs", Some("Set to On"))],
        install: vec![
            line("Connect the network cable", "Leave the USB stick plugged in the whole time.", None),
            line(format!("Turn on the PC and tap {start_key}"), "Choose your USB stick from the list, then the macOS installer.", None),
            line("Open Disk Utility and show every drive", "Choose your language, then Disk Utility. At the top left of its window, choose View, then Show All Devices.", None),
            line(format!("Erase {}", full(target)), format!("Select its top line on the left. If you can't see this name and size, stop. {ERASED} Choose Erase at the top. Name it macOS, with the format APFS and the scheme GUID Partition Map."), None),
            line(format!("Choose Reinstall macOS {}", release.name()), "Close Disk Utility first. Apple shows its licence and asks twice. Then click the drive macOS and choose Continue.", None),
            line("Let the PC restart a few times", format!("Each time, tap {start_key} and choose the stick again. In the menu, take macOS Installer, and when it is gone, macOS. If Windows starts, restart and try again."), None),
        ],
        trouble: trouble(false),
        save: line("Save and exit", "Usually with F10. The PC then restarts.", None),
        way: None,
        gone: false,
        after,
        target: full(target),
        bios: how_to_open(keys_for(&report.maker, false), false),
        key: report.drives.iter().any(|d| d.has_windows).then(|| {
            line("Have your Windows recovery key ready", "Windows may ask for it after a change in the BIOS. On your phone, open aka.ms/myrecoverykey and sign in.", None)
        }),
        keep,
        undo: if target.has_windows {
            "Before you erase the drive, Windows is still there: shut down, remove the stick and change the settings back. After you erase it, Windows is gone. Start again from step 1, or install Windows from another computer.".into()
        } else if raid {
            "Shut down, remove the stick and change every setting back, including RAID. Windows should start as before. If it asks for a key, type your recovery key.".into()
        } else {
            "Shut down, remove the stick and change the settings back. Windows should start as before. If it asks for a key, type your recovery key.".into()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    #[test]
    fn the_guide_names_one_drive_to_erase_and_keeps_the_others() {
        let r = sample::ready();
        for target in &r.drives {
            let g = guide(&r, Release::Sequoia, target);
            assert!(g.target.starts_with(&target.name));
            assert!(g.keep.iter().all(|k| !k.title.starts_with(&target.name)));
            assert_eq!(g.keep.len(), r.drives.len() - 1);
        }
    }

    #[test]
    fn keys_follow_the_maker_and_are_never_guessed() {
        assert_eq!(keys("MSI"), Some(("Delete", "F11")));
        assert_eq!(keys("Dell Inc."), Some(("F2", "F12")));
        assert_eq!(keys("Hewlett-Packard"), Some(("F10", "F9")));
        assert_eq!(keys("Nobody"), None);
        let mut r = sample::ready();
        r.maker = "Nobody".into();
        let g = guide(&r, Release::Sequoia, &r.drives[0]);
        assert!(!g.install[1].title.contains("F11") && g.bios.contains("Delete or F2"));
    }

    #[test]
    fn a_laptop_has_keys_of_its_own_and_every_maker_a_second_one() {
        let both = |maker, laptop| keys_for(maker, laptop).map(|keys| (keys.bios, keys.list)).unwrap();
        assert_eq!((both("ASUSTeK COMPUTER INC.", false), both("ASUSTeK COMPUTER INC.", true)), ((["Delete", "F2"], ["F8", "Esc"]), (["F2", "Delete"], ["Esc", "F8"])));
        assert_eq!((both("LENOVO", false).0, both("LENOVO", true).0), (["F1", "F2"], ["F2", "F1"]));
        assert_eq!((both("Acer", false).0, both("Acer", true)), (["Delete", "F2"], (["F2", "Delete"], ["F12", "Esc"])));
        assert_eq!((both("Gigabyte Technology Co., Ltd.", false).0[0], both("GIGABYTE", true).0[0]), ("Delete", "F2"));
        assert_eq!((both("ThinkPad", true), both("Intel Corporation", false).1), ((["F1", "Enter"], ["F12", "Fn and F12 together"]), ["F10", "Esc"]));
        for maker in ["MSI", "ASUS", "Gigabyte", "ASRock", "Acer", "Dell Inc.", "LENOVO", "HP", "ThinkPad", "SAMSUNG ELECTRONICS CO., LTD.", "HUAWEI", "Intel Corporation"] {
            for laptop in [false, true] {
                let keys = keys_for(maker, laptop);
                let (bios, list) = both(maker, laptop);
                assert!(bios[0] != bios[1] && list[0] != list[1], "{maker}");
                let (open, others) = (how_to_open(keys, laptop), other_list_keys(keys));
                assert!(open.contains(&format!("often {}", bios[1])) && open.contains(if laptop { "laptops" } else { "PCs" }), "{open}");
                // Nobody is told to try the key again that did nothing.
                assert!(others.contains(&format!("try {},", list[1])) && !others.contains(&format!(" {},", list[0])) && !others.contains(&format!("or {}.", list[0])), "{others}");
            }
        }
        assert_eq!(other_list_keys(None), "If nothing happens, restart and try Esc, F8, F9, F11 or F12.");
        assert_eq!(other_list_keys(keys_for("ASUS", true)), "If nothing happens, restart and try F8, F9, F11 or F12.");
        assert!(other_list_keys(keys_for("Acer", true)).contains("F12 Boot Menu") && how_to_open(None, true).contains("Delete or F2"));
    }

    /// Other OS is how these boards turn Secure Boot off, so the guide must never lead back to Windows UEFI there.
    #[test]
    fn asus_boards_get_other_os_and_everyone_else_the_usual_one() {
        let os_type = |maker, laptop| trouble(has_os_type(keys_for(maker, laptop), laptop)).into_iter().find(|l| l.title == "OS Type").unwrap();
        let asus = os_type("ASUS", false);
        assert!(asus.value.as_deref() == Some("Set to Other OS") && asus.detail.contains("Windows UEFI turns it on"));
        assert_eq!(os_type("MSI", false).value.as_deref(), Some("Set to Windows UEFI"));
        assert_eq!(os_type("ASUS", true).value.as_deref(), Some("Set to Windows UEFI"));
        assert!(secure_boot(Some(true), true).detail.contains("choose Other OS") && !secure_boot(Some(true), false).detail.contains("Other OS"));
        let step = |laptop| way(keys_for("ASUS", laptop), laptop, Some(true)).switch[1].detail.clone();
        assert!(step(false).contains("Other OS") && !step(true).contains("Other OS"));
    }

    #[test]
    fn the_way_into_the_bios_has_the_keys_of_the_maker_and_never_a_guessed_place() {
        let of = |maker, laptop| way(keys_for(maker, laptop), laptop, None);
        assert_eq!(of("MSI", false).keys, ["Delete", "F2"]);
        assert_eq!((of("HP", true).keys, of("Acer", true).keys, of("Nobody", false).keys), (["F10", "Esc"], ["F2", "Delete"], ["Delete", "F2"]));
        let dell = of("Dell Inc.", true);
        assert!(dell.how.starts_with("Restart the PC. Tap F2 again and again") && dell.how.ends_with("restart and try F12."), "{}", dell.how);
        assert!(of("MSI", false).switch[0].detail.contains("Windows OS Configuration"));
        for (maker, laptop) in [("Nobody", false), ("LENOVO", true), ("LENOVO", false), ("MSI", true), ("Gigabyte", true), ("Acer", false)] {
            assert_eq!(of(maker, laptop).switch[0].detail, "", "{maker}");
        }
    }

    #[test]
    fn the_guide_never_says_the_restarts_look_after_themselves() {
        let g = guide(&sample::ready(), Release::Sequoia, &sample::ready().drives[0]);
        assert!(g.install.last().unwrap().detail.contains("tap F11"));
        assert!(g.after[0].detail.contains("tap F11"));
    }

    #[test]
    fn the_erase_step_names_the_drive_with_its_size() {
        let r = sample::ready();
        for d in &r.drives {
            let g = guide(&r, Release::Sequoia, d);
            let erase: Vec<_> = g.install.iter().filter(|l| l.title.starts_with("Erase")).collect();
            assert_eq!(erase.len(), 1);
            assert_eq!(erase[0].title, format!("Erase {}, {}", d.name, d.size));
            assert!(erase[0].detail.contains("stop"));
            assert!(erase[0].detail.contains("Everything on this drive is erased, also an older macOS") && erase[0].detail.contains("copy it first"));
        }
    }

    #[test]
    fn the_way_back_from_raid_changes_the_setting_first() {
        let r = sample::one_change();
        let g = guide(&r, Release::Sequoia, &r.drives[0]);
        assert!(g.after.last().unwrap().detail.contains("back to RAID"));
    }

    #[test]
    fn advice_for_afterwards_fits_the_version() {
        let r = sample::ready();
        let says = |v, word: &str| guide(&r, v, &r.drives[0]).after.iter().any(|l| l.title.contains(word));
        assert!(says(Release::Tahoe, "USB sound") && !says(Release::Sequoia, "USB sound"));
        assert!(says(Release::Sequoia, "Stay on") && !says(Release::Ventura, "Stay on"));
    }

    #[test]
    fn raid_is_a_task_only_when_it_was_found() {
        let has_sata = |r: &Report| guide(r, Release::Sequoia, &r.drives[0]).must.iter().any(|l| l.title == "SATA mode");
        assert!(!has_sata(&sample::ready()));
        assert!(has_sata(&sample::one_change()));
    }

    #[test]
    fn erasing_the_windows_drive_never_promises_windows_back() {
        let r = sample::ready();
        let g = guide(&r, Release::Sequoia, r.drives.iter().find(|d| d.has_windows).unwrap());
        assert!(!g.undo.contains("start as before"));
        assert!(g.after.iter().all(|l| !l.title.contains("Windows")));
    }
}
