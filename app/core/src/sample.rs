//! Made-up PCs for the demo.

use crate::report::*;
use crate::usb::Stick;
use crate::versions::Release;

fn part(kind: PartKind, title: &str, model: &str, answer: &str, tone: Tone, note: (&str, &str)) -> Part {
    Part {
        kind,
        title: title.into(),
        model: model.into(),
        answer: answer.into(),
        tone,
        note: Note { title: note.0.into(), body: note.1.into(), caution: false },
    }
}

/// Everything works; only Wi-Fi has limits.
pub fn ready() -> Report {
    use PartKind::*;
    Report {
        format: Report::FORMAT,
        pc: "Home PC".into(),
        summary: "Core i5, Radeon RX 6600".into(),
        maker: "MSI".into(),
        graphics: Graphics { model: "Radeon RX 6600".into(), oldest: Some(Release::Monterey) },
        storage: StorageMode::Ahci,
        parts: vec![
            part(Cpu, "Processor", "Intel Core i5-10400", "Works", Tone::Good,
                ("Nothing to do", "macOS supports this processor. Apple used the same family in the iMac from 2020.")),
            part(Gpu, "Graphics", "AMD Radeon RX 6600", "Works", Tone::Good,
                ("Connect your screen to this card", "This card works fully. Plug the screen into the graphics card, not into the socket on the motherboard.")),
            part(Drive, "Drives", "WD Blue SN570 and Crucial MX500", "Works", Tone::Good,
                ("macOS can use both drives", "Windows is on the WD Blue. The Crucial MX500 is empty, so it is the better place for macOS.")),
            part(Sound, "Sound", "Realtek ALC897", "Works, driver included", Tone::Good,
                ("Hackbook adds the sound driver", "Sound works in every version offered for this PC except Tahoe, where you need a USB sound adapter.")),
            part(Cable, "Network cable", "Realtek Gigabit", "Works", Tone::Good,
                ("Use the cable to install", "The installer downloads macOS from Apple, and the cable is the most reliable way to do that.")),
            part(Wifi, "Wi-Fi", "Intel AX200", "After installing", Tone::Care,
                ("You need a network cable to install", "With macOS Sequoia, Wi-Fi does not work while macOS installs. Afterwards you connect with a small free app called HeliPort. The usual driver has no AirDrop. A test driver can do it with this card.")),
        ],
        drives: vec![
            self::Drive { id: "crucial".into(), name: "Crucial MX500".into(), size: "500 GB".into(), has_windows: false, empty: true, running: false, in_use: false, unsure: false, systems: Vec::new(), starts: Vec::new(), note: None },
            self::Drive { id: "wd".into(), name: "WD Blue SN570".into(), size: "1 TB".into(), has_windows: true, empty: false, running: false, in_use: false, unsure: false, systems: vec!["Windows".into()], starts: Vec::new(), note: None },
        ],
    }
}

/// The drives are in RAID mode, which macOS can't read.
pub fn one_change() -> Report {
    let mut r = ready();
    r.storage = StorageMode::Raid;
    r.parts[2] = part(PartKind::Drive, "Drives", "WD Blue SN570 and Crucial MX500", "Change later", Tone::Care,
        ("Back up your files first", "macOS can't see your drives with their current setting, called RAID. Changing it can stop Windows from starting until you change it back. Hackbook makes the USB stick first, and the guide covers both directions."));
    r.parts[2].note.caution = true;
    r
}

/// The graphics card has no macOS driver.
pub fn blocked() -> Report {
    let mut r = ready();
    r.summary = "Core i5, RX 7600".into();
    r.graphics = Graphics { model: "Radeon RX 7600".into(), oldest: None };
    r.parts[0].model = "Intel Core i5-10400F".into();
    r.parts[1] = part(PartKind::Gpu, "Graphics", "AMD Radeon RX 7600", "No macOS driver", Tone::Bad,
        ("A different card would fix this", "macOS has no driver for this card. An AMD Radeon RX 6600 works, but check the exact name: the RX 6500 XT does not. Hackbook supports no macOS after Tahoe, so think before you buy."));
    r.parts[3].note.body = "Sound works in Sequoia and older versions. Tahoe needs a USB sound adapter.".into();
    r.parts[5].note.title = "Wi-Fi has limits".into();
    r
}

pub fn sticks() -> Vec<Stick> {
    vec![
        Stick { id: "kingston".into(), name: "Kingston DataTraveler".into(), size: "64 GB".into(), letter: "F:".into(), files: 0, examples: vec![] },
        Stick {
            id: "sandisk".into(),
            name: "SanDisk Ultra".into(),
            size: "32 GB".into(),
            letter: "E:".into(),
            files: 214,
            examples: vec!["Holiday.jpg".into(), "Invoice.pdf".into(), "Thesis.docx".into()],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdicts_match_the_reports() {
        assert_eq!(ready().verdict(), Verdict::Ready);
        assert_eq!(one_change().verdict(), Verdict::OneChange);
        assert_eq!(blocked().verdict(), Verdict::Blocked);
    }

    #[test]
    fn the_part_that_needs_attention_is_selected_first() {
        let kind = |r: Report| r.parts[r.focus()].kind;
        assert_eq!(kind(ready()), PartKind::Wifi);
        assert_eq!(kind(one_change()), PartKind::Drive);
        assert_eq!(kind(blocked()), PartKind::Gpu);
    }

    #[test]
    fn only_a_drive_that_is_known_to_be_empty_is_suggested() {
        let mut r = ready();
        assert_eq!(r.suggested_drive().unwrap().id, "crucial");
        r.drives[0].empty = false;
        assert!(r.suggested_drive().is_none());
        r.drives[1].empty = true; // a contradiction must not suggest the Windows drive
        assert!(r.suggested_drive().is_none());
    }

    #[test]
    fn incomplete_reports_are_noticed() {
        assert!([ready(), one_change(), blocked()].iter().all(Report::is_complete));
        let broken = |change: fn(&mut Report)| {
            let mut r = ready();
            change(&mut r);
            !r.is_complete()
        };
        assert!(broken(|r| r.parts.clear()));
        assert!(broken(|r| r.parts[1] = r.parts[0].clone()));
        assert!(broken(|r| r.drives.clear()));
        assert!(broken(|r| r.drives[1].id = r.drives[0].id.clone()));
    }

    #[test]
    fn a_saved_report_reads_back_the_same() {
        let r = one_change();
        let text = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Report>(&text).unwrap(), r);
    }
}
