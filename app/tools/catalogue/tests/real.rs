//! `sources.json`, the bundled catalogue, the AMD list and our other tables fit together.
//! Tests that need the real downloads are skipped, and say so, if nobody has run the tool on
//! this computer.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::PathBuf;

use hackbook_catalogue_tool::{Limits, Sources, State};
use hackbook_config::amd::{AmdPatchIndex, AmdPatchRole, AmdPatches};
use hackbook_config::plist::{self, Value};
use hackbook_config::schema::differences_from_sample;
use hackbook_fetch::maintainer::measure_file;
use hackbook_fetch::{
    Cache, Cancel, Catalogue, CatalogueStatus, Component, Fetcher, KextInfo, NoProgress, OsType, Payload, RecoveryRow,
    SystemClock, UnknownSpace, UreqHttp,
};
use hackbook_kexts::plist::Plist;
use hackbook_kexts::{check_catalogue, BundleMeta, KextCatalogue};
use hackbook_types::MacRelease;

const SOURCES: &[u8] = include_bytes!("../../../engine/fetch/catalogue/sources.json");
/// The kexts of our table that nobody can download, and why. If there is a good source one
/// day, the kext goes into `sources.json` and its line goes away.
const NO_SOURCE: [(&str, &str); 1] = [(
    "realtekrtl8100",
    "Its author closed the project without a release. The copies elsewhere can't be compared with an original.",
)];
const KEXT_TABLE: &str = include_str!("../../../engine/kexts/data/kexts.json");

fn component(id: &str) -> Component {
    Catalogue::bundled().unwrap().component(&id.parse().unwrap()).unwrap().clone()
}

fn kexts() -> BTreeMap<String, KextInfo> {
    let mut found = BTreeMap::new();
    for item in &Catalogue::bundled().unwrap().components {
        if let Payload::ZipArchive { kexts, .. } = &item.payload {
            found.extend(kexts.iter().map(|kext| (format!("{}: {}", item.id, kext.path), kext.clone())));
        }
    }
    found
}

fn component_kext(id: &str, path: &str) -> KextInfo {
    let Payload::ZipArchive { kexts, .. } = component(id).payload else { panic!("{id}") };
    kexts.into_iter().find(|kext| kext.path.as_str() == path).unwrap()
}

const SOUND_TABLE: &str = include_str!("../../../engine/data/tables/audio_codecs.json");
const SOUND_SOURCE: &str = include_str!("../../../engine/data/sources/apple_alc_extract.json");

/// Where the tool has put its downloads.
fn data() -> PathBuf {
    let data = std::env::var_os("HACKBOOK_DATA").map(PathBuf::from);
    data.unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/hackbook-data").into())
}

/// The real download, or `None` if it is not here.
fn download(id: &str) -> Option<PathBuf> {
    let item = component(id);
    let name = item.sha256.to_string();
    let path = data().join("cache/blobs").join(&name[..2]).join(&name);
    if !path.exists() {
        eprintln!("SKIPPED: the download {id} is not here. Run the catalogue tool first.");
        return None;
    }
    assert_eq!(measure_file(&path).unwrap(), (item.size, item.sha256));
    Some(path)
}

#[test]
fn the_catalogue_is_made_from_the_sources() {
    let sources = Sources::read(SOURCES).unwrap();
    let catalogue = Catalogue::bundled().unwrap();
    assert_eq!(catalogue.status, CatalogueStatus::Published);
    let wanted: Vec<_> = sources
        .downloads
        .iter()
        .filter(|item| item.state == State::Measure)
        .map(|item| (&item.id, &item.version, vec![item.from.url().unwrap()], item.from.origin()))
        .collect();
    let there: Vec<_> =
        catalogue.components.iter().map(|i| (&i.id, &i.version, i.urls.clone(), i.origin.clone())).collect();
    assert_eq!(wanted, there);
    // Nobody has reviewed a licence yet.
    assert!(catalogue.components.iter().all(|item| !item.licence.may_mirror));
    // The config crate writes for exactly this OpenCore.
    assert_eq!(catalogue.config_schema, hackbook_config::OPENCORE_VERSION);
    assert_eq!(catalogue.opencore_version, hackbook_config::OPENCORE_VERSION);
}

