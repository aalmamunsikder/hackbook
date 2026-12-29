//! Made-up PCs, downloads and a catalogue for them. No file here can start a PC.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use hackbook_build::{ConfigValidator, Host, RealHost, UnpackedPart, Verdict};
use hackbook_compat::assess_with_models;
use hackbook_config::amd::{AmdPatchIndex, EXPECTED_PATCHES};
use hackbook_config::OPENCORE_VERSION;
use hackbook_data::HardwareData;
use hackbook_fetch::maintainer::{measure_file, measure_zip, Wanted};
use hackbook_fetch::{
    Cache, Catalogue, Fetcher, Headers, Http, Reply, Request, SendError, SystemClock, UnknownSpace,
};
use hackbook_smbios::identity::MacIdentity;
use hackbook_types::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::firmware;
use crate::*;

pub fn path(text: &str) -> RelPath {
    text.parse().unwrap()
}

/// A folder for one test. It is gone afterwards.
pub struct TestFolder(pub PathBuf);

impl TestFolder {
    pub fn new() -> Self {
        // Windows writes such names with something in front that Hackbook never uses.
        let base = fs::canonicalize(std::env::temp_dir()).unwrap();
        let base = std::path::PathBuf::from(base.to_str().unwrap().trim_start_matches(r"\\?\"));
        let folder = base.join(format!("hackbook-prepare-{}-{:016x}", std::process::id(), RealHost.random()));
        fs::create_dir(&folder).unwrap();
        TestFolder(folder)
    }

    pub fn is_empty(&self) -> bool {
        fs::read_dir(&self.0).unwrap().next().is_none()
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// --- downloads -------------------------------------------------------------

type Files = BTreeMap<String, Vec<u8>>;

pub fn efi_program() -> Vec<u8> {
    let mut bytes = vec![0; 0x200];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[0x3c] = 0x80;
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    bytes[0x84..0x86].copy_from_slice(&0x8664_u16.to_le_bytes());
    bytes[0x98..0x9a].copy_from_slice(&0x20b_u16.to_le_bytes());
    bytes[0xdc] = 10;
    bytes
}

fn info_plist(kext: &Value) -> Vec<u8> {
    let text = |key: &str| kext[key].as_str().unwrap();
    let program = kext["executable"].as_str().map(|file| file.rsplit('/').next().unwrap());
    let program = program.map(|name| format!("<key>CFBundleExecutable</key><string>{name}</string>"));
    let needs = kext["libraries"].as_object().unwrap().iter();
    let needs: String = needs.map(|(id, v)| format!("<key>{id}</key><string>{}</string>", v.as_str().unwrap())).collect();
    // As in the real file: networks that nobody asked for.
    let networks = "<key>IOKitPersonalities</key><dict><key>itlwm</key><dict>\
                    <key>IOPCIMatch</key><string>0x34F08086</string><key>WiFiConfig</key><dict>\
                    <key>WiFi_1</key><dict><key>ssid</key><string>EXAMPLE NETWORK</string></dict></dict></dict></dict>";
    let networks = if text("path") == "itlwm.kext" { networks } else { "" };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
         <key>CFBundleIdentifier</key><string>{}</string><key>CFBundleVersion</key><string>{}</string>{}\
         <key>OSBundleLibraries</key><dict>{needs}</dict>{networks}</dict></plist>",
        text("identifier"),
        text("bundleVersion"),
        program.unwrap_or_default(),
    )
    .into_bytes()
}

/// Every kext that our table can choose, with the metadata of the catalogue. The programs
/// are only a few bytes.
fn kexts() -> BTreeMap<String, Vec<Value>> {
    let table: Value = serde_json::from_str(include_str!("../../../kexts/data/kexts.json")).unwrap();
    let rows = table["kexts"].as_array().unwrap();
    let short = |path: &str| path.rsplit('/').next().unwrap().trim_end_matches(".kext").to_owned();
    let identifier = |bundle: &Value| match bundle["identifier"].as_str() {
        Some(known) => known.to_owned(),
        None => format!("test.hackbook.{}", short(bundle["path"].as_str().unwrap())),
    };
    let main = |id: &str| {
        let row = rows.iter().find(|row| row["id"] == *id).unwrap();
        identifier(&row["builds"][0]["bundles"][0])
    };
    let mut all: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for row in rows {
        for build in row["builds"].as_array().unwrap() {
            let Some(component) = build["component"].as_str() else { continue };
            for (at, bundle) in build["bundles"].as_array().unwrap().iter().enumerate() {
                let place = bundle["path"].as_str().unwrap();
                let name = short(place);
                let requires = row["requires"].as_array().into_iter().flatten().map(|id| main(id.as_str().unwrap()));
                let mut needs: Vec<String> = match name.as_str() {
                    // These only need the keyboard kext in the plan.
                    "VoodooRMI" | "VoodooSMBus" => vec![],
                    "VoodooI2C" => vec!["com.alexandred.VoodooI2CServices".into(), "org.coolstar.VoodooGPIO".into()],
                    _ if at == 0 => requires.collect(),
                    _ => vec![],
                };
                needs.push("com.apple.kpi.iokit".into());
                let libraries: BTreeMap<_, _> = needs.into_iter().map(|id| (id, "1.0.0")).collect();
                let program = bundle["codeless"] != true;
                let kext = json!({
                    "path": place,
                    "identifier": identifier(bundle),
                    "bundleVersion": "1.0.0",
                    "executable": program.then(|| format!("Contents/MacOS/{name}")),
                    "libraries": libraries,
                    "pciMatches": [],
                });
                all.entry(component.to_owned()).or_default().push(kext);
            }
        }
    }
    all
}

/// A made-up file with the form of the AMD patches. Its bytes mean nothing.
fn amd_file() -> Vec<u8> {
    let patch = |min: &str, max: &str, replace: &[u8], enabled: bool| {
        let hex = |bytes: &[u8]| base64(bytes);
        format!(
            "<dict><key>Arch</key><string>x86_64</string><key>Base</key><string></string>\
             <key>Comment</key><string>made up</string><key>Count</key><integer>1</integer>\
             <key>Enabled</key><{enabled}/><key>Find</key><data>{}</data>\
             <key>Identifier</key><string>kernel</string><key>Limit</key><integer>0</integer>\
             <key>Mask</key><data></data><key>MaxKernel</key><string>{max}</string>\
             <key>MinKernel</key><string>{min}</string><key>Replace</key><data>{}</data>\
             <key>ReplaceMask</key><data></data><key>Skip</key><integer>0</integer></dict>",
            hex(&vec![0x90; replace.len()]),
            hex(replace),
        )
    };
    let mut patches = vec![
        patch("17.0.0", "18.99.99", &[0xb8, 0, 0, 0, 0, 0], true),
        patch("19.0.0", "21.99.99", &[0xba, 0, 0, 0, 0, 0], true),
        patch("22.0.0", "22.3.99", &[0xba, 0, 0, 0, 0, 0x90], true),
        patch("22.4.0", "25.99.99", &[0xba, 0, 0, 0, 0], true),
        patch("17.0.0", "25.99.99", &[1, 2, 3], true),
        patch("17.0.0", "25.99.99", &[1, 2, 4], false),
        patch("20.0.0", "25.99.99", &[1, 2, 5], false),
        patch("21.0.0", "25.99.99", &[1, 2, 6], true),
    ];
    patches.resize(EXPECTED_PATCHES, patch("17.0.0", "", &[7, 7, 7], true));
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>Kernel</key>\
         <dict><key>Patch</key><array>{}</array></dict></dict></plist>",
        patches.concat()
    )
    .into_bytes()
}

/// The same for the network patches.
fn network_file() -> Vec<u8> {
    let patch = "<dict><key>Arch</key><string>x86_64</string><key>Base</key><string>example</string>\
         <key>Comment</key><string>made up</string><key>Count</key><integer>1</integer><key>Enabled</key><false/>\
         <key>Find</key><data>AQID</data><key>Identifier</key><string>com.apple.driver.AppleEthernetAquantiaAqtion</string>\
         <key>Limit</key><integer>0</integer><key>Mask</key><data></data><key>MaxKernel</key><string>25.99.99</string>\
         <key>MinKernel</key><string>21.0.0</string><key>Replace</key><data>AQIE</data><key>ReplaceMask</key><data></data>\
         <key>Skip</key><integer>0</integer></dict>";
    format!("<plist version=\"1.0\"><dict><key>Kernel</key><dict><key>Patch</key><array>{}</array></dict></dict></plist>", patch.repeat(9)).into_bytes()
}

fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes
        .chunks(3)
        .flat_map(|part| {
            let bits = (0..3).fold(0_u32, |sum, at| sum << 8 | u32::from(*part.get(at).unwrap_or(&0)));
            let sign = move |at: usize| SIGNS[(bits >> (18 - 6 * at) & 63) as usize] as char;
            (0..4).map(move |at| if at <= part.len() { sign(at) } else { '=' })
        })
        .collect()
}

pub fn amd_index() -> AmdPatchIndex {
    let roles = ["coreCount", "coreCount", "coreCount", "coreCount", "memory", "fastMemory", "hotplug", "clocks"];
    let patch = |at: usize| json!({ "id": format!("test-{at}"), "role": roles.get(at).unwrap_or(&"other") });
    serde_json::from_value(json!({
        "about": "made up",
        "source": "made up",
        "commit": "none",
        "sha256": Sha256Hash(Sha256::digest(amd_file()).into()),
        "patches": (0..EXPECTED_PATCHES).map(patch).collect::<Vec<_>>(),
    }))
    .unwrap()
}

fn zip(files: &Files) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(format!("Release/{name}"), zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The catalogue as JSON, and the file behind each address.
pub struct Shop {
    pub catalogue: Value,
    pub files: Files,
}

/// Does what the maintainers' tool will do. Made once for all tests.
pub fn shop() -> &'static Shop {
    static SHOP: OnceLock<Shop> = OnceLock::new();
    SHOP.get_or_init(|| {
        let work = TestFolder::new();
        let mut files = Files::new();
        let mut components = Vec::new();
        let mut add = |id: &str, version: &str, download: Vec<u8>, payload: Value| {
            let file = work.0.join(format!("{id}.download"));
            fs::write(&file, &download).unwrap();
            let (size, sha256) = measure_file(&file).unwrap();
            let url = format!("https://github.com/example/{id}/releases/download/{version}/{id}");
            components.push(json!({
                "id": id,
                "displayName": id,
                "version": version,
                "origin": { "kind": "officialRelease", "repo": format!("example/{id}"), "tag": version },
                "urls": [url],
                "size": size,
                "sha256": sha256,
                "payload": payload,
                "licence": { "spdx": null, "textUrl": null, "notice": null },
            }));
            files.insert(url, download);
        };
        let archive = |id: &str, files: &Files, outputs: &[&str], kexts: &[Value]| {
            let is_dir = |output: &str| !files.contains_key(output);
            let wanted = |output: &&str| Wanted {
                nested_zip: None,
                source: path(&format!("Release/{output}")),
                output: path(output),
                is_dir: is_dir(output),
            };
            let wanted: Vec<_> = outputs.iter().map(wanted).collect();
            let (bytes, file) = (zip(files), work.0.join(format!("{id}.zip")));
            fs::write(&file, &bytes).unwrap();
            let rules = measure_zip(&file, &wanted, &work.0.join(id)).unwrap();
            (bytes, json!({ "kind": "zipArchive", "extract": rules, "kexts": kexts }))
        };

        let programs = ["BOOTx64.efi", "OpenCore.efi", "OpenRuntime.efi", "OpenCanopy.efi", "OpenHfsPlus.efi", "ResetNvramEntry.efi", "OpenShell.efi"];
        let mut opencore: Files = programs.iter().map(|name| (name.to_string(), efi_program())).collect();
        opencore.insert("ocvalidate".into(), b"made-up check program".to_vec());
        let outputs: Vec<&str> = opencore.keys().map(String::as_str).collect();
        let (bytes, payload) = archive("opencore", &opencore, &outputs, &[]);
        add("opencore", OPENCORE_VERSION, bytes, payload);
        let detailed: Files = opencore.iter().map(|(name, bytes)| (name.clone(), [bytes.as_slice(), b" with logs"].concat())).collect();
        let (bytes, payload) = archive("opencore-debug", &detailed, &outputs, &[]);
        add("opencore-debug", OPENCORE_VERSION, bytes, payload);
        for name in ["HfsPlus.efi", "HfsPlusLegacy.efi"] {
            let id = name.trim_end_matches(".efi").to_lowercase();
            let bytes = [efi_program(), name.into()].concat();
            add(&id, "1", bytes, json!({ "kind": "singleFile", "output": name }));
        }
        add("amd-vanilla", "1", amd_file(), json!({ "kind": "patchPlist", "output": "patches.plist" }));
        add("aquantia-patches", "1", network_file(), json!({ "kind": "patchPlist", "output": "aquantia.plist" }));
        // Only the helper on the stick downloads these.
        for id in ["whateverxe-graphics", "nullmoth-nvk", "oclp", "oclp-tahoe"] {
            add(id, "1", id.into(), json!({ "kind": "singleFile", "output": format!("{id}.pkg") }));
        }
        for (id, kexts) in kexts() {
            let mut files = Files::new();
            for kext in &kexts {
                let place = kext["path"].as_str().unwrap();
                files.insert(format!("{place}/Contents/Info.plist"), info_plist(kext));
                if let Some(program) = kext["executable"].as_str() {
                    files.insert(format!("{place}/{program}"), format!("made-up program {place}").into_bytes());
                }
            }
            let outputs: Vec<&str> = kexts.iter().map(|k| k["path"].as_str().unwrap()).filter(|p| !p.contains('/')).collect();
            let (bytes, payload) = archive(&id, &files, &outputs, &kexts);
            add(&id, "1.0.0", bytes, payload);
        }
        let catalogue = json!({
            "format": 1,
            "status": "published",
            "sequence": 7,
            "publishedUtc": "2026-12-22T00:00:00Z",
            "minAppVersion": "0.1.0",
            "opencoreVersion": OPENCORE_VERSION,
            "configSchema": "test",
            "components": components,
            "recovery": [],
            "revokedSha256": [],
        });
        Shop { catalogue, files }
    })
}

/// Gives out the files. It can be told to do something at each request.
pub struct Server {
    pub files: Files,
    pub on_request: Box<dyn Fn(usize) -> Result<(), SendError> + Send + Sync>,
    pub requests: Mutex<usize>,
}

impl Http for Server {
    fn send(&self, request: &Request<'_>) -> Result<Reply, SendError> {
        let number = {
            let mut requests = self.requests.lock().unwrap();
            *requests += 1;
            *requests
        };
        (self.on_request)(number)?;
        let body = self.files.get(request.url.as_str()).cloned();
        let status = if body.is_some() { 200 } else { 404 };
        Ok(Reply { status, headers: Headers::default(), body: Box::new(Cursor::new(body.unwrap_or_default())) })
    }
}

/// The internet of one test, with its cache and the folder for the result.
pub struct Net {
    pub catalogue: Catalogue,
    pub server: Server,
    pub cache: Cache,
    pub clock: SystemClock,
    pub target: TestFolder,
    pub data: TestFolder,
}

impl Net {
    pub fn new() -> Self {
        Net::with(|_| {})
    }

