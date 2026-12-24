//! Which OpenCore this is, and a newer one in its place.

use crate::edit::{entries, put, EditError, NewFile};
use crate::findings::What;
use crate::{below, way, Editor, List, State, OPENCORE_FILE};
use hackbook_plist::NewValue;
use serde::Serialize;
use std::sync::Arc;

/// The program that a PC looks for on a stick. It starts OpenCore.
pub const START_FILE: &str = "BOOTx64.efi";
/// The oldest version whose settings were tried with an update.
const OLDEST: [u8; 3] = [0, 6, 8];
/// Drivers that come with OpenCore and that Hackbook does not download.
const OTHERS: [&str; 15] = [
    "AudioDxe.efi", "BiosVideo.efi", "CrScreenshotDxe.efi", "Ext4Dxe.efi", "FirmwareSettingsEntry.efi", "OpenLegacyBoot.efi", "OpenLinuxBoot.efi", "OpenNetworkBoot.efi",
    "OpenNtfsDxe.efi", "OpenPartitionDxe.efi", "OpenUsbKbDxe.efi", "OpenVariableRuntimeDxe.efi", "ToggleSipEntry.efi", "EnableGop.efi", "Virtio10.efi",
];

/// What a file `OpenCore.efi` says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Old {
    version: [u8; 3],
    /// The variant that can write full logs.
    logs: bool,
    /// The start program beside it belongs to OpenCore, and not to Windows or another menu.
    start: bool,
}

/// An OpenCore that can take the place of the one that is there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Newer {
    /// "1.0.7"
    pub from: String,
    pub to: String,
    #[serde(skip)]
    pub logs: bool,
    /// Drivers from the old version that stay as they are.
    pub left: Vec<String>,
}

fn said(version: [u8; 3]) -> String {
    version.map(|part| part.to_string()).join(".")
}

fn parts(version: &str) -> Option<[u8; 3]> {
    version.split('.').map(|part| part.parse().ok()).collect::<Option<Vec<u8>>>()?.try_into().ok()
}

/// The start program in `BOOT` that looks for OpenCore, and not the one of Windows, Linux or another menu.
pub(crate) fn is_own_start(program: &[u8]) -> bool {
    let name: Vec<u8> = OPENCORE_FILE.encode_utf16().flat_map(u16::to_le_bytes).collect();
    program.starts_with(b"MZ") && program.windows(name.len()).any(|part| part == name)
}

impl Old {
    pub(crate) fn read(opencore: &[u8], start: Option<&[u8]>) -> Option<Old> {
        let (version, logs) = version_in(opencore)?;
        Some(Old { version, logs, start: start.is_some_and(is_own_start) })
    }
}

impl Editor {
    /// Only for files of an older OpenCore whose version is certain.
    pub fn newer(&self) -> Option<Newer> {
        let old = self.old.as_ref().filter(|_| self.can_change() && self.opencore().is_none())?;
        let to = self.known.opencore.first()?.version.clone();
        if old.version < OLDEST || old.version >= parts(&to)? {
            return None;
        }
        // Only those in use. The sample settings of OpenCore name all of them.
        let used: Vec<String> = entries(&self.now.doc, List::Drivers).into_iter().enumerate().filter(|(index, _)| self.is_on(&below(&way(List::Drivers.place()), *index))).map(|(_, file)| file).collect();
        let left = OTHERS.iter().filter(|other| used.iter().any(|file| file.eq_ignore_ascii_case(other))).map(|other| (*other).to_owned()).collect();
        Some(Newer { from: said(old.version), to, logs: old.logs, left })
    }

    /// Puts another OpenCore in the place of an older one. `files` are its programs. Only those that
    /// are there are replaced. The settings keep what they say, and get the form of the new version.
    pub fn update_opencore(&mut self, files: Vec<NewFile>) -> Result<(), EditError> {
        self.newer().ok_or(EditError::NotThere)?;
        let before = self.now.clone();
        let done = self.renew(files);
        let next = std::mem::replace(&mut self.now, before);
        done?;
        self.step(next);
        Ok(())
    }

