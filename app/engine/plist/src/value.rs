use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Dict,
    Array,
    Text,
    Data,
    Integer,
    Real,
    Date,
    Bool,
}

impl Kind {
    pub(crate) fn of(tag: &str) -> Option<Kind> {
        Some(match tag {
            "dict" => Kind::Dict,
            "array" => Kind::Array,
            "string" => Kind::Text,
            "data" => Kind::Data,
            "integer" => Kind::Integer,
            "real" => Kind::Real,
            "date" => Kind::Date,
            "true" | "false" => Kind::Bool,
            _ => return None,
        })
    }
}

/// What a value says.
#[derive(Clone, PartialEq, Eq)]
pub enum Value {
    /// See [`crate::Entry::items`].
    Dict,
    Array,
    Text(String),
    Data(Vec<u8>),
    Integer(i128),
    /// OpenCore has no such type, so we only keep the text.
    Real(String),
    Date(String),
    Bool(bool),
    /// The type is known, but not what is in it.
    Unreadable(Kind),
}

/// Shows only the type, because the value can be a serial number.
impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Value::Dict => "Dict",
            Value::Array => "Array",
            Value::Text(_) => "Text",
            Value::Data(_) => "Data",
            Value::Integer(_) => "Integer",
            Value::Real(_) => "Real",
            Value::Date(_) => "Date",
            Value::Bool(_) => "Bool",
            Value::Unreadable(_) => "Unreadable",
        })
    }
}

/// `raw` is what is between the tags. For `true` and `false` it is the name of the tag.
pub(crate) fn of(kind: Kind, raw: &str) -> Value {
    let read = match kind {
        Kind::Dict => Some(Value::Dict),
        Kind::Array => Some(Value::Array),
        Kind::Text => decode(raw).map(Value::Text),
        Kind::Data => from_base64(raw).map(Value::Data),
        Kind::Integer => integer(raw).map(Value::Integer),
        Kind::Real => decode(raw).map(Value::Real),
        Kind::Date => decode(raw).map(Value::Date),
        Kind::Bool => Some(Value::Bool(raw == "true")),
    };
    read.unwrap_or(Value::Unreadable(kind))
}

fn integer(raw: &str) -> Option<i128> {
    let raw = raw.trim_matches([' ', '\t', '\r', '\n']);
    let (minus, digits) = raw.strip_prefix('-').map_or((false, raw), |rest| (true, rest));
    let (radix, digits) = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(rest) => (16, rest),
        None => (10, digits),
    };
    // `from_str_radix` takes a sign too, and "--1" is no number.
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let number = i128::from_str_radix(digits, radix).ok()?;
    let number = if minus { -number } else { number };
    (i128::from(i64::MIN)..=i128::from(u64::MAX)).contains(&number).then_some(number)
}

/// Replaces `&amp;` and the like, and makes all line ends the same, as XML asks for.
pub(crate) fn decode(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        plain(&rest[..at], &mut out);
        let end = at + rest[at..].find(';')?;
        out.push(match &rest[at + 1..end] {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            number => {
                let number = number.strip_prefix('#')?;
                let (radix, digits) = number.strip_prefix('x').map_or((10, number), |hex| (16, hex));
                if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return None;
                }
                char::from_u32(u32::from_str_radix(digits, radix).ok()?).filter(|c| allowed(*c) || *c == '\r')?
            }
        });
        rest = &rest[end + 1..];
    }
    plain(rest, &mut out);
    Some(out)
}

fn plain(text: &str, out: &mut String) {
    let mut before = ' ';
    for c in text.chars() {
        match c {
            '\r' => out.push('\n'),
            '\n' if before == '\r' => {}
            c => out.push(c),
        }
        before = c;
    }
}

