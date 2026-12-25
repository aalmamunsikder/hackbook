//! The kernel patches that every AMD processor needs. They are made by the AMD-OSX project
//! (AMD_Vanilla, `patches.plist`), and we take the copy of laobamac, which knows macOS Tahoe.
//! We found no licence for that file, so it is not part of this program: the caller downloads
//! it, calculates its hash and passes both in.
//!
//! What a patch is for comes from our own index, which belongs to one exact file. It is never
//! read from the comments: their authors may reword them at any time (05, section 3.9).

use std::collections::BTreeSet;

use hackbook_types::{Bytes, DarwinVersion, KernelRange, MacTarget, Sha256Hash};
use serde::Deserialize;

use crate::plist::{self, PlistError, Value};
use crate::schema::{KernelPatch, Node};

/// The number of patches in the pinned file (05, KP-01). Change it only together with the pin.
pub const EXPECTED_PATCHES: usize = 27;

/// The patches that hold the core count, recognised by the bytes that they write. Byte 1 is
/// the count, and 0 in the file. This is checked besides the index.
const CORE_COUNT_BYTES: [&[u8]; 4] =
    [&[0xb8, 0, 0, 0, 0, 0], &[0xba, 0, 0, 0, 0, 0], &[0xba, 0, 0, 0, 0, 0x90], &[0xba, 0, 0, 0, 0]];

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AmdPatchError {
    #[error("the AMD patches can't be read: {0}")]
    NotReadable(#[from] PlistError),
    #[error("the AMD patches do not have the expected form at {path}")]
    WrongForm { path: String },
    /// The list of what each patch does belongs to another file.
    #[error("this is not the file with AMD patches that we know")]
    AnotherFile,
    /// An index without patches. The one inside this program has them.
    #[error("the roles of the AMD patches are missing in this program")]
    RolesMissing,
    #[error("the list of roles does not fit the AMD patches")]
    WrongRoles,
    #[error("the file has {found} AMD patches instead of {EXPECTED_PATCHES}")]
    WrongCount { found: usize },
    /// Without exactly these four, macOS would start with the wrong number of cores, or not at all.
    #[error("the four core count patches are not as expected")]
    CoreCountPatches,
    #[error("the graphics memory patches are not as expected")]
    MemoryPatches,
    #[error("the patch for PCI ports that can be plugged is not as expected")]
    HotplugPatch,
    #[error("the patches for clocks that run apart are not as expected")]
    ClockPatches,
    #[error("the core count {cores} can't be written")]
    CoreCount { cores: u16 },
    #[error("no AMD patches for kernel {kernel}")]
    NoPatchForKernel { kernel: DarwinVersion },
}

/// What a patch is for, as far as we have to treat it in a special way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AmdPatchRole {
    /// Holds the number of cores.
    CoreCount,
    /// The usual one of two ways to set up graphics memory.
    Memory,
    /// The faster way. It may break sound over the screen cable (05, KP-04).
    FastMemory,
    /// For PCI ports that can be plugged.
    Hotplug,
    /// Lets the clocks of the cores run apart without stopping macOS. Old Intel processors need these alone.
    Clocks,
    /// Stays as it is in the file.
    Other,
}

/// One patch of the pinned file, in the order of that file.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IndexedPatch {
    /// Our own name for it.
    pub id: String,
    pub role: AmdPatchRole,
}

/// Says what each patch of one exact file is for.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AmdPatchIndex {
    pub about: String,
    pub source: String,
    pub commit: String,
    /// The only file that this index is for.
    pub sha256: Sha256Hash,
    /// In the order of the file. [`AmdPatches::read`] refuses an empty list.
    pub patches: Vec<IndexedPatch>,
}

impl AmdPatchIndex {
    /// The index for the pinned file. Its roles come from the comments in that file, and
    /// nobody has tested them on a PC.
    pub fn bundled() -> Result<AmdPatchIndex, AmdPatchError> {
        serde_json::from_str(include_str!("../data/amd_patches.json")).map_err(|_| AmdPatchError::WrongRoles)
    }
}

/// The checked file, unchanged.
#[derive(Clone, Debug, PartialEq)]
pub struct AmdPatches {
    patches: Vec<KernelPatch>,
    /// One for each patch, in the same order.
    roles: Vec<AmdPatchRole>,
}

