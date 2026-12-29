//! Tests of the tables that ship with the app: complete, consistent, and right for
//! devices that everybody knows. All ids are public; none describes a real PC.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_data::{HardwareData, PciGroup, SubsystemGroup, TouchpadGroup, UsbGroup, LICENCES};
use hackbook_types::{
    ChipsetClass, CpuCodename, CpuGeneration, CpuVendor, DarwinVersion, Evidence, FormFactor, GpuFamily, GpuKind, HwId,
    MacRelease, MacVersion, NetworkSupport, Offer, PciId, PlatformFacts, SubsystemId, Tri,
};
use serde_json::Value;

fn data() -> &'static HardwareData {
    HardwareData::bundled().unwrap_or_else(|error| panic!("{error}"))
}

fn pci(text: &str) -> PciId {
    text.parse().unwrap()
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn the_tables_load_and_agree() {
    assert_eq!(data().check(), Ok(()));
    assert!(std::ptr::eq(data(), data()), "read once only");
    assert_eq!(data().as_of, "2026-12-28");
    assert!(HardwareData::default().check().is_err(), "an empty table is not a good table");
}

#[test]
fn every_table_says_where_it_comes_from() {
    assert_eq!(data().tables.len(), 13);
    for table in &data().tables {
        assert!(!table.sources.is_empty() && !table.about.is_empty(), "{}", table.table);
        assert_ne!(table.evidence, Evidence::HardwareTested, "{}", table.table);
        for source in &table.sources {
            assert!([&source.project, &source.url, &source.version, &source.licence].iter().all(|text| !text.is_empty()));
        }
    }
    assert!(LICENCES.iter().all(|(_, text)| text.contains("Redistribution and use in source and binary forms")));
    assert!(LICENCES[0].1.contains("Copyright (c) 2024, lzhoang2601"));
}

#[test]
fn every_correction_has_a_reason_and_is_named_by_its_table() {
    let corrections = json(include_str!("../corrections.json"));
    let mut by_table: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for row in corrections["corrections"].as_array().unwrap() {
        for field in ["id", "table", "reason", "spec", "evidence"] {
            assert!(row[field].as_str().is_some_and(|text| !text.is_empty()), "{row}");
        }
        by_table.entry(row["table"].as_str().unwrap().into()).or_default().push(row["id"].clone());
    }
    let files = [
        include_str!("../tables/gpus.json"),
        include_str!("../tables/device_groups.json"),
        include_str!("../tables/gpu_identities.json"),
        include_str!("../tables/nvme_unsupported.json"),
        include_str!("../tables/audio_codecs.json"),
        include_str!("../tables/chipsets.json"),
        include_str!("../tables/touchpads.json"),
        include_str!("../tables/mac_models.json"),
        include_str!("../tables/macos_releases.json"),
        include_str!("../tables/network_support.json"),
    ];
    for file in files.map(json) {
        let named = file["corrections"].as_array().unwrap();
        assert_eq!(by_table.remove(file["table"].as_str().unwrap()).as_ref(), Some(named));
    }
    assert!(by_table.is_empty(), "{by_table:?}");
}

/// The numbers of the reference (02, section 4.2), plus or minus our corrections.
#[test]
fn counts_match_the_reference() {
    use PciGroup as P;
    use UsbGroup as U;
    let data = data();
    let intel = data.gpus.exact.keys().filter(|id| id.vendor == 0x8086).count();
    assert_eq!(intel, 453);
    let groups = [
        (P::EthernetIntelMausi, 59),
        (P::EthernetIntelI225, 7),
        (P::EthernetIntelIgb, 38),
        (P::EthernetIntelX500, 46),
        (P::EthernetBroadcom57xx, 34),
        (P::EthernetBroadcom57xxFakeId, 29),
        (P::EthernetRealtek8100, 1),
        (P::EthernetRealtek8111, 4),
        (P::EthernetRealtek812x, 5 + 1),
        (P::EthernetAtherosE2200, 7),
        (P::EthernetAquantia, 16),
        (P::WifiIntel, 87),
        (P::WifiBroadcom, 21),
        (P::WifiBroadcomFixup, 18),
        (P::WifiBroadcomNative, 3),
        (P::WifiAtheros, 13),
        (P::WifiAtherosHighSierra, 8),
        (P::WifiRtw88, 9 - 4),
        (P::WifiRtw89, 12),
        (P::IntelVmd, 15),
        (P::IntelRaid, 70),
        (P::AmdRaid, 9),
        (P::SataAhci, 160),
        (P::SataIde, 113),
        (P::NvmeDrive, 682),
        (P::ThunderboltBridge, 62),
        (P::IntelSst, 23),
        (P::CardReaderRealtek, 14 - 3),
        (P::SataCtlna, 27),
        (P::XhciUnsupported, 14 + 3),
        (P::AmdUsb4, 14),
        (P::GpuWhateverXe, 60),
        (P::GpuNullMoth, 245),
        (P::GpuIntelGt1, 20 + 26),
        (P::GpuIceLakeSupported, 9),
        (P::IntelIch10Bridge, 4),
        (P::IntelX58HostBridge, 6),
    ];
    assert_eq!(groups.len(), data.pci_groups.len());
    for (group, count) in groups {
        assert_eq!(data.pci_groups[&group].len(), count, "{group:?}");
    }
    let groups = [
        (U::BluetoothIntel, 14 - 1),
        (U::BluetoothBroadcom, 99),
        (U::BluetoothAtheros, 52),
        (U::BluetoothRealtek, 116 - 1),
        (U::BluetoothOther, 336 - 281),
        (U::BluetoothCsr, 1),
        (U::WifiRtw88, 4),
        (U::WifiRtw89, 0),
        (U::WifiOther, 485),
        (U::CardReaderRealtek, 3),
        (U::Fingerprint, 122),
    ];
    assert_eq!(groups.len(), data.usb_groups.len());
    for (group, count) in groups {
        assert_eq!(data.usb_groups[&group].len(), count, "{group:?}");
    }
    assert_eq!(data.codecs.len(), 109);
    assert_eq!(data.codecs.values().map(Vec::len).sum::<usize>(), 663 - 2);
    assert_eq!(data.codec_revisions.len(), 54);
    assert_eq!(data.chipsets.classes.len(), 184 + 42 + 4);
    assert_eq!(data.touchpads.len(), 99 + 1);
    assert_eq!(data.mac_models.len(), 77);
    assert_eq!(data.gpu_identities.len(), 19 + 3);
    assert_eq!(data.unsupported_nvme.len(), 9 + 1);
}

#[test]
fn processor_names_agree_with_the_shared_types() {
    let file = json(include_str!("../tables/cpu_generations.json"));
    let mut count = 0;
    for (group, names) in file["data"].as_object().unwrap() {
        let generation: CpuGeneration = serde_json::from_value(group.clone().into()).unwrap();
        for name in names.as_array().unwrap() {
            let name = name.as_str().unwrap();
            let codename = CpuCodename::from_legacy_name(name).unwrap_or_else(|| panic!("{name} is missing"));
            assert_eq!(codename.generation(), generation, "{name}");
            count += 1;
        }
    }
    assert_eq!(count, 77 + 43);
}

#[test]
fn well_known_graphics() {
    use GpuFamily as F;
    use GpuKind::{Discrete, Integrated};
    for (id, family, codename, kind) in [
        ("8086-0412", F::Haswell, "Haswell", Integrated),
        ("8086-1912", F::Skylake, "Skylake", Integrated),
        ("8086-5912", F::KabyLake, "Kaby Lake", Integrated),
        ("8086-87C0", F::AmberLake, "Amber Lake", Integrated),
        ("8086-3E98", F::CoffeeLake, "Coffee Lake", Integrated),
        ("8086-3EA0", F::CoffeeLake, "Coffee Lake", Integrated),
        ("8086-9BC8", F::CometLake, "Comet Lake", Integrated),
        ("8086-8A52", F::IceLake, "Ice Lake", Integrated),
        ("8086-9A49", F::IntelXeLp, "Tiger Lake", Integrated),
        ("8086-4680", F::IntelXeLp, "Alder Lake-S", Integrated),
        ("8086-7D55", F::IntelXeNewer, "Meteor Lake", Integrated),
        ("8086-56A0", F::IntelArc, "Alchemist", Discrete),
        // The same device number at two makers.
        ("8086-1636", F::Broadwell, "Broadwell", Integrated),
        ("1002-1636", F::VegaApu, "Renoir", Integrated),
        ("1002-15D8", F::VegaApu, "Picasso", Integrated),
        ("1002-1681", F::RdnaApu, "Rembrandt", Integrated),
        ("1002-6798", F::Gcn1, "Tahiti", Discrete),
        ("1002-6821", F::Gcn1, "Cape Verde", Discrete),
        ("1002-67B1", F::Gcn2, "Hawaii", Discrete),
        ("1002-7300", F::Gcn3, "Fiji", Discrete),
        ("1002-67DF", F::Polaris10, "Ellesmere", Discrete),
        ("1002-6FDF", F::Polaris10, "Polaris 20", Discrete),
        ("1002-67FF", F::Polaris11, "Baffin", Discrete),
        ("1002-699F", F::Polaris12, "Lexa", Discrete),
        ("1002-687F", F::Vega10, "Vega 10", Discrete),
        ("1002-66AF", F::Vega20, "Vega 20", Discrete),
        ("1002-731F", F::Navi10, "Navi 10", Discrete),
        ("1002-7340", F::Navi14, "Navi 14", Discrete),
        ("1002-73BF", F::Navi21, "Navi 21", Discrete),
        ("1002-73DF", F::Navi22, "Navi 22", Discrete),
        ("1002-73FF", F::Navi23, "Navi 23", Discrete),
        ("1002-73F0", F::Navi3x, "Navi 33", Discrete),
        ("1002-743F", F::Navi24, "Navi 24", Discrete),
        ("1002-744C", F::Navi3x, "Navi 31", Discrete),
        ("1002-7550", F::Navi4x, "Navi 48", Discrete),
        ("10DE-0A65", F::Tesla, "GT218", Discrete),
        ("10DE-1180", F::Kepler, "GK104", Discrete),
        ("10DE-13C2", F::Maxwell, "GM204", Discrete),
        ("10DE-1C03", F::Pascal, "GP106", Discrete),
        ("10DE-1E04", F::Turing, "TU102", Discrete),
        ("10DE-2204", F::Ampere, "GA102", Discrete),
        ("10DE-2684", F::AdaLovelace, "AD102", Discrete),
        ("10DE-2B85", F::Blackwell, "GB202", Discrete),
    ] {
        let facts = data().gpus.lookup(pci(id)).unwrap_or_else(|| panic!("{id} is missing"));
        assert_eq!((facts.family, facts.codename.as_str(), facts.kind), (family, codename, kind), "{id}");
    }
    // The sound part of a card, a chip that macOS never knew, and nothing at all.
    for id in ["1002-AAF0", "1002-6900", "8086-FFFF", "1234-73FF"] {
        assert_eq!(data().gpus.lookup(pci(id)), None, "{id}");
    }
}

#[test]
fn graphics_groups_and_families_agree() {
    let data = data();
    let families = |group| -> BTreeSet<GpuFamily> {
        data.pci_groups[&group].iter().filter_map(|id| data.gpus.lookup(*id)).map(|facts| facts.family).collect()
    };
    use GpuFamily as F;
    assert_eq!(families(PciGroup::GpuWhateverXe), [F::IntelXeLp].into());
    assert_eq!(families(PciGroup::GpuIceLakeSupported), [F::IceLake].into());
    assert_eq!(families(PciGroup::GpuNullMoth), [F::Turing, F::Ampere, F::AdaLovelace, F::Blackwell].into());
    let gt1 = [F::Haswell, F::Skylake, F::KabyLake, F::CoffeeLake, F::CometLake];
    assert_eq!(families(PciGroup::GpuIntelGt1), gt1.into());
    for (_, ids) in data.pci_groups.iter().filter(|(group, _)| format!("{group:?}").starts_with("Gpu")) {
        assert!(ids.iter().all(|id| data.gpus.lookup(*id).is_some()));
    }
    // UHD Graphics G1 is not among the Ice Lake graphics that work (02, 9.3 no. 7).
    assert!(!data.pci_in(PciGroup::GpuIceLakeSupported, pci("8086-8A56")));
    for (real, shown) in &data.gpu_identities {
        assert!(data.gpus.lookup(*real).is_some() && data.gpus.lookup(*shown).is_some(), "{real}");
    }
}

#[test]
fn chipsets() {
    use ChipsetClass as C;
    let table = &data().chipsets;
    let class = |id: &str, cpu| table.class_of(&table.by_bridge[&pci(id)], cpu);
    for (id, name, expected) in [
        ("8086-A305", "Z390", C::Intel300),
        ("8086-A309", "C246", C::Intel300),
        ("8086-0685", "Z490", C::Intel400),
        ("8086-068D", "HM470", C::Intel400),
        ("8086-4385", "Z590", C::Intel500),
        ("8086-7A84", "Z690", C::Intel600),
        ("8086-7A04", "Z790", C::Intel700),
        ("8086-1E44", "Z77", C::IntelOld),
        ("8086-A145", "Z170", C::IntelOld),
        ("8086-8D47", "C610/X99", C::IntelHedtOld),
        ("8086-A2D2", "X299", C::IntelHedtModern),
        ("8086-3482", "Ice Lake-LP", C::IceLake),
        ("8086-A082", "Tiger Lake-LP", C::Unsupported),
    ] {
        assert_eq!(table.by_bridge[&pci(id)], name, "{id}");
        assert_eq!(class(id, CpuGeneration::Unknown), expected, "{id}");
    }
    assert_eq!(class("8086-A2CC", CpuGeneration::CoffeeLake), C::Intel300, "B365 follows the processor");
    assert_eq!(class("8086-A2CC", CpuGeneration::KabyLake), C::IntelOld);
    assert_eq!(table.class_of(&table.amd_series[&pci("1022-43D5")], CpuGeneration::Zen2), C::Amd400);
    assert_eq!(table.class_of("X670E", CpuGeneration::Zen4), C::Amd600);
    assert_eq!(table.class_of("Z9999", CpuGeneration::Zen4), C::Unknown);
    // Words that would be found in the name of almost any board, or in none.
    assert!(!table.amd_names.contains("AMD") && table.amd_names.iter().all(|name| !name.contains("Series")));
    // An ICH10 bridge is in no other table, so nobody takes it for a chipset.
    assert!(data().pci_groups[&PciGroup::IntelIch10Bridge].iter().all(|id| !table.by_bridge.contains_key(id)));
}

#[test]
fn drives_and_groups_with_a_subsystem() {
    let data = data();
    let sm981 = pci("144D-A808");
    assert_eq!(data.nvme_unsupported(sm981, Some(SubsystemId::new(0x144d, 0xa811))), Tri::Yes);
    assert_eq!(data.nvme_unsupported(sm981, Some(SubsystemId::new(0x144d, 0xa801))), Tri::No);
    assert_eq!(data.nvme_unsupported(sm981, None), Tri::Unknown);
    // Micron 2200S and SK hynix PC711, whatever the subsystem.
    assert_eq!(data.nvme_unsupported(pci("1344-5410"), None), Tri::Yes);
    assert_eq!(data.nvme_unsupported(pci("1C5C-174A"), None), Tri::Yes);

    let google = Some(SubsystemId::new(0x1ae0, 0xc000));
    let in_group = |group, id, subsystem| data.in_subsystem_group(group, pci(id), subsystem);
    assert_eq!(in_group(SubsystemGroup::Chromebook, "8086-9C43", google), Tri::Yes);
    assert_eq!(in_group(SubsystemGroup::Chromebook, "8086-9C43", None), Tri::Unknown);
    assert_eq!(in_group(SubsystemGroup::ThinkPadX30, "8086-1E55", google), Tri::No);
    assert_eq!(in_group(SubsystemGroup::AmdGenericXhci, "1022-1639", None), Tri::Yes);
}

#[test]
fn intel_raid_is_known_for_every_chipset_and_is_not_vmd() {
    let raid = |id: &str| data().pci_in(PciGroup::IntelRaid, pci(id));
    // From the 6 series to the 200 series, and the three ids that later chipsets share.
    for id in ["8086-1C04", "8086-1E04", "8086-8C04", "8086-8C84", "8086-A106", "8086-A286", "8086-2822", "8086-2826", "8086-282A"] {
        assert!(raid(id), "{id}");
    }
    // The same chips in AHCI mode, a VMD controller, and a RAID card that is no part of a chipset.
    for id in ["8086-1E02", "8086-A102", "8086-A282", "8086-A352", "8086-9A0B", "8086-467F", "8086-0600", "1000-0014"] {
        assert!(!raid(id), "{id}");
    }
    let groups = &data().pci_groups;
    assert!(groups[&PciGroup::IntelRaid].is_disjoint(&groups[&PciGroup::IntelVmd]));
}

#[test]
fn ordinary_storage_controllers_are_known() {
    let data = data();
    let group = |id: &str| {
        let own = |group: &&PciGroup| data.pci_in(**group, pci(id));
        [PciGroup::IntelVmd, PciGroup::IntelRaid, PciGroup::AmdRaid, PciGroup::SataAhci, PciGroup::SataIde].iter().find(own).copied()
    };
    for id in ["8086-1E02", "8086-8C02", "8086-A102", "8086-A282", "8086-A352", "8086-43D3", "8086-7AE2", "8086-A0D3", "1022-43EB",
        "1022-43C8", "1022-43F6", "1022-7901", "1002-4391", "1B21-0612", "1B21-1064", "1B4B-9172", "197B-0585"] {
        assert_eq!(group(id), Some(PciGroup::SataAhci), "{id}");
        assert!(!data.is_nvme_drive(pci(id)), "{id}");
    }
    for id in ["8086-1C00", "1002-4390", "1022-7900"] {
        assert_eq!(group(id), Some(PciGroup::SataIde), "{id}");
    }
    for id in ["1022-7902", "1022-B000", "1002-4393"] {
        assert_eq!(group(id), Some(PciGroup::AmdRaid), "{id}");
    }
    // One id for several modes, and cards that do RAID by themselves: nobody may say what they are.
    for id in ["1022-780A", "197B-2363", "1B4B-9230", "1B21-0624", "1000-005B", "1103-7505", "9005-028F"] {
        assert_eq!((group(id), data.is_nvme_drive(pci(id))), (None, false), "{id}");
    }
}

#[test]
fn nvme_drives_are_known_by_id_and_by_maker() {
    let nvme = |id: &str| data().is_nvme_drive(pci(id));
    for id in ["144D-A80A", "144D-A808", "15B7-5006", "1C5C-174A", "1987-5012", "2646-5017", "C0A9-540A", "8086-F1A8", "8086-2522",
        "10EC-5765", "1E0F-0001", "1CC1-8201", "1E49-0071"] {
        assert!(nvme(id), "{id}");
    }
    // Ids that nobody has listed yet, of makers that sell no other storage controllers.
    assert!(nvme("144D-AFFF") && nvme("15B7-5FFF") && nvme("C0A9-5FFF"));
    // The same makers: AHCI drives, a card with an own protocol, and a wireless card. Then
    // makers that sell many things, and the network card of a server.
    for id in ["144D-A801", "2646-0010", "1344-5150", "14A4-4318", "8086-FFFF", "10EC-FFFF", "1022-FFFF", "15B3-6001"] {
        assert!(!nvme(id), "{id}");
    }
}

#[test]
fn bad_nvme_drives_are_known_by_name() {
    let name = |model: &str| data().nvme_unsupported_name(model);
    for model in ["PC711 NVMe SK hynix 1TB", "SHGP31-1000GM", "Micron_2200S_NVMe_512GB", "skhynix_pc601", "SK hynix BC711 HFM256GD3JX013N"] {
        assert_eq!(name(model), Tri::Yes, "{model}");
    }
    for model in ["INTEL MEMPEK1J016GAL", "INTEL HBRPEKNX0202AH", "Intel Optane Memory"] {
        assert_eq!(name(model), Tri::Unknown, "{model}");
    }
    assert_eq!(data().nvme_named("SHGP31-1000GM"), Some(pci("1C5C-174A")));
    assert_eq!(data().nvme_named("Example SSD 1TB"), None);
    // A number that only looks alike.
    for model in ["", "EXAMPLE SSD 1TB", "XPC7110", "Example 12200S1", "é"] {
        assert_eq!(name(model), Tri::No, "{model}");
    }
}

#[test]
fn sound_and_touchpads() {
    let layouts = |id: &str| data().codecs[&pci(id)].iter().map(|layout| layout.id).collect::<Vec<_>>();
    assert!([11, 66].iter().all(|id| layouts("10EC-0897").contains(id)));
    assert_eq!(layouts("111D-7605").iter().filter(|id| **id == 3).count(), 1);
    // AppleALC has pins for 11 and no layout, so there would be no sound (FIX-34).
    assert_eq!(layouts("10EC-0233"), [3, 4, 5, 13, 21, 27, 28, 29, 32, 33]);
    // AppleALC takes the ALC892 in one version only, and the ALC255 in every version.
    let accepted = |id: &str, revision| data().codec_accepted(pci(id), revision);
    assert_eq!((accepted("10EC-0892", Some(0x10_0302)), accepted("10EC-0892", Some(0x10_0303))), (Tri::Yes, Tri::No));
    for unread in [None, Some(0), Some(u32::MAX)] {
        assert_eq!(accepted("10EC-0892", unread), Tri::Unknown);
    }
    assert_eq!((accepted("10EC-0255", Some(7)), accepted("10EC-0255", None)), (Tri::Yes, Tri::Yes));
    assert_eq!(accepted("1234-5678", Some(0x10_0302)), Tri::No);
    let touchpads = &data().touchpads;
    assert_eq!(touchpads.get("SYNA7DB5"), Some(&TouchpadGroup::SynapticsRmi));
    assert_eq!(touchpads.get("ELAN0200"), Some(&TouchpadGroup::ElanSmbus));
    // The first Alps id, which the reference misses, and the one with the typing error.
    for id in ["044E1207", "044E1220", "O44E1220"] {
        assert_eq!(touchpads.get(id), Some(&TouchpadGroup::Alps), "{id}");
    }
}

#[test]
fn mac_models() {
    let model = |name: &str| &data().mac_models[&name.parse().unwrap()];
    assert_eq!(model("iMac19,1").min_macos, MacVersion::new(10, 14, 4));
    assert_eq!(model("iMac19,1").max_release, MacRelease::Sequoia);
    assert_eq!(model("iMacPro1,1").min_macos, MacVersion::new(10, 13, 2));
    assert_eq!(model("iMacPro1,1").secure_boot_model.as_deref(), Some("j137"));
    // The first versions of the T2 models are those of the OpenCore manual.
    assert_eq!(model("MacPro7,1").min_macos, MacVersion::new(10, 15, 1));
    assert_eq!(model("MacBookPro16,1").min_macos, MacVersion::new(10, 15, 1));
    assert_eq!(model("MacBookAir9,1").min_macos, MacVersion::new(10, 15, 3));
    // Apple's list for Sequoia starts with the MacBook Air of 2020.
    assert_eq!(model("MacBookAir8,1").max_release, MacRelease::Sonoma);
    assert_eq!(model("MacBookAir8,2").max_release, MacRelease::Sonoma);
    assert_eq!(model("MacBookAir9,1").max_release, MacRelease::Sequoia);
    // High Sierra only as a special build (03, section 3.5).
    assert_eq!(model("MacBookPro15,1").min_macos, MacVersion::new(10, 14, 0));
    assert_eq!(model("Macmini6,2").min_macos, MacVersion::new(10, 8, 2));
    assert!(model("MacBookPro13,2").has_touch_id && !model("MacBookPro13,1").has_touch_id);
    let newest = data().mac_models.iter().filter(|(_, model)| model.max_release == MacRelease::Tahoe);
    let newest: Vec<_> = newest.map(|(name, _)| name.as_str()).collect();
    assert_eq!(newest, ["MacBookPro16,1", "MacBookPro16,2", "MacBookPro16,4", "MacPro7,1", "iMac20,1", "iMac20,2"]);
    // Every release has models for desktops and for laptops.
    for release in MacRelease::ALL {
        let latest = data().releases[&release].latest.macos;
        let fits = |laptop| {
            data().mac_models.iter().any(|(name, model)| {
                name.is_laptop() == laptop && model.min_macos <= latest && model.max_release >= release
            })
        };
        assert!(fits(true) && fits(false), "{release}");
    }
}

#[test]
fn every_mac_model_has_its_own_board_ids() {
    let models = &data().mac_models;
    let mut seen = BTreeSet::new();
    for (name, model) in models {
        assert!(!model.board_ids.is_empty(), "{name}");
        for board in &model.board_ids {
            let digits = board.strip_prefix("Mac-").unwrap();
            assert!([8, 16].contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit()), "{board}");
            assert!(seen.insert(board), "{board} belongs to two models");
        }
        // Nothing we read says whether these two have Touch ID.
        let unsure = ["MacBookAir8,1", "MacBookAir8,2"].contains(&name.as_str());
        assert_eq!(model.evidence, if unsure { Evidence::Uncertain } else { Evidence::Verified }, "{name}");
    }
    let boards = |name: &str| &models[&name.parse().unwrap()].board_ids;
    assert_eq!(boards("iMac20,1"), &["Mac-CFF7D910A743CAAF"]);
    assert_eq!(boards("iMac17,1").len(), 3);
}

