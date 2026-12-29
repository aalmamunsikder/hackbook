//! What an agent can do on a hackintosh that is running: the same as the area "Your Hackintosh" in the window. The rules
//! and the words are in `hackbook_desk::installed`.
//!
//! macOS asks for the password in a window of its own, and Apple can take a minute to answer. An agent does not wait that
//! long, so [`in_turn`] goes on in the background, and the same request finds the result.

use super::*;
use hackbook_desk::installed::{About, Do, Overview, Plan, Problem, Repair, State, Wish};
use hackbook_efi::Writing;

/// The id of the startup files that this Mac starts with.
pub const HERE: &str = "hackintosh";
/// What the person has to know about a change of these files.
pub(super) const COUNTS: &str = "They count from the next restart, and until then macOS runs as before. Only the person restarts, after saving their work. If macOS does not start then, their USB stick is the way back.";
/// Nobody wants to hear an old answer to a question that they have asked long ago.
const OLD: Duration = Duration::from_secs(60);
const PROBLEMS: &[&str] = &["sound", "sleep", "internet", "picture", "usb", "account", "windows", "clock"];
const CONFIRM: Field = field("confirm", Form::Text, "The code from the first call. Only after the person has said yes.");

pub const TOOLS: [Tool; 6] = [
    Tool {
        name: "check_hackintosh", title: "Check this hackintosh", looks: true, replaces: false, network: false,
        about: "Looks at the macOS that is running: what works, what does not, and what only the person can say. Start here on a running hackintosh. Needs no password. Ask the person the questions in `ask_the_person`, and give each answer to tell_result.",
        fields: &[], run: check_hackintosh,
    },
    Tool {
        name: "check_updates", title: "Check for updates", looks: true, replaces: false, network: true,
        about: "Says which updates of OpenCore, its drivers and macOS fit this hackintosh, and where it is better to wait. OpenCore and drivers have the `changes` for change_files. An update of macOS is only for the person: Hackbook never starts one, and you don't either. `before_macos` says what should be ready before that. Asks Apple, so it can take a minute.",
        fields: &[], run: check_updates,
    },
    Tool {
        name: "find_repair", title: "Find the reason of a problem", looks: true, replaces: false, network: false,
        about: "Looks for the reason of one problem of a running hackintosh in what macOS says, and gives the next single thing to try, what the person can do, and what was tried already. Try one thing at a time. After a change it says what to ask the person, and what comes after their yes.",
        fields: &[
            needed("problem", Form::OneOf(PROBLEMS), "sound: there is none. sleep: it wakes up by itself or does not wake up. internet: Wi-Fi or Bluetooth. picture: it is slow. usb: a socket does nothing. account: Messages does not sign in. windows: Windows starts by itself. clock: the clock is wrong in Windows."),
            field("does_not_wake", Form::Switch, "Only for sleep, and only if the person says that this PC does not wake up after a sleep. macOS can't see that."),
        ],
        run: find_repair,
    },
    Tool {
        name: "make_repair", title: "Make a repair", looks: false, replaces: true, network: false,
        about: "Makes one repair that find_repair offers. A change of the startup files goes on the USB stick first if it is plugged in, and else on the drive. The first call changes nothing, says what would change and where, and gives a code. After the person's yes, send the same request with the code as `confirm`. macOS may ask the person for the password. Nothing restarts by itself: ask the person to do that, and to say later if it helped.",
        fields: &[
            needed("problem", Form::OneOf(PROBLEMS), "The same as in find_repair."),
            needed("what", Form::Text, "The `what` of a repair from find_repair, such as `stayAsleep` or `sound:11`. onTheDrive makes the change that helped on the stick also on the drive. That is the answer after a yes, in place of tell_result."),
            CONFIRM,
        ],
        run: make_repair,
    },
    Tool {
        name: "tell_result", title: "Tell what works", looks: false, replaces: true, network: false,
        about: "Gives Hackbook the answer of the person: whether a repair helped, or whether something works that only they can see. Never answer for them. After a no, a change that did not help is taken back. If a change that is only on the stick helped, use make_repair with onTheDrive instead. The first call saves nothing and gives a code. After the person's yes, send the same request with the code as `confirm`.",
        fields: &[
            needed("about", Form::OneOf(&["sound", "account", "start", "sleep", "windows"]), "sound: they hear music. account: messages arrive. start: macOS starts without the stick. sleep: the repair for sleep. windows: OpenCore comes before Windows."),
            needed("works", Form::Switch, "What the person says: true if it works now."),
            CONFIRM,
        ],
        run: tell_result,
    },
    Tool {
        name: "copy_files", title: "Copy between stick and drive", looks: false, replaces: true, network: false,
        about: "Brings the USB stick and the drive of a running hackintosh to the same startup files. To the drive only if macOS was started from the stick, with the files that are on it now. The files from before are kept. Two things differ on purpose: the start menu of the stick waits for ever and the one of the drive 20 seconds, and only the stick writes start logs. Other values stay as they are. If the start menu or the full start logs are switched off on the drive, the stick is without them too, and the plan says so. look_at_files with `hackintosh` says if anything else differs. The first call copies nothing and gives a code. After the person's yes, send the same request with the code as `confirm`.",
        fields: &[needed("to", Form::OneOf(&["stick", "drive"]), "Where the files go."), CONFIRM],
        run: copy_files,
    },
];

