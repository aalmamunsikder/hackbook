//! The words of one alternative, in parts. What it changes and what the person sees when it may
//! help are two things: once the change is in the files, a title with the symptom would read as
//! if the files had that fault.

use hackbook_config::variants::Variant;
use hackbook_types::{Message, Severity};

use crate::texts::{fill, Filled, Text};

/// The English words of a [`Variant`]. Each part is a whole phrase and stands alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TryWords {
    /// The name of the change: "Sound settings number 2".
    pub title: String,
    /// What it does: "Uses other settings for your sound chip. Often one of them fits."
    pub text: String,
    /// What to do about it, or empty: "If there is still no sound, try the next one."
    pub next: String,
    /// What the change is for, and nothing that is claimed about this PC: "Against missing sound."
    /// Use it beside a change that is in the files.
    pub purpose: String,
    /// What the person sees when it may help: "macOS runs, but there is no sound". Only for a
    /// change that is not in the files.
    pub symptom: String,
    /// More about the symptom: "The speakers or the headphone socket stay silent."
    pub symptom_text: String,
}

const PURPOSES: &[(&str, &str)] = &[
    ("config.symptom.stopsAtOnce", "Against a start that stops after a few seconds."),
    ("config.symptom.stopsAtPci", "Against a start that stops at Start Configuration."),
    ("config.symptom.blackIntel", "Against a black screen with Intel graphics."),
    ("config.symptom.blackRadeon", "Against a black screen with a Radeon card."),
    ("config.symptom.noSound", "Against missing sound."),
    ("config.symptom.freezesWithScreen", "Against freezing with a second screen."),
    ("config.symptom.passwordRefused", "Against a refused password at the start."),
    ("config.symptom.slowRadeon", "Against a slow Radeon card."),
    ("config.symptom.noWifi", "Against missing Wi-Fi."),
    ("config.symptom.keysDoNothing", "Against special keys that do nothing."),
    ("config.symptom.noCardReader", "Against memory cards that don't show up."),
    ("config.symptom.slowProcessor", "Against a slow processor."),
    ("config.symptom.usbDead", "Against USB sockets that don't work."),
    ("config.symptom.touchpadGestures", "Against a touchpad without gestures."),
    ("config.symptom.noFingerprint", "Against a fingerprint reader that does nothing."),
    ("config.symptom.noSensors", "Against missing readings."),
    ("config.symptom.wakesAlone", "Against waking up at once."),
    ("config.symptom.silentCable", "Against missing sound or wrong colors on a screen."),
    ("config.symptom.pinkPicture", "Against wrong colors on a screen."),
    ("config.symptom.stripes", "Against glitches in the picture."),
    ("config.symptom.touchpadDead", "Against a touchpad or red stick that does not work."),
    ("config.symptom.touchpadRough", "Against a touchpad that is not smooth."),
    ("config.symptom.darkPanel", "Against a dark laptop screen."),
];

