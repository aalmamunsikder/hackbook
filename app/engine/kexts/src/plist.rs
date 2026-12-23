//! A small, strict reader for property lists (XML and binary) and an XML writer.
//!
//! Downloaded files are not trusted: the size, the depth and the number of values are
//! limited, and anything unusual is an error. External entities are never resolved.

use std::fmt::Write;

/// The largest file we read.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 32;
/// Binary files can name the same value many times, so a small file could grow without end.
const MAX_VALUES: usize = 200_000;
/// The same for the size of all texts and data together: one long text can be named often.
const MAX_CONTENT: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PlistError {
    #[error("the file is larger than 4 MiB")]
    TooLarge,
    #[error("the values are nested too deep, there are too many, or they are too long together")]
    TooComplex,
    #[error("{0} (at byte {1})")]
    Invalid(&'static str, usize),
    #[error("the file has no usable {0}")]
    Missing(&'static str),
}

/// One value. A dictionary keeps its order, so that a file can be written back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plist {
    Dict(Vec<(String, Plist)>),
    Array(Vec<Plist>),
    Text(String),
    Integer(i128),
    /// As written, because we never calculate with it.
    Real(String),
    Bool(bool),
    Date(String),
    Data(Vec<u8>),
}

impl Plist {
    pub fn read(bytes: &[u8]) -> Result<Plist, PlistError> {
        if bytes.len() > MAX_BYTES {
            return Err(PlistError::TooLarge);
        }
        if bytes.starts_with(b"bplist00") {
            return Binary::read(bytes);
        }
        let text = std::str::from_utf8(bytes).map_err(|e| PlistError::Invalid("not UTF-8 text", e.valid_up_to()))?;
        Xml { text, at: 0, values: 0 }.document()
    }

    pub fn dict(&self) -> Option<&[(String, Plist)]> {
        if let Plist::Dict(entries) = self { Some(entries) } else { None }
    }

    pub fn get(&self, key: &str) -> Option<&Plist> {
        self.dict()?.iter().find(|(name, _)| name == key).map(|(_, value)| value)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Plist> {
        let Plist::Dict(entries) = self else { return None };
        entries.iter_mut().find(|(name, _)| name == key).map(|(_, value)| value)
    }

    pub fn text(&self) -> Option<&str> {
        if let Plist::Text(text) = self { Some(text) } else { None }
    }

    /// The whole file as XML, in the layout that Apple's tools write.
    pub fn to_xml(&self) -> String {
        let mut out = String::from(concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
            "<plist version=\"1.0\">\n",
        ));
        self.write(&mut out, 0);
        out.push_str("</plist>\n");
        out
    }

    fn write(&self, out: &mut String, depth: usize) {
        let tabs = "\t".repeat(depth);
        // Writing to a String cannot fail.
        let _ = match self {
            Plist::Dict(entries) if entries.is_empty() => writeln!(out, "{tabs}<dict/>"),
            Plist::Dict(entries) => {
                let _ = writeln!(out, "{tabs}<dict>");
                for (key, value) in entries {
                    let _ = writeln!(out, "{tabs}\t<key>{}</key>", escape(key));
                    value.write(out, depth + 1);
                }
                writeln!(out, "{tabs}</dict>")
            }
            Plist::Array(items) if items.is_empty() => writeln!(out, "{tabs}<array/>"),
            Plist::Array(items) => {
                let _ = writeln!(out, "{tabs}<array>");
                items.iter().for_each(|item| item.write(out, depth + 1));
                writeln!(out, "{tabs}</array>")
            }
            Plist::Text(text) => writeln!(out, "{tabs}<string>{}</string>", escape(text)),
            Plist::Integer(number) => writeln!(out, "{tabs}<integer>{number}</integer>"),
            Plist::Real(text) => writeln!(out, "{tabs}<real>{}</real>", escape(text)),
            Plist::Bool(value) => writeln!(out, "{tabs}<{value}/>"),
            Plist::Date(text) => writeln!(out, "{tabs}<date>{}</date>", escape(text)),
            Plist::Data(bytes) => writeln!(out, "{tabs}<data>{}</data>", to_base64(bytes)),
        };
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let part = |at: usize| u32::from(chunk.get(at).copied().unwrap_or(0));
        let bits = part(0) << 16 | part(1) << 8 | part(2);
        for digit in 0..4 {
            let value = (bits >> (18 - 6 * digit) & 63) as usize;
            let letter = BASE64.get(value).copied().unwrap_or(b'=');
            out.push(if digit > chunk.len() { '=' } else { char::from(letter) });
        }
    }
    out
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let letters: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let body = letters.strip_suffix(b"==").or_else(|| letters.strip_suffix(b"=")).unwrap_or(&letters);
    if letters.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(letters.len() / 4 * 3);
    for chunk in body.chunks(4) {
        let mut bits = 0u32;
        for letter in chunk {
            let value = match letter {
                b'A'..=b'Z' => letter - b'A',
                b'a'..=b'z' => letter - b'a' + 26,
                b'0'..=b'9' => letter - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            bits = bits << 6 | u32::from(value);
        }
        bits <<= 6 * (4 - chunk.len() as u32);
        out.extend(bits.to_be_bytes().into_iter().skip(1).take(chunk.len().checked_sub(1)?));
    }
    Some(out)
}

// --- XML ---------------------------------------------------------------------

struct Xml<'a> {
    text: &'a str,
    at: usize,
    values: usize,
}

impl<'a> Xml<'a> {
    fn rest(&self) -> &'a str {
        self.text.get(self.at..).unwrap_or_default()
    }

    fn fail<T>(&self, why: &'static str) -> Result<T, PlistError> {
        Err(PlistError::Invalid(why, self.at))
    }

    fn take(&mut self, start: &str) -> bool {
        let found = self.rest().starts_with(start);
        if found {
            self.at += start.len();
        }
        found
    }

    /// Everything up to `end`, which is skipped as well.
    fn until(&mut self, end: &str) -> Result<&'a str, PlistError> {
        let rest = self.rest();
        let Some((part, _)) = rest.split_once(end) else { return self.fail("the file ends too early") };
        self.at += part.len() + end.len();
        Ok(part)
    }

    fn skip_space(&mut self) -> Result<(), PlistError> {
        loop {
            let rest = self.rest();
            self.at += rest.len() - rest.trim_start_matches([' ', '\t', '\r', '\n']).len();
            if !self.take("<!--") {
                return Ok(());
            }
            self.until("-->")?;
        }
    }

    fn document(mut self) -> Result<Plist, PlistError> {
        self.take("\u{feff}");
        if self.take("<?xml") {
            self.until("?>")?;
        }
        self.skip_space()?;
        if self.take("<!DOCTYPE") && self.until(">")?.contains(['[', '<']) {
            return self.fail("own entities are not allowed");
        }
        self.skip_space()?;
        if !self.take("<plist") || self.until(">")?.contains(['<', '/']) {
            return self.fail("not a property list");
        }
        let value = self.value(0)?;
        self.skip_space()?;
        if !self.take("</plist>") {
            return self.fail("expected the end of the list");
        }
        self.skip_space()?;
        if self.rest().is_empty() { Ok(value) } else { self.fail("text after the end") }
    }

    fn value(&mut self, depth: usize) -> Result<Plist, PlistError> {
        self.values += 1;
        if depth > MAX_DEPTH || self.values > MAX_VALUES {
            return Err(PlistError::TooComplex);
        }
        self.skip_space()?;
        if !self.take("<") {
            return self.fail("expected a value");
        }
        let tag = self.until(">")?;
        Ok(match tag {
            "true/" => Plist::Bool(true),
            "false/" => Plist::Bool(false),
            "dict/" => Plist::Dict(Vec::new()),
            "array/" => Plist::Array(Vec::new()),
            "string/" => Plist::Text(String::new()),
            "data/" => Plist::Data(Vec::new()),
            "dict" => Plist::Dict(self.entries(depth)?),
            "array" => {
                let mut items = Vec::new();
                loop {
                    self.skip_space()?;
                    if self.take("</array>") {
                        break Plist::Array(items);
                    }
                    items.push(self.value(depth + 1)?);
                }
            }
            "string" => Plist::Text(self.content("</string>")?),
            "date" => Plist::Date(self.content("</date>")?),
            "real" => Plist::Real(self.content("</real>")?),
            "integer" => {
                let text = self.content("</integer>")?;
                integer(text.trim()).ok_or(PlistError::Invalid("not a number", self.at))?
            }
            "data" => {
                let text = self.content("</data>")?;
                Plist::Data(from_base64(&text).ok_or(PlistError::Invalid("not base64 data", self.at))?)
            }
            _ => return self.fail("unknown kind of value"),
        })
    }

    fn entries(&mut self, depth: usize) -> Result<Vec<(String, Plist)>, PlistError> {
        let mut entries = Vec::new();
        let mut names = std::collections::BTreeSet::new();
        loop {
            self.skip_space()?;
            if self.take("</dict>") {
                return Ok(entries);
            }
            if !self.take("<key>") {
                return self.fail("expected a key");
            }
            let key = self.content("</key>")?;
            if !names.insert(key.clone()) {
                return self.fail("a key is used twice");
            }
            entries.push((key, self.value(depth + 1)?));
        }
    }

    /// Text up to the closing tag, with the five standard entities and numbers resolved.
    fn content(&mut self, end: &str) -> Result<String, PlistError> {
        let raw = self.until(end)?;
        if raw.contains('<') {
            return self.fail("a tag inside a text");
        }
        let mut parts = raw.split('&');
        let mut out = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let Some((name, rest)) = part.split_once(';') else { return self.fail("a broken entity") };
            let letter = match name {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => name.strip_prefix('#').and_then(|code| {
                    let number = match code.strip_prefix('x') {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => code.parse(),
                    };
                    number.ok().filter(|n| *n != 0).and_then(char::from_u32)
                }),
            };
            let Some(letter) = letter else { return self.fail("an unknown entity") };
            out.push(letter);
            out.push_str(rest);
        }
        Ok(out)
    }
}

