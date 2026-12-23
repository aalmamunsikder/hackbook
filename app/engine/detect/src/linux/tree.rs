//! Reads small text files below one folder and never leaves it.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The folder that stands for `/`. All paths are relative to it, without a leading slash.
pub(crate) struct Tree {
    root: PathBuf,
}

impl Tree {
    pub fn new(root: &Path) -> Self {
        Tree { root: root.to_owned() }
    }

    /// Follows every link in `path`, as if `root` were the whole file system. `None`
    /// if something on the way is missing.
    pub fn real(&self, path: &str) -> Option<String> {
        let mut todo: Vec<String> = path.split('/').rev().map(str::to_owned).collect();
        let mut done: Vec<String> = Vec::new();
        let mut links = 0;
        while let Some(step) = todo.pop() {
            match step.as_str() {
                "" | "." => continue,
                ".." => {
                    done.pop();
                    continue;
                }
                _ => done.push(step),
            }
            let here = self.root.join(done.join("/"));
            if fs::symlink_metadata(&here).ok()?.file_type().is_symlink() {
                links += 1;
                if links > 40 {
                    return None;
                }
                let target = fs::read_link(&here).ok()?;
                let target = target.to_str()?;
                done.pop();
                if target.starts_with('/') {
                    done.clear();
                }
                todo.extend(target.split('/').rev().map(str::to_owned));
            }
        }
        Some(done.join("/"))
    }

    pub fn exists(&self, path: &str) -> bool {
        self.real(path).is_some()
    }

    /// At most `limit` bytes of a normal file. `None` for anything that cannot be read,
    /// also for pipes and devices, which could block or have side effects.
    pub fn bytes(&self, path: &str, limit: u64) -> Option<Vec<u8>> {
        let real = self.root.join(self.real(path)?);
        if !fs::metadata(&real).ok()?.is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        File::open(&real).ok()?.take(limit).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }

    /// A long text. Bytes that are not UTF-8 are replaced.
    pub fn long_text(&self, path: &str) -> Option<String> {
        self.bytes(path, 4 << 20).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The value of a sysfs file, without the line end. `None` if it is empty.
    pub fn text(&self, path: &str) -> Option<String> {
        let bytes = self.bytes(path, 64 << 10)?;
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// `0x8086`, or the same without `0x`.
    pub fn hex(&self, path: &str) -> Option<u32> {
        parse_hex(&self.text(path)?)
    }

    pub fn number(&self, path: &str) -> Option<u64> {
        self.text(path)?.parse().ok()
    }

    /// The names in a folder, sorted so that `port2` comes before `port10`. Empty if the
    /// folder is missing.
    pub fn list(&self, path: &str) -> Vec<String> {
        let entries = self.real(path).and_then(|real| fs::read_dir(self.root.join(real)).ok());
        let names = entries.into_iter().flatten().take(20_000);
        let mut names: Vec<String> = names.filter_map(|entry| entry.ok()?.file_name().into_string().ok()).collect();
        names.sort_by_cached_key(|name| natural(name));
        names
    }

    /// Chosen lines of a record in the database of udev, which everybody may read. The
    /// record also holds serial numbers, so the caller has to name what it wants.
    pub fn udev<const N: usize>(&self, record: &str, wanted: [&str; N]) -> [Option<String>; N] {
        let text = self.long_text(&format!("run/udev/data/{record}")).unwrap_or_default();
        wanted.map(|key| {
            let value = |line: &str| line.strip_prefix("E:")?.strip_prefix(key)?.strip_prefix('=').map(str::to_owned);
            text.lines().find_map(value).filter(|value| !value.trim().is_empty())
        })
    }
}

pub(crate) fn parse_hex(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches("0x");
    (digits.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

/// Sorts numbers inside names by their value: every group of digits is filled up with zeros.
pub(crate) fn natural(name: &str) -> String {
    let mut key = String::new();
    let mut digits = String::new();
    for c in name.chars().chain(['\0']) {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            if !digits.is_empty() {
                key.push_str(&format!("{digits:0>20}"));
                digits.clear();
            }
            key.push(c);
        }
    }
    key
}
