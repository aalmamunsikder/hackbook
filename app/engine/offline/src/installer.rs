//! Everything together: from the package to the volume for the stick.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::hfs::{Content, Files, Kind, Sink, Volume};
use crate::{package, payload, Unreadable};

/// The name of the volume. It is part of the line that the person types, so it is short and has no spaces.
pub const NAME: &str = "Hackbook";
/// The file that starts the installer: `/Volumes/Hackbook/go`
pub const START: &str = "go";
const MIB: u64 = 1024 * 1024;
/// Real ones have 20 to 60 MB.
const MAX_PAYLOAD: u64 = 1024 * MIB;

/// Opens the window of the installer, so that the person picks the drive there. Only what every recovery system has.
const SCRIPT: &str = r#"#!/bin/sh
# Made by Hackbook. Starts the macOS installer that lies beside this file.
for app in "${0%/*}/Install macOS "*.app; do
  if [ -x "$app/Contents/MacOS/InstallAssistant_springboard" ]; then
    echo "Starting the macOS installer. This can take a minute."
    exec "$app/Contents/MacOS/InstallAssistant_springboard"
  fi
done
echo "The macOS installer is not on this stick. Make the stick again with Hackbook."
exit 1
"#;

/// The volume with the whole installer. Nothing of it is in memory except the small files.
pub struct Installer {
    volume: Volume,
    package: PathBuf,
    bytes_of_package: u64,
    app: String,
}

/// Without the path, because it holds the name of the user.
impl std::fmt::Debug for Installer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Installer({}, {} bytes)", self.app, self.volume.size())
    }
}

impl Installer {
    /// Reads the small parts of `InstallAssistant.pkg` and plans the volume. `now` counts the seconds from 1970.
    pub fn read(package: &Path, now: u64) -> Result<Installer, Unreadable> {
        let bad = Unreadable;
        let mut file = File::open(package).map_err(|_| bad("it can't be opened"))?;
        let bytes_of_package = file.metadata().map_err(|_| bad("its length"))?.len();
        let found = package::read(&mut file)?;
        let support = found.support.ok_or(bad("it has no system image"))?;
        if found.payload.bytes > MAX_PAYLOAD {
            return Err(bad("its installer app is too large"));
        }
        let mut packed = Vec::new();
        file.seek(SeekFrom::Start(found.payload.from)).map_err(|_| bad("its installer app"))?;
        (&mut file).take(found.payload.bytes).read_to_end(&mut packed).map_err(|_| bad("its installer app"))?;

        let mut files = Files::default();
        let mut app = None;
        let not_ours = |_| bad("a file in its installer app has a name that we can't use");
        for entry in payload::read(&packed)? {
            let Some(path) = entry.path.strip_prefix("Applications/") else { continue };
            if app.is_none() {
                app = path.split('/').next().filter(|name| name.starts_with("Install macOS ") && name.ends_with(".app")).map(str::to_owned);
            }
            let kind = match entry.kind {
                payload::Kind::Folder => Kind::Folder,
                payload::Kind::File(bytes) => Kind::File(Content::Bytes(bytes)),
                payload::Kind::Link(to) => Kind::Link(to),
            };
            files.add(path, entry.rights, kind).map_err(not_ours)?;
        }
        let app = app.ok_or(bad("it has no installer app"))?;
        // The whole package under this name, not only the image in it. Apple's own package puts it there like that
        // (`link_shared_support.bash`): the installer checks Apple's signature on the package before it uses the image,
        // and says "the installer is damaged" without it. The end of the package tells where the image begins.
        if !package::is_image_too(&mut file, support).map_err(|_| bad("its end"))? {
            return Err(bad("its system image can't be opened from the package"));
        }
        let image = Content::Part { source: 0, from: 0, bytes: bytes_of_package };
        files.add(&format!("{app}/Contents/SharedSupport/SharedSupport.dmg"), 0o644, Kind::File(image)).map_err(not_ours)?;
        files.add(START, 0o755, Kind::File(Content::Bytes(SCRIPT.into()))).map_err(not_ours)?;
        let size = files.needs().div_ceil(MIB) * MIB;
        let volume = Volume::plan(NAME, files, size, now).map_err(|_| bad("it does not fit on a volume"))?;
        Ok(Installer { volume, package: package.to_owned(), bytes_of_package, app })
    }

