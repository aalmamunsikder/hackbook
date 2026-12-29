use crate::versions::Release;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// How a result should be shown. The interface adds a symbol as well as a
/// colour, so nobody has to rely on colour alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Good,
    Care,
    Bad,
    Plain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartKind {
    Cpu,
    Gpu,
    Drive,
    Sound,
    Cable,
    Wifi,
    /// Only for a laptop whose sleep will hardly work.
    Sleep,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub kind: PartKind,
    pub title: String,
    pub model: String,
    pub answer: String,
    pub tone: Tone,
    /// Explained under the list when the part is selected.
    pub note: Note,
}

impl Part {
    /// Nothing can run because of this part, so it can't stay green.
    pub(crate) fn stand_in_the_way(&mut self, fixable: bool) {
        if matches!(self.tone, Tone::Bad | Tone::Plain) {
            return;
        }
        let (answer, tone) = match (self.kind, fixable) {
            (PartKind::Drive, true) => ("Change first", Tone::Care),
            (PartKind::Drive, false) => ("Not usable", Tone::Bad),
            // The person can help here only by looking again.
            (_, true) => ("Not sure", Tone::Care),
            (_, false) => ("Does not fit", Tone::Bad),
        };
        (self.answer, self.tone) = (answer.into(), tone);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub title: String,
    pub body: String,
    pub caution: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drive {
    pub id: String,
    pub name: String,
    pub size: String,
    pub has_windows: bool,
    /// Known to hold no files. False when we are not sure.
    #[serde(default)]
    pub empty: bool,
    /// Holds the system that is running now.
    #[serde(default)]
    pub running: bool,
    /// The running system uses it for something else, such as files or swap space.
    #[serde(default)]
    pub in_use: bool,
    /// It may hold Windows or a running system. The scan could not tell.
    #[serde(default)]
    pub unsure: bool,
    /// "Windows", "Linux": what is known to be on it beside the system that is running now.
    #[serde(default)]
    pub systems: Vec<String>,
    /// These are on another drive, but the PC starts them from this one.
    #[serde(default)]
    pub starts: Vec<String>,
    /// Something to know about this drive before macOS goes on it.
    #[serde(default)]
    pub note: Option<Note>,
}

/// What the graphics card can run. `None` means macOS has no driver for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Graphics {
    pub model: String,
    pub oldest: Option<Release>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageMode {
    Ahci,
    Raid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Ready,
    OneChange,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Marks the file as ours and lets later versions read old reports.
    pub format: u32,
    pub pc: String,
    pub summary: String,
    /// Who made the PC or its motherboard. The start-up keys depend on it.
    pub maker: String,
    pub graphics: Graphics,
    pub storage: StorageMode,
    pub parts: Vec<Part>,
    pub drives: Vec<Drive>,
}

impl Report {
    pub const FORMAT: u32 = 1;

    pub fn verdict(&self) -> Verdict {
        if self.graphics.oldest.is_none() {
            Verdict::Blocked
        } else if self.storage == StorageMode::Raid {
            Verdict::OneChange
        } else {
            Verdict::Ready
        }
    }

    /// The part to select first: the worst one.
    pub fn focus(&self) -> usize {
        let rank = |tone| match tone {
            Tone::Bad => 3,
            Tone::Care => 2,
            Tone::Plain => 1,
            Tone::Good => 0,
        };
        // The setting that must change matters more than a Wi-Fi limit.
        if self.verdict() == Verdict::OneChange {
            if let Some(i) = self.parts.iter().position(|p| p.kind == PartKind::Drive) {
                return i;
            }
        }
        let mut best = 0;
        for (i, part) in self.parts.iter().enumerate() {
            if rank(part.tone) > rank(self.parts[best].tone) {
                best = i;
            }
        }
        best
    }

    /// The drive to suggest: only one that is known to be empty. Otherwise the
    /// person has to choose, because the drive will be erased.
    pub fn suggested_drive(&self) -> Option<&Drive> {
        self.drives.iter().find(|d| d.empty && !d.has_windows)
    }

    /// Every kind of part once, and drives that can be told apart. Checked for
    /// everything that comes from a file or from the interface. The row about sleep is there only
    /// if there is something to say, and can take the place of the cable.
    pub fn is_complete(&self) -> bool {
        let kinds: HashSet<_> = self.parts.iter().map(|p| p.kind).collect();
        let drives: HashSet<_> = self.drives.iter().map(|d| &d.id).collect();
        let sleep = kinds.contains(&PartKind::Sleep);
        let whole = [PartKind::Cpu, PartKind::Gpu, PartKind::Drive, PartKind::Sound, PartKind::Wifi].iter().all(|kind| kinds.contains(kind)) && (sleep || kinds.contains(&PartKind::Cable));
        whole && kinds.len() == self.parts.len() && !drives.is_empty() && drives.len() == self.drives.len()
    }
}
