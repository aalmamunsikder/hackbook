//! Graphics devices: makers, families and kinds.

use serde::{Deserialize, Serialize};

use crate::{ChildKind, DeviceKey, Fact, HwId, PciId, SubsystemId, Tri};

hw_enum! {
    GpuVendor { Intel, Amd, Nvidia } or Other
}

impl GpuVendor {
    pub const fn from_pci_vendor(vendor: u16) -> Self {
        match vendor {
            0x8086 => GpuVendor::Intel,
            0x1002 => GpuVendor::Amd,
            0x10de => GpuVendor::Nvidia,
            _ => GpuVendor::Other,
        }
    }
}

hw_enum! {
    GpuKind {
        /// Part of the processor.
        Integrated,
        /// A card, or a separate chip in a laptop.
        Discrete,
    } or Unknown
}

hw_enum! {
    /// Graphics devices that need the same kind of driver. The exact chip name is
    /// in [`Gpu::codename`]; rules that need one device use its PCI id.
    GpuFamily {
        /// Everything Intel made before Iron Lake.
        IntelGma,
        IronLake,
        SandyBridge,
        IvyBridge,
        Haswell,
        Broadwell,
        Skylake,
        KabyLake,
        AmberLake,
        /// Also Whiskey Lake.
        CoffeeLake,
        CometLake,
        CannonLake,
        IceLake,
        /// Bay Trail to Jasper Lake.
        IntelAtom,
        /// Built-in graphics of Tiger, Rocket, Alder and Raptor Lake.
        IntelXeLp,
        /// Built-in graphics of Meteor Lake and later.
        IntelXeNewer,
        /// Intel cards, DG1 included.
        IntelArc,

        /// Cards before GCN.
        AmdPreGcn,
        /// Hainan, Oland, Cape Verde, Pitcairn, Tahiti.
        Gcn1,
        /// Bonaire, Hawaii.
        Gcn2,
        /// Tonga, Fiji.
        Gcn3,
        /// Ellesmere, also sold as Polaris 20 and 30.
        Polaris10,
        /// Baffin, also sold as Polaris 21.
        Polaris11,
        /// Lexa.
        Polaris12,
        Polaris22,
        Vega10,
        Vega12,
        Vega20,
        Navi10,
        Navi12,
        Navi14,
        Navi21,
        Navi22,
        Navi23,
        Navi24,
        Navi3x,
        Navi4x,
        /// Graphics in AMD processors before Ryzen.
        AmdOldApu,
        /// Raven Ridge to Barcelo.
        VegaApu,
        /// Van Gogh, Rembrandt and later.
        RdnaApu,

        NvidiaPreTesla,
        Tesla,
        Fermi,
        Kepler,
        Maxwell,
        Pascal,
        Volta,
        Turing,
        Ampere,
        AdaLovelace,
        Blackwell,
    } or Unknown
}

hw_enum! {
    /// A video port of Intel's built-in graphics, as Linux names its data wire: `dpb`, `tc1`.
    VideoPort { A, B, C, D, E, Tc1, Tc2, Tc3, Tc4, Tc5, Tc6 } or Unknown
}

impl GpuFamily {
    /// GCN cards older than Polaris. The newer Mac Pro models do not suit them.
    pub const fn is_older_gcn(self) -> bool {
        matches!(self, GpuFamily::Gcn1 | GpuFamily::Gcn2 | GpuFamily::Gcn3)
    }
}

/// One graphics device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    /// The key of its PCI function. [`crate::HardwareProfile::pci_function`] has the paths.
    pub key: DeviceKey,
    pub name: String,
    pub id: PciId,
    pub subsystem: Option<SubsystemId>,
    pub kind: Fact<GpuKind>,
    pub family: Fact<GpuFamily>,
    /// Name of the chip, such as "Coffee Lake" or "Navi 23". A hint for people: the id wins.
    pub codename: Fact<String>,
    /// Whether Resizable BAR is in use now. Says nothing about the BIOS setting itself.
    pub large_bar: Fact<bool>,
    /// The firmware showed its first picture on this device.
    pub boot_display: Tri,
    /// The ports that lead to HDMI sockets and to nothing else, used or not. Only Linux tells them, and only for
    /// Intel's built-in graphics. Empty means not known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hdmi_ports: Vec<VideoPort>,
}

impl Gpu {
    /// A device of which only the id is known.
    pub fn new(key: DeviceKey, id: PciId) -> Self {
        Gpu {
            key,
            name: String::new(),
            id,
            subsystem: None,
            kind: Fact::default(),
            family: Fact::default(),
            codename: Fact::default(),
            large_bar: Fact::default(),
            boot_display: Tri::Unknown,
            hdmi_ports: Vec::new(),
        }
    }

    /// A supported card that is not in the PC: the Radeon RX 6600 that our texts name. It only
    /// serves to ask whether buying one would lead to a Mac model.
    pub fn made_up_card() -> Self {
        Gpu {
            kind: Fact::measured(GpuKind::Discrete, "made up"),
            family: Fact::measured(GpuFamily::Navi23, "made up"),
            ..Gpu::new(DeviceKey::numbered(ChildKind::Other, u16::MAX), PciId::new(0x1002, 0x73ff))
        }
    }

    pub fn vendor(&self) -> GpuVendor {
        GpuVendor::from_pci_vendor(self.id.vendor)
    }

    pub fn hw_id(&self) -> HwId {
        HwId::Pci(self.id)
    }
}