/// Texts that only [`try_words`] needs. The others are in [`crate::texts::TEXTS`].
pub(crate) const WORDS: &[Text] = &[
    Text {
        key: "config.symptom.silentCable",
        title: "A screen has no sound, or its picture is pink",
        body: "The screen is connected to the graphics in your Intel processor.",
        next: "",
    },
    Text {
        key: "config.symptom.pinkPicture",
        title: "The picture is pink",
        body: "The screen is connected to the graphics in your Intel processor.",
        next: "",
    },
    Text {
        key: "config.symptom.stripes",
        title: "The picture has glitches or stripes",
        body: "The picture comes from the graphics in your Intel processor.",
        next: "",
    },
    Text {
        key: "config.change.hdmiSockets",
        title: "Screen sockets as HDMI",
        body: "Tells macOS that the sockets for screens are HDMI and not DisplayPort.",
        next: "If a screen stays black after that, undo this change.",
    },
    Text {
        key: "config.change.graphicsTiles",
        title: "Another form of picture memory",
        body: "Changes how macOS stores the picture for your Intel graphics.",
        next: "",
    },
    Text {
        key: "config.change.noProcessorInfo",
        title: "macOS reads the processor by itself",
        body: "Hackbook no longer tells macOS the speed of your processor. Some PCs of this kind may start only that way.",
        next: "",
    },
    Text {
        key: "config.change.noIsolationTable",
        title: "Hide the VT-d table",
        body: "Hides a table of the BIOS from macOS. It is about VT-d, which macOS does not need on this PC.",
        next: "",
    },
    Text {
        key: "config.symptom.touchpadDead",
        title: "The touchpad or the red stick does not work",
        body: "You can use a USB mouse until it does.",
        next: "",
    },
    Text {
        key: "config.symptom.touchpadRough",
        title: "The touchpad is not smooth",
        body: "The pointer jumps a little, or the battery is empty sooner than in Windows.",
        next: "",
    },
    Text {
        key: "config.change.plainTouchpad",
        title: "Use the simpler touchpad driver",
        body: "The touchpad then works like a mouse. Some gestures may be missing. The keyboard stays as it is.",
        next: "",
    },
    Text {
        key: "config.change.touchpadInterrupts",
        title: "Let the touchpad report by itself",
        body: "macOS no longer asks it again and again. This saves some battery.",
        next: "If the touchpad or the touch screen stops working, undo this change.",
    },
    Text {
        key: "config.symptom.darkPanel",
        title: "The laptop screen is dark, or its brightness can't be changed",
        body: "Hold a lamp to the screen. If you can see a faint picture, only the light is off.",
        next: "",
    },
    Text {
        key: "config.change.otherBacklight",
        title: "Another repair for the screen light",
        body: "There are two, and which one works depends on the version of macOS.",
        next: "If the screen gets darker, undo this change.",
    },
    Text {
        key: "config.change.driverSynaptics",
        title: "Another driver for the touchpad",
        body: "Adds a driver for touchpads made by Synaptics, so that more gestures work.",
        next: "If the touchpad stops working, use a USB mouse and go back to the files from before.",
    },
];

fn words(message: &Message) -> Option<Filled> {
    let own = WORDS.iter().find(|text| text.key == message.key.as_str());
    own.map(|text| Filled { title: text.title.into(), body: text.body.into(), next: text.next.into() }).or_else(|| fill(message))
}

/// `None` only if a text is missing here, which a test excludes.
pub fn try_words(variant: &Variant) -> Option<TryWords> {
    let change = words(&variant.id.change())?;
    let symptom = words(&Message::new(Severity::Info, variant.symptom.clone()))?;
    let (_, purpose) = PURPOSES.iter().find(|(key, _)| *key == variant.symptom.as_str())?;
    Some(TryWords {
        title: change.title,
        text: change.body,
        next: change.next,
        purpose: (*purpose).to_owned(),
        symptom: symptom.title,
        symptom_text: symptom.body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hackbook_config::variants::VariantId;
    use hackbook_types::{Evidence, MessageKey, RuleId};

    /// A new symptom needs a purpose too, and the parts must not mix.
    #[test]
    fn a_change_in_the_files_does_not_read_as_a_fault() {
        let symptoms = crate::texts::TEXTS.iter().chain(WORDS).filter(|text| text.key.starts_with("config.symptom."));
        assert_eq!(symptoms.clone().count(), PURPOSES.len());
        for text in symptoms {
            let variant = Variant {
                id: VariantId::SoundLayout(2),
                rule: RuleId::from_static("test"),
                symptom: MessageKey::from_static(text.key),
                evidence: Evidence::Uncertain,
            };
            let words = try_words(&variant).unwrap_or_else(|| panic!("{} has no purpose", text.key));
            assert_eq!((words.title.as_str(), words.symptom.as_str()), ("Sound settings number 2", text.title));
            assert!(words.purpose.starts_with("Against ") && words.purpose.ends_with('.'), "{}", words.purpose);
            assert!(![&words.title, &words.text, &words.next].iter().any(|part| part.contains(text.title)));
        }
    }
}
