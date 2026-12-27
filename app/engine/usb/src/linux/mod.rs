//! Linux: everything goes through UDisks2, the drive service of the desktop (07, 7.5).
//!
//! Every changing call carries `auth.no_user_interaction`. So the system either allows it
//! at once or says no, and nobody can be talked into typing a password for it. There is no
//! other way in here: no shell command, no `dd`, no administrator rights.
//!
//! With one exception: the volume with the whole installer of macOS has to be written byte by byte, and for that the
//! system itself asks for the password. It is asked before the erase, and only our own new partition is written.

mod news;
mod read;

use std::any::Any;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd as StdFd;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::time::Duration;

use zbus::blocking::connection::Builder;
use zbus::blocking::Connection;
use zbus::zvariant::{DynamicType, ObjectPath, OwnedFd, OwnedObjectPath, OwnedValue, Value};
use zbus::Message;

use crate::drive::{Area, Drive, DriveError, Drives, Identity, Mounted, NewArea, NewVolume, Reading, Watch};
use news::News;
pub(crate) use read::Places;

const SERVICE: &str = "org.freedesktop.UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const TABLE: &str = "org.freedesktop.UDisks2.PartitionTable";
const NO_WINDOW: &str = "auth.no_user_interaction";
/// Reading is quick, or something is wrong.
const READ_LIMIT: Duration = Duration::from_secs(30);
/// Formatting and unmounting wait for a slow stick.
const WORK_LIMIT: Duration = Duration::from_secs(600);

type Options<'a> = HashMap<&'a str, Value<'a>>;

/// The drives of this computer.
pub struct UDisks {
    reading: Connection,
    working: Connection,
    news: News,
    places: Places,
}

impl UDisks {
    /// `ours` are the folders that the job reads from. A drive that holds one of them, or
    /// this program, is never offered.
    pub fn of_this_computer(ours: &[PathBuf]) -> Result<Self, DriveError> {
        Self::connect(Builder::system, Places::of_this_computer(ours))
    }

    pub(crate) fn connect<'a>(
        bus: impl Fn() -> zbus::Result<Builder<'a>>,
        places: Places,
    ) -> Result<Self, DriveError> {
        let open = |limit| bus().and_then(|bus| bus.method_timeout(limit).build()).map_err(|error| said(&error));
        let reading = open(READ_LIMIT)?;
        let news = News::listen(&reading).map_err(|error| said(&error))?;
        Ok(UDisks { reading, working: open(WORK_LIMIT)?, news, places })
    }

    /// The only place that changes anything.
    fn work<B>(&self, object: &str, interface: &str, member: &str, body: &B) -> Result<Message, DriveError>
    where
        B: serde::Serialize + DynamicType,
    {
        self.working.call_method(Some(SERVICE), object, Some(interface), member, body).map_err(|error| said(&error))
    }

    /// The only call that lets the system ask for a password.
    fn open_block(&self, object: &str, mode: &str) -> Result<File, DriveError> {
        let open: OwnedFd = self.work(object, BLOCK, "OpenDevice", &(mode, Options::new()))?.body().deserialize().map_err(|_| DriveError::Failed)?;
        Ok(StdFd::from(open).into())
    }
}

impl Drop for UDisks {
    fn drop(&mut self) {
        // Ends the thread that waits for news.
        let _ = self.reading.clone().close();
    }
}

impl Drives for UDisks {
    fn read(&self) -> Result<Reading, DriveError> {
        let answer = self
            .reading
            .call_method(
                Some(SERVICE),
                "/org/freedesktop/UDisks2",
                Some("org.freedesktop.DBus.ObjectManager"),
                "GetManagedObjects",
                &(),
            )
            .map_err(|error| said(&error))?;
        let service = answer.header().sender().map(ToString::to_string).ok_or(DriveError::NoService)?;
        let objects: read::Objects = answer.body().deserialize().map_err(|_| DriveError::NoService)?;
        let mut reading = read::reading(&objects, &self.places);
        reading.service = service;
        Ok(reading)
    }

    fn wait_for_change(&self, limit: Duration) {
        self.news.wait(limit);
    }

    fn watch(&self, drive: &Drive) -> Box<dyn Watch> {
        let hardware = &drive.identity.hardware;
        Box::new(self.news.watch([hardware.drive.clone(), hardware.block.clone()]))
    }

    fn mount(&self, volume: &str, read_only: bool) -> Result<Mounted, DriveError> {
        let how = if read_only { "nosuid,nodev,noexec,ro" } else { "nosuid,nodev,noexec" };
        let options: Options<'_> = HashMap::from([("options", how.into()), (NO_WINDOW, true.into())]);
        let answer = self.work(volume, FILESYSTEM, "Mount", &(options,))?;
        let folder: String = answer.body().deserialize().map_err(|_| DriveError::Failed)?;
        // Asked separately: the number must not come from the folder that it has to prove.
        let number = self
            .reading
            .call_method(
                Some(SERVICE),
                volume,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(BLOCK, "DeviceNumber"),
            )
            .map_err(|error| said(&error))?;
        let number: OwnedValue = number.body().deserialize().map_err(|_| DriveError::Failed)?;
        let number = u64::try_from(number).map_err(|_| DriveError::Failed)?;
        Ok(Mounted { folder: folder.into(), number })
    }