    /// With a change to the catalogue.
    pub fn with(change: impl FnOnce(&mut Value)) -> Self {
        let mut json = shop().catalogue.clone();
        change(&mut json);
        let data = TestFolder::new();
        Net {
            catalogue: Catalogue::parse(json.to_string().as_bytes()).unwrap(),
            server: Server { files: shop().files.clone(), on_request: Box::new(|_| Ok(())), requests: Mutex::new(0) },
            cache: Cache::open(&data.0).unwrap(),
            clock: SystemClock::default(),
            target: TestFolder::new(),
            data,
        }
    }

    pub fn fetcher(&self) -> Fetcher<'_> {
        Fetcher {
            catalogue: &self.catalogue,
            cache: &self.cache,
            http: &self.server,
            clock: &self.clock,
            space: &UnknownSpace,
        }
    }

    pub fn requests(&self) -> usize {
        *self.server.requests.lock().unwrap()
    }

    pub fn build(&self, prepared: &Prepared, run: &Run) -> Result<hackbook_build::BuildResult, Stopped> {
        let fetcher = self.fetcher();
        let workshop = Workshop {
            fetcher: &fetcher,
            host: &RealHost,
            folder: &self.target.0,
            validator: &validator,
            app_version: "0.1.0",
        };
        crate::build(prepared, &workshop, run)
    }