/// One text file of OpenCore's own download.
fn macrecovery(name: &str) -> Option<String> {
    let mut zip = zip::ZipArchive::new(fs::File::open(download("opencore")?).unwrap()).unwrap();
    let mut text = String::new();
    zip.by_name(&format!("Utilities/macrecovery/{name}")).unwrap().read_to_string(&mut text).unwrap();
    Some(text)
}

#[test]
fn the_questions_to_apple_are_those_of_opencore() {
    let rows = Sources::read(SOURCES).unwrap().recovery;
    let real = Catalogue::bundled().unwrap().recovery.clone();
    let asked: Vec<_> = real.iter().map(|row| RecoveryRow { seen: None, ..row.clone() }).collect();
    assert_eq!(asked, rows);
    assert_eq!(rows.iter().map(|row| row.macos).collect::<Vec<_>>(), MacRelease::ALL);
    // Nine questions, nine different images.
    assert_eq!(real.iter().map(|row| row.seen.as_ref().unwrap().chunklist_sha256).collect::<BTreeSet<_>>().len(), 9);

    let (Some(urls), Some(boards)) = (macrecovery("recovery_urls.txt"), macrecovery("boards.json")) else { return };
    let boards: BTreeMap<String, String> = serde_json::from_str(&boards).unwrap();
    for row in rows {
        let name = row.macos.name();
        let part = urls.split("\n\n").find(|part| part.lines().next().unwrap().trim_end_matches(':') == name).unwrap();
        let os = if row.os_type == OsType::Latest { " -os latest" } else { "" };
        let line = format!("./macrecovery.py -b {} -m {}{os} download", row.board_id, row.mlb);
        assert!(part.lines().any(|other| other == line), "{name}: {line}");
        // Without a product code, Apple gives the newest macOS for the board. This is what
        // OpenCore says about it, not what is in the image (rule R9).
        if row.mlb.bytes().all(|b| b == b'0') {
            let newest = &boards[&row.board_id];
            let version = row.macos.version();
            let own = if version.major == 10 { format!("10.{}.", version.minor) } else { format!("{}.", version.major) };
            assert!(newest.starts_with(&own), "{name}: {newest}");
        }
    }
}

#[test]
fn every_kext_of_the_table_is_what_the_table_says() {
    let table: serde_json::Value = serde_json::from_str(KEXT_TABLE).unwrap();
    let (real, mut named) = (kexts(), BTreeSet::new());
    let catalogue = Catalogue::bundled().unwrap();
    for build in table["kexts"].as_array().unwrap().iter().flat_map(|kext| kext["builds"].as_array().unwrap()) {
        let Some(id) = build["component"].as_str() else { continue };
        if catalogue.component(&id.parse().unwrap()).is_none() {
            continue;
        }
        for bundle in build["bundles"].as_array().unwrap() {
            let key = format!("{id}: {}", bundle["path"].as_str().unwrap());
            let kext = real.get(&key).unwrap_or_else(|| panic!("{key} is not in the download"));
            assert!(bundle["identifier"].is_null() || bundle["identifier"] == kext.identifier.as_str(), "{key}");
            assert_eq!(bundle["codeless"].as_bool().unwrap_or(false), kext.executable.is_none(), "{key}");
            named.insert(key);
        }
    }
    assert_eq!(real.into_keys().collect::<BTreeSet<_>>(), named);
}

/// A kext without a download would stop the build for every PC that needs it.
#[test]
fn every_kext_of_the_table_can_be_downloaded() {
    let table: serde_json::Value = serde_json::from_str(KEXT_TABLE).unwrap();
    let catalogue = Catalogue::bundled().unwrap();
    let there = |id: &str| catalogue.component(&id.parse().unwrap()).is_some();
    let builds = table["kexts"].as_array().unwrap().iter().flat_map(|kext| kext["builds"].as_array().unwrap());
    let missing: BTreeSet<_> = builds.filter_map(|build| build["component"].as_str()).filter(|id| !there(id)).collect();
    assert_eq!(missing, NO_SOURCE.iter().map(|(id, _)| *id).collect());
    assert!(NO_SOURCE.iter().all(|(_, why)| !why.is_empty()));
}

