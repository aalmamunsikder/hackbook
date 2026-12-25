//! Asks Windows. The only file here that calls the system, and only with questions: no device
//! or drive is opened for reading or writing its content.
//!
//! **It has run only in a virtual machine**, see `WINDOWS.md`. So it decides nothing: a question that
//! fails gives `None`.

use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::ptr::{null, null_mut};

use windows_sys::core::{GUID, PCWSTR};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::Display::*;
use windows_sys::Win32::Devices::Properties::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::DISPLAYCONFIG_PATH_ACTIVE;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Ioctl::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::*;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
use windows_sys::Win32::System::IO::DeviceIoControl;

use super::{may_read, plain_ids, raw, Device, Disk, Screen, Snapshot, Volumes};
use crate::DetectError;

// The places that `raw` reads from.
const _: () = {
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, RemovableMedia) == 10);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType) == 28);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, RawDeviceProperties) == raw::DESCRIPTOR_LENGTH);
    assert!(offset_of!(DEVICE_SEEK_PENALTY_DESCRIPTOR, IncursSeekPenalty) == 8);
    assert!(offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionCount) == 4);
    assert!(offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry) == raw::LAYOUT_START);
    assert!(size_of::<PARTITION_INFORMATION_EX>() == raw::LAYOUT_ENTRY);
    assert!(offset_of!(PARTITION_INFORMATION_EX, PartitionLength) == 16);
    assert!(offset_of!(PARTITION_INFORMATION_EX, Anonymous) == 32);
    assert!(offset_of!(PARTITION_INFORMATION_GPT, PartitionType) == 0);
    assert!(offset_of!(PARTITION_INFORMATION_MBR, BootIndicator) == 1);
    assert!(offset_of!(VOLUME_DISK_EXTENTS, Extents) == 8);
    assert!(size_of::<DISK_EXTENT>() == 24);
    assert!(offset_of!(DISK_GEOMETRY_EX, DiskSize) == 24);
    assert!(offset_of!(STORAGE_DEVICE_NUMBER, DeviceNumber) == 4);
    assert!(offset_of!(MEM_DES, MD_Alloc_Base) == 8 && offset_of!(MEM_DES, MD_Alloc_End) == 16);
    assert!(offset_of!(MEM_LARGE_DES, MLD_Alloc_Base) == 8 && offset_of!(MEM_LARGE_DES, MLD_Alloc_End) == 16);
    assert!(offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous) == 8);
    assert!(offset_of!(PROCESSOR_RELATIONSHIP, EfficiencyClass) == 1);
    assert!(offset_of!(PROCESSOR_RELATIONSHIP, GroupCount) == 22);
    assert!(offset_of!(PROCESSOR_RELATIONSHIP, GroupMask) == 24);
    assert!(size_of::<GROUP_AFFINITY>() == 16 && offset_of!(GROUP_AFFINITY, Mask) == 0);
    // These questions need no right to read or write.
    let questions = [
        IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
        IOCTL_DISK_GET_DRIVE_LAYOUT_EX,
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

/// More than any PC has, so that a mistake can't run forever.
const MOST_DEVICES: usize = 20_000;

pub(super) fn snapshot() -> Result<Snapshot, DetectError> {
    let tree = Tree::read().ok_or(DetectError::NoDeviceList)?;
    Ok(Snapshot {
        is_x86_64: native_machine().map(|machine| machine == IMAGE_FILE_MACHINE_AMD64),
        is_repair_system: Some(key_exists("SYSTEM\\CurrentControlSet\\Control\\MiniNT")),
        started_with_uefi: started_with_uefi(),
        secure_boot: secure_boot(),
        // The serial numbers end here, in a buffer that nobody else sees.
        names: raw::names(&smbios().unwrap_or_default()),
        cpuid: crate::cpu::ask_processor(),
        cores: cores(),
        disks: disks(&tree),
        volumes: volumes(),
        screens: screens(&tree),
        devices: tree.devices,
    })
}

// ---- small tools --------------------------------------------------------

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text(units: &[u16]) -> Option<String> {
    let end = units.iter().position(|unit| *unit == 0).unwrap_or(units.len());
    units.get(..end).map(String::from_utf16_lossy).filter(|text| !text.is_empty())
}

/// A key of the registry for the whole PC. `Some` if it is there.
fn key_exists(path: &str) -> bool {
    let path = wide(path);
    let mut key: HKEY = null_mut();
    // SAFETY: the path ends with a zero, and the key is closed right after.
    unsafe {
        let found = RegOpenKeyExW(HKEY_LOCAL_MACHINE, path.as_ptr(), 0, KEY_READ, &mut key) == ERROR_SUCCESS;
        if found {
            RegCloseKey(key);
        }
        found
    }
}

/// One value of the registry with at most `buffer` bytes. Gives the number of bytes.
fn registry(path: &str, value: &str, kind: REG_ROUTINE_FLAGS, buffer: *mut c_void, bytes: usize) -> Option<()> {
    let (path, value) = (wide(path), wide(value));
    let mut size = u32::try_from(bytes).ok()?;
    // SAFETY: both texts end with a zero, and the callers give a buffer of `bytes` bytes.
    let done = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, path.as_ptr(), value.as_ptr(), kind, null_mut(), buffer, &mut size) };
    (done == ERROR_SUCCESS).then_some(())
}

