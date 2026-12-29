//! Linux: the list is a folder of the kernel, and the start areas of drives are read as they are, or opened for a moment
//! without the right to write. This runs as root, so it takes no path from anybody.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::fs::{ioctl_getflags, ioctl_setflags, IFlags};
use rustix::mount::{mount, unmount, MountFlags, UnmountFlags};

use super::{asked, change, Answer, Area, Fault, Firmware, Part, OPENCORE, VERSION};

const LIST: &str = "sys/firmware/efi/efivars";
/// The owner of the variables that the UEFI specification names.
const GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
/// Kept without power, and there for the firmware and for systems.
const KEPT: [u8; 4] = [7, 0, 0, 0];
const START_AREA: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
/// The app has no right to end this program, so it ends itself.
const LONGEST: Duration = Duration::from_secs(25);
/// No folder of systems has more names.
const NAMES: usize = 500;

pub(super) fn is_there() -> bool {
    Path::new("/").join(LIST).join(format!("BootOrder-{GLOBAL}")).exists()
}

pub(super) fn run(words: &[&str]) {
    let Some((step, place)) = asked(words) else { return };
    let _ = std::thread::Builder::new().spawn(|| {
        std::thread::sleep(LONGEST);
        std::process::exit(1);
    });
    let root = Path::new("/");
    let answer = if is_there() {
        let (areas, all) = areas(root, &|device, node| names(root, device, node));
        match change(step, place.as_deref(), &mut Variables(root.join(LIST)), &areas) {
            Answer::Nowhere if !all => Answer::Failed { why: Fault::Drives },
            answer => answer,
        }
    } else {
        Answer::Failed { why: Fault::Old }
    };
    if let Ok(text) = serde_json::to_string(&answer) {
        let _ = writeln!(std::io::stdout(), "{text}");
    }
}

pub(super) struct Variables(pub PathBuf);

impl Variables {
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(format!("{name}-{GLOBAL}"))
    }

    /// The kernel protects some variables from a careless `rm`. Not every system has this protection.
    fn unlock(file: &Path) {
        if let Ok(file) = fs::File::open(file) {
            if let Ok(flags) = ioctl_getflags(&file) {
                if flags.contains(IFlags::IMMUTABLE) {
                    let _ = ioctl_setflags(&file, flags - IFlags::IMMUTABLE);
                }
            }
        }
    }
}

impl Firmware for Variables {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, ()> {
        match fs::read(self.file(name)) {
            // The first four bytes are the attributes.
            Ok(bytes) => bytes.get(4..).map(|value| Some(value.to_vec())).ok_or(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(_) => Err(()),
        }
    }

    fn set(&mut self, name: &str, value: &[u8]) -> Result<(), ()> {
        let path = self.file(name);
        Self::unlock(&path);
        let bytes = [&KEPT, value].concat();
        // The kernel takes a variable only in one piece, and forgets the old one. Files in a test have to be told.
        let mut file = fs::OpenOptions::new().write(true).create(true).truncate(cfg!(test)).open(path).map_err(drop)?;
        if file.write(&bytes).map_err(drop)? == bytes.len() { Ok(()) } else { Err(()) }
    }

    fn remove(&mut self, name: &str) -> Result<(), ()> {
        let path = self.file(name);
        Self::unlock(&path);
        fs::remove_file(path).map_err(drop)
    }

