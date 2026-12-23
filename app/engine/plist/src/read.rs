use crate::value::{decode, Kind};
use std::ops::Range;

/// A config is about 50 KB. Nobody has one of this size.
pub const MOST_BYTES: usize = 16 << 20;
/// A config has about six levels.
pub const MOST_DEPTH: usize = 64;

/// Never contains any text of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PlistError {
    #[error("the file is larger than a property list can be")]
    TooLarge,
    /// Apple's other form. OpenCore can't read it either.
    #[error("the file is a binary property list")]
    Binary,
    #[error("the file is not UTF-8 text")]
    NotUtf8,
    #[error("the file is damaged or no property list: {problem} at byte {at}")]
    Damaged { at: usize, problem: &'static str },
}

/// Places are byte positions in the text of the document.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Node {
    pub kind: Kind,
    /// With the tags.
    pub span: Range<usize>,
    /// Between the tags. For `true` and `false` the name of the tag.
    pub inner: Range<usize>,
    pub children: Vec<Child>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Child {
    /// Only in a dictionary.
    pub key: Option<Key>,
    pub node: Node,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Key {
    pub name: String,
    pub span: Range<usize>,
}

impl Child {
    /// The key and its value.
    pub fn span(&self) -> Range<usize> {
        self.key.as_ref().map_or(self.node.span.start, |key| key.span.start)..self.node.span.end
    }
}

pub(crate) fn text(bytes: Vec<u8>) -> Result<String, PlistError> {
    if bytes.len() > MOST_BYTES {
        return Err(PlistError::TooLarge);
    }
    if bytes.starts_with(b"bplist") {
        return Err(PlistError::Binary);
    }
    String::from_utf8(bytes).map_err(|_| PlistError::NotUtf8)
}

pub(crate) fn parse(text: &str) -> Result<Node, PlistError> {
    let mut reader = Reader { text, at: 0 };
    if reader.rest().starts_with('\u{feff}') {
        reader.at = '\u{feff}'.len_utf8();
    }
    if reader.rest().starts_with("<?xml") {
        let start = reader.at;
        let end = reader.after("?>")?;
        let head = &text[start..end];
        if let Some(at) = head.find("encoding") {
            let name = head[at + "encoding".len()..].trim_start_matches([' ', '\t', '=', '"', '\'']);
            if !name.get(..5).is_some_and(|name| name.eq_ignore_ascii_case("utf-8")) {
                return Err(PlistError::NotUtf8);
            }
        }
    }
    reader.skip()?;
    if reader.rest().starts_with("<!DOCTYPE") {
        let start = reader.at;
        let end = reader.after(">")?;
        // It could define words of its own.
        if text[start..end].contains('[') {
            return reader.fail("a document type with its own rules");
        }
        reader.skip()?;
    }
    let tag = reader.tag()?;
    if (tag.name, tag.closing, tag.empty) != ("plist", false, false) {
        return reader.fail("no plist tag");
    }
    reader.skip()?;
    let tag = reader.tag()?;
    let root = reader.node(tag, 0)?;
    reader.skip()?;
    reader.close("plist")?;
    reader.skip()?;
    if reader.at != text.len() {
        return reader.fail("something after the end");
    }
    Ok(root)
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

struct Tag<'a> {
    start: usize,
    name: &'a str,
    name_at: Range<usize>,
    closing: bool,
    /// `<dict/>`
    empty: bool,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn fail<T>(&self, problem: &'static str) -> Result<T, PlistError> {
        Err(PlistError::Damaged { at: self.at, problem })
    }

    /// Goes behind the next `end`.
    fn after(&mut self, end: &str) -> Result<usize, PlistError> {
        match self.rest().find(end) {
            Some(at) => {
                self.at += at + end.len();
                Ok(self.at)
            }
            None => self.fail("it ends too early"),
        }
    }

    /// Skips spaces, line ends and comments.
    fn skip(&mut self) -> Result<(), PlistError> {
        loop {
            self.at += self.rest().len() - self.rest().trim_start_matches([' ', '\t', '\r', '\n']).len();
            if !self.rest().starts_with("<!--") {
                return Ok(());
            }
            self.at += "<!--".len();
            self.after("-->")?;
        }
    }

    fn tag(&mut self) -> Result<Tag<'a>, PlistError> {
        let start = self.at;
        if !self.rest().starts_with('<') {
            return self.fail(if self.rest().is_empty() { "it ends too early" } else { "text outside of a value" });
        }
        self.at += 1;
        let closing = self.rest().starts_with('/');
        self.at += usize::from(closing);
        let name_start = self.at;
        let length = self.rest().bytes().take_while(u8::is_ascii_alphabetic).count();
        self.at += length;
        let name_at = name_start..self.at;
        let name = &self.text[name_at.clone()];
        let spaces = self.rest().len() - self.rest().trim_start_matches([' ', '\t', '\r', '\n']).len();
        // Only `plist` has something in its tag: the version.
        if name == "plist" && !closing && spaces > 0 {
            self.after(">")?;
            let empty = self.text[..self.at].ends_with("/>");
            return Ok(Tag { start, name, name_at, closing, empty });
        }
        self.at += spaces;
        let empty = !closing && self.rest().starts_with('/');
        self.at += usize::from(empty);
        if name.is_empty() || !self.rest().starts_with('>') {
            return self.fail("a tag that is not known");
        }
        self.at += 1;
        Ok(Tag { start, name, name_at, closing, empty })
    }

    fn close(&mut self, name: &str) -> Result<(), PlistError> {
        let tag = self.tag()?;
        if tag.closing && tag.name == name { Ok(()) } else { self.fail("a wrong end") }
    }

    /// The text up to the next tag, and the tag that ends it.
    fn words(&mut self, name: &str) -> Result<Range<usize>, PlistError> {
        let start = self.at;
        match self.rest().find('<') {
            Some(length) => self.at += length,
            None => return self.fail("it ends too early"),
        }
        let inner = start..self.at;
        self.close(name)?;
        Ok(inner)
    }

    fn node(&mut self, tag: Tag<'a>, depth: usize) -> Result<Node, PlistError> {
        let kind = match Kind::of(tag.name) {
            Some(kind) if !tag.closing => kind,
            _ => return self.fail("a tag that is not known"),
        };
        if depth >= MOST_DEPTH {
            return self.fail("too many levels");
        }
        let mut children = Vec::new();
        let inner = match kind {
            Kind::Bool => {
                if !tag.empty && !self.words(tag.name)?.is_empty() {
                    return self.fail("text in a yes or no");
                }
                tag.name_at
            }
            _ if tag.empty => self.at..self.at,
            Kind::Dict | Kind::Array => {
                let start = self.at;
                loop {
                    self.skip()?;
                    let next = self.tag()?;
                    if next.closing {
                        if next.name != tag.name {
                            return self.fail("a wrong end");
                        }
                        break start..next.start;
                    }
                    children.push(if kind == Kind::Dict { self.pair(next, depth)? } else { Child { key: None, node: self.node(next, depth + 1)? } });
                }
            }
            _ => self.words(tag.name)?,
        };
        Ok(Node { kind, span: tag.start..self.at, inner, children })
    }

    fn pair(&mut self, tag: Tag<'a>, depth: usize) -> Result<Child, PlistError> {
        if tag.name != "key" {
            return self.fail("a value without a key");
        }
        let inner = if tag.empty { self.at..self.at } else { self.words("key")? };
        let Some(name) = decode(&self.text[inner]) else { return self.fail("a key that can't be read") };
        let key = Key { name, span: tag.start..self.at };
        self.skip()?;
        let next = self.tag()?;
        if next.closing || next.name == "key" {
            return self.fail("a key without a value");
        }
        Ok(Child { key: Some(key), node: self.node(next, depth + 1)? })
    }
}
