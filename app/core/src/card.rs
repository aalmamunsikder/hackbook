//! "Tell Others How It Went": a few lines about this PC that the person can make public. A [`Card`] has a fixed list of
//! fields, and none of them is copied from the PC as it is: names of parts go through [`named`], which keeps only words
//! and model numbers that it knows the shape of. So a serial number, a path or the name of a person can't slip in with them.
//!
//! Nothing is sent from here. [`Card::address`] opens the form of the public website with the lines filled in, and
//! the person sends it there or not. GitHub fills in the fields of a form by their ids:
//! <https://docs.github.com/en/communities/using-templates-to-encourage-useful-issues-and-pull-requests/syntax-for-githubs-form-schema>

use crate::after::Id;
use crate::pc::Pc;
use crate::versions::Release;
use hackbook_types::{Gpu, HardwareProfile};
use serde::{Deserialize, Serialize};

/// The form for a real PC: `.github/ISSUE_TEMPLATE/real-pc.yml`.
const FORM: &str = "https://github.com/aalmamunsikder/hackbook/issues/new?template=real-pc.yml";
/// Windows hands an address over only up to 2083 characters, and GitHub answers very long ones with an error.
const LONGEST: usize = 2000;
/// Characters of the two fields that the person can type into.
pub const PC_LENGTH: usize = 60;
pub const LAST_LENGTH: usize = 100;
const TAKEN_OUT: &str = "[taken out]";

/// How far a start came, in the words of the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HowFar {
    Runs,
    Installer,
    Text,
    Menu,
    NoMenu,
}

impl HowFar {
    pub const ALL: [HowFar; 5] = [HowFar::Runs, HowFar::Installer, HowFar::Text, HowFar::Menu, HowFar::NoMenu];

    pub const fn sentence(self) -> &'static str {
        match self {
            HowFar::Runs => "macOS is installed and runs",
            HowFar::Installer => "The installer started",
            HowFar::Text => "It stopped while text was running",
            HowFar::Menu => "The start menu came, but no further",
            HowFar::NoMenu => "The start menu did not come",
        }
    }

    /// By the stages of the page "Why it stopped": so many were passed. The third one is the start menu.
    pub const fn passed(stages: usize) -> HowFar {
        match stages {
            0..=2 => HowFar::NoMenu,
            3 => HowFar::Menu,
            _ => HowFar::Text,
        }
    }
}

/// What can stand in "Tried so far": the names that the page after a stop gives to its changes, in
/// `desk/src/why/screen.rs`. Anything else is left out, so a drive or a person can't get in with them.
const CHANGES: [&str; 18] = [
    "The driver for the clocks",
    "Other startup settings",
    "One more startup setting",
    "Fewer changes to the memory",
    "Letting macOS read the processor by itself",
    "Hiding the VT-d table",
    "Another place for the parts in memory",
    "Other settings for the Intel graphics",
    "Starting without the white text",
    "Above 4G Decoding",
    "Turning CSM off",
    "Waiting",
    "Unplugging other things",
    "Another USB socket",
    "The automatic USB map",
    "XHCI Hand-off",
    "The drive mode AHCI",
    "Another socket for the screen",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    Works,
    Look,
    Fails,
    Open,
}

/// How one part of macOS does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    title: &'static str,
    said: Said,
    more: Option<&'static str>,
}

/// The start of a sentence on the page Overview, and what the card says. The sentences there can name a drive.
const KNOWN: [(&str, &str); 5] = [
    ("It woke up by itself", "it wakes up by itself"),
    ("There are more than macOS can use", "there are more than macOS can use"),
    ("The graphics driver is missing", "the graphics driver is missing"),
    ("The update took the graphics driver away", "an update took the graphics driver away"),
    ("It still needs the stick", "it still needs the stick"),
];

impl Answer {
    /// The person has tried it, or not yet.
    pub fn told(title: &'static str, works: Option<bool>) -> Answer {
        Answer { title, said: works.map_or(Said::Open, |works| if works { Said::Works } else { Said::Fails }), more: None }
    }

