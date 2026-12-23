//! 04, section 7.3: the parts on their own.

use super::*;
use crate::table::KextRow;
use MacRelease::*;

fn rank(board: (&str, &str), laptop: bool, codec: &str) -> Vec<u16> {
    let board = Pc::desktop(Ventura).board(board.0, board.1).profile.board;
    rank_layouts(&data().codecs[&pci(codec)], &board, laptop).iter().map(|layout| layout.id).collect()
}

/// 00, C04: one function, one answer. U18, U19 and test T-13 of 05.
#[test]
fn sound_layouts() {
    let alc897 = |maker, model| rank((maker, model), false, "10EC-0897");
    // Nothing known: only the known author stands out, and the laptop layout is last.
    let unknown = alc897("Example Inc.", "X100");
    assert_eq!(unknown, [99, 11, 12, 66, 97, 22]);
    assert!((0..100).all(|_| alc897("Example Inc.", "X100") == unknown));
    assert_eq!(alc897("ASUSTeK COMPUTER INC.", "PRIME B460M-K")[0], 66);
    assert_eq!(alc897("ASUSTeK COMPUTER INC.", "ASUS TUF GAMING B560M-PLUS")[0], 97);
    // "Gaming" alone names no board.
    assert_eq!(alc897("Gigabyte Technology Co., Ltd.", "Z590 GAMING X")[0], 12);
    assert_eq!(rank(("LENOVO", "ThinkPad E490"), true, "10EC-0257"), [18, 11]);
    // Layout 0 counts, and the double one appears once.
    assert_eq!(rank(("", ""), false, "1102-0011"), [3, 0]);
}

#[test]
fn the_sound_plan() {
    let mut pc = Pc::desktop(Ventura).board("ASUS", "PRIME B460M-K").sound("10EC-0897");
    let audio = pc.plan().audio.unwrap();
    assert_eq!((audio.layout, audio.source), (66, ChoiceSource::Automatic));
    assert_eq!(audio.controller, Some(key("pci:0000:00:1f.3")));
    assert!(audio.alternatives.len() == 5 && !audio.alternatives.contains(&66));
    assert!(audio.evidence < Evidence::Verified);
    pc.choices.audio_layout = Some(12);
    let audio = pc.plan().audio.unwrap();
    assert_eq!((audio.layout, audio.source, audio.alternatives[0]), (12, ChoiceSource::UserOverride, 66));
    // A layout that the chip doesn't have.
    pc.choices.audio_layout = Some(500);
    let plan = pc.plan();
    assert_eq!(plan.audio.as_ref().unwrap().layout, 66);
    assert!(notices(&plan).contains(&"audioLayoutNotThere"));

    // The chip with the speakers wins over the first one. HDMI never counts.
    let mut pc = Pc::laptop(Ventura).sound("10EC-0897").sound("10EC-0257");
    pc.profile.audio[1].endpoints.push(AudioEndpoint::Speaker);
    assert_eq!(pc.plan().audio.unwrap().codec, pci("10EC-0257"));
    pc.profile.audio.iter_mut().for_each(|chip| chip.role = AudioRole::DisplayAudio);
    assert!(pc.plan().audio.is_none() && !has(&pc.plan(), "AppleALC"));
    let plan = Pc::desktop(Ventura).sound("10EC-FFFF").plan();
    assert!(!has(&plan, "AppleALC") && notices(&plan).contains(&"audioUnknown"));
}

/// Without this, the person would try one layout after another, and none of them can work.
#[test]
fn a_sound_chip_in_another_version_gets_no_driver() {
    let with = |revision| {
        let mut pc = Pc::laptop(Ventura).sound("10EC-0897");
        pc.profile.audio[0].revision = Some(revision);
        pc
    };
    let plan = with(0x10_0300).plan();
    assert!(plan.audio.is_none() && !has(&plan, "AppleALC"));
    assert!(notices(&plan).contains(&"audioVersionNo") && !notices(&plan).contains(&"audioTry"));
    assert!(with(0x10_0402).plan().audio.is_some());
    // The chip that the driver takes wins, even over one with speakers.
    let mut two = with(0x10_0300).sound("10EC-0257");
    two.profile.audio[0].endpoints.push(AudioEndpoint::Speaker);
    let plan = two.plan();
    assert_eq!(plan.audio.as_ref().unwrap().codec, pci("10EC-0257"));
    assert!(!notices(&plan).contains(&"audioVersionNo"));
}

