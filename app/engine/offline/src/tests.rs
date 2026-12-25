//! With made-up packages and volumes.

use std::io::Cursor;

use crate::hfs::{Content, Files, Kind, LayoutError, Volume};
use crate::made_up::{archive, xar};
use crate::package::{self, Place};
use crate::{payload, Installer};

mod reader;
use reader::Reader;

/// In pieces of `step` bytes, every second one packed.
fn packed(archive: &[u8], step: usize) -> Vec<u8> {
    let mut out = b"pbzx".to_vec();
    out.extend((step as u64).to_be_bytes());
    for (i, piece) in archive.chunks(step).enumerate() {
        let mut data = piece.to_vec();
        if i % 2 == 0 {
            data.clear();
            lzma_rs::xz_compress(&mut Cursor::new(piece), &mut data).unwrap();
        }
        out.extend((piece.len() as u64).to_be_bytes());
        out.extend((data.len() as u64).to_be_bytes());
        out.extend(data);
    }
    out
}

fn app() -> Vec<(&'static str, u32, &'static [u8])> {
    vec![
        (".", 0o40755, b""),
        ("./Applications/Install.app", 0o40755, b""),
        ("./Applications/Install.app/run", 0o100755, b"#!/bin/sh"),
        ("./Applications/Install.app/now", 0o120755, b"run"),
    ]
}

fn entry(name: &str, offset: usize, length: usize, size: usize) -> String {
    format!(
        "<file id=\"1\"><ea id=\"0\"><name>com.apple.note</name><offset>9999</offset></ea><data><length>{length}</length>\
         <offset>{offset}</offset><size>{size}</size><encoding style=\"application/octet-stream\"/></data><name>{name}</name></file>"
    )
}

#[test]
fn both_parts_of_the_package_are_found() {
    let list = format!("<xar><toc>{}{}{}</toc></xar>", entry("Bom", 0, 4, 4), entry("Payload", 4, 6, 6), entry("SharedSupport.dmg", 10, 5, 5));
    let bytes = xar(&list, b"bom.inside.disk");
    let found = package::read(&mut Cursor::new(&bytes)).unwrap();
    let text = |place: Place| &bytes[place.from as usize..(place.from + place.bytes) as usize];
    assert_eq!((text(found.payload), text(found.support.unwrap())), (&b"inside"[..], &b".disk"[..]));
}

#[test]
fn a_part_that_is_packed_or_outside_is_not_used() {
    for (length, size) in [(6, 7), (400, 400)] {
        let bytes = xar(&entry("Payload", 0, length, size), b"inside");
        assert!(package::read(&mut Cursor::new(&bytes)).is_err());
    }
    let alone = package::read(&mut Cursor::new(xar(&entry("Payload", 0, 6, 6), b"inside"))).unwrap();
    assert_eq!(alone.support, None);
}

#[test]
fn a_file_that_is_no_package_is_refused_at_every_length() {
    let whole = xar(&entry("Payload", 0, 6, 6), b"inside");
    for length in 0..whole.len() {
        assert!(package::read(&mut Cursor::new(&whole[..length])).is_err(), "{length}");
    }
    assert!(package::read(&mut Cursor::new(vec![7; 4000])).is_err());
}

#[test]
fn the_app_comes_out_as_it_went_in() {
    for step in [1, 50, 76, 5000] {
        let found = payload::read(&packed(&archive(&app()), step)).unwrap();
        let paths: Vec<_> = found.iter().map(|entry| (entry.path.as_str(), entry.rights)).collect();
        assert_eq!(paths, [("Applications/Install.app", 0o755), ("Applications/Install.app/run", 0o755), ("Applications/Install.app/now", 0o755)]);
        assert_eq!(found[1].kind, payload::Kind::File(b"#!/bin/sh".to_vec()));
        assert_eq!(found[2].kind, payload::Kind::Link("run".into()));
    }
}

#[test]
fn a_damaged_app_is_refused() {
    let whole = packed(&archive(&app()), 5000);
    for length in 0..whole.len() {
        assert!(payload::read(&whole[..length]).is_err(), "{length}");
    }
    let mut changed = whole.clone();
    changed[60] ^= 1;
    assert!(payload::read(&changed).is_err());
    // It can't leave the place where it is unpacked.
    for path in ["../above", "/etc/hosts", "a/../../b"] {
        assert!(payload::read(&packed(&archive(&[(path, 0o100644, b"x")]), 5000)).is_err(), "{path}");
    }
    assert!(payload::read(&packed(&archive(&[("device", 0o60644, b"")]), 5000)).is_err());
}

