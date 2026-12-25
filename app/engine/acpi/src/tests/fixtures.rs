//! Made-up firmware and PCs, written with our own writer.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_types::*;

use crate::aml::writer::*;
use crate::aml::{Path, Seg, Stop};
use crate::plan::{plan_with, AcpiInput};
use crate::table::{checksum, RawTable, TableSource};

pub const FIRMWARE: Maker = Maker { oem_id: *b"FAKEPC", creator_id: *b"TEST" };

/// xorshift64, so that every run is the same.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

// --- firmware --------------------------------------------------------------

pub fn p(text: &str) -> Path {
    if text == "\\" { Path::default() } else { Path::from(&text.parse::<AcpiPath>().unwrap()) }
}

pub fn fix_checksum(bytes: &mut [u8]) {
    bytes[9] = 0;
    bytes[9] = checksum(bytes).wrapping_neg();
}

pub fn dsdt(body: Vec<u8>) -> RawTable {
    let mut bytes = table(FIRMWARE, "MAIN", 1, body);
    bytes[..4].copy_from_slice(b"DSDT");
    fix_checksum(&mut bytes);
    RawTable(bytes)
}

pub fn ssdt(id: &str, body: Vec<u8>) -> RawTable {
    RawTable(table(FIRMWARE, id, 1, body))
}

pub fn madt(entries: &[(u8, bool)]) -> RawTable {
    let mut body = vec![0; 8];
    for (id, enabled) in entries {
        body.extend([0, 8, *id, *id, u8::from(*enabled), 0, 0, 0]);
    }
    let mut bytes = table(FIRMWARE, "MADT", 1, body);
    bytes[..4].copy_from_slice(b"APIC");
    fix_checksum(&mut bytes);
    RawTable(bytes)
}

pub fn adr(address: u64) -> Vec<u8> {
    name(*b"_ADR", int(address))
}

pub fn hid(id: &str) -> Vec<u8> {
    name(*b"_HID", eisa(id))
}

/// `\_SB.PCI0` with these members.
pub fn pci0(members: impl IntoIterator<Item = Vec<u8>>) -> Vec<u8> {
    let head = [hid("PNP0A08"), name(*b"_CID", eisa("PNP0A03"))];
    scope(&p("\\_SB"), device(*b"PCI0", join(head.into_iter().chain(members))))
}

pub fn lpcb(members: impl IntoIterator<Item = Vec<u8>>) -> Vec<u8> {
    device(*b"LPCB", join([adr(0x1F_0000)].into_iter().chain(members)))
}

/// A clock that works without help.
pub fn clock() -> Vec<u8> {
    device(*b"RTC_", hid("PNP0B00"))
}

/// A real embedded controller named `H_EC`.
pub fn controller(status: Option<Vec<u8>>) -> Vec<u8> {
    let resources = buffer(&[0x47, 1, 0x62, 0, 0x62, 0, 0, 1, 0x47, 1, 0x66, 0, 0x66, 0, 0, 1, 0x79, 0]);
    let members = [hid("PNP0C09"), name(*b"_CRS", resources), name(*b"_GPE", int(3))];
    device(*b"H_EC", join(members.into_iter().chain(status)))
}

pub fn constant_status(value: u64) -> Vec<u8> {
    method(*b"_STA", 0, give(int(value)))
}

pub fn processors(count: u8) -> Vec<u8> {
    let one = |n: u8| processor([b'P', b'R', b'0', b'0' + n], n, 0x1810, 6, Vec::new());
    scope(&p("\\_SB"), join((0..count).map(one)))
}

/// Processors as devices, as newer boards do it.
pub fn processor_devices(count: u8) -> Vec<u8> {
    let one = |n: u8| {
        let own: Seg = format!("C0{n:02X}").into_bytes().try_into().unwrap();
        device(own, join([name(*b"_HID", text("ACPI0007")), name(*b"_UID", int(n.into()))]))
    };
    scope(&p("\\_SB"), join((0..count).map(one)))
}

pub fn equal(left: &[u8], right: Vec<u8>) -> Vec<u8> {
    [&[0x93], left, &right].concat()
}

/// `If (STAS == when) { Return (15) } Else { Return (0) }`
pub fn status_by_switch(when_value: u64) -> Vec<u8> {
    let test = when(equal(b"STAS", int(when_value)), give(int(15)));
    method(*b"_STA", 0, join([test, otherwise(give(int(0)))]))
}

/// `OperationRegion` in main memory or elsewhere, and a `Field` on it.
pub fn region(own: Seg, space: u8, address: u64, fields: &[(Seg, usize)]) -> Vec<u8> {
    let head = [&[0x5B, 0x80][..], &own, &[space], &int(address), &int(0x100)].concat();
    let mut list = [own.to_vec(), vec![1]].concat();
    for (field, bits) in fields {
        list.extend(field);
        // A width counts nothing but itself, unlike the length of a package.
        list.extend(if *bits < 64 { vec![*bits as u8] } else { vec![0x40 | (bits & 15) as u8, (bits >> 4) as u8] });
    }
    join([head, vec![0x5B, 0x81], package_length(list.len()), list])
}