/// One for the whole program, so that nobody types the password twice for the same thing.
pub fn home() -> Option<&'static Home> {
    static HOME: OnceLock<Option<Home>> = OnceLock::new();
    HOME.get_or_init(Home::open).as_ref()
}

pub(super) fn elsewhere(name: &str) -> Refused {
    Refused::new("This works only on a running hackintosh", format!("`{name}` needs macOS. Connect the agent in the Hackbook of that Mac, under Settings, AI agents. To repair the startup files from here, connect the USB stick and use look_at_files with its path."))
}

fn here(name: &str) -> Result<&'static Home, Refused> {
    home().ok_or_else(|| elsewhere(name))
}

// Work that waits for somebody.

type Slot = (Mutex<Option<(Answer, Instant)>>, Condvar);

struct Turn {
    /// The request. Only the same one gets the result.
    key: String,
    looks: bool,
    stop: Stopper,
    slot: Arc<Slot>,
}

impl Turn {
    fn begin(tool: &'static Tool, given: &Map<String, Value>, call: &Call, key: String) -> Turn {
        let turn = Turn { key, looks: tool.looks, stop: Stopper::default(), slot: Arc::default() };
        let (slot, given) = (Arc::clone(&turn.slot), given.clone());
        let call = Call { stop: turn.stop.clone(), show: Arc::clone(&call.show), patience: None };
        std::thread::spawn(move || {
            let broken = |_| Err(Refused::new("Something went wrong", "Look at the hackintosh again before you go on."));
            let result = catch_unwind(AssertUnwindSafe(|| tool.work(&given, &call))).unwrap_or_else(broken);
            *locked(&slot.0) = Some((result, Instant::now()));
            slot.1.notify_all();
        });
        turn
    }

    fn is_over(&self) -> bool {
        locked(&self.slot.0).is_some()
    }

    /// The result of a change is kept until somebody asks for it, because it says what has happened.
    fn is_old(&self) -> bool {
        self.looks && locked(&self.slot.0).as_ref().is_some_and(|(_, at)| at.elapsed() > OLD)
    }
}

static TURN: Mutex<Option<Turn>> = Mutex::new(None);

/// Waits for the result. Nothing if the time is over before that.
fn wait(slot: &Slot, call: &Call, end: Instant) -> Result<Option<Answer>, Refused> {
    let mut now = locked(&slot.0);
    loop {
        if let Some((answer, _)) = &*now {
            return Ok(Some(answer.clone()));
        }
        if call.stop.is_stopped() {
            return Err(Refused::new("Stopped", "Look at the hackintosh again before you go on."));
        }
        let Some(left) = end.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) else { return Ok(None) };
        now = slot.1.wait_timeout(now, left.min(Duration::from_millis(200))).map_or_else(|error| error.into_inner().0, |(now, _)| now);
    }
}