const SIZE: u64 = 30_000_000;

fn written(files: Files, size: u64, sources: &mut [&mut dyn crate::hfs::Source]) -> Vec<u8> {
    // What was on the drive before must not matter.
    let volume = Volume::plan("Hackbook", files, size, 0).unwrap();
    let mut disk = vec![0xEE; volume.size() as usize];
    let mut bytes = 0;
    volume
        .write(sources, &mut |at: u64, part: &[u8]| {
            assert_eq!((at % 4096, part.len() % 4096), (0, 0));
            disk[at as usize..at as usize + part.len()].copy_from_slice(part);
            bytes += part.len() as u64;
            Ok(())
        })
        .unwrap();
    assert_eq!(bytes, volume.bytes());
    disk
}

fn file(content: &[u8]) -> Kind {
    Kind::File(Content::Bytes(content.to_vec()))
}

#[test]
fn every_file_can_be_read_back() {
    let mut files = Files::default();
    let large: Vec<u8> = (0..9_000_001_u32).map(|n| (n % 251) as u8).collect();
    let mut other = Cursor::new([b"before ".to_vec(), large.clone(), b" after".to_vec()].concat());
    files.add("Install.app/Contents/SharedSupport.dmg", 0o644, Kind::File(Content::Part { source: 0, from: 7, bytes: large.len() as u64 })).unwrap();
    files.add("Install.app", 0o700, Kind::Folder).unwrap();
    files.add("Install.app/link", 0o755, Kind::Link("Contents/SharedSupport.dmg".into())).unwrap();
    files.add("empty", 0o600, file(b"")).unwrap();
    files.add("Zebra", 0o644, file(&[1; 4096])).unwrap();
    files.add("apple", 0o644, file(&[2; 4097])).unwrap();
    let disk = written(files, SIZE, &mut [&mut other]);
    let read = Reader::check(&disk);
    let names: Vec<_> = read.files.keys().map(String::as_str).collect();
    assert_eq!(names, ["Install.app", "Install.app/Contents", "Install.app/Contents/SharedSupport.dmg", "Install.app/link", "Zebra", "apple", "empty"]);
    assert_eq!(read.files["Install.app"], (0o40700, vec![]));
    assert_eq!(read.files["Install.app/link"], (0o120755, b"Contents/SharedSupport.dmg".to_vec()));
    assert_eq!(read.files["Zebra"], (0o100644, vec![1; 4096]));
    assert_eq!(read.files["apple"], (0o100644, vec![2; 4097]));
    assert_eq!(read.files["empty"], (0o100600, vec![]));
    assert!(read.files["Install.app/Contents/SharedSupport.dmg"].1 == large);
}

#[test]
fn many_files_need_a_tree_with_more_levels() {
    for count in [0, 1, 20, 500, 6000] {
        let mut files = Files::default();
        for n in 0..count {
            // Long names, so that a node holds only a few.
            files.add(&format!("Folder {}/{n:0200}", n % 7), 0o644, file(&n.to_string().into_bytes())).unwrap();
        }
        let read = Reader::check(&written(files, 80_000_000, &mut []));
        assert_eq!(read.files.len(), count + count.min(7));
        assert!(count < 6000 || read.height > 2);
    }
}

#[test]
fn the_volume_says_how_large_it_must_be() {
    let files = || {
        let mut files = Files::default();
        (0..300).for_each(|n| files.add(&format!("a folder/a file with the number {n}"), 0o644, file(&[7; 5000])).unwrap());
        files
    };
    let needs = files().needs();
    Reader::check(&written(files(), needs, &mut []));
    assert_eq!(Volume::plan("Hackbook", files(), needs - 4096, 0).err(), Some(LayoutError::TooSmall(needs)));
    // Not a multiple of a block.
    Reader::check(&written(files(), needs + 5000, &mut []));
}

