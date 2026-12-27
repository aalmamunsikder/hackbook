//! The check of the USB ports. macOS uses at most 15 ports on one controller, so the map
//! has to name the right ones. The person plugs a stick into one socket after the other,
//! and Hackbook watches which port answers.
//!
//! ```text
//! read(root) -> Scan          reads files, changes nothing
//! PortCheck::start_with(scan, used)   then update(scan) again and again
//! PortCheck::sockets()        what the person sees
//! PortCheck::outcome(all)     the map for HackbookUSB.kext
//!
//! PortCheck::start_choice()   or choice_from(map): what the person changes by hand
//! PortCheck::map_of(choice)   the map of it
//! ```

mod check;
mod read;
// The tests run its pure parts on every system.
#[cfg(any(windows, hackbook_check_windows, test))]
mod windows;

pub use hackbook_kexts::{ControllerMatch, UsbMap, UsbPlug, MAX_PORTS};
pub use check::{Choice, HandController, HandRow, InMap, Locked, Outcome, Place, Plug, PortCheck, Reach, Socket, SocketKind, Switch, Used};
pub use read::{read, Behind, Controller, DeviceKind, Firmware, Plugged, Port, PortKey, Scan};
