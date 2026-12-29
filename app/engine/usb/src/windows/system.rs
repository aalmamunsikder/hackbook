//! Calls Windows. Reading needs no special rights. Only `writer.rs` opens drives in a way that can change them.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::{offset_of, size_of};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::Properties::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, SECURITY_ATTRIBUTES, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS};
use windows_sys::Win32::System::Ioctl::*;
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Power::{
    PowerCreateRequest, PowerRequestExecutionRequired, PowerRequestSystemRequired, PowerSetRequest,
};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::{FirmwareTypeUefi, GetFirmwareType, GetSystemWindowsDirectoryW, GetTickCount64};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::WindowsProgramming::{GetFirmwareEnvironmentVariableW, QueryUnbiasedInterruptTime, SetFirmwareEnvironmentVariableW};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, SW_HIDE};

use super::facts::{self, u32_at, u64_at, Disk, Files, Snapshot, Vol};
use crate::drive::DriveError;
use crate::sticks::Moment;

// The places that `facts` reads from and writes to.
const _: () = {
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, RemovableMedia) == 10);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, VendorIdOffset) == 12);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, ProductIdOffset) == 16);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, ProductRevisionOffset) == 20);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, SerialNumberOffset) == 24);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType) == 28);
    assert!(offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionCount) == 4);
    assert!(offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry) == 48);
    assert!(size_of::<PARTITION_INFORMATION_EX>() == 144);
    assert!(offset_of!(PARTITION_INFORMATION_EX, StartingOffset) == 8);
    assert!(offset_of!(PARTITION_INFORMATION_EX, PartitionLength) == 16);
    assert!(offset_of!(PARTITION_INFORMATION_EX, PartitionNumber) == 24);
    assert!(offset_of!(PARTITION_INFORMATION_EX, RewritePartition) == 28);
    assert!(offset_of!(PARTITION_INFORMATION_EX, Anonymous) == 32);
    assert!(offset_of!(PARTITION_INFORMATION_GPT, PartitionType) == 0);
    assert!(offset_of!(PARTITION_INFORMATION_GPT, PartitionId) == 16);
    assert!(offset_of!(VOLUME_DISK_EXTENTS, Extents) == 8);
    assert!(size_of::<DISK_EXTENT>() == 24);
    assert!(offset_of!(DISK_EXTENT, StartingOffset) == 8 && offset_of!(DISK_EXTENT, ExtentLength) == 16);
    assert!(offset_of!(DISK_GEOMETRY_EX, DiskSize) == 24);
    assert!(offset_of!(DISK_GEOMETRY, MediaType) == 8 && offset_of!(DISK_GEOMETRY, BytesPerSector) == 20);
    assert!(offset_of!(STORAGE_DEVICE_NUMBER, DeviceNumber) == 4);
    assert!(size_of::<CREATE_DISK>() == 24 && offset_of!(CREATE_DISK, Anonymous) == 4);
    assert!(offset_of!(CREATE_DISK_GPT, MaxPartitionCount) == 16);
    // These questions need no right to read or write.
    let questions = [
        IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
        IOCTL_DISK_GET_DRIVE_LAYOUT_EX,
        IOCTL_DISK_IS_WRITABLE,
        IOCTL_STORAGE_CHECK_VERIFY2,
        IOCTL_STORAGE_QUERY_PROPERTY,
        IOCTL_STORAGE_GET_DEVICE_NUMBER,
        IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
    ];
    let mut at = 0;
    while at < questions.len() {
        assert!((questions[at] >> 14) & 3 == 0);
        at += 1;
    }
};

/// The volumes that the writer holds, with what was on them.
pub(crate) type Closed = BTreeMap<String, Files>;

// ---- small tools --------------------------------------------------------

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn wide_path(path: &Path) -> Option<Vec<u16>> {
    path.to_str().map(wide)
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|unit| *unit == 0).unwrap_or(units.len());
    String::from_utf16_lossy(units.get(..end).unwrap_or_default())
}

fn units(bytes: &[u8]) -> Vec<u16> {
    bytes.chunks_exact(2).filter_map(|two| two.try_into().ok()).map(u16::from_le_bytes).collect()
}

fn last_error() -> WIN32_ERROR {
    // SAFETY: only reads a number.
    unsafe { GetLastError() }
}

