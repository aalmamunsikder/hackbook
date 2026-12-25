//! A second decoder for ACPI Machine Language. It exists only to check the first one
//! (`aml/reader.rs`) and the writer, so it shares no code with them. It follows the
//! grammar of the ACPI specification, chapter 20, one function for each part of the
//! grammar, and it builds the whole tree. Speed and hostile input do not matter here.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::ops::Range;

pub type Seg = [u8; 4];
pub type Names = Vec<Seg>;

/// A name as it is written. `at` is the place of the first four letters.
#[derive(Clone, Debug, PartialEq)]
pub struct NameString {
    pub root: bool,
    pub up: usize,
    pub segs: Names,
    pub at: usize,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub at: usize,
    pub end: usize,
    pub what: What,
}

#[derive(Clone, Debug)]
pub enum What {
    Int(u64),
    Text(Range<usize>),
    /// The size and the place of the bytes.
    Buffer(Box<Item>, Range<usize>),
    /// The place after the count.
    Package(u8, Vec<Item>, Range<usize>),
    VarPackage(Box<Item>, Vec<Item>),
    /// `NullName`: the result goes nowhere.
    Nothing,
    Local(u8),
    Arg(u8),
    Name(NameString),
    Call(NameString, Vec<Item>),
    /// Everything of the table `OPERATORS`.
    Op(&'static str, Vec<Item>),
    /// `Scope`, `Device`, `ThermalZone`, `Processor` and `PowerResource` with their numbers.
    Block(&'static str, NameString, Vec<u64>, Vec<Item>, Range<usize>),
    /// The flags byte.
    Method(NameString, u8, Vec<Item>, Range<usize>),
    If(Box<Item>, Vec<Item>),
    Else(Vec<Item>),
    While(Box<Item>, Vec<Item>),
    Named(NameString, Box<Item>),
    Alias(NameString, NameString),
    External(NameString, u8, u8),
    Region(NameString, u8, Vec<Item>),
    TableRegion(NameString, Vec<Item>),
    /// `Field`, `IndexField`, `BankField`: names, bank value, flags, units.
    Field(&'static str, Vec<NameString>, Vec<Item>, u8, Vec<Unit>),
    BufferField(&'static str, Vec<Item>, NameString),
    Mutex(NameString, u8),
    Event(NameString),
    /// From here to the end of the block nothing could be read.
    Unread(&'static str),
}

#[derive(Clone, Debug)]
pub enum Unit {
    Named(Seg, u64, usize),
    Reserved(u64),
    Access(u8, u8),
    ExtendedAccess(u8, u8, u8),
    Connection(Item),
}

/// `(opcode, name, operands, may stand where a value is expected)`. The operands:
/// `T` TermArg, `S` SuperName, `G` Target, `N` SimpleName, `P` NameString,
/// `B` ByteData, `W` WordData, `D` DWordData.
pub const OPERATORS: [(u16, &str, &str, bool); 61] = [
    (0x70, "Store", "TS", true),
    (0x71, "RefOf", "S", true),
    (0x72, "Add", "TTG", true),
    (0x73, "Concatenate", "TTG", true),
    (0x74, "Subtract", "TTG", true),
    (0x75, "Increment", "S", true),
    (0x76, "Decrement", "S", true),
    (0x77, "Multiply", "TTG", true),
    (0x78, "Divide", "TTGG", true),
    (0x79, "ShiftLeft", "TTG", true),
    (0x7A, "ShiftRight", "TTG", true),
    (0x7B, "And", "TTG", true),
    (0x7C, "NAnd", "TTG", true),
    (0x7D, "Or", "TTG", true),
    (0x7E, "NOr", "TTG", true),
    (0x7F, "XOr", "TTG", true),
    (0x80, "Not", "TG", true),
    (0x81, "FindSetLeftBit", "TG", true),
    (0x82, "FindSetRightBit", "TG", true),
    (0x83, "DerefOf", "T", true),
    (0x84, "ConcatenateResTemplate", "TTG", true),
    (0x85, "Mod", "TTG", true),
    (0x86, "Notify", "ST", false),
    (0x87, "SizeOf", "S", true),
    (0x88, "Index", "TTG", true),
    (0x89, "Match", "TBTBTT", true),
    (0x8E, "ObjectType", "S", true),
    (0x90, "LAnd", "TT", true),
    (0x91, "LOr", "TT", true),
    (0x92, "LNot", "T", true),
    (0x93, "LEqual", "TT", true),
    (0x94, "LGreater", "TT", true),
    (0x95, "LLess", "TT", true),
    (0x96, "ToBuffer", "TG", true),
    (0x97, "ToDecimalString", "TG", true),
    (0x98, "ToHexString", "TG", true),
    (0x99, "ToInteger", "TG", true),
    (0x9C, "ToString", "TTG", true),
    (0x9D, "CopyObject", "TN", true),
    (0x9E, "Mid", "TTTG", true),
    (0x9F, "Continue", "", false),
    (0xA3, "Noop", "", false),
    (0xA4, "Return", "T", false),
    (0xA5, "Break", "", false),
    (0xCC, "BreakPoint", "", false),
    (0x5B12, "CondRefOf", "SG", true),
    (0x5B1F, "LoadTable", "TTTTTT", true),
    (0x5B20, "Load", "PG", true),
    (0x5B21, "Stall", "T", false),
    (0x5B22, "Sleep", "T", false),
    (0x5B23, "Acquire", "SW", true),
    (0x5B24, "Signal", "S", false),
    (0x5B25, "Wait", "ST", true),
    (0x5B26, "Reset", "S", false),
    (0x5B27, "Release", "S", false),
    (0x5B28, "FromBCD", "TG", true),
    (0x5B29, "ToBCD", "TG", true),
    (0x5B30, "Revision", "", true),
    (0x5B31, "Debug", "", true),
    (0x5B32, "Fatal", "BDT", false),
    (0x5B33, "Timer", "", true),
];

/// What a name stands for when it is used: how many arguments follow.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Arity {
    count: u8,
    /// Only an `External` says so.
    foreign: bool,
    /// Table and place of a declaration inside a method. Before it, the name is not there.
    local: Option<(usize, usize)>,
}

type Fail = &'static str;
type Read<T> = Result<(T, usize), Fail>;

struct Parser<'a> {
    data: &'a [u8],
    table: usize,
    arity: &'a Known,
}

impl Parser<'_> {
    fn byte(&self, at: usize, end: usize) -> Result<u8, Fail> {
        if at < end { Ok(self.data[at]) } else { Err("cut off") }
    }

    fn number(&self, at: usize, size: usize, end: usize) -> Read<u64> {
        if at + size > end {
            return Err("cut off");
        }
        let value = (0..size).map(|n| u64::from(self.data[at + n]) << (8 * n)).sum();
        Ok((value, at + size))
    }

    /// PkgLength as a number, and the place after it.
    fn length(&self, at: usize, end: usize) -> Read<usize> {
        let lead = self.byte(at, end)?;
        let follow = usize::from(lead >> 6);
        if follow == 0 {
            return Ok((usize::from(lead & 0b11_1111), at + 1));
        }
        let (high, next) = self.number(at + 1, follow, end)?;
        Ok((high as usize * 16 + usize::from(lead & 0b1111), next))
    }

    /// The area that a PkgLength at `at` covers.
    fn area(&self, at: usize, end: usize) -> Result<Range<usize>, Fail> {
        let (length, start) = self.length(at, end)?;
        let stop = at + length;
        if stop < start || stop > end { Err("impossible length") } else { Ok(start..stop) }
    }

    fn name(&self, at: usize, end: usize) -> Read<NameString> {
        let (mut at, mut root, mut up) = (at, false, 0);
        if self.byte(at, end)? == 0x5C {
            root = true;
            at += 1;
        } else {
            while self.byte(at, end)? == 0x5E {
                up += 1;
                at += 1;
            }
        }
        let (count, first) = match self.byte(at, end)? {
            0x00 => (0, at + 1),
            0x2E => (2, at + 1),
            0x2F => (usize::from(self.byte(at + 1, end)?), at + 2),
            _ => (1, at),
        };
        let mut segs = Vec::new();
        for n in 0..count {
            let start = first + 4 * n;
            if start + 4 > end {
                return Err("cut off");
            }
            let seg: Seg = self.data[start..start + 4].try_into().unwrap();
            let lead = |c: u8| c == b'_' || c.is_ascii_uppercase();
            if !lead(seg[0]) || !seg[1..].iter().all(|c| lead(*c) || c.is_ascii_digit()) {
                return Err("not a name");
            }
            segs.push(seg);
        }
        Ok((NameString { root, up, segs, at: first }, first + 4 * count))
    }

    /// The name of something that is declared here. It must have a place and letters.
    fn new_name(&self, at: usize, end: usize, scope: &Names) -> Read<NameString> {
        let (name, next) = self.name(at, end)?;
        if name.segs.is_empty() || place(scope, &name).is_none() { Err("no name to declare") } else { Ok((name, next)) }
    }

    fn opcode(&self, at: usize, end: usize) -> Read<u16> {
        let lead = self.byte(at, end)?;
        if lead == 0x5B { Ok((0x5B00 | u16::from(self.byte(at + 1, end)?), at + 2)) } else { Ok((lead.into(), at + 1)) }
    }

    /// TermList. If one term fails, the rest of the block stays unread.
    fn term_list(&self, area: Range<usize>, scope: &Names) -> Vec<Item> {
        let (mut items, mut at) = (Vec::new(), area.start);
        while at < area.end {
            match self.recover(at, area.end, |at, end| self.term_obj(at, end, scope)) {
                Ok((item, next)) => {
                    items.push(item);
                    at = next;
                }
                Err(why) => {
                    items.push(Item { at, end: area.end, what: What::Unread(why) });
                    break;
                }
            }
        }
        items
    }

    /// Something with a PkgLength can be stepped over, even if its inside is unclear.
    fn recover(&self, at: usize, end: usize, read: impl Fn(usize, usize) -> Read<Item>) -> Read<Item> {
        read(at, end).or_else(|why| {
            let (op, first) = self.opcode(at, end)?;
            let has_length = matches!(op, 0x10..=0x14 | 0xA0..=0xA2 | 0x5B81..=0x5B87);
            let area = self.area(first, end).ok().filter(|_| has_length).ok_or(why)?;
            Ok((Item { at: area.start, end: area.end, what: What::Unread(why) }, area.end))
        })
    }

    /// TermObj: an object, a statement or an expression.
    fn term_obj(&self, at: usize, end: usize, scope: &Names) -> Read<Item> {
        let (op, first) = self.opcode(at, end)?;
        let inside = |name: &NameString| place(scope, name).ok_or("above the root");
        let (what, next) = match op {
            0x06 => {
                let (old, next) = self.name(first, end)?;
                let (new, next) = self.new_name(next, end, scope)?;
                (What::Alias(old, new), next)
            }
            0x08 => {
                let (name, next) = self.new_name(first, end, scope)?;
                let (value, next) = self.term_arg(next, end, scope)?;
                (What::Named(name, Box::new(value)), next)
            }
            0x10 | 0x5B82 | 0x5B83 | 0x5B84 | 0x5B85 => {
                let area = self.area(first, end)?;
                let (name, mut next) = match op {
                    0x10 => self.name(area.start, area.end)?,
                    _ => self.new_name(area.start, area.end, scope)?,
                };
                let (word, sizes): (_, &[usize]) = match op {
                    0x10 => ("Scope", &[]),
                    0x5B82 => ("Device", &[]),
                    0x5B83 => ("Processor", &[1, 4, 1]),
                    0x5B84 => ("PowerResource", &[1, 2]),
                    _ => ("ThermalZone", &[]),
                };
                let mut numbers = Vec::new();
                for size in sizes {
                    let (value, after) = self.number(next, *size, area.end)?;
                    numbers.push(value);
                    next = after;
                }
                // A scope that is not where it says is found when the names are worked
                // out. For the number of arguments, both places are tried.
                let inner = if op == 0x10 { self.scope_target(scope, &name)? } else { inside(&name)? };
                let body = next..area.end;
                (What::Block(word, name, numbers, self.term_list(body.clone(), &inner), body), area.end)
            }
            0x14 => {
                let area = self.area(first, end)?;
                let (name, next) = self.new_name(area.start, area.end, scope)?;
                let flags = self.byte(next, area.end)?;
                let code = next + 1..area.end;
                let inner = inside(&name)?;
                (What::Method(name, flags, self.term_list(code.clone(), &inner), code), area.end)
            }
            0x15 => {
                let (name, next) = self.new_name(first, end, scope)?;
                (What::External(name, self.byte(next, end)?, self.byte(next + 1, end)?), next + 2)
            }
            0xA0 | 0xA2 => {
                let area = self.area(first, end)?;
                // Made by our own repair: never true, and what follows is no code any more.
                if op == 0xA0 && self.data[area.clone()].starts_with(&[0, 0xA3, 0xA3]) {
                    let (test, _) = self.term_arg(area.start, area.end, scope)?;
                    return Ok((Item { at, end: area.end, what: What::If(Box::new(test), Vec::new()) }, area.end));
                }
                let (test, next) = self.term_arg(area.start, area.end, scope)?;
                let body = self.term_list(next..area.end, scope);
                (if op == 0xA0 { What::If(Box::new(test), body) } else { What::While(Box::new(test), body) }, area.end)
            }
            0xA1 => {
                let area = self.area(first, end)?;
                (What::Else(self.term_list(area.clone(), scope)), area.end)
            }
            0x8A | 0x8B | 0x8C | 0x8D | 0x8F | 0x5B13 => {
                let word = match op {
                    0x8A => "CreateDWordField",
                    0x8B => "CreateWordField",
                    0x8C => "CreateByteField",
                    0x8D => "CreateBitField",
                    0x8F => "CreateQWordField",
                    _ => "CreateField",
                };
                let (values, next) = self.term_args(if op == 0x5B13 { 3 } else { 2 }, first, end, scope)?;
                let (name, next) = self.new_name(next, end, scope)?;
                (What::BufferField(word, values, name), next)
            }
            0x5B01 => {
                let (name, next) = self.new_name(first, end, scope)?;
                (What::Mutex(name, self.byte(next, end)?), next + 1)
            }
            0x5B02 => {
                let (name, next) = self.new_name(first, end, scope)?;
                (What::Event(name), next)
            }
            0x5B80 => {
                let (name, next) = self.new_name(first, end, scope)?;
                let space = self.byte(next, end)?;
                let (values, next) = self.term_args(2, next + 1, end, scope)?;
                (What::Region(name, space, values), next)
            }
            0x5B88 => {
                let (name, next) = self.new_name(first, end, scope)?;
                let (values, next) = self.term_args(3, next, end, scope)?;
                (What::TableRegion(name, values), next)
            }
            0x5B81 | 0x5B86 | 0x5B87 => {
                let area = self.area(first, end)?;
                let (name, mut next) = self.name(area.start, area.end)?;
                let (mut names, mut bank) = (vec![name], Vec::new());
                if op != 0x5B81 {
                    let (second, after) = self.name(next, area.end)?;
                    names.push(second);
                    next = after;
                }
                if op == 0x5B87 {
                    (bank, next) = self.term_args(1, next, area.end, scope)?;
                }
                let flags = self.byte(next, area.end)?;
                let units = self.field_list(next + 1..area.end)?;
                let word = match op {
                    0x5B81 => "Field",
                    0x5B86 => "IndexField",
                    _ => "BankField",
                };
                (What::Field(word, names, bank, flags, units), area.end)
            }
            _ => {
                if let Some(row) = OPERATORS.iter().find(|row| row.0 == op) {
                    return self.operator(row, at, first, end, scope);
                }
                let (item, next) = self.term_arg(at, end, scope)?;
                // A bare value does nothing, and the grammar has no such statement.
                return if matches!(item.what, What::Name(_) | What::Call(..)) { Ok((item, next)) } else { Err("no term") };
            }
        };
        Ok((Item { at, end: next, what }, next))
    }

    /// The scope whose names are visible inside `Scope (name)`.
    fn scope_target(&self, scope: &Names, name: &NameString) -> Result<Names, Fail> {
        let there = |path: &Names| path.is_empty() || self.arity.contains_key(path);
        look_up(scope, name, there).or_else(|| place(scope, name)).ok_or("above the root")
    }

    fn field_list(&self, area: Range<usize>) -> Result<Vec<Unit>, Fail> {
        let (mut units, mut at, end) = (Vec::new(), area.start, area.end);
        while at < end {
            let (unit, next) = match self.byte(at, end)? {
                0x00 => {
                    let (bits, next) = self.length(at + 1, end)?;
                    (Unit::Reserved(bits as u64), next)
                }
                0x01 => (Unit::Access(self.byte(at + 1, end)?, self.byte(at + 2, end)?), at + 3),
                0x02 if self.byte(at + 1, end)? == 0x11 => {
                    let (item, next) = self.term_arg(at + 1, end, &Vec::new())?;
                    (Unit::Connection(item), next)
                }
                0x02 => {
                    let (name, next) = self.name(at + 1, end)?;
                    (Unit::Connection(Item { at: at + 1, end: next, what: What::Name(name) }), next)
                }
                0x03 => {
                    let part = |n| self.byte(at + n, end);
                    (Unit::ExtendedAccess(part(1)?, part(2)?, part(3)?), at + 4)
                }
                _ => {
                    let (name, next) = self.name(at, end)?;
                    if name.root || name.up > 0 || name.segs.len() != 1 || name.at != at {
                        return Err("a unit has one plain name");
                    }
                    let (bits, next) = self.length(next, end)?;
                    (Unit::Named(name.segs[0], bits as u64, at), next)
                }
            };
            units.push(unit);
            at = next;
        }
        Ok(units)
    }

    fn operator(
        &self,
        row: &(u16, &'static str, &'static str, bool),
        at: usize,
        first: usize,
        end: usize,
        scope: &Names,
    ) -> Read<Item> {
        let (mut items, mut next) = (Vec::new(), first);
        for operand in row.2.chars() {
            let (item, after) = match operand {
                'T' => self.term_arg(next, end, scope)?,
                'S' => self.super_name(next, end, scope)?,
                'G' if self.byte(next, end)? == 0 => (Item { at: next, end: next + 1, what: What::Nothing }, next + 1),
                'G' => self.super_name(next, end, scope)?,
                'N' => self.simple_name(next, end)?,
                'P' => {
                    let (name, after) = self.name(next, end)?;
                    (Item { at: next, end: after, what: What::Name(name) }, after)
                }
                size => {
                    let size = [('B', 1), ('W', 2), ('D', 4)].iter().find(|(c, _)| *c == size).unwrap().1;
                    let (value, after) = self.number(next, size, end)?;
                    // Raw bytes of an operator are no constant of their own.
                    (Item { at: after, end: after, what: What::Int(value) }, after)
                }
            };
            items.push(item);
            next = after;
        }
        Ok((Item { at, end: next, what: What::Op(row.1, items) }, next))
    }

    /// SimpleName: a name, a local variable or an argument.
    fn simple_name(&self, at: usize, end: usize) -> Read<Item> {
        let what = match self.byte(at, end)? {
            op @ 0x60..=0x67 => What::Local(op - 0x60),
            op @ 0x68..=0x6E => What::Arg(op - 0x68),
            0x00 => return Err("a name is missing"),
            _ => {
                let (name, next) = self.name(at, end)?;
                return Ok((Item { at, end: next, what: What::Name(name) }, next));
            }
        };
        Ok((Item { at, end: at + 1, what }, at + 1))
    }

    /// SuperName: a SimpleName, `Debug`, or something that gives a reference.
    fn super_name(&self, at: usize, end: usize, scope: &Names) -> Read<Item> {
        let (op, first) = self.opcode(at, end)?;
        if matches!(op, 0x71 | 0x83 | 0x88 | 0x5B31) {
            let row = OPERATORS.iter().find(|row| row.0 == op).unwrap();
            return self.operator(row, at, first, end, scope);
        }
        self.simple_name(at, end)
    }

    fn term_args(&self, count: usize, at: usize, end: usize, scope: &Names) -> Read<Vec<Item>> {
        let (mut items, mut at) = (Vec::new(), at);
        for _ in 0..count {
            let (item, next) = self.term_arg(at, end, scope)?;
            items.push(item);
            at = next;
        }
        Ok((items, at))
    }

    fn term_arg(&self, at: usize, end: usize, scope: &Names) -> Read<Item> {
        self.recover(at, end, |at, end| self.value(at, end, scope))
    }

    /// TermArg: data, a variable, an expression or the call of a method.
    fn value(&self, at: usize, end: usize, scope: &Names) -> Read<Item> {
        let (op, first) = self.opcode(at, end)?;
        let (what, next) = match op {
            0x00 | 0x01 => (What::Int(op.into()), first),
            0xFF => (What::Int(u64::MAX), first),
            0x0A | 0x0B | 0x0C | 0x0E => {
                let size = 1 << [0x0A, 0x0B, 0x0C, 0x0E].iter().position(|one| *one == op).unwrap();
                let (value, next) = self.number(first, size, end)?;
                (What::Int(value), next)
            }
            0x0D => {
                let size = self.data[first..end].iter().position(|b| *b == 0).ok_or("a text without an end")?;
                (What::Text(first..first + size), first + size + 1)
            }
            0x11 => {
                let area = self.area(first, end)?;
                let (size, bytes) = self.term_arg(area.start, area.end, scope)?;
                (What::Buffer(Box::new(size), bytes..area.end), area.end)
            }
            0x12 => {
                let area = self.area(first, end)?;
                let count = self.byte(area.start, area.end)?;
                let list = area.start + 1..area.end;
                (What::Package(count, self.elements(list.clone(), scope)?, list), area.end)
            }
            0x13 => {
                let area = self.area(first, end)?;
                let (count, next) = self.term_arg(area.start, area.end, scope)?;
                (What::VarPackage(Box::new(count), self.elements(next..area.end, scope)?), area.end)
            }
            0x60..=0x6E => return self.simple_name(at, end),
            _ => {
                if let Some(row) = OPERATORS.iter().find(|row| row.0 == op) {
                    return if row.3 { self.operator(row, at, first, end, scope) } else { Err("a statement gives no value") };
                }
                let (name, next) = self.name(at, end)?;
                let there = |arity: &Arity| arity.local.is_none_or(|(table, from)| table != self.table || from < at);
                let known = |path: &Names| self.arity.get(path).is_some_and(there);
                let path = look_up(scope, &name, known).ok_or("nobody knows this name")?;
                match self.arity[&path].count {
                    0 => (What::Name(name), next),
                    count => {
                        let (items, next) = self.term_args(count.into(), next, end, scope)?;
                        return Ok((Item { at, end: next, what: What::Call(name, items) }, next));
                    }
                }
            }
        };
        Ok((Item { at, end: next, what }, next))
    }

    /// PackageElementList: values and names. A name here is a link and never a call.
    fn elements(&self, area: Range<usize>, scope: &Names) -> Result<Vec<Item>, Fail> {
        let (mut items, mut at) = (Vec::new(), area.start);
        while at < area.end {
            let lead = self.data[at];
            let is_name = matches!(lead, b'\\' | b'^' | b'_' | b'A'..=b'Z' | 0x2E | 0x2F);
            let (item, next) =
                if is_name { self.simple_name(at, area.end)? } else { self.term_arg(at, area.end, scope)? };
            items.push(item);
            at = next;
        }
        Ok(items)
    }
}

/// The path that a name means if it is declared here.
fn place(scope: &Names, name: &NameString) -> Option<Names> {
    let mut path = if name.root { Vec::new() } else { scope[..scope.len().checked_sub(name.up)?].to_vec() };
    path.extend(&name.segs);
    Some(path)
}

/// The path that a name means if it is used here. The search through the scopes above
/// is for a single name without any prefix only (ACPI specification, section 5.3).
fn look_up(scope: &Names, name: &NameString, known: impl Fn(&Names) -> bool) -> Option<Names> {
    let direct = place(scope, name)?;
    if known(&direct) {
        return Some(direct);
    }
    if name.root || name.up > 0 || name.segs.len() != 1 {
        return None;
    }
    let above = (0..scope.len()).rev().map(|count| [&scope[..count], &name.segs[..]].concat());
    above.into_iter().find(known)
}

// --- the result --------------------------------------------------------------

/// Something that a table declares outside of methods.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    /// `Device`, `Method 2`, `Field 8 of \_SB.REG`.
    pub kind: String,
    pub path: String,
    pub table: usize,
    pub name_at: usize,
    pub body: Range<usize>,
    pub conditional: bool,
    /// The value of a `Name`, if it is a constant.
    pub value: String,
}

#[derive(Default, Debug)]
pub struct Decoded {
    pub trees: Vec<Vec<Item>>,
    pub objects: Vec<Object>,
    /// Table, place and number of names of every name string that is not empty.
    pub names: BTreeSet<(usize, usize, usize)>,
    /// `_OSI`: table, place, inside a method, the text if it is a constant.
    pub questions: Vec<(usize, usize, bool, Option<String>)>,
    /// Constants of four bytes or more, and the values of memory regions.
    pub changing: BTreeSet<(usize, usize, usize)>,
    /// Scopes of things that were not certainly declared before.
    pub orphans: Vec<(usize, String)>,
    pub unread: Vec<(usize, Range<usize>, &'static str)>,
    /// Two declarations of one path take different numbers of arguments. Nobody can
    /// know which one a call means.
    pub clash: bool,
}

/// The names that every system has.
const GIVEN: [(&Seg, u8); 9] = [
    (b"_GPE", 0),
    (b"_PR_", 0),
    (b"_SB_", 0),
    (b"_SI_", 0),
    (b"_TZ_", 0),
    (b"_GL_", 0),
    (b"_OS_", 0),
    (b"_OSI", 1),
    (b"_REV", 0),
];

/// `\_SB.PCI0`, without the filling underscores, as ASL writes it.
pub fn path_text(path: &[Seg]) -> String {
    format!("\\{}", path.iter().map(short).collect::<Vec<_>>().join("."))
}

fn short(seg: &Seg) -> String {
    String::from_utf8_lossy(seg).trim_end_matches('_').to_owned()
}

/// Decodes the code of tables that are loaded one after the other.
pub fn decode(tables: &[&[u8]]) -> Decoded {
    decode_with(tables, &[])
}

/// `known` are names that other tables declare, with their number of arguments.
pub fn decode_with(tables: &[&[u8]], known: &[(&str, u8)]) -> Decoded {
    let foreign = known.iter().map(|(path, count)| {
        let segs = path.trim_start_matches('\\').split('.').map(|seg| format!("{seg:_<4}").into_bytes());
        (segs.map(|seg| seg.try_into().unwrap()).collect(), *count)
    });
    let mut arity = Known::new();
    for (path, count) in GIVEN.iter().map(|(seg, count)| (vec![**seg], *count)).chain(foreign) {
        arity.insert(path, Arity { count, foreign: false, local: None });
    }
    loop {
        let parse = |(table, data): (usize, &&[u8])| {
            Parser { data, table, arity: &arity }.term_list(36..data.len(), &Vec::new())
        };
        let trees: Vec<_> = tables.iter().enumerate().map(parse).collect();
        let mut found = Collector { known: arity.clone(), table: 0, method: None, clash: false };
        for (table, tree) in trees.iter().enumerate() {
            found.table = table;
            found.collect(tree, &Vec::new());
        }
        if found.known == arity {
            return Decoded { clash: found.clash, ..finish(tables, trees) };
        }
        arity = found.known;
    }
}

type Known = BTreeMap<Names, Arity>;

/// Learns how many arguments the declared names take.
struct Collector {
    known: Known,
    table: usize,
    /// Inside a method, the place where it is.
    method: Option<usize>,
    /// Two declarations of one path want different numbers of arguments.
    clash: bool,
}

impl Collector {
    /// The first declaration counts, because ACPI refuses the second one.
    fn declare(&mut self, at: usize, path: Option<Names>, count: u8, foreign: bool) {
        let Some(path) = path else { return };
        let old = self.known.get(&path).copied();
        self.clash |= !foreign && old.is_some_and(|old| !old.foreign && old.count != count);
        if old.is_none_or(|old| old.foreign && !foreign) {
            let local = self.method.map(|_| (self.table, at));
            self.known.insert(path, Arity { count, foreign, local });
        }
    }

