//! Reads and changes property lists that somebody else made, without losing anything.
//!
//! [`Document`] keeps the bytes of the file and remembers where each value is. A change replaces
//! only the bytes of that one value. So unknown settings, comments, the order, the line ends and
//! the way a number was written all stay (`docs/specs/11-ocat-end-to-end.md`, rules O1 to O5).
//!
//! Pure: no files, no network, no clock. Errors and debug texts never have text of the file,
//! because a config holds serial numbers.

mod change;
mod read;
mod value;

pub use change::{Change, ChangeError};
pub use read::{PlistError, MOST_BYTES, MOST_DEPTH};
pub use value::{Kind, NewValue, Value};

use read::Node;
use std::fmt;

/// One step on the way to a value.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Step {
    Key(String),
    Index(usize),
}

impl From<&str> for Step {
    fn from(key: &str) -> Step {
        Step::Key(key.to_owned())
    }
}

impl From<usize> for Step {
    fn from(index: usize) -> Step {
        Step::Index(index)
    }
}

/// `path!["Kernel", "Add", 0, "BundlePath"]`
#[macro_export]
macro_rules! path {
    ($($step:expr),* $(,)?) => { [$($crate::Step::from($step)),*] };
}

/// The key is there more than once, so nobody knows which one counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a key is there more than once")]
pub struct Twice;

/// One file. Two documents share nothing.
#[derive(Clone, PartialEq, Eq)]
pub struct Document {
    text: String,
    root: Node,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Document({} bytes)", self.text.len())
    }
}

impl Document {
    pub fn read(bytes: Vec<u8>) -> Result<Document, PlistError> {
        let text = read::text(bytes)?;
        let root = read::parse(&text)?;
        Ok(Document { text, root })
    }

    /// The whole file. Without a change these are the bytes that were read.
    pub fn bytes(&self) -> &[u8] {
        self.text.as_bytes()
    }

    pub fn root(&self) -> Entry<'_> {
        Entry { text: &self.text, node: &self.root }
    }

    /// `None` if it is not there.
    pub fn get(&self, path: &[Step]) -> Result<Option<Entry<'_>>, Twice> {
        let mut entry = self.root();
        for step in path {
            let next = match step {
                Step::Key(key) => entry.key(key)?,
                Step::Index(index) => entry.items().nth(*index).filter(|_| entry.kind() == Kind::Array),
            };
            let Some(next) = next else { return Ok(None) };
            entry = next;
        }
        Ok(Some(entry))
    }

    /// Where a dictionary has a key more than once. Such a file is never changed.
    pub fn twice(&self) -> Vec<Vec<Step>> {
        let mut found = Vec::new();
        look_for_twice(&self.root, &mut Vec::new(), &mut found);
        found
    }
}

fn look_for_twice(node: &Node, here: &mut Vec<Step>, found: &mut Vec<Vec<Step>>) {
    let mut seen = std::collections::BTreeMap::new();
    for (index, child) in node.children.iter().enumerate() {
        here.push(match &child.key {
            Some(key) => Step::Key(key.name.clone()),
            None => Step::Index(index),
        });
        if let Some(key) = &child.key {
            let count = seen.entry(&key.name).or_insert(0u32);
            *count += 1;
            if *count == 2 {
                found.push(here.clone());
            }
        }
        look_for_twice(&child.node, here, found);
        here.pop();
    }
}

/// One value in a document.
#[derive(Clone, Copy)]
pub struct Entry<'a> {
    text: &'a str,
    node: &'a Node,
}

impl fmt::Debug for Entry<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Entry({:?})", self.node.kind)
    }
}

impl<'a> Entry<'a> {
    pub fn kind(self) -> Kind {
        self.node.kind
    }

    /// What it says. A value that can't be read is told as such, and is never 0 or empty.
    pub fn value(self) -> Value {
        value::of(self.node.kind, self.raw())
    }

    /// The characters between the tags, as they are in the file.
    pub fn raw(self) -> &'a str {
        &self.text[self.node.inner.clone()]
    }

    /// The keys of a dictionary, in the order of the file.
    pub fn keys(self) -> impl Iterator<Item = &'a str> {
        self.node.children.iter().filter_map(|child| child.key.as_ref()).map(|key| key.name.as_str())
    }

    /// The values of an array or a dictionary, in the order of the file.
    pub fn items(self) -> impl Iterator<Item = Entry<'a>> {
        self.node.children.iter().map(move |child| Entry { text: self.text, node: &child.node })
    }

    pub fn len(self) -> usize {
        self.node.children.len()
    }

    pub fn is_empty(self) -> bool {
        self.node.children.is_empty()
    }

    fn key(self, name: &str) -> Result<Option<Entry<'a>>, Twice> {
        let mut same = self.node.children.iter().filter(|child| child.key.as_ref().is_some_and(|key| key.name == name));
        match (same.next(), same.next()) {
            (_, Some(_)) => Err(Twice),
            (found, None) => Ok(found.map(|child| Entry { text: self.text, node: &child.node })),
        }
    }
}