pub(crate) fn meaning(error: WIN32_ERROR) -> DriveError {
    match error {
        ERROR_ACCESS_DENIED | ERROR_PRIVILEGE_NOT_HELD | ERROR_ELEVATION_REQUIRED | ERROR_CANCELLED | ERROR_ACCESS_DISABLED_BY_POLICY => {
            DriveError::Refused
        }
        ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_BUSY | ERROR_DEVICE_IN_USE | ERROR_OPEN_FILES => DriveError::Busy,
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_NOT_READY | ERROR_NO_MEDIA_IN_DRIVE | ERROR_DEV_NOT_EXIST
        | ERROR_DEVICE_NOT_CONNECTED | ERROR_NO_SUCH_DEVICE | ERROR_DEVICE_REMOVED => DriveError::Gone,
        _ => DriveError::Failed,
    }
}

/// A reader without a card.
fn is_empty(error: WIN32_ERROR) -> bool {
    matches!(error, ERROR_NOT_READY | ERROR_NO_MEDIA_IN_DRIVE)
}

/// A drive, a volume, a pipe or a process.
pub(crate) struct Handle(HANDLE);

// SAFETY: Windows lets every thread use a handle.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is ours, and nobody else has it.
        unsafe { CloseHandle(self.0) };
    }
}

impl Handle {
    fn open_with(path: &[u16], access: u32, flags: u32) -> Result<Handle, WIN32_ERROR> {
        if path.last() != Some(&0) {
            return Err(ERROR_INVALID_NAME);
        }
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        // SAFETY: the path ends with a zero.
        let handle = unsafe { CreateFileW(path.as_ptr(), access, share, null(), OPEN_EXISTING, flags, null_mut()) };
        if handle == INVALID_HANDLE_VALUE { Err(last_error()) } else { Ok(Handle(handle)) }
    }

    /// Only for questions. Everyone may ask them.
    pub fn ask_only(path: &str) -> Result<Handle, WIN32_ERROR> {
        Self::open_with(&wide(path), 0, 0)
    }

    /// For the writer. Needs administrator rights for drives and volumes.
    pub fn to_change(path: &str) -> Result<Handle, WIN32_ERROR> {
        Self::open_with(&wide(path), GENERIC_READ | GENERIC_WRITE, 0)
    }

    /// The other end of a pipe may learn who we are, but not act as us.
    pub fn pipe(name: &str) -> Result<Handle, WIN32_ERROR> {
        Self::open_with(&wide(name), GENERIC_READ | GENERIC_WRITE, SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
    }

    /// The answer, or the number of the error.
    pub fn ask(&self, question: u32, input: &[u8], longest: usize) -> Result<Vec<u8>, WIN32_ERROR> {
        // Numbers of 8 bytes, because Windows wants both to start at such an address.
        let mut given = vec![0_u64; input.len().div_ceil(8)];
        for (word, bytes) in given.iter_mut().zip(input.chunks(8)) {
            let mut all = [0; 8];
            all.iter_mut().zip(bytes).for_each(|(to, from)| *to = *from);
            *word = u64::from_ne_bytes(all);
        }
        let mut words = vec![0_u64; longest.div_ceil(8)];
        let mut size = 0;
        let from: *const c_void = if input.is_empty() { null() } else { given.as_ptr().cast() };
        let to: *mut c_void = if longest == 0 { null_mut() } else { words.as_mut_ptr().cast() };
        // SAFETY: both lengths are not longer than our buffers.
        let done = unsafe { DeviceIoControl(self.0, question, from, input.len() as u32, to, longest as u32, &mut size, null_mut()) };
        if done == 0 {
            return Err(last_error());
        }
        let mut bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
        bytes.truncate(longest.min(size as usize));
        Ok(bytes)
    }

    fn property(&self, id: STORAGE_PROPERTY_ID, longest: usize) -> Option<Vec<u8>> {
        let question: Vec<u8> = [id as u32, PropertyStandardQuery as u32, 0].iter().flat_map(|n| n.to_le_bytes()).collect();
        self.ask(IOCTL_STORAGE_QUERY_PROPERTY, &question, longest).ok()
    }

    pub fn number(&self) -> Option<u32> {
        u32_at(&self.ask(IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], 12).ok()?, 4)
    }

    pub fn seek(&self, at: u64) -> Result<(), WIN32_ERROR> {
        let at = i64::try_from(at).map_err(|_| ERROR_INVALID_PARAMETER)?;
        // SAFETY: the new place is not asked for.
        if unsafe { SetFilePointerEx(self.0, at, null_mut(), FILE_BEGIN) } == 0 { Err(last_error()) } else { Ok(()) }
    }

    /// Returns when the drive has everything.
    pub fn flush_all(&self) -> Result<(), WIN32_ERROR> {
        // SAFETY: the handle is open.
        if unsafe { FlushFileBuffers(self.0) } == 0 { Err(last_error()) } else { Ok(()) }
    }

