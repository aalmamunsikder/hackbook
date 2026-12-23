//! Asks Windows for tables. Only reads, and decides nothing.
//!
//! **It has run only in a virtual machine**, see `engine/detect/WINDOWS.md`.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegGetValueW, RegQueryInfoKeyW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
    REG_BINARY, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::SystemInformation::{EnumSystemFirmwareTables, GetSystemFirmwareTable, ACPI};

use super::{Name, Source, TABLE_MAX};

pub(super) struct Windows;

impl Source for Windows {
    fn names(&self) -> Option<Vec<Name>> {
        // SAFETY: `answer` gives a buffer of the told length, or none and 0.
        let bytes = answer(|buffer, size| unsafe { EnumSystemFirmwareTables(ACPI, buffer, size) })?;
        Some(bytes.chunks_exact(4).filter_map(|name| name.try_into().ok()).collect())
    }

    fn table(&self, name: Name) -> Option<Vec<u8>> {
        // Windows wants the letters in the order that they have in memory.
        let id = u32::from_le_bytes(name);
        // SAFETY: as above.
        answer(|buffer, size| unsafe { GetSystemFirmwareTable(ACPI, id, buffer, size) })
    }

    fn saved(&self, key: &str) -> Option<Vec<Vec<u8>>> {
        let path: Vec<u16> = format!("HARDWARE\\ACPI\\{key}").encode_utf16().chain([0]).collect();
        let mut found = Vec::new();
        match Key::open(HKEY_LOCAL_MACHINE, &path) {
            Ok(key) => key.collect(3, &mut found)?,
            Err(ERROR_FILE_NOT_FOUND) => {}
            Err(_) => return None,
        }
        Some(found)
    }
}

/// A text that Windows keeps for this person, below `HKEY_CURRENT_USER`.
pub fn own_setting(key: &str, name: &str) -> Option<String> {
    let [key, name] = [key, name].map(|text| text.encode_utf16().chain([0]).collect::<Vec<u16>>());
    let mut text = vec![0u16; 1024];
    let mut size = u32::try_from(text.len() * 2).ok()?;
    // SAFETY: both names end with a zero, and `size` is the length of the buffer in bytes.
    let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, null_mut(), text.as_mut_ptr().cast(), &mut size) };
    let length = usize::try_from(size / 2).ok().filter(|_| result == ERROR_SUCCESS)?;
    String::from_utf16(text.get(..length)?.split(|unit| *unit == 0).next()?).ok()
}

/// Asks for the length first, and then for the bytes.
fn answer(ask: impl Fn(*mut u8, u32) -> u32) -> Option<Vec<u8>> {
    let size = ask(null_mut(), 0);
    let mut bytes = vec![0u8; usize::try_from(size).ok().filter(|size| (1..=TABLE_MAX).contains(size))?];
    (ask(bytes.as_mut_ptr(), size) == size).then_some(bytes)
}

/// A key of the registry, opened for reading.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: we opened it, and nobody else has it.
        unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    /// `path` ends with a zero.
    fn open(parent: HKEY, path: &[u16]) -> Result<Key, u32> {
        let mut key: HKEY = null_mut();
        // SAFETY: the path ends with a zero, and `parent` is open.
        match unsafe { RegOpenKeyExW(parent, path.as_ptr(), 0, KEY_READ, &mut key) } {
            ERROR_SUCCESS => Ok(Key(key)),
            error => Err(error),
        }
    }

    /// The bytes in this key and in those below it. The names below are the maker, the name and
    /// the revision of the table. They are not kept. `None` if anything can't be read.
    fn collect(&self, deeper: u32, found: &mut Vec<Vec<u8>>) -> Option<()> {
        self.values(found)?;
        for number in 0.. {
            let mut name = [0u16; 257];
            let mut length = 256;
            // SAFETY: the buffer has one character more than told, so it always ends with a zero.
            let result = unsafe { RegEnumKeyExW(self.0, number, name.as_mut_ptr(), &mut length, null(), null_mut(), null_mut(), null_mut()) };
            match result {
                ERROR_SUCCESS if deeper > 0 => Key::open(self.0, &name).ok()?.collect(deeper - 1, found)?,
                ERROR_NO_MORE_ITEMS => break,
                _ => return None,
            }
        }
        Some(())
    }

    fn values(&self, found: &mut Vec<Vec<u8>>) -> Option<()> {
        let mut longest = 0;
        // SAFETY: every place is ours or left out.
        let result = unsafe {
            RegQueryInfoKeyW(
                self.0, null_mut(), null_mut(), null(), null_mut(), null_mut(), null_mut(), null_mut(), null_mut(), &mut longest, null_mut(), null_mut(),
            )
        };
        let longest_size = usize::try_from(longest).ok().filter(|size| result == ERROR_SUCCESS && *size <= TABLE_MAX)?;
        for number in 0.. {
            let mut name = [0u16; 257];
            let (mut length, mut kind, mut size) = (256, 0, longest);
            let mut bytes = vec![0u8; longest_size];
            // SAFETY: both buffers have at least the told lengths.
            let result = unsafe { RegEnumValueW(self.0, number, name.as_mut_ptr(), &mut length, null(), &mut kind, bytes.as_mut_ptr(), &mut size) };
            match result {
                ERROR_SUCCESS if kind == REG_BINARY => {
                    bytes.truncate(usize::try_from(size).ok()?);
                    found.push(bytes);
                }
                ERROR_SUCCESS => {}
                ERROR_NO_MORE_ITEMS => break,
                _ => return None,
            }
        }
        Some(())
    }
}
