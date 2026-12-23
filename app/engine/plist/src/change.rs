use crate::read::{self, Child, Node};
use crate::value::{write_key, Kind, NewValue};
use crate::{Document, Step};
use std::ops::Range;

/// One change. A path leads to the value itself, for the last two to the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A new value of the same type.
    Set { path: Vec<Step>, value: NewValue },
    /// A new value that may have another type. Only where the old type was wrong.
    Replace { path: Vec<Step>, value: NewValue },
    /// The key stays where it is, with its value.
    Rename { path: Vec<Step>, key: String },
    /// The comment before it stays.
    Remove { path: Vec<Step> },
    /// Adds a key at the end of a dictionary.
    Insert { path: Vec<Step>, key: String, value: NewValue },
    /// Adds a value to an array, before the one that has this place now.
    Push { path: Vec<Step>, at: usize, value: NewValue },
    /// Moves a value within an array. Its comment goes with it. `to` is its place afterwards.
    Move { path: Vec<Step>, from: usize, to: usize },
}

/// Nothing has changed after an error. Never contains any text of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ChangeError {
    #[error("this value is not there")]
    NotThere,
    #[error("this value has another type")]
    OtherType,
    #[error("this key is there already")]
    ThereAlready,
    #[error("the file has a key more than once, so it is not changed")]
    Twice,
    #[error("the new value has a character that can't be in the file, or a key twice")]
    Forbidden,
    #[error("the file would not be readable any more")]
    Unreadable,
}

impl Document {
    /// Does all of them in this order, or nothing.
    pub fn apply(&mut self, changes: &[Change]) -> Result<(), ChangeError> {
        if !self.twice().is_empty() {
            return Err(ChangeError::Twice);
        }
        let mut next = self.clone();
        for change in changes {
            if let Some((place, new)) = next.edit(change)? {
                next.text.replace_range(place, &new);
                next.root = read::parse(&next.text).map_err(|_| ChangeError::Unreadable)?;
            }
        }
        if next.text.len() > read::MOST_BYTES {
            return Err(ChangeError::Unreadable);
        }
        *self = next;
        Ok(())
    }

    /// The bytes to replace, and with what. `None` if there is nothing to do.
    fn edit(&self, change: &Change) -> Result<Option<(Range<usize>, String)>, ChangeError> {
        let node = |path: &[Step]| Ok(self.get(path).map_err(|_| ChangeError::Twice)?.ok_or(ChangeError::NotThere)?.node);
        match change {
            Change::Set { path, value } | Change::Replace { path, value } => {
                let old = node(path)?;
                if old.kind != value.kind() && matches!(change, Change::Set { .. }) {
                    return Err(ChangeError::OtherType);
                }
                if value.is(&crate::value::of(old.kind, &self.text[old.inner.clone()])) {
                    return Ok(None);
                }
                Ok(Some((old.span.clone(), self.write(value, &self.line_of(old.span.start))?)))
            }
            Change::Rename { path, key } => {
                let (parent, child) = self.child(path)?;
                let old = child.key.as_ref().ok_or(ChangeError::OtherType)?;
                if old.name == *key {
                    return Ok(None);
                }
                if has(parent, key) {
                    return Err(ChangeError::ThereAlready);
                }
                let mut new = String::new();
                write_key(key, &mut new).ok_or(ChangeError::Forbidden)?;
                Ok(Some((old.span.clone(), new)))
            }
            Change::Remove { path } => {
                let place = self.child(path)?.1.span();
                Ok(Some((self.spaces_before(place.start).start..place.end, String::new())))
            }
            Change::Insert { path, key, value } => {
                let dict = node(path)?;
                if dict.kind != Kind::Dict {
                    return Err(ChangeError::OtherType);
                }
                if has(dict, key) {
                    return Err(ChangeError::ThereAlready);
                }
                self.add(dict, dict.children.len(), Some(key), value).map(Some)
            }
            Change::Push { path, at, value } => {
                let array = node(path)?;
                if array.kind != Kind::Array {
                    return Err(ChangeError::OtherType);
                }
                if *at > array.children.len() {
                    return Err(ChangeError::NotThere);
                }
                self.add(array, *at, None, value).map(Some)
            }
            Change::Move { path, from, to } => {
                let array = node(path)?;
                if array.kind != Kind::Array {
                    return Err(ChangeError::OtherType);
                }
                if *from.max(to) >= array.children.len() {
                    return Err(ChangeError::NotThere);
                }
                if from == to {
                    return Ok(None);
                }
                let mut slots = self.slots(array);
                let whole = slots[0].start..slots[slots.len() - 1].end;
                let slot = slots.remove(*from);
                slots.insert(*to, slot);
                Ok(Some((whole, slots.into_iter().map(|slot| &self.text[slot]).collect())))
            }
        }
    }

