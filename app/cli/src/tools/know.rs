//! What is known already, so that an agent needs no search on the internet. Short on purpose: an agent pays for every word.

use super::{answer, Answer, Call, Given, Refused};
use hackbook_knowledge::{fact, look_up, topics, Fact, Sure};
use serde_json::{json, Value};

/// More than these only confuse. The others are named.
const WHOLE: usize = 3;
const NAMED: usize = 8;
const AT_ONCE: usize = 6;

pub const TOPICS: &[&str] = &[
    "apple-services", "bios", "bluetooth", "boot-layout", "cpu", "graphics", "input", "install", "macos", "network", "power", "sleep", "sound", "start", "storage", "tools", "usb",
];

fn whole(fact: &Fact) -> Value {
    json!({
        "id": fact.id, "title": fact.title, "counts_for": fact.when, "cause": fact.cause, "do": fact.steps, "do_not": fact.not, "check": fact.check,
        "sure": match fact.sure { Sure::Certain => "certain", Sure::Likely => "likely", Sure::Possible => "possible" },
        "as_of": fact.since, "source": fact.sources.first(),
        "careful": fact.careful.then_some("A step here can erase data, stop another system from starting or damage the BIOS. The person needs a backup, does it themselves, and says yes to each step."),
    })
}

pub fn named(fact: &Fact) -> Value {
    json!({ "id": fact.id, "title": fact.title })
}

pub fn run(given: &Given, _: &Call) -> Answer {
    const NOTE: &str = "Collected from guides, manuals and reports of other people, not tried on this PC. `possible` is one report. Check that `counts_for` fits this PC and macOS, and change one thing at a time. Settings can be changed with change_files; look at their value first with read_settings.";
    let ids = given.words("ids");
    if !ids.is_empty() {
        if ids.len() > AT_ONCE {
            return Err(Refused::new("These are too many", format!("Give at most {AT_ONCE} ids at once.")));
        }
        let (found, lost): (Vec<_>, Vec<_>) = ids.iter().map(|id| (id, fact(id))).partition(|(_, fact)| fact.is_some());
        let found: Vec<Value> = found.into_iter().filter_map(|(_, fact)| fact.map(whole)).collect();
        let lost: Vec<&String> = lost.into_iter().map(|(id, _)| id).collect();
        if found.is_empty() {
            return Err(Refused::new("There is no such fact", "Ask with `question` instead. The answer has the ids."));
        }
        return answer(json!({ "facts": found, "not_known": lost, "note": NOTE }));
    }
    let topic = given.text("topic");
    let Some(question) = given.text("question") else {
        return match topic {
            Some(topic) => answer(json!({ "topic": topic, "titles": hackbook_knowledge::facts().filter(|fact| fact.topic == topic).map(named).collect::<Vec<_>>(), "next": "Give the ids that fit as `ids`." })),
            None => answer(json!({ "topics": topics(), "next": "Give a line from the screen or a log, or a few words, as `question`." })),
        };
    };
    let found = look_up(question, topic);
    if found.is_empty() {
        return answer(json!({ "facts": [], "found": false, "next": "Nothing here fits. Try the exact line from the screen, or other words such as the name of the chip, in English and without `topic`. Say so if you then rely on something else." }));
    }
    answer(json!({
        "facts": found.iter().take(WHOLE).map(|fact| whole(fact)).collect::<Vec<_>>(),
        "also": found.iter().skip(WHOLE).take(NAMED).map(|fact| named(fact)).collect::<Vec<_>>(),
        "note": NOTE,
    }))
}

#[cfg(test)]
mod tests {
    use super::super::{tool, Stopper};
    use super::*;
    use std::sync::Arc;

    fn ask(given: Value) -> Answer {
        let call = Call { stop: Stopper::default(), show: Arc::new(|_, _| {}), patience: None };
        tool("look_up").unwrap().call(given.as_object().unwrap(), &call)
    }

    #[test]
    fn the_subjects_of_the_tool_are_those_of_the_facts() {
        assert_eq!(topics().into_keys().collect::<Vec<_>>(), TOPICS);
    }

    #[test]
    fn an_answer_is_short_and_says_how_sure_it_is() {
        let all = ask(json!({ "question": "OCB: StartImage failed - Already started" })).unwrap();
        assert_eq!(all["facts"][0]["id"], "already-started-windows");
        assert_eq!(all["facts"][0]["sure"], "likely");
        for question in ["black screen after update", "no sound", "laptop does not wake from sleep", "wifi missing on tahoe", "install next to windows on one drive"] {
            let all = ask(json!({ "question": question })).unwrap();
            assert!(all["facts"].as_array().is_some_and(|facts| (1..=WHOLE).contains(&facts.len())), "{question}: {all}");
            assert!(all.to_string().len() < 9_000, "{question}: {}", all.to_string().len());
        }
    }

    #[test]
    fn a_dangerous_step_is_marked() {
        let all = ask(json!({ "ids": ["remove-macos-separate-drive", "no-such-fact"] })).unwrap();
        assert!(all["facts"][0]["careful"].as_str().unwrap().contains("backup"));
        assert_eq!(all["not_known"], json!(["no-such-fact"]));
        assert!(ask(json!({ "ids": ["no-such-fact"] })).is_err());
        assert!(ask(json!({ "ids": ["a", "b", "c", "d", "e", "f", "g"] })).is_err());
    }

    #[test]
    fn nothing_found_is_said() {
        assert_eq!(ask(json!({ "question": "best pizza recipe in Naples" })).unwrap()["found"], false);
        assert!(ask(json!({})).unwrap()["topics"].is_object());
        assert!(ask(json!({ "topic": "usb" })).unwrap()["titles"].as_array().unwrap().len() > 5);
    }

    /// A setting that does not exist sends an agent on a search, and that is what this is against.
    #[test]
    fn every_setting_in_the_facts_exists() {
        let known: Vec<String> = hackbook_efi::setting_paths().map(|path| path.replace("/*", "")).collect();
        for fact in hackbook_knowledge::facts() {
            for text in fact.steps.iter().chain([&fact.title, &fact.cause, &fact.not, &fact.check]) {
                for word in text.split(|letter: char| !(letter.is_ascii_alphanumeric() || letter == '/')) {
                    let parts: Vec<&str> = word.trim_matches('/').split('/').collect();
                    if parts.len() < 3 || !["ACPI", "Booter", "Kernel", "Misc", "PlatformInfo", "UEFI"].contains(&parts[0]) {
                        continue;
                    }
                    let path = parts.join("/");
                    assert!(known.iter().any(|one| *one == path || one.starts_with(&format!("{path}/"))), "{}: {path}", fact.id);
                }
            }
        }
    }
}