    fn renew(&mut self, files: Vec<NewFile>) -> Result<(), EditError> {
        let mut next = self.now.clone();
        let mut whole = false;
        for file in files {
            if !file.bytes.starts_with(b"MZ") {
                return Err(EditError::WrongFile);
            }
            let place = match file.path.as_str() {
                OPENCORE_FILE => {
                    whole = self.known.opencore_of(&file.bytes).is_some();
                    format!("{}/{OPENCORE_FILE}", self.spot.oc)
                }
                START_FILE if !self.old.as_ref().is_some_and(|old| old.start) => continue,
                START_FILE => format!("BOOT/{START_FILE}"),
                driver => self.spot.inside(List::Drivers.folder(), driver),
            };
            if let Some(there) = self.file(&place).map(str::to_owned) {
                next.files.insert(there, Some(Arc::from(file.bytes)));
            }
        }
        if !whole {
            return Err(EditError::WrongFile);
        }
        self.now = next;
        // Before 0.7.2 the size of the menu was among the lasting values. It counts, so the new setting must not say anything.
        let scale = "NVRAM/Add/4D1EDE05-38C7-4A6A-9CC6-4BCCA8B38C14/UIScale";
        let keep_scale = self.at(scale).is_some() && self.at("UEFI/Output/UIScale").is_none();
        // A group with the wrong form gets its missing settings in the next round.
        for (what, id) in [(What::WrongType, "keys:type"), (What::Missing, "keys:missing"), (What::Unknown, "keys:unknown")] {
            for _ in 0..4 {
                if self.misfits().iter().all(|misfit| misfit.what != what) {
                    break;
                }
                let mut next: State = self.now.clone();
                self.fix(&mut next, id, &|| None)?;
                self.now = next;
            }
        }
        if keep_scale {
            put(&mut self.now.doc, &way("UEFI/Output/UIScale"), NewValue::Integer(-1))?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- the version in the program
/// OpenCore holds its version as `REL-XXX-YYYY-MM-DD`, and writes the numbers into that text when it
/// starts. So they are in the instructions that do it: `mov [rip + distance], number`.
fn version_in(file: &[u8]) -> Option<([u8; 3], bool)> {
    const REST: &[u8] = b"-XXX-YYYY-MM-DD\0";
    let at = file.windows(REST.len() + 3).position(|part| part.ends_with(REST) && matches!(&part[..3], b"REL" | b"DBG" | b"NPT"))?;
    let logs = file.get(at..at + 3)? != b"REL";
    let sections = sections(file)?;
    let text = sections.iter().find(|part| (part.file..part.file + part.len).contains(&at)).map(|part| (at - part.file + part.memory) as i64)?;
    let mut digits: [Option<u8>; 3] = [None; 3];
    for part in &sections {
        for place in part.file..(part.file + part.len).min(file.len()).saturating_sub(12) {
            let Some(store) = Store::read(file, place) else { continue };
            let target = (store.next - part.file + part.memory) as i64 + i64::from(store.distance) - text;
            for index in 0..store.size {
                // The three numbers begin after "REL-".
                let Some(digit) = usize::try_from(target).ok().and_then(|target| (target + index).checked_sub(4)).filter(|digit| *digit < 3) else { continue };
                if let Some(byte) = store.byte(file, place, index) {
                    digits[digit] = Some(byte);
                }
            }
        }
    }
    let [Some(a), Some(b), Some(c)] = digits.map(|digit| digit.filter(u8::is_ascii_digit).map(|digit| digit - b'0')) else { return None };
    Some(([a, b, c], logs))
}

struct Part {
    memory: usize,
    file: usize,
    len: usize,
}

fn number(file: &[u8], at: usize, len: usize) -> Option<usize> {
    file.get(at..at.checked_add(len)?)?.iter().rev().try_fold(0usize, |all, byte| Some(all << 8 | usize::from(*byte)))
}

/// The parts of a program for UEFI.
fn sections(file: &[u8]) -> Option<Vec<Part>> {
    let head = number(file, 0x3c, 4)?;
    let (count, extra) = (number(file, head + 6, 2)?, number(file, head + 20, 2)?);
    (0..count.min(64)).map(|index| {
        let at = head + 24 + extra + 40 * index;
        let part = Part { memory: number(file, at + 12, 4)?, len: number(file, at + 16, 4)?, file: number(file, at + 20, 4)? };
        (part.file.checked_add(part.len)? <= file.len()).then_some(part)
    }).collect()
}

/// An instruction that writes to a fixed place.
struct Store {
    size: usize,
    /// Where the number is, or the register that has it.
    from: From,
    distance: i32,
    /// The place of the next instruction. The distance counts from there.
    next: usize,
}

enum From {
    Here(usize),
    Register(u8),
}

impl Store {
    fn read(file: &[u8], place: usize) -> Option<Store> {
        let byte = |at: usize| file.get(at).copied();
        let mut at = place;
        let wide = byte(at)? == 0x66;
        at += usize::from(wide);
        let prefix = byte(at).filter(|prefix| (0x40..0x50).contains(prefix)).unwrap_or(0);
        at += usize::from(prefix != 0);
        let (code, mode) = (byte(at)?, byte(at + 1)?);
        if mode & 0xc7 != 5 || prefix & 8 != 0 {
            return None;
        }
        // Without its prefix it would look like an instruction for four bytes.
        if !wide && place > 0 && byte(place - 1)? == 0x66 {
            return None;
        }
        let size = match code {
            0xc6 | 0x88 => 1,
            0xc7 | 0x89 if wide => 2,
            0xc7 | 0x89 => 4,
            _ => return None,
        };
        let distance = i32::from_le_bytes(file.get(at + 2..at + 6)?.try_into().ok()?);
        let (from, next) = match code {
            0xc6 | 0xc7 => (From::Here(at + 6), at + 6 + size),
            _ => (From::Register(mode >> 3 & 7 | (prefix & 4) << 1), at + 6),
        };
        Some(Store { size, from, distance, next })
    }

    fn byte(&self, file: &[u8], place: usize, index: usize) -> Option<u8> {
        match self.from {
            From::Here(at) => file.get(at + index).copied(),
            From::Register(register) => {
                let code = if self.size == 1 { 0xb0 } else { 0xb8 } + (register & 7);
                let is_load = |at: &usize| file.get(*at) == Some(&code) && (register >= 8) == (file.get(at.wrapping_sub(1)) == Some(&0x41));
                let at = (place.saturating_sub(400)..place).rev().find(is_load)?;
                file.get(at + 1 + index).copied()
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A program with one part that writes "10" and "7" into its version.
    pub(crate) fn program(kind: &[u8; 3], version: [u8; 3]) -> Vec<u8> {
        let mut file = vec![0; 0x400];
        file[..2].copy_from_slice(b"MZ");
        file[0x3c] = 0x40;
        file[0x46] = 1;
        for (at, number) in [(0x58 + 12, 0x1000u32), (0x58 + 16, 0x200), (0x58 + 20, 0x200)] {
            file[at..at + 4].copy_from_slice(&number.to_le_bytes());
        }
        file[0x300..0x313].copy_from_slice(&[kind.as_slice(), b"-XXX-YYYY-MM-DD\0"].concat());
        let [a, b, c] = version.map(|digit| digit + b'0');
        // mov word [rip + ..], "10", then mov al, "7" and mov [rip + ..], al
        let first = 0x304 - (0x210 + 9);
        file[0x210..0x219].copy_from_slice(&[0x66, 0xc7, 0x05, first as u8, 0, 0, 0, a, b]);
        file[0x220..0x222].copy_from_slice(&[0xb0, c]);
        let second = 0x306 - (0x230 + 6);
        file[0x230..0x236].copy_from_slice(&[0x88, 0x05, second as u8, 0, 0, 0]);
        file
    }

    #[test]
    fn a_program_says_its_version() {
        assert_eq!(version_in(&program(b"REL", [1, 0, 7])), Some(([1, 0, 7], false)));
        assert_eq!(version_in(&program(b"DBG", [0, 9, 4])), Some(([0, 9, 4], true)));
        assert_eq!(version_in(b"MZ something else"), None);
        // A damaged file must not stop the program.
        let file = program(b"REL", [1, 0, 7]);
        for end in 0..file.len() {
            let _ = version_in(&file[..end]);
        }
    }
}
