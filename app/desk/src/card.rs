//! What Hackbook knows for "Tell Others How It Went": for the window, and for an agent. The fields and their words are in
//! `hackbook_core::card`.

use crate::installed::{Overview, State};
use crate::why::Installer;
use hackbook_core::card::{Answer, Card};
use hackbook_core::pc::Pc;

/// macOS runs, and Hackbook has looked at it.
pub fn in_macos(view: &Overview) -> Card {
    let graphics = view.facts.iter().find(|(name, _)| *name == "Graphics").map(|(_, value)| value.as_str());
    // "Core i5-10400, Radeon RX 6600". Without a processor the first part would be the graphics.
    let processor = match (view.specs.split_once(", "), graphics) {
        (Some((processor, _)), _) => processor,
        (None, None) => &view.specs,
        (None, Some(_)) => "",
    };
    let works = |state| match state {
        State::Good => Some(true),
        State::Bad => Some(false),
        _ => None,
    };
    let answers = view.rows.iter().map(|row| Answer::seen(row.id, row.title, works(row.state), &row.detail)).collect();
    Card::in_macos(&view.macos, view.release, processor, graphics.unwrap_or_default()).with_answers(answers)
}

/// The PC that the last installer drive was made for. The one that was checked last can be another one.
pub fn last_pc(pc: Option<&Pc>, installer: Option<&Installer>) -> Card {
    match (pc, installer) {
        (Some(pc), Some(last)) if pc.name() == last.pc => Card::of(pc, Some(last.release)),
        (Some(pc), None) => Card::of(pc, None),
        (_, Some(last)) => Card::of_name(&last.pc, last.release),
        (None, None) => Card::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installed::{overview, Known};
    use hackbook_core::pc::from_detection;
    use hackbook_core::versions::Release;
    use hackbook_host::mac::{Cause, Drive, Graphics, Moment, Rest, Seen as Mac, Socket, Sound, Usb};

    /// macOS with everything that names a person or a drive. None of it is from a real PC.
    fn mac() -> Mac {
        let wake = Moment { at: "01:42".into(), woke: Some(Cause::Usb), alone: true };
        Mac {
            macos: Some("15.8.4".into()),
            cpu: Some("Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz".into()),
            model: Some("iMac20,1".into()),
            graphics: vec![Graphics { name: "AMD Radeon RX 6600".into(), driver: true }],
            sound: Some(Sound { output: Some("Janes AirPods".into()), socket: Socket::Bluetooth, ..Sound::default() }),
            wifi: Some(true),
            bluetooth: Some(true),
            usb: Some(Usb { ports: 11, too_many: true }),
            rest: Some(Rest { day: "2026-12-23".into(), moments: vec![wake], asleep: 500, long: 200, ..Rest::default() }),
            home: Some(Drive { name: "JANES MAC".into(), usb: false }),
            started: Some(Drive { name: "JANES STICK".into(), usb: true }),
            ..Mac::default()
        }
    }

    #[test]
    fn the_card_in_macos_names_no_drive_and_no_headphones() {
        let text = in_macos(&overview(&mac(), &Known::default(), 1_798_113_600)).text();
        assert!(!text.to_lowercase().contains("jane") && !text.contains("iMac"), "{text}");
        for line in ["Processor: Intel Core i5-10400\n", "Graphics: AMD Radeon RX 6600\n", "macOS: Sequoia 15.8.4\n", "How far it came: macOS is installed and runs\n", "Works: Picture, Wi-Fi and Bluetooth\n",
            "Needs a look: USB sockets: there are more than macOS can use; Sleep: it wakes up by itself\n", "Not tried or not sure: Sound, Apple Account, start without the stick\n"] {
            assert!(text.contains(line), "{line} is not in {text}");
        }
        assert!(!text.contains("Does not work"));
    }

    /// The words of the page and of the card belong together, so a new sentence there must not go unseen.
    #[test]
    fn a_missing_driver_is_named() {
        let mut mac = mac();
        mac.graphics[0].driver = false;
        assert!(in_macos(&overview(&mac, &Known::default(), 0)).text().contains("Does not work: Picture: the graphics driver is missing\n"));
        mac.cpu = None;
        let text = in_macos(&overview(&mac, &Known::default(), 0)).text();
        assert!(!text.contains("Processor") && text.contains("Graphics: AMD Radeon RX 6600"), "{text}");
        assert!(in_macos(&overview(&Mac::default(), &Known::default(), 0)).text().contains("How far it came: macOS is installed and runs"));
    }

    #[test]
    fn only_the_pc_of_the_drive_is_named() {
        let last = |pc: &str| Installer { build: String::new(), release: Release::Sequoia, pc: pc.into(), drive: "JANES STICK".into(), size: String::new(), key: None, laptop: false, made_at: 0, runs: false, whole: false };
        let found = serde_json::json!({ "profile": { "board": { "displayName": "ASUS PRIME Z390-A" }, "cpu": { "displayName": "Intel Core i7-8700K" } }, "questions": [], "issues": [] });
        let checked = from_detection(serde_json::from_value(found).unwrap()).unwrap();
        let text = last_pc(Some(&checked), Some(&last("ASUS PRIME Z390-A"))).text();
        assert!(text.contains("Processor: Intel Core i7-8700K\nmacOS: Sequoia 15\n") && !text.contains("JANES"), "{text}");
        let text = last_pc(Some(&checked), Some(&last("Dell OptiPlex 7050"))).text();
        assert!(text.contains("Maker and model: Dell OptiPlex 7050\nmacOS") && !text.contains("i7"), "{text}");
        assert!(last_pc(None, None).rows().iter().any(|row| row.id == "how-far" && row.choices.len() == 5));
    }
}