    /// Hackbook has looked in macOS. `sentence` only chooses the words, it is never copied.
    pub fn seen(id: Id, title: &'static str, works: Option<bool>, sentence: &str) -> Answer {
        let more = KNOWN.iter().find(|(start, _)| works == Some(false) && sentence.starts_with(start)).map(|(_, words)| *words);
        let said = match works {
            // Both work, only not as well as they could.
            Some(false) if matches!(id, Id::Sleep | Id::Usb) => Said::Look,
            _ => return Answer { more, ..Answer::told(title, works) },
        };
        Answer { title, said, more }
    }
}

/// One line, as the sheet shows it and as it becomes public.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    /// Also the id of the field in the form.
    pub id: &'static str,
    pub label: &'static str,
    pub value: String,
    /// The person can type something else, up to so many characters.
    pub edit: Option<usize>,
    /// Hackbook does not know it, or only from a log that ends early, so the person can choose one of these.
    pub choices: Vec<(HowFar, &'static str)>,
}

/// An address that only [`Card::address`] makes, so nothing else can be opened with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address(String);

impl Address {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    pc: String,
    processor: String,
    graphics: String,
    macos: String,
    how_far: Option<HowFar>,
    answers: Vec<Answer>,
    stop: Option<Stop>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Stop {
    last: String,
    /// `None`: nobody has asked, so nothing is said about it.
    tried: Option<Vec<&'static str>>,
}

impl Card {
    /// A PC that was checked. Without a version of macOS it names the graphics that Hackbook would take.
    pub fn of(pc: &Pc, release: Option<Release>) -> Card {
        Card::from_profile(pc.profile(), pc.display(release), release)
    }

    fn from_profile(profile: &HardwareProfile, graphics: Option<&Gpu>, release: Option<Release>) -> Card {
        let graphics = graphics.map(|gpu| named(&gpu.name)).unwrap_or_default();
        Card { pc: named(&profile.board.display_name), processor: named(&profile.cpu.display_name), graphics, macos: release.map(release_words).unwrap_or_default(), ..Card::default() }
    }

    /// Only the name of the PC is known, such as from the installer drive that was made last.
    pub fn of_name(pc: &str, release: Release) -> Card {
        Card { pc: named(pc), macos: release_words(release), ..Card::default() }
    }