/// One at a time, so that there is never a second window that asks for the password.
pub(super) fn in_turn(tool: &'static Tool, given: &Map<String, Value>, call: &Call, patience: Duration) -> Answer {
    let (key, end) = (json!([tool.name, given]).to_string(), Instant::now() + patience);
    let slot = loop {
        let other = {
            let mut turn = locked(&TURN);
            match &*turn {
                Some(now) if now.key == key && !now.is_old() => {
                    let stop = now.stop.clone();
                    call.stop.with(move || stop.stop());
                    break Arc::clone(&now.slot);
                }
                Some(now) if !now.is_over() => Arc::clone(&now.slot),
                _ => {
                    let new = Turn::begin(tool, given, call, key.clone());
                    let (stop, slot) = (new.stop.clone(), Arc::clone(&new.slot));
                    call.stop.with(move || stop.stop());
                    *turn = Some(new);
                    break slot;
                }
            }
        };
        if wait(&other, call, end)?.is_none() {
            return Err(Refused::new("Another request still waits", "macOS may ask the person for the password in its own window. Send the request from before again to get its result. This one did nothing."));
        }
    };
    let Some(answer) = wait(&slot, call, end)? else {
        return self::answer(json!({
            "still_waiting": true,
            "why": "Hackbook waits for macOS. If a window asks for the password, only the person can answer it there.",
            "next": "Ask the person to look for that window. They can also close it. Never ask for the password yourself. Then send exactly the same request again to get the result.",
        }));
    };
    let mut turn = locked(&TURN);
    if turn.as_ref().is_some_and(|now| Arc::ptr_eq(&now.slot, &slot)) {
        *turn = None;
    }
    answer
}

/// Nobody is there any more. A password that nobody has typed is not waited for, but files are never left half written.
pub fn stop_turn(most: Duration) {
    if let Some(turn) = &*locked(&TURN) {
        turn.stop.stop();
    }
    let end = Instant::now() + most;
    while Writing::is_going_on() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
}

// What macOS says.

/// The window names its own buttons and pages. The person who talks to an agent does not see them.
const WINDOW: [(&str, &str); 17] = [
    ("If it did not help, Undo brings", "If it did not help, undoNoHibernation brings"),
    ("Some settings are on again. Undo brings", "Some settings are on again. undoNoHibernation brings"),
    ("and Undo brings them back", "and undoNoHibernation brings them back"),
    ("Turn it on again and open Hackbook. It then asks if the change helped.", "Turn it on again, come back here and say how it went."),
    ("Then look here again.", "Then say here how it went."),
    ("Choose It Did Not Help. Hackbook then brings the settings from before back and shows what to try next.", "Say so here. tell_result with `works` false then brings the settings from before back, and gives what to try next."),
    ("Choose It Does Not Wake Up. Hackbook then shows what can help.", "Say so here. find_repair with `does_not_wake` then gives what can help."),
    ("If you plug it in and open this page again, Hackbook tries the change there first.", "If you plug it in and say so here before the change is made, it goes there first."),
    ("Choose Open the Editor below. macOS asks for your password.", "look_at_files with `hackintosh` does it, and macOS asks for the password."),
    ("Then open Hackbook again.", "Then come back here."),
    ("Look under Updates.", "check_updates looks for newer ones."),
    ("If it helped, open Backups here and choose Copy to the Drive. If that is not there,", "If it helped, copy_files with `to` drive brings them there. If that does not work,"),
    ("Open Backups and choose the files that you want to go back to.", "look_at_files with `hackintosh`, or with the path of the stick, has the earlier versions, and restore_files goes back to one of them."),
    ("Open Backups once, and Hackbook makes a copy.", "look_at_files with `hackintosh` makes a copy."),
    ("Start from it once, and open Hackbook.", "Start from it once, and come back here."),
    ("The page now shows where the change would go.", "find_repair now says where the change would go."),
    ("plug the drive in, open the files again and choose “Earlier versions”.", "plug the drive in, and restore_files brings an earlier version back."),
];

pub(super) fn in_a_talk(text: &str) -> String {
    WINDOW.iter().fold(text.to_owned(), |text, (window, talk)| text.replace(window, talk))
}

/// An answer in which nobody is sent to a button.
fn told(mut data: Value) -> Answer {
    fn each(data: &mut Value) {
        match data {
            Value::String(text) => *text = in_a_talk(text),
            Value::Array(list) => list.iter_mut().for_each(each),
            Value::Object(map) => map.values_mut().for_each(each),
            _ => {}
        }
    }
    each(&mut data);
    answer(data)
}

/// The same steps as "How..." on the page Startup.
const WITHOUT_STICK: [(&str, &str); 4] = [
    ("Open the USB stick in the Finder", "It is on the left side of the window."),
    ("Double-click Start without the stick", "It copies the files and checks them. macOS asks for your password."),
    ("Is Windows or Linux on the same drive?", "Then open Hackbook there once. Under After Installing, it adds macOS to the start list of this PC."),
    ("Take the stick out and restart", "Keep it in a safe place. It is your way back."),
];