// ---- the PC -------------------------------------------------------------

/// The real processor, also if Windows only translates this program for it.
fn native_machine() -> Option<IMAGE_FILE_MACHINE> {
    let (mut own, mut native) = (0, 0);
    // SAFETY: both places are ours.
    let done = unsafe { IsWow64Process2(GetCurrentProcess(), &mut own, &mut native) };
    (done != 0).then_some(native)
}

fn started_with_uefi() -> Option<bool> {
    let mut kind: FIRMWARE_TYPE = FirmwareTypeUnknown;
    // SAFETY: the place is ours.
    let done = unsafe { GetFirmwareType(&mut kind) };
    (done != 0 && (kind == FirmwareTypeUefi || kind == FirmwareTypeBios)).then_some(kind == FirmwareTypeUefi)
}

fn secure_boot() -> Option<bool> {
    let mut value = 0u32;
    let path = "SYSTEM\\CurrentControlSet\\Control\\SecureBoot\\State";
    registry(path, "UEFISecureBootEnabled", RRF_RT_REG_DWORD, (&raw mut value).cast(), size_of::<u32>())?;
    Some(value != 0)
}

fn smbios() -> Option<Vec<u8>> {
    // SAFETY: without a buffer, Windows only tells the size.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, null_mut(), 0) };
    let mut bytes = vec![0u8; usize::try_from(size).ok().filter(|size| (1..1 << 24).contains(size))?];
    // SAFETY: the buffer has `size` bytes.
    let length = unsafe { GetSystemFirmwareTable(RSMB, 0, bytes.as_mut_ptr(), size) };
    (length > 0 && length <= size).then_some(bytes)
}

fn cores() -> Option<raw::Cores> {
    let mut size = 0u32;
    // SAFETY: without a buffer, Windows only tells the size.
    unsafe { GetLogicalProcessorInformationEx(RelationAll, null_mut(), &mut size) };
    // Numbers of 8 bytes, because the list has to start at such an address.
    let mut list = vec![0u64; usize::try_from(size).ok().filter(|size| (1..1 << 24).contains(size))?.div_ceil(8)];
    // SAFETY: the buffer has at least `size` bytes.
    let done = unsafe { GetLogicalProcessorInformationEx(RelationAll, list.as_mut_ptr().cast(), &mut size) };
    let bytes: Vec<u8> = list.iter().flat_map(|number| number.to_ne_bytes()).collect();
    raw::cores(bytes.get(..usize::try_from(size).ok()?).filter(|_| done != 0)?)
}

// ---- devices ------------------------------------------------------------

/// The device tree. `nodes` has the number of Windows for each device.
struct Tree {
    devices: Vec<Device>,
    nodes: Vec<u32>,
}