    fn has_ended(&self, limit: Duration) -> bool {
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(self.0, u32::try_from(limit.as_millis()).unwrap_or(u32::MAX - 1)) == WAIT_OBJECT_0 }
    }
}

impl Read for &Handle {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let (mut size, length) = (0, u32::try_from(buffer.len()).unwrap_or(u32::MAX));
        // SAFETY: the buffer has at least `length` bytes.
        if unsafe { ReadFile(self.0, buffer.as_mut_ptr(), length, &mut size, null_mut()) } == 0 {
            // The other end of a pipe is closed.
            return if last_error() == ERROR_BROKEN_PIPE { Ok(0) } else { Err(io::Error::last_os_error()) };
        }
        Ok(size as usize)
    }
}

impl Write for &Handle {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let (mut size, length) = (0, u32::try_from(bytes.len()).unwrap_or(u32::MAX));
        // SAFETY: there are at least `length` bytes.
        if unsafe { WriteFile(self.0, bytes.as_ptr(), length, &mut size, null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(size as usize)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// ---- files --------------------------------------------------------------

#[cfg(windows)]
fn handle_of(file: &File) -> HANDLE {
    std::os::windows::io::AsRawHandle::as_raw_handle(file)
}

#[cfg(not(windows))]
fn handle_of(_: &File) -> HANDLE {
    null_mut()
}

fn volume_number(handle: HANDLE) -> Option<u64> {
    let mut about = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the place is ours, and the callers have the handle open.
    let done = unsafe { GetFileInformationByHandle(handle, &mut about) };
    (done != 0).then_some(about.dwVolumeSerialNumber.into())
}

/// The number of the volume that a folder is on. A link is not followed.
pub(crate) fn device_at(folder: &Path) -> Option<u64> {
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
    let handle = Handle::open_with(&wide_path(folder)?, 0, flags).ok()?;
    volume_number(handle.0)
}

pub(crate) fn device_of(file: &File) -> Option<u64> {
    volume_number(handle_of(file))
}

fn space(folder: &Path) -> Option<(u64, u64, u64)> {
    let path = wide_path(folder)?;
    let (mut mine, mut all, mut free) = (0, 0, 0);
    // SAFETY: the path ends with a zero, and the places are ours.
    let done = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut mine, &mut all, &mut free) };
    (done != 0).then_some((mine, all, free))
}

pub(crate) fn free_bytes(folder: &Path) -> Option<u64> {
    space(folder).map(|(mine, _, _)| mine)
}

pub(crate) fn used_bytes(folder: &Path) -> Option<u64> {
    space(folder).and_then(|(_, all, free)| all.checked_sub(free))
}

// ---- time and sleep -----------------------------------------------------

pub(crate) fn now() -> Moment {
    let mut awake = 0;
    // SAFETY: the place is ours. The second one only reads a number.
    let all = unsafe {
        QueryUnbiasedInterruptTime(&mut awake);
        GetTickCount64()
    };
    // In steps of 100 nanoseconds.
    Moment { awake: Duration::from_micros(awake / 10), all: Duration::from_millis(all) }
}

/// The computer does not go to sleep by itself until this is dropped.
pub(crate) fn keep_awake(why: &str) -> Option<Handle> {
    let mut reason = wide(why);
    let context = REASON_CONTEXT {
        Version: 0,
        Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
        Reason: REASON_CONTEXT_0 { SimpleReasonString: reason.as_mut_ptr() },
    };
    // SAFETY: the text ends with a zero, and Windows copies it.
    let handle = unsafe { PowerCreateRequest(&context) };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return None;
    }
    let handle = Handle(handle);
    // SAFETY: the handle is open. Tablets know only the second kind, and others only the first.
    let set = unsafe { [PowerRequestSystemRequired, PowerRequestExecutionRequired].map(|kind| PowerSetRequest(handle.0, kind) != 0) };
    set.contains(&true).then_some(handle)
}

// ---- devices ------------------------------------------------------------

/// The names of all devices of one kind, one after the other, each with a zero at its end.
fn interfaces(kind: &GUID) -> Option<Vec<u16>> {
    // Something may be plugged in between the two questions.
    for _ in 0..5 {
        let mut size = 0;
        // SAFETY: the place is ours, and no name means all devices.
        if unsafe { CM_Get_Device_Interface_List_SizeW(&mut size, kind, null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) } != CR_SUCCESS {
            return None;
        }
        let mut names = vec![0_u16; usize::try_from(size).ok()?.checked_add(1)?];
        // SAFETY: the buffer has room for `size` characters.
        match unsafe { CM_Get_Device_Interface_ListW(kind, null(), names.as_mut_ptr(), size, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) } {
            CR_SUCCESS => return Some(names),
            CR_BUFFER_SMALL => {}
            _ => return None,
        }
    }
    None
}