fn without_stick() -> Value {
    json!({
        "steps_for_the_person": WITHOUT_STICK.iter().map(|(title, detail)| json!({ "title": title, "detail": detail })).collect::<Vec<_>>(),
        "or": "If the drive has startup files already and macOS was started from the stick, copy_files with `to` drive does the same. It says so if it can't.",
    })
}

/// What the person has to be asked, in the words of the window.
fn question(id: &str) -> Option<&'static str> {
    Some(match id {
        "sound" => "Play any song in macOS. Do you hear it?",
        "account" => "Open Messages in macOS and send one to yourself. Does it arrive?",
        "start" => "Shut down, take out the stick and turn the PC on again. Does macOS start without the stick?",
        _ => return None,
    })
}

fn check_hackintosh(_: &Given, _: &Call) -> Answer {
    let home = here("check_hackintosh")?;
    // The person may have changed something, so a password can be asked for once more.
    let Overview { macos, specs, facts, title, text, rows, works, news, .. } = home.look_without_names();
    let parts: Vec<_> = rows.iter().map(|row| {
        let id = value(&row.id);
        let open = row.state == State::Open;
        json!({
            "part": id, "name": row.title, "what": row.detail,
            "state": match row.state { State::Good => "works", State::Bad => "does not work", State::Open => "nobody knows yet" },
            "ask_the_person": id.as_str().filter(|id| open && (*id == "sound" || row.act.is_none())).and_then(question),
            "how": (id == "start" && row.act.is_some()).then(without_stick),
        })
    }).collect();
    let problems: Vec<_> = home.tiles().iter().map(|tile| json!({ "problem": tile.id, "name": tile.title, "what": tile.detail, "seen_by_hackbook": tile.found })).collect();
    let facts: Map<String, Value> = facts.into_iter().map(|(name, value)| (name.to_owned(), value.into())).collect();
    told(json!({
        "macos": macos, "pc": specs, "facts": facts, "result": title, "about": text, "count": works, "news": news, "parts": parts, "problems": problems,
        "next": "Ask the person what they notice. Then find_repair with that problem, one at a time. Problems that Hackbook has seen come first.",
    }))
}

fn check_updates(_: &Given, call: &Call) -> Answer {
    let home = here("check_updates")?;
    home.look_again();
    let desk = Desk::default();
    // Only if nobody has to type a password for it.
    if home.can_open() {
        home.open_files(&desk)?;
    }
    (call.show)(0.2, "Asking Apple");
    let all = home.updates(&desk);
    let list = |items: &[hackbook_desk::installed::Item]| items.iter().map(|item| {
        let act = value(&item.act);
        let change = match act.as_str() {
            Some("openCore") => Some("updateOpenCore"),
            Some("drivers") => Some("updateDrivers"),
            _ => None,
        };
        json!({
            "title": item.title, "text": item.text, "state": item.state.map(|(words, _)| words), "more": item.more,
            "repair": change.map(|kind| json!({ "files": HERE, "changes": [{ "do": kind }] })),
            "by_the_person": (act == "ready").then_some("In System Settings, under General, Software Update. First look at `before_macos`."),
        })
    }).collect::<Vec<_>>();
    let ready: Vec<_> = home.ready().iter().map(|line| json!({ "what": line.title, "text": line.at.map_or_else(|| line.text.clone(), |at| format!("{} {}.", line.text, home.day(at))), "ready": line.done.map_or("ask the person", |done| if done { "yes" } else { "no" }) })).collect();
    told(json!({
        "result": all.title, "for_this_pc": list(&all.ready), "newer_macos": list(&all.newer), "before_macos": ready,
        "not_read": (!desk.is_open()).then_some("The startup files are closed, so nobody has looked at the drivers in them. look_at_files with `hackintosh` opens them, and macOS may ask the person for the password. Then ask for the updates again."),
        "note": "`repair` goes to change_files as it is. Update OpenCore before macOS, restart, and see if everything works. Hackbook never starts an update of macOS.",
    }))
}

/// Where the person finds a page of System Settings.
fn settings(page: &str) -> &'static str {
    match page {
        "energy" => "System Settings, Energy Saver. On a laptop it is Battery, then Options.",
        "sound" => "System Settings, Sound, Output.",
        "network" => "System Settings, Wi-Fi and Bluetooth.",
        _ => "System Settings, Displays.",
    }
}

