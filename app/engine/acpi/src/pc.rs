//! What all rules look at: the PC, the plan and the common places in the tables
//! (06, R2). Names that are inside a condition are never used as a place.

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use hackbook_types::{
    AcpiPath, CpuGeneration, CpuVendor, DeviceKey, FormFactor, HardwareProfile, MacModelId, PciAddress, PciFunction,
    PciId, ResolvedPlan, Tri,
};

use crate::aml::eval::number_in;
use crate::aml::reader::{Kind, Namespace, PathId};
use crate::aml::writer::Maker;
use crate::aml::{Path, Seg};

pub(crate) const INTEL: u16 = 0x8086;

/// The device that holds the old, simple parts of the PC: clock, keyboard, controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lpc {
    pub path: PathId,
    /// Only its name spoke for it.
    pub by_name_only: bool,
}

pub(crate) struct Pc<'a> {
    pub profile: &'a HardwareProfile,
    pub resolved: &'a ResolvedPlan,
    pub model: Option<&'a MacModelId>,
    pub ns: &'a Namespace<'a>,
    pub maker: Maker,
    pub root: Option<PathId>,
    pub lpc: Option<Lpc>,
    /// Devices by parent and constant `_ADR`.
    by_address: HashMap<(PathId, u64), Vec<PathId>>,
    embedded: OnceCell<Vec<PathId>>,
}

impl<'a> Pc<'a> {
    pub fn new(
        profile: &'a HardwareProfile,
        resolved: &'a ResolvedPlan,
        model: Option<&'a MacModelId>,
        ns: &'a Namespace<'a>,
        maker: Maker,
    ) -> Self {
        let mut by_address: HashMap<_, Vec<_>> = HashMap::new();
        for path in ns.device_paths().filter(|path| ns.fixed(*path).is_some()) {
            if let (Some(parent), Some(address)) = (ns.parent(path), number_in(ns, path, b"_ADR")) {
                by_address.entry((parent, address)).or_default().push(path);
            }
        }
        let mut pc =
            Pc { profile, resolved, model, ns, maker, root: None, lpc: None, by_address, embedded: OnceCell::new() };
        let mut roots = pc.fixed_with(&["PNP0A08"]);
        let first: HashSet<_> = roots.iter().copied().collect();
        roots.extend(pc.fixed_with(&["PNP0A03"]).into_iter().filter(|id| !first.contains(id)));
        pc.lpc = pc.find_lpc(&roots);
        let holds_lpc = |root: &&PathId| pc.lpc.is_some_and(|lpc| ns.parent(lpc.path) == Some(**root));
        pc.root = roots.iter().find(holds_lpc).or(roots.first()).copied();
        pc
    }

    pub fn generation(&self) -> CpuGeneration {
        self.profile.cpu.generation()
    }

    pub fn cpu_vendor(&self) -> CpuVendor {
        match self.generation().vendor() {
            CpuVendor::Other => self.profile.cpu.vendor.or_unknown(),
            vendor => vendor,
        }
    }

    pub fn form(&self) -> FormFactor {
        self.profile.form_factor.or_unknown()
    }

    /// The real embedded controller may be switched off for macOS. An unknown PC, or
    /// anything with a battery, follows the laptop rules, because they change less.
    pub fn has_desktop_rules(&self) -> bool {
        let form = matches!(
            self.form(),
            FormFactor::Desktop | FormFactor::AllInOne | FormFactor::MiniPc | FormFactor::Server
        );
        form && !self.profile.has_battery.is_yes()
    }

    pub fn is_laptop(&self) -> bool {
        self.form().is_portable()
    }

    // --- places ------------------------------------------------------------

    /// Devices with one of these ids that certainly exist.
    pub fn fixed_with(&self, ids: &[&str]) -> Vec<PathId> {
        self.ns.devices_with(ids).into_iter().filter(|id| self.ns.fixed(*id).is_some()).collect()
    }