    fn collect(&mut self, items: &[Item], scope: &Names) {
        for item in items {
            let at = item.at;
            match &item.what {
                What::Named(name, _)
                | What::Region(name, ..)
                | What::TableRegion(name, _)
                | What::BufferField(_, _, name)
                | What::Mutex(name, _)
                | What::Event(name) => self.declare(at, place(scope, name), 0, false),
                What::External(name, kind, count) => {
                    self.declare(at, place(scope, name), if *kind == 8 { count & 7 } else { 0 }, true);
                }
                What::Field(_, _, _, _, units) => {
                    for unit in units {
                        if let Unit::Named(seg, ..) = unit {
                            self.declare(at, Some([&scope[..], &[*seg]].concat()), 0, false);
                        }
                    }
                }
                What::Alias(old, new) => {
                    let target = look_up(scope, old, |path| self.known.contains_key(path));
                    if let Some(count) = target.map(|path| self.known[&path].count) {
                        self.declare(at, place(scope, new), count, false);
                    }
                }
                What::Method(name, flags, body, _) => {
                    let path = place(scope, name);
                    self.declare(at, path.clone(), flags & 7, false);
                    let outer = self.method.replace(at);
                    self.collect(body, &path.unwrap_or_default());
                    self.method = outer;
                }
                What::Block("Scope", name, _, body, _) => {
                    let there = look_up(scope, name, |path| path.is_empty() || self.known.contains_key(path));
                    self.collect(body, &there.or_else(|| place(scope, name)).unwrap_or_default());
                }
                What::Block(_, name, _, body, _) => {
                    let path = place(scope, name);
                    self.declare(at, path.clone(), 0, false);
                    self.collect(body, &path.unwrap_or_default());
                }
                What::If(_, body) | What::Else(body) | What::While(_, body) => self.collect(body, scope),
                _ => {}
            }
        }
    }
}

fn finish(tables: &[&[u8]], trees: Vec<Vec<Item>>) -> Decoded {
    let mut walk = Walk { out: Decoded::default(), kinds: BTreeMap::new(), table: 0, data: &[] };
    for (table, tree) in trees.iter().enumerate() {
        walk.table = table;
        walk.data = tables[table];
        walk.list(tree, &Vec::new(), false, false);
    }
    Decoded { trees, ..walk.out }
}

/// Goes through the trees in the order in which a system loads them.
struct Walk<'a> {
    out: Decoded,
    /// Everything that is there so far: (certainly declared, is a memory region).
    kinds: BTreeMap<Names, (bool, bool)>,
    table: usize,
    data: &'a [u8],
}

impl Walk<'_> {
    fn list(&mut self, items: &[Item], scope: &Names, conditional: bool, method: bool) {
        for item in items {
            self.item(item, scope, conditional, method);
        }
    }

