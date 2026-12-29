//! What the running macOS says about itself, without a password: whether the drivers for the picture and the sound
//! work, how it slept, and which drive it started from.
//!
//! Every answer comes from a program of macOS. Their texts hold serial numbers and names of networks, so only the few
//! values below leave this module. What a program does not say stays `None`: unknown is not "broken".
//!
//! [`look`] takes the programs as a trait, so all of it is tested on every system with the real output of
//! macOS 15 and 26 from the virtual machines of GitHub. Those have no real graphics card, sound chip or sleep.

pub mod disks;
mod hibernate;
mod read;
mod sleep;

pub use disks::Area;
pub use read::Offer;
pub use hibernate::{hibernation, off, set_hibernation, turned_on, Hibernation, Power, Setting};
pub use sleep::{Cause, Missed, Moment, Rest};

/// One picture of this computer. No serial number, no name of a person or a network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// `15.8.4`
    pub macos: Option<String>,
    /// `1.0.8`. `None` if this macOS was not started by OpenCore, or OpenCore does not tell.
    pub opencore: Option<String>,
    /// The words of the processor: `Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz`
    pub cpu: Option<String>,
    /// The Mac that the startup files name: `iMac20,1`
    pub model: Option<String>,
    pub graphics: Vec<Graphics>,
    pub sound: Option<Sound>,
    /// `None` if macOS sees no Wi-Fi. An Intel card with HeliPort looks like a cable, so that is no fault.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub usb: Option<Usb>,
    /// The last time that it slept.
    pub rest: Option<Rest>,
    /// The last time that it went to sleep and started anew without a waking.
    pub missed: Option<Missed>,
    /// Whether macOS turns the PC off during a long sleep.
    pub hibernation: Option<Hibernation>,
    /// Where macOS itself is.
    pub home: Option<Drive>,
    /// Where OpenCore was started from.
    pub started: Option<Drive>,
    /// The same as the name of the partition, which stays.
    pub place: Option<String>,
    /// When this PC was started, in seconds since 1970.
    pub booted: Option<u64>,
    /// How far the clock of this place is from Greenwich, in seconds: 21600 in Dhaka.
    pub offset: Option<i64>,
    /// OpenCore Legacy Patcher has put a driver for the graphics into this macOS.
    pub patched: bool,
}

