//! The small pieces of a real build that touch this computer. Linux first. On other systems
//! everything compiles, and what is missing says so ("not yet").
//!
//! | Piece | Entry point |
//! |---|---|
//! | Folders of the app | [`Folders`] |
//! | Hardware tables, with administrator rights | [`run_helper_if_asked`], [`AdminTables`] |
//! | OpenCore's own check program | [`SettingsChecker`] |
//! | Serial numbers: random source and store | [`IdentityStore`], [`PcKey`] |
//! | What the last files for a PC and a macOS used | [`IdentityStore::tries`] |
//! | The last finished files after a restart | [`IdentityStore::last_files`] |
//! | Whether the files for one macOS are still there | [`IdentityStore::last_files_of`] |
//! | Whether a stick was left half finished | [`StickNote`] |
//! | A restart into the BIOS, and the way back | [`firmware`] |
//! | What the running macOS says about itself | [`mac::look`] |
//! | English words for the errors | [`texts`] |
//!
//! No error, debug text or log of this crate holds a path, a serial number or the output of
//! another program. The real `ocvalidate` of OpenCore 1.0.8 ran on Linux.
//! **Nothing here was tested with a real password window.**
//!
//! # Hardware tables
//!
//! Only the administrator can read `/sys/firmware/acpi/tables`, and the window must never run
//! as administrator. So the app starts itself a second time through `pkexec`, with one fixed
//! argument. That copy reads the tables, writes them to its output and ends. It opens no
//! window, writes no file, takes no path and looks at no environment variable.
//!
//! ```no_run
//! // The first lines of `main`, before any window library is touched:
//! if hackbook_host::run_helper_if_asked() {
//!     return;
//! }
//! if hackbook_host::is_administrator() {
//!     eprintln!("Please start Hackbook without administrator rights.");
//!     return;
//! }
//! ```
//!
//! Windows hands over most tables without administrator rights, so there is no helper and no
//! password. It may keep some for itself. Then the reading ends with
//! [`AdminError::Incomplete`], because files made from a part could be wrong. On Windows it
//! ran only in a virtual machine: see `engine/detect/WINDOWS.md`.
//!
//! # Security
//!
//! `pkexec` gives administrator rights to a *file*. If that file or a folder above it can be
//! changed without a password, any program of this user can swap it, wait until the person
//! types the password for us, and own the computer. That is so in a build folder, in a home
//! folder and for an AppImage. We can't repair this from inside the program, because a swapped
//! program would not ask. [`AdminTables::is_protected`] tells the app about it, before the
//! password window opens. An installed package must therefore
//!
//! 1. put the program at a fixed path such as `/usr/bin/hackbook`, where it and every folder
//!    above it belong to root and nobody else can write;
//! 2. install `polkit/dev.hackbook.read-tables.policy`. It ties a plain sentence to exactly this
//!    path and this argument. Without it the window shows only a path and speaks of a "super
//!    user". Keep `auth_admin` (never `yes`, and not `auth_admin_keep`, so that every reading
//!    is one that the person allowed), and never add `allow_gui`;
//! 3. never install the program as setuid, and never offer to start all of it with `pkexec` or
//!    `sudo`.
//!
//! What remains: the system loads the window libraries of the program before `main` runs, also
//! for the helper. They come from root-owned folders, and `pkexec` cleans the environment. A
//! package that wants less can install a separate small program whose `main` only calls
//! [`run_helper_if_asked`], and give its path to [`AdminTables::with_programs`].
//!
//! Root usually can't read a mounted AppImage, so there the start probably fails with
//! [`AdminError::CouldNotStart`]. The person can still pick a folder with a copy of the tables.
//!
//! # From the folders to a finished build
//!
//! ```no_run
//! # use std::error::Error;
//! # use hackbook_build::RealHost;
//! # use hackbook_fetch::{Cache, Catalogue, Fetcher, SystemClock, UnknownSpace, UreqHttp};
//! # use hackbook_prepare::{build, fetch_for_plan, plan, select, Extras, Papers, PlanInput, Run, Selection, Workshop};
//! # use hackbook_types::BuildProfile;
//! use hackbook_host::{AdminTables, Folders, IdentityStore, PcKey, SettingsChecker};
//!
//! # fn whole(selection: Selection<'_>, catalogue: &Catalogue, papers: &Papers, run: &Run) -> Result<(), Box<dyn Error>> {
//! let folders = Folders::of_this_user()?;
//! let cache = Cache::open(&folders.downloads)?;
//! let http = UreqHttp::new("0.1.0".parse()?);
//! let clock = SystemClock::default();
//! let fetcher = Fetcher { catalogue, cache: &cache, http: &http, clock: &clock, space: &UnknownSpace };
//!
//! let selected = select(&selection, run)?;
//! let store = IdentityStore::open(&folders.identities)?;
//! let pc = PcKey::of(selection.profile)?;
//! // No network ports: the ROM value is random, and nothing of this PC is in the files.
//! let identity = store.load_or_create(&pc, &selected.mac.model, &[])?;
//!
//! // Ask once and keep the answer: it is `AcpiTables` as well, so later plans need no password.
//! let stop = run.stopper();
//! let tables = AdminTables::of_this_app()?.ask(&|| stop.is_stopped())?;
//!
//! fetch_for_plan(&selected.resolved, &fetcher, run)?;
//! let input = PlanInput {
//!     selection,
//!     identity: &identity,
//!     tables: &tables,
//!     direct_start_confirmed: false,
//!     // Only true after the person has said yes to exactly this question.
//!     untested_accepted: false,
//!     files: &fetcher,
//!     extras: &Extras::default(),
//!     build: BuildProfile::Install,
//!     papers,
//! };
//! let prepared = plan(&input, run)?;
//! let workshop = Workshop {
//!     fetcher: &fetcher,
//!     host: &RealHost,
//!     folder: &folders.builds,
//!     validator: &|opencore| Box::new(SettingsChecker::new(opencore, &folders.temporary)),
//!     app_version: "0.1.0",
//! };
//! // On an error, `kept` can hold a build for `finish_kept`.
//! let result = build(&prepared, &workshop, run).map_err(|stopped| stopped.error)?;
//! # let _ = result;
//! # Ok(())
//! # }
//! ```

