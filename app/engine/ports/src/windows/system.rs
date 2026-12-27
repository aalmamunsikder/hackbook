//! Asks Windows. The only file here that calls the system, and only with questions: nothing is
//! switched, reset or written, and no administrator rights are needed.
//!
//! **No real controller has ever answered it.** GitHub's Windows has no USB, see `../detect/WINDOWS.md`.
//! So it decides nothing: a question that fails gives `None`.

use std::mem::{offset_of, size_of};
use std::ptr::{null, null_mut};

use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::Properties::*;
use windows_sys::Win32::Devices::Usb::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;

use super::{is_hub, raw, Answers, Child, Host, Hub};
use crate::read::{Scan, DEEPEST};

/// The fixed part, then up to 30 pipes.
const LONGEST_CONNECTION: usize = offset_of!(USB_NODE_CONNECTION_INFORMATION_EX, PipeList) + 30 * size_of::<USB_PIPE_INFO>();
const PROTOCOLS: usize = size_of::<USB_NODE_CONNECTION_INFORMATION_EX_V2>();
/// The name of a hub is at its end, so there is no fixed length.
const LONGEST_CONNECTOR: usize = 1024;

// The places that `raw` reads from.
const _: () = {
    assert!(offset_of!(USB_NODE_CONNECTION_INFORMATION_EX, DeviceDescriptor) == 4);
    assert!(offset_of!(USB_DEVICE_DESCRIPTOR, bDeviceClass) == 4);
    assert!(offset_of!(USB_DEVICE_DESCRIPTOR, bDeviceProtocol) == 6);
    assert!(offset_of!(USB_NODE_CONNECTION_INFORMATION_EX, ConnectionStatus) == 31);
    assert!(offset_of!(USB_NODE_CONNECTION_INFORMATION_EX, PipeList) == 35);
    assert!(NoDeviceConnected == 0 && DeviceConnected == 1 && DeviceReset == 10);
    assert!(offset_of!(USB_NODE_CONNECTION_INFORMATION_EX_V2, Length) == 4);
    assert!(offset_of!(USB_NODE_CONNECTION_INFORMATION_EX_V2, SupportedUsbProtocols) == 8);
    assert!(PROTOCOLS == 16);
    assert!(offset_of!(USB_PORT_CONNECTOR_PROPERTIES, UsbPortProperties) == 8);
    assert!(offset_of!(USB_PORT_CONNECTOR_PROPERTIES, CompanionIndex) == 12);
    assert!(offset_of!(USB_PORT_CONNECTOR_PROPERTIES, CompanionPortNumber) == 14);
    assert!(offset_of!(USB_PORT_CONNECTOR_PROPERTIES, CompanionHubSymbolicLinkName) == 16);
    assert!(offset_of!(USB_NODE_INFORMATION, u) == 4 && offset_of!(USB_HUB_DESCRIPTOR, bNumberOfPorts) == 2);
    assert!(UsbHub == 0 && UsbRootHub == 1);
    assert!(offset_of!(USB_HUB_INFORMATION_EX, HighestPortNumber) == 4);
    // These questions need no right to read or write.
    let questions = [
        IOCTL_USB_GET_NODE_INFORMATION,
        IOCTL_USB_GET_HUB_INFORMATION_EX,
        IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX,
        IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX_V2,
        IOCTL_USB_GET_PORT_CONNECTOR_PROPERTIES,
    ];
    let mut at = 0;
    while at < questions.len() {
        assert!((questions[at] >> 14) & 3 == 0);
        at += 1;
    }
};

/// More than there can be, so that a mistake can't run forever.
const MOST: usize = 1000;

pub(crate) fn read() -> Scan {
    // The hub inside a controller is the one right below it.
    let hubs: Vec<(u32, u32, Vec<u16>)> = interfaces(&GUID_DEVINTERFACE_USB_HUB)
        .into_iter()
        .filter_map(|path| {
            let node = node(&path)?;
            Some((parent(node)?, node, path))
        })
        .collect();
    let mut hosts = Vec::new();
    for controller in interfaces(&GUID_DEVINTERFACE_USB_HOST_CONTROLLER).iter().filter_map(|path| node(path)) {
        if !is_on_pci(controller) {
            continue;
        }
        let mine = hubs.iter().filter(|(parent, ..)| *parent == controller);
        hosts.push(host(controller, mine.map(|(_, node, path)| hub(*node, path)).collect()));
    }
    super::scan(&hosts)
}

