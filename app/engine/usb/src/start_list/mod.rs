//! The list with which a PC decides what it starts. OpenCore gets an entry of its own there, so that it starts from a
//! drive that it shares with Windows or Linux. No file of another system is needed or changed for that.
//!
//! ```text
//! Once     the entry is made, stays at the end of the list, and only the next start uses it
//! Always   the entry becomes the first one. All others stay behind it, in their order
//! Out      the entries that Hackbook has made are gone, and one that the person has made for the same startup files is
//!          the last one. All others are as before
//! ```
//!
//! - Only a drive counts on which the program "Start without the stick" has put the startup files. It leaves a mark.
//! - Everything that is written is read back. If anything is not as it should be, all of it is taken back.
//! - Only an administrator can change the list. On Linux the app starts itself through `pkexec`, on Windows as the writer
//!   of drives does. That copy gets one of three words and at most the name of a partition, and finds out the rest itself.

mod option;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, hackbook_check_windows))]
#[cfg_attr(not(windows), allow(dead_code))]
mod windows;

use option::Entry;
pub(crate) use option::Part;
use serde::{Deserialize, Serialize};

/// The first argument of the program when it changes the list. It is also in the polkit policy.
pub const START_LIST: &str = "--hackbook-start-list";
/// Beside the folders of the systems.
const MARK: &str = "hackbook.txt";
/// No list is longer. More means that we misread it.
const MOST: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Once,
    Always,
    Out,
}

impl Step {
    const ALL: [(Step, &'static str); 3] = [(Step::Once, "once"), (Step::Always, "always"), (Step::Out, "out")];

    pub fn word(self) -> &'static str {
        Self::ALL.iter().find(|(step, _)| *step == self).map_or("", |(_, word)| word)
    }

    fn of(word: &str) -> Option<Step> {
        Self::ALL.iter().find(|(_, other)| *other == word).map(|(step, _)| *step)
    }
}

/// A drive with our startup files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// The name of its start area: `c12a7328-...`
    pub id: String,
    /// "WD Blue SN570". Empty if nobody knows.
    pub drive: String,
    /// The other systems that start from it: "Windows".
    pub systems: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fault {
    /// The PC started in the old way, without such a list.
    Old,
    /// The PC did not keep the change. Everything is as before.
    Refused,
    /// The list has a form that we don't know. Nothing was changed.
    Strange,
    /// The drives could not be read. Nothing was changed.
    Drives,
    /// Two drives are copies of each other, and nobody can say which one the PC would take. Nothing was changed.
    Twins,
    /// The running system was started from OpenCore's own menu. OpenCore then shows it another list, so that no system can
    /// push itself in front, and a change would never reach the PC. Nothing was changed.
    Menu,
    /// A change stayed, although it should have been taken back.
    Half,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "is")]
pub enum Answer {
    Done { place: Place },
    /// Our entries are gone, and OpenCore does not come first any more.
    Gone,
    /// No drive has our startup files.
    Nowhere,
    /// More than one drive has them. Ask again with the id of one.
    Several { places: Vec<Place> },
    Failed { why: Fault },
}

/// A start area, as the system shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    pub part: Part,
    pub drive: String,
    /// The names in its folder EFI, and `OC/OpenCore.efi` if that file is there.
    pub names: Vec<String>,
}

const OPENCORE: &str = "OC/OpenCore.efi";

impl Area {
    fn has(&self, name: &str) -> bool {
        self.names.iter().any(|other| other.eq_ignore_ascii_case(name))
    }

    fn is_ours(&self) -> bool {
        self.has(MARK) && self.has(OPENCORE)
    }

    fn place(&self) -> Place {
        let mut systems: Vec<String> = Vec::new();
        for name in &self.names {
            systems.extend(system(name).filter(|name| !systems.contains(name)));
        }
        // systemd's program is beside the folder of the Linux that uses it.
        if systems.iter().any(|name| name != OTHER && name != SYSTEMS[0].1) {
            systems.retain(|name| name != OTHER);
        }
        Place { id: guid_text(&self.part.guid), drive: self.drive.clone(), systems }
    }
}

/// The folders of the systems beside `BOOT`, and their names. The program that copies the startup files in macOS
/// (`without_stick.sh`) has the same list.
pub const SYSTEMS: [(&str, &str); 34] = [
    ("microsoft", "Windows"), ("ubuntu", "Ubuntu"), ("fedora", "Fedora"), ("debian", "Debian"), ("opensuse", "openSUSE"), ("arch", "Arch Linux"),
    ("manjaro", "Manjaro"), ("linuxmint", "Linux Mint"), ("pop_os", "Pop!_OS"), ("pop", "Pop!_OS"), ("nixos", "NixOS"), ("endeavouros", "EndeavourOS"),
    ("centos", "CentOS"), ("redhat", "Red Hat"), ("rocky", "Rocky Linux"), ("almalinux", "AlmaLinux"), ("kali", "Kali Linux"), ("zorin", "Zorin OS"),
    ("elementary", "elementary OS"), ("neon", "KDE neon"), ("tuxedo", "TUXEDO OS"), ("parrot", "Parrot OS"), ("garuda", "Garuda Linux"),
    ("cachyos", "CachyOS"), ("void", "Void Linux"), ("gentoo", "Gentoo"), ("steamos", "SteamOS"), ("mageia", "Mageia"),
    // Start programs of a Linux that says no more about itself.
    ("linux", OTHER), ("grub", OTHER), ("systemd", OTHER), ("refind", OTHER), ("limine", OTHER), ("arch_grub", "Arch Linux"),
];
const OTHER: &str = "Linux";