#[test]
fn no_table_has_a_long_dash() {
    let files = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tables")).unwrap();
    for file in files.map(|file| file.unwrap().path()) {
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains(['\u{2013}', '\u{2014}']), "{}", file.display());
    }
}

#[test]
fn kernel_versions() {
    let darwin = |text: &str| data().darwin_of(text.parse().unwrap());
    // 02, section 4.1, and 04, section 2.1.
    for (macos, kernel) in [
        ("10.14.5", DarwinVersion::new(18, 6, 0)),
        ("10.15.4", DarwinVersion::new(19, 4, 0)),
        ("11.4", DarwinVersion::new(20, 5, 0)),
        ("12.1", DarwinVersion::new(21, 2, 0)),
        ("12.3", DarwinVersion::new(21, 4, 0)),
        ("13.4", DarwinVersion::new(22, 5, 0)),
        ("14.4", DarwinVersion::new(23, 4, 0)),
        ("15.5", DarwinVersion::new(24, 5, 0)),
    ] {
        assert_eq!(darwin(macos), Some(kernel), "{macos}");
    }
    assert_eq!(darwin("26.99"), None, "never guess");
    let supported: Vec<_> = MacRelease::ALL.into_iter().filter(|r| data().releases[r].gets_security_updates).collect();
    assert_eq!(supported, [MacRelease::Sonoma, MacRelease::Sequoia, MacRelease::Tahoe]);
}