impl Tree {
    /// From the root down, so that no instance id is needed: they contain serial numbers.
    fn read() -> Option<Tree> {
        let mut root = 0;
        // SAFETY: no name means the root.
        if unsafe { CM_Locate_DevNodeW(&mut root, null(), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
            return None;
        }
        let mut tree = Tree { devices: Vec::new(), nodes: Vec::new() };
        let mut waiting = vec![(root, None)];
        while let Some((node, parent)) = waiting.pop() {
            if tree.nodes.len() >= MOST_DEVICES {
                return None;
            }
            let own = tree.nodes.len();
            tree.nodes.push(node);
            tree.devices.push(device(node, parent));
            let (mut next, start) = (0, waiting.len());
            // SAFETY: `node` came from Windows, and the place is ours.
            let mut more = unsafe { CM_Get_Child(&mut next, node, 0) } == CR_SUCCESS;
            while more && waiting.len() < MOST_DEVICES {
                waiting.push((next, Some(own)));
                let last = next;
                // SAFETY: as above.
                more = unsafe { CM_Get_Sibling(&mut next, last, 0) } == CR_SUCCESS;
            }
            // The first child is taken from the end first.
            if let Some(children) = waiting.get_mut(start..) {
                children.reverse();
            }
        }
        // Only the root: then Windows did not answer.
        (tree.nodes.len() > 1).then_some(tree)
    }

    /// The device behind the path of an interface. The path and the instance id contain serial
    /// numbers, so they stay inside this function.
    fn find(&self, interface: &[u16]) -> Option<usize> {
        let (mut kind, mut id, mut size) = (0, vec![0u16; 1024], 2046);
        // SAFETY: the path ends with a zero. The buffer has 2 bytes more than `size`, so the
        // id in it always ends with a zero too.
        let node = unsafe {
            let id_bytes = id.as_mut_ptr().cast();
            let found = CM_Get_Device_Interface_PropertyW(interface.as_ptr(), &DEVPKEY_Device_InstanceId, &mut kind, id_bytes, &mut size, 0);
            let mut node = 0;
            if found != CR_SUCCESS || kind != DEVPROP_TYPE_STRING || CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                return None;
            }
            node
        };
        self.nodes.iter().position(|known| *known == node)
    }
}

fn property(node: u32, key: &DEVPROPKEY, expected: DEVPROPTYPE) -> Option<Vec<u8>> {
    let (mut kind, mut size) = (0, 1024u32);
    let mut bytes = vec![0u8; 1024];
    for _ in 0..3 {
        // SAFETY: the buffer has `size` bytes.
        match unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, bytes.as_mut_ptr(), &mut size, 0) } {
            CR_SUCCESS => {
                bytes.truncate(usize::try_from(size).ok()?);
                return (kind == expected).then_some(bytes);
            }
            CR_BUFFER_SMALL if size < 1 << 20 => bytes.resize(usize::try_from(size).ok()?, 0),
            _ => return None,
        }
    }
    None
}

fn device(node: u32, parent: Option<usize>) -> Device {
    let list = |key| property(node, key, DEVPROP_TYPE_STRING_LIST).map(|bytes| raw::texts(&bytes)).unwrap_or_default();
    let one = |key| raw::texts(&property(node, key, DEVPROP_TYPE_STRING)?).into_iter().next();
    let number = |key| raw::u32_at(&property(node, key, DEVPROP_TYPE_UINT32)?, 0);
    // First of all the kind, because of most kinds nothing else may be read.
    let bus = one(&DEVPKEY_Device_EnumeratorName).unwrap_or_default();
    if !may_read(&bus) {
        return Device { parent, bus, ..Device::default() };
    }
    Device {
        parent,
        hardware_ids: plain_ids(&bus, list(&DEVPKEY_Device_HardwareIds)),
        compatible_ids: plain_ids(&bus, list(&DEVPKEY_Device_CompatibleIds)),
        class: property(node, &DEVPKEY_Device_ClassGuid, DEVPROP_TYPE_GUID).and_then(|bytes| raw::guid(&bytes)),
        service: one(&DEVPKEY_Device_Service),
        name: one(&DEVPKEY_Device_DeviceDesc),
        product: one(&DEVPKEY_Device_BusReportedDeviceDesc),
        location_paths: list(&DEVPKEY_Device_LocationPaths),
        bus_number: number(&DEVPKEY_Device_BusNumber),
        address: number(&DEVPKEY_Device_Address),
        removal_policy: number(&DEVPKEY_Device_RemovalPolicy),
        problem: problem(node),
        memory: if bus.eq_ignore_ascii_case("PCI") { memory(node) } else { Vec::new() },
        bus,
    }
}

fn problem(node: u32) -> Option<u32> {
    let (mut status, mut problem) = (0, 0);
    // SAFETY: both places are ours.
    let done = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) };
    (done == CR_SUCCESS).then_some(if status & DN_HAS_PROBLEM == 0 { 0 } else { problem })
}

