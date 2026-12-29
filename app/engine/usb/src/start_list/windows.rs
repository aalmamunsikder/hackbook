//! Windows: the app starts itself again with administrator rights, and that copy does one step and ends. The start areas
//! have no letter, but an administrator can read them under the name of the drive.

use std::io::{BufRead, BufReader, Read, Write};
use std::time::Duration;

use super::{asked, change, Answer, Area, Fault, Firmware, Step, OPENCORE, START_LIST, VERSION};
use crate::drive::DriveError;
use crate::sticks::random_uuid;
use crate::windows::facts;
use crate::windows::pipe::{LONGEST, PIPE};
use crate::windows::system::{self, Handle, Listener};

/// Counted from the moment when the person has allowed it.
const START_LIMIT: Duration = Duration::from_secs(30);

pub(super) fn is_there() -> bool {
    system::has_uefi()
}

pub(super) fn ask(step: Step, place: Option<&str>) -> Result<Answer, DriveError> {
    // 122 random bits, so nobody can wait behind the name.
    let name = format!("{PIPE}{}", random_uuid().map_err(|_| DriveError::NotRunning)?);
    let listener = Listener::new(&name)?;
    let place = place.map(|id| format!(" {id}")).unwrap_or_default();
    let process = system::start_as_administrator(&format!("{START_LIST} {}{place} {name}", step.word()))?;
    let pipe = listener.wait_for(&process, START_LIMIT)?;
    let mut answer = String::new();
    BufReader::new(&pipe).take(LONGEST).read_line(&mut answer).map_err(|_| DriveError::NoService)?;
    serde_json::from_str(&answer).map_err(|_| DriveError::NoService)
}

pub(super) fn run(words: &[&str]) {
    let Some((name, words)) = words.split_last().filter(|(name, _)| name.starts_with(PIPE)) else { return };
    let Some((step, place)) = asked(words) else { return };
    let Ok(pipe) = Handle::pipe(name) else { return };
    if !system::is_from_us(&pipe) {
        return;
    }
    let answer = if !is_there() {
        Answer::Failed { why: Fault::Old }
    } else if !system::may_change_firmware() {
        Answer::Failed { why: Fault::Refused }
    } else {
        match areas() {
            None => Answer::Failed { why: Fault::Drives },
            Some((areas, all)) => match change(step, place.as_deref(), &mut Variables, &areas) {
                Answer::Nowhere if !all => Answer::Failed { why: Fault::Drives },
                answer => answer,
            },
        }
    };
    if let Ok(mut text) = serde_json::to_vec(&answer) {
        text.push(b'\n');
        let _ = (&pipe).write_all(&text);
        let _ = pipe.flush_all();
    }
}

struct Variables;

impl Firmware for Variables {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, ()> {
        system::firmware(name)
    }

    fn set(&mut self, name: &str, value: &[u8]) -> Result<(), ()> {
        system::set_firmware(name, value)
    }

    fn remove(&mut self, name: &str) -> Result<(), ()> {
        // Without a value, Windows removes it.
        system::set_firmware(name, &[])
    }

    fn is_below_opencore(&self) -> bool {
        matches!(system::firmware_of(VERSION.0, &format!("{{{}}}", VERSION.1)), Ok(Some(_)))
    }
}

/// The start areas of all drives, and whether every one of them could be read.
fn areas() -> Option<(Vec<Area>, bool)> {
    let (mut areas, mut complete) = (Vec::new(), true);
    for disk in system::disks()? {
        let (Some(number), Some(layout)) = (disk.number, disk.layout.as_deref()) else { continue };
        let drive = disk.about.map(|about| format!("{} {}", about.vendor, about.model).trim().to_owned()).unwrap_or_default();
        for part in facts::start_parts(layout, disk.sector.unwrap_or(512)) {
            match names(&format!(r"\\?\GLOBALROOT\Device\Harddisk{number}\Partition{}\EFI", part.number)) {
                Some(names) => areas.push(Area { part, drive: drive.clone(), names }),
                None => complete = false,
            }
        }
    }
    Some((areas, complete))
}

fn names(efi: &str) -> Option<Vec<String>> {
    let all = match std::fs::read_dir(format!(r"{efi}\")) {
        Ok(all) => all,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut names: Vec<String> = all.flatten().take(500).filter_map(|entry| entry.file_name().into_string().ok()).collect();
    names.sort();
    if std::fs::metadata(format!(r"{efi}\{}", OPENCORE.replace('/', r"\"))).is_ok_and(|file| file.is_file()) {
        names.push(OPENCORE.into());
    }
    Some(names)
}
