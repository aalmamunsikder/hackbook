//! The list of changes that the person sees before saving.

use crate::edit::entries;
use crate::findings::blind_for;
use crate::view::{hex, is_private, item_name};
use crate::{below, kext, pattern, starts_in, text, way, Editor, List, RESOURCES};
use hackbook_plist::{Entry, Kind, Step, Value};
use serde::Serialize;
use std::collections::BTreeSet;

const LONG: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangeLine {
    pub title: String,
    /// "Drivers, Lilu"
    pub place: String,
    /// "On". Empty for a new thing, and for private values.
    pub before: String,
    pub after: String,
}

fn say(entry: Entry<'_>) -> String {
    let text = match entry.value() {
        Value::Bool(on) => if on { "On" } else { "Off" }.into(),
        Value::Text(text) if text.is_empty() => "Empty".into(),
        Value::Text(text) => text,
        Value::Data(bytes) if bytes.is_empty() => "Empty".into(),
        Value::Data(bytes) => hex(&bytes),
        Value::Integer(number) => number.to_string(),
        Value::Dict | Value::Array => "A list".into(),
        Value::Real(_) | Value::Date(_) | Value::Unreadable(_) => "Not readable".into(),
    };
    if text.chars().count() > LONG { format!("{}…", text.chars().take(LONG).collect::<String>()) } else { text }
}

fn same(a: Entry<'_>, b: Entry<'_>) -> bool {
    a.kind() == b.kind() && a.raw() == b.raw() && a.value() == b.value()
}

impl Editor {
    pub fn changes(&self) -> Vec<ChangeLine> {
        let mut found = Vec::new();
        if self.now.doc != self.first.doc {
            self.diff(self.first.doc.root(), self.now.doc.root(), &mut Vec::new(), &mut found);
        }
        self.file_changes(&mut found);
        // Nothing may be saved, or lost, without a line for it.
        if found.is_empty() && self.is_changed() {
            found.push(ChangeLine { title: "The order in the file".into(), place: "Settings".into(), before: String::new(), after: "Changed".into() });
        }
        found
    }

    fn line(&self, path: &[Step], name: Option<String>, before: String, after: String, found: &mut Vec<ChangeLine>) {
        let row = self.row(path, false);
        let hidden = is_private(path);
        let scan = path == way("Misc/Security/ScanPolicy").as_slice();
        // A bare number says nothing to anybody.
        let clear = |text: String| match text.parse().map(blind_for) {
            Ok(_) if scan && text == "0" => "0, looks everywhere".to_owned(),
            Ok(blind) if scan && !blind.is_empty() => format!("{text}, not at {}", blind.join(" and ")),
            _ => text,
        };
        let (before, after) = (clear(before), clear(after));
        found.push(ChangeLine {
            title: name.unwrap_or(row.title),
            place: row.place,
            before: if hidden { String::new() } else { before },
            after: if hidden { "New value".into() } else { after },
        });
    }

    fn diff(&self, old: Entry<'_>, new: Entry<'_>, path: &mut Vec<Step>, found: &mut Vec<ChangeLine>) {
        if same(old, new) {
            return;
        }
        match (old.kind(), new.kind()) {
            (Kind::Dict, Kind::Dict) => {
                let value = |dict: Entry<'_>, key: &str| dict.keys().position(|known| known == key);
                for (key, entry) in new.keys().zip(new.items()) {
                    path.push(Step::from(key));
                    match value(old, key).and_then(|at| old.items().nth(at)) {
                        Some(before) => self.diff(before, entry, path, found),
                        None => self.line(path, None, String::new(), added(entry), found),
                    }
                    path.pop();
                }
                for key in old.keys().filter(|key| value(new, key).is_none()) {
                    self.line(&below(path, key), None, String::new(), "Removed".into(), found);
                }
            }
            (Kind::Array, Kind::Array) => self.diff_list(old, new, path, found),
            _ => self.line(path, None, say(old), say(new), found),
        }
    }