/// The memory ranges that a device uses right now.
fn memory(node: u32) -> Vec<super::MemoryWindow> {
    let mut found = Vec::new();
    let mut resources = 0;
    // SAFETY: the place is ours. Every handle that Windows gives is given back once.
    unsafe {
        if CM_Get_First_Log_Conf(&mut resources, node, ALLOC_LOG_CONF) != CR_SUCCESS {
            return found;
        }
        for kind in [ResType_Mem, ResType_MemLarge] {
            let mut last = resources;
            // A PCI function has at most 6 windows and one ROM.
            for _ in 0..16 {
                let (mut next, mut size) = (0, 0);
                let more = CM_Get_Next_Res_Des(&mut next, last, kind, null_mut(), 0) == CR_SUCCESS;
                if last != resources {
                    CM_Free_Res_Des_Handle(last);
                }
                last = resources;
                if !more {
                    break;
                }
                last = next;
                if CM_Get_Res_Des_Data_Size(&mut size, next, 0) == CR_SUCCESS && (24..4096).contains(&size) {
                    // Numbers of 8 bytes, because the answer starts at such an address.
                    let mut words = [0u64; 512];
                    if CM_Get_Res_Des_Data(next, words.as_mut_ptr().cast(), size, 0) == CR_SUCCESS {
                        let bytes: Vec<u8> = words.iter().take(3).flat_map(|word| word.to_ne_bytes()).collect();
                        found.extend(raw::memory_window(&bytes));
                    }
                }
            }
            if last != resources {
                CM_Free_Res_Des_Handle(last);
            }
        }
        CM_Free_Log_Conf_Handle(resources);
    }
    found
}

// ---- drives -------------------------------------------------------------

/// A drive or volume, opened only for questions about it.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: we opened it, and nobody else has it.
        unsafe { CloseHandle(self.0) };
    }
}

impl Handle {
    /// `path` ends with a zero.
    fn open(path: &[u16]) -> Option<Handle> {
        // 0: neither the right to read nor to write. Everyone may ask so.
        let access = 0;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        // SAFETY: the path ends with a zero.
        let handle = unsafe { CreateFileW(path.as_ptr(), access, share, null(), OPEN_EXISTING, 0, null_mut()) };
        (handle != INVALID_HANDLE_VALUE).then_some(Handle(handle))
    }

    /// The answer, or the number of the error.
    fn ask(&self, question: u32, input: &[u32], longest: usize) -> Result<Vec<u8>, WIN32_ERROR> {
        let mut words = vec![0u64; longest.div_ceil(8)];
        let mut size = 0;
        let (input_bytes, output_bytes) = (size_of_val(input) as u32, longest as u32);
        let start: *const c_void = if input.is_empty() { null() } else { input.as_ptr().cast() };
        // SAFETY: both lengths are those of our buffers.
        let done = unsafe { DeviceIoControl(self.0, question, start, input_bytes, words.as_mut_ptr().cast(), output_bytes, &mut size, null_mut()) };
        if done == 0 {
            // SAFETY: only reads a number.
            return Err(unsafe { GetLastError() });
        }
        let mut bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
        bytes.truncate(longest.min(size as usize));
        Ok(bytes)
    }

    fn property(&self, id: STORAGE_PROPERTY_ID, longest: usize) -> Vec<u8> {
        self.ask(IOCTL_STORAGE_QUERY_PROPERTY, &[id as u32, PropertyStandardQuery as u32, 0], longest).unwrap_or_default()
    }
}

/// A reader without a card.
fn is_empty(error: WIN32_ERROR) -> bool {
    matches!(error, ERROR_NOT_READY | ERROR_NO_MEDIA_IN_DRIVE)
}

fn disks(tree: &Tree) -> Option<Vec<Disk>> {
    let kind: GUID = GUID_DEVINTERFACE_DISK;
    let mut size = 0;
    // SAFETY: the place is ours, and no name means all devices.
    if unsafe { CM_Get_Device_Interface_List_SizeW(&mut size, &kind, null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) } != CR_SUCCESS {
        return None;
    }
    // One more, so that it ends with a zero in any case.
    let mut paths = vec![0u16; usize::try_from(size).ok()?.checked_add(1)?];
    // SAFETY: the buffer has room for `size` characters.
    if unsafe { CM_Get_Device_Interface_ListW(&kind, null(), paths.as_mut_ptr(), size, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) } != CR_SUCCESS {
        return None;
    }
    let paths = paths.split_inclusive(|unit| *unit == 0).filter(|path| path.len() > 1);
    Some(paths.map(|path| disk(path, tree)).collect())
}

