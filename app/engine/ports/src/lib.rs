//! The check of the USB ports. macOS uses at most 15 ports on one controller, so the map
//! has to name the right ones. The person plugs a stick into one socket after the other,
//! and Hackbook watches which port answers. See `docs/specs/10-usb-ports.md`.
//!
//! ```text
//! read(root) -> Scan          reads files, changes nothing
//! PortCheck::start(scan)      then update(scan) again and again
//! PortCheck::sockets()        what the person sees
//! PortCheck::outcome(all)     the map for UTBMap.kext
//! ```

mod check;
mod read;
// The tests run its pure parts on every system.
#[cfg(any(windows, hackbook_check_windows, test))]
mod windows;

pub use hackbook_kexts::{UsbMap, MAX_PORTS};
pub use check::{Outcome, PortCheck, Socket, SocketKind};
pub use read::{read, Controller, Firmware, Plugged, Port, PortKey, Scan};