    fn diff_list(&self, old: Entry<'_>, new: Entry<'_>, path: &mut Vec<Step>, found: &mut Vec<ChangeLine>) {
        let place = pattern(path);
        // Entries with one name are told apart by their order.
        let names = |list: Entry<'_>| {
            let mut names: Vec<(String, usize)> = Vec::new();
            for (index, entry) in list.items().enumerate() {
                let name = item_name(&place, entry, index);
                let count = names.iter().filter(|(known, _)| *known == name).count();
                names.push((name, count));
            }
            names
        };
        let (before, after) = (names(old), names(new));
        for (index, name) in after.iter().enumerate() {
            let Some(entry) = new.items().nth(index) else { continue };
            path.push(Step::Index(index));
            match before.iter().position(|known| known == name).and_then(|at| old.items().nth(at)) {
                Some(before) => self.diff(before, entry, path, found),
                None => self.line(path, Some(name.0.clone()), String::new(), "Added".into(), found),
            }
            path.pop();
        }
        for (name, _) in before.iter().filter(|name| !after.contains(name)) {
            self.line(&below(path, usize::MAX), Some(name.clone()), String::new(), "Removed".into(), found);
        }
        let kept: Vec<_> = before.iter().filter(|name| after.contains(name)).collect();
        if !after.iter().filter(|name| before.contains(name)).eq(kept) {
            self.line(path, None, String::new(), "New order".into(), found);
        }
    }

    /// Files that are replaced while their entry stays, and those that nobody has listed.
    fn file_changes(&self, found: &mut Vec<ChangeLine>) {
        let top = |file: &str| {
            let lower = file.to_ascii_lowercase();
            lower.find(".kext/").map_or(file.to_owned(), |at| file[..at + ".kext".len()].to_owned())
        };
        let new = || self.now.files.iter().filter(|(_, bytes)| bytes.is_some()).map(|(file, _)| file);
        let resources = self.spot.inside(RESOURCES, "");
        let is_picture = |file: &str| starts_in(file, resources.trim_end_matches('/'));
        let pictures = new().filter(|file| is_picture(file)).count();
        if pictures > 0 {
            let after = if pictures == 1 { "1 file added".into() } else { format!("{pictures} files added") };
            found.push(ChangeLine { title: "Pictures of the start menu".into(), place: "Files".into(), before: String::new(), after });
        }
        let changed: BTreeSet<String> = new().filter(|file| !is_picture(file)).map(|file| top(file)).collect();
        for whole in changed {
            let there = self.first.files.keys().any(|file| file.eq_ignore_ascii_case(&whole) || starts_in(file, &whole));
            let file = whole.rsplit('/').next().unwrap_or(&whole);
            if !there {
                // With a new entry it is in the list already. The entry of a missing file was there before.
                let list = List::ALL.into_iter().find(|list| whole.eq_ignore_ascii_case(&self.spot.inside(list.folder(), file)));
                if list.is_some_and(|list| entries(&self.first.doc, list).iter().any(|known| known.eq_ignore_ascii_case(file))) {
                    found.push(ChangeLine { title: file.strip_suffix(".kext").unwrap_or(file).to_owned(), place: "Files".into(), before: String::new(), after: "File added".into() });
                }
                continue;
            }
            let version = |kexts: &[kext::Kext]| kexts.iter().find(|kext| kext.path.eq_ignore_ascii_case(file)).map(|kext| kext.version.clone()).unwrap_or_default();
            let (before, after) = (version(&self.first.kexts), version(&self.now.kexts));
            let same = before == after || after.is_empty();
            found.push(ChangeLine {
                title: file.strip_suffix(".kext").unwrap_or(file).to_owned(),
                place: "Files".into(),
                before: if same { String::new() } else { format!("Version {before}") },
                after: if same { "Replaced".into() } else { format!("Version {after}") },
            });
        }
    }
}

fn added(entry: Entry<'_>) -> String {
    match entry.kind() {
        Kind::Dict | Kind::Array => "Added".into(),
        _ => text(entry).filter(|text| !text.is_empty()).map_or_else(|| say(entry), |_| say(entry)),
    }
}
