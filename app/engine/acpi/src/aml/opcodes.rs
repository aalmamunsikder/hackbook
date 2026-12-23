//! The operands of every expression opcode.
//!
//! Facts from the ACPI specification, chapter 20, and ACPICA's opcode table. The
//! rows were cross-checked against OpCore Simplify (see `reference_data.rs`).

/// What follows an opcode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arg {
    /// A value: a constant, a variable, a name, a call or another expression.
    Term,
    /// A place to store to or to look at. A name here is not called.
    Place,
    /// A plain name.
    Name,
    /// Fixed bytes.
    Raw(u8),
}

/// `None` for bytes that do not start an expression. Two-byte opcodes are `0x5Bxx`.
pub(crate) fn operands(op: u16) -> Option<&'static [Arg]> {
    use Arg::*;
    Some(match op {
        // Store, CopyObject
        0x70 => &[Term, Place],
        0x9D => &[Term, Place],
        // RefOf, Increment, Decrement, SizeOf, ObjectType
        0x71 | 0x75 | 0x76 | 0x87 | 0x8E => &[Place],
        // Add, Concat, Subtract, Multiply, shifts, bit logic, ConcatRes, Mod, Index, ToString
        0x72..=0x74 | 0x77 | 0x79..=0x7F | 0x84 | 0x85 | 0x88 | 0x9C => &[Term, Term, Place],
        // Divide
        0x78 => &[Term, Term, Place, Place],
        // Not, FindSetLeftBit, FindSetRightBit, conversions
        0x80..=0x82 | 0x96..=0x99 => &[Term, Place],
        // DerefOf, LNot, Return
        0x83 | 0x92 | 0xA4 => &[Term],
        // Notify
        0x86 => &[Place, Term],
        // Match
        0x89 => &[Term, Raw(1), Term, Raw(1), Term, Term],
        // LAnd, LOr, LEqual, LGreater, LLess
        0x90 | 0x91 | 0x93..=0x95 => &[Term, Term],
        // Mid
        0x9E => &[Term, Term, Term, Place],
        // Continue, Noop, Break, BreakPoint
        0x9F | 0xA3 | 0xA5 | 0xCC => &[],
        // CondRefOf
        0x5B12 => &[Place, Place],
        // LoadTable
        0x5B1F => &[Term; 6],
        // Load
        0x5B20 => &[Name, Place],
        // Stall, Sleep
        0x5B21 | 0x5B22 => &[Term],
        // Acquire
        0x5B23 => &[Place, Raw(2)],
        // Signal, Reset, Release
        0x5B24 | 0x5B26 | 0x5B27 => &[Place],
        // Wait
        0x5B25 => &[Place, Term],
        // FromBCD, ToBCD
        0x5B28 | 0x5B29 => &[Term, Place],
        // Revision, Debug, Timer
        0x5B30 | 0x5B31 | 0x5B33 => &[],
        // Fatal
        0x5B32 => &[Raw(1), Raw(4), Term],
        _ => return None,
    })
}

/// Bytes of a number constant, the opcode included.
pub(crate) fn constant_size(op: u8) -> Option<usize> {
    Some(match op {
        0x00 | 0x01 | 0xFF => 1,
        0x0A => 2,
        0x0B => 3,
        0x0C => 5,
        0x0E => 9,
        _ => return None,
    })
}

/// A byte that a name string can start with, apart from the empty name.
pub(crate) const fn starts_name(byte: u8) -> bool {
    matches!(byte, b'\\' | b'^' | 0x2E | 0x2F | b'A'..=b'Z' | b'_')
}

pub(crate) fn is_segment(seg: &[u8]) -> bool {
    matches!(seg, [first, rest @ ..] if rest.len() == 3
        && (first.is_ascii_uppercase() || *first == b'_')
        && rest.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_'))
}
