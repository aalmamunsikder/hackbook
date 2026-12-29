//! Graphics that Apple's own drivers don't support: drivers from volunteers, and Apple's old
//! drivers that OpenCore Legacy Patcher brings back. Each needs less protection than usual, so
//! everything that lowers it is here, in one place, and only for the driver that asks for it.
//!
//! The values are those of the authors of each driver. Nobody has tried them for us.

use std::collections::BTreeSet;

use hackbook_types::{
    BuildProfile, DarwinVersion, Evidence, Gpu, GpuFamily, GpuRole, GpuVendor, GraphicsDriver, KernelRange, KextPlan, MacRelease, Need,
};

use crate::draft::{why, Draft, APPLE_NVRAM, RESTRICT_EVENTS_NVRAM};
use crate::pc::Pc;
use crate::plist::Value;
use crate::{has_bundle, ConfigError, ConfigInput};

/// The helper on the stick looks for this comment. It switches the entry on when the driver is there.
pub const WAITING: &str = "Hackbook switches this on when the graphics driver is installed";
/// The helper on the stick takes these away when the patches are installed. Until then they keep
/// a card from being used that macOS has no complete driver for.
pub const UNTIL_PATCHED: [&str; 2] = ["-radvesa", "-amd_no_dgpu_accel"];

/// Apple's secure start refuses each of them.
const FOREIGN_WIFI: [&str; 9] = [
    "IOSkywalkFamily", "IO80211ElCap", "SimpleBCM", "rtw88", "AirPort_RTW89", "ForbiddenItlwm-Ventura", "ForbiddenItlwm-Sonoma",
    "ForbiddenItlwm-Sequoia", "ForbiddenItlwm-Tahoe",
];

/// Which of these ways a PC goes. The default is the usual one, with all protection on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Special {
    pub whatever_xe: bool,
    pub null_moth: bool,
    pub patched: bool,
    pub web_drivers: bool,
    /// Drivers in the plan that take the place of parts of macOS.
    pub foreign_wifi: bool,
    /// The oldest of them, which needs changes in macOS too.
    pub atheros: bool,
    pub amfi_pass: bool,
}

impl Special {
    pub fn of(needs: &BTreeSet<Need>, kexts: &KextPlan) -> Special {
        let driver = |driver| needs.contains(&Need::GraphicsDriver(driver));
        Special {
            whatever_xe: driver(GraphicsDriver::WhateverXe),
            null_moth: driver(GraphicsDriver::NullMoth),
            patched: needs.contains(&Need::RootPatcher),
            web_drivers: driver(GraphicsDriver::NvidiaWebDrivers),
            foreign_wifi: FOREIGN_WIFI.iter().any(|name| has_bundle(kexts, name)),
            atheros: has_bundle(kexts, "IO80211ElCap"),
            amfi_pass: has_bundle(kexts, "AMFIPass"),
        }
    }

    pub fn is_usual(self) -> bool {
        self == Special::default()
    }

    /// `csr-active-config`: which parts of macOS's own protection are off.
    pub fn protection(self, release: MacRelease) -> [u8; 4] {
        let patched: u32 = match release {
            // Its changes to macOS come only with Monterey.
            _ if !self.patched && !(self.atheros && release >= MacRelease::Monterey) => 0,
            MacRelease::HighSierra => 0x3ff,
            MacRelease::Mojave | MacRelease::Catalina => 0x7ff,
            _ => 0xa03,
        };
        let one = |on: bool, bits: u32| if on { bits } else { 0 };
        // NVIDIA's own package brings kexts that NVIDIA has signed, so nothing has to be off for it.
        (patched | one(self.whatever_xe, 0x803) | one(self.null_moth, 0xa43)).to_le_bytes()
    }

    /// Apple's secure start refuses drivers that Apple did not sign.
    pub fn refuses_secure_start(self) -> bool {
        self.whatever_xe || self.null_moth || self.patched || self.foreign_wifi
    }

    /// Arguments that no other PC may have.
    pub fn allows(self, argument: &str) -> bool {
        match argument {
            "amfi=0x80" | "amfi_get_out_of_my_way=0x1" => self.null_moth,
            "ipc_control_port_options=0" => self.null_moth || self.patched,
            "-amfipassbeta" => self.amfi_pass,
            "-radvesa" => self.patched,
            _ => false,
        }
    }
}

/// Only Apple's old drivers that a patch brings back. The plan says that one is needed, not for which device.
fn is_patched(gpu: &Gpu, pc: &Pc) -> bool {
    use GpuFamily as F;
    match (gpu.vendor(), gpu.family.or_unknown()) {
        (GpuVendor::Intel, family) => {
            matches!(family, F::IronLake | F::SandyBridge | F::IvyBridge | F::Haswell | F::Broadwell)
        }
        (GpuVendor::Amd, family) => family.is_older_gcn() || !pc.profile.cpu.features.avx2.is_yes(),
        (GpuVendor::Nvidia, family) => matches!(family, F::Kepler | F::Fermi | F::Tesla | F::Maxwell | F::Pascal),
        (GpuVendor::Other, _) => false,
    }
}