fn host(node: u32, hubs: Vec<Hub>) -> Host {
    let mut ids = list(node, &DEVPKEY_Device_HardwareIds);
    ids.extend(list(node, &DEVPKEY_Device_CompatibleIds));
    let (mut removal_policies, mut above) = (Vec::new(), Some(node));
    while let Some(node) = above.filter(|node| removal_policies.len() < MOST && is_on_pci(*node)) {
        // 0 means nothing, and keeps the count going.
        removal_policies.push(number(node, &DEVPKEY_Device_RemovalPolicy).unwrap_or(0));
        above = parent(node);
    }
    Host {
        ids,
        location_paths: list(node, &DEVPKEY_Device_LocationPaths),
        bus_number: number(node, &DEVPKEY_Device_BusNumber),
        address: number(node, &DEVPKEY_Device_Address),
        removal_policies,
        hubs,
    }
}

fn hub(node: u32, path: &[u16]) -> Hub {
    let devices = children(node).into_iter().map(|node| child(node, DEEPEST)).collect();
    let Some(handle) = Handle::open(path) else {
        return Hub { devices, ..Hub::default() };
    };
    let count = handle.ask(IOCTL_USB_GET_NODE_INFORMATION, &[], size_of::<USB_NODE_INFORMATION>());
    let highest = handle.ask(IOCTL_USB_GET_HUB_INFORMATION_EX, &[], size_of::<USB_HUB_INFORMATION_EX>());
    let count = count.and_then(|bytes| raw::port_count(&bytes));
    let highest = highest.and_then(|bytes| raw::highest_port(&bytes));
    let ports = (1..=count.max(highest).unwrap_or(0)).map(|port| answers(&handle, port, path)).collect();
    Hub { count, highest, ports, devices }
}

fn answers(hub: &Handle, port: u8, path: &[u16]) -> Answers {
    let own = u32::from(port);
    let connection = hub.ask(IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX, &[own], LONGEST_CONNECTION);
    // The number, the length of the question, and that we know USB 3.
    let protocols = hub.ask(IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX_V2, &[own, PROTOCOLS as u32, 0b100, 0], PROTOCOLS);
    // The rest is 0, which asks for the first other half.
    let connector = hub.ask(IOCTL_USB_GET_PORT_CONNECTOR_PROPERTIES, &[own], LONGEST_CONNECTOR);
    Answers {
        port,
        connection: connection.and_then(|bytes| raw::connection(&bytes, port)),
        protocols: protocols.and_then(|bytes| raw::protocols(&bytes, port)),
        connector: connector.and_then(|bytes| raw::connector(&bytes, port, path)),
    }
}

/// Of the ids, only those that say what a device can do. The others stay unread. Below a hub are other devices, and
/// below anything else its own parts. `deep`: how many hubs behind each other it still looks into.
fn child(node: u32, deep: usize) -> Child {
    let mut classes = list(node, &DEVPKEY_Device_CompatibleIds);
    let below = children(node).into_iter().filter(|part| is_on(*part, "USB"));
    let mut behind = Vec::new();
    if is_hub(&classes) {
        behind = below.filter(|_| deep > 0).map(|node| child(node, deep - 1)).collect();
    } else {
        classes.extend(below.flat_map(|part| list(part, &DEVPKEY_Device_CompatibleIds)));
    }
    Child {
        port: number(node, &DEVPKEY_Device_Address),
        name: one(node, &DEVPKEY_Device_BusReportedDeviceDesc),
        classes,
        behind,
    }
}

// ---- devices ------------------------------------------------------------

/// The paths of all devices of a kind, each with a zero at its end. They can contain serial
/// numbers, so they are only used to open a device or to find it.
fn interfaces(kind: &GUID) -> Vec<Vec<u16>> {
    // The list can grow between the two questions, because things are plugged in here.
    for _ in 0..3 {
        let mut size = 0;
        // SAFETY: the place is ours, and no name means all devices.
        if unsafe { CM_Get_Device_Interface_List_SizeW(&mut size, kind, null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) } != CR_SUCCESS {
            break;
        }
        // One more, so that it ends with a zero in any case.
        let Some(length) = usize::try_from(size).ok().filter(|size| *size < 1 << 20) else { break };
        let mut paths = vec![0u16; length + 1];
        // SAFETY: the buffer has room for `size` characters.
        match unsafe { CM_Get_Device_Interface_ListW(kind, null(), paths.as_mut_ptr(), size, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) } {
            CR_SUCCESS => return paths.split_inclusive(|unit| *unit == 0).filter(|path| path.len() > 1).map(<[u16]>::to_vec).collect(),
            CR_BUFFER_SMALL => {}
            _ => break,
        }
    }
    Vec::new()
}