    fn note(&mut self, name: &NameString) {
        if !name.segs.is_empty() {
            self.out.names.insert((self.table, name.at, name.segs.len()));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn object(&mut self, kind: String, path: Names, name_at: usize, body: Range<usize>, value: String, conditional: bool, method: bool) {
        if method {
            return;
        }
        let known = self.kinds.entry(path.clone()).or_default();
        known.0 |= !conditional && kind != "Scope";
        known.1 |= kind.starts_with("Region");
        let path = path_text(&path);
        self.out.objects.push(Object { kind, path, table: self.table, name_at, body, conditional, value });
    }

    fn item(&mut self, item: &Item, scope: &Names, conditional: bool, method: bool) {
        let (end, last) = (item.end, |name: &NameString| name.at + 4 * (name.segs.len() - 1));
        let own = |name: &NameString| place(scope, name).unwrap();
        match &item.what {
            What::Int(_) if end - item.at >= 5 => drop(self.out.changing.insert((self.table, item.at + 1, end))),
            What::Int(_) | What::Text(_) | What::Nothing | What::Local(_) | What::Arg(_) => {}
            What::Buffer(size, _) => self.item(size, scope, conditional, method),
            What::Package(_, items, _) | What::Op(_, items) => self.list(items, scope, conditional, method),
            What::VarPackage(count, items) => {
                self.item(count, scope, conditional, method);
                self.list(items, scope, conditional, method);
            }
            What::Name(name) => {
                self.note(name);
                if name.segs == [*b"_OSI"] {
                    self.out.questions.push((self.table, name.at, method, None));
                }
            }
            What::Call(name, items) => {
                self.note(name);
                if name.segs == [*b"_OSI"] {
                    let text = match &items[0].what {
                        What::Text(area) => self.text(area),
                        _ => None,
                    };
                    self.out.questions.push((self.table, name.at, method, text));
                }
                self.list(items, scope, conditional, method);
            }
            What::Block("Scope", name, _, body, area) => {
                self.note(name);
                let given = |path: &Names| path.is_empty() || GIVEN.iter().any(|(seg, _)| path[..] == [**seg]);
                let there = look_up(scope, name, |path| given(path) || self.kinds.contains_key(path));
                let certain = there.as_ref().is_some_and(|path| given(path) || self.kinds[path].0);
                let path = there.unwrap_or_else(|| own(name));
                if !certain && !conditional && !method {
                    self.out.orphans.push((self.table, path_text(&path)));
                }
                if !path.is_empty() {
                    let at = if name.segs.is_empty() { name.at } else { last(name) };
                    self.object("Scope".into(), path.clone(), at, area.clone(), String::new(), conditional, method);
                }
                self.list(body, &path, conditional, method);
            }
            What::Block(word, name, numbers, body, area) => {
                self.note(name);
                let kind = if *word == "Processor" { format!("{word} {}", numbers[0]) } else { (*word).to_owned() };
                self.object(kind, own(name), last(name), area.clone(), String::new(), conditional, method);
                self.list(body, &own(name), conditional, method);
            }
            What::Method(name, flags, body, code) => {
                self.note(name);
                let kind = format!("Method {}", flags & 7);
                self.object(kind, own(name), last(name), code.clone(), String::new(), conditional, method);
                self.list(body, &own(name), conditional, true);
            }
            What::If(test, body) | What::While(test, body) => {
                self.item(test, scope, conditional, method);
                self.list(body, scope, true, method);
            }
            What::Else(body) => self.list(body, scope, true, method),
            What::Named(name, value) => {
                self.note(name);
                self.item(value, scope, conditional, method);
                let text = constant(value);
                self.object("Name".into(), own(name), last(name), value.at..value.end, text, conditional, method);
            }
            What::Alias(old, new) => {
                self.note(old);
                if old.segs == [*b"_OSI"] {
                    self.out.questions.push((self.table, old.at, method, None));
                }
                self.note(new);
                self.object("Alias".into(), own(new), last(new), end..end, String::new(), conditional, method);
            }
            What::External(name, ..) => self.note(name),
            What::Region(name, _, values) | What::TableRegion(name, values) => {
                self.note(name);
                self.list(values, scope, conditional, method);
                let space = if let What::Region(_, space, _) = &item.what { *space } else { 0 };
                let area = values[0].at..end;
                self.out.changing.insert((self.table, area.start, area.end));
                self.object(format!("Region {space}"), own(name), last(name), area, String::new(), conditional, method);
            }
            What::Field(word, names, bank, _, units) => {
                names.iter().for_each(|name| self.note(name));
                self.list(bank, scope, conditional, method);
                let is_region = |path: &Names| self.kinds.get(path).is_some_and(|kind| kind.1);
                let region = match *word {
                    "IndexField" => "nothing".to_owned(),
                    _ => look_up(scope, &names[0], is_region).map_or("?".to_owned(), |path| path_text(&path)),
                };
                for unit in units {
                    match unit {
                        Unit::Named(seg, bits, name_at) => {
                            self.out.names.insert((self.table, *name_at, 1));
                            let path = [&scope[..], &[*seg]].concat();
                            let after = unit_end(*name_at, self.data);
                            let kind = format!("Field {bits} of {region}");
                            self.object(kind, path, *name_at, after..after, String::new(), conditional, method);
                        }
                        Unit::Connection(Item { what: What::Name(name), .. }) => self.note(name),
                        _ => {}
                    }
                }
            }
            What::BufferField(_, values, name) => {
                self.list(values, scope, conditional, method);
                self.note(name);
                let kind = "Field 0 of nothing".to_owned();
                self.object(kind, own(name), last(name), end..end, String::new(), conditional, method);
            }
            What::Mutex(name, _) | What::Event(name) => {
                self.note(name);
                let is_mutex = matches!(item.what, What::Mutex(..));
                let (kind, at) = if is_mutex { ("Mutex", end - 1) } else { ("Event", end) };
                self.object(kind.into(), own(name), last(name), at..at, String::new(), conditional, method);
            }
            What::Unread(why) => self.out.unread.push((self.table, item.at..item.end, why)),
        }
    }

    /// Only texts that print are given on.
    fn text(&self, area: &Range<usize>) -> Option<String> {
        let bytes = &self.data[area.clone()];
        bytes.iter().all(|b| (0x20..0x7F).contains(b)).then(|| String::from_utf8(bytes.to_vec()).unwrap())
    }
}

/// The place after a unit of a field: the letters and their length bytes.
fn unit_end(name_at: usize, data: &[u8]) -> usize {
    name_at + 5 + usize::from(data[name_at + 4] >> 6)
}

/// A constant in the words of the comparison. Places, not contents.
fn constant(item: &Item) -> String {
    match &item.what {
        What::Int(value) => format!("Int {value}"),
        What::Text(area) => format!("Text {area:?}"),
        What::Buffer(size, area) if matches!(size.what, What::Int(_)) => format!("Buffer {area:?}"),
        What::Package(_, _, area) => format!("Package {area:?}"),
        _ => "Other".into(),
    }
}

// --- as text -------------------------------------------------------------------

/// The tree in ASL, on one line, in the way that `iasl -d` writes it.
pub fn asl(items: &[Item], data: &[u8]) -> String {
    items.iter().map(|item| show(item, data)).collect::<Vec<_>>().join(" ")
}

pub fn name_text(name: &NameString) -> String {
    let start = if name.root { "\\".to_owned() } else { "^".repeat(name.up) };
    start + &name.segs.iter().map(short).collect::<Vec<_>>().join(".")
}

fn show(item: &Item, data: &[u8]) -> String {
    let list = |items: &[Item]| items.iter().map(|item| show(item, data)).collect::<Vec<_>>().join(", ");
    let block = |head: String, body: &[Item]| {
        if body.is_empty() { format!("{head} {{}}") } else { format!("{head} {{ {} }}", asl(body, data)) }
    };
    let of = |name: &NameString| name_text(name);
    match &item.what {
        What::Int(value) => format!("0x{value:02X}"),
        What::Text(area) => format!("{:?}", String::from_utf8_lossy(&data[area.clone()])),
        What::Buffer(size, area) => {
            let bytes: Vec<_> = data[area.clone()].iter().map(|b| format!("0x{b:02X}")).collect();
            format!("Buffer ({}) {{ {} }}", show(size, data), bytes.join(", "))
        }
        What::Package(count, items, _) => format!("Package (0x{count:02X}) {{ {} }}", list(items)),
        What::VarPackage(count, items) => format!("Package ({}) {{ {} }}", show(count, data), list(items)),
        What::Nothing => String::new(),
        What::Local(n) => format!("Local{n}"),
        What::Arg(n) => format!("Arg{n}"),
        What::Name(name) => of(name),
        What::Call(name, items) => format!("{} ({})", of(name), list(items)),
        What::Op(word, items) if items.is_empty() => (*word).to_owned(),
        What::Op(word, items) => format!("{word} ({})", list(items)),
        What::Block(word, name, numbers, body, _) => {
            let numbers = numbers.iter().fold(String::new(), |mut sum, n| {
                write!(sum, ", 0x{n:02X}").unwrap();
                sum
            });
            block(format!("{word} ({}{numbers})", of(name)), body)
        }
        What::Method(name, flags, body, _) => {
            let extra = if flags >> 3 == 0 { String::new() } else { format!(", 0x{:02X}", flags >> 3) };
            block(format!("Method ({}, {}{extra})", of(name), flags & 7), body)
        }
        What::If(test, body) => block(format!("If ({})", show(test, data)), body),
        What::Else(body) => block("Else".into(), body),
        What::While(test, body) => block(format!("While ({})", show(test, data)), body),
        What::Named(name, value) => {
            let value = match (&name.segs[..], &value.what) {
                ([seg], What::Int(number)) if [b"_HID", b"_CID"].contains(&seg) && *number > 0xFFFF => {
                    format!("EisaId ({:?})", eisa(*number))
                }
                _ => show(value, data),
            };
            format!("Name ({}, {value})", of(name))
        }
        What::Alias(old, new) => format!("Alias ({}, {})", of(old), of(new)),
        What::External(name, kind, count) => format!("External ({}, {kind}, {count})", of(name)),
        What::Region(name, space, values) => format!("OperationRegion ({}, 0x{space:02X}, {})", of(name), list(values)),
        What::TableRegion(name, values) => format!("DataTableRegion ({}, {})", of(name), list(values)),
        What::Field(word, names, bank, flags, units) => {
            let head = names.iter().map(of).chain(bank.iter().map(|item| show(item, data)));
            let units = units.iter().map(|unit| match unit {
                Unit::Named(seg, bits, _) => format!("{}, {bits}", short(seg)),
                Unit::Reserved(bits) => format!(", {bits}"),
                Unit::Access(kind, attribute) => format!("AccessAs ({kind}, {attribute})"),
                Unit::ExtendedAccess(kind, attribute, length) => format!("AccessAs ({kind}, {attribute}, {length})"),
                Unit::Connection(item) => format!("Connection ({})", show(item, data)),
            });
            let units: Vec<_> = units.collect();
            format!("{word} ({}, 0x{flags:02X}) {{ {} }}", head.collect::<Vec<_>>().join(", "), units.join(", "))
        }
        What::BufferField(word, values, name) => format!("{word} ({}, {})", list(values), of(name)),
        What::Mutex(name, level) => format!("Mutex ({}, 0x{level:02X})", of(name)),
        What::Event(name) => format!("Event ({})", of(name)),
        What::Unread(why) => format!("<<{why}>>"),
    }
}

/// Three letters of five bits and four hex digits, highest byte first.
fn eisa(number: u64) -> String {
    let number = (number as u32).swap_bytes();
    let letter = |shift: u32| char::from(b'@' + (number >> shift & 31) as u8);
    format!("{}{}{}{:04X}", letter(26), letter(21), letter(16), number & 0xFFFF)
}