fn holds_core_count(patch: &KernelPatch) -> bool {
    let mut bytes = patch.Replace.0.clone();
    if let Some(count) = bytes.get_mut(1) {
        *count = 0;
    }
    CORE_COUNT_BYTES.contains(&bytes.as_slice())
}

/// OpenCore writes "no limit" as an empty text.
pub(crate) fn kernel_range(min: &str, max: &str) -> Option<KernelRange> {
    let limit = |text: &str| if text.is_empty() { Some(None) } else { text.parse().ok().map(Some) };
    Some(KernelRange { min: limit(min)?, max: limit(max)? }).filter(|range| !range.is_empty())
}

impl AmdPatches {
    /// Reads `patches.plist`. `sha256` is the hash that the caller calculated from exactly
    /// these bytes. This crate can't do that itself.
    pub fn read(bytes: &[u8], sha256: Sha256Hash, index: &AmdPatchIndex) -> Result<AmdPatches, AmdPatchError> {
        if sha256 != index.sha256 {
            return Err(AmdPatchError::AnotherFile);
        }
        if index.patches.is_empty() {
            return Err(AmdPatchError::RolesMissing);
        }
        let file = plist::read(bytes)?;
        let path = "Kernel/Patch";
        let list = file.at(&["Kernel", "Patch"]).ok_or(AmdPatchError::WrongForm { path: path.into() })?;
        AmdPatches::from_value(list, path, index)
    }

    /// Stands for the file while nobody has downloaded it, to find out whether everything else
    /// fits. Has only the patches that the rules look for, on the kernels that our index names.
    /// Nothing may be built with it.
    pub fn stand_in() -> AmdPatches {
        // Which kernels, in the order of `CORE_COUNT_BYTES`. The upper end is from KP-08 of 05.
        const KERNELS: [(&str, &str); 4] =
            [("17.0.0", "18.99.99"), ("19.0.0", "20.99.99"), ("21.0.0", "22.3.99"), ("22.4.0", "25.99.99")];
        let patches = CORE_COUNT_BYTES.iter().zip(KERNELS).map(|(bytes, (min, max))| KernelPatch {
            Enabled: true,
            Identifier: "kernel".into(),
            Find: Bytes(vec![0; bytes.len()]),
            Replace: Bytes(bytes.to_vec()),
            MinKernel: min.into(),
            MaxKernel: max.into(),
            ..KernelPatch::default()
        });
        AmdPatches { patches: patches.collect(), roles: vec![AmdPatchRole::CoreCount; CORE_COUNT_BYTES.len()] }
    }

    fn from_value(list: &Value, path: &str, index: &AmdPatchIndex) -> Result<AmdPatches, AmdPatchError> {
        use AmdPatchRole as Role;
        let patches: Vec<KernelPatch> =
            Node::from_value(list, path).map_err(|error| AmdPatchError::WrongForm { path: error.path })?;
        if patches.len() != EXPECTED_PATCHES {
            return Err(AmdPatchError::WrongCount { found: patches.len() });
        }
        let ids: BTreeSet<&str> = index.patches.iter().map(|patch| patch.id.as_str()).collect();
        if index.patches.len() != patches.len() || ids.len() != patches.len() {
            return Err(AmdPatchError::WrongRoles);
        }
        if let Some(at) = patches.iter().position(|p| kernel_range(&p.MinKernel, &p.MaxKernel).is_none()) {
            return Err(AmdPatchError::WrongForm { path: format!("{path}/{at}") });
        }
        let roles: Vec<Role> = index.patches.iter().map(|patch| patch.role).collect();
        let once = |bytes: &&[u8]| patches.iter().filter(|p| p.Replace.0.as_slice() == *bytes).count() == 1;
        // The bytes and the roles must name the same four.
        let same = patches.iter().zip(&roles).all(|(p, role)| holds_core_count(p) == (*role == Role::CoreCount));
        let cores = patches.iter().filter(|p| holds_core_count(p));
        if !CORE_COUNT_BYTES.iter().all(once) || cores.count() != 4 || !same || !patches.iter().any(|p| p.Enabled) {
            return Err(AmdPatchError::CoreCountPatches);
        }
        let of = |role| patches.iter().zip(&roles).filter(move |(_, own)| **own == role).map(|(patch, _)| patch);
        // The file must have the usual way switched on and the fast one off.
        let both = of(Role::Memory).count() > 0 && of(Role::FastMemory).count() > 0;
        if !both || of(Role::Memory).any(|p| !p.Enabled) || of(Role::FastMemory).any(|p| p.Enabled) {
            return Err(AmdPatchError::MemoryPatches);
        }
        if of(Role::Hotplug).count() == 0 {
            return Err(AmdPatchError::HotplugPatch);
        }
        if of(Role::Clocks).count() == 0 || of(Role::Clocks).any(|p| !p.Enabled) {
            return Err(AmdPatchError::ClockPatches);
        }
        Ok(AmdPatches { patches, roles })
    }

