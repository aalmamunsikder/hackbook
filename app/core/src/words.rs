//! The words of the engine. Every message is a key there, and its text is in one of its crates.

use hackbook_compat::texts as rule_texts;
use hackbook_fetch::recovery::texts as apple_texts;
use hackbook_prepare::{next_step, texts as build_texts};
use hackbook_smbios::texts as model_texts;
use hackbook_types::{MacRelease, Message, MessageKey, Severity};
use hackbook_usb::texts as stick_texts;
use serde::{Deserialize, Serialize};

/// A short text for the person: a question, a note or a reason.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub title: String,
    pub body: String,
}

impl Question {
    pub(crate) fn new(title: impl Into<String>, body: impl Into<String>) -> Question {
        Question { title: title.into(), body: body.into() }
    }
}

/// A text of the engine: title, what it means, and what to do next.
pub(crate) struct Words {
    pub title: String,
    pub body: String,
    pub next: String,
}

impl Words {
    pub fn whole(self) -> Question {
        Question::new(self.title, format!("{} {}", self.body, self.next).trim())
    }
}

/// The wording of a message. A missing Mac model has a reason, and that says more than the general text.
pub(crate) fn words_of(message: &Message) -> Option<Words> {
    words(message, &|_| None)
}

/// The same for one PC. Advice to choose another macOS is left out if `can_make` has none.
pub(crate) fn words_for(message: &Message, now: Option<MacRelease>, can_make: &[MacRelease]) -> Option<Words> {
    words(message, &|m| next_step(m, now, can_make))
}

fn words(message: &Message, next: &dyn Fn(&Message) -> Option<String>) -> Option<Words> {
    let fill = |m: &Message| {
        let rule = rule_texts::fill(m).map(|t| Words { title: t.title, body: t.body, next: t.next });
        let model = || model_texts::fill(m).map(|t| Words { title: t.title, body: t.body, next: t.next });
        let build = || build_texts::fill(m).map(|t| Words { title: t.title, body: t.body, next: t.next });
        let apple = || apple_texts::fill(m).map(|t| Words { title: t.title, body: t.body, next: t.next });
        let stick = || stick_texts::fill(m).map(|t| Words { title: t.title, body: t.body, next: t.next });
        let words = rule.or_else(model).or_else(build).or_else(apple).or_else(stick)?;
        Some(Words { next: next(m).unwrap_or(words.next), ..words })
    };
    let reason = message.args.get("reason").and_then(|key| key.parse::<MessageKey>().ok());
    reason.and_then(|key| fill(&Message { key, ..message.clone() })).or_else(|| fill(message))
}

pub(crate) fn says(message: &Message) -> Question {
    words_of(message).map_or_else(|| no_text(message), Words::whole)
}

/// The words of a key that has no gaps.
pub(crate) fn says_key(key: &MessageKey) -> Question {
    says(&Message::new(Severity::Info, key.clone()))
}

pub(crate) fn no_text(message: &Message) -> Question {
    Question::new("Something needs your attention", format!("Hackbook has no text for this yet ({}).", message.key))
}

/// For an error sheet, which has only one text.
pub(crate) fn in_one(q: Question) -> String {
    let stop = if q.title.ends_with('?') { "" } else { "." };
    format!("{}{stop} {}", q.title, q.body)
}

/// "one, two and three".
pub(crate) fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// Shorter names for the list: no brackets, no "Controller" at the end.
pub(crate) fn short(name: &str) -> String {
    let name = name.split(" 802.11").next().unwrap_or(name);
    let mut name = name.split(" (").next().unwrap_or(name).trim();
    for end in [" Controller", " Network Adapter", " PCI Express", " PCIe", " Wireless", " Ethernet"] {
        name = name.strip_suffix(end).unwrap_or(name);
    }
    name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nobody may ever read a key instead of a sentence.
    #[test]
    fn the_download_from_apple_and_the_stick_have_words() {
        for key in apple_texts::TEXTS.iter().map(|t| t.key).chain(stick_texts::TEXTS.iter().map(|t| t.key)) {
            let q = says_key(&key.parse().unwrap());
            assert!(!q.title.is_empty() && !q.body.contains("no text for this"), "{key}");
        }
    }
}
