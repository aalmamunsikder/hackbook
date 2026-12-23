//! A small property list: just the parts that OpenCore reads. Our own, so that the same
//! input always gives the same bytes, and a wrong type can't be written by accident.

use std::collections::BTreeMap;
use std::fmt;

use hackbook_types::Bytes;

/// One value. Dictionaries are sorted by key. Arrays keep their order.
///
/// Its debug text shows only the type, because a finished config holds serial numbers.
#[derive(Clone, PartialEq, Eq)]
pub enum Value {
    Dict(BTreeMap<String, Value>),
    Array(Vec<Value>),
    Text(String),
    Data(Bytes),
    Integer(i64),
    Bool(bool),
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.type_name())
    }
}

impl Value {
    /// The XML name of the type. `bool` stands for `true` and `false`.
    pub const fn type_name(&self) -> &'static str {
        match self {
            Value::Dict(_) => "dict",
            Value::Array(_) => "array",
            Value::Text(_) => "string",
            Value::Data(_) => "data",
            Value::Integer(_) => "integer",
            Value::Bool(_) => "bool",
        }
    }

    pub const fn as_dict(&self) -> Option<&BTreeMap<String, Value>> {
        if let Value::Dict(dict) = self { Some(dict) } else { None }
    }

    pub const fn as_array(&self) -> Option<&Vec<Value>> {
        if let Value::Array(items) = self { Some(items) } else { None }
    }

    /// Follows dictionary keys.
    pub fn at<S: AsRef<str>>(&self, path: &[S]) -> Option<&Value> {
        path.iter().try_fold(self, |value, key| value.as_dict()?.get(key.as_ref()))
    }

    /// The value as text for "Details". Only for values without private data.
    pub fn describe(&self) -> String {
        match self {
            Value::Dict(dict) => format!("{} entries", dict.len()),
            Value::Array(items) => format!("{} entries", items.len()),
            Value::Text(text) => text.clone(),
            Value::Data(bytes) => bytes.to_string(),
            Value::Integer(number) => number.to_string(),
            Value::Bool(yes) => yes.to_string(),
        }
    }
}

/// Never contains any text of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PlistError {
    #[error("not a property list that OpenCore can read: {problem} at byte {at}")]
    Read { at: usize, problem: &'static str },
    #[error("a text has a character that is not allowed in the file")]
    ForbiddenCharacter,
}

const HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n";

/// UTF-8 text. Equal values give equal bytes.
pub fn write(value: &Value) -> Result<Vec<u8>, PlistError> {
    let mut out = HEADER.to_owned();
    write_value(&mut out, value, 0)?;
    out.push_str("</plist>\n");
    Ok(out.into_bytes())
}

fn write_value(out: &mut String, value: &Value, depth: usize) -> Result<(), PlistError> {
    let indent = "\t".repeat(depth);
    out.push_str(&indent);
    match value {
        Value::Dict(dict) if dict.is_empty() => out.push_str("<dict/>"),
        Value::Dict(dict) => {
            out.push_str("<dict>\n");
            for (key, value) in dict {
                out.push_str(&indent);
                out.push_str("\t<key>");
                escape(out, key)?;
                out.push_str("</key>\n");
                write_value(out, value, depth + 1)?;
            }
            out.push_str(&indent);
            out.push_str("</dict>");
        }
        Value::Array(items) if items.is_empty() => out.push_str("<array/>"),
        Value::Array(items) => {
            out.push_str("<array>\n");
            items.iter().try_for_each(|item| write_value(out, item, depth + 1))?;
            out.push_str(&indent);
            out.push_str("</array>");
        }
        Value::Text(text) => {
            out.push_str("<string>");
            escape(out, text)?;
            out.push_str("</string>");
        }
        Value::Data(bytes) => {
            out.push_str("<data>");
            encode_base64(out, bytes);
            out.push_str("</data>");
        }
        Value::Integer(number) => out.push_str(&format!("<integer>{number}</integer>")),
        Value::Bool(yes) => out.push_str(if *yes { "<true/>" } else { "<false/>" }),
    }
    out.push('\n');
    Ok(())
}

fn escape(out: &mut String, text: &str) -> Result<(), PlistError> {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' | '\n' => out.push(c),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => return Err(PlistError::ForbiddenCharacter),
            c => out.push(c),
        }
    }
    Ok(())
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64(out: &mut String, bytes: &[u8]) {
    for chunk in bytes.chunks(3) {
        let byte = |at: usize| u32::from(chunk.get(at).copied().unwrap_or(0));
        let group = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        for at in 0..4 {
            let index = (group >> (18 - 6 * at)) & 63;
            let digit = BASE64.get(index as usize).copied().unwrap_or(b'A');
            out.push(if at <= chunk.len() { char::from(digit) } else { '=' });
        }
    }
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if digits.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(digits.len() / 4 * 3);
    let last = (digits.len() / 4).saturating_sub(1);
    for (number, chunk) in digits.chunks(4).enumerate() {
        let padding = chunk.iter().rev().take_while(|b| **b == b'=').count();
        if padding > 2 || (padding > 0 && number != last) {
            return None;
        }
        let mut group = 0u32;
        for digit in chunk.iter().take(4 - padding) {
            group = (group << 6) | u32::try_from(BASE64.iter().position(|b| b == digit)?).ok()?;
        }
        group <<= 6 * padding;
        out.extend(group.to_be_bytes().iter().skip(1).take(3 - padding));
    }
    Some(out)
}