impl Seen {
    pub fn is_laptop(&self) -> bool {
        self.model.as_deref().is_some_and(|model| model.starts_with("MacBook"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graphics {
    /// `Radeon RX 6600`
    pub name: String,
    /// The driver of macOS runs. Without it everything is slow.
    pub driver: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sound {
    /// macOS has a driver for the sockets of the PC itself.
    pub own: bool,
    /// Where the sound goes now: `Headphones`.
    pub output: Option<String>,
    /// What that is.
    pub socket: Socket,
}

/// The name of a device beside the PC can be the name of a person: "Jane's AirPods".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Socket {
    /// A part of this PC.
    Own,
    Screen,
    Bluetooth,
    #[default]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usb {
    pub ports: usize,
    /// macOS leaves out every port after the fifteenth of one controller.
    pub too_many: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// `WD Blue SN570`
    pub name: String,
    pub usb: bool,
}

/// Why nothing was done with all rights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denied {
    /// The person has closed the window for the password, or did not know it.
    NoPassword,
    /// The password was right, and then it did not work.
    Failed,
}

/// What `osascript` says when it fails. Its numbers are the same in every language.
#[cfg_attr(not(unix), allow(dead_code))]
fn denied(words: &str) -> Denied {
    if ["(-128)", "(-60005)", "(-60006)", "(-60007)"].iter().any(|number| words.contains(number)) { Denied::NoPassword } else { Denied::Failed }
}

fn with_rights(command: &str, why: &str) -> String {
    format!("do shell script \"{command}\" with prompt \"{why}\" with administrator privileges")
}

/// The programs of macOS.
pub trait Programs {
    /// Everything that it writes. `None` if it is missing, slow or fails.
    fn ask(&self, program: &str, arguments: &[&str]) -> Option<Vec<u8>>;

    /// The same for a program that waits for the person or for Apple.
    fn ask_person(&self, program: &str, arguments: &[&str]) -> Option<Vec<u8>> {
        self.ask(program, arguments)
    }

    /// Runs a line of ours with all rights. macOS asks for the password in its own window, and that can take as long as the
    /// person needs. `why` is shown there.
    fn ask_password(&self, command: &str, why: &str) -> Result<(), Denied> {
        self.ask_person("/usr/bin/osascript", &["-e", &with_rights(command, why)]).map(drop).ok_or(Denied::NoPassword)
    }
}

const OPENCORE: &str = "4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102";

/// The partition that OpenCore was started from, if it tells.
fn started_from(programs: &dyn Programs) -> Option<String> {
    let path = programs.ask("/usr/sbin/nvram", &[&format!("{OPENCORE}:boot-path")])?;
    read::partition_uuid(&String::from_utf8_lossy(&path))
}

/// What Apple offers for this Mac. It can take a minute. `None` without the internet.
pub fn offers(programs: &dyn Programs) -> Option<Vec<Offer>> {
    let text = programs.ask_person("/usr/sbin/softwareupdate", &["--list"])?;
    Some(read::offers(&String::from_utf8_lossy(&text)))
}

/// The sound chip of the PC: vendor and device.
pub fn sound_chip(programs: &dyn Programs) -> Option<(u16, u16)> {
    read::sound_chip(&programs.ask("/usr/sbin/ioreg", &["-a", "-r", "-n", "IOHDACodecDevice", "-d", "1"])?)
}

/// The driver IOAudioHDA has the sound chip. It finds the sockets by itself, so it has no settings to try.
pub fn sound_finds_itself(programs: &dyn Programs) -> bool {
    programs.ask("/usr/sbin/ioreg", &["-a", "-r", "-c", "IOAudioHDAController", "-d", "1"]).is_some_and(|answer| read::sound_finds_itself(&answer))
}

/// The number of the settings that the sound driver uses now.
pub fn sound_number(programs: &dyn Programs) -> Option<u16> {
    read::sound_number(&programs.ask("/usr/sbin/ioreg", &["-a", "-r", "-n", "HDEF", "-d", "1"])?)
}

/// Whether a file or an app is there.
pub fn is_there(programs: &dyn Programs, path: &str) -> bool {
    programs.ask("/bin/ls", &["-d", path]).is_some_and(|answer| !answer.is_empty())
}

/// The tables of the firmware, with the changes that OpenCore has made to them.
pub fn tables(programs: &dyn Programs) -> Vec<Vec<u8>> {
    programs.ask("/usr/sbin/ioreg", &["-a", "-r", "-c", "AppleACPIPlatformExpert", "-d", "1"]).map(|answer| read::tables(&answer)).unwrap_or_default()
}

/// Takes a few seconds, so never on the thread that draws the window.
pub fn look(programs: &dyn Programs) -> Seen {
    let text = |program: &str, arguments: &[&str]| programs.ask(program, arguments).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let nvram = |name: &str| text("/usr/sbin/nvram", &[&format!("{OPENCORE}:{name}")]);
    let profile = programs.ask("/usr/sbin/system_profiler", &["-json", "SPDisplaysDataType", "SPAudioDataType", "SPBluetoothDataType"]);
    let profile = profile.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or(serde_json::Value::Null);
    let wifi = text("/usr/sbin/networksetup", &["-listallhardwareports"]).and_then(|ports| read::wifi_device(&ports));
    let drive_of = |id: &str| programs.ask("/usr/sbin/diskutil", &["info", "-plist", id]).and_then(|bytes| read::drive(&bytes));
    let disks = programs.ask("/usr/sbin/diskutil", &["list", "-plist"]);
    let home = programs.ask("/usr/sbin/diskutil", &["info", "-plist", "/"]).and_then(|bytes| read::home_partition(&bytes));
    let place = started_from(programs);
    let (rest, missed) = text("/usr/bin/pmset", &["-g", "log"]).map(|log| sleep::nights(&log)).unwrap_or_default();
    Seen {
        macos: text("/usr/bin/sw_vers", &["-productVersion"]).and_then(|version| read::macos_version(&version)),
        opencore: nvram("opencore-version").and_then(|line| read::opencore_version(&line)),
        cpu: text("/usr/sbin/sysctl", &["-n", "machdep.cpu.brand_string"]).and_then(|name| read::clean(&name)),
        model: text("/usr/sbin/sysctl", &["-n", "hw.model"]).and_then(|name| read::clean(&name)),
        graphics: read::graphics(&profile),
        sound: read::sound(&profile),
        wifi: wifi.and_then(|device| text("/usr/sbin/networksetup", &["-getairportpower", &device])).and_then(|line| read::wifi_on(&line)),
        bluetooth: read::bluetooth(&profile),
        usb: programs.ask("/usr/sbin/ioreg", &["-a", "-r", "-c", "AppleUSBHostPort", "-d", "1"]).and_then(|bytes| read::usb(&bytes)),
        rest,
        missed,
        hibernation: hibernation(programs),
        started: place.as_ref().and_then(|uuid| read::disk_with(&disks?, uuid)).and_then(|disk| {
            let own = home.as_ref().and_then(|partition| read::whole_disk(partition)) == Some(disk.clone());
            // As in [`disks::areas`]: the drive with macOS is no stick, also on a cable.
            drive_of(&disk).map(|drive| Drive { usb: drive.usb && !own, ..drive })
        }),
        home: home.and_then(|partition| drive_of(&read::whole_disk(&partition)?)),
        place,
        booted: text("/usr/sbin/sysctl", &["-n", "kern.boottime"]).and_then(|line| read::boot_time(&line)),
        offset: text("/bin/date", &["+%z"]).and_then(|line| read::offset(&line)),
        patched: is_there(programs, "/System/Library/CoreServices/OpenCore-Legacy-Patcher.plist"),
    }
}

/// The programs of this computer, each with an end to our patience. On Linux none of them is there.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ThisMac;

#[cfg(unix)]
impl Programs for ThisMac {
    fn ask(&self, program: &str, arguments: &[&str]) -> Option<Vec<u8>> {
        run(program, arguments, 40)
    }

    fn ask_person(&self, program: &str, arguments: &[&str]) -> Option<Vec<u8>> {
        run(program, arguments, 600)
    }

    fn ask_password(&self, command: &str, why: &str) -> Result<(), Denied> {
        match run_to_end("/usr/bin/osascript", &["-e", &with_rights(command, why)], 600, true) {
            Some((true, _)) => Ok(()),
            Some((false, words)) => Err(denied(&String::from_utf8_lossy(&words))),
            // Nobody was there.
            None => Err(Denied::NoPassword),
        }
    }
}

#[cfg(unix)]
fn run(program: &str, arguments: &[&str], patience: u64) -> Option<Vec<u8>> {
    run_to_end(program, arguments, patience, false).filter(|(done, _)| *done).map(|(_, words)| words)
}

/// Whether it worked, and what it has written. `mistakes`: also what it says about them.
#[cfg(unix)]
fn run_to_end(program: &str, arguments: &[&str], patience: u64, mistakes: bool) -> Option<(bool, Vec<u8>)> {
    use crate::program::{read_all, Running};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    /// The log about sleep grows for a week.
    const MOST: u64 = 64 << 20;
    let until = Instant::now().checked_add(Duration::from_secs(patience))?;
    let (output, write) = std::io::pipe().ok()?;
    // Without the language of the person, so that the words are always English.
    let mut command = Command::new(program);
    command.args(arguments).env_clear().env("LANG", "C").stdin(Stdio::null()).stderr(if mistakes { write.try_clone().ok()?.into() } else { Stdio::null() }).stdout(write);
    let mut running = Running::new(command.spawn().ok()?);
    // It holds the other end of the pipe, and reading would never come to an end.
    drop(command);
    let bytes = read_all(output, MOST, until)?;
    Some((running.end(until.saturating_duration_since(Instant::now()))?.success(), bytes))
}

#[cfg(test)]
mod tests;
