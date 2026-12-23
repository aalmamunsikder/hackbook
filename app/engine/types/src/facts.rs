//! What we know, how we know it, and how sure we are.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

/// Yes, no, or we could not tell. There is no conversion to `bool` on purpose:
/// ask [`Tri::is_yes`] or [`Tri::is_no`], and decide what to do when both are false.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tri {
    Yes,
    No,
    #[default]
    #[serde(other)]
    Unknown,
}

impl Tri {
    pub const fn is_yes(self) -> bool {
        matches!(self, Tri::Yes)
    }

    pub const fn is_no(self) -> bool {
        matches!(self, Tri::No)
    }

    pub const fn is_unknown(self) -> bool {
        matches!(self, Tri::Unknown)
    }

    /// Yes only if both are yes. One clear no decides, even next to an unknown.
    pub const fn and(self, other: Tri) -> Tri {
        match (self, other) {
            (Tri::No, _) | (_, Tri::No) => Tri::No,
            (Tri::Yes, Tri::Yes) => Tri::Yes,
            _ => Tri::Unknown,
        }
    }

    /// No only if both are no. One clear yes decides, even next to an unknown.
    pub const fn or(self, other: Tri) -> Tri {
        match (self, other) {
            (Tri::Yes, _) | (_, Tri::Yes) => Tri::Yes,
            (Tri::No, Tri::No) => Tri::No,
            _ => Tri::Unknown,
        }
    }
}

impl From<bool> for Tri {
    fn from(value: bool) -> Self {
        if value { Tri::Yes } else { Tri::No }
    }
}

impl From<Option<bool>> for Tri {
    fn from(value: Option<bool>) -> Self {
        value.map_or(Tri::Unknown, Tri::from)
    }
}

/// How sure we are about a fact of this PC. Not to be confused with [`Evidence`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Confidence {
    /// Read directly from the PC.
    Measured,
    /// Worked out from other facts.
    Inferred,
    /// The user told us.
    UserConfirmed,
    /// Taken from a report file that we did not make.
    Imported,
}

/// How sure we are about a rule or a table row. Ordered from weak to strong.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Evidence {
    /// A good guess, or sources disagree.
    #[default]
    Uncertain,
    /// Only OpCore Simplify says so.
    ReferenceOnly,
    /// A primary source says so. This does not mean that anybody tested it for us.
    Verified,
    /// We completed an installation on real hardware. Needs a record of which PC.
    HardwareTested,
}

impl Evidence {
    /// A result is only as strong as its weakest part.
    pub fn weakest(parts: impl IntoIterator<Item = Evidence>) -> Evidence {
        parts.into_iter().min().unwrap_or_default()
    }
}

/// Short tag that names where a fact came from, for example `sysfs:dmi`.
/// Never put a value of this PC in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Source(pub Cow<'static, str>);

impl From<&'static str> for Source {
    fn from(tag: &'static str) -> Self {
        Source(Cow::Borrowed(tag))
    }
}

/// Why a fact is missing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnknownReason {
    AccessDenied,
    ReadFailed,
    /// Two sources disagree.
    Conflict,
    /// We read an id, but our tables do not know it.
    NotInTable,
    /// The imported report does not contain it, or its value cannot be trusted.
    NotInReport,
    /// The system does not offer this information, or nobody looked.
    #[default]
    #[serde(other)]
    NotExposed,
}

/// A hardware type that has its own "unknown" value.
pub trait UnknownValue: Copy + PartialEq {
    const UNKNOWN: Self;
}

/// Any fact that matters to a boot decision. It is either known, with a source
/// and a confidence, or unknown, with a reason. The fields are private so that
/// the two can never be mixed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "FactFile<T>", bound(deserialize = "T: Deserialize<'de>"))]
pub struct Fact<T> {
    value: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    confidence: Option<Confidence>,
    source: Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<UnknownReason>,
}

/// What a file may contain. Reading it repairs a half-filled fact.
#[derive(Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
struct FactFile<T> {
    value: Option<T>,
    confidence: Option<Confidence>,
    #[serde(default)]
    source: Source,
    reason: Option<UnknownReason>,
}

impl<T> From<FactFile<T>> for Fact<T> {
    fn from(file: FactFile<T>) -> Self {
        match file.value {
            // A value without a confidence came from a file, so say just that.
            Some(value) => Fact::known(value, file.confidence.unwrap_or(Confidence::Imported), file.source),
            None => Fact { source: file.source, ..Fact::unknown(file.reason.unwrap_or_default()) },
        }
    }
}

impl<T> Default for Fact<T> {
    fn default() -> Self {
        Fact::unknown(UnknownReason::NotExposed)
    }
}