/// On an older macOS than its Info.plist allows, a kext stays off without a word.
#[test]
fn no_kext_is_planned_for_a_macos_that_it_refuses() {
    let limits = Limits::bundled().unwrap();
    for item in &Catalogue::bundled().unwrap().components {
        let Payload::ZipArchive { kexts, .. } = &item.payload else { continue };
        kexts.iter().try_for_each(|kext| limits.check(&item.id, kext)).unwrap();
    }
    // What the tool has read in the files.
    let lowest = |id, path| component_kext(id, path).lowest_kernel.map(|kernel| kernel.to_string());
    assert_eq!(lowest("realtekrtl8111", "RealtekRTL8111.kext").as_deref(), Some("18.0.0"));
    assert_eq!(lowest("realtekrtl8111-high-sierra", "RealtekRTL8111-HighSierra.kext").as_deref(), Some("8.10.0"));
    assert_eq!(lowest("intelmausiethernet", "IntelMausiEthernet.kext").as_deref(), Some("19.0.0"));
}

/// The planner's own check finds nothing but the kexts that have no source.
#[test]
fn the_planner_accepts_the_catalogue() {
    let mut bundles = Vec::new();
    for item in Catalogue::bundled().unwrap().components.clone() {
        let Payload::ZipArchive { kexts, .. } = item.payload else { continue };
        bundles.extend(kexts.into_iter().map(|kext| BundleMeta {
            component: item.id.clone(),
            path: kext.path,
            identifier: kext.identifier,
            version: kext.bundle_version,
            plist: "Contents/Info.plist".parse().unwrap(),
            executable: kext.executable,
            libraries: kext.libraries,
            pci: kext.pci_matches.iter().map(|entry| entry.parse().unwrap()).collect(),
        }));
    }
    let problems = check_catalogue(&KextCatalogue { bundles }).unwrap();
    assert_eq!(problems, ["RealtekRTL8100.kext: not in the catalogue"]);
}

#[test]
fn the_list_of_amd_patches_is_for_the_pinned_file() {
    let index = AmdPatchIndex::bundled().unwrap();
    let item = component("amd-vanilla");
    assert_eq!(index.sha256, item.sha256);
    assert!(item.urls[0].as_str().contains(&index.commit));

    let Some(path) = download("amd-vanilla") else { return };
    let bytes = fs::read(path).unwrap();
    AmdPatches::read(&bytes, index.sha256, &index).unwrap();
    // For the review of the list only: the app never looks at the comments.
    let file = plist::read(&bytes).unwrap();
    let list = file.at(&["Kernel", "Patch"]).and_then(Value::as_array).unwrap();
    for (patch, own) in list.iter().zip(&index.patches) {
        let Some(Value::Text(comment)) = patch.at(&["Comment"]) else { panic!("{}", own.id) };
        let expected = match comment {
            c if c.contains("cpuid_cores_per_package") => AmdPatchRole::CoreCount,
            c if c.contains("IOPCIIsHotplugPort") => AmdPatchRole::Hotplug,
            c if c.contains("_mtrr_update_action") && c.starts_with("Shaneee") => AmdPatchRole::FastMemory,
            c if c.contains("_mtrr_update_action") => AmdPatchRole::Memory,
            _ => AmdPatchRole::Other,
        };
        assert_eq!(own.role, expected, "{}: {comment}", own.id);
    }
}

/// With the files in the cache, a build needs no internet, and every tree hash is right.
#[test]
fn the_app_finds_and_unpacks_every_download() {
    let catalogue = Catalogue::bundled().unwrap();
    let ids: BTreeSet<_> = catalogue.components.iter().map(|item| item.id.clone()).collect();
    if ids.iter().any(|id| download(id.as_str()).is_none()) {
        return;
    }
    let cache = match Cache::open(&data()) {
        Ok(cache) => cache,
        Err(error) => return eprintln!("SKIPPED: {error}"),
    };
    let (http, clock) = (UreqHttp::new("0.1.0".parse().unwrap()), SystemClock::default());
    let fetcher = Fetcher { catalogue: &catalogue, cache: &cache, http: &http, clock: &clock, space: &UnknownSpace };
    // Nothing is missing, so the next step does not use the network.
    assert!(fetcher.missing(&ids).unwrap().is_empty());
    assert_eq!(fetcher.fetch(&ids, &NoProgress, &Cancel::new()).unwrap().downloaded, 0);

    let build = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("unpacked-{}", std::process::id()));
    fs::create_dir(&build).unwrap();
    let result: Result<Vec<_>, _> =
        ids.iter().map(|id| fetcher.unpack(id, &build, &NoProgress, &Cancel::new())).collect();
    fs::remove_dir_all(&build).unwrap();
    assert!(result.unwrap().iter().all(|unpacked| !unpacked.files.entries().is_empty()));
}