/// Changes when a drive or a volume comes or goes.
pub(crate) fn everything_there() -> Vec<u16> {
    [GUID_DEVINTERFACE_DISK, GUID_DEVINTERFACE_VOLUME].iter().filter_map(interfaces).flatten().collect()
}

fn property(node: u32, key: &DEVPROPKEY, expected: DEVPROPTYPE) -> Option<Vec<u8>> {
    let (mut kind, mut bytes, mut size) = (0, vec![0_u8; 1024], 1024);
    // SAFETY: the buffer has `size` bytes.
    let done = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, bytes.as_mut_ptr(), &mut size, 0) };
    bytes.truncate(usize::try_from(size).ok()?);
    (done == CR_SUCCESS && kind == expected).then_some(bytes)
}

/// The device with this name, if it is there right now.
fn node_of(path: &str) -> Option<u32> {
    let path = wide(path);
    // The buffer has 2 bytes more than `size`, so the id in it always ends with a zero.
    let (mut kind, mut id, mut size, mut node) = (0, vec![0_u16; 1024], 2046, 0);
    // SAFETY: the path ends with a zero, and the buffer is as described.
    unsafe {
        let place = id.as_mut_ptr().cast();
        let found = CM_Get_Device_Interface_PropertyW(path.as_ptr(), &DEVPKEY_Device_InstanceId, &mut kind, place, &mut size, 0);
        let known = found == CR_SUCCESS && kind == DEVPROP_TYPE_STRING;
        (known && CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) == CR_SUCCESS).then_some(node)
    }
}

/// When the device was plugged in. `None` if it is not there.
pub(crate) fn arrived(path: &str) -> Option<u64> {
    u64_at(&property(node_of(path)?, &DEVPKEY_Device_LastArrivalDate, DEVPROP_TYPE_FILETIME)?, 0)
}

/// The USB device that this drive is, or is in. `Err` if Windows did not tell.
fn usb_device(path: &str) -> Result<Option<u32>, ()> {
    let mut node = node_of(path).ok_or(())?;
    // No tree is deeper.
    for _ in 0..64 {
        let mut above = 0;
        // SAFETY: the place is ours.
        match unsafe { CM_Get_Parent(&mut above, node, 0) } {
            CR_SUCCESS => node = above,
            CR_NO_SUCH_DEVNODE => return Ok(None),
            _ => return Err(()),
        }
        let bus = property(node, &DEVPKEY_Device_EnumeratorName, DEVPROP_TYPE_STRING);
        if bus.is_some_and(|bus| text(&units(&bus)).eq_ignore_ascii_case("USB")) {
            return Ok(Some(node));
        }
    }
    Err(())
}

/// Makes it safe to take the drive out.
pub(crate) fn eject(path: &str) -> Result<(), DriveError> {
    let node = usb_device(path).ok().flatten().ok_or(DriveError::Failed)?;
    let (mut veto, mut who) = (PNP_VetoTypeUnknown, [0_u16; 260]);
    // With a place for the name of who is against it, Windows shows no message of its own.
    // SAFETY: the buffer has 260 characters.
    let done = unsafe { CM_Request_Device_EjectW(node, &mut veto, who.as_mut_ptr(), 260, 0) };
    match done {
        CR_SUCCESS if veto == PNP_VetoTypeUnknown => Ok(()),
        CR_SUCCESS | CR_REMOVE_VETOED => Err(DriveError::Busy),
        CR_ACCESS_DENIED => Err(DriveError::Refused),
        _ => Err(DriveError::Failed),
    }
}

/// Is there still something in the drive?
pub(crate) fn has_medium(path: &str) -> Option<bool> {
    match Handle::ask_only(path).ok()?.ask(IOCTL_STORAGE_CHECK_VERIFY2, &[], 4) {
        Ok(_) => Some(true),
        Err(error) if is_empty(error) => Some(false),
        Err(_) => None,
    }
}

// ---- drives -------------------------------------------------------------