/// XML can't have other characters, not even as a number.
pub(crate) fn allowed(c: char) -> bool {
    matches!(c, '\t' | '\n' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn from_base64(raw: &str) -> Option<Vec<u8>> {
    let letters: Vec<u8> = raw.bytes().filter(|byte| !b" \t\r\n".contains(byte)).collect();
    if letters.len() % 4 != 0 {
        return None;
    }
    let padding = letters.iter().rev().take_while(|byte| **byte == b'=').count();
    if padding > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(letters.len() / 4 * 3);
    for four in letters[..letters.len() - padding].chunks(4) {
        let mut bits = 0u32;
        for byte in four {
            bits = bits << 6 | BASE64.iter().position(|letter| letter == byte)? as u32;
        }
        bits <<= 6 * (4 - four.len());
        out.extend(&bits.to_be_bytes()[1..four.len()]);
    }
    Some(out)
}

fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let bits = three.iter().fold(0u32, |bits, byte| bits << 8 | u32::from(*byte)) << (8 * (3 - three.len()));
        for place in 0..4 {
            let letter = BASE64[(bits >> (18 - 6 * place) & 63) as usize];
            out.push(if place > three.len() { '=' } else { char::from(letter) });
        }
    }
    out
}

/// A value that a change writes.
#[derive(Clone, PartialEq, Eq)]
pub enum NewValue {
    Dict(Vec<(String, NewValue)>),
    Array(Vec<NewValue>),
    Text(String),
    Data(Vec<u8>),
    Integer(i64),
    Bool(bool),
}

impl fmt::Debug for NewValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "New({:?})", self.kind())
    }
}

impl NewValue {
    pub fn kind(&self) -> Kind {
        match self {
            NewValue::Dict(_) => Kind::Dict,
            NewValue::Array(_) => Kind::Array,
            NewValue::Text(_) => Kind::Text,
            NewValue::Data(_) => Kind::Data,
            NewValue::Integer(_) => Kind::Integer,
            NewValue::Bool(_) => Kind::Bool,
        }
    }

    /// The same is there already, however it was written. Not asked for lists.
    pub(crate) fn is(&self, value: &Value) -> bool {
        match (self, value) {
            (NewValue::Text(new), Value::Text(old)) => new == old,
            (NewValue::Data(new), Value::Data(old)) => new == old,
            (NewValue::Integer(new), Value::Integer(old)) => i128::from(*new) == *old,
            (NewValue::Bool(new), Value::Bool(old)) => new == old,
            _ => false,
        }
    }

    /// `line` is a line end with the indent of this value. `None` if a text has a character that
    /// can't be in the file, or a key is there twice.
    pub(crate) fn write(&self, line: &str, indent: &str, out: &mut String) -> Option<()> {
        let inner = format!("{line}{indent}");
        match self {
            NewValue::Dict(entries) if entries.is_empty() => out.push_str("<dict/>"),
            NewValue::Array(items) if items.is_empty() => out.push_str("<array/>"),
            NewValue::Dict(entries) => {
                let names: std::collections::BTreeSet<_> = entries.iter().map(|(name, _)| name).collect();
                if names.len() != entries.len() {
                    return None;
                }
                out.push_str("<dict>");
                for (name, value) in entries {
                    out.push_str(&inner);
                    write_key(name, out)?;
                    out.push_str(&inner);
                    value.write(&inner, indent, out)?;
                }
                out.push_str(line);
                out.push_str("</dict>");
            }
            NewValue::Array(items) => {
                out.push_str("<array>");
                for value in items {
                    out.push_str(&inner);
                    value.write(&inner, indent, out)?;
                }
                out.push_str(line);
                out.push_str("</array>");
            }
            NewValue::Text(text) => {
                out.push_str("<string>");
                encode(text, out)?;
                out.push_str("</string>");
            }
            NewValue::Data(bytes) => {
                out.push_str("<data>");
                out.push_str(&to_base64(bytes));
                out.push_str("</data>");
            }
            NewValue::Integer(number) => out.push_str(&format!("<integer>{number}</integer>")),
            NewValue::Bool(yes) => out.push_str(if *yes { "<true/>" } else { "<false/>" }),
        }
        Some(())
    }
}

pub(crate) fn write_key(name: &str, out: &mut String) -> Option<()> {
    out.push_str("<key>");
    encode(name, out)?;
    out.push_str("</key>");
    Some(())
}

fn encode(text: &str, out: &mut String) -> Option<()> {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if allowed(c) => out.push(c),
            _ => return None,
        }
    }
    Some(())
}
