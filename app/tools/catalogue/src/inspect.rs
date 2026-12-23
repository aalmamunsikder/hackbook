//! Looks into the unpacked kexts.

use std::fs;
use std::path::Path;

use hackbook_fetch::{hash_folder, Cancel, KextInfo};
use hackbook_kexts::plist::Plist;
use hackbook_kexts::BundleMeta;
use hackbook_types::{ComponentId, RelPath};

use crate::limits::lowest_kernel;
use crate::sources::TakeFile;
use crate::{Naming, Stop};

const PLIST: &str = "Contents/Info.plist";

/// Every kext below `folder`, nested plug-ins included. `remarks` gets what a person should
/// look at.
pub fn kexts(id: &ComponentId, folder: &Path, take: &[TakeFile], remarks: &mut Vec<String>) -> Result<Vec<KextInfo>, Stop> {
    let files = hash_folder(folder, &Cancel::new()).named(id)?;
    let mut found = Vec::new();
    for entry in files.entries() {
        let Some(place) = entry.path.as_str().strip_suffix(PLIST).and_then(|path| path.strip_suffix('/')) else { continue };
        if !place.ends_with(".kext") {
            continue;
        }
        let path: RelPath = place.parse().named(place)?;
        let bytes = fs::read(folder.join(entry.path.as_str())).named(place)?;
        let has_file = |file: &RelPath| file.under(place).is_ok_and(|file| files.get(&file).is_some());
        // The same reader as in the app, because the app compares the result with its own.
        let meta = BundleMeta::read(id.clone(), path, PLIST.parse().named(PLIST)?, &bytes, has_file).named(place)?;
        let info = Plist::read(&bytes).named(place)?;
        match &meta.executable {
            Some(program) => {
                let program = fs::read(folder.join(place).join(program.as_str())).named(place)?;
                if !has_x86_64(&program) {
                    return Err(Stop(format!("{place}: the program has no code for these PCs")));
                }
            }
            None => {
                if let Some(name) = info.get("CFBundleExecutable").and_then(Plist::text) {
                    remarks.push(format!("{place}: names the program {name}, but it is not there"));
                }
            }
        }
        if meta.version.is_empty() {
            return Err(Stop(format!("{place}: no CFBundleVersion")));
        }
        found.push(KextInfo {
            path: meta.path,
            identifier: meta.identifier,
            bundle_version: meta.version,
            executable: meta.executable,
            lowest_kernel: lowest_kernel(&info, &meta.libraries).named(place)?,
            libraries: meta.libraries,
            pci_matches: meta.pci.iter().map(ToString::to_string).collect(),
        });
    }
    for file in take.iter().filter(|file| file.is_kext()) {
        let kext = found.iter().find(|kext| kext.path == file.output);
        let kext = kext.named(format!("{}: no Info.plist", file.output))?;
        if file.identifier.as_ref().is_some_and(|expected| *expected != kext.identifier) {
            return Err(Stop(format!("{}: the identifier is {}", file.output, kext.identifier)));
        }
    }
    Ok(found)
}

/// The kext of an `Info.plist` that is downloaded alone. Any other file has none.
pub fn lone(id: &ComponentId, output: &RelPath, file: &Path) -> Result<Vec<KextInfo>, Stop> {
    let Some(place) = output.as_str().strip_suffix(PLIST).and_then(|path| path.strip_suffix('/')) else { return Ok(Vec::new()) };
    let bytes = fs::read(file).named(place)?;
    let meta = BundleMeta::read(id.clone(), place.parse().named(place)?, PLIST.parse().named(PLIST)?, &bytes, |_: &RelPath| false).named(place)?;
    let info = Plist::read(&bytes).named(place)?;
    if meta.version.is_empty() || info.get("CFBundleExecutable").and_then(Plist::text).is_some_and(|name| !name.is_empty()) {
        return Err(Stop(format!("{place}: no CFBundleVersion, or a program that is not there")));
    }
    Ok(vec![KextInfo {
        path: meta.path,
        identifier: meta.identifier,
        bundle_version: meta.version,
        executable: None,
        lowest_kernel: lowest_kernel(&info, &meta.libraries).named(place)?,
        libraries: meta.libraries,
        pci_matches: Vec::new(),
    }])
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at.checked_add(4)?)?.try_into().ok().map(u32::from_be_bytes)
}