const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 32;

/// Reads a property list. Strict: a key that appears twice, an attribute or an unknown
/// type is an error.
pub fn read(bytes: &[u8]) -> Result<Value, PlistError> {
    let fail = |problem| PlistError::Read { at: 0, problem };
    if bytes.len() > MAX_BYTES {
        return Err(fail("the file is too large"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| fail("not UTF-8"))?;
    let mut reader = Reader { text: text.trim_start_matches('\u{feff}'), at: 0 };
    let start = reader.tag()?;
    if start != "plist" && start != "plist version=\"1.0\"" {
        return reader.fail("no plist at the start");
    }
    let tag = reader.tag()?;
    let value = reader.value(tag, 0)?;
    reader.expect("/plist")?;
    reader.skip()?;
    if !reader.rest().is_empty() {
        return reader.fail("text after the end");
    }
    Ok(value)
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn fail<T>(&self, problem: &'static str) -> Result<T, PlistError> {
        Err(PlistError::Read { at: self.at, problem })
    }

    fn rest(&self) -> &'a str {
        self.text.get(self.at..).unwrap_or_default()
    }

    /// Goes past `end` and returns what was before it.
    fn until(&mut self, end: &str) -> Result<&'a str, PlistError> {
        let Some((before, _)) = self.rest().split_once(end) else { return self.fail("the file ends too early") };
        self.at += before.len() + end.len();
        Ok(before)
    }

    /// Spaces, comments, the XML line and the document type.
    fn skip(&mut self) -> Result<(), PlistError> {
        loop {
            let rest = self.rest();
            let trimmed = rest.trim_start_matches([' ', '\t', '\r', '\n']);
            self.at += rest.len() - trimmed.len();
            if trimmed.starts_with("<!--") {
                self.until("-->")?;
            } else if trimmed.starts_with("<?") {
                self.until("?>")?;
            } else if trimmed.starts_with("<!DOCTYPE") {
                // A document type with its own rules inside could define entities.
                if self.until(">")?.contains('[') {
                    return self.fail("a document type that we don't accept");
                }
            } else {
                return Ok(());
            }
        }
    }

    fn tag(&mut self) -> Result<&'a str, PlistError> {
        self.skip()?;
        if !self.rest().starts_with('<') {
            return self.fail("a tag was expected");
        }
        self.at += 1;
        Ok(self.until(">")?.trim_end())
    }

    fn expect(&mut self, tag: &str) -> Result<(), PlistError> {
        if self.tag()? == tag { Ok(()) } else { self.fail("another tag was expected") }
    }

    fn content(&mut self, end: &str) -> Result<&'a str, PlistError> {
        let content = self.until(end)?;
        if content.contains('<') { self.fail("a tag inside a simple value") } else { Ok(content) }
    }

    fn plain(&mut self, end: &str) -> Result<String, PlistError> {
        let content = self.content(end)?;
        unescape(content).map_or_else(|| self.fail("an unknown character code"), Ok)
    }

    fn value(&mut self, tag: &str, depth: usize) -> Result<Value, PlistError> {
        if depth > MAX_DEPTH {
            return self.fail("nested too deeply");
        }
        match tag {
            "true/" => Ok(Value::Bool(true)),
            "false/" => Ok(Value::Bool(false)),
            "dict/" => Ok(Value::Dict(BTreeMap::new())),
            "array/" => Ok(Value::Array(Vec::new())),
            "string/" => Ok(Value::Text(String::new())),
            "data/" => Ok(Value::Data(Bytes::default())),
            "string" => self.plain("</string>").map(Value::Text),
            "data" => {
                let content = self.content("</data>")?;
                decode_base64(content).map_or_else(|| self.fail("damaged data"), |b| Ok(Value::Data(b.into())))
            }
            "integer" => {
                let content = self.content("</integer>")?.trim();
                content.parse().map_or_else(|_| self.fail("not a whole number"), |n| Ok(Value::Integer(n)))
            }
            "array" => {
                let mut items = Vec::new();
                loop {
                    match self.tag()? {
                        "/array" => return Ok(Value::Array(items)),
                        tag => items.push(self.value(tag, depth + 1)?),
                    }
                }
            }
            "dict" => {
                let mut dict = BTreeMap::new();
                loop {
                    match self.tag()? {
                        "/dict" => return Ok(Value::Dict(dict)),
                        "key" => {}
                        _ => return self.fail("a key was expected"),
                    }
                    let key = self.plain("</key>")?;
                    let tag = self.tag()?;
                    let value = self.value(tag, depth + 1)?;
                    if dict.insert(key, value).is_some() {
                        return self.fail("the same key twice");
                    }
                }
            }
            _ => self.fail("a type that OpenCore does not use"),
        }
    }
}