/// The two clocks of newer boards. `STAS` chooses, and 0 means the new one.
pub fn two_clocks() -> Vec<Vec<u8>> {
    let new = device(*b"AWAC", join([name(*b"_HID", text("ACPI000E")), status_by_switch(0)]));
    vec![new, device(*b"RTC_", join([hid("PNP0B00"), status_by_switch(1)]))]
}

pub fn switch() -> Vec<u8> {
    region(*b"GNVS", 0, 0x7B00_0000, &[(*b"STAS", 8)])
}

/// `If (_OSI ("text")) { Store (One, Local0) }`
pub fn asks_for(windows: &str) -> Vec<u8> {
    when([b"_OSI".to_vec(), text(windows)].concat(), vec![0x70, 0x01, 0x60])
}

// --- the PC ----------------------------------------------------------------

pub struct TestPc {
    pub tables: Vec<RawTable>,
    pub source: TableSource,
    pub confirmed: bool,
    pub asked: crate::Asked,
    pub pretend_network: Option<[u8; 6]>,
    pub profile: HardwareProfile,
    pub resolved: ResolvedPlan,
    pub model: Option<MacModelId>,
}

pub fn key(address: &str) -> DeviceKey {
    DeviceKey::pci(address.parse().unwrap())
}

pub fn function(address: &str, vendor: u16, device: u16, class: u32) -> PciFunction {
    let mut function = PciFunction::new(key(address), PciId::new(vendor, device));
    function.address = Some(address.parse().unwrap());
    function.class = Some(PciClass(class));
    function
}

impl TestPc {
    /// A desktop with a card in slot 1, a clean start and macOS 13.
    pub fn new(codename: CpuCodename, form: FormFactor, tables: Vec<RawTable>) -> TestPc {
        let mut profile = HardwareProfile {
            form_factor: Fact::measured(form, "test"),
            started_through_opencore: Tri::No,
            ..HardwareProfile::default()
        };
        profile.cpu.codename = Fact::measured(codename, "test");
        profile.cpu.vendor = Fact::measured(codename.vendor(), "test");
        let display = key("0000:01:00.0");
        let roles = BTreeMap::from([(display.clone(), GpuRole::Display)]);
        let resolved = ResolvedPlan {
            target: MacTarget::whole(MacRelease::Ventura, DarwinVersion::new(22, 6, 0)),
            offer: Offer::NotYet { reason: SupportMatrix::NOT_LISTED },
            gpu: GpuPlan { display, roles, cable_move: None },
            install_drive: key("0000:02:00.0"),
            disable: Vec::new(),
            internet: InternetPlan::NotSolved,
            pending_drive_mode_change: false,
            needs: BTreeSet::new(),
            not_working: Vec::new(),
            decisions: Vec::new(),
        };
        TestPc { tables, source: TableSource::LivePc, confirmed: false, asked: Default::default(), pretend_network: None, profile, resolved, model: None }
    }

    pub fn desktop(codename: CpuCodename, body: Vec<u8>) -> TestPc {
        TestPc::new(codename, FormFactor::Desktop, vec![dsdt(body)])
    }

    pub fn laptop(codename: CpuCodename, body: Vec<u8>) -> TestPc {
        let mut pc = TestPc::new(codename, FormFactor::Laptop, vec![dsdt(body)]);
        pc.profile.has_internal_panel = Tri::Yes;
        pc
    }

    pub fn with(mut self, function: PciFunction) -> TestPc {
        self.profile.pci.push(function);
        self
    }

    pub fn with_table(mut self, table: RawTable) -> TestPc {
        self.tables.push(table);
        self
    }

    pub fn target(mut self, release: MacRelease) -> TestPc {
        self.resolved.target = MacTarget::whole(release, DarwinVersion::new(release.darwin_major(), 6, 0));
        self
    }

    /// The bridge at 00:1f.0 with this Intel id.
    pub fn bridge(self, device: u16) -> TestPc {
        self.with(function("0000:00:1f.0", 0x8086, device, 0x06_0100))
    }

    pub fn chipset(mut self, class: ChipsetClass) -> TestPc {
        let precision = ChipsetPrecision::Exact;
        self.profile.board.chipset =
            Fact::measured(Chipset { name: "Test".into(), class, precision, lpc_id: None }, "test");
        self
    }

    pub fn board(mut self, maker: &str) -> TestPc {
        self.profile.board.board_manufacturer = Some(maker.into());
        self
    }

