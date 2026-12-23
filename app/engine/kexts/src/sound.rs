//! The sound layout. This is the only place that chooses one (00, C04).
//!
//! A layout is a wiring plan for one board. The only clue about which one fits is the
//! comment that its author wrote, so the first choice is often wrong. The others are kept
//! in order, for "no sound? Try the next one".

use std::collections::{BTreeMap, BTreeSet};

use hackbook_data::AudioLayout;
use hackbook_types::{Board, Evidence};

/// A layout and how well it fits this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RankedLayout {
    /// 0 is a valid layout.
    pub id: u16,
    pub score: i32,
}

impl RankedLayout {
    /// The comment is the only proof, so nothing here is ever verified.
    pub fn evidence(&self) -> Evidence {
        if self.score >= EXACT { Evidence::ReferenceOnly } else { Evidence::Uncertain }
    }
}

/// The comment names this board or PC.
const EXACT: i32 = 100;
const SAME_MAKER: i32 = 15;
const SAME_CHIPSET: i32 = 10;
const SHARED_WORD: i32 = 10;
/// Kept below every clue about the PC: it only decides between layouts without one.
const KNOWN_AUTHOR: i32 = 5;
const OTHER_KIND: i32 = -30;

const AUTHORS: [&str; 4] = ["mirone", "insanelydeepak", "toleda", "daliansky"];
const MAKERS: [&str; 14] = [
    "asus", "asrock", "gigabyte", "msi", "biostar", "lenovo", "dell", "hp", "acer", "samsung", "fujitsu", "huawei", "xiaomi",
    "clevo",
];
/// Words that say nothing about the wiring.
const COMMON: [&str; 13] = [
    "gaming", "plus", "wifi", "series", "desktop", "laptop", "notebook", "computer", "product", "version", "realtek",
    "inc", "mini",
];
const LAPTOP_WORDS: [&str; 22] = [
    "laptop", "notebook", "thinkpad", "ideapad", "vivobook", "zenbook", "probook", "elitebook", "zbook", "latitude",
    "inspiron", "xps", "vostro", "aspire", "matebook", "vaio", "yoga", "pavilion", "envy", "legion", "xiaoxin", "corebookx14",
];
const DESKTOP_WORDS: [&str; 5] = ["desktop", "optiplex", "thinkcentre", "esprimo", "aorus"];

/// Lower-case words of letters and digits.
fn words(text: &str) -> BTreeSet<String> {
    let parts = text.split(|c: char| !c.is_ascii_alphanumeric());
    parts.filter(|word| !word.is_empty()).map(str::to_ascii_lowercase).collect()
}

/// `b550` in `b550m`, but not `b55` in it.
fn is_chipset_word(word: &str, chipset: &str) -> bool {
    word.strip_prefix(chipset).is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
}

/// All layouts of one sound chip, the best first. Equal scores go to the lowest number,
/// so the result is always the same.
pub fn rank_layouts(layouts: &[AudioLayout], board: &Board, laptop: bool) -> Vec<RankedLayout> {
    let names = [&board.board_model, &board.system_model, &board.system_family];
    let names: Vec<BTreeSet<String>> = names.into_iter().flatten().map(|name| words(name)).collect();
    let mut makers = BTreeSet::new();
    for name in [&board.board_manufacturer, &board.system_manufacturer].into_iter().flatten() {
        makers.extend(words(name));
    }
    makers.extend(names.iter().flatten().cloned());
    makers.retain(|word| MAKERS.contains(&word.as_str()));
    // Without the maker, because the comment often leaves it out.
    let models = names.iter().map(|name| name.iter().filter(|w| !MAKERS.contains(&w.as_str())).cloned().collect());
    let models: Vec<BTreeSet<String>> = models.collect();
    // The kind of board, for the chipset clue: a full name only, never "500 Series".
    let chipset = board.chipset.value().map(|chipset| chipset.name.to_ascii_lowercase());
    let chipset = chipset.filter(|name| name.len() >= 3 && name.bytes().all(|b| b.is_ascii_alphanumeric()));

    let score = |comment: &str| {
        let comment = words(comment);
        let distinct = |word: &&String| {
            word.len() >= 4 && !COMMON.contains(&word.as_str()) && !word.bytes().all(|b| b.is_ascii_digit())
        };
        // At least one word must be special, or "Gaming Plus" would name a board.
        let exact = models.iter().any(|name| name.iter().any(|w| distinct(&w)) && name.is_subset(&comment));
        let shared: BTreeSet<_> = models.iter().flatten().filter(distinct).filter(|w| comment.contains(*w)).collect();
        let has = |list: &[&str]| list.iter().any(|word| comment.contains(*word));
        let mut score = if exact { EXACT } else { 0 };
        score += SHARED_WORD * i32::try_from(shared.len().min(3)).unwrap_or(0);
        if makers.iter().any(|maker| comment.contains(maker)) {
            score += SAME_MAKER;
        }
        if chipset.as_ref().is_some_and(|chipset| comment.iter().any(|word| is_chipset_word(word, chipset))) {
            score += SAME_CHIPSET;
        }
        if has(&AUTHORS) {
            score += KNOWN_AUTHOR;
        }
        // An exact name beats a guess about the kind of PC.
        if !exact && has(if laptop { &DESKTOP_WORDS } else { &LAPTOP_WORDS }) {
            score += OTHER_KIND;
        }
        score
    };
    // Some chips list a layout twice, with two comments.
    let mut best: BTreeMap<u16, i32> = BTreeMap::new();
    for layout in layouts {
        let score = score(&layout.comment);
        best.entry(layout.id).and_modify(|old| *old = score.max(*old)).or_insert(score);
    }
    let mut ranked: Vec<_> = best.into_iter().map(|(id, score)| RankedLayout { id, score }).collect();
    ranked.sort_by_key(|layout| (-layout.score, layout.id));
    ranked
}