fn unescape(text: &str) -> Option<String> {
    let mut parts = text.split('&');
    let mut out = parts.next()?.to_owned();
    for part in parts {
        let (code, rest) = part.split_once(';')?;
        out.push(match code {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let number = code.strip_prefix('#')?;
                let number = match number.strip_prefix('x') {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => number.parse(),
                };
                char::from_u32(number.ok()?)?
            }
        });
        out.push_str(rest);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(entries: &[(&str, Value)]) -> Value {
        Value::Dict(entries.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect())
    }

    fn body(xml: &str) -> Result<Value, PlistError> {
        read(format!("{HEADER}{xml}</plist>").as_bytes())
    }

    #[test]
    fn a_file_has_a_fixed_form() {
        let value = dict(&[
            ("b", Value::Array(vec![Value::Integer(-1), Value::Bool(true)])),
            ("a & <b>", Value::Text("1 < 2 && \"x\"".into())),
            ("Data", Value::Data([1, 2, 3, 4].into())),
            ("Empty", dict(&[])),
        ]);
        let xml = String::from_utf8(write(&value).unwrap()).unwrap();
        let expected = "<dict>\n\t<key>Data</key>\n\t<data>AQIDBA==</data>\n\t<key>Empty</key>\n\t<dict/>\n\
                        \t<key>a &amp; &lt;b&gt;</key>\n\t<string>1 &lt; 2 &amp;&amp; \"x\"</string>\n\
                        \t<key>b</key>\n\t<array>\n\t\t<integer>-1</integer>\n\t\t<true/>\n\t</array>\n</dict>\n</plist>\n";
        assert_eq!(xml, format!("{HEADER}{expected}"));
        assert!(read(xml.as_bytes()).unwrap() == value);
    }

    #[test]
    fn data_of_every_length_survives() {
        for length in 0..70u8 {
            let value = Value::Data((0..length).map(|n| n.wrapping_mul(37)).collect::<Vec<u8>>().into());
            assert!(read(&write(&value).unwrap()).unwrap() == value, "{length}");
        }
        for (bytes, text) in [(&b""[..], ""), (b"f", "Zg=="), (b"fo", "Zm8="), (b"foo", "Zm9v"), (b"foob", "Zm9vYg==")] {
            let mut out = String::new();
            encode_base64(&mut out, bytes);
            assert_eq!(out, text);
        }
        for bad in ["A", "AA=A", "====", "Zg==Zg==", "Z*=="] {
            assert_eq!(decode_base64(bad), None, "{bad}");
        }
    }

    #[test]
    fn characters_that_xml_cannot_hold_are_refused() {
        for bad in ["\0", "a\u{1b}b", "\r", "\u{ffff}"] {
            assert_eq!(write(&Value::Text(bad.into())), Err(PlistError::ForbiddenCharacter));
        }
        let text = Value::Text("  Müller\t\n漢 ".into());
        assert!(read(&write(&text).unwrap()).unwrap() == text);
    }

    #[test]
    fn other_forms_of_the_same_file_can_be_read() {
        let value = body("<!-- x --> <dict><key>a</key><string/><key>b</key><data>\n\tAQID\n\t</data><key>c</key><string>&#65;&#x42;&quot;&apos;</string></dict>");
        let expected =
            dict(&[("a", Value::Text(String::new())), ("b", Value::Data([1, 2, 3].into())), ("c", Value::Text("AB\"'".into()))]);
        assert!(value.unwrap() == expected);
    }

    #[test]
    fn damaged_files_give_an_error() {
        let deep = "<array>".repeat(100_000);
        let bad = [
            "", "<dict>", "<dict><key>a</key></dict>", "<dict><string>a</string></dict>", "<real>1</real>",
            "<dict><key>a</key><true/><key>a</key><true/></dict>", "<integer>1.5</integer>", "<integer></integer>",
            "<string>&bad;</string>", "<string>&amp</string>", "<string><b></string>", "<data>A</data>", "<true/><true/>",
            "<dict a=\"b\"/>", deep.as_str(), "é", "<é>", "<string>é",
        ];
        for xml in bad {
            assert!(body(xml).is_err(), "{:.60}", xml);
        }
        for raw in [&b""[..], b"\xff\xfe", b"bplist00", b"<plist>", b"<!DOCTYPE x [<!ENTITY a \"b\">]><plist><true/></plist>"] {
            assert!(read(raw).is_err());
        }
        // Cut a good file at every place.
        let good = write(&dict(&[("k", Value::Array(vec![Value::Text("é".into())]))])).unwrap();
        for end in 0..good.len() - 1 {
            assert!(read(good.get(..end).unwrap()).is_err(), "{end}");
        }
    }

    #[test]
    fn debug_text_shows_only_the_type() {
        let value = dict(&[("SystemSerialNumber", Value::Text("SECRET".into()))]);
        assert_eq!(format!("{value:?}"), "dict");
    }
}