mod admin;
mod checker;
pub mod firmware;
#[cfg(any(windows, hackbook_check_windows))]
mod firmware_windows;
mod folders;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod frames;
mod helper;
mod identity;
pub mod mac;
#[cfg(any(target_os = "linux", target_os = "macos", windows, hackbook_check_windows))]
mod program;
mod stick_note;
pub mod texts;
mod tries;
#[cfg_attr(not(windows), allow(dead_code))]
mod windows;

#[cfg(all(test, target_os = "linux"))]
mod tests;

pub use admin::{AdminError, AdminTables};
pub use checker::{SettingsChecker, CAN_CHECK, Opinion};
#[cfg(any(windows, hackbook_check_windows))]
pub use firmware_windows::ThisWindows;
pub use folders::{real_place, Folders, FoldersError};
pub use helper::{is_administrator, run_helper_if_asked, HELPER_ARGUMENT};
pub use identity::{fresh_random, IdentityStore, PcKey, StoreError};
pub use stick_note::StickNote;
pub use tries::{drive_mark, drive_with, LastFiles};
#[cfg(any(windows, hackbook_check_windows))]
pub use windows::own_setting;

/// Fresh bytes from the random source of the operating system. Never anything else.
fn random<const N: usize>() -> Result<[u8; N], getrandom::Error> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes)?;
    Ok(bytes)
}

/// A name for a file that nobody can guess.
fn random_name() -> Result<String, getrandom::Error> {
    Ok(random::<8>()?.iter().map(|byte| format!("{byte:02x}")).collect())
}