/// The device behind the path of an interface. Its instance id stays inside this function.
fn node(interface: &[u16]) -> Option<u32> {
    let (mut kind, mut id, mut size, mut node) = (0, vec![0u16; 1024], 2046, 0);
    // SAFETY: the path ends with a zero. The buffer has 2 bytes more than `size`, so the id in it
    // always ends with a zero too.
    let found = unsafe {
        let bytes = id.as_mut_ptr().cast();
        CM_Get_Device_Interface_PropertyW(interface.as_ptr(), &DEVPKEY_Device_InstanceId, &mut kind, bytes, &mut size, 0) == CR_SUCCESS
            && kind == DEVPROP_TYPE_STRING
            && CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) == CR_SUCCESS
    };
    found.then_some(node)
}

fn parent(node: u32) -> Option<u32> {
    let mut parent = 0;
    // SAFETY: `node` came from Windows, and the place is ours.
    (unsafe { CM_Get_Parent(&mut parent, node, 0) } == CR_SUCCESS).then_some(parent)
}

fn children(node: u32) -> Vec<u32> {
    let (mut found, mut next) = (Vec::new(), 0);
    // SAFETY: `node` came from Windows, and the place is ours.
    let mut more = unsafe { CM_Get_Child(&mut next, node, 0) } == CR_SUCCESS;
    while more && found.len() < MOST {
        found.push(next);
        let last = next;
        // SAFETY: as above.
        more = unsafe { CM_Get_Sibling(&mut next, last, 0) } == CR_SUCCESS;
    }
    found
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

fn list(node: u32, key: &DEVPROPKEY) -> Vec<String> {
    property(node, key, DEVPROP_TYPE_STRING_LIST).map(|bytes| raw::texts(&bytes)).unwrap_or_default()
}

fn one(node: u32, key: &DEVPROPKEY) -> Option<String> {
    raw::texts(&property(node, key, DEVPROP_TYPE_STRING)?).into_iter().next()
}

fn number(node: u32, key: &DEVPROPKEY) -> Option<u32> {
    raw::u32_at(&property(node, key, DEVPROP_TYPE_UINT32)?, 0)
}

fn is_on(node: u32, bus: &str) -> bool {
    one(node, &DEVPKEY_Device_EnumeratorName).is_some_and(|name| name.eq_ignore_ascii_case(bus))
}

fn is_on_pci(node: u32) -> bool {
    is_on(node, "PCI")
}

// ---- hubs ---------------------------------------------------------------

/// A hub, opened only for questions about it.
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
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        // First without any right, which is enough for these questions. Microsoft's own example
        // asks for the right to write, so that is the second try. Nothing is ever written.
        [0, GENERIC_WRITE].into_iter().find_map(|access| {
            // SAFETY: the path ends with a zero.
            let handle = unsafe { CreateFileW(path.as_ptr(), access, share, null(), OPEN_EXISTING, 0, null_mut()) };
            (handle != INVALID_HANDLE_VALUE).then_some(Handle(handle))
        })
    }

    /// The question and the answer have the same place and the same length, as these drivers
    /// expect it. `start` is the beginning of the question, and the rest is 0.
    fn ask(&self, question: u32, start: &[u32], length: usize) -> Option<Vec<u8>> {
        let mut words = vec![0u32; length.div_ceil(4).max(start.len())];
        words.iter_mut().zip(start).for_each(|(word, value)| *word = *value);
        let (bytes, mut size) = (u32::try_from(length).ok()?, 0);
        let place = words.as_mut_ptr();
        // SAFETY: the buffer has at least `length` bytes. Windows copies the question before it
        // writes the answer, because all these questions are of the buffered kind.
        let done = unsafe { DeviceIoControl(self.0, question, place.cast(), bytes, place.cast(), bytes, &mut size, null_mut()) };
        if done == 0 {
            return None;
        }
        let mut answer: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
        answer.truncate(length.min(usize::try_from(size).ok()?));
        Some(answer)
    }
}