    /// Embedded controllers, `PNP0C09`.
    pub fn embedded_controllers(&self) -> &[PathId] {
        self.embedded.get_or_init(|| self.fixed_with(&["PNP0C09"]))
    }

    /// The one child of a device at this `_ADR`.
    pub fn child_at(&self, parent: PathId, address: u64) -> Option<PathId> {
        match self.by_address.get(&(parent, address))?[..] {
            [only] => Some(only),
            _ => None,
        }
    }

    /// No device at this `_ADR`, not even one that we are unsure about.
    pub fn is_address_free(&self, parent: PathId, address: u64) -> bool {
        !self.ns.device_paths().any(|path| {
            self.ns.parent(path) == Some(parent)
                && self.ns.child(path, b"_ADR").is_some_and(|adr| {
                    self.ns.at(adr).next().is_some()
                        && crate::aml::eval::number(self.ns, adr).is_none_or(|value| value == address)
                })
        })
    }

    /// The path is certainly free, so a new object can have it.
    pub fn is_free(&self, path: &Path) -> bool {
        self.ns.exists(path).is_no()
    }

    pub fn child_path(&self, parent: PathId, name: &Seg) -> Path {
        self.ns.path_of(parent).child(*name)
    }

    /// `\_SB.NAME`
    pub fn system_path(name: &Seg) -> Path {
        Path(vec![*b"_SB_", *name])
    }

    // --- PCI devices -------------------------------------------------------