/// Our settings have the names and types of the real `Sample.plist`.
#[test]
fn the_settings_are_those_of_the_real_opencore() {
    let Some(path) = download("opencore") else { return };
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut sample = Vec::new();
    zip.by_name("Docs/Sample.plist").unwrap().read_to_end(&mut sample).unwrap();
    let mut found = differences_from_sample(&plist::read(&sample).unwrap());
    // Optional: OpenCore has this part only in `SampleCustom.plist`.
    found.retain(|difference| difference.path != "Misc/Serial/Custom");
    assert_eq!(found, []);
}

/// Numbers in a program, the lowest byte first.
fn at(program: &[u8], place: u64, bytes: usize) -> u64 {
    let place = usize::try_from(place).unwrap();
    program.get(place..place + bytes).map_or(0, |part| part.iter().rev().fold(0, |all, byte| all << 8 | u64::from(*byte)))
}

/// Revisions, layouts and platforms of one sound chip.
type SoundChip = [BTreeSet<u64>; 3];

/// The lists in the program of AppleALC (`VendorModInfo`, `CodecModInfo` and `File` in its
/// `kern_resources.hpp`). In this program an address is also the place in the file.
fn sound_chips(program: &[u8], vendor: u64) -> BTreeMap<String, SoundChip> {
    // Name, vendor, first chip, number of chips.
    let vendors = (0..u64::try_from(program.len()).unwrap()).step_by(8).filter(|row| at(program, row + 8, 8) == vendor);
    let vendors = vendors.map(|row| (at(program, row + 16, 8), at(program, row + 24, 8)));
    let vendors: Vec<_> = vendors.filter(|(first, count)| *first > 0x1000 && first % 8 == 0 && (1..200).contains(count)).collect();
    let [(first, count)] = vendors[..] else { panic!("{vendor:04X}: {} lists", vendors.len()) };
    let mut chips = BTreeMap::new();
    for chip in (0..count).map(|number| first + number * 80) {
        let field = |number: u64| at(program, chip + number * 8, 8);
        let list = |number, size: u64, inside| (0..field(number + 1)).map(|row| at(program, field(number) + row * size + inside, 4)).collect();
        // AppleALC takes the first of two entries for one chip.
        chips.entry(format!("{vendor:04X}-{:04X}", field(1) & 0xFFFF)).or_insert([list(2, 4, 0), list(6, 24, 20), list(4, 24, 20)]);
    }
    chips
}