/// 00 B06 and 04 section 3.7.
#[test]
fn internet_in_the_installer_is_its_own_fact() {
    use MacRelease::*;
    use Tri::{No, Unknown, Yes};
    let both = |id: &str, release| {
        let NetworkSupport { works_in_installer, works_in_macos } = data().network_support(HwId::Pci(pci(id)), release);
        (works_in_installer, works_in_macos)
    };
    // Intel Wi-Fi: the driver for Sequoia does not run in the installer.
    assert_eq!(both("8086-2723", Ventura), (Yes, Yes));
    assert_eq!(both("8086-2723", Sonoma), (Unknown, Yes));
    assert_eq!(both("8086-2723", Sequoia), (No, Yes));
    // A guide says so for Tahoe too, but only for a newer card.
    assert_eq!((both("8086-2725", Tahoe), both("8086-24FD", Tahoe)), ((No, Yes), (No, Unknown)));
    // Broadcom Wi-Fi: gone since Sonoma.
    assert_eq!(both("14E4-43A0", Ventura), (Yes, Yes));
    assert_eq!(both("14E4-43A0", Sonoma), (No, No));
    // Intel I211: no driver for Big Sur. Intel I225: from Catalina.
    assert_eq!(both("8086-1539", BigSur), (No, No));
    assert_eq!(both("8086-1539", Monterey), (Yes, Yes));
    assert_eq!((both("8086-15F3", Mojave), both("8086-15F3", Catalina)), ((No, No), (Yes, Yes)));
    // Realtek and Intel cards of ordinary PCs.
    assert_eq!(both("10EC-8168", Sequoia), (Yes, Yes));
    assert_eq!(both("10EC-8125", Tahoe), (Yes, Yes));
    assert_eq!(both("8086-15BC", HighSierra), (Yes, Yes));
    // Apple has a driver for Aquantia, but nobody can promise that it takes the chip in a PC.
    assert_eq!((both("1D6A-07B1", BigSur), both("1D6A-07B1", Sequoia)), ((Unknown, Unknown), (Unknown, Unknown)));
    // Intel X550: from Catalina.
    assert_eq!((both("8086-1563", Mojave), both("8086-1563", Sequoia)), ((No, No), (Yes, Yes)));
    // Not in any table: we don't know, and must not say no.
    assert_eq!(both("1234-5678", Sequoia), (Unknown, Unknown));

    let driver = |id: &str, release| {
        let row = data().network_row(HwId::Pci(pci(id))).unwrap();
        row.releases[&release].driver.as_deref()
    };
    assert_eq!(driver("8086-2723", Ventura), Some("AirportItlwm"));
    assert_eq!(driver("8086-2723", Sequoia), Some("itlwm"));
    assert_eq!(driver("14E4-43A0", Ventura), None);
}

