//! Everything here is made up: tables, programs, PCs and numbers.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

mod admin;
mod checker;
mod folders;
mod frames;
mod identity;
mod stick_note;
mod texts;
mod tries;
mod windows;

/// Removed at the end of a test.
struct TestFolder(PathBuf);

impl TestFolder {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("hackbook-host-{}", crate::random_name().unwrap()));
        fs::create_dir(&folder).unwrap();
        TestFolder(folder)
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> =
        fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

/// Linux refuses to start a program that any thread still has open for writing, so tests that
/// write programs run one after the other.
fn programs() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn script(path: &Path, lines: &str) {
    fs::write(path, format!("#!/bin/sh\n{lines}\n")).unwrap();
    fs::set_permissions(path, Permissions::from_mode(0o700)).unwrap();
}