    /// `Install macOS Sequoia.app`
    pub fn app(&self) -> &str {
        &self.app
    }

    /// The size of the volume, in whole MiB.
    pub fn size(&self) -> u64 {
        self.volume.size()
    }

    /// So much is written.
    pub fn bytes(&self) -> u64 {
        self.volume.bytes()
    }

    /// The package is still there and has the same length.
    pub fn is_there(&self) -> bool {
        fs::symlink_metadata(&self.package).is_ok_and(|meta| meta.is_file() && meta.len() == self.bytes_of_package)
    }

    /// Hands over the volume from front to back. The same bytes every time, so it can also compare.
    pub fn write(&self, to: &mut dyn Sink) -> io::Result<()> {
        self.volume.write(&mut [&mut File::open(&self.package)?], to)
    }
}

/// A package with next to nothing in it, for tests.
#[cfg(any(test, debug_assertions))]
pub mod made_up {
    use std::io::Write;

    /// `name` is `Install macOS Sequoia.app`. As in a real one, 1024 more bytes tell where the image begins in the package.
    pub fn package(name: &str, image: &[u8]) -> Vec<u8> {
        let app = format!("./Applications/{name}");
        let program = format!("{app}/Contents/MacOS/InstallAssistant_springboard");
        let payload = packed(&archive(&[(".", 0o40755, b""), (&app, 0o40755, b""), (&program, 0o100755, b"#!/bin/sh\necho started\n")]));
        let entry = |name: &str, from: usize, bytes: usize| {
            format!("<file id=\"1\"><data><length>{bytes}</length><offset>{from}</offset><size>{bytes}</size></data><name>{name}</name></file>")
        };
        let list = entry("Payload", 0, payload.len()) + &entry("SharedSupport.dmg", payload.len(), image.len());
        let mut whole = xar(&format!("<xar><toc>{list}</toc></xar>"), &[&payload, image].concat());
        let begins = (whole.len() - image.len()) as u64;
        let mut end = [0; 512];
        for (at, part) in [(0, &b"koly"[..]), (24, &begins.to_be_bytes()), (32, &(image.len() as u64).to_be_bytes())] {
            end.iter_mut().skip(at).zip(part).for_each(|(to, from)| *to = *from);
        }
        whole.extend([0; 512]);
        whole.extend(end);
        whole
    }

    pub fn archive(files: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (path, mode, content) in files.iter().chain(&[("TRAILER!!!", 0, &b""[..])]) {
            let (name, size) = (path.len() + 1, content.len());
            let head = format!("070707{:06o}{:06o}{mode:06o}{:06o}{:06o}{:06o}{:06o}{:011o}{name:06o}{size:011o}", 0, 0, 0, 0, 1, 0, 0);
            out.extend_from_slice(head.as_bytes());
            out.extend_from_slice(path.as_bytes());
            out.push(0);
            out.extend_from_slice(content);
        }
        out
    }

    /// In one piece that is not packed.
    fn packed(archive: &[u8]) -> Vec<u8> {
        let length = (archive.len() as u64).to_be_bytes();
        [b"pbzx", &length[..], &length, &length, archive].concat()
    }

    pub fn xar(list: &str, heap: &[u8]) -> Vec<u8> {
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = packed.write_all(list.as_bytes());
        let packed = packed.finish().unwrap_or_default();
        let mut out = b"xar!\x00\x1c\x00\x01".to_vec();
        out.extend((packed.len() as u64).to_be_bytes());
        out.extend((list.len() as u64).to_be_bytes());
        out.extend([0, 0, 0, 1]);
        out.extend(packed);
        out.extend(heap);
        out
    }
}