/// Reads everything. `ours` are folders that must not be on a drive that is offered. `images` also looks into disks that
/// are files.
pub(crate) fn snapshot(ours: &[PathBuf], closed: &Closed, images: bool) -> Result<Snapshot, DriveError> {
    // Without this, Windows may show a window that asks for a disk.
    // SAFETY: only for this thread, and only about such windows.
    unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, null_mut()) };
    let paths = interfaces(&GUID_DEVINTERFACE_DISK).ok_or(DriveError::NoService)?;
    let disks: Vec<Disk> = paths.split(|unit| *unit == 0).filter(|path| !path.is_empty()).map(|path| disk(text(path))).collect();
    // Nobody needs to know what is on the others, and asking would wake up a hard drive again and again.
    let outside = |number: u32| {
        disks.iter().any(|disk| {
            let bus = disk.about.as_ref().map(|about| about.bus);
            disk.number == Some(number) && (bus.is_none_or(|bus| bus == facts::BUS_USB || images && bus == facts::BUS_IMAGE))
        })
    };
    let volumes = volumes(closed, &outside);
    Ok(Snapshot { volumes, used: used(ours), disks })
}

/// All disks, without their volumes.
pub(crate) fn disks() -> Option<Vec<Disk>> {
    // SAFETY: only for this thread, and only about windows that ask for a disk.
    unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, null_mut()) };
    let paths = interfaces(&GUID_DEVINTERFACE_DISK)?;
    Some(paths.split(|unit| *unit == 0).filter(|path| !path.is_empty()).map(|path| disk(text(path))).collect())
}

/// Windows was started in the new way, so the PC has a start list.
pub(crate) fn has_uefi() -> bool {
    let mut kind = 0;
    // SAFETY: the place is ours.
    unsafe { GetFirmwareType(&mut kind) != 0 && kind == FirmwareTypeUefi }
}

/// Switches the right on that an administrator has, but that is off until somebody asks.
pub(crate) fn may_change_firmware() -> bool {
    let mut token = null_mut();
    // SAFETY: the place is ours.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }
    let token = Handle(token);
    let name = wide("SeSystemEnvironmentPrivilege");
    let mut rights = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..TOKEN_PRIVILEGES::default() };
    rights.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
    // SAFETY: the name ends with a zero, and the places are ours. Success can also mean that nothing was switched on.
    unsafe {
        LookupPrivilegeValueW(null(), name.as_ptr(), &mut rights.Privileges[0].Luid) != 0
            && AdjustTokenPrivileges(token.0, 0, &rights, 0, null_mut(), null_mut()) != 0
            && last_error() == ERROR_SUCCESS
    }
}

/// The owner of the variables that the UEFI specification names.
const GLOBAL: &str = "{8be4df61-93ca-11d2-aa0d-00e098032b8c}";

/// `None` if the firmware has no such variable.
pub(crate) fn firmware(name: &str) -> Result<Option<Vec<u8>>, ()> {
    firmware_of(name, GLOBAL)
}

/// The same for a variable with another owner.
pub(crate) fn firmware_of(name: &str, owner: &str) -> Result<Option<Vec<u8>>, ()> {
    let (name, owner) = (wide(name), wide(owner));
    let mut bytes = vec![0_u8; 1 << 14];
    // SAFETY: both names end with a zero, and the buffer is as long as we say.
    let length = unsafe { GetFirmwareEnvironmentVariableW(name.as_ptr(), owner.as_ptr(), bytes.as_mut_ptr().cast(), 1 << 14) };
    if length == 0 {
        return if last_error() == ERROR_ENVVAR_NOT_FOUND { Ok(None) } else { Err(()) };
    }
    bytes.truncate(usize::try_from(length).map_err(drop)?);
    Ok(Some(bytes))
}

/// No bytes: the variable goes away. Windows keeps it without power, as such variables have to be.
pub(crate) fn set_firmware(name: &str, value: &[u8]) -> Result<(), ()> {
    let (name, owner) = (wide(name), wide(GLOBAL));
    let length = u32::try_from(value.len()).map_err(drop)?;
    // SAFETY: both names end with a zero, and the value is as long as we say.
    if unsafe { SetFirmwareEnvironmentVariableW(name.as_ptr(), owner.as_ptr(), value.as_ptr().cast(), length) } == 0 { Err(()) } else { Ok(()) }
}

/// `path` contains the serial number of the drive.
fn disk(path: String) -> Disk {
    let mut disk = Disk { arrived: arrived(&path), below_usb: usb_device(&path).ok().map(|usb| usb.is_some()), ..Disk::default() };
    if let Ok(handle) = Handle::ask_only(&path) {
        disk.number = handle.number();
        disk.about = handle.property(StorageDeviceProperty, 4096).and_then(|bytes| facts::about(&bytes));
        match handle.ask(IOCTL_STORAGE_CHECK_VERIFY2, &[], 4) {
            Ok(bytes) => (disk.has_medium, disk.changes) = (Some(true), u32_at(&bytes, 0)),
            Err(error) if is_empty(error) => disk.has_medium = Some(false),
            Err(_) => {}
        }
        if let Ok(bytes) = handle.ask(IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 1024) {
            disk.size = u64_at(&bytes, 24);
            disk.sector = u32_at(&bytes, 20);
            disk.removable = u32_at(&bytes, 8).map(|kind| kind == RemovableMedia as u32);
        }
        disk.writable = match handle.ask(IOCTL_DISK_IS_WRITABLE, &[], 0) {
            Ok(_) => Some(true),
            Err(ERROR_WRITE_PROTECT) => Some(false),
            Err(_) => None,
        };
        disk.layout = layout(&handle);
    }
    Disk { path, ..disk }
}