fn said(home: &Home, view: &Repair) -> Value {
    let card = |card: &hackbook_desk::installed::Card| {
        let place = match &card.act {
            Do::Settings { page } => Some(settings(page)),
            Do::Patcher => Some("The app OpenCore-Patcher in the folder Applications."),
            _ => None,
        };
        let warning = if let Do::Hibernation { warning, .. } = &card.act { *warning } else { None };
        // Two buttons have only one word, and the page around them says the rest.
        let on = match card.button {
            "Put on the Stick..." => Some(view.goes.as_ref().and_then(|goes| goes.name.clone()).map_or("the USB stick".to_owned(), |name| format!("the USB stick {name}"))),
            "Change the Files..." => Some(view.goes.as_ref().and_then(|goes| goes.name.clone()).map_or("the drive with macOS".to_owned(), |name| format!("the drive {name}"))),
            _ => None,
        };
        json!({ "what": card.act.id(), "title": card.title, "text": card.text, "goes_on": on, "warning": warning, "by_the_person": place })
    };
    // The way back is always there, but it is not the next thing to try.
    let (undo, mut cards): (Vec<_>, Vec<_>) = view.cards.iter().partition(|card| card.act == Do::Undo);
    // While there is a question, its answer comes first. The change on the drive is what comes after a yes.
    let after_yes = cards.iter().position(|card| view.asks && card.act == Do::Drive).map(|at| cards.remove(at));
    let next = (!cards.is_empty() && !view.asks).then(|| cards.remove(0));
    let late = view.drive && !view.cards.iter().any(|card| card.act == Do::Drive);
    let ask = if view.waits {
        Some("Nothing yet. It has to sleep for a night first.".to_owned())
    } else if view.asks && view.settings {
        let no_night = if view.night.is_empty() { "macOS has not written down a long sleep since the change. Ask first if the PC slept for a night after it. If not, there is nothing to answer yet. If it did: " } else { "" };
        Some(format!("{no_night}Did it wake up as it should? Give the answer to tell_result. A restart says nothing about this change, only a night of sleep does."))
    } else if after_yes.is_some() {
        Some("Did the change help? If yes, make the repair onTheDrive: that is the answer too. If no, give that to tell_result.".into())
    } else if view.asks {
        Some("Did the change help? Give the answer to tell_result, but only after a start with the change.".into())
    } else if view.said_no {
        Some(if late { "Does it work after all? Then it is only on the stick, and the repair onTheDrive brings it to the drive." } else { "Does it work after all? Then give that to tell_result." }.into())
    } else if view.no_wake {
        Some("Does it not wake up after a sleep? macOS can't see that. Then call this again with does_not_wake.".into())
    } else {
        None
    };
    json!({
        "problem": view.id, "result": view.title, "text": view.text,
        "last_sleep_was": (!view.night.is_empty()).then_some(view.night_title), "last_sleep": view.night.iter().map(|moment| json!({ "at": moment.at, "what": moment.title, "why": moment.detail, "nobody_was_there": moment.alone.then_some(true) })).collect::<Vec<_>>(),
        "slept": view.slept, "after_a_yes": after_yes.map(card), "next": next.map(card), "other_ways": cards.into_iter().map(card).collect::<Vec<_>>(), "way_back": undo.into_iter().map(card).collect::<Vec<_>>(),
        "steps_for_the_person": view.steps, "notes": view.notes.iter().map(|note| format!("{}. {}", note.title, note.text)).collect::<Vec<_>>(),
        "ask_the_person": ask, "tried": home.tried(view.id),
    })
}

fn find_repair(given: &Given, _: &Call) -> Answer {
    let home = here("find_repair")?;
    let Some(problem) = given.known::<Problem>("problem") else { return Err("The problem is missing.".to_owned().into()) };
    let no_wake = given.switch("does_not_wake") == Some(true);
    if no_wake && problem != Problem::Sleep {
        return Err(Refused::new("The request is not right", "`does_not_wake` belongs only to the problem sleep."));
    }
    home.look_again();
    let mut all = said(home, &home.repair_page(problem, no_wake));
    all["how"] = "`what` goes to make_repair with the same problem. Without `what`, only the person can do it. Try only one thing, and ask if it helped before the next one.".into();
    told(all)
}

// What changes something.

