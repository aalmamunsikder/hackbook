//! ACPI Machine Language: what the reader, the evaluator and the writer share.

pub(crate) mod eval;
pub(crate) mod opcodes;
pub(crate) mod reader;
pub(crate) mod writer;

use std::cell::Cell;

use hackbook_types::AcpiPath;

/// One name, always four characters: `EC__`.
pub(crate) type Seg = [u8; 4];

/// An absolute path as its names. Empty means the root.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Path(pub Vec<Seg>);

impl Path {
    pub fn child(&self, name: Seg) -> Path {
        Path(self.0.iter().copied().chain([name]).collect())
    }

    /// `None` for the root, which has no text form there.
    pub fn to_acpi(&self) -> Option<AcpiPath> {
        let names: Vec<_> = self.0.iter().map(|seg| std::str::from_utf8(seg).ok()).collect::<Option<_>>()?;
        names.join(".").parse().ok()
    }
}

impl From<&AcpiPath> for Path {
    fn from(path: &AcpiPath) -> Self {
        Path(path.segments().collect())
    }
}

/// The question "should I stop?" of whoever waits for the plan.
pub(crate) struct Stop<'a> {
    ask: &'a dyn Fn() -> bool,
    /// One "yes" is final: whatever was read after it is not complete.
    said_yes: Cell<bool>,
}

impl<'a> Stop<'a> {
    pub fn when(ask: &'a dyn Fn() -> bool) -> Self {
        Stop { ask, said_yes: Cell::new(false) }
    }

    pub const fn never() -> Self {
        Stop { ask: &|| false, said_yes: Cell::new(false) }
    }

    pub fn now(&self) -> bool {
        if !self.said_yes.get() {
            self.said_yes.set((self.ask)());
        }
        self.said_yes.get()
    }
}

/// Reading failed at this place. The reader marks the area and goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bad;

/// The text form of a packed id: `PNP0C09`.
pub(crate) fn eisa_text(value: u32) -> Option<String> {
    let [a, b, c, d] = value.to_le_bytes();
    let letters = u16::from_be_bytes([a, b]);
    let letter = |shift: u16| {
        u8::try_from((letters >> shift) & 0x1f).ok().map(|n| char::from(n + 0x40)).filter(char::is_ascii_uppercase)
    };
    let ok = letters >> 15 == 0;
    ok.then_some(())?;
    Some(format!("{}{}{}{c:02X}{d:02X}", letter(10)?, letter(5)?, letter(0)?))
}

/// The packed form of an id with three capital letters and four hex digits.
pub(crate) fn eisa_id(text: &str) -> Option<u32> {
    let [a, b, c, digits @ ..] = text.as_bytes() else { return None };
    let letter = |l: &u8| l.is_ascii_uppercase().then(|| u16::from(l - 0x40));
    let letters = (letter(a)? << 10 | letter(b)? << 5 | letter(c)?).to_be_bytes();
    if digits.len() != 4 || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let number = u16::from_str_radix(text.get(3..)?, 16).ok()?.to_be_bytes();
    Some(u32::from_le_bytes([letters[0], letters[1], number[0], number[1]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_ids_follow_t02() {
        for (text, bytes) in
            [("PNP0B00", [0x41, 0xd0, 0x0b, 0x00]), ("APP9876", [0x06, 0x10, 0x98, 0x76]), ("APP0002", [0x06, 0x10, 0, 2])]
        {
            assert_eq!(eisa_id(text), Some(u32::from_le_bytes(bytes)));
            assert_eq!(eisa_text(u32::from_le_bytes(bytes)).as_deref(), Some(text));
        }
        assert_eq!((eisa_id("ACPI0007"), eisa_id("pnp0B00"), eisa_id("PNP+B00")), (None, None, None));
        assert_eq!((eisa_text(0), eisa_text(u32::MAX)), (None, None));
    }
}