    /// The patches for one PC. `cores` are the real cores of one processor, never threads.
    pub(crate) fn for_pc(
        &self,
        cores: u16,
        hotplug: bool,
        target: &MacTarget,
    ) -> Result<Vec<KernelPatch>, AmdPatchError> {
        let count = u8::try_from(cores).ok().filter(|count| *count > 0).ok_or(AmdPatchError::CoreCount { cores })?;
        for kernel in [target.first_boot, target.assumed_latest] {
            if self.patches.iter().filter(|p| holds_core_count(p) && p.Enabled && covers(p, kernel)).count() != 1 {
                return Err(AmdPatchError::NoPatchForKernel { kernel });
            }
        }
        let mut patches = self.patches.clone();
        for (patch, role) in patches.iter_mut().zip(&self.roles) {
            if *role == AmdPatchRole::CoreCount {
                if let Some(byte) = patch.Replace.0.get_mut(1) {
                    *byte = count;
                }
            }
            if hotplug && *role == AmdPatchRole::Hotplug {
                patch.Enabled = true;
            }
        }
        Ok(patches)
    }

    /// The only ones for an Intel processor. None if this is the [`AmdPatches::stand_in`].
    pub(crate) fn for_old_intel(&self) -> impl Iterator<Item = KernelPatch> + '_ {
        let all = self.patches.iter().zip(&self.roles);
        all.filter(|(_, role)| **role == AmdPatchRole::Clocks).map(|(patch, _)| patch.clone())
    }

    /// Variant V-09: the fast graphics memory patches instead of the usual ones. `patches` is
    /// what [`AmdPatches::for_pc`] made, in the same order.
    pub(crate) fn use_fast_memory(&self, patches: &mut [KernelPatch]) {
        for (patch, role) in patches.iter_mut().zip(&self.roles) {
            match role {
                AmdPatchRole::Memory => patch.Enabled = false,
                AmdPatchRole::FastMemory => patch.Enabled = true,
                AmdPatchRole::CoreCount | AmdPatchRole::Hotplug | AmdPatchRole::Clocks | AmdPatchRole::Other => {}
            }
        }
    }

    /// Both ways to set up graphics memory are on for the same kernel (05, KP-05).
    pub(crate) fn memory_patches_clash(&self, patches: &[KernelPatch]) -> bool {
        let on = |role| {
            let own = patches.iter().zip(&self.roles).filter(move |(p, own)| p.Enabled && **own == role);
            own.map(|(p, _)| kernel_range(&p.MinKernel, &p.MaxKernel).unwrap_or_default())
        };
        on(AmdPatchRole::Memory).any(|a| on(AmdPatchRole::FastMemory).any(|b| a.overlaps(&b)))
    }
}

fn covers(patch: &KernelPatch, kernel: DarwinVersion) -> bool {
    kernel_range(&patch.MinKernel, &patch.MaxKernel).is_some_and(|range| range.contains(kernel))
}

/// How many patches write this core count. Four in a correct config.
pub(crate) fn core_count_patches(patches: &[KernelPatch], cores: u8) -> usize {
    patches.iter().filter(|p| p.Enabled && holds_core_count(p) && p.Replace.get(1) == Some(&cores)).count()
}

/// The AMD set always holds the core count, so its bytes give it away.
pub(crate) fn has_amd_patches(patches: &[KernelPatch]) -> bool {
    patches.iter().any(holds_core_count)
}
