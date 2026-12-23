//! Where the serial numbers come from and where they stay (03, section 3.9). One file for
//! each PC and Mac model, in a folder that only this user can open.
//!
//! A second build must find the same numbers, or the PC looks like another computer to
//! macOS and Apple. So a damaged file is an error, and never a reason to make new numbers.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use hackbook_build::{Host, Kind, RealHost};
use hackbook_smbios::identity::{IdentityError, MacIdentity, NetworkPort, RomSource, GENERATOR_VERSION, RANDOM_LEN};
use hackbook_types::{HardwareProfile, MacModelId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::folders::private_folder;

const FORMAT: u32 = 1;
const FILE_MAX: u64 = 64 << 10;
const ENDING: &str = ".json";
pub(crate) const UNFINISHED: &str = ".new-";

/// Never contains a value, a path or a text of the file.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// Without names, two PCs would get the same numbers.
    #[error("the PC has no name to recognise it by")]
    UnknownPc,
    /// There is no other source: numbers made from the time or the PC could be guessed.
    #[error("the random source of the system does not work")]
    NoRandomSource,
    /// Tell the user. Only they may decide on [`IdentityStore::make_new`].
    #[error("the saved identity is damaged")]
    Damaged,
    #[error("the saved identity is from a newer version of this app")]
    FromNewerApp,
    #[error("no identity could be made")]
    NotMade(#[source] IdentityError),
    /// Stop: a build whose numbers are lost can't be repeated.
    #[error("the identity could not be saved or read: {0}")]
    Disk(ErrorKind),
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        StoreError::Disk(error.kind())
    }
}

/// Fresh bytes for `MacIdentity::create`, from the operating system. An error means stop.
pub fn fresh_random() -> Result<[u8; RANDOM_LEN], StoreError> {
    crate::random().map_err(|_| StoreError::NoRandomSource)
}

/// Recognises a PC by the names of its board, which stay when the BIOS, a card or a drive
/// changes. Two PCs of exactly the same kind look the same. That only matters if both are
/// prepared on one computer: then use [`IdentityStore::make_new`] for the second.
#[derive(Clone, PartialEq, Eq)]
pub struct PcKey(pub(crate) String);

impl fmt::Debug for PcKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PcKey([hidden])")
    }
}

impl PcKey {
    pub fn of(profile: &HardwareProfile) -> Result<PcKey, StoreError> {
        let board = &profile.board;
        let plain = |name: &str| name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        let name = |name: &Option<String>| name.as_deref().map(plain).unwrap_or_default();
        let (system, own) = (name(&board.system_model), name(&board.board_model));
        let mut processor = String::new();
        if system.is_empty() && own.is_empty() {
            // Some makers fill in no names. The processor is the next best thing.
            processor = plain(&profile.cpu.display_name);
            if processor.is_empty() {
                return Err(StoreError::UnknownPc);
            }
        }
        let all = [name(&board.system_manufacturer), system, name(&board.board_manufacturer), own, processor];
        // 128 bits are enough, and keep the file name short.
        Ok(PcKey(hash(&all).chars().take(32).collect()))
    }
}

/// Each part goes in with its length, so that two different lists never look the same.
fn hash(parts: &[String]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.len().to_string());
        hasher.update(":");
        hasher.update(part);
    }
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The file. No `Debug`, on purpose.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Saved {
    format: u32,
    generator: u16,
    pc: String,
    model: String,
    serial: String,
    board_serial: String,
    uuid: String,
    rom: [u8; 6],
    rom_is_from_this_pc: bool,
    /// Of everything above. A changed digit in the UUID would look fine without it.
    check: String,
}

/// Only to tell a newer file from a damaged one.
#[derive(Deserialize)]
struct Format {
    format: u32,
}