    fn unmount(&self, volume: &str) -> Result<(), DriveError> {
        // No `force`: it could lose what another program is writing.
        let options: Options<'_> = HashMap::from([(NO_WINDOW, true.into())]);
        self.work(volume, FILESYSTEM, "Unmount", &(options,)).map(drop)
    }

    fn erase(&self, drive: &Identity) -> Result<(), DriveError> {
        // No `tear-down`: it can change settings of this computer.
        let options: Options<'_> = HashMap::from([(NO_WINDOW, true.into())]);
        self.work(&drive.hardware.block, BLOCK, "Format", &("gpt", options)).map(drop)
    }

    fn ask_for_area(&self, drive: &Identity) -> Result<(), DriveError> {
        // Only for reading. The system remembers the answer for some minutes, and asks for the same thing when the new
        // partition is opened.
        self.open_block(&drive.hardware.block, "r").map(drop)
    }

    fn open_area(&self, _drive: &Identity, _area: &NewArea, volume: &str) -> Result<Box<dyn Area + '_>, DriveError> {
        Ok(Box::new(RawArea(self.open_block(volume, "rw")?)))
    }

    fn make_volume(&self, drive: &Identity, new: &NewVolume, area: Option<&NewArea>) -> Result<String, DriveError> {
        let options: Options<'_> =
            HashMap::from([(NO_WINDOW, true.into()), ("partition-uuid", new.uuid.as_str().into())]);
        // No `mkfs-args`: with it, UDisks2 asks for the password of an administrator.
        let format: Options<'_> = HashMap::from([(NO_WINDOW, true.into()), ("label", new.label.into())]);
        let body = (new.offset, new.size, new.kind, "", options, "vfat", format);
        let answer = self.work(&drive.hardware.block, TABLE, "CreatePartitionAndFormat", &body)?;
        let made: OwnedObjectPath = answer.body().deserialize().map_err(|_| DriveError::Failed)?;
        if let Some(area) = area {
            let options: Options<'_> =
                HashMap::from([(NO_WINDOW, true.into()), ("partition-uuid", area.uuid.as_str().into())]);
            self.work(&drive.hardware.block, TABLE, "CreatePartition", &(area.offset, area.size, area.kind, "", options))?;
        }
        Ok(made.as_str().to_owned())
    }

    fn release(&self, drive: &Identity) -> Result<(), DriveError> {
        let options = || -> Options<'_> { HashMap::from([(NO_WINDOW, true.into())]) };
        let object = &drive.hardware.drive;
        self.work(object, DRIVE, "PowerOff", &(options(),))
            .or_else(|_| self.work(object, DRIVE, "Eject", &(options(),)))
            .map(drop)
    }

    fn errors(&self, disk: &str) -> Option<u64> {
        self.places.errors(disk.rsplit('/').next()?)
    }

    fn keep_awake(&self) -> Option<Box<dyn Any + Send>> {
        keep_awake(&self.working, "Making a USB stick")
    }
}

/// The computer may sleep again when the answer is dropped.
pub(crate) fn keep_awake(system: &Connection, why: &str) -> Option<Box<dyn Any + Send>> {
    let answer = system.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1",
        Some("org.freedesktop.login1.Manager"),
        "Inhibit",
        &("sleep:idle", "Hackbook", why, "block"),
    );
    let open: OwnedFd = answer.ok()?.body().deserialize().ok()?;
    Some(Box::new(open))
}

/// A partition as the system opened it for us. It ends where the partition ends.
struct RawArea(File);

impl Area for RawArea {
    fn put(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all_at(bytes, at)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.sync_all()?;
        // Now the memory of the system may forget it.
        Ok(rustix::fs::fadvise(&self.0, 0, None, rustix::fs::Advice::DontNeed)?)
    }

    fn get(&mut self, at: u64, bytes: &mut [u8]) -> io::Result<()> {
        self.0.read_exact_at(bytes, at)
    }
}

/// Only the kind of the error. Its text names devices and folders.
fn said(error: &zbus::Error) -> DriveError {
    let zbus::Error::MethodError(name, _, _) = error else { return DriveError::NoService };
    match name.as_str() {
        "org.freedesktop.UDisks2.Error.NotAuthorized"
        | "org.freedesktop.UDisks2.Error.NotAuthorizedCanObtain"
        | "org.freedesktop.UDisks2.Error.NotAuthorizedDismissed"
        | "org.freedesktop.DBus.Error.AccessDenied" => DriveError::Refused,
        "org.freedesktop.UDisks2.Error.DeviceBusy" => DriveError::Busy,
        "org.freedesktop.UDisks2.Error.AlreadyMounted" => DriveError::Mounted,
        "org.freedesktop.UDisks2.Error.NotMounted" => DriveError::NotMounted,
        "org.freedesktop.DBus.Error.UnknownObject"
        | "org.freedesktop.DBus.Error.UnknownInterface"
        | "org.freedesktop.DBus.Error.UnknownMethod" => DriveError::Gone,
        "org.freedesktop.DBus.Error.ServiceUnknown" | "org.freedesktop.DBus.Error.NameHasNoOwner" => DriveError::NotRunning,
        "org.freedesktop.DBus.Error.NoReply" => DriveError::NoService,
        _ => DriveError::Failed,
    }
}

/// UDisks2 gives paths as bytes with a zero at the end.
fn path_of(bytes: &[u8]) -> PathBuf {
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    PathBuf::from(OsString::from_vec(bytes.to_vec()))
}

fn is_real(object: &ObjectPath<'_>) -> bool {
    object.as_str() != "/"
}