#[test]
fn pci_matches() {
    let one: PciMatch = "0x43a014e4".parse().unwrap(); // U4
    assert!(one.matches(pci("14E4-43A0")) && !one.matches(pci("43A0-14E4")));
    let all: PciMatch = "0x00008086&0x0000ffff".parse().unwrap(); // U5
    assert!(all.matches(pci("8086-A0F0")) && !all.matches(pci("10EC-8168")));
    assert_eq!((one.to_string(), all.to_string()), ("0x43a014e4".into(), "0x00008086&0x0000ffff".into()));
    for bad in ["", "43a014e4", "0x", "0x123456789", "0x+1", "0x1&"] {
        assert!(bad.parse::<PciMatch>().is_err(), "{bad}");
    }
}

/// Changes the made-up metadata of one bundle.
fn change(pc: &mut Pc, bundle: &str, change: impl Fn(&mut BundleMeta)) {
    let bundles = pc.catalogue.bundles.iter_mut();
    let found: Vec<_> = bundles.filter(|meta| file_name(meta.path.as_str()) == bundle).collect();
    assert!(!found.is_empty());
    found.into_iter().for_each(change);
}

#[test]
fn mistakes_in_the_catalogue_stop_the_plan() {
    let pc = || Pc::desktop(Ventura);
    let mut missing = pc(); // U7
    change(&mut missing, "SMCSuperIO", |meta| {
        meta.libraries.insert("org.example.Missing".into(), "1".into());
    });
    let expected = KextError::DependencyMissing { name: "SMCSuperIO.kext".into(), needs: "org.example.Missing".into() };
    assert_eq!(missing.try_plan(), Err(expected));

    let mut circle = pc(); // U10
    change(&mut circle, "Lilu", |meta| {
        meta.libraries.insert("as.vit9696.VirtualSMC".into(), "1".into());
    });
    // Only the two that wait for each other, not everything behind them.
    let expected = KextError::OrderCycle(vec!["Lilu.kext".into(), "VirtualSMC.kext".into()]);
    assert_eq!(circle.try_plan(), Err(expected));

    let mut no_code = pc();
    change(&mut no_code, "Lilu", |meta| meta.executable = None);
    assert!(matches!(no_code.try_plan(), Err(KextError::Broken { .. })));
    let mut other = pc();
    change(&mut other, "Lilu", |meta| meta.identifier = "org.example.Other".into());
    assert!(matches!(other.try_plan(), Err(KextError::Broken { .. })));

    let mut twice = pc();
    change(&mut twice, "SMCSuperIO", |meta| meta.identifier = "test.hackbook.SMCProcessor".into());
    assert!(matches!(twice.try_plan(), Err(KextError::Invalid { .. })));
    // U14: together longer than 180 characters.
    let mut long = pc();
    change(&mut long, "Lilu", |meta| meta.executable = Some(path(&format!("Contents/MacOS/{}", "a".repeat(170)))));
    assert!(matches!(long.try_plan(), Err(KextError::Invalid { .. })));
    assert_eq!(long.try_plan().unwrap_err().message().severity, Severity::Blocker);
}

/// U8 and U9: two builds of one kext, side by side.
#[test]
fn equal_identifiers_need_separate_versions() {
    use crate::order::{check_result, sort, Node};
    use std::borrow::Cow;

    let table = Table::bundled().unwrap();
    let row: &KextRow = table.row(&kext("AirportItlwm")).unwrap();
    let pc = Pc::desktop(Sonoma).net(3, NetKind::WiFi, "8086-02F0");
    let input = pc.input();
    let facts = crate::facts::Facts::new(&input, table);
    let picks = crate::choose::choose(&facts, true).unwrap();
    let pick = picks.get(&row.id).unwrap();
    let node = |build: usize, kernel| {
        let (build, bundle) = (&row.builds[build], &row.builds[build].bundles[0]);
        let meta = pc.catalogue.get(build.component.as_ref().unwrap(), &bundle.path).unwrap();
        Node { key: (1, 0), pick, bundle, component: None, meta: Cow::Borrowed(meta), kernel }
    };
    let check = |second| {
        let nodes = vec![node(3, range("23.0.0", "23.3.99")), node(4, range(second, "23.99.99"))];
        check_result(&sort(nodes)?)
    };
    assert_eq!(check("23.4.0"), Ok(()));
    assert!(check("23.3.0").is_err());
}