pub(crate) fn layout(disk: &Handle) -> Option<Vec<u8>> {
    disk.ask(IOCTL_DISK_GET_DRIVE_LAYOUT_EX, &[], 1 << 17).ok()
}

/// Where a volume is. Empty if it is on no disk. The name has no `\` at its end.
fn extents(name: &str) -> Result<Vec<(u32, u64, u64)>, WIN32_ERROR> {
    let answer = Handle::ask_only(name).and_then(|volume| volume.ask(IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], 8192));
    match answer {
        Ok(bytes) => facts::extents(&bytes).ok_or(ERROR_INVALID_DATA),
        // Drives that other programs make up are on no disk, or on a file that this program keeps open.
        Err(ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED) => Ok(Vec::new()),
        Err(error) if is_empty(error) => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

fn without_end(name: &str) -> &str {
    name.strip_suffix('\\').unwrap_or(name)
}

/// All volumes. `None` if one of them did not tell where it is.
fn volumes(closed: &Closed, outside: &dyn Fn(u32) -> bool) -> Option<Vec<Vol>> {
    let mut name = [0_u16; 261];
    // SAFETY: one character less than the buffer has, so that it always ends with a zero.
    let search = unsafe { FindFirstVolumeW(name.as_mut_ptr(), 260) };
    if search == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut found = Some(Vec::new());
    loop {
        match volume(text(&name), closed, outside) {
            Ok(volume) => found.iter_mut().for_each(|found| found.extend(volume.clone())),
            Err(()) => found = None,
        }
        // SAFETY: the search is still open, and the buffer as above.
        if unsafe { FindNextVolumeW(search, name.as_mut_ptr(), 260) } == 0 {
            // Anything but "no more" means that some are missing.
            if last_error() != ERROR_NO_MORE_FILES {
                found = None;
            }
            break;
        }
    }
    // SAFETY: we opened it, and use it no more.
    unsafe { FindVolumeClose(search) };
    found
}

fn volume(name: String, closed: &Closed, outside: &dyn Fn(u32) -> bool) -> Result<Option<Vol>, ()> {
    const DISC: u32 = 5;
    let wide_name = wide(&name);
    // SAFETY: the name ends with a zero.
    if unsafe { GetDriveTypeW(wide_name.as_ptr()) } == DISC {
        return Ok(None);
    }
    let on = match extents(without_end(&name)) {
        Ok(on) => on,
        // Taken out just now.
        Err(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => return Ok(None),
        Err(_) => return Err(()),
    };
    let held = closed.get(&name);
    let files = match held {
        Some(files) => files.clone(),
        None if on.iter().any(|(disk, _, _)| outside(*disk)) => files_on(&wide_name),
        None => Files::Nothing,
    };
    Ok(Some(Vol { places: places(&wide_name), on, files, closed: held.is_some(), name }))
}

fn files_on(volume: &[u16]) -> Files {
    let (mut label, mut system) = ([0_u16; 261], [0_u16; 261]);
    let (mut serial, mut longest, mut flags) = (0, 0, 0);
    // SAFETY: the name ends with a zero, and both buffers have more than 260 characters.
    let done = unsafe {
        GetVolumeInformationW(volume.as_ptr(), label.as_mut_ptr(), 260, &mut serial, &mut longest, &mut flags, system.as_mut_ptr(), 260)
    };
    if done != 0 {
        Files::Known { system: text(&system), label: text(&label), serial }
    } else if last_error() == FVE_E_LOCKED_VOLUME as u32 {
        Files::Locked
    } else {
        Files::Nothing
    }
}

/// Letters and folders.
fn places(volume: &[u16]) -> Vec<String> {
    let (mut all, mut length) = (vec![0_u16; 8192], 0);
    // SAFETY: the name ends with a zero, and the buffer has 8192 characters.
    let done = unsafe { GetVolumePathNamesForVolumeNameW(volume.as_ptr(), all.as_mut_ptr(), 8192, &mut length) };
    if done == 0 {
        return Vec::new();
    }
    all.split(|unit| *unit == 0).take_while(|place| !place.is_empty()).map(text).collect()
}

/// The disks that must never be offered. `None` if one of the places could not be found.
fn used(ours: &[PathBuf]) -> Option<Vec<u32>> {
    let mut folder = [0_u16; 261];
    // SAFETY: one character less than the buffer has.
    unsafe { GetSystemWindowsDirectoryW(folder.as_mut_ptr(), 260) };
    let mut places = vec![PathBuf::from(text(&folder)), std::env::current_exe().ok()?];
    places.extend(["USERPROFILE", "ProgramData", "ProgramFiles"].iter().filter_map(std::env::var_os).map(PathBuf::from));
    places.extend(memory_files());
    places.extend(ours.iter().cloned());
    let mut disks = start_disks()?;
    for place in places {
        disks.extend(disks_of(&place)?);
    }
    Some(disks)
}

/// The disks below a folder. It does not have to be there yet.
fn disks_of(place: &Path) -> Option<Vec<u32>> {
    // The real place, without links and letters that only stand for a folder. A memory file can't be opened, but the
    // folder above it can.
    let real = place.ancestors().find_map(|at| std::fs::canonicalize(at).ok())?;
    let real = real.to_str()?;
    if real.starts_with(r"\\?\UNC\") {
        return Some(Vec::new());
    }
    let (path, mut root, mut name) = (wide(real), [0_u16; 1025], [0_u16; 261]);
    // SAFETY: all texts end with a zero, and both buffers are one character longer than told.
    let found = unsafe {
        GetVolumePathNameW(path.as_ptr(), root.as_mut_ptr(), 1024) != 0
            && GetVolumeNameForVolumeMountPointW(root.as_ptr(), name.as_mut_ptr(), 260) != 0
    };
    if !found {
        return None;
    }
    let on = extents(without_end(&text(&name))).ok()?;
    Some(on.into_iter().map(|(disk, _, _)| disk).collect())
}

fn registry(path: &str, value: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u16>> {
    let (path, value) = (wide(path), wide(value));
    let (mut buffer, mut size) = (vec![0_u16; 32 << 10], 64 << 10);
    // SAFETY: both texts end with a zero, and the buffer has `size` bytes.
    let done = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, path.as_ptr(), value.as_ptr(), kind, null_mut(), buffer.as_mut_ptr().cast(), &mut size)
    };
    buffer.truncate((size / 2) as usize);
    (done == ERROR_SUCCESS).then_some(buffer)
}

/// The disks that Windows starts from.
fn start_disks() -> Option<Vec<u32>> {
    let Some(start) = registry("SYSTEM\\Setup", "SystemPartition", RRF_RT_REG_SZ).map(|units| text(&units)) else {
        return Some(Vec::new());
    };
    match extents(&format!(r"\\?\GLOBALROOT{start}")) {
        Ok(on) => Some(on.into_iter().map(|(disk, _, _)| disk).collect()),
        // The disks were changed since Windows was installed. The disk with Windows itself is known in another way.
        Err(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => Some(Vec::new()),
        Err(_) => None,
    }
}

/// Where Windows puts away its memory.
fn memory_files() -> Vec<PathBuf> {
    let path = "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Memory Management";
    let list = registry(path, "ExistingPageFiles", RRF_RT_REG_MULTI_SZ).unwrap_or_default();
    let names = list.split(|unit| *unit == 0).filter(|name| !name.is_empty()).map(text);
    names.map(|name| PathBuf::from(name.strip_prefix(r"\??\").unwrap_or(&name))).collect()
}

// ---- the two processes --------------------------------------------------

/// The program behind a process.
fn program_of(process: u32) -> Option<String> {
    // SAFETY: gives a handle that is closed below, or nothing.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process) };
    if handle.is_null() {
        return None;
    }
    let handle = Handle(handle);
    let (mut name, mut size) = (vec![0_u16; 32 << 10], 32 << 10);
    // SAFETY: the buffer has `size` characters.
    let done = unsafe { QueryFullProcessImageNameW(handle.0, 0, name.as_mut_ptr(), &mut size) };
    (done != 0).then(|| text(&name))
}

/// The writer only listens to the same program that it is.
pub(crate) fn is_from_us(pipe: &Handle) -> bool {
    let mut other = 0;
    // SAFETY: the place is ours.
    let done = unsafe { GetNamedPipeServerProcessId(pipe.0, &mut other) };
    let own = program_of(std::process::id());
    done != 0 && own.is_some() && program_of(other) == own
}

/// The end of the app: a new pipe with this name, for one process on this computer.
pub(crate) struct Listener(Handle);

impl Listener {
    pub fn new(name: &str) -> Result<Self, DriveError> {
        let name = wide(name);
        let nobody_else = PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE;
        let mode = PIPE_TYPE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let own_rights: *const SECURITY_ATTRIBUTES = null();
        // SAFETY: the name ends with a zero.
        let pipe = unsafe { CreateNamedPipeW(name.as_ptr(), nobody_else, mode, 1, 1 << 16, 1 << 16, 0, own_rights) };
        if pipe == INVALID_HANDLE_VALUE { Err(DriveError::NotRunning) } else { Ok(Listener(Handle(pipe))) }
    }

    /// Waits for exactly this process.
    pub fn wait_for(self, process: &Handle, limit: Duration) -> Result<Handle, DriveError> {
        let start = Instant::now();
        loop {
            // SAFETY: the pipe is open.
            let error = unsafe { if ConnectNamedPipe(self.0 .0, null_mut()) == 0 { last_error() } else { ERROR_PIPE_LISTENING } };
            match error {
                ERROR_PIPE_CONNECTED => break,
                ERROR_PIPE_LISTENING if start.elapsed() < limit && !process.has_ended(Duration::from_millis(20)) => {}
                _ => return Err(DriveError::NotRunning),
            }
        }
        let (mut other, wait) = (0, PIPE_WAIT);
        // SAFETY: both handles are open, and the places are ours.
        let right = unsafe {
            GetNamedPipeClientProcessId(self.0 .0, &mut other) != 0
                && other == GetProcessId(process.0)
                && SetNamedPipeHandleState(self.0 .0, &wait, null(), null()) != 0
        };
        if right { Ok(self.0) } else { Err(DriveError::NotRunning) }
    }
}

/// Our own program file, opened so that nobody can write, rename or delete it until this process ends.
static OWN_PROGRAM: Mutex<Option<Handle>> = Mutex::new(None);

/// Hackbook is installed for one person, so every program of this person could put another file in its place, and
/// that one would become the administrator. From here on it can't, as long as Hackbook runs. Whoever changes
/// the file before that has changed Hackbook itself.
pub(crate) fn hold_own_program() -> bool {
    let mut held = OWN_PROGRAM.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(path) = std::env::current_exe().ok().and_then(|path| wide_path(&path)) else { return false };
    // A virus scanner can be in the way for a moment.
    for _ in 0..20 {
        if held.is_some() {
            break;
        }
        // Others may only read it, and Windows reads it to start it again.
        // SAFETY: the path ends with a zero.
        let handle = unsafe { CreateFileW(path.as_ptr(), GENERIC_READ, FILE_SHARE_READ, null(), OPEN_EXISTING, 0, null_mut()) };
        if handle == INVALID_HANDLE_VALUE {
            std::thread::sleep(Duration::from_millis(50));
        } else {
            *held = Some(Handle(handle));
        }
    }
    held.is_some()
}

/// Starts this program again, after Windows has asked the person.
pub(crate) fn start_as_administrator(arguments: &str) -> Result<Handle, DriveError> {
    if !hold_own_program() {
        return Err(DriveError::NotRunning);
    }
    let program = std::env::current_exe().ok().and_then(|path| wide_path(&path)).ok_or(DriveError::NotRunning)?;
    let (verb, arguments) = (wide("runas"), wide(arguments));
    let start = move || {
        // SAFETY: the texts live until the end and end with a zero, and the window is only asked whose it is.
        unsafe {
            // Windows asks for this, because other programs may take part.
            let ready = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
            // Then the question comes to the front.
            let (mut window, mut owner) = (GetForegroundWindow(), 0);
            GetWindowThreadProcessId(window, &mut owner);
            if owner != std::process::id() {
                window = null_mut();
            }
            let mut what = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                hwnd: window,
                lpVerb: verb.as_ptr(),
                lpFile: program.as_ptr(),
                lpParameters: arguments.as_ptr(),
                nShow: SW_HIDE,
                ..SHELLEXECUTEINFOW::default()
            };
            let done = ShellExecuteExW(&mut what);
            let error = last_error();
            if ready {
                CoUninitialize();
            }
            if done == 0 {
                Err(if meaning(error) == DriveError::Refused { DriveError::Refused } else { DriveError::NotRunning })
            } else if what.hProcess.is_null() {
                Err(DriveError::NotRunning)
            } else {
                Ok(Handle(what.hProcess))
            }
        }
    };
    std::thread::spawn(start).join().unwrap_or(Err(DriveError::NotRunning))
}

/// Gives the writer time to let go of the volumes.
pub(crate) fn wait_for_end(process: &Handle, limit: Duration) {
    process.has_ended(limit);
}