#[test]
fn network_answers_are_never_better_than_their_evidence() {
    for row in &data().network {
        for (release, facts) in &row.releases {
            let place = format!("{} on {release}", row.rule);
            assert_ne!(facts.evidence, Evidence::HardwareTested, "{place}");
            let NetworkSupport { works_in_installer, works_in_macos } = facts.support;
            assert!(!works_in_installer.is_yes() || works_in_macos.is_yes(), "{place}");
            if *release == MacRelease::Tahoe && !works_in_macos.is_no() {
                let most = if row.rule == "wifiIntel" { Evidence::ReferenceOnly } else { Evidence::Uncertain };
                assert_eq!(facts.evidence, most, "{place}");
            }
            if works_in_installer.is_unknown() {
                assert!(facts.evidence < Evidence::Verified, "{place}");
            }
        }
    }
}

/// For every kind of graphics. The patches for macOS 26.4 and later are there since December 2026.
#[test]
fn tahoe_is_an_experiment_on_every_processor() {
    for generation in CpuGeneration::ALL {
        for chipset in ChipsetClass::ALL {
            let facts = |vendor| PlatformFacts { vendor, generation: *generation, form_factor: FormFactor::Desktop, chipset: *chipset };
            for gpu in GpuFamily::ALL.iter().filter(|gpu| **gpu != GpuFamily::Unknown) {
                let offer = |vendor, release| data().support.offer(&facts(vendor), *gpu, release);
                assert!(matches!(offer(CpuVendor::Amd, MacRelease::Tahoe), Offer::NotYet { .. }), "{gpu:?}");
                assert!(matches!(offer(CpuVendor::Amd, MacRelease::Sequoia), Offer::NotYet { .. }));
                assert!(matches!(offer(CpuVendor::Intel, MacRelease::Tahoe), Offer::NotYet { .. }));
            }
        }
    }
}

