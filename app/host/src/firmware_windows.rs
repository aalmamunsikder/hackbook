//! Asks Windows to restart into the BIOS. **Nobody has tried this on a real PC yet.**
//!
//! It starts Microsoft's own `shutdown`, never a program of ours, so no other program of this person can become the
//! administrator in its place. Windows asks the person first, as before the installer drive is written.

use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::SystemInformation::{FirmwareTypeBios, FirmwareTypeUefi, GetFirmwareType, GetSystemDirectoryW, GetTickCount64, FIRMWARE_TYPE};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, SW_HIDE};

use crate::firmware::{windows_command, Firmware, May, Refused};

/// `shutdown` only hands the wish over.
const LIMIT: u32 = 60_000;

/// This PC with Windows.
pub struct ThisWindows;

impl Firmware for ThisWindows {
    fn may(&self) -> May {
        // A PC that was started the old way has no such door.
        if kind() == Some(FirmwareTypeUefi) { May::Asks } else { May::No }
    }

    /// Windows finishes its updates by itself during a restart. A program with unsaved work can still stop it, because
    /// the command does not force anything.
    fn blocked(&self) -> Option<bool> {
        Some(false)
    }

    /// Both steps are one command for Windows, and it takes the first one back itself.
    fn aim(&self, _: bool) -> Result<(), Refused> {
        Ok(())
    }

    fn restart(&self) -> Result<(), Refused> {
        let run = || {
            let system = system_folder().ok_or(Refused::System)?;
            run_as_administrator(&format!("{system}\\cmd.exe"), &windows_command(&system))
        };
        std::thread::spawn(run).join().unwrap_or(Err(Refused::System))
    }

    fn up(&self) -> Option<Duration> {
        Some(up())
    }
}

fn kind() -> Option<FIRMWARE_TYPE> {
    let mut kind = 0;
    // SAFETY: the place is ours.
    (unsafe { GetFirmwareType(&mut kind) } != 0).then_some(kind)
}

pub(crate) fn started_the_old_way() -> bool {
    kind() == Some(FirmwareTypeBios)
}

pub(crate) fn up() -> Duration {
    // SAFETY: it only reads.
    Duration::from_millis(unsafe { GetTickCount64() })
}

/// "C:\Windows\System32", from Windows itself. A variable could name another place.
fn system_folder() -> Option<String> {
    let mut text = [0u16; 260];
    // SAFETY: the length is that of the buffer.
    let length = unsafe { GetSystemDirectoryW(text.as_mut_ptr(), text.len() as u32) };
    String::from_utf16(text.get(..usize::try_from(length).ok().filter(|length| *length > 0)?)?).ok()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// `Ok` if the person has allowed it and the program ended well.
fn run_as_administrator(program: &str, parameters: &str) -> Result<(), Refused> {
    let (verb, program, parameters) = (wide("runas"), wide(program), wide(parameters));
    // SAFETY: the texts end with a zero and live until the end, the window is only asked whose it is, and the handle is
    // closed once.
    unsafe {
        let ready = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        // Then the question comes to the front.
        let (mut window, mut owner) = (GetForegroundWindow(), 0);
        GetWindowThreadProcessId(window, &mut owner);
        if owner != std::process::id() {
            window = null_mut();
        }
        // We wait for the program, and an error is ours to tell.
        let mut start = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: window,
            lpVerb: verb.as_ptr(),
            lpFile: program.as_ptr(),
            lpParameters: parameters.as_ptr(),
            nShow: SW_HIDE,
            ..Default::default()
        };
        let started = ShellExecuteExW(&mut start) != 0;
        let error = GetLastError();
        if ready {
            CoUninitialize();
        }
        if !started {
            return Err(if error == ERROR_CANCELLED { Refused::Person } else { Refused::System });
        }
        if start.hProcess.is_null() {
            return Err(Refused::System);
        }
        let mut code = 1;
        let ended = WaitForSingleObject(start.hProcess, LIMIT) == WAIT_OBJECT_0 && GetExitCodeProcess(start.hProcess, &mut code) != 0;
        CloseHandle(start.hProcess);
        (ended && code == 0).then_some(()).ok_or(Refused::System)
    }
}