/// The system that has this folder. The folders of PC makers and of start menus have no name here.
fn system(folder: &str) -> Option<String> {
    let folder = folder.to_ascii_lowercase();
    let fits = |name: &str| folder == name || folder.strip_prefix(name).is_some_and(|rest| rest.starts_with(['-', '_', ' ']));
    SYSTEMS.iter().find(|(name, _)| fits(name)).map(|(_, name)| (*name).to_owned())
}

/// `C12A7328-F81F-11D2-BA4B-00A0C93EC93B`, small, from the bytes on the drive.
pub(crate) fn guid_text(guid: &[u8; 16]) -> String {
    const ORDER: [usize; 16] = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];
    let mut text = String::new();
    for (at, from) in ORDER.into_iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text.push_str(&format!("{:02x}", guid[from]));
    }
    text
}

/// The variables of the firmware that belong to the list. Only the values, without their attributes.
pub(crate) trait Firmware {
    /// `None` if there is no such variable.
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, ()>;
    fn set(&mut self, name: &str, value: &[u8]) -> Result<(), ()>;
    fn remove(&mut self, name: &str) -> Result<(), ()>;
    /// OpenCore says its version to the system that it starts, until the PC is turned off.
    fn is_below_opencore(&self) -> bool;
}

/// The variable with that version, and its owner.
const VERSION: (&str, &str) = ("opencore-version", "4d1fda02-38c7-4a6a-9cc6-4bcca8b30102");

const ORDER: &str = "BootOrder";
const NEXT: &str = "BootNext";

fn entry_name(number: u16) -> String {
    format!("Boot{number:04X}")
}

/// Every write with what was there before.
struct Changes<'a> {
    firmware: &'a mut dyn Firmware,
    before: Vec<(String, Option<Vec<u8>>)>,
}

impl Changes<'_> {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Fault> {
        self.firmware.get(name).map_err(|()| Fault::Strange)
    }

    fn entry(&self, number: u16) -> Result<Option<Entry>, Fault> {
        Ok(self.get(&entry_name(number))?.and_then(|bytes| option::read(&bytes)))
    }

    /// Writes it, or removes it, and reads it back.
    fn put(&mut self, name: &str, value: Option<&[u8]>) -> Result<(), Fault> {
        let before = self.get(name)?;
        if before.as_deref() == value {
            return Ok(());
        }
        self.before.push((name.to_owned(), before));
        let done = match value {
            Some(value) => self.firmware.set(name, value),
            None => self.firmware.remove(name),
        };
        if done.is_ok() && self.firmware.get(name).is_ok_and(|now| now.as_deref() == value) { Ok(()) } else { Err(Fault::Refused) }
    }

    /// The last change first. `false` if something is not as before.
    fn take_back(&mut self) -> bool {
        let mut good = true;
        while let Some((name, before)) = self.before.pop() {
            if self.firmware.get(&name).is_ok_and(|now| now == before) {
                continue;
            }
            let _ = match &before {
                Some(value) => self.firmware.set(&name, value),
                None => self.firmware.remove(&name),
            };
            good &= self.firmware.get(&name).is_ok_and(|now| now == before);
        }
        good
    }
}

fn numbers(bytes: &[u8]) -> Result<Vec<u16>, Fault> {
    if bytes.is_empty() || bytes.len() % 2 != 0 || bytes.len() / 2 > MOST {
        return Err(Fault::Strange);
    }
    Ok(bytes.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect())
}

fn bytes(numbers: &[u16]) -> Vec<u8> {
    numbers.iter().flat_map(|number| number.to_le_bytes()).collect()
}

/// The answer if two drives are copies of each other. Both have the same names for their partitions, and an entry holds
/// nothing else, so the PC itself would choose one of them.
const TWINS: Answer = Answer::Failed { why: Fault::Twins };

/// Does the step for one of `areas`. `wanted` is the id of a [`Place`].
pub(crate) fn change(step: Step, wanted: Option<&str>, firmware: &mut dyn Firmware, areas: &[Area]) -> Answer {
    if firmware.is_below_opencore() {
        return Answer::Failed { why: Fault::Menu };
    }
    let ours: Vec<&Area> = areas.iter().filter(|area| area.is_ours() && wanted.is_none_or(|id| guid_text(&area.part.guid) == id)).collect();
    // For Out: the partition whose entry may have been moved to the front, if only one can be meant.
    let left = wanted.map(str::to_owned).or_else(|| match ours[..] {
        [one] => Some(guid_text(&one.part.guid)),
        _ => None,
    });
    let area = match ours[..] {
        _ if step == Step::Out => None,
        [] => return Answer::Nowhere,
        [area] => Some(area),
        [first, ref others @ ..] if others.iter().all(|other| other.part.guid == first.part.guid) => return TWINS,
        _ => return Answer::Several { places: ours.into_iter().map(Area::place).collect() },
    };
    let mut changes = Changes { firmware, before: Vec::new() };
    let done = match area {
        Some(area) => enter(step, &area.part, &mut changes),
        None => leave(left.as_deref(), &mut changes),
    };
    match (done, area) {
        (Ok(()), Some(area)) => Answer::Done { place: area.place() },
        (Ok(()), None) => Answer::Gone,
        (Err(why), _) => Answer::Failed { why: if changes.take_back() { why } else { Fault::Half } },
    }
}