/// `path` contains the serial number of the drive. It is only used to open it.
fn disk(path: &[u16], tree: &Tree) -> Disk {
    let device = tree.find(path);
    let name = device.and_then(|at| tree.nodes.get(at)).and_then(|node| property(*node, &DEVPKEY_Device_FriendlyName, DEVPROP_TYPE_STRING));
    let mut disk = Disk { device, name: name.and_then(|bytes| raw::texts(&bytes).into_iter().next()), ..Disk::default() };
    let Some(handle) = Handle::open(path) else {
        return disk;
    };
    disk.number = handle.ask(IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], 12).ok().and_then(|bytes| raw::u32_at(&bytes, 4));
    match handle.ask(IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 1024) {
        Ok(bytes) => disk.bytes = raw::u64_at(&bytes, 24),
        Err(error) => disk.is_empty = is_empty(error),
    }
    disk.descriptor = raw::descriptor(&handle.property(StorageDeviceProperty, raw::DESCRIPTOR_LENGTH));
    disk.spins = handle.property(StorageDeviceSeekPenaltyProperty, 12).get(8).map(|value| *value != 0);
    disk.partitions = handle.ask(IOCTL_DISK_GET_DRIVE_LAYOUT_EX, &[], 1 << 16).ok().and_then(|bytes| raw::partitions(&bytes));
    disk
}

/// The drives of a volume.
fn extents(path: &str) -> Result<Vec<u32>, WIN32_ERROR> {
    let handle = Handle::open(&wide(path)).ok_or(ERROR_ACCESS_DENIED)?;
    let bytes = handle.ask(IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], 4096)?;
    raw::disks_of_volume(&bytes).ok_or(ERROR_INVALID_DATA)
}

fn volumes() -> Volumes {
    let mut folder = [0u16; 261];
    // SAFETY: one character less than the buffer has, so that it always ends with a zero.
    unsafe { GetSystemWindowsDirectoryW(folder.as_mut_ptr(), 260) };
    // `C:\Windows` to `\\.\C:`
    let letter = text(&folder).and_then(|path| Some(path.get(..2)?.to_owned())).filter(|letter| letter.ends_with(':'));
    let mut start = [0u16; 261];
    let known = registry("SYSTEM\\Setup", "SystemPartition", RRF_RT_REG_SZ, start.as_mut_ptr().cast(), 520);
    let start = known.and_then(|()| text(&start)).filter(|path| path.starts_with("\\Device\\"));
    Volumes {
        windows: letter.and_then(|letter| extents(&format!("\\\\.\\{letter}")).ok()),
        start: start.and_then(|path| extents(&format!("\\\\?\\GLOBALROOT{path}")).ok()),
        mounted: mounted(),
    }
}

/// The drives of all volumes with a letter or a folder. `None` if one of them did not tell.
fn mounted() -> Option<Vec<u32>> {
    let mut name = [0u16; 261];
    // SAFETY: one character less than the buffer has.
    let search = unsafe { FindFirstVolumeW(name.as_mut_ptr(), 260) };
    if search == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut found = Some(Vec::new());
    loop {
        match drives_of(&name) {
            Some(more) => found.iter_mut().for_each(|found| found.extend(&more)),
            None => found = None,
        }
        // SAFETY: the search is still open, and the buffer as above.
        if unsafe { FindNextVolumeW(search, name.as_mut_ptr(), 260) } == 0 {
            // SAFETY: only reads a number. Anything but "no more" means that some are missing.
            if unsafe { GetLastError() } != ERROR_NO_MORE_FILES {
                found = None;
            }
            break;
        }
    }
    // SAFETY: we opened it, and use it no more.
    unsafe { FindVolumeClose(search) };
    found
}

/// Empty for a volume that nobody uses, and for discs.
fn drives_of(volume: &[u16]) -> Option<Vec<u32>> {
    const DISC: u32 = 5;
    const RAM_DISK: u32 = 6;
    let mut places = vec![0u16; 4096];
    let mut length = 0;
    // SAFETY: the name ends with a zero, and the buffer has 4096 characters.
    let (kind, done) = unsafe { (GetDriveTypeW(volume.as_ptr()), GetVolumePathNamesForVolumeNameW(volume.as_ptr(), places.as_mut_ptr(), 4096, &mut length)) };
    if matches!(kind, DISC | RAM_DISK) || done != 0 && places.first() == Some(&0) {
        return Some(Vec::new());
    }
    // Without the last character, the name means the volume and not its main folder.
    let name = text(volume)?;
    match extents(name.strip_suffix('\\').unwrap_or(&name)) {
        Err(error) if is_empty(error) => Some(Vec::new()),
        answer => answer.ok(),
    }
}