#[test]
fn names_that_the_volume_can_not_hold_are_refused() {
    let mut files = Files::default();
    for path in ["", "a//b", "a/", "/a", "a/../b", "a:b", "naïve", &"x".repeat(256)] {
        assert_eq!(files.add(path, 0o644, file(b"")), Err(LayoutError::Name(path.into())));
    }
    files.add("Folder/File", 0o644, file(b"")).unwrap();
    for path in ["folder/FILE", "Folder/File/below", "folder"] {
        assert!(matches!(files.add(path, 0o644, file(b"")), Err(LayoutError::Twice(_))), "{path}");
    }
    for name in ["", "a/b", "a name that is much too long for it"] {
        assert!(matches!(Volume::plan(name, Files::default(), SIZE, 0), Err(LayoutError::Name(_))));
    }
}

#[test]
fn a_source_that_ends_too_early_is_an_error() {
    let mut files = Files::default();
    files.add("image", 0o644, Kind::File(Content::Part { source: 0, from: 0, bytes: 10 })).unwrap();
    let volume = Volume::plan("Hackbook", files, SIZE, 0).unwrap();
    assert!(volume.write(&mut [&mut Cursor::new(b"short")], &mut |_: u64, _: &[u8]| Ok(())).is_err());
    assert!(volume.write(&mut [], &mut |_: u64, _: &[u8]| Ok(())).is_err());
}

#[test]
fn the_whole_installer_gets_its_image_and_a_script_that_starts_it() {
    let folder = std::env::temp_dir().join(format!("hackbook-offline-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let at = folder.join("InstallAssistant.pkg");
    let image: Vec<u8> = (0..5_000_000_u32).map(|n| (n % 253) as u8).collect();
    let package = crate::made_up::package("Install macOS Sequoia.app", &image);
    std::fs::write(&at, &package).unwrap();

    let installer = Installer::read(&at, 1_798_000_000).unwrap();
    assert_eq!((installer.app(), installer.size() % (1 << 20)), ("Install macOS Sequoia.app", 0));
    let mut disk = vec![0xEE; installer.size() as usize];
    installer
        .write(&mut |at: u64, part: &[u8]| {
            disk[at as usize..at as usize + part.len()].copy_from_slice(part);
            Ok(())
        })
        .unwrap();
    let files = Reader::check(&disk).files;
    // The whole package with Apple's signature. With the image alone, macOS says that the installer is damaged.
    let support = &files["Install macOS Sequoia.app/Contents/SharedSupport/SharedSupport.dmg"].1;
    assert!(*support == package);
    // It opens as an image too: its end tells where the image begins.
    let end = &support[support.len() - 512..];
    let begins = u64::from_be_bytes(end[24..32].try_into().unwrap()) as usize;
    assert!(end.starts_with(b"koly") && support[begins..].starts_with(&image));
    assert_eq!(files["go"].0, 0o100755);

    // The script finds the app beside it, from any folder.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for name in ["go", "Install macOS Sequoia.app/Contents/MacOS/InstallAssistant_springboard"] {
            let to = folder.join("volume").join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(&to, &files[name].1).unwrap();
            std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let run = |name: &str| String::from_utf8(std::process::Command::new("sh").arg(folder.join("volume").join(name)).output().unwrap().stdout).unwrap();
        assert!(run("go").ends_with("started\n"));
        std::fs::remove_dir_all(folder.join("volume/Install macOS Sequoia.app")).unwrap();
        assert!(run("go").contains("not on this stick"));
    }

    assert!(installer.is_there());
    // One that macOS could not open is not put on a stick.
    for wrong in [package.len() - 512, package.len() - 488 + 7] {
        let mut other = package.clone();
        other[wrong] ^= 1;
        std::fs::write(&at, other).unwrap();
        assert!(Installer::read(&at, 0).is_err());
    }
    std::fs::write(&at, b"shorter").unwrap();
    assert!(!installer.is_there() && Installer::read(&at, 0).is_err());
    std::fs::remove_dir_all(&folder).unwrap();
}

/// With a real package: `HACKBOOK_PACKAGE=…/InstallAssistant.pkg cargo test -p hackbook-offline -- --ignored`
#[test]
#[ignore = "needs a package from Apple"]
fn a_real_package_is_read() {
    let at = std::path::PathBuf::from(std::env::var_os("HACKBOOK_PACKAGE").unwrap());
    let installer = Installer::read(&at, 1_798_000_000).unwrap();
    let package = std::fs::metadata(&at).unwrap().len();
    assert!(installer.bytes() > package && installer.size() > package);
    println!("{installer:?}");
}