/// 00, section 5.3: nothing has been tested, so nothing is offered.
#[test]
fn the_support_matrix_offers_nothing_yet() {
    let matrix = &data().support;
    assert!(!matrix.rows.is_empty() && matrix.bad_rows().is_empty());
    for row in &matrix.rows {
        assert!(!row.offer.is_offered() && row.tested_on.is_empty() && row.evidence == Evidence::Uncertain, "{row:?}");
    }
}

#[test]
fn the_support_matrix_has_the_first_ring() {
    let reason = |facts: &PlatformFacts, gpu, release| match data().support.offer(facts, gpu, release) {
        Offer::NotYet { reason } => reason.to_string(),
        other => panic!("{other:?}"),
    };
    let coffee = PlatformFacts {
        vendor: CpuVendor::Intel,
        generation: CpuGeneration::CoffeeLake,
        form_factor: FormFactor::Desktop,
        chipset: ChipsetClass::Intel300,
    };
    let ryzen = PlatformFacts {
        vendor: CpuVendor::Amd,
        generation: CpuGeneration::Zen3,
        form_factor: FormFactor::Desktop,
        chipset: ChipsetClass::Amd500,
    };
    use MacRelease::*;
    for release in [Ventura, Sonoma, Sequoia] {
        assert_eq!(reason(&coffee, GpuFamily::CoffeeLake, release), "support.ring1NotTested");
        assert_eq!(reason(&coffee, GpuFamily::Navi23, release), "support.ring1NotTested");
        assert_eq!(reason(&ryzen, GpuFamily::Polaris10, release), "support.ring1NotTested");
        let b450 = PlatformFacts { chipset: ChipsetClass::Amd400, ..ryzen };
        assert_eq!(reason(&b450, GpuFamily::Polaris10, release), "support.notTested");
    }
    for release in [HighSierra, Mojave, Catalina, BigSur, Monterey] {
        assert_eq!(reason(&ryzen, GpuFamily::Polaris10, release), "support.notTested", "{release}");
    }
    assert_eq!(reason(&coffee, GpuFamily::CoffeeLake, Tahoe), "support.tahoeExperimental");
    for family in [GpuFamily::Navi22, GpuFamily::Navi24] {
        assert_eq!(reason(&ryzen, family, Sequoia), "support.notTested");
        assert_eq!(reason(&ryzen, family, Sonoma), "support.notListed");
    }
    assert_eq!(reason(&ryzen, GpuFamily::Navi3x, Sequoia), "support.notListed");
    assert_eq!(reason(&PlatformFacts::default(), GpuFamily::CoffeeLake, Sequoia), "support.notListed");
}