    fn is_below_opencore(&self) -> bool {
        self.0.join(format!("{}-{}", VERSION.0, VERSION.1)).exists()
    }
}

/// The names in the folder EFI of a start area, for a device such as `259:1` and its node.
type Look<'a> = &'a dyn Fn(&str, &Path) -> Option<Vec<String>>;

/// The start areas of all drives, and whether every one of them could be read.
pub(super) fn areas(root: &Path, look: Look<'_>) -> (Vec<Area>, bool) {
    let Ok(all) = fs::read_dir(root.join("sys/class/block")) else { return (Vec::new(), false) };
    let mut names: Vec<_> = all.flatten().map(|entry| entry.file_name()).collect();
    names.sort();
    let (mut areas, mut complete) = (Vec::new(), true);
    for name in names {
        let folder = root.join("sys/class/block").join(&name);
        let word = |path: PathBuf| fs::read_to_string(path).map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        let device = word(folder.join("dev"));
        if !folder.join("partition").exists() || device.is_empty() {
            continue;
        }
        // What udev has read from the table of the drive. Only root can write there.
        let known = fs::read_to_string(root.join("run/udev/data").join(format!("b{device}"))).unwrap_or_default();
        let fact = |key: &str| known.lines().find_map(|line| line.strip_prefix("E:ID_PART_ENTRY_")?.strip_prefix(key)?.strip_prefix('='));
        if fact("SCHEME") != Some("gpt") || fact("TYPE") != Some(START_AREA) {
            continue;
        }
        let Ok(real) = fs::canonicalize(&folder) else { continue };
        let Some(disk) = real.parent() else { continue };
        let blocks = word(disk.join("queue/logical_block_size")).parse::<u64>().ok().filter(|size| *size >= 512).unwrap_or(512) / 512;
        let number = |key: &str| fact(key)?.parse::<u64>().ok();
        let part = (|| {
            Some(Part {
                number: u32::try_from(number("NUMBER")?).ok()?,
                start: number("OFFSET")? / blocks,
                size: number("SIZE")? / blocks,
                guid: guid(fact("UUID")?)?,
            })
        })();
        let (Some(part), Some(names)) = (part, look(&device, &root.join("dev").join(&name))) else {
            complete = false;
            continue;
        };
        areas.push(Area { part, drive: word(disk.join("device/model")), names });
    }
    (areas, complete)
}

fn guid(text: &str) -> Option<[u8; 16]> {
    let hex: String = text.chars().filter(|letter| *letter != '-').collect();
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    let mut bytes = [0; 16];
    for (at, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).ok()?;
    }
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    Some(bytes)
}

/// Closes the start area again, whatever happens.
struct Opened(PathBuf);

impl Drop for Opened {
    fn drop(&mut self) {
        let _ = unmount(&self.0, UnmountFlags::DETACH);
        let _ = fs::remove_dir(&self.0);
    }
}

fn names(root: &Path, device: &str, node: &Path) -> Option<Vec<String>> {
    // Linux mostly has its own start area open already, and then a second time is not possible.
    if let Some(place) = open_at(&fs::read_to_string(root.join("proc/self/mountinfo")).ok()?, device) {
        return in_folder(Path::new(&place));
    }
    let place = PathBuf::from(format!("/run/hackbook-start-{}", std::process::id()));
    fs::create_dir(&place).ok()?;
    let opened = Opened(place);
    mount(node, &opened.0, "vfat", MountFlags::RDONLY | MountFlags::NOSUID | MountFlags::NODEV | MountFlags::NOEXEC, None).ok()?;
    in_folder(&opened.0)
}

/// `36 35 8:1 / /boot/efi rw,relatime shared:1 - vfat /dev/sda1 rw`
pub(super) fn open_at(list: &str, device: &str) -> Option<String> {
    let place = list.lines().find_map(|line| {
        let words: Vec<&str> = line.split(' ').take(5).collect();
        (*words.get(2)? == device && *words.get(3)? == "/").then(|| words.get(4).copied()).flatten()
    })?;
    Some([("\\040", " "), ("\\011", "\t"), ("\\012", "\n"), ("\\134", "\\")].iter().fold(place.to_owned(), |text, (from, to)| text.replace(from, to)))
}

pub(super) fn in_folder(area: &Path) -> Option<Vec<String>> {
    let efi = area.join("EFI");
    let all = match fs::read_dir(&efi) {
        Ok(all) => all,
        // An empty start area is not a fault.
        Err(error) if error.kind() == ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut names: Vec<String> = all.flatten().take(NAMES).filter_map(|entry| entry.file_name().into_string().ok()).collect();
    names.sort();
    if efi.join(OPENCORE).is_file() {
        names.push(OPENCORE.into());
    }
    Some(names)
}