    /// No files are left from unpacking.
    pub fn is_tidy(&self) -> bool {
        let folder = self.data.0.join("unpacked");
        !folder.exists() || fs::read_dir(folder).unwrap().next().is_none()
    }
}

/// Stands for `ocvalidate`: its version comes with the download.
pub struct Validator(bool);

pub fn validator(opencore: &UnpackedPart) -> Box<dyn ConfigValidator> {
    let there = opencore.part.files.get(&path("ocvalidate")).is_some() && opencore.folder.join("ocvalidate").is_file();
    Box::new(Validator(there))
}

impl ConfigValidator for Validator {
    fn opencore_version(&self) -> Option<String> {
        self.0.then(|| OPENCORE_VERSION.to_owned())
    }

    fn check(&self, config: &Path) -> Verdict {
        assert!(config.is_file());
        Verdict::NoErrors
    }
}

// --- PCs -------------------------------------------------------------------

/// The real tables, but with a support list that offers everything. It says "tested" only
/// because the type asks for a record.
pub fn generous_data() -> &'static HardwareData {
    static DATA: OnceLock<HardwareData> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut data = HardwareData::bundled().unwrap().clone();
        let releases = MacRelease::ALL.into_iter();
        data.support.rows = releases
            .flat_map(|release| GpuFamily::ALL.iter().map(move |gpu| (release, *gpu)))
            .map(|(release, gpu)| SupportRow {
                platform: PlatformMatch::default(),
                gpu,
                release,
                offer: Offer::Offered,
                evidence: Evidence::HardwareTested,
                tested_on: vec!["made up for a test".into()],
            })
            .collect();
        data
    })
}

