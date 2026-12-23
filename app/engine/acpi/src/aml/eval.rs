//! Works out the few values that rules need, without running the tables: constants,
//! `If` and `Else`, comparisons and `_OSI`. Everything else is "unknown".

use hackbook_types::Tri;

use super::reader::{constant, name_string, package, Kind, Namespace, Node, PathId, Value};
use super::Bad;

/// What macOS sees in `_STA`: present, enabled and working.
const PRESENT: u64 = 0b1011;
/// Different answers that we follow before giving up.
const MAX_ANSWERS: usize = 16;
const MAX_DEPTH: u8 = 64;

/// Names that count as having this value, for "what if our table sets it?".
pub(crate) type Overrides<'a> = &'a [(PathId, u64)];

/// Is the device switched on for macOS? `Yes` without any `_STA`, as ACPI says.
pub(crate) fn is_present(ns: &Namespace, device: PathId, overrides: Overrides) -> Tri {
    let status = ns.path_of(device).child(*b"_STA");
    match ns.exists(&status) {
        Tri::No => Tri::Yes,
        Tri::Unknown => Tri::Unknown,
        Tri::Yes => match ns.id(&status).and_then(|id| answers(ns, id, overrides)) {
            Some(answers) => {
                let mut present = answers.iter().map(|value| value & PRESENT == PRESENT);
                let first = present.next();
                if present.all(|other| Some(other) == first) { first.into() } else { Tri::Unknown }
            }
            None => Tri::Unknown,
        },
    }
}

/// The one number that a name or a method always gives, such as `_ADR` or `_UID`.
pub(crate) fn number(ns: &Namespace, path: PathId) -> Option<u64> {
    match answers(ns, path, &[])?[..] {
        [value] => Some(value),
        _ => None,
    }
}

/// The number in a child of a device: `number_in(ns, device, b"_ADR")`.
pub(crate) fn number_in(ns: &Namespace, device: PathId, name: &[u8; 4]) -> Option<u64> {
    number(ns, ns.child(device, name)?)
}

/// Every value that the object can give. `None` if one of them is unknown.
fn answers(ns: &Namespace, path: PathId, overrides: Overrides) -> Option<Vec<u64>> {
    let mut nodes = ns.at(path);
    let node = nodes.next().filter(|node| !node.conditional)?;
    if nodes.next().is_some() {
        return None;
    }
    match (&node.kind, &node.value) {
        (Kind::Name, Value::Int(value)) => Some(vec![*value]),
        (Kind::Method { arguments: 0 }, _) => {
            let mut run = Run { ns, node, overrides, answers: Vec::new() };
            let falls_through = run.list(node.body.start, node.body.end, 0).ok()?;
            (!falls_through && !run.answers.is_empty()).then_some(run.answers)
        }
        _ => None,
    }
}

struct Run<'n, 't> {
    ns: &'n Namespace<'t>,
    node: &'n Node,
    overrides: Overrides<'n>,
    answers: Vec<u64>,
}

impl Run<'_, '_> {
    /// Follows statements and collects what they return. The result is true if the
    /// code can reach the end without a `Return`. Every statement is visited once.
    fn list(&mut self, start: usize, end: usize, depth: u8) -> Result<bool, Bad> {
        if depth >= MAX_DEPTH {
            return Err(Bad);
        }
        let data = self.ns.bytes(self.node.table);
        let mut at = start;
        while at < end {
            match data.get(at).copied().ok_or(Bad)? {
                0xA3 => at += 1,
                0xA4 => {
                    let value = self.value(at + 1, end, depth)?.0.ok_or(Bad)?;
                    if !self.answers.contains(&value) {
                        self.answers.push(value);
                    }
                    return if self.answers.len() > MAX_ANSWERS { Err(Bad) } else { Ok(false) };
                }
                0xA0 => {
                    let body = package(data, at + 1, end)?;
                    let (condition, first) = self.value(body.start, body.end, depth)?;
                    let mut falls = false;
                    if condition != Some(0) {
                        falls |= self.list(first, body.end, depth + 1)?;
                    }
                    at = body.end;
                    let other = if at < end && data.get(at) == Some(&0xA1) { Some(package(data, at + 1, end)?) } else { None };
                    let may_be_false = condition.is_none_or(|value| value == 0);
                    falls |= match other {
                        Some(body) => {
                            at = body.end;
                            may_be_false && self.list(body.start, body.end, depth + 1)?
                        }
                        None => may_be_false,
                    };
                    if !falls {
                        return Ok(false);
                    }
                }
                _ => return Err(Bad),
            }
        }
        Ok(true)
    }

    /// A value, if we know it, and the place after it.
    fn value(&self, at: usize, end: usize, depth: u8) -> Result<(Option<u64>, usize), Bad> {
        if depth >= MAX_DEPTH {
            return Err(Bad);
        }
        let data = self.ns.bytes(self.node.table);
        if let Some((Value::Int(value), next)) = constant(data, at, end) {
            return Ok((Some(value), next));
        }
        let truth = |known: Option<bool>| known.map(|yes| if yes { u64::MAX } else { 0 });
        match data.get(at).copied().ok_or(Bad)? {
            0x92 => {
                let (value, next) = self.value(at + 1, end, depth + 1)?;
                Ok((truth(value.map(|v| v == 0)), next))
            }
            op @ (0x90 | 0x91 | 0x93) => {
                let (left, next) = self.value(at + 1, end, depth + 1)?;
                let (right, next) = self.value(next, end, depth + 1)?;
                let yes = |value: Option<u64>| value.map(|v| v != 0).into();
                let result: Tri = match op {
                    0x90 => Tri::and(yes(left), yes(right)),
                    0x91 => Tri::or(yes(left), yes(right)),
                    _ => left.zip(right).map(|(l, r)| l == r).into(),
                };
                let result = if result.is_unknown() { None } else { Some(result.is_yes()) };
                Ok((truth(result), next))
            }
            _ => {
                // A name, or something that we only step over.
                let next = self.ns.skip_term(self.node.table, at, end, self.node.path)?;
                Ok((self.named_value(at, end), next))
            }
        }
    }

    fn named_value(&self, at: usize, end: usize) -> Option<u64> {
        let data = self.ns.bytes(self.node.table);
        let (name, next) = name_string(data, at, end).ok()?;
        if name.is(b"_OSI") {
            let (Value::Text(area), _) = constant(data, next, end)? else { return None };
            return Some(if data.get(area)? == b"Darwin" { u64::MAX } else { 0 });
        }
        let path = self.ns.find(self.node.path, &name)?;
        self.overrides.iter().find(|(id, _)| *id == path).map(|(_, value)| *value)
    }
}
