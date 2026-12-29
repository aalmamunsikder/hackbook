//! What is known about macOS on a PC, as many small facts: a sign, the reason, and what to do. An AI agent asks here
//! first, so that it needs no search on the internet.
//!
//! The facts come from the manual of OpenCore, from guides, and from reports of other people. They are in our own words,
//! and each one names its pages. Nobody of us has tried them all, so every fact says how sure it is.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sure {
    /// One report, or an idea that fits.
    Possible,
    /// Several reports.
    Likely,
    /// The makers of the program or a guide say it.
    Certain,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub id: String,
    pub topic: String,
    pub title: String,
    /// What is on the screen or in a log, and how a person would say it.
    pub signs: Vec<String>,
    /// The hardware and versions for which it counts. Empty: always.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub when: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cause: String,
    /// The first step first.
    #[serde(rename = "do")]
    pub steps: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub not: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub check: String,
    pub sure: Sure,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub since: String,
    pub sources: Vec<String>,
    /// A step can erase something or damage the PC.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub careful: bool,
}

const FACTS: &str = include_str!("../facts.json");

/// Words that say nothing about a problem.
const EMPTY: [&str; 61] = [
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "can", "do", "does", "for", "from", "has", "have", "how", "i", "if", "in", "is", "it", "its",
    "macos", "me", "my", "no", "not", "of", "on", "or", "pc", "so", "that", "the", "then", "there", "this", "to", "was", "what", "when", "which", "why",
    "will", "with", "you", "your", "after", "before", "hackintosh", "mac", "computer", "work", "working", "problem", "issue", "error", "help",
    "please", "get",
];

/// Small words of letters and digits. `alc-256` is `alc` and `256`, `ALC256` stays one.
fn words(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let all = lower.split(|letter: char| !letter.is_alphanumeric()).filter(|word| !word.is_empty() && !EMPTY.contains(word));
    all.flat_map(|word| {
        // "7MB" and "7 MB"
        let number = word.trim_end_matches(|letter: char| !letter.is_ascii_digit());
        let unit = &word[number.len()..];
        let size = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) && ["mb", "gb", "mib", "gbit", "hz", "w"].contains(&unit);
        if size { [Some(number.to_owned()), Some(unit.to_owned())] } else { [Some(stem(word).to_owned()), None] }
    }).flatten().collect()
}

/// "crashes" and "crash", "sleeping" and "sleep". Names with a digit stay as they are.
fn stem(word: &str) -> &str {
    if word.len() < 5 || word.bytes().any(|byte| byte.is_ascii_digit()) {
        return word;
    }
    let cut = ["ing", "es", "ed", "s"].into_iter().find_map(|end| word.strip_suffix(end).filter(|rest| rest.len() >= 4 && !rest.ends_with('s')));
    cut.unwrap_or(word)
}

struct Entry {
    fact: Fact,
    /// How much each word says about this fact.
    words: HashMap<String, f64>,
    /// Lines from a screen or a log, as words.
    signs: Vec<Vec<String>>,
    /// The title and the signs, each word once.
    about: Vec<BTreeSet<String>>,
}

struct Book {
    entries: Vec<Entry>,
    /// A word that is in few facts says more.
    rare: HashMap<String, f64>,
}

fn book() -> &'static Book {
    static BOOK: OnceLock<Book> = OnceLock::new();
    BOOK.get_or_init(|| {
        // The tests read the same file, so this can't be a broken one.
        let facts: Vec<Fact> = serde_json::from_str(FACTS).unwrap_or_default();
        let entries: Vec<Entry> = facts.into_iter().map(entry).collect();
        let mut count: HashMap<String, f64> = HashMap::new();
        for word in entries.iter().flat_map(|entry| entry.words.keys()) {
            *count.entry(word.clone()).or_default() += 1.0;
        }
        let all = entries.len() as f64;
        let rare = count.into_iter().map(|(word, count)| (word, (1.0 + all / count).ln())).collect();
        Book { entries, rare }
    })
}

