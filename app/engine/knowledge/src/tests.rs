use super::*;

fn first(question: &str) -> &'static str {
    look_up(question, None).first().map_or("", |fact| &fact.id)
}

fn among(question: &str, id: &str) -> bool {
    look_up(question, None).iter().take(3).any(|fact| fact.id == id)
}

#[test]
fn every_fact_has_what_an_agent_needs() {
    let all: Vec<Fact> = serde_json::from_str(FACTS).unwrap();
    assert!(all.len() > 600);
    let mut ids = BTreeSet::new();
    for fact in &all {
        assert!(ids.insert(&fact.id), "{}", fact.id);
        assert!(!fact.title.is_empty() && fact.title.chars().count() <= 100, "{}", fact.id);
        assert!(!fact.signs.is_empty() && !fact.steps.is_empty() && fact.steps.iter().all(|step| !step.trim().is_empty() && step.chars().count() <= 220), "{}", fact.id);
        assert!(!fact.sources.is_empty() && fact.sources.iter().all(|page| page.starts_with("https://")), "{}", fact.id);
    }
}

/// No fact is lost behind others: its own title and its own signs lead to it.
#[test]
fn every_fact_is_found_by_its_own_title() {
    let lost: Vec<&str> = facts().filter(|fact| !look_up(&fact.title, None).iter().take(3).any(|found| found.id == fact.id)).map(|fact| fact.id.as_str()).collect();
    assert!(lost.is_empty(), "{lost:?}");
}

#[test]
fn a_question_that_has_nothing_to_do_with_it_finds_nothing() {
    for question in ["", "   ", "???", "the and of", "how do I bake sourdough bread", "best pizza recipe in Naples", "translate this poem into French", "quarterly tax return deadline"] {
        assert!(look_up(question, None).is_empty(), "{question}: {:?}", look_up(question, None).iter().map(|fact| &fact.id).collect::<Vec<_>>());
    }
}

/// As people and logs say it, and not as the facts do.
#[test]
fn real_questions_find_their_answer() {
    let cases = [
        ("OCB: StartImage failed - Already started", "already-started-windows"),
        ("my screen stays black for minutes on the laptop since the update to 15.8.2, brightness can't be changed", "backlight-fix-broken-26-7"),
        ("windows is gone from the boot menu after I added ubuntu to BlessOverride", "windows-vanished-blessoverride"),
        ("blue screen 0xc0000225 when I start without the stick", "windows-0xc0000225"),
        ("MediaKit reports not enough space on device for requested operation", "esp-too-small-mediakit"),
        ("About This Mac crashes after some hours", "restrictevents-cpuname-crash"),
        ("how to update opencore", "update-opencore-steps"),
        ("sleep wakes immediately", "sleep-instant-wake-reason"),
        ("no sound after installing tahoe", "sound-tahoe-applehda-gone"),
        ("wifi AX200 not working sonoma", "wifi-intel-which-driver"),
        ("dell optiplex 7050", "pc-optiplex-7050"),
        ("OC: Failed to load configuration", "failed-to-load-config"),
        ("stuck at 2 minutes remaining", "installer-2-minutes-remaining"),
    ];
    for (question, id) in cases {
        assert!(among(question, id), "{question}: {:?}", look_up(question, None).iter().take(5).map(|fact| &fact.id).collect::<Vec<_>>());
    }
    assert_eq!(first("OCB: StartImage failed - Already started"), "already-started-windows");
}

#[test]
fn a_subject_leaves_the_others_out() {
    assert!(topics().len() > 10);
    assert!(look_up("black screen", Some("graphics")).iter().all(|fact| fact.topic == "graphics"));
    assert!(look_up("black screen", Some("no such subject")).is_empty());
}

/// A whole log as a question is no reason to hang or to stop.
#[test]
fn a_very_long_question_is_no_trouble() {
    let long = "IOKit Daemon (kernelmanagerd) stall[0], (60s): 'AppleACPICPU' ".repeat(20_000);
    let _ = look_up(&long, None);
    let _ = look_up(&"\u{202e}\u{0}é漢字 ".repeat(5_000), None);
}

/// Beside a log only what the log really says.
#[test]
fn a_line_of_a_log_leads_only_to_what_it_names() {
    assert_eq!(by_sign("00:010 OCB: StartImage failed - Already started").map(|fact| fact.id.as_str()), Some("already-started-windows"));
    for line in ["", "00:100 00:040 OCB: Showing menu...", "00:060 00:046 OC: Driver HfsPlus.efi at 1 cannot be found!", "00:010 00:010 OC: Loaded configuration of 39184 bytes", "07:000 01:500 OC: Prelinked status - Success"] {
        assert!(by_sign(line).is_none(), "{line}: {:?}", by_sign(line).map(|fact| &fact.id));
    }
}