impl Saved {
    fn new(pc: &PcKey, identity: &MacIdentity) -> Self {
        let mut saved = Saved {
            format: FORMAT,
            generator: GENERATOR_VERSION,
            pc: pc.0.clone(),
            model: identity.model().to_string(),
            serial: identity.serial().to_owned(),
            board_serial: identity.board_serial().to_owned(),
            uuid: identity.uuid().to_owned(),
            rom: identity.rom(),
            rom_is_from_this_pc: identity.rom_source() == RomSource::ThisPc,
            check: String::new(),
        };
        saved.check = saved.expected_check();
        saved
    }

    fn expected_check(&self) -> String {
        hash(&[
            self.format.to_string(),
            self.generator.to_string(),
            self.pc.clone(),
            self.model.clone(),
            self.serial.clone(),
            self.board_serial.clone(),
            self.uuid.clone(),
            format!("{:?}", self.rom),
            self.rom_is_from_this_pc.to_string(),
        ])
    }

    /// The messages of `serde_json` can quote the file, so they end here.
    fn read(bytes: &[u8]) -> Result<Saved, StoreError> {
        let Format { format } = serde_json::from_slice(bytes).map_err(|_| StoreError::Damaged)?;
        if format > FORMAT {
            return Err(StoreError::FromNewerApp);
        }
        let saved: Saved = serde_json::from_slice(bytes).map_err(|_| StoreError::Damaged)?;
        if saved.check == saved.expected_check() { Ok(saved) } else { Err(StoreError::Damaged) }
    }

    fn identity(self) -> Result<MacIdentity, StoreError> {
        let model = self.model.parse().map_err(|_| StoreError::Damaged)?;
        let source = if self.rom_is_from_this_pc { RomSource::ThisPc } else { RomSource::Random };
        MacIdentity::restore(model, self.serial, self.board_serial, self.uuid, self.rom, source)
            .map_err(|_| StoreError::Damaged)
    }
}

/// The folder with all identities of this user.
pub struct IdentityStore {
    pub(crate) folder: PathBuf,
}

impl fmt::Debug for IdentityStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("IdentityStore")
    }
}

impl IdentityStore {
    /// Makes the folder if needed, and closes it to other users.
    pub fn open(folder: &Path) -> Result<Self, StoreError> {
        Ok(IdentityStore { folder: private_folder(folder)? })
    }

    /// The saved identity, or a new one that is safely on the drive before this returns.
    /// Leave `ports` empty if the network address of the PC should not be in the files.
    pub fn load_or_create(
        &self,
        pc: &PcKey,
        model: &MacModelId,
        ports: &[NetworkPort],
    ) -> Result<MacIdentity, StoreError> {
        let _lock = self.lock()?;
        match self.load(pc, model)? {
            Some(identity) => Ok(identity),
            None => self.create(pc, model, ports),
        }
    }

    /// Only when the user has agreed: the saved identity is damaged, or Apple's page knows its
    /// serial number. The old file stays in the folder under another name.
    pub fn make_new(&self, pc: &PcKey, model: &MacModelId, ports: &[NetworkPort]) -> Result<MacIdentity, StoreError> {
        let _lock = self.lock()?;
        let file = self.file(pc, model);
        if RealHost.kind(&file)?.is_some() {
            let name = crate::random_name().map_err(|_| StoreError::NoRandomSource)?;
            RealHost.rename_new(&file, &file.with_extension(format!("old-{name}")))?;
        }
        self.create(pc, model, ports)
    }

    /// The next startup files for this PC get a new serial number, whatever Mac model they use.
    /// Only when the user has agreed. The old files stay in the folder under other names. False if
    /// there was none.
    pub fn renew(&self, pc: &PcKey) -> Result<bool, StoreError> {
        let _lock = self.lock()?;
        let mut found = false;
        for (name, kind) in RealHost.list(&self.folder)? {
            let ours = name.to_str().is_some_and(|name| name.strip_prefix(&pc.0).is_some_and(|rest| rest.starts_with('-') && rest.ends_with(ENDING)));
            if kind != Kind::File || !ours {
                continue;
            }
            let file = self.folder.join(&name);
            let random = crate::random_name().map_err(|_| StoreError::NoRandomSource)?;
            RealHost.rename_new(&file, &file.with_extension(format!("old-{random}")))?;
            found = true;
        }
        Ok(found)
    }