/// A Mach-O file for x86_64, or a universal file with such a part.
fn has_x86_64(program: &[u8]) -> bool {
    const X86_64: u32 = 0x0100_0007;
    match number(program, 0) {
        // The rest of a plain file is in the other byte order.
        Some(0xcffa_edfe) => number(program, 4).map(u32::swap_bytes) == Some(X86_64),
        Some(0xcafe_babe) => {
            let parts = number(program, 4).and_then(|n| usize::try_from(n).ok()).unwrap_or(0).min(16);
            (0..parts).any(|part| number(program, 8 + part * 20) == Some(X86_64))
        }
        _ => false,
    }
}

/// Every library that is not from Apple must be a kext of the catalogue, and new enough.
/// Each list has the kexts of one download. One that brings its own library uses that one.
/// Otherwise we don't know which download the build takes, so each must be new enough.
pub fn check_libraries(downloads: &[&[KextInfo]]) -> Result<(), Stop> {
    for own in downloads {
        for kext in *own {
            for (library, lowest) in kext.libraries.iter().filter(|(name, _)| !name.starts_with("com.apple.")) {
                let named = |other: &&KextInfo| other.identifier.eq_ignore_ascii_case(library);
                let mut found: Vec<_> = own.iter().filter(named).collect();
                if found.is_empty() {
                    found = downloads.iter().flat_map(|own| own.iter()).filter(named).collect();
                }
                if found.is_empty() {
                    return Err(Stop(format!("{}: {library} is not in the catalogue", kext.path)));
                }
                if let Some(old) = found.iter().find(|other| parts(&other.bundle_version) < parts(lowest)) {
                    let version = &old.bundle_version;
                    return Err(Stop(format!("{}: needs {library} {lowest}, and we have {version}", kext.path)));
                }
            }
        }
    }
    Ok(())
}

/// `1.10.2` is newer than `1.9`, and `1` is the same as `1.0`.
pub fn parts(version: &str) -> Vec<u64> {
    let digits = |part: &str| part.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
    let mut parts: Vec<u64> = version.split('.').map(digits).collect();
    while parts.last() == Some(&0) {
        parts.pop();
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_for_these_pcs() {
        let plain = [0xcf, 0xfa, 0xed, 0xfe, 7, 0, 0, 1, 3];
        assert!(has_x86_64(&plain));
        let arm = [0xcf, 0xfa, 0xed, 0xfe, 12, 0, 0, 1];
        assert!(!has_x86_64(&arm));
        let mut fat = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 2];
        for kind in [[1, 0, 0, 12], [1, 0, 0, 7]] {
            fat.extend(kind);
            fat.extend([0; 16]);
        }
        assert!(has_x86_64(&fat));
        assert!(!has_x86_64(&fat[..28]));
        assert!(!has_x86_64(b""));
    }

    #[test]
    fn versions_are_numbers() {
        assert!(parts("1.10") > parts("1.9.9"));
        assert!(parts("1.2.0d1") > parts("1.1"));
        assert_eq!(parts("1.0.0b1"), parts("1.0.0"));
        assert_eq!(parts("1"), parts("1.0"));
        assert!(parts("1") < parts("1.0.1"));
    }

    fn kext(name: &str, version: &str, needs: &str) -> KextInfo {
        KextInfo {
            path: format!("{name}.kext").parse().unwrap(),
            identifier: format!("org.example.{name}"),
            bundle_version: version.into(),
            executable: None,
            libraries: (!needs.is_empty()).then(|| ("org.example.Bus".into(), needs.into())).into_iter().collect(),
            lowest_kernel: None,
            pci_matches: vec![],
        }
    }

    #[test]
    fn two_downloads_with_the_same_library() {
        let old = vec![kext("Bus", "2.2", "")];
        // It brings the new one itself, so the old one of the other download doesn't matter.
        let own = vec![kext("Touch", "1", "3.0"), kext("Bus", "3.0", "")];
        check_libraries(&[&own[..], &old]).unwrap();
        check_libraries(&[&old[..], &own]).unwrap();
        // This one could get either.
        let other = vec![kext("Other", "1", "3.0")];
        for all in [[&own[..], &old, &other], [&old[..], &own, &other]] {
            assert!(check_libraries(&all).unwrap_err().to_string().contains("Other.kext: needs org.example.Bus 3.0"));
        }
    }
}
