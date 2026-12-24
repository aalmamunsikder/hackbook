//! The words of one alternative, in parts. What it changes and what the person sees when it may
//! help are two things: once the change is in the files, a title with the symptom would read as
//! if the files had that fault.

use hackbook_config::variants::Variant;
use hackbook_types::{Message, Severity};

use crate::texts::fill;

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
];

/// `None` only if a text is missing here, which a test excludes.
pub fn try_words(variant: &Variant) -> Option<TryWords> {
    let change = fill(&variant.id.change())?;
    let symptom = fill(&Message::new(Severity::Info, variant.symptom.clone()))?;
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
        let symptoms = crate::texts::TEXTS.iter().filter(|text| text.key.starts_with("config.symptom."));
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