// ---- screens ------------------------------------------------------------

fn header(kind: DISPLAYCONFIG_DEVICE_INFO_TYPE, size: usize, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size as u32, adapterId: adapter, id }
}

fn screens(tree: &Tree) -> Option<Vec<Screen>> {
    let (mut paths, mut modes) = (0, 0);
    let mut list: Vec<DISPLAYCONFIG_PATH_INFO> = Vec::new();
    let mut result = ERROR_INSUFFICIENT_BUFFER;
    // A screen may be plugged in between the two questions.
    for _ in 0..3 {
        // SAFETY: the places are ours, and both buffers have the lengths that are told.
        result = unsafe {
            if GetDisplayConfigBufferSizes(QDC_ALL_PATHS, &mut paths, &mut modes) != ERROR_SUCCESS {
                return None;
            }
            list = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
            let mut mode_list = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
            QueryDisplayConfig(QDC_ALL_PATHS, &mut paths, list.as_mut_ptr(), &mut modes, mode_list.as_mut_ptr(), null_mut())
        };
        if result != ERROR_INSUFFICIENT_BUFFER {
            break;
        }
    }
    if result != ERROR_SUCCESS {
        return None;
    }
    let mut seen: Vec<(u32, i32, u32)> = Vec::new();
    let mut found: Vec<Screen> = Vec::new();
    // The list has every output once for each picture that it could show.
    for path in list.iter().take(paths as usize) {
        let target = &path.targetInfo;
        let id = (target.adapterId.LowPart, target.adapterId.HighPart, target.id);
        let is_active = path.flags & DISPLAYCONFIG_PATH_ACTIVE != 0;
        if let Some(screen) = seen.iter().position(|known| *known == id).and_then(|at| found.get_mut(at)) {
            screen.is_active |= is_active;
            screen.is_connected |= target.targetAvailable != 0;
            continue;
        }
        seen.push(id);
        found.push(screen(target, is_active, tree));
    }
    Some(found)
}

fn screen(target: &DISPLAYCONFIG_PATH_TARGET_INFO, is_active: bool, tree: &Tree) -> Screen {
    let is_connected = target.targetAvailable != 0;
    let mut adapter = DISPLAYCONFIG_ADAPTER_NAME {
        header: header(DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME, size_of::<DISPLAYCONFIG_ADAPTER_NAME>(), target.adapterId, 0),
        adapterDevicePath: [0; 128],
    };
    // SAFETY: the header says how long the whole structure is.
    let has_adapter = unsafe { DisplayConfigGetDeviceInfo((&raw mut adapter).cast()) } == 0 && adapter.adapterDevicePath.last() == Some(&0);
    let gpu = if has_adapter { tree.find(&adapter.adapterDevicePath) } else { None };
    let mut result = Screen { gpu, technology: target.outputTechnology, is_connected, is_active, ..Screen::default() };
    if is_connected {
        let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: header(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(), target.adapterId, target.id),
            ..Default::default()
        };
        let mut mode = DISPLAYCONFIG_TARGET_PREFERRED_MODE {
            header: header(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE, size_of::<DISPLAYCONFIG_TARGET_PREFERRED_MODE>(), target.adapterId, target.id),
            ..Default::default()
        };
        // SAFETY: the headers say how long the whole structures are.
        let (has_name, has_mode) = unsafe { (DisplayConfigGetDeviceInfo((&raw mut name).cast()) == 0, DisplayConfigGetDeviceInfo((&raw mut mode).cast()) == 0) };
        // The path in the same structure has the serial number of some screens. It is not used.
        result.name = text(&name.monitorFriendlyDeviceName).filter(|_| has_name);
        // SAFETY: both sides of this union are the same 32 bits. Bit 2 is `edidIdsValid`.
        result.has_edid = has_name.then(|| unsafe { name.flags.Anonymous.value } & 4 != 0);
        result.resolution = has_mode.then_some((mode.width, mode.height));
    }
    result
}

/// `PCWSTR` is a plain pointer to 16-bit characters. This stops the build if that changes.
const _: fn(&[u16]) -> PCWSTR = <[u16]>::as_ptr;
