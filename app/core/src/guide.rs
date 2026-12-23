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
}

pub(crate) fn line(title: impl Into<String>, detail: impl Into<String>, value: Option<&str>) -> Line {
    Line { title: title.into(), detail: detail.into(), value: value.map(str::to_owned) }
}

fn full(d: &Drive) -> String {
    format!("{}, {}", d.name, d.size)
}

/// The keys for the BIOS and for the list of start-up drives. `None` if we don't know the maker.
pub fn keys(maker: &str) -> Option<(&'static str, &'static str)> {
    known(maker).map(|(_, bios, start)| (bios, start))
}

/// The short name of the maker, and both keys.
fn known(maker: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let maker = maker.to_lowercase().replace("hewlett-packard", "hp");
    [
        ("MSI", "Delete", "F11"),
        ("ASUS", "Delete", "F8"),
        ("Gigabyte", "Delete", "F12"),
        ("ASRock", "F2", "F11"),
        ("Dell", "F2", "F12"),
        ("Lenovo", "F1", "F12"),
        ("HP", "F10", "F9"),
    ]
    .into_iter()
    .find(|(name, ..)| maker.starts_with(&name.to_lowercase()))
}

/// How to open the BIOS by hand.
pub(crate) fn how_to_open(maker: &str) -> String {
    match known(maker) {
        Some((name, key, _)) => format!("Tap {key} as soon as the screen goes dark. This is the usual key for {name} PCs."),
        None => "Tap Delete or F2 as soon as the screen goes dark. One of them opens the BIOS on most PCs.".into(),
    }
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
    let mut after = vec![line("Keep the USB stick in this PC", format!("To start macOS, tap {start_key} and choose the stick."), None)];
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
            line("Open Disk Utility and show every drive", "At the top left, choose View, then Show All Devices.", None),
            line(format!("Erase {}", full(target)), "Select its top line. If you can't see this name and size, stop. Name it macOS, with the format APFS and the scheme GUID Partition Map.", None),
            line(format!("Choose Reinstall macOS {}", release.name()), "Close Disk Utility first. Then pick the drive you just named macOS.", None),
            line("Let the PC restart a few times", format!("Each time, tap {start_key} and choose the stick again. If Windows starts, restart and try again."), None),
        ],
        save: line("Save and exit", "Usually with F10. The PC then restarts.", None),
        after,
        target: full(target),
        bios: how_to_open(&report.maker),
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
