//! The general check: everything that the plan of `compat` asks for was carried out, or there
//! is no config. A need that nobody reads would end in a black screen without a word.

use hackbook_types::{DeviceKey, GpuFamily, GpuRole, GpuVendor, KernelRange, KextPlan, MacRelease, MacTarget, Need};

use crate::draft::Draft;
use crate::graphics::graphics_path;
use crate::pc::Pc;
use crate::plist::Value;
use crate::schema::SecureBootModel;
use crate::tables::Tables;
use crate::{ConfigError, ConfigInput};

/// Looks at the finished draft, not at the rules that made it. The `match` has no `_`, so
/// that a new need can't be forgotten here.
pub(crate) fn check(draft: &Draft, input: &ConfigInput, pc: &Pc, tables: &Tables) -> Result<(), ConfigError> {
    let kernel = &draft.config.Kernel;
    let has_kext = |name: &str| loads(input.kexts, name, &input.plan.target);
    for need in &input.plan.needs {
        let met = match need {
            Need::AmdKernelPatches => pc.is_amd() && !kernel.Patch.is_empty(),
            Need::NetworkPatches => kernel.Quirks.ForceAquantiaEthernet && kernel.Quirks.DisableIoMapper != pc.is_amd(),
            // The rules of the kexts may leave it out, and then there is nothing to add.
            Need::ClockPatches => !pc.is_amd(),
            Need::CometLakeCpuIdentity => !kernel.Emulate.Cpuid1Data.is_empty(),
            Need::CryptexFixup => has_kext("CryptexFixup"),
            Need::NvmeFix => has_kext("NVMeFix"),
            Need::SkHynixDrive => has_kext("PC711Probe"),
            Need::KabyLakeIdentity | Need::GpuIdentity => {
                identities(draft, input, tables, *need)?;
                true
            }
            Need::GraphicsDriver(_) | Need::RootPatcher => crate::special::is_met(*need, draft, &has_kext),
        };
        if !met {
            return Err(ConfigError::NeedNotMet { need: *need });
        }
    }
    intel_wifi(draft, input)
}

/// Brings the clocks of the cores together. The patches are for the time before it has done so.
pub(crate) const CLOCK_KEXT: &str = "ForgedInvariant";

/// The kext is in the plan, for every version of macOS that this stick may start.
pub(crate) fn loads(kexts: &KextPlan, name: &str, target: &MacTarget) -> bool {
    kexts.ordered.iter().any(|kext| {
        let bundle = kext.bundle_path.as_str().rsplit('/').next().unwrap_or_default();
        let covers = |range: &KernelRange| range.contains(target.first_boot) && range.contains(target.assumed_latest);
        bundle.strip_suffix(".kext") == Some(name) && covers(&kext.kernel)
    })
}

/// The plan says that a graphics device must pose as another model, but not which one. So
/// every device that runs must have another id, or be known to work with its own.
fn identities(draft: &Draft, input: &ConfigInput, tables: &Tables, need: Need) -> Result<(), ConfigError> {
    let release = input.plan.target.release;
    let property = |device: &DeviceKey, name: &str| {
        let path = graphics_path(input, device)?;
        draft.config.DeviceProperties.Add.get(&path)?.get(name).cloned()
    };
    let mut answered = false;
    for (device, _) in input.plan.gpu.roles.iter().filter(|(_, role)| **role != GpuRole::Disabled) {
        let gpu = input.profile.gpu(device).ok_or(ConfigError::PlanMismatch { what: "graphics devices" })?;
        // The Mac model has no built-in graphics, so they were switched off here.
        let off = property(device, "disable-gpu") == Some(Value::Bool(true));
        if off || property(device, "device-id").is_some() {
            answered = true;
            continue;
        }
        let family = gpu.family.or_unknown();
        let fine = match (need, gpu.vendor()) {
            // Before Ventura the need would be wrong, and from there on nothing is known to work.
            (Need::KabyLakeIdentity, GpuVendor::Intel) => !matches!(family, GpuFamily::Skylake | GpuFamily::Unknown),
            (Need::KabyLakeIdentity, _) => true,
            (_, GpuVendor::Intel) => !tables.needs_other_id(gpu.id.device, release),
            // Polaris 12 needs another id on every card (02, A10). The listed ones have it by
            // now, unless WhateverGreen is not there to read it.
            (_, GpuVendor::Amd) => {
                let listed = input.data.gpu_identities.contains_key(&gpu.id);
                !listed && !matches!(family, GpuFamily::Polaris12 | GpuFamily::Unknown)
            }
            (_, GpuVendor::Nvidia) => true,
            (_, GpuVendor::Other) => false,
        };
        if !fine {
            return Err(ConfigError::NoGraphicsIdentity { device: device.clone() });
        }
    }
    if answered { Ok(()) } else { Err(ConfigError::NeedNotMet { need }) }
}

/// Up to Catalina, AirportItlwm loads only with Apple's Secure Boot or an entry in
/// `Kernel/Force` (00, C01). We write neither, so the kext would do nothing, silently.
fn intel_wifi(draft: &Draft, input: &ConfigInput) -> Result<(), ConfigError> {
    let without = draft.config.Misc.Security.SecureBootModel == SecureBootModel::Disabled;
    let target = &input.plan.target;
    let old = |range: &KernelRange| target.release <= MacRelease::Catalina && range.overlaps(&target.release.kernel_range());
    match input.kexts.ordered.iter().find(|kext| kext.id.as_str() == "AirportItlwm" && old(&kext.kernel)) {
        Some(kext) if without => Err(ConfigError::KextCannotLoad { kext: kext.id.clone() }),
        _ => Ok(()),
    }
}