    fn child(&self, path: &[Step]) -> Result<(&Node, &Child), ChangeError> {
        let (last, before) = path.split_last().ok_or(ChangeError::OtherType)?;
        let parent = self.get(before).map_err(|_| ChangeError::Twice)?.ok_or(ChangeError::NotThere)?.node;
        let child = match last {
            Step::Key(name) => parent.children.iter().find(|child| child.key.as_ref().is_some_and(|key| key.name == *name)),
            Step::Index(index) => parent.children.get(*index).filter(|child| child.key.is_none()),
        };
        Ok((parent, child.ok_or(ChangeError::NotThere)?))
    }

    /// Adds a value before the one at `at`, in the style of its neighbours.
    fn add(&self, list: &Node, at: usize, key: Option<&str>, value: &NewValue) -> Result<(Range<usize>, String), ChangeError> {
        let item = |line: &str, between: &str| -> Result<String, ChangeError> {
            let mut new = String::new();
            if let Some(key) = key {
                write_key(key, &mut new).ok_or(ChangeError::Forbidden)?;
                new.push_str(between);
            }
            new.push_str(&self.write(value, line)?);
            Ok(new)
        };
        let Some(neighbour) = list.children.get(at.min(list.children.len().wrapping_sub(1))) else {
            // The list is empty. A comment in it stays.
            let outer = self.line_of(list.span.start);
            let line = format!("{outer}{}", self.indent());
            let new = item(&line, &line)?;
            let tag = if list.kind == Kind::Dict { "dict" } else { "array" };
            let inside = self.text[list.inner.clone()].trim_end_matches([' ', '\t', '\r', '\n']);
            return Ok((list.span.clone(), format!("<{tag}>{inside}{line}{new}{outer}</{tag}>")));
        };
        let place = neighbour.span();
        let gap = &self.text[self.spaces_before(place.start)];
        let line = if gap.contains('\n') { self.line_of(place.start) } else { gap.to_owned() };
        let between = neighbour.key.as_ref().map_or("", |key| {
            let gap = &self.text[key.span.end..neighbour.node.span.start];
            if gap.trim_matches([' ', '\t', '\r', '\n']).is_empty() { gap } else { &line }
        });
        let new = item(&line, between)?;
        if at < list.children.len() {
            // The comments stay with the value that they were written for.
            let start = self.slots(list)[at].start;
            Ok((start..start, format!("{line}{new}")))
        } else {
            let end = self.slots(list)[at - 1].end;
            Ok((end..end, format!("{line}{new}")))
        }
    }

    fn write(&self, value: &NewValue, line: &str) -> Result<String, ChangeError> {
        let mut new = String::new();
        // In a file without lines the new value has none either.
        let indent = if line.contains('\n') { self.indent() } else { "" };
        value.write(line, indent, &mut new).ok_or(ChangeError::Forbidden)?;
        Ok(new)
    }

    /// Each value of a list with the comments that belong to it: those before it, and one that
    /// follows on the same line.
    fn slots(&self, list: &Node) -> Vec<Range<usize>> {
        let mut start = list.inner.start;
        let mut slots = Vec::with_capacity(list.children.len());
        for (index, child) in list.children.iter().enumerate() {
            let mut end = child.span().end;
            let until = list.children.get(index + 1).map_or(list.inner.end, |next| next.span().start);
            let same_line = self.text[end..until].split('\n').next().unwrap_or("");
            if let Some(at) = same_line.rfind("-->") {
                end += at + "-->".len();
            }
            slots.push(start..end);
            start = end;
        }
        slots
    }

    fn spaces_before(&self, at: usize) -> Range<usize> {
        self.text[..at].trim_end_matches([' ', '\t', '\r', '\n']).len()..at
    }

    /// A line end with the indent of the line that has this place. Empty if the file has no lines.
    fn line_of(&self, at: usize) -> String {
        let Some(newline) = self.text.find('\n') else { return String::new() };
        let end = if self.text[..newline].ends_with('\r') { "\r\n" } else { "\n" };
        let start = self.text[..at].rfind('\n').map_or(0, |before| before + 1);
        let line = &self.text[start..at];
        format!("{end}{}", &line[..line.len() - line.trim_start_matches([' ', '\t']).len()])
    }

    /// One level of the file: the first line that begins with spaces inside of the outer list.
    fn indent(&self) -> &str {
        let outer = self.line_of(self.root.span.start).trim_start_matches(['\r', '\n']).len();
        let first = self.root.children.first().map(|child| self.spaces_before(child.span().start));
        first
            .and_then(|gap| self.text[gap].rsplit_once('\n').map(|(_, spaces)| spaces))
            .and_then(|spaces| spaces.get(outer..))
            .filter(|spaces| !spaces.is_empty())
            .unwrap_or("\t")
    }
}

fn has(dict: &Node, name: &str) -> bool {
    dict.children.iter().any(|child| child.key.as_ref().is_some_and(|key| key.name == name))
}