/// With a number that the kext doesn't have for this chip, there is no sound.
#[test]
fn every_sound_layout_is_in_the_real_kext() {
    let [table, source]: [serde_json::Value; 2] = [SOUND_TABLE, SOUND_SOURCE].map(|text| serde_json::from_str(text).unwrap());
    let ids = |rows: &serde_json::Value, id: &dyn Fn(&serde_json::Value) -> u64| rows.as_array().unwrap().iter().map(id).collect::<BTreeSet<_>>();
    let Some(path) = download("applealc") else { return };
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut read = |name: &str| {
        let mut bytes = Vec::new();
        zip.by_name(&format!("AppleALC.kext/Contents/{name}")).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let info = Plist::read(&read("Info.plist")).unwrap();
    let mut pins: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    for part in info.get("IOKitPersonalities").and_then(Plist::dict).unwrap() {
        let Some(Plist::Array(rows)) = part.1.get("HDAConfigDefault") else { continue };
        for row in rows {
            let [Some(Plist::Integer(chip)), Some(Plist::Integer(layout))] = ["CodecID", "LayoutID"].map(|key| row.get(key)) else { panic!() };
            pins.entry(format!("{:04X}-{:04X}", chip >> 16, chip & 0xFFFF)).or_default().insert((*layout).try_into().unwrap());
        }
    }
    // The program has one part for old PCs and one for these.
    let both = read("MacOS/AppleALC");
    let big = |place: usize| u32::from_be_bytes(both[place..place + 4].try_into().unwrap()) as usize;
    let part = (0..big(4)).map(|number| 8 + number * 20).find(|part| big(*part) == 0x0100_0007).unwrap();
    let program = &both[big(part + 8)..][..big(part + 12)];
    let vendors: BTreeSet<_> = pins.keys().map(|chip| u64::from_str_radix(&chip[..4], 16).unwrap()).collect();
    let real: BTreeMap<_, _> = vendors.into_iter().flat_map(|vendor| sound_chips(program, vendor)).collect();

    let (table, source) = (table["data"].as_object().unwrap(), source["chips"].as_object().unwrap());
    let names = |all: Vec<&String>| all.into_iter().cloned().collect::<BTreeSet<_>>();
    assert_eq!(names(table.keys().collect()), names(real.keys().collect()));
    assert_eq!(names(source.keys().collect()), names(real.keys().collect()));
    for (chip, [revisions, layouts, platforms]) in &real {
        let own = &source[chip];
        assert_eq!(ids(&own["revisions"], &|id| u64::from_str_radix(id.as_str().unwrap(), 16).unwrap()), *revisions, "{chip}");
        assert_eq!(ids(&own["layouts"], &|id| id.as_u64().unwrap()), *layouts, "{chip}");
        let complete: BTreeSet<_> = pins[chip].iter().filter(|id| layouts.contains(id) && platforms.contains(id)).copied().collect();
        assert_eq!(ids(&table[chip], &|row| row["id"].as_u64().unwrap()), complete, "{chip}");
    }

    // On macOS 26 the numbers go to SimpleHDA instead, which brings a copy of these layouts.
    let Some(path) = download("simplehda") else { return };
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let list = zip.file_names().find(|name| name.ends_with("/ALCManifest.json")).unwrap().to_owned();
    let list: serde_json::Value = serde_json::from_reader(zip.by_name(&list).unwrap()).unwrap();
    for (chip, rows) in table {
        let number = u64::from_str_radix(&chip[5..], 16).unwrap();
        let folder = &list["codecs"].as_array().unwrap().iter().find(|codec| codec["codec"] == number).unwrap()["directory"];
        for row in rows.as_array().unwrap() {
            for kind in ["Layouts", "Platforms"] {
                let same = |file: &&serde_json::Value| file["codec"] == *folder && file["kind"] == kind && file["layout"] == row["id"];
                assert!(list["resources"].as_array().unwrap().iter().any(|file| same(&file)), "{chip}: {}", row["id"]);
            }
        }
    }
}

/// The start menu gets everything without which OpenCore shows only words.
#[test]
fn the_start_menu_has_every_file_that_it_needs() {
    let outputs: BTreeSet<_> = Catalogue::bundled().unwrap().components.iter()
        .filter_map(|item| if let Payload::SingleFile { output } = &item.payload { Some(output.as_str().to_owned()) } else { None })
        .collect();
    let folder = hackbook_config::MENU_THEME.replace('\\', "/");
    for name in hackbook_build::MENU_PICTURES {
        assert!(outputs.contains(&format!("Resources/Image/{folder}/{name}.icns")), "{name}");
    }
    for name in ["Font_1x.bin", "Font_1x.png", "Font_2x.bin", "Font_2x.png"] {
        assert!(outputs.contains(&format!("Resources/Font/{name}")), "{name}");
    }
}

/// The two builds of OpenCore are of one version, and the one for start logs is the one that writes every step.
#[test]
fn the_build_for_start_logs_writes_every_step() {
    assert_eq!(component(hackbook_config::OPENCORE).version, component(hackbook_config::OPENCORE_WITH_LOGS).version);
    for (id, kind) in [(hackbook_config::OPENCORE, "REL-XXX-"), (hackbook_config::OPENCORE_WITH_LOGS, "DBG-XXX-")] {
        let Some(path) = download(id) else { return };
        let (mut zip, mut program) = (zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap(), Vec::new());
        zip.by_name("X64/EFI/OC/OpenCore.efi").unwrap().read_to_end(&mut program).unwrap();
        assert!(program.windows(kind.len()).any(|bytes| bytes == kind.as_bytes()), "{id} is not {kind}");
    }
}
