//! The calls. Written from Microsoft's documentation.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{GetLastError, CRYPT_E_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::Security::Cryptography::{
    szOID_PKIX_KP_SERVER_AUTH, CertCloseStore, CertEnumCertificatesInStore, CertGetEnhancedKeyUsage, CertOpenSystemStoreW, CERT_CONTEXT, CTL_USAGE,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};

const SETTINGS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The trusted roots of this user and this PC, as far as they may vouch for a server.
pub(super) fn certificates() -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    let name = wide("ROOT");
    // SAFETY: the name ends with a zero, and 0 stands for the usual provider.
    let store = unsafe { CertOpenSystemStoreW(0, name.as_ptr()) };
    if store.is_null() {
        return all;
    }
    let mut now: *const CERT_CONTEXT = null();
    loop {
        // SAFETY: the store is open. The call frees the one before and gives the next or null.
        now = unsafe { CertEnumCertificatesInStore(store, now) };
        if now.is_null() {
            break;
        }
        // SAFETY: Windows keeps the entry and its bytes until the next call.
        let bytes = unsafe { std::slice::from_raw_parts((*now).pbCertEncoded, (*now).cbCertEncoded as usize) };
        if for_servers(now) {
            all.push(bytes.to_vec());
        }
    }
    // SAFETY: opened above, and no entry is in use any more.
    unsafe { CertCloseStore(store, 0) };
    all
}

/// The owner of the PC can limit what a certificate is good for.
fn for_servers(one: *const CERT_CONTEXT) -> bool {
    let mut size = 0;
    // SAFETY: `one` is an entry of an open store. Without a place, only the size is written.
    if unsafe { CertGetEnhancedKeyUsage(one, 0, null_mut(), &mut size) } == 0 {
        return false;
    }
    // The answer has pointers, so its place needs their alignment.
    let mut place = vec![0_usize; (size as usize).div_ceil(size_of::<usize>()).max(size_of::<CTL_USAGE>().div_ceil(size_of::<usize>()))];
    let usage = place.as_mut_ptr().cast::<CTL_USAGE>();
    // SAFETY: the place has the size that Windows has asked for.
    if unsafe { CertGetEnhancedKeyUsage(one, 0, usage, &mut size) } == 0 {
        return false;
    }
    // SAFETY: only asks for the number that the call before has set.
    let error = unsafe { GetLastError() };
    // SAFETY: Windows has filled it.
    let (count, names) = unsafe { ((*usage).cUsageIdentifier as usize, (*usage).rgpszUsageIdentifier) };
    if count == 0 {
        // No limit at all, or good for nothing.
        return error == CRYPT_E_NOT_FOUND as u32;
    }
    (0..count).any(|at| {
        // SAFETY: there are `count` texts, and each ends with a zero, as the constant does.
        unsafe {
            let text = std::ffi::CStr::from_ptr((*names.add(at)).cast());
            text == std::ffi::CStr::from_ptr(szOID_PKIX_KP_SERVER_AUTH.cast())
        }
    })
}

/// The server and the exceptions, if a proxy is switched on in the settings.
pub(super) fn proxy() -> Option<(String, String)> {
    let path = wide(SETTINGS);
    let (name, mut on, mut size) = (wide("ProxyEnable"), 0_u32, 4_u32);
    // SAFETY: both texts end with a zero, and the place has the four bytes that `size` says.
    let done = unsafe { RegGetValueW(HKEY_CURRENT_USER, path.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, null_mut(), (&raw mut on).cast(), &mut size) };
    if done != ERROR_SUCCESS || on != 1 {
        return None;
    }
    Some((text(&path, "ProxyServer")?, text(&path, "ProxyOverride").unwrap_or_default()))
}

fn text(path: &[u16], name: &str) -> Option<String> {
    let name = wide(name);
    let mut place = vec![0_u16; 4096];
    let mut size = u32::try_from(place.len() * 2).ok()?;
    // SAFETY: both texts end with a zero, and the place has the bytes that `size` says.
    let done = unsafe { RegGetValueW(HKEY_CURRENT_USER, path.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, null_mut(), place.as_mut_ptr().cast(), &mut size) };
    let end = place.iter().position(|unit| *unit == 0)?;
    (done == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&place[..end])).filter(|text| !text.is_empty())
}