fn integer(text: &str) -> Option<Plist> {
    let (minus, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text),
    };
    let number = match digits.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => digits.parse::<u64>(),
    };
    let number = i128::from(number.ok()?);
    Some(Plist::Integer(if minus { -number } else { number }))
}

// --- binary --------------------------------------------------------------------

struct Binary<'a> {
    bytes: &'a [u8],
    /// Where each value starts.
    offsets: Vec<usize>,
    ref_size: usize,
    values: usize,
    /// Bytes of all texts and data that were copied so far.
    content: usize,
}

const CUT: PlistError = PlistError::Invalid("a broken binary list", 0);

fn number(bytes: &[u8]) -> Result<u64, PlistError> {
    if !(1..=8).contains(&bytes.len()) {
        return Err(CUT);
    }
    Ok(bytes.iter().fold(0, |sum, byte| sum << 8 | u64::from(*byte)))
}

impl<'a> Binary<'a> {
    fn read(bytes: &'a [u8]) -> Result<Plist, PlistError> {
        // The last 32 bytes: 6 unused, two sizes, then count, first value, place of the offsets.
        let trailer = bytes.len().checked_sub(32).and_then(|at| bytes.get(at..)).ok_or(CUT)?;
        let field = |from: usize, len: usize| -> Result<usize, PlistError> {
            let part = trailer.get(from..from + len).ok_or(CUT)?;
            usize::try_from(number(part)?).map_err(|_| CUT)
        };
        let (offset_size, ref_size) = (field(6, 1)?, field(7, 1)?);
        let (count, top, table) = (field(8, 8)?, field(16, 8)?, field(24, 8)?);
        if count > MAX_VALUES {
            return Err(PlistError::TooComplex);
        }
        let end = count.checked_mul(offset_size).and_then(|len| len.checked_add(table)).ok_or(CUT)?;
        let table = bytes.get(table..end).filter(|_| offset_size > 0).ok_or(CUT)?;
        let offsets = table.chunks(offset_size).map(|o| usize::try_from(number(o)?).map_err(|_| CUT));
        let mut list = Binary { bytes, offsets: offsets.collect::<Result<_, _>>()?, ref_size, values: 0, content: 0 };
        list.value(top, 0)
    }