fn key(bus: u8, device: u8, function: u8) -> DeviceKey {
    DeviceKey::pci(PciAddress { segment: 0, bus, device, function })
}

/// One PC with its tables and choices, ready for a plan.
pub struct TestPc {
    pub profile: HardwareProfile,
    pub tables: PcTables,
    pub choices: Choices,
    pub data: &'static HardwareData,
    pub extras: Extras,
    pub papers: Papers,
    pub build: BuildProfile,
    pub untested_accepted: bool,
}

struct Processor {
    codename: CpuCodename,
    line: SkuLine,
    number: &'static str,
    suffix: &'static str,
    cores: u16,
    signature: (u16, u16),
}

impl TestPc {
    fn new(form: FormFactor, cpu: Processor, tables: PcTables) -> TestPc {
        let vendor = cpu.codename.vendor();
        let laptop = form == FormFactor::Laptop;
        let mut profile = HardwareProfile {
            form_factor: Fact::measured(form, "test"),
            has_internal_panel: laptop.into(),
            has_battery: laptop.into(),
            started_through_opencore: Tri::No,
            cpu: CpuInfo {
                vendor: Fact::measured(vendor, "test"),
                brand_raw: format!("Example {}{}", cpu.number, cpu.suffix),
                display_name: format!("Example {}{}", cpu.number, cpu.suffix),
                codename: Fact::measured(cpu.codename, "test"),
                segment: Fact::measured(cpu.codename.segment(), "test"),
                signature: Some(CpuSignature { family: cpu.signature.0, model: cpu.signature.1, stepping: 1 }),
                features: CpuFeatures { x86_64: Tri::Yes, sse4_2: Tri::Yes, avx2: Tri::Yes, ..Default::default() },
                sku: Some(CpuSku {
                    line: cpu.line,
                    number: cpu.number.into(),
                    prefix: None,
                    suffix: Some(cpu.suffix.to_owned()).filter(|suffix| !suffix.is_empty()),
                    version: None,
                }),
                topology: CpuTopology {
                    packages: Fact::measured(1, "test"),
                    physical_cores: Fact::measured(cpu.cores, "test"),
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        profile.firmware.boot_mode = Fact::measured(BootMode::Uefi, "test");
        profile.board.system_manufacturer = Some("Example".into());
        let mut pc = TestPc {
            profile,
            tables,
            choices: Choices {
                release: MacRelease::Sonoma,
                pinned: None,
                install_drive: Some(DeviceKey::child(&key(2, 0, 0), ChildKind::Drive, 0)),
                display: None,
                consents: Default::default(),
            },
            data: generous_data(),
            extras: Extras { amd_index: Some(amd_index()), ..Extras::default() },
            papers: Papers {
                guide: Some(b"<!doctype html><p>Start here".to_vec()),
                graphics: None,
                list: Some(b"<!doctype html><p>Try these".to_vec()),
                copy: Some(b"#!/bin/sh".to_vec()),
                app: None,
                licences: [(path("OpenCore.txt"), b"made-up licence".to_vec())].into(),
            },
            build: BuildProfile::Install,
            untested_accepted: false,
        };
        pc.function((2, 0, 0), "15B7-5006", 0x01_0802);
        pc.profile.storage.push(StorageController {
            id: Some("15B7-5006".parse().unwrap()),
            ..StorageController::new(key(2, 0, 0), StorageMode::Nvme)
        });
        pc.profile.drives.push(Drive {
            controller: Some(key(2, 0, 0)),
            bytes: Some(500_107_862_016),
            pci: Some("15B7-5006".parse().unwrap()),
            external: Tri::No,
            ..Drive::new(DeviceKey::child(&key(2, 0, 0), ChildKind::Drive, 0), "Example SSD 500GB")
        });
        pc.network(3, NetKind::Ethernet, "10EC-8168");
        pc
    }

    pub fn function(&mut self, (bus, device, function): (u8, u8, u8), id: &str, class: u32) {
        let steps = if bus == 0 { vec![(device, function)] } else { vec![(bus, 0), (device, function)] };
        let own = key(bus, device, function);
        self.profile.pci.push(PciFunction {
            address: Some(PciAddress { segment: 0, bus, device, function }),
            path: PciDevicePath::new(0, steps),
            class: Some(PciClass(class)),
            ..PciFunction::new(own, id.parse().unwrap())
        });
    }

    pub fn network(&mut self, bus: u8, kind: NetKind, id: &str) {
        let class = if kind == NetKind::Ethernet { 0x02_0000 } else { 0x02_8000 };
        self.function((bus, 0, 0), id, class);
        let device = NetworkDevice::new(key(bus, 0, 0), kind, HwId::Pci(id.parse().unwrap()));
        self.profile.network.push(NetworkDevice { name: format!("Example network {id}"), ..device });
    }

    pub fn graphics(&mut self, place: (u8, u8, u8), kind: GpuKind, id: &str) {
        self.function(place, id, 0x03_0000);
        let (own, id): (_, PciId) = (key(place.0, place.1, place.2), id.parse().unwrap());
        let facts = self.data.gpus.lookup(id).unwrap();
        self.profile.gpus.push(Gpu {
            name: "Example graphics".into(),
            kind: Fact::measured(kind, "test"),
            family: Fact::measured(facts.family, "test"),
            ..Gpu::new(own.clone(), id)
        });
        let panel = self.profile.has_internal_panel;
        let connector = if panel.is_yes() { Connector::EmbeddedDisplayPort } else { Connector::DisplayPort };
        self.profile.monitors.push(Monitor {
            gpu: Some(own),
            connector: Fact::measured(connector, "test"),
            internal_panel: panel,
            native_resolution: Fact::measured(Resolution { width: 1920, height: 1080 }, "test"),
            ..Default::default()
        });
    }

    fn sound(&mut self, place: (u8, u8, u8), controller: &str, codec: &str) {
        self.function(place, controller, 0x04_0300);
        let own = key(place.0, place.1, place.2);
        self.profile.audio.push(AudioDevice {
            key: DeviceKey::child(&own, ChildKind::Codec, 0),
            name: "Example sound chip".into(),
            bus: Bus::HdAudio,
            id: Some(HwId::Codec(codec.parse().unwrap())),
            subsystem: None,
            revision: None,
            controller: Some(own),
            role: AudioRole::AnalogueCodec,
            endpoints: vec![],
        });
    }

    fn chipset(&mut self, name: &str, class: ChipsetClass) {
        let precision = ChipsetPrecision::Exact;
        self.profile.board.chipset =
            Fact::measured(Chipset { name: name.into(), class, precision, lpc_id: None }, "test");
    }

    /// A Core i5 of the ninth generation without own graphics, and a Radeon RX 580.
    pub fn intel_desktop() -> TestPc {
        let cpu = Processor {
            codename: CpuCodename::CoffeeLakeS,
            line: SkuLine::Core,
            number: "9400",
            suffix: "F",
            cores: 6,
            signature: (6, 0x9E),
        };
        let mut pc = TestPc::new(FormFactor::Desktop, cpu, firmware::intel_desktop());
        pc.chipset("Z370", ChipsetClass::Intel300);
        pc.function((0, 0x1F, 0), "8086-A2C9", 0x06_0100);
        pc.function((0, 0x14, 0), "8086-A2AF", 0x0C_0330);
        pc.sound((0, 0x1F, 3), "8086-A2F0", "10EC-0887");
        pc.graphics((1, 0, 0), GpuKind::Discrete, "1002-67DF");
        pc
    }

    /// The Intel desktop with a second drive that crashes macOS.
    pub fn with_a_crashing_drive(own: bool) -> TestPc {
        let mut pc = TestPc { tables: firmware::intel_desktop_with_slot(own), ..TestPc::intel_desktop() };
        let id: PciId = "1344-5410".parse().unwrap();
        pc.function((5, 0, 0), "1344-5410", 0x01_0802);
        let acpi = AcpiLocation { path: "\\_SB.PCI0.RP05".parse().unwrap(), below: vec![(0, 0)] };
        pc.profile.pci.last_mut().unwrap().acpi = Some(acpi);
        pc.profile.storage.push(StorageController { id: Some(id), ..StorageController::new(key(5, 0, 0), StorageMode::Nvme) });
        pc.profile.drives.push(Drive {
            controller: Some(key(5, 0, 0)),
            bytes: Some(512_110_190_592),
            pci: Some(id),
            external: Tri::No,
            ..Drive::new(DeviceKey::child(&key(5, 0, 0), ChildKind::Drive, 0), "Example 2200S 512GB")
        });
        pc
    }

    /// A Ryzen 5 with six cores, and the same Radeon.
    pub fn amd_desktop() -> TestPc {
        let cpu = Processor {
            codename: CpuCodename::Vermeer,
            line: SkuLine::Ryzen,
            number: "5600",
            suffix: "X",
            cores: 6,
            signature: (0x19, 0x21),
        };
        let mut pc = TestPc::new(FormFactor::Desktop, cpu, firmware::amd_desktop());
        pc.chipset("B450", ChipsetClass::Amd400);
        pc.function((0, 0x14, 3), "1022-790E", 0x06_0100);
        pc.sound((9, 0, 4), "1022-1487", "10EC-0887");
        pc.graphics((1, 0, 0), GpuKind::Discrete, "1002-67DF");
        pc
    }

    pub fn ice_lake_laptop() -> TestPc {
        let cpu = Processor {
            codename: CpuCodename::IceLakeU,
            line: SkuLine::Core,
            number: "1035",
            suffix: "G4",
            cores: 4,
            signature: (6, 0x7E),
        };
        let mut pc = TestPc::new(FormFactor::Laptop, cpu, firmware::ice_lake_laptop());
        pc.chipset("Ice Lake-LP", ChipsetClass::IceLake);
        pc.function((0, 0x1F, 0), "8086-3482", 0x06_0100);
        pc.function((0, 0x14, 0), "8086-34ED", 0x0C_0330);
        pc.sound((0, 0x1F, 3), "8086-34C8", "10EC-0256");
        pc.graphics((0, 2, 0), GpuKind::Integrated, "8086-8A5A");
        pc
    }

    pub fn all() -> [(&'static str, TestPc); 3] {
        [
            ("intel", TestPc::intel_desktop()),
            ("amd", TestPc::amd_desktop()),
            ("ice lake", TestPc::ice_lake_laptop()),
        ]
    }

    // --- the way of the app --------------------------------------------------

    pub fn report(&self) -> CompatReport {
        let no_model = |plan: &ResolvedPlan| {
            let chosen = hackbook_smbios::choose_model(&self.profile, plan, self.data, None);
            chosen.err().and_then(|error| error.no_model())
        };
        assess_with_models(&self.profile, self.data, &no_model).unwrap()
    }

    pub fn select(&self) -> Result<Selected, PrepareError> {
        let report = self.report();
        crate::select(&self.selection(&report), &Run::quiet())
    }

    pub fn selection<'a>(&'a self, report: &'a CompatReport) -> Selection<'a> {
        Selection { profile: &self.profile, report, choices: &self.choices, data: self.data, model: None }
    }

    pub fn identity(&self) -> MacIdentity {
        identity(&self.select().unwrap().mac.model)
    }

    /// With files that are already here, as the preview does it.
    pub fn plan_with(&self, files: &dyn CheckedFiles, tables: &dyn AcpiTables, run: &Run) -> Result<Prepared, PrepareError> {
        let (report, identity) = (self.report(), self.identity());
        let input = PlanInput {
            selection: self.selection(&report),
            identity: &identity,
            tables,
            direct_start_confirmed: false,
            untested_accepted: self.untested_accepted,
            files,
            extras: &self.extras,
            build: self.build,
            papers: &self.papers,
        };
        crate::plan(&input, run)
    }

    pub fn plan(&self, net: &Net) -> Result<Prepared, PrepareError> {
        self.plan_as(net, &Run::quiet())
    }

    /// Gets what a plan needs, and plans.
    pub fn plan_as(&self, net: &Net, run: &Run) -> Result<Prepared, PrepareError> {
        let fetcher = net.fetcher();
        crate::fetch_for_plan(&self.select()?.resolved, &fetcher, run)?;
        self.plan_with(&fetcher, &self.tables, run)
    }
}

/// Made-up numbers of the right form.
pub fn identity(model: &MacModelId) -> MacIdentity {
    let mut random = [0; hackbook_smbios::identity::RANDOM_LEN];
    random.iter_mut().zip(1_u8..).for_each(|(byte, at)| *byte = at.wrapping_mul(37));
    MacIdentity::create(model, &random, &[]).unwrap()
}

/// Collects all events of a run.
pub fn watched() -> (Run, Arc<Mutex<Vec<StepEvent>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let to = Arc::clone(&events);
    (Run::new("test", move |event| to.lock().unwrap().push(event.clone())), events)
}