impl<T> Fact<T> {
    pub fn known(value: T, confidence: Confidence, source: impl Into<Source>) -> Self {
        Fact { value: Some(value), confidence: Some(confidence), source: source.into(), reason: None }
    }

    pub fn measured(value: T, source: impl Into<Source>) -> Self {
        Fact::known(value, Confidence::Measured, source)
    }

    pub fn inferred(value: T, source: impl Into<Source>) -> Self {
        Fact::known(value, Confidence::Inferred, source)
    }

    pub fn imported(value: T, source: impl Into<Source>) -> Self {
        Fact::known(value, Confidence::Imported, source)
    }

    pub fn from_user(value: T) -> Self {
        Fact::known(value, Confidence::UserConfirmed, "user")
    }

    pub fn unknown(reason: UnknownReason) -> Self {
        Fact { value: None, confidence: None, source: Source::default(), reason: Some(reason) }
    }

    /// The value, or `None` when it is not known. `None` never means "no".
    pub fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }

    /// `None` when the fact is unknown.
    pub fn confidence(&self) -> Option<Confidence> {
        self.confidence
    }

    pub fn source(&self) -> &Source {
        &self.source
    }

    /// `None` when the fact is known.
    pub fn reason(&self) -> Option<UnknownReason> {
        self.reason
    }

    pub fn is_known(&self) -> bool {
        self.value.is_some()
    }
}

impl<T: UnknownValue> Fact<T> {
    /// For enums that have their own unknown value: a missing fact gives that value.
    pub fn or_unknown(&self) -> T {
        self.value.unwrap_or(T::UNKNOWN)
    }
}

impl Fact<bool> {
    pub fn tri(&self) -> Tri {
        Tri::from(self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FormFactor;

    #[test]
    fn unknown_is_neither_yes_nor_no() {
        assert!(!Tri::Unknown.is_yes() && !Tri::Unknown.is_no());
        assert_eq!(Tri::default(), Tri::Unknown);
        assert_eq!(Tri::from(None), Tri::Unknown);
        assert_eq!(Fact::<bool>::default().tri(), Tri::Unknown);
        assert_eq!(Fact::measured(false, "test").tri(), Tri::No);
    }

    #[test]
    fn tri_logic_keeps_the_unknown() {
        assert_eq!(Tri::Yes.and(Tri::Unknown), Tri::Unknown);
        assert_eq!(Tri::No.and(Tri::Unknown), Tri::No);
        assert_eq!(Tri::No.or(Tri::Unknown), Tri::Unknown);
        assert_eq!(Tri::Yes.or(Tri::Unknown), Tri::Yes);
        for a in [Tri::Yes, Tri::No, Tri::Unknown] {
            for b in [Tri::Yes, Tri::No, Tri::Unknown] {
                assert_eq!(a.and(b), b.and(a));
                assert_eq!(a.or(b), b.or(a));
            }
        }
    }

    #[test]
    fn the_weakest_evidence_decides() {
        assert_eq!(Evidence::weakest([Evidence::HardwareTested, Evidence::ReferenceOnly]), Evidence::ReferenceOnly);
        assert_eq!(Evidence::weakest([]), Evidence::Uncertain);
    }

    #[test]
    fn facts_survive_a_round_trip() {
        let facts = [
            Fact::measured(FormFactor::Laptop, "sysfs:dmi"),
            Fact::from_user(FormFactor::Desktop),
            Fact::unknown(UnknownReason::Conflict),
        ];
        for fact in facts {
            let json = serde_json::to_string(&fact).unwrap();
            assert_eq!(serde_json::from_str::<Fact<FormFactor>>(&json).unwrap(), fact, "{json}");
        }
    }

    #[test]
    fn half_filled_facts_are_repaired() {
        let known: Fact<u8> = serde_json::from_str(r#"{"value":64,"reason":"conflict"}"#).unwrap();
        assert_eq!((known.confidence(), known.reason()), (Some(Confidence::Imported), None));
        let unknown: Fact<u8> = serde_json::from_str(r#"{"value":null,"confidence":"measured"}"#).unwrap();
        assert_eq!((unknown.confidence(), unknown.reason()), (None, Some(UnknownReason::NotExposed)));
        assert_eq!(serde_json::from_str::<Fact<u8>>("{}").unwrap(), Fact::default());
    }

    #[test]
    fn new_names_in_a_file_become_unknown() {
        assert_eq!(serde_json::from_str::<FormFactor>(r#""hologram""#).unwrap(), FormFactor::Unknown);
        assert_eq!(serde_json::from_str::<Tri>(r#""maybe""#).unwrap(), Tri::Unknown);
        assert_eq!(Fact::<FormFactor>::default().or_unknown(), FormFactor::Unknown);
    }
}