    /// macOS runs, and says this about itself. It names a Mac as the model, so the person has to type the real one.
    pub fn in_macos(version: &str, release: Option<Release>, processor: &str, graphics: &str) -> Card {
        let number = version.rsplit(' ').next().filter(|number| number.len() <= 9 && number.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.'));
        let macos = [release.map(Release::name), number].into_iter().flatten().collect::<Vec<_>>().join(" ");
        // The page leaves the maker out, and a list of reports needs it.
        let maker = |name: String| match name.split(' ').next() {
            Some("Core" | "Xeon" | "Pentium" | "Celeron" | "Atom") => format!("Intel {name}"),
            Some("Ryzen" | "Athlon" | "Phenom" | "EPYC" | "FX" | "Radeon") => format!("AMD {name}"),
            Some("UHD" | "HD" | "Iris") => format!("Intel {name}"),
            Some("GeForce" | "Quadro") => format!("NVIDIA {name}"),
            _ => name,
        };
        Card { processor: maker(named(processor)), graphics: maker(named(graphics)), macos, how_far: Some(HowFar::Runs), ..Card::default() }
    }

    /// Somebody who has tried a part in macOS has it running. Without any answer that is not known.
    pub fn with_answers(self, answers: Vec<Answer>) -> Card {
        let runs = answers.iter().any(|answer| answer.said != Said::Open).then_some(HowFar::Runs);
        Card { answers, how_far: self.how_far.or(runs), ..self }
    }

    /// A start that stopped. `tried`: names of changes that did not help. Unknown ones are left out. `None` if
    /// nobody has asked for them.
    pub fn stopped<T: AsRef<str>>(self, how_far: Option<HowFar>, last: &str, tried: Option<&[T]>) -> Card {
        let tried = tried.map(|tried| CHANGES.into_iter().filter(|name| tried.iter().any(|one| one.as_ref() == *name)).collect());
        Card { how_far, stop: Some(Stop { last: typed(last, LAST_LENGTH), tried }), ..self }
    }

    /// What the person has typed or chosen in the sheet.
    pub fn with(mut self, pc: Option<&str>, last: Option<&str>, how_far: Option<HowFar>) -> Card {
        if let Some(pc) = pc {
            self.pc = typed(pc, PC_LENGTH);
        }
        if let (Some(stop), Some(last)) = (&mut self.stop, last) {
            stop.last = typed(last, LAST_LENGTH);
        }
        self.how_far = how_far.or(self.how_far);
        self
    }

    /// Everything that is on the card. A line without a value is only here if the person can add one.
    pub fn rows(&self) -> Vec<Row> {
        let row = |id, label, value: String| Row { id, label, value, edit: None, choices: Vec::new() };
        let list = |said| {
            let one = |answer: &Answer| answer.more.map_or(answer.title.to_owned(), |more| format!("{}: {more}", answer.title));
            let parts: Vec<_> = self.answers.iter().filter(|answer| answer.said == said).map(one).collect();
            // "Picture, sound, Wi-Fi and Bluetooth", but one sentence after the other if there is something to say.
            if parts.iter().any(|part| part.contains(':')) {
                return parts.join("; ");
            }
            parts.iter().enumerate().map(|(at, part)| if at > 0 { inside(part) } else { part.clone() }).collect::<Vec<_>>().join(", ")
        };
        let choices = if self.how_far.is_none() || self.stop.is_some() { HowFar::ALL.map(|one| (one, one.sentence())).into() } else { Vec::new() };
        let mut rows = vec![
            row("hackbook", "Hackbook", env!("CARGO_PKG_VERSION").into()),
            Row { edit: Some(PC_LENGTH), ..row("pc", "Maker and model", self.pc.clone()) },
            row("processor", "Processor", self.processor.clone()),
            row("graphics", "Graphics", self.graphics.clone()),
            row("macos", "macOS", self.macos.clone()),
            Row { choices, ..row("how-far", "How far it came", self.how_far.map(HowFar::sentence).unwrap_or_default().into()) },
            row("works", "Works", list(Said::Works)),
            row("look", "Needs a look", list(Said::Look)),
            row("fails", "Does not work", list(Said::Fails)),
            row("untried", "Not tried or not sure", list(Said::Open)),
        ];
        if let Some(stop) = &self.stop {
            rows.push(Row { edit: Some(LAST_LENGTH), ..row("last", "Last on the screen", stop.last.clone()) });
            let tried = stop.tried.as_ref().map(|tried| if tried.is_empty() { "Nothing yet".into() } else { tried.join(", ") });
            rows.push(row("tried", "Tried so far", tried.unwrap_or_default()));
        }
        rows.retain(|row| row.edit.is_some() || !row.choices.is_empty() || !row.value.is_empty());
        rows
    }

    /// To copy, and for the answer of an agent.
    pub fn text(&self) -> String {
        self.rows().iter().filter(|row| !row.value.is_empty()).map(|row| format!("{}: {}\n", row.label, row.value)).collect()
    }

    /// The form with these lines in it. Only what the person has typed can be too long, and then it is cut at the end.
    pub fn address(&self) -> Address {
        let mut card = self.clone();
        loop {
            let name = if card.pc.is_empty() { &card.processor } else { &card.pc };
            let mut address = format!("{FORM}&title={}", encoded(format!("[PC] {name}").trim_end()));
            for row in card.rows().iter().filter(|row| !row.value.is_empty()) {
                address += &format!("&{}={}", row.id, encoded(&row.value));
            }
            let shorter = address.len() > LONGEST && (card.stop.as_mut().is_some_and(|stop| stop.last.pop().is_some()) || card.pc.pop().is_some());
            if !shorter {
                return Address(address);
            }
        }
    }
}

/// `Sequoia 15`
fn release_words(release: Release) -> String {
    format!("{} {}", release.name(), release.number())
}

/// A title inside a sentence.
fn inside(title: &str) -> String {
    let own_name = ["Wi-Fi", "USB", "Apple"].iter().any(|name| title.starts_with(name));
    if own_name { title.to_owned() } else { title.to_lowercase() }
}

/// Everything but letters and digits as `%20`.
fn encoded(text: &str) -> String {
    text.bytes().map(|byte| if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") }).collect()
}

/// Words in the names of PCs, processors and graphics.
const WORDS: &str = "asus msi gigabyte asrock hp hpe dell lenovo acer intel amd nvidia ati samsung microsoft toshiba fujitsu huawei honor xiaomi razer google biostar \
    medion clevo tongfang schenker xmg tuxedo system76 framework evga supermicro ecs foxconn nzxt sapphire zotac shuttle minisforum beelink geekom chuwi vaio sony lg panasonic compaq gateway packard bell alienware colorful maxsun \
    core ultra xeon pentium celeron atom ryzen threadripper athlon epyc phenom sempron opteron turion fx gold silver bronze platinum duo quad extreme ai max pro \
    radeon geforce uhd hd iris graphics arc quadro firepro vega gtx rtx gt gts rx xt xtx gre ti super titan tesla mobile laptop gpu plus xe wx hx navi polaris battlemage \
    thinkpad thinkcentre thinkstation thinkbook ideapad ideacentre legion yoga slim flex carbon nano extreme tiny mini desktop notebook laptop pc tower sff micro workstation all-in-one aio \
    vivobook zenbook expertbook chromebook proart prime rog strix tuf gaming maximus zephyrus flow crosshair formula hero apex dual creator creation aorus elite master ace vision aero designare eagle windforce ud ds3h d3h hd3 \
    mag mpg meg tomahawk mortar bazooka carbon edge torpedo unify godlike gaming plus krait arsenal katana sword stealth raider vector titan leopard modern prestige summit cyborg bravo alpha delta pulse \
    steel legend phantom taichi velocita riptide lightning extreme4 pro4 pro3 pro-a itx itx/ac fatal1ty killer creator deluxe evo premium sabertooth ranger impact code gene \
    pavilion envy spectre omen victus probook elitebook elitedesk prodesk zbook z2 z4 z6 z8 compaq stream essential fury studio power firefly dragonfly \
    inspiron vostro latitude optiplex precision xps alienware aurora area area-51m \
    aspire swift nitro predator helios triton spin travelmate extensa veriton concept conceptd surface book go satellite tecra portege qosmio lifebook esprimo celsius matebook magicbook redmibook nuc gram galaxy ion odyssey blade \
    wifi wi-fi wifi6 wifi6e wifi7 ax ac ddr3 ddr4 ddr5 d4 d5 atx matx m-atx csm rev gen series edition max ii iii iv black white advanced ultimate rgb oled touch lite hash rate mobility max-q oem gs se le mx nvs nforce xpress gto geforce2 geforce3 geforce4 quadro4 rev refresh raptor comet lake lake-s";

/// The name of a part without everything that Hackbook does not know the shape of: `MSI MAG B460 TOMAHAWK`.
fn named(name: &str) -> String {
    let words = name.split_whitespace().filter_map(known_word).collect::<Vec<_>>().join(" ");
    words.chars().take(PC_LENGTH).collect::<String>().trim_end().to_owned()
}

fn known_word(word: &str) -> Option<&str> {
    let word = word.trim_matches(|sign: char| !sign.is_ascii_alphanumeric() && sign != '+');
    // Two graphics cards can have the same number for the computer: `RX 6600/6600 XT`.
    (!word.is_empty() && word.split('/').all(is_known)).then_some(word)
}

fn is_known(word: &str) -> bool {
    let known = |part: &str| WORDS.split_whitespace().any(|one| one.eq_ignore_ascii_case(part.trim_end_matches('+')));
    if word.is_empty() || !word.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"+-_.".contains(&byte)) {
        return false;
    }
    if known(word) {
        return true;
    }
    let parts: Vec<_> = word.split(['-', '_', '.']).collect();
    let with_digits = parts.iter().filter(|part| part.bytes().any(|byte| byte.is_ascii_digit())).count();
    // Two are a model, such as `Z170X-UD5`. More are a network address or a number of one device.
    if with_digits == 0 && !parts.iter().all(|part| known(part)) || with_digits > 2 {
        return false;
    }
    let small = word.starts_with(|sign: char| sign.is_ascii_digit());
    let short = |part: &&str| part.len() <= 2 && part.bytes().all(|byte| byte.is_ascii_uppercase());
    parts.iter().all(|part| known(part) || short(part) || is_model(part, small))
}

/// `B460M`, `X515JAB`, `5800X3D` or `i7`. Serial numbers are longer, or change more often between letters and digits.
fn is_model(part: &str, small: bool) -> bool {
    let first_small = ["i3", "i5", "i7", "i9", "m3", "m5", "m7", "x5", "x7"].contains(&part) || part.strip_prefix('v').is_some_and(|rest| rest.len() == 1);
    // Intel's small PCs: NUC8i5BEH
    if let Some(rest) = part.strip_prefix("NUC") {
        return rest.len() <= 7 && rest.starts_with(|sign: char| sign.is_ascii_digit());
    }
    let rest = part.strip_suffix("X3D").unwrap_or(part);
    let kinds: Vec<_> = rest.bytes().map(|byte| byte.is_ascii_digit()).collect();
    let runs: Vec<_> = kinds.chunk_by(|a, b| a == b).collect();
    let letters = part.bytes().all(|byte| !byte.is_ascii_lowercase()) || small || first_small;
    let shape = rest.len() <= 5 || (rest.len() <= 7 && runs.len() <= 3 && runs.iter().all(|run| run.len() <= if run[0] { 5 } else { 3 }));
    kinds.contains(&true) && letters && shape
}

/// What the person has typed: one line, not too long, and without what nobody means to publish.
fn typed(text: &str, most: usize) -> String {
    let hidden = |sign: char| matches!(sign, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let text: String = text.chars().filter(|sign| !hidden(*sign)).map(|sign| if sign.is_control() { ' ' } else { sign }).collect();
    let words = text.split_whitespace().map(|word| if is_private(word) { TAKEN_OUT.to_owned() } else { unnamed(word) });
    words.collect::<Vec<_>>().join(" ").chars().take(most).collect::<String>().trim().to_owned()
}

/// `@name` would call somebody on GitHub who has nothing to do with it.
fn unnamed(word: &str) -> String {
    let next = |at: usize| word.get(at + 1..).and_then(|rest| rest.chars().next());
    word.char_indices().filter(|(at, sign)| *sign != '@' || !next(*at).is_some_and(char::is_alphanumeric)).map(|(_, sign)| sign).collect()
}

/// A network address, the number of a drive, a folder of a person, an address for mail, or a serial number.
fn is_private(word: &str) -> bool {
    let bytes = word.as_bytes();
    let pairs = |part: &[u8]| matches!(part[2], b':' | b'-') && part.iter().enumerate().all(|(at, byte)| if at % 3 == 2 { *byte == part[2] } else { byte.is_ascii_hexdigit() });
    let guid = |part: &[u8]| part.iter().enumerate().all(|(at, byte)| if [8, 13, 18, 23].contains(&at) { *byte == b'-' } else { byte.is_ascii_hexdigit() });
    let lower = word.to_lowercase().replace('\\', "/");
    let mail = word.split_once('@').is_some_and(|(name, place)| name.ends_with(char::is_alphanumeric) && place.contains('.') && place.starts_with(char::is_alphanumeric));
    let serial = |part: &str| {
        let digits = part.bytes().filter(u8::is_ascii_digit).count();
        part.len() >= 11 && digits > 0 && digits < part.len() && !part.starts_with("0x") && part.bytes().all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
    };
    bytes.windows(17).any(pairs) || bytes.windows(36).any(guid) || lower.contains("/users/") || lower.contains("/home/") || mail || word.split(|sign: char| !sign.is_alphanumeric()).any(serial)
}

#[cfg(test)]
mod tests {
    use super::*;

    const YML: &str = include_str!("../../../.github/ISSUE_TEMPLATE/real-pc.yml");

    fn all_open() -> Card {
        let answers = vec![
            Answer::seen(Id::Picture, "Picture", Some(true), "The graphics driver is running."),
            Answer::seen(Id::Sound, "Sound", Some(true), "You heard it today."),
            Answer::seen(Id::Internet, "Wi-Fi and Bluetooth", Some(true), "Both are on."),
            Answer::seen(Id::Sleep, "Sleep", Some(false), "It woke up by itself three times last night."),
            Answer::seen(Id::Account, "Apple Account", Some(false), "You can't sign in yet."),
            Answer::seen(Id::Start, "Start without the stick", None, "This time it started from JANES STICK."),
        ];
        Card::in_macos("macOS Sequoia 15.8.4", Some(Release::Sequoia), "Core i5-10400", "Radeon RX 6600").with_answers(answers)
    }

    #[test]
    fn the_lines_say_what_is_known() {
        let card = all_open().with(Some("MSI MAG B460 TOMAHAWK"), None, None);
        assert_eq!(card.text(), format!("Hackbook: {}
Maker and model: MSI MAG B460 TOMAHAWK
Processor: Intel Core i5-10400
Graphics: AMD Radeon RX 6600
macOS: Sequoia 15.8.4
How far it came: macOS is installed and runs
Works: Picture, sound, Wi-Fi and Bluetooth
Needs a look: Sleep: it wakes up by itself
Does not work: Apple Account
Not tried or not sure: Start without the stick
", env!("CARGO_PKG_VERSION")));
        let address = card.address();
        assert!(address.as_str().starts_with(&format!("{FORM}&title=%5BPC%5D%20MSI%20MAG%20B460%20TOMAHAWK&hackbook=")));
        assert!(address.as_str().contains("&how-far=macOS%20is%20installed%20and%20runs&works=Picture%2C%20sound%2C%20Wi-Fi%20and%20Bluetooth&look=Sleep%3A%20it%20wakes"));
    }

    #[test]
    fn after_a_stop_there_is_the_last_line_and_what_was_tried() {
        let card = Card::of_name("ASUS PRIME B460M-A", Release::Sequoia).stopped(Some(HowFar::passed(4)), "Still waiting for root device", Some(&["Another USB socket", "Another USB socket", "XHCI Hand-off:missing", "/home/jane"]));
        let values: Vec<_> = card.rows().into_iter().skip(1).map(|row| (row.id, row.value)).collect();
        let expected = [("pc", "ASUS PRIME B460M-A"), ("macos", "Sequoia 15"), ("how-far", "It stopped while text was running"), ("last", "Still waiting for root device"), ("tried", "Another USB socket")];
        assert_eq!(values, expected.map(|(id, value)| (id, value.to_owned())));
        assert!(Card::default().stopped::<&str>(None, "", Some(&[])).text().ends_with("Tried so far: Nothing yet\n"));
        assert!(!Card::default().stopped::<&str>(None, "", None).text().contains("Tried"));
        assert_eq!((0..7).map(HowFar::passed).collect::<Vec<_>>(), [HowFar::NoMenu, HowFar::NoMenu, HowFar::NoMenu, HowFar::Menu, HowFar::Text, HowFar::Text, HowFar::Text]);
        // What Hackbook does not know is asked, and only a person can say that the installer started.
        let asks = |card: &Card| card.rows().iter().map(|row| row.choices.len()).sum::<usize>();
        let told = Card::default().with(None, None, Some(HowFar::Installer));
        assert_eq!((asks(&Card::default()), asks(&told)), (5, 0));
        let after = |works| Card::default().with_answers(vec![Answer::told("Sound", None), Answer::told("Picture", works)]);
        assert_eq!((asks(&after(None)), asks(&after(Some(false)))), (5, 0));
        // A log ends where macOS takes over, and the person has seen the rest.
        let log = Card::default().stopped::<&str>(Some(HowFar::Text), "", None);
        assert_eq!((asks(&log), log.with(None, None, Some(HowFar::Installer)).text().contains("The installer started\n")), (5, true));
        assert!(told.text().contains("How far it came: The installer started\n") && !Card::default().text().contains("How far"));
    }

    #[test]
    fn names_of_real_parts_stay_whole() {
        for name in [
            "MSI MAG B460 TOMAHAWK", "ASUS TUF GAMING B550M-PLUS", "ASUS PRIME Z390-A", "Gigabyte GA-Z170X-UD5", "MSI B450 TOMAHAWK MAX", "Lenovo ThinkPad T480", "HP EliteBook 840 G5", "Dell XPS 13 9300",
            "ASUS VivoBook X515JAB", "Dell OptiPlex 7050", "Intel NUC8i5BEH", "ASRock B450M Pro4", "Lenovo ThinkPad X1 Carbon", "MSI MS-7C56", "ASUS P8Z77-V", "Gigabyte B550 AORUS ELITE",
            "Intel Core i5-10400", "Intel Core i9-13980HX", "AMD Ryzen 7 5800X3D", "AMD Ryzen Threadripper PRO 3995WX", "Intel Core i7-1065G7", "Intel Xeon E3-1230 v3", "Intel Core Ultra 7 155H", "Intel Pentium Gold G5400",
            "AMD Ryzen AI 9 HX 370", "Intel Core i5-7Y54", "Intel Core 2 Duo E8400", "AMD FX-8350", "AMD A10-7850K", "Intel N100",
            "AMD Radeon RX 6600", "Intel UHD Graphics 620", "Intel Iris Xe Graphics", "NVIDIA GeForce GTX 1050 Ti", "AMD Radeon RX 6900 XT", "AMD Radeon R9 290X", "Intel Arc A770", "AMD Radeon Pro WX 5100", "NVIDIA Quadro P2000",
            "AMD Radeon RX 6600/6600 XT/6600M", "AMD Radeon R9 M370X", "NVIDIA GeForce RTX 3060 Lite Hash Rate", "Intel Iris Plus Graphics 655",
        ] {
            assert_eq!(named(name), name);
        }
    }

    /// What must never be public. No value is from a real PC.
    const PRIVATE: [&str; 16] = [
        "C02XK1ABJG5H", "PF1A2B3C", "8JX2M33", "S3Z9NX0K123456", "WD-WCC4E1234567", "00:11:22:33:44:55", "00-11-22-33-44-55", "001122334455", "0A1B2C3D-1111-2222-3333-444455556666",
        "Jane", "jane.doe@example.com", "Janes-Laptop", "DESKTOP-J4N3D0E", "/home/jane/builds", "C:\\Users\\jane\\Hackbook", "/Volumes/JANES",
    ];

    /// Every text in this value, wherever it is.
    fn fill(value: &mut serde_json::Value, with: &str) {
        match value {
            serde_json::Value::String(text) => *text = format!("{text} {with}"),
            serde_json::Value::Array(all) => all.iter_mut().for_each(|one| fill(one, with)),
            serde_json::Value::Object(all) => all.values_mut().for_each(|one| fill(one, with)),
            _ => {}
        }
    }

    /// The texts of a profile that are free, filled one after the other. Fields of a fixed kind refuse a made-up text.
    #[test]
    fn nothing_private_gets_from_a_profile_onto_the_card() {
        let saved: serde_json::Value = serde_json::from_str(include_str!("../tests/desktop.json")).unwrap();
        let clean: HardwareProfile = serde_json::from_value(saved["profile"].clone()).unwrap();
        let normal = Card::from_profile(&clean, clean.gpus.first(), Some(Release::Sequoia));
        assert!(!normal.pc.is_empty() && !normal.processor.is_empty() && !normal.graphics.is_empty());
        let fields = |value: &serde_json::Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        for secret in PRIVATE {
            let mut filled = 0;
            let mut whole = clean.clone();
            for field in fields(&saved["profile"]) {
                let entries: Vec<_> = match &saved["profile"][&field] {
                    serde_json::Value::Object(_) => fields(&saved["profile"][&field]).into_iter().map(|key| format!("/{field}/{key}")).collect(),
                    serde_json::Value::Array(all) => all.iter().enumerate().filter(|(_, one)| one.is_object()).flat_map(|(at, one)| fields(one).into_iter().map(move |key| (at, key))).map(|(at, key)| format!("/{field}/{at}/{key}")).collect(),
                    _ => vec![format!("/{field}")],
                };
                for entry in entries {
                    let mut now = serde_json::to_value(&whole).unwrap();
                    let Some(place) = now.pointer_mut(&entry) else { continue };
                    let before = place.clone();
                    if before.is_null() { *place = secret.into() } else { fill(place, secret) }
                    if *place == before { continue }
                    if let Ok(profile) = serde_json::from_value::<HardwareProfile>(now) {
                        (whole, filled) = (profile, filled + 1);
                    }
                }
            }
            // And the name alone, without anything beside it.
            whole.board.display_name += &format!(" {secret}");
            assert!(filled > 20 && format!("{:?}", whole.drives).contains(&format!("{secret:?}")[1..secret.len()]), "{secret}: {filled}");
            let gpus = whole.gpus.clone();
            for graphics in gpus.iter().map(Some).chain([None]) {
                // What a person types is looked at in a test of its own.
                let card = Card::from_profile(&whole, graphics, Some(Release::Sequoia)).stopped(Some(HowFar::Text), "", Some(&[secret]));
                assert_eq!((&card.pc, &card.processor), (&normal.pc, &normal.processor), "{secret}");
                let (text, address) = (card.text(), card.address().0);
                for part in [secret.to_owned(), encoded(secret), secret.to_lowercase(), "jane".into()] {
                    assert!(!text.to_lowercase().contains(&part.to_lowercase()) && !address.to_lowercase().contains(&part.to_lowercase()), "{part} in {text}{address}");
                }
            }
        }
    }

    #[test]
    fn typed_words_are_one_short_line() {
        assert_eq!(typed("  Still\twaiting\r\nfor\u{202e} root \u{0}device ", LAST_LENGTH), "Still waiting for root device");
        assert_eq!(typed(&"é ".repeat(500), 11).chars().count(), 11);
        for private in ["00:11:22:33:44:55", "en0=001122334455AA", "0a1b2c3d-1111-2222-3333-444455556666,", "\"/Users/jane/x\"", "c:\\users\\jane", "jane@example.com", "C02XK1ABJG5H"] {
            assert_eq!(typed(&format!("a {private} b"), LAST_LENGTH), format!("a {TAKEN_OUT} b"));
        }
        for normal in ["LOG:EXITBS:START", "0xffffff8012345678", "[EB|#LOG:EXITBS:START]", "apfs_module_start:1683:", "\"x\"@/AppleInternal/x.c:12", "82K1CTO1WW"] {
            assert_eq!(typed(normal, LAST_LENGTH), normal);
        }
        assert_eq!(typed("thanks @someone", LAST_LENGTH), "thanks someone");
    }

    #[test]
    fn the_address_can_hold_only_these_fields() {
        let nasty = "a&template=bug.yml#x?y=%20\"><b>\u{1F600}";
        let address = Card::of_name("x", Release::Tahoe).stopped::<&str>(None, nasty, None).with(Some(nasty), None, None).address().0;
        assert_eq!((address.matches("template=").count(), address.matches('?').count(), address.contains('#'), address.contains('<')), (1, 1, false, false));
        assert!(address.is_ascii() && !address.contains(char::is_whitespace));
        // The longest that anybody can type, in signs that take most room.
        let long = all_open().stopped(Some(HowFar::Text), &"\u{1F600}".repeat(400), Some(&CHANGES)).with(Some(&"\u{1F600}".repeat(400)), None, None);
        assert!(long.address().0.len() <= LONGEST, "{}", long.address().0.len());
        assert!(long.address().0.contains("&tried=The%20driver"));
    }

    /// A new name there would be left out of the card without a word.
    #[test]
    fn the_changes_have_the_names_of_the_page() {
        let page = [include_str!("../../desk/src/why/screen.rs"), include_str!("../../desk/src/why/words.rs")].concat();
        for name in CHANGES {
            assert!(page.contains(&format!("\"{name}\"")), "{name}");
        }
        let (names, _) = page.split_once("fn name(id: &str)").and_then(|(_, rest)| rest.split_once("_ => return None")).unwrap();
        // A film changes nothing, so it is no try.
        assert_eq!(names.matches(" => ").count(), CHANGES.len() + 1);
    }

    /// The form is a file of its own, so nothing else would notice that a field is called something else there.
    #[test]
    fn the_form_has_every_field_and_the_same_five_sentences() {
        let card = Card { answers: vec![Answer::told("Sound", Some(true)), Answer::told("Sleep", Some(false)), Answer::told("Picture", None), Answer { said: Said::Look, ..Answer::told("USB sockets", None) }], ..all_open() }
            .stopped(Some(HowFar::Text), "x", Some(&["Another USB socket"]));
        assert_eq!(card.rows().len(), 12);
        for row in card.rows() {
            let field = YML.split("\n  - type: ").find(|field| field.contains(&format!("\n    id: {}\n", row.id))).unwrap_or_else(|| panic!("no field {}", row.id));
            assert!(field.starts_with("input\n") || field.starts_with("textarea\n"), "{} can't be filled in by an address", row.id);
            assert!(field.contains(&format!("label: {}", row.label)), "{}", row.id);
        }
        let how_far = YML.split("\n  - type: ").find(|field| field.contains("id: how-far")).unwrap();
        for one in HowFar::ALL {
            assert!(how_far.contains(one.sentence()), "{one:?}");
        }
    }
}