fn enter(step: Step, part: &Part, changes: &mut Changes<'_>) -> Result<(), Fault> {
    // Without a list we would make one that has only OpenCore in it.
    let order = numbers(&changes.get(ORDER)?.ok_or(Fault::Strange)?)?;
    let mut number = None;
    for one in &order {
        if number.is_none() && changes.entry(*one)?.is_some_and(|entry| entry.starts(part)) {
            number = Some(*one);
        }
    }
    let number = match number {
        Some(number) => number,
        None => {
            // An entry can be there without being in the list.
            let mut free = None;
            for one in (0..0x1000).filter(|one| !order.contains(one)) {
                let there = changes.get(&entry_name(one))?;
                if there.is_none() || there.and_then(|bytes| option::read(&bytes)).is_some_and(|entry| entry.starts(part)) {
                    free = Some(one);
                    break;
                }
            }
            let free = free.ok_or(Fault::Strange)?;
            if changes.get(&entry_name(free))?.is_none() {
                changes.put(&entry_name(free), Some(&option::write(part)))?;
            }
            free
        }
    };
    if step == Step::Always {
        let first: Vec<u16> = [number].into_iter().chain(order.into_iter().filter(|one| *one != number)).collect();
        changes.put(ORDER, Some(&bytes(&first)))
    } else {
        if !order.contains(&number) {
            changes.put(ORDER, Some(&bytes(&[&order[..], &[number]].concat())))?;
        }
        changes.put(NEXT, Some(&number.to_le_bytes()))
    }
}

/// `place`: the partition with our startup files. An entry for it that Hackbook has not made may be the one that
/// [`enter`] has moved to the front. It is not ours to remove, so it goes to the end.
fn leave(place: Option<&str>, changes: &mut Changes<'_>) -> Result<(), Fault> {
    let order = numbers(&changes.get(ORDER)?.ok_or(Fault::Strange)?)?;
    let (mut ours, mut same, mut rest) = (Vec::new(), Vec::new(), Vec::new());
    for one in order.iter().copied() {
        match changes.entry(one)? {
            Some(entry) if entry.is_ours() => ours.push(one),
            Some(entry) if place.is_some_and(|id| entry.starts_from(id)) => same.push(one),
            _ => rest.push(one),
        }
    }
    let rest = [rest, same.clone()].concat();
    // A PC must not end up with an empty list.
    if rest.is_empty() {
        return Err(Fault::Strange);
    }
    if changes.get(NEXT)?.is_some_and(|next| ours.iter().chain(&same).any(|one| next == one.to_le_bytes())) {
        changes.put(NEXT, None)?;
    }
    if rest != order {
        changes.put(ORDER, Some(&bytes(&rest)))?;
    }
    ours.iter().try_for_each(|one| changes.put(&entry_name(*one), None))
}

/// What the copy with administrator rights was asked to do.
fn asked(words: &[&str]) -> Option<(Step, Option<String>)> {
    let is_id = |id: &str| id.len() == 36 && id.bytes().all(|byte| byte == b'-' || byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase());
    match words {
        [step] => Some((Step::of(step)?, None)),
        [step, id] if is_id(id) => Some((Step::of(step)?, Some((*id).to_owned()))),
        _ => None,
    }
}

/// Whether this PC has such a list. Nobody needs rights for that.
pub fn has_start_list() -> bool {
    #[cfg(target_os = "linux")]
    return linux::is_there();
    #[cfg(windows)]
    return windows::is_there();
    #[cfg(not(any(target_os = "linux", windows)))]
    false
}

/// `true` if this process was started to change the list. Call this first in `main`, and end the program then.
pub fn run_start_list_if_asked() -> bool {
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if !arguments.iter().any(|argument| argument == START_LIST) {
        return false;
    }
    #[cfg(any(target_os = "linux", windows))]
    {
        let words: Option<Vec<&str>> = arguments.iter().map(|argument| argument.to_str()).collect();
        if let Some([START_LIST, words @ ..]) = words.as_deref() {
            #[cfg(target_os = "linux")]
            linux::run(words);
            #[cfg(windows)]
            windows::run(words);
        }
    }
    true
}

/// Asks the person through Windows, and then does the step. On Linux the app does that with `pkexec`: see `hackbook-host`.
#[cfg(windows)]
pub fn change_start_list(step: Step, place: Option<&str>) -> Result<Answer, crate::DriveError> {
    windows::ask(step, place)
}

#[cfg(test)]
mod tests;