#[test]
fn a_dependency_narrows_the_version_limits() {
    // The keyboard kext links to a kext that starts at macOS 11.
    let mut pc = Pc::desktop(Ventura).nvme();
    change(&mut pc, "NVMeFix", |meta| {
        meta.libraries.insert("as.vit9696.Lilu".into(), "1".into());
    });
    change(&mut pc, "USBToolBox", |meta| {
        meta.libraries.insert("test.hackbook.NVMeFix".into(), "1".into());
    });
    let plan = pc.plan();
    assert_eq!(find(&plan, "USBToolBox").kernel, range("18.0.0", ""));
    // And onwards to what depends on that one.
    assert_eq!(find(&plan, "UTBDefault").kernel, range("18.0.0", ""));
}

#[test]
fn the_table_is_checked() {
    let json = include_str!("../../data/kexts.json");
    assert!(Table::read(json).is_ok());
    let changed = |from: &str, to: &str| {
        assert!(json.contains(from), "{from}");
        Table::read(&json.replacen(from, to, 1)).is_err()
    };
    assert!(changed("\"order\": 20", "\"order\": 10"));
    assert!(changed("\"requires\": [\"Lilu\"]", "\"requires\": [\"VirtualSMC\"]"));
    assert!(changed("\"requires\": [\"Lilu\"]", "\"requires\": [\"Nobody\"]"));
    assert!(changed("\"evidence\": \"verified\"", "\"evidence\": \"hardwareTested\""));
    assert!(changed("{\"network\": \"IntelMausi\"}", "{\"network\": \"Nobody\"}"));
    assert!(changed("\"rule\"", "\"unknownField\": 1, \"rule\""));
    // 00, B12 and B14: these must not come back by accident.
    for id in ["PC711Probe", "CtlnaAHCIPort", "NootRX", "NootedRed", "ForbiddenItlwm"] {
        assert!(Table::bundled().unwrap().row(&kext(id)).is_none());
    }
}

/// The real tables of the other crate.
#[test]
fn works_with_the_bundled_tables() {
    let data = HardwareData::bundled().unwrap();
    for release in MacRelease::ALL {
        let mut pc = Pc::laptop(release).sound("10EC-0897").nvme().bluetooth("8087-0026").net(3, NetKind::WiFi, "8086-02F0");
        pc = pc.net(4, NetKind::Ethernet, "10EC-8168").touchpad("SYNA2B33", Bus::I2c, Tri::Unknown);
        pc.data = data.clone();
        let plan = pc.plan();
        assert!(has(&plan, "VoodooRMI") && has(&plan, "IntelBluetoothFirmware"));
        assert_eq!(plan.audio.is_some(), release < Tahoe);
        assert!(!notices(&plan).contains(&"netUnknown"));
    }
    // For every driver that the network table names, one of our kexts is chosen without being
    // asked for, and supports that release. Usually it is the named one.
    let table = Table::bundled().unwrap();
    for row in &data.network {
        for (release, facts) in row.releases.iter().filter(|(_, facts)| facts.driver.is_some()) {
            let driver = kext(facts.driver.as_ref().unwrap());
            assert!(table.row(&driver).is_some(), "{}", row.rule);
            let versions = release.kernel_range();
            let chosen = table.kexts.iter().any(|kext| {
                let when = crate::table::When::Network(driver.clone());
                let asks = kext.rules.iter().any(|rule| rule.when == when && !rule.only_if_asked && rule.covers(*release));
                asks && kext.kernel.overlaps(&versions) && kext.builds.iter().any(|build| build.kernel.overlaps(&versions))
            });
            assert!(chosen, "{} {release}", row.rule);
        }
    }
    let board = |model| Pc::desktop(Ventura).board("ASUSTeK COMPUTER INC.", model).profile.board;
    let layouts = &data.codecs[&pci("10EC-0897")];
    assert_eq!(rank_layouts(layouts, &board("PRIME B460M-K"), false)[0].id, 66);
    assert_eq!(rank_layouts(layouts, &board("TUF GAMING B560M-PLUS"), false)[0].id, 97);
}