/// The files are other ones now, and the change of a repair can be gone with that.
pub(super) fn files_changed() {
    if let Some(home) = home() {
        home.forget_gone();
    }
}

/// How the last change of the files on the stick or on the drive can be undone.
fn undo(home: &Home, stick: Option<bool>) -> Option<String> {
    let (folder, version) = home.copy_before(stick?)?;
    Some(format!("restore_files with `files` {} and the version {version}", folder.map_or_else(|| HERE.to_owned(), |folder| folder.display().to_string())))
}

/// Does it with the code. Otherwise it only shows what would happen.
fn deed(home: &'static Home, wish: &Wish, given: &Given, call: &Call) -> Result<Result<Plan, Value>, Refused> {
    home.look_again();
    let plan = home.plan(wish)?;
    if given.text("confirm") == Some(&plan.code) {
        // The password can take long, and nobody may wait for this any more.
        if call.stop.is_stopped() {
            return Err(Refused::new("Stopped", "Nothing was changed."));
        }
        home.act(&plan)?;
        return Ok(Ok(plan));
    }
    Ok(Err(json!({
        "done": false, "why": given.text("confirm").map(|_| "The code does not fit any more, because something is different now, or it was used already. It works only once. Show this to the person again."),
        "title": plan.title, "text": plan.text, "goes_on": plan.place, "changes": plan.changes, "tell_the_person": plan.know,
        "password": plan.password.then_some("macOS asks the person for the password in its own window. Tell them before."),
        "confirm": plan.code, "next": "Nothing is changed yet. Show this to the person in your own words. After their yes, send the same request with this code as `confirm`.",
    })))
}

const RESTART: &str = "Nothing restarts by itself. The person saves their work, and restarts when they want.";

fn make_repair(given: &Given, call: &Call) -> Answer {
    let home = here("make_repair")?;
    let Some(problem) = given.known::<Problem>("problem") else { return Err("The problem is missing.".to_owned().into()) };
    let what = given.text("what").unwrap_or_default();
    let plan = match deed(home, &Wish::Repair { problem, what: what.to_owned() }, given, call)? {
        Ok(plan) => plan,
        Err(ask) => return told(ask),
    };
    home.look_again();
    if plan.ends_the_repair() {
        // A new search for a reason would offer the next change to somebody who has just said that it works.
        return told(json!({
            "done": true, "result": "The drive has the change too.", "note": RESTART, "to_undo_it": undo(home, plan.stick),
            "tell_the_person": format!("Take the stick out and restart.{} Keep the stick in a safe place.", if problem == Problem::Windows { " Tap F8, F11 or F12 when the PC turns on, and choose the drive with macOS once." } else { "" }),
            "next": "Hackbook remembers that this works now. Change nothing more for it.",
        }));
    }
    let now = said(home, &home.repair(problem));
    if plan.is_about_settings() {
        let back = what == "undoNoHibernation";
        return told(json!({
            "done": true, "result": if back { "The settings from before are back." } else { "It is changed, and the settings from before are kept." },
            "note": if back { "They count at once, without a restart." } else { "It counts at once, without a restart. Only a night of sleep shows if it helps. The person decides when, and saves their work first." },
            "to_undo_it": (!back).then_some("make_repair with the problem sleep and `what` undoNoHibernation"), "now": now,
        }));
    }
    // Numbers for the sound stay in the files after a no, until the next one takes their place.
    let undo = if problem == Problem::Sound { undo(home, plan.stick) } else { Some(format!("tell_result about {} with `works` false. That works before the restart too", given.text("problem").unwrap_or_default())) };
    told(json!({ "done": true, "result": "It is changed. The files from before are kept.", "note": RESTART, "to_undo_it": undo, "now": now }))
}

fn tell_result(given: &Given, call: &Call) -> Answer {
    let home = here("tell_result")?;
    let (Some(about), Some(works)) = (given.known::<About>("about"), given.switch("works")) else { return Err("The answer is missing.".to_owned().into()) };
    let plan = match deed(home, &Wish::Tell { about, works }, given, call)? {
        Ok(plan) => plan,
        Err(ask) => return told(ask),
    };
    home.look_again();
    // After settings that did not help, the person has said that the PC does not wake up.
    let page = |problem| if plan.is_about_settings() { home.repair_page(problem, true) } else { home.repair(problem) };
    let next = match given.known::<Problem>("about") {
        _ if works => None,
        Some(problem) => Some(said(home, &page(problem))),
        None => Some(without_stick()),
    };
    told(json!({ "done": true, "result": "Hackbook remembers the answer.", "note": plan.place.map(|_| format!("The startup files from before the change are back. {COUNTS}")), "next": next }))
}