fn entry(fact: Fact) -> Entry {
    let mut found: HashMap<String, f64> = HashMap::new();
    let mut add = |text: &str, weight: f64| {
        for word in words(text) {
            let now = found.entry(word).or_default();
            *now = now.max(weight);
        }
    };
    add(&fact.title, 3.0);
    fact.signs.iter().for_each(|sign| add(sign, 3.0));
    add(&fact.id, 2.0);
    add(&fact.when, 1.5);
    add(&fact.topic, 1.5);
    fact.steps.iter().for_each(|step| add(step, 1.0));
    [&fact.cause, &fact.not, &fact.check].into_iter().for_each(|text| add(text, 0.7));
    let signs = fact.signs.iter().map(|sign| words(sign)).filter(|sign| sign.len() >= 2).collect();
    let about = fact.signs.iter().chain([&fact.title]).map(|text| words(text).into_iter().collect()).collect();
    Entry { fact, words: found, signs, about }
}

/// All facts, sorted by their subject.
pub fn facts() -> impl Iterator<Item = &'static Fact> {
    book().entries.iter().map(|entry| &entry.fact)
}

pub fn fact(id: &str) -> Option<&'static Fact> {
    facts().find(|fact| fact.id == id)
}

/// The subjects, and how many facts each one has.
pub fn topics() -> BTreeMap<&'static str, usize> {
    let mut all = BTreeMap::new();
    for fact in facts() {
        *all.entry(fact.topic.as_str()).or_default() += 1;
    }
    all
}

/// The facts that fit, the best one first. `question` is a line from the screen or a log, or a few words. A fact that
/// has little in common with it is left out: no answer is better than a wrong one.
pub fn look_up(question: &str, topic: Option<&str>) -> Vec<&'static Fact> {
    // Nobody asks with more, and a whole log would find everything.
    const MOST: usize = 60;
    let book = book();
    let mut asked = words(question);
    asked.truncate(MOST);
    let unique: BTreeSet<String> = asked.iter().cloned().collect();
    let worth = |word: &String| book.rare.get(word).copied().unwrap_or(0.0);
    // Words that nobody knows count too, or a question about something else would find a fact by one common word.
    let strange = (1.0 + book.entries.len() as f64).ln();
    let whole: f64 = unique.iter().map(|word| if book.rare.contains_key(word.as_str()) { worth(word) } else { strange }).sum();
    if whole <= 0.0 {
        return Vec::new();
    }
    let score = |entry: &Entry| {
        let common: f64 = unique.iter().filter_map(|word| Some(entry.words.get(word.as_str())? * worth(word))).sum::<f64>() / (3.0 * whole);
        // A line of a log that is in the question as it is, or the other way round.
        let exact = entry.signs.iter().filter(|sign| holds(&asked, sign) || (asked.len() >= 2 && holds(sign, &asked))).map(Vec::len).max().unwrap_or(0);
        // A title or a sign that is all in the question, in any order.
        let covered = entry.about.iter().map(|about| {
            let all: f64 = about.iter().map(worth).sum();
            if all > 0.0 && about.intersection(&unique).count() >= 2 { about.iter().filter(|word| unique.contains(*word)).map(worth).sum::<f64>() / all } else { 0.0 }
        }).fold(0.0, f64::max);
        common + (exact as f64 * 0.15).min(0.6) + if common > 0.15 { covered * 0.3 } else { 0.0 }
    };
    let mut found: Vec<(f64, &Entry)> = book.entries.iter().filter(|entry| topic.is_none_or(|topic| entry.fact.topic == topic)).map(|entry| (score(entry), entry)).collect();
    found.sort_by(|(a, one), (b, other)| b.total_cmp(a).then(other.fact.sure.cmp(&one.fact.sure)).then(one.fact.id.cmp(&other.fact.id)));
    let best = found.first().map_or(0.0, |(score, _)| *score);
    const LEAST: f64 = 0.3;
    found.into_iter().take_while(|(score, _)| *score >= LEAST && *score >= best * 0.5).map(|(_, entry)| &entry.fact).collect()
}

/// The fact that knows this line of a screen or a log: one of its signs is in it as it is.
pub fn by_sign(line: &str) -> Option<&'static Fact> {
    const LEAST: usize = 3;
    let line = words(line.get(..2_000).unwrap_or(line));
    let of = |entry: &'static Entry| entry.signs.iter().filter(|sign| sign.len() >= LEAST && holds(&line, sign)).map(Vec::len).max().map(|long| (long, &entry.fact));
    book().entries.iter().filter_map(of).max_by_key(|(long, fact)| (*long, fact.sure)).map(|(_, fact)| fact)
}

/// Whether `part` is in `all` in one piece.
fn holds(all: &[String], part: &[String]) -> bool {
    !part.is_empty() && all.windows(part.len()).any(|piece| piece == part)
}

#[cfg(test)]
mod tests;