    pub fn function_at(&self, device: u8, function: u8) -> Option<&'a PciFunction> {
        let place = PciAddress { segment: 0, bus: 0, device, function };
        self.profile.pci.iter().find(|f| f.address == Some(place))
    }

    /// The ACPI device of a PCI function: what the operating system says, checked
    /// against the tables, or else the address on the first bus.
    pub fn locate(&self, function: &PciFunction) -> Option<PathId> {
        self.locate_below(function, self.root)
    }

    fn locate_below(&self, function: &PciFunction, root: Option<PathId>) -> Option<PathId> {
        let address = |(device, function): (u8, u8)| u64::from(device) << 16 | u64::from(function);
        let told = function.acpi.as_ref().and_then(|place| {
            let start = self.ns.id(&Path::from(&place.path)).filter(|id| self.ns.fixed(*id).is_some())?;
            place.below.iter().try_fold(start, |at, step| self.child_at(at, address(*step)))
        });
        told.or_else(|| {
            let place = function.address.filter(|a| a.segment == 0 && a.bus == 0)?;
            self.child_at(root?, address((place.device, place.function)))
        })
    }

    /// The device that a PCI function without a device of its own hangs on, and its address there.
    pub fn locate_parent(&self, function: &PciFunction) -> Option<(PathId, u64)> {
        let address = |(device, function): (u8, u8)| u64::from(device) << 16 | u64::from(function);
        let told = function.acpi.as_ref().and_then(|place| {
            let start = self.ns.id(&Path::from(&place.path)).filter(|id| self.ns.fixed(*id).is_some())?;
            let (last, before) = place.below.split_last()?;
            let parent = before.iter().try_fold(start, |at, step| self.child_at(at, address(*step)))?;
            Some((parent, address(*last)))
        });
        told.or_else(|| {
            let place = function.address.filter(|a| a.segment == 0 && a.bus == 0)?;
            Some((self.root?, address((place.device, place.function))))
        })
    }

    /// The bridge to the old parts of the PC, by the place that the processor maker uses.
    pub fn lpc_function(&self) -> Option<&'a PciFunction> {
        let (vendor, device, function) = match self.cpu_vendor() {
            CpuVendor::Intel => (INTEL, 0x1f, 0),
            CpuVendor::Amd => (0x1022, 0x14, 3),
            CpuVendor::Other => return None,
        };
        let is_bridge = |f: &&PciFunction| {
            f.id.vendor == vendor && f.class.is_none_or(|class| class.base_and_sub() == 0x0601)
        };
        self.function_at(device, function).filter(is_bridge).or_else(|| {
            // An imported report has no addresses. A bridge of this class is unique.
            let mut bridges = (self.profile.pci.iter())
                .filter(|f| f.address.is_none() && f.class.is_some_and(|c| c.base_and_sub() == 0x0601));
            bridges.next().filter(is_bridge).filter(|_| bridges.next().is_none())
        })
    }

    fn find_lpc(&self, roots: &[PathId]) -> Option<Lpc> {
        let certain = |path| Lpc { path, by_name_only: false };
        if let Some(path) = self.lpc_function().and_then(|f| self.locate_below(f, None)) {
            return Some(certain(path));
        }
        let address = match self.cpu_vendor() {
            CpuVendor::Intel => Some(0x001F_0000),
            CpuVendor::Amd => Some(0x0014_0003),
            CpuVendor::Other => None,
        };
        let by_address = roots.iter().filter_map(|root| self.child_at(*root, address?)).collect();
        let mut parents: Vec<_> = (self.embedded_controllers().iter())
            .filter_map(|ec| self.ns.parent(*ec))
            .filter(|parent| self.ns.fixed(*parent).is_some_and(|node| node.kind == Kind::Device))
            .collect();
        parents.sort_unstable();
        parents.dedup();
        let names: [&Seg; 5] = [b"LPCB", b"LPC0", b"LPC_", b"SBRG", b"PX40"];
        let by_name = (roots.iter().flat_map(|root| names.map(|name| self.ns.child(*root, name))).flatten())
            .filter(|id| self.ns.fixed(*id).is_some())
            .collect();
        let single = |list: Vec<PathId>| if let [only] = list[..] { Some(only) } else { None };
        let by_name: Vec<PathId> = by_name;
        single(by_address)
            .or_else(|| single(parents))
            .map(certain)
            .or_else(|| single(by_name).map(|path| Lpc { path, by_name_only: true }))
    }

    /// The PCI id of the bridge, from the device list or from the chipset record.
    pub fn lpc_id(&self) -> Option<PciId> {
        let recorded = || self.profile.board.chipset.value().and_then(|chipset| chipset.lpc_id);
        self.lpc_function().map(|f| f.id).or_else(recorded)
    }

    /// The Intel graphics inside the processor.
    pub fn igpu(&self) -> Option<PathId> {
        let gpu = self.profile.integrated_gpu().filter(|gpu| gpu.id.vendor == INTEL)?;
        let told = self.profile.pci_function(&gpu.key).and_then(|function| self.locate(function));
        told.or_else(|| self.child_at(self.root?, 0x0002_0000))
    }

    /// The USB 3 controllers.
    pub fn xhci(&self) -> Vec<(&'a PciFunction, PathId)> {
        let is_xhci = |f: &&PciFunction| f.class.is_some_and(|class| class.0 == 0x0C_0330);
        self.profile.pci.iter().filter(is_xhci).filter_map(|f| Some((f, self.locate(f)?))).collect()
    }

    pub fn all_paths(&self) -> BTreeMap<DeviceKey, AcpiPath> {
        let place = |f: &PciFunction| Some((f.key.clone(), self.ns.acpi_path(self.locate(f)?)?));
        self.profile.pci.iter().filter_map(place).collect()
    }

    /// Touch devices on the I2C bus.
    pub fn i2c_touch_devices(&self) -> Vec<PathId> {
        self.ns.devices_with(&["PNP0C50", "ACPI0C50"])
    }

    /// The first Intel USB controller, at 00:14.0.
    pub fn main_xhci(&self) -> Option<PathId> {
        let function = self.function_at(0x14, 0).filter(|f| f.id.vendor == INTEL);
        function.and_then(|f| self.locate(f)).or_else(|| self.child_at(self.root?, 0x0014_0000))
    }

    pub fn has_member(&self, device: PathId, name: &Seg) -> Tri {
        self.ns.exists(&self.child_path(device, name))
    }
}