fn copy_files(given: &Given, call: &Call) -> Answer {
    let home = here("copy_files")?;
    let wish = if given.text("to") == Some("drive") { Wish::Drive } else { Wish::Stick };
    match deed(home, &wish, given, call)? {
        Ok(plan) => told(json!({ "done": true, "result": "Both have the same startup files now, but for the wait in the start menu and the start log, which are different on a stick and on a drive. The ones from before are kept on this PC.", "note": RESTART, "to_undo_it": undo(home, plan.stick) })),
        Err(ask) => told(ask),
    }
}

// The startup files of this Mac, for the tools that work with files.

/// Opens them like the window. macOS asks for the password only if they are closed, and they stay open until the next restart.
pub(super) fn open_here(home: &Home, desk: &Desk) -> Result<Option<Frame>, Refused> {
    let failure = match home.open_files(desk) {
        Ok(frame) => return Ok(Some(frame)),
        Err(failure) if failure.kind == FailureKind::NoPassword => return Err(failure.into()),
        Err(failure) => failure,
    };
    // Damaged settings have earlier versions. Only if the partition is open: nobody is asked for the password twice.
    match home.can_open().then(|| home.folder_of_files().ok()).flatten().and_then(|folder| desk.open_folder(&folder).ok()).and_then(|opened| opened.broken) {
        Some(_) => Ok(None),
        None => Err(failure.into()),
    }
}

/// What the page Backups shows, for look_at_files.
pub(super) fn backups(home: &Home, desk: &Desk, all: &mut Value) -> Result<(), Refused> {
    let (kept, versions) = (home.backups(desk)?, desk.versions()?);
    let list = kept.list.iter().filter_map(|one| {
        let id = one.id.as_ref()?;
        let when = versions.iter().find(|version| version.id == *id).map(|version| &version.when);
        Some(json!({ "version": id, "what": one.title, "when": when, "macos_has_started_with_it": one.started }))
    });
    all["earlier_versions"] = list.collect();
    all["macos_has_started_with_these"] = value(&kept.list.first().and_then(|one| one.started));
    all["usb_stick"] = value(&kept.stick.as_ref().map(|stick| json!({ "name": stick.name, "same_files": stick.same, "macos_was_started_from_it": stick.started })));
    all["note"] = "restore_files goes back to an earlier version, and copy_files brings the stick and the drive to the same files. A change counts from the next restart, and only the person restarts.".into();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESK: [&str; 6] = [include_str!("../../../desk/src/installed.rs"), include_str!("../../../desk/src/installed/hibernate.rs"), include_str!("../../../desk/src/installed/repairs.rs"),
        include_str!("../../../desk/src/installed/updates.rs"), include_str!("../../../desk/src/installed/files.rs"), include_str!("../../../engine/efi/src/save.rs")];

    /// A new sentence that sends somebody to a button must not reach an agent without its other words.
    #[test]
    fn nobody_is_sent_to_a_button_that_they_do_not_see() {
        for (window, talk) in WINDOW {
            assert!(DESK.iter().any(|text| text.contains(window)), "nobody says this any more: {window}");
            assert_eq!(in_a_talk(talk), talk);
        }
        for text in DESK {
            // `status` is the line at the bottom of the window, and no agent gets it.
            for line in text.split("#[cfg(test)]\nmod tests").next().unwrap().lines().filter(|line| !line.trim_start().starts_with("//") && !line.contains("status: Some(") && line.contains('"')) {
                let line = in_a_talk(line);
                for word in ["Choose It ", "Backups and", "Backups once", "Backups here", "Undo brings", "this page", "Open the Editor", "The page", "under Updates", "and open Hackbook", "Earlier versions"] {
                    assert!(!line.contains(word), "{word}: {line}");
                }
            }
        }
    }

    #[test]
    fn the_steps_without_the_stick_are_those_of_the_window() {
        let window = include_str!("../../../ui/js/pages/area.js");
        for (title, detail) in WITHOUT_STICK {
            assert!(window.contains(&format!("{{ title: \"{title}\", detail: \"{detail}\" }}")), "{title}");
        }
    }
}