pub(crate) fn apply(draft: &mut Draft, input: &ConfigInput, pc: &Pc) -> Result<(), ConfigError> {
    let special = draft.special;
    let release = input.plan.target.release;
    if special.whatever_xe {
        let reason = || why("05.GX-01", "config.unofficialGraphics", Evidence::Verified);
        for argument in ["-allow3d", "-disablegfxfirmware"] {
            draft.argument(argument, reason())?;
        }
        // For a PC that keeps only 60 MB for graphics. With more it changes nothing.
        draft.argument("-igfxdvmt", why("05.GX-02", "config.graphicsMemory", Evidence::ReferenceOnly))?;
    }
    if special.null_moth {
        let reason = || why("05.GN-01", "config.unofficialGraphics", Evidence::Verified);
        for argument in [
            "nvfb=1", "nvaccel=1", "nvfbheads=4", "-nvkmsnosmooth", "amfi_get_out_of_my_way=0x1", "amfi=0x80", "ipc_control_port_options=0",
        ] {
            draft.argument(argument, reason())?;
        }
        if has_bundle(input.kexts, "WhateverGreen") {
            draft.argument("gfxrst=4", reason())?;
        }
        // Without the driver, this would take the picture away from the installer.
        let ready = input.build == BuildProfile::Daily;
        let range = KernelRange { min: Some(DarwinVersion::new(24, 0, 0)), max: None };
        crate::kernel::block_later(draft, "com.apple.iokit.IONDRVSupport", &range, ready, WAITING, reason());
    }
    if special.amfi_pass && release >= MacRelease::Tahoe {
        draft.argument("-amfipassbeta", why("05.GP-02", "config.changedDrivers", Evidence::Verified))?;
    }
    if special.web_drivers {
        draft.argument("nvda_drv=1", why("05.GW-01", "config.nvidiaPackage", Evidence::Verified))?;
    }
    if !special.patched {
        return Ok(());
    }
    let runs = |gpu: &&Gpu| input.plan.gpu.role(&gpu.key).is_some_and(|role| role != GpuRole::Disabled);
    for gpu in pc.profile.gpus.iter().filter(runs).filter(|gpu| is_patched(gpu, pc)) {
        let reason = || why("05.GP-01", "config.changedDrivers", Evidence::ReferenceOnly);
        match gpu.vendor() {
            GpuVendor::Intel => {
                draft.argument("ipc_control_port_options=0", reason())?;
                draft.nvram(RESTRICT_EVENTS_NVRAM, "OCLP-Settings", Value::Text("-allow_amfi".into()), true, reason())?;
                draft.nvram(RESTRICT_EVENTS_NVRAM, "revblock", Value::Text("auto,media".into()), true, reason())?;
            }
            GpuVendor::Amd if input.build == BuildProfile::Install => {
                draft.argument(if release < MacRelease::Sonoma { UNTIL_PATCHED[0] } else { UNTIL_PATCHED[1] }, reason())?;
            }
            GpuVendor::Nvidia if gpu.family.or_unknown() != GpuFamily::Kepler => {
                for argument in ["nvda_drv_vrl=1", "ngfxcompat=1", "ngfxgl=1"] {
                    draft.argument(argument, reason())?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// More words for `revpatch` of RestrictEvents.
pub(crate) fn event_patches(input: &ConfigInput, pc: &Pc) -> Vec<&'static str> {
    let mut words = Vec::new();
    let runs = |gpu: &&Gpu| input.plan.gpu.role(&gpu.key) != Some(GpuRole::Disabled);
    let gpu = pc.profile.integrated_gpu().filter(runs).map(|gpu| gpu.family.or_unknown());
    if input.plan.needs.contains(&Need::RootPatcher) && matches!(gpu, Some(GpuFamily::Haswell | GpuFamily::Broadwell)) {
        words.push("asset");
    }
    // The processor crashes here, whatever shows the picture.
    if input.plan.target.release >= MacRelease::Ventura && hackbook_types::is_taken_for_avx2(&pc.profile.cpu) {
        words.push("f16c");
    }
    words
}

pub(crate) fn protection(draft: &mut Draft, input: &ConfigInput) -> Result<(), ConfigError> {
    let special = draft.special;
    let bits = special.protection(input.plan.target.release);
    let reason = if bits == [0; 4] {
        why("05.3.12.3", "config.protectionOn", Evidence::Verified)
    } else {
        why("05.GX-03", "config.protectionLower", Evidence::Verified)
    };
    draft.nvram(APPLE_NVRAM, "csr-active-config", Value::Data(bits.into()), true, reason)
}

/// Everything that a driver needs is in the finished draft.
pub(crate) fn is_met(need: Need, draft: &Draft, has_kext: &dyn Fn(&str) -> bool) -> bool {
    let has = |argument: &str| draft.args.iter().any(|known| known == argument);
    match need {
        Need::GraphicsDriver(GraphicsDriver::WhateverXe) => {
            let kexts = ["AMFIAnchor", "AMFIAnchorInjector", "WhateverXe"];
            kexts.iter().all(|name| has_kext(name)) && !has_kext("WhateverGreen") && has("-allow3d")
        }
        Need::GraphicsDriver(GraphicsDriver::NullMoth) => has_kext("AMFIPass") && has("nvfb=1") && has("nvaccel=1"),
        Need::GraphicsDriver(GraphicsDriver::NvidiaWebDrivers) => has_kext("WhateverGreen") && has("nvda_drv=1"),
        // It conflicts with WhateverGreen (its author).
        Need::GraphicsDriver(GraphicsDriver::NootedRed) => has_kext("NootedRed") && !has_kext("WhateverGreen"),
        // Our own first try is without WhateverGreen (its README).
        Need::GraphicsDriver(GraphicsDriver::HackbookRadeon) => has_kext("HackbookRadeon") && !has_kext("WhateverGreen"),
        Need::RootPatcher => has_kext("AMFIPass") && has_kext("RestrictEvents"),
        _ => false,
    }
}
