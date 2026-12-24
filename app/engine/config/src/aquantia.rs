//! Kernel patches that let Apple's driver for Aquantia network chips work without VT-d, which
//! AMD boards don't have. They are made by CaseySJ. We found no licence for that file, so it is
//! not part of this program: the caller downloads it and passes it in.
//!
//! The file has the same change in two forms, and only one may be on. We take the one that
//! names the function it changes, as OpCore Simplify does.

use hackbook_types::DarwinVersion;

use crate::amd::kernel_range;
use crate::plist::{self, PlistError};
use crate::schema::{KernelPatch, Node};

const DRIVER: &str = "com.apple.driver.AppleEthernetAquantiaAqtion";
/// The patches of the form that we use.
const EXPECTED: usize = 9;
/// The author: not for Monterey before 12.3.
const FIRST: DarwinVersion = DarwinVersion::new(21, 4, 0);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NetworkPatchError {
    #[error("the network patches are missing")]
    Missing,
    #[error("the network patches can't be read: {0}")]
    NotReadable(#[from] PlistError),
    #[error("the network patches do not have the expected form at {path}")]
    WrongForm { path: String },
}

/// The checked patches, switched on.
#[derive(Clone, Debug, PartialEq)]
pub struct NetworkPatches(Vec<KernelPatch>);

impl NetworkPatches {
    pub fn read(bytes: &[u8]) -> Result<NetworkPatches, NetworkPatchError> {
        let path = "Kernel/Patch";
        let wrong = |path: String| NetworkPatchError::WrongForm { path };
        let file = plist::read(bytes)?;
        let list = file.at(&["Kernel", "Patch"]).ok_or_else(|| wrong(path.into()))?;
        let all: Vec<KernelPatch> = Node::from_value(list, path).map_err(|error| wrong(error.path))?;
        let mut patches = Vec::new();
        for (at, mut patch) in all.into_iter().enumerate().filter(|(_, patch)| !patch.Base.is_empty()) {
            let range = kernel_range(&patch.MinKernel, &patch.MaxKernel);
            let same = !patch.Find.is_empty() && patch.Find.len() == patch.Replace.len();
            let Some(min) = range.filter(|_| same && patch.Identifier == DRIVER).and_then(|range| range.min) else {
                return Err(wrong(format!("{path}/{at}")));
            };
            if min < FIRST {
                patch.MinKernel = FIRST.to_string();
            }
            patch.Enabled = true;
            patches.push(patch);
        }
        if patches.len() == EXPECTED { Ok(NetworkPatches(patches)) } else { Err(wrong(path.into())) }
    }

    /// Stands for the file while nobody has downloaded it. Nothing may be built with it.
    pub fn stand_in() -> NetworkPatches {
        NetworkPatches(Vec::new())
    }

    pub(crate) fn patches(&self) -> &[KernelPatch] {
        &self.0
    }
}