    pub(crate) fn file(&self, pc: &PcKey, model: &MacModelId) -> PathBuf {
        self.folder.join(format!("{}-{model}{ENDING}", pc.0))
    }

    /// Waits for another window of the app, which needs only a moment.
    pub(crate) fn lock(&self) -> Result<File, StoreError> {
        let path = self.folder.join(".lock");
        match RealHost.write_new(&path, b"") {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error.into()),
            _ => {}
        }
        let file = File::options().write(true).open(path)?;
        file.lock()?;
        // From a crash while saving. Nobody else can be writing now.
        for (name, _) in RealHost.list(&self.folder)? {
            if name.to_str().is_some_and(|name| name.starts_with(UNFINISHED)) {
                let _ = fs::remove_file(self.folder.join(name));
            }
        }
        Ok(file)
    }

    fn load(&self, pc: &PcKey, model: &MacModelId) -> Result<Option<MacIdentity>, StoreError> {
        let file = self.file(pc, model);
        match RealHost.kind(&file)? {
            None => return Ok(None),
            Some(Kind::File) => {}
            Some(_) => return Err(StoreError::Damaged),
        }
        let saved = Saved::read(&RealHost.read(&file, FILE_MAX)?)?;
        if saved.pc != pc.0 || saved.model != model.as_str() {
            return Err(StoreError::Damaged);
        }
        saved.identity().map(Some)
    }

    fn create(&self, pc: &PcKey, model: &MacModelId, ports: &[NetworkPort]) -> Result<MacIdentity, StoreError> {
        let others = self.other_pcs(pc)?;
        // The second try leaves the ports out: a network card can move to another PC.
        for ports in std::iter::once(ports).chain(std::iter::repeat_n(&[][..], 99)) {
            let identity = MacIdentity::create(model, &fresh_random()?, ports).map_err(|error| match error {
                IdentityError::BadRandomSource => StoreError::NoRandomSource,
                error => StoreError::NotMade(error),
            })?;
            if !others.iter().any(|other| other.shares_a_value_with(&identity)) {
                self.save(pc, &identity)?;
                // What is on the drive counts, not what we meant to write.
                return match self.load(pc, model)? {
                    Some(saved) if saved == identity => Ok(saved),
                    _ => Err(StoreError::Damaged),
                };
            }
        }
        Err(StoreError::NoRandomSource)
    }

    /// 03, section 3.10, number 7: no value may be in use for another PC. Files that can't be
    /// read are left out, because they can't be compared.
    fn other_pcs(&self, pc: &PcKey) -> Result<Vec<MacIdentity>, StoreError> {
        let files = RealHost.list(&self.folder)?.into_iter().filter(|(name, kind)| {
            *kind == Kind::File && name.to_str().is_some_and(|name| name.ends_with(ENDING) && !name.starts_with(&pc.0))
        });
        let read = |name| Saved::read(&RealHost.read(&self.folder.join(name), FILE_MAX).ok()?).ok()?.identity().ok();
        Ok(files.filter_map(|(name, _)| read(name)).collect())
    }

    /// Whole or not at all.
    fn save(&self, pc: &PcKey, identity: &MacIdentity) -> Result<(), StoreError> {
        let name = crate::random_name().map_err(|_| StoreError::NoRandomSource)?;
        let new = self.folder.join(format!("{UNFINISHED}{name}"));
        let bytes = serde_json::to_vec_pretty(&Saved::new(pc, identity));
        let bytes = bytes.map_err(|_| StoreError::Disk(ErrorKind::Other))?;
        let saved = RealHost
            .write_new(&new, &bytes)
            .and_then(|()| RealHost.rename_new(&new, &self.file(pc, identity.model())))
            .and_then(|()| RealHost.sync_folder(&self.folder));
        if saved.is_err() {
            let _ = fs::remove_file(&new);
        }
        Ok(saved?)
    }
}