    /// Built-in Intel graphics that show the picture.
    pub fn igpu(mut self, family: GpuFamily) -> TestPc {
        let mut gpu = Gpu::new(key("0000:00:02.0"), PciId::new(0x8086, 0x3E9B));
        gpu.kind = Fact::measured(GpuKind::Integrated, "test");
        gpu.family = Fact::measured(family, "test");
        self.resolved.gpu.roles = BTreeMap::from([(gpu.key.clone(), GpuRole::Display)]);
        self.resolved.gpu.display = gpu.key.clone();
        self.profile.gpus.push(gpu);
        self.with(function("0000:00:02.0", 0x8086, 0x3E9B, 0x03_0000))
    }

    pub fn plan_by(&self, maker: Maker) -> AcpiPlan {
        let input = AcpiInput {
            tables: &self.tables,
            source: self.source,
            direct_start_confirmed: self.confirmed,
            profile: &self.profile,
            resolved: &self.resolved,
            model: self.model.as_ref(),
            asked: self.asked,
            pretend_network: self.pretend_network,
        };
        let plan = plan_with(&input, maker, &Stop::never());
        for table in &plan.tables {
            if table.file_name.as_str() == "SSDT-SCOPES.aml" {
                super::compare::check_moved(&self.tables, &plan);
            } else {
                super::compare::check_own_table(&table.bytes);
            }
        }
        plan
    }

    /// The plan with the header of the golden tables.
    pub fn plan(&self) -> AcpiPlan {
        self.plan_by(Maker::SAMPLE)
    }
}

pub fn result<'a>(plan: &'a AcpiPlan, rule: &str) -> &'a AcpiResult {
    plan.results.iter().find(|result| result.rule.as_str() == rule).unwrap()
}

pub fn outcome(plan: &AcpiPlan, rule: &str) -> AcpiOutcome {
    result(plan, rule).outcome
}

pub fn notice<'a>(plan: &'a AcpiPlan, rule: &str) -> Option<&'a str> {
    result(plan, rule).notice.as_ref().map(|notice| notice.key.as_str())
}

/// The tables without `SSDT-` and `.aml`, in order.
pub fn files(plan: &AcpiPlan) -> Vec<&str> {
    let short = |name: &'_ str| name.trim_start_matches("SSDT-").trim_end_matches(".aml").len();
    plan.tables
        .iter()
        .map(|table| {
            let name = table.file_name.as_str();
            &name[5..5 + short(name)]
        })
        .collect()
}

pub fn bytes<'a>(plan: &'a AcpiPlan, file: &str) -> &'a [u8] {
    let name = format!("SSDT-{file}.aml");
    &plan.tables.iter().find(|table| table.file_name.as_str() == name).unwrap().bytes
}

pub fn contains(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

/// SHA-256, only to compare with the values in the spec.
pub fn sha256(data: &[u8]) -> String {
    let primes = (2u64..).filter(|n| (2..*n).take_while(|d| d * d <= *n).all(|d| n % d != 0));
    let primes: Vec<u64> = primes.take(64).collect();
    // The first 32 bits after the point of a root, worked out with whole numbers.
    let root = |prime: u64, cube: bool| {
        let fits = |x: u128| {
            if cube { x * x * x <= u128::from(prime) << 96 } else { x * x <= u128::from(prime) << 64 }
        };
        let value = (0..40).rev().fold(0u128, |sum, bit| if fits(sum | 1 << bit) { sum | 1 << bit } else { sum });
        value as u32
    };
    let k: Vec<u32> = primes.iter().map(|prime| root(*prime, true)).collect();
    let mut state: Vec<u32> = primes.iter().take(8).map(|prime| root(*prime, false)).collect();
    let mut padded = data.to_vec();
    padded.push(0x80);
    padded.resize(padded.len().next_multiple_of(64), 0);
    if (data.len() + 9).next_multiple_of(64) > padded.len() {
        padded.resize(padded.len() + 64, 0);
    }
    let end = padded.len();
    padded[end - 8..].copy_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    for block in padded.chunks(64) {
        let mut w: Vec<u32> = block.chunks(4).map(|b| u32::from_be_bytes(b.try_into().unwrap())).collect();
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ w[i - 15] >> 3;
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ w[i - 2] >> 10;
            w.push(w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1));
        }
        let mut v = state.clone();
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let choice = v[4] & v[5] ^ !v[4] & v[6];
            let one = v[7].wrapping_add(s1).wrapping_add(choice).wrapping_add(k[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let two = s0.wrapping_add(v[0] & v[1] ^ v[0] & v[2] ^ v[1] & v[2]);
            v.rotate_right(1);
            v[4] = v[4].wrapping_add(one);
            v[0] = one.wrapping_add(two);
        }
        state.iter_mut().zip(v).for_each(|(sum, value)| *sum = sum.wrapping_add(value));
    }
    state.iter().map(|word| format!("{word:08x}")).collect()
}

#[test]
fn sha256_gives_the_published_values() {
    assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    let long = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    assert_eq!(sha256(long), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
}