    fn slice(&self, at: usize, len: usize) -> Result<&'a [u8], PlistError> {
        self.bytes.get(at..at.checked_add(len).ok_or(CUT)?).ok_or(CUT)
    }

    /// Called before every copy, so that a small file can't fill the memory.
    fn count(&mut self, bytes: usize) -> Result<(), PlistError> {
        self.content = self.content.saturating_add(bytes);
        if self.content > MAX_CONTENT { Err(PlistError::TooComplex) } else { Ok(()) }
    }

    fn value(&mut self, index: usize, depth: usize) -> Result<Plist, PlistError> {
        self.values += 1;
        if depth > MAX_DEPTH || self.values > MAX_VALUES {
            return Err(PlistError::TooComplex);
        }
        let start = *self.offsets.get(index).ok_or(CUT)?;
        let marker = *self.bytes.get(start).ok_or(CUT)?;
        let (kind, low) = (marker >> 4, usize::from(marker & 15));
        let mut at = start + 1;
        // Long values store their length as a number of their own.
        let mut len = low;
        if matches!(kind, 4..=6 | 10 | 13) && low == 15 {
            let size = 1usize << (self.slice(at, 1)?.first().copied().ok_or(CUT)? & 15);
            len = usize::try_from(number(self.slice(at + 1, size)?)?).map_err(|_| CUT)?;
            at += 1 + size;
        }
        Ok(match kind {
            0 if marker == 8 => Plist::Bool(false),
            0 if marker == 9 => Plist::Bool(true),
            1 if low <= 3 => {
                let value = number(self.slice(at, 1 << low)?)?;
                // Only 8-byte numbers can be negative.
                Plist::Integer(if low == 3 { i128::from(value as i64) } else { i128::from(value) })
            }
            2 if matches!(low, 2 | 3) => {
                let bits = number(self.slice(at, 1 << low)?)?;
                let text = if low == 2 { f32::from_bits(bits as u32).to_string() } else { f64::from_bits(bits).to_string() };
                // A number can have more than 300 digits.
                self.count(text.len())?;
                Plist::Real(text)
            }
            4 => {
                let data = self.slice(at, len)?;
                self.count(len)?;
                Plist::Data(data.to_vec())
            }
            5 => {
                let text = self.slice(at, len)?;
                self.count(len)?;
                if !text.is_ascii() {
                    return Err(CUT);
                }
                Plist::Text(text.iter().map(|b| char::from(*b)).collect())
            }
            6 => {
                let raw = self.slice(at, len.checked_mul(2).ok_or(CUT)?)?;
                // Two bytes become up to three.
                self.count(len.saturating_mul(3))?;
                let units: Vec<u16> = raw.chunks_exact(2).map(|c| c.iter().fold(0, |n, b| n << 8 | u16::from(*b))).collect();
                Plist::Text(String::from_utf16(&units).map_err(|_| CUT)?)
            }
            10 => {
                let refs = self.refs(at, len)?;
                Plist::Array(refs.into_iter().map(|index| self.value(index, depth + 1)).collect::<Result<_, _>>()?)
            }
            13 => {
                let mut refs = self.refs(at, len.checked_mul(2).ok_or(CUT)?)?;
                let values = refs.split_off(len);
                let mut entries: Vec<(String, Plist)> = Vec::new();
                let mut names = std::collections::BTreeSet::new();
                for (key, value) in refs.into_iter().zip(values) {
                    let Plist::Text(key) = self.value(key, depth + 1)? else { return Err(CUT) };
                    if !names.insert(key.clone()) {
                        return Err(PlistError::Invalid("a key is used twice", start));
                    }
                    entries.push((key, self.value(value, depth + 1)?));
                }
                Plist::Dict(entries)
            }
            _ => return Err(PlistError::Invalid("unknown kind of value", start)),
        })
    }

    fn refs(&self, at: usize, count: usize) -> Result<Vec<usize>, PlistError> {
        let bytes = self.slice(at, count.checked_mul(self.ref_size).ok_or(CUT)?)?;
        // They could not all be read anyway. Nested lists would each hold such a long list.
        if count > MAX_VALUES {
            return Err(PlistError::TooComplex);
        }
        if self.ref_size == 0 {
            return Err(CUT);
        }
        bytes.chunks(self.ref_size).map(|r| usize::try_from(number(r)?).map_err(|_| CUT)).collect()
    }
}
