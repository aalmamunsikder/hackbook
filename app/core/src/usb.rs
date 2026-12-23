//! The sticks of the demo. The real ones are in [`crate::stick`].

use crate::stick::{Demo, Holds, How, Look, Page, Row, RowState};
use hackbook_usb::texts::{ERASE_WARNING, SAVED_EVERYTHING};
use hackbook_usb::ERASE_WORD;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stick {
    pub id: String,
    pub name: String,
    pub size: String,
    pub letter: String,
    pub files: u32,
    pub examples: Vec<String>,
}

impl Stick {
    /// The interface asks for the word, but the core decides. A stick with
    /// files is never erased without it, whatever the interface sends.
    pub fn may_erase(&self, typed: &str) -> bool {
        self.files == 0 || typed.trim().eq_ignore_ascii_case(ERASE_WORD)
    }
}

/// The same page as for a real PC.
pub fn page(sticks: &[Stick]) -> Page {
    let words = crate::words::says_key(&hackbook_types::MessageKey::from_static("usb.list.choose"));
    let row = |s: &Stick| Row {
        id: s.id.clone(),
        name: s.name.clone(),
        size: s.size.clone(),
        state: RowState::Ready,
        note: None,
        labels: Vec::new(),
        external: false,
        ssd: false,
        demo: Some(Demo { letter: s.letter.clone(), files: s.files, examples: s.examples.clone() }),
    };
    Page { title: words.title, body: words.body, list: sticks.iter().map(row).collect(), hidden: None, problem: None }
}

pub fn look(stick: &Stick) -> Look {
    let is_empty = stick.files == 0;
    let more = (stick.files as usize).saturating_sub(stick.examples.len());
    Look {
        id: stick.id.clone(),
        name: stick.name.clone(),
        size: stick.size.clone(),
        holds: if is_empty { Holds::Nothing } else { Holds::Files },
        title: if is_empty { "This stick is empty".into() } else { "This stick has files on it".into() },
        body: crate::stick::for_example(&stick.examples, more),
        names: stick.examples.clone(),
        more,
        offers: vec![How::Erase],
        ask: !is_empty,
        warning: ERASE_WARNING,
        tick: SAVED_EVERYTHING,
        word: ERASE_WORD,
        password: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    #[test]
    fn a_stick_with_files_needs_the_word() {
        let s = &sample::sticks()[1];
        assert!(s.files > 0);
        for wrong in ["", "ERAS", "yes", "ERASE IT"] {
            assert!(!s.may_erase(wrong), "{wrong:?} must not be enough");
        }
        assert!(s.may_erase("ERASE"));
        // Upper and lower case are the same here, as with a real stick.
        assert!(s.may_erase(" erase "));
    }

    #[test]
    fn the_page_of_the_demo_has_the_form_of_the_real_one_and_suggests_nothing() {
        let sticks = sample::sticks();
        let page = serde_json::to_value(page(&sticks)).unwrap();
        assert_eq!(page["list"].as_array().unwrap().len(), sticks.len());
        for field in ["id", "name", "size", "state", "note", "labels", "letter", "files", "examples"] {
            assert!(page["list"][0].get(field).is_some(), "{field}");
        }
        assert!(page.get("suggested").is_none());
        for stick in &sticks {
            let look = look(stick);
            assert_eq!(look.ask, !stick.may_erase(""));
        }
    }
}
