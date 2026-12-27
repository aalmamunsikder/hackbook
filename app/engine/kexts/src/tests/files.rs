//! Property lists, the check of downloaded kexts, the USB map and the Wi-Fi settings.

use super::*;
use crate::plist::{Plist, PlistError, MAX_BYTES};

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">";

fn xml(body: &str) -> Vec<u8> {
    format!("{HEAD}{body}</plist>\n").into_bytes()
}

/// Made by Python's plistlib. All values are made up.
fn binary() -> Vec<u8> {
    let hex = [
        "62706c6973743030da0102030405060708090a0b0c0d0e0f1213141718534269675f1012434642756e646c65457865637574",
        "61626c655f1012434642756e646c654964656e7469666965725444617461544c697374544c6f6e67534e65675f10114f5342",
        "756e646c654c696272617269657353556e695359657312000111705642696e6172795f1014746573742e6861636b626f6f6b",
        "2e42696e61727943010203a2101110012340040000000000005f10256120746578742077697468206d6f7265207468616e20",
        "6669667465656e206c65747465727313fffffffffffffffbd115165f1013636f6d2e6170706c652e6b70692e696f6b697454",
        "31332e30650047007200f600df0065090008001d00210036004b00500055005a005e00720076007a007f0086009d00a100a4",
        "00a600af00d700e000e300f900fe0109000000000000020100000000000000190000000000000000000000000000010a",
    ]
    .concat();
    hex.parse::<Bytes>().unwrap().0
}

#[test]
fn xml_lists() {
    let body = "<dict><key>a &amp; b</key><string>&lt;x&gt; &#65;&#x42;</string><!-- note --><key>n</key><integer>-12</integer>
        <key>h</key><integer>0x1F</integer><key>d</key><data>AQID\n BA==</data><key>e</key><array/>
        <key>l</key><array><true/><false/><real>1.5</real><date>2026-01-01T00:00:00Z</date></array></dict>";
    let list = Plist::read(&xml(body)).unwrap();
    assert_eq!(list.get("a & b").unwrap().text(), Some("<x> AB"));
    assert_eq!(list.get("n"), Some(&Plist::Integer(-12)));
    assert_eq!(list.get("h"), Some(&Plist::Integer(31)));
    assert_eq!(list.get("d"), Some(&Plist::Data(vec![1, 2, 3, 4])));
    // Writing and reading gives the same.
    assert_eq!(Plist::read(list.to_xml().as_bytes()).unwrap(), list);
    for len in 0..5u8 {
        let data = Plist::Data((0..len).collect());
        assert_eq!(Plist::read(data.to_xml().as_bytes()).unwrap(), data);
    }
}

#[test]
fn strange_lists_are_refused() {
    let entity = "<!DOCTYPE plist [<!ENTITY x SYSTEM \"file:///x\">]><plist><string>&x;</string></plist>";
    assert!(Plist::read(entity.as_bytes()).is_err());
    let bad = [
        "", "<string>&x;</string>", "<string>a", "<dict><key>a</key></dict>", "<dict><string>a</string></dict>",
        "<dict><key>a</key><true/><key>a</key><true/></dict>", "<string>a</string><string>b</string>", "<data>A</data>",
        "<integer>1.5</integer>", "<string><![CDATA[x]]></string>", "<thing/>", "<data>####</data>",
    ];
    for body in bad {
        assert!(Plist::read(&xml(body)).is_err(), "{body}");
    }
    assert!(Plist::read(b"<plist><true/></plist> more").is_err());
    let deep = format!("{}{}", "<array>".repeat(100), "</array>".repeat(100));
    assert_eq!(Plist::read(&xml(&deep)), Err(PlistError::TooComplex));
    assert_eq!(Plist::read(&vec![b' '; MAX_BYTES + 1]), Err(PlistError::TooLarge));
}

#[test]
fn binary_lists() {
    let list = Plist::read(&binary()).unwrap();
    assert_eq!(list.get("CFBundleIdentifier").unwrap().text(), Some("test.hackbook.Binary"));
    assert_eq!(list.get("Neg"), Some(&Plist::Integer(-5)));
    assert_eq!(list.get("Big"), Some(&Plist::Integer(70000)));
    assert_eq!(list.get("Yes"), Some(&Plist::Bool(true)));
    assert_eq!(list.get("Data"), Some(&Plist::Data(vec![1, 2, 3])));
    assert_eq!(list.get("Uni").unwrap().text(), Some("Größe"));
    assert_eq!(list.get("Long").unwrap().text(), Some("a text with more than fifteen letters"));
    assert_eq!(list.get("List"), Some(&Plist::Array(vec![Plist::Integer(1), Plist::Real("2.5".into())])));
    // A list that contains itself ends with an error.
    let mut own = b"bplist00".to_vec();
    own.extend([0xa1, 0, 8, 0, 0, 0, 0, 0, 0, 1, 1]);
    own.extend([1u64, 0, 10].iter().flat_map(|n| n.to_be_bytes()));
    assert_eq!(Plist::read(&own), Err(PlistError::TooComplex));
}

/// A binary list that names one long text many times.
fn repeated(text: usize, times: u16) -> Vec<u8> {
    let mut file = b"bplist00".to_vec();
    file.extend([0xaf, 0x11]);
    file.extend(times.to_be_bytes());
    file.extend(vec![1u8; times.into()]);
    let start = u32::try_from(file.len()).unwrap();
    file.extend([0x5f, 0x12]);
    file.extend(u32::try_from(text).unwrap().to_be_bytes());
    file.extend(vec![b'a'; text]);
    let table = u64::try_from(file.len()).unwrap();
    file.extend([8, start].iter().flat_map(|at| at.to_be_bytes()));
    file.extend([0, 0, 0, 0, 0, 0, 4, 1]);
    file.extend([2, 0, table].iter().flat_map(|n: &u64| n.to_be_bytes()));
    file
}

/// Copying a long text again and again would fill the memory, and that can't be caught.
#[test]
fn a_small_binary_list_cannot_grow_without_end() {
    let list = Plist::read(&repeated(3_900_000, 4)).unwrap();
    assert!(matches!(&list, Plist::Array(items) if items.len() == 4));
    // First a harmless size, so that a missing limit fails here and not in the next line.
    assert_eq!(Plist::read(&repeated(3_900_000, 5)), Err(PlistError::TooComplex));
    let huge = repeated(3_900_000, 60_000);
    assert!(huge.len() < MAX_BYTES);
    assert_eq!(Plist::read(&huge), Err(PlistError::TooComplex));
}

#[test]
fn damaged_files_never_panic() {
    let whole = xml("<dict><key>a</key><array><data>AQID</data><integer>5</integer></array><key>ü</key><string>&amp;</string></dict>");
    for file in [whole, binary()] {
        for cut in 0..file.len() {
            let _ = Plist::read(&file[..cut]);
            for value in [0, 1, 0x0f, 0x3c, 0x7f, 0xa1, 0xdf, 0xff] {
                let mut changed = file.clone();
                changed[cut] = value;
                let _ = Plist::read(&changed);
            }
        }
    }
}

fn read(info: &str, files: &[&str]) -> Result<BundleMeta, KextError> {
    let (component, plist) = ("example".parse().unwrap(), path("Contents/Info.plist"));
    BundleMeta::read(component, path("Example.kext"), plist, &xml(&format!("<dict>{info}</dict>")), |file| {
        files.contains(&file.as_str())
    })
}

const INFO: &str = "<key>CFBundleIdentifier</key><string>org.example.Kext</string><key>CFBundleVersion</key><string>1.2</string>
    <key>CFBundleExecutable</key><string>Example</string><key>OSBundleLibraries</key><dict><key>as.vit9696.Lilu</key><string>1.2.0</string></dict>
    <key>IOKitPersonalities</key><dict><key>A</key><dict><key>IOPCIMatch</key><string>0x43a014e4 0x15f38086</string></dict>
    <key>B</key><dict><key>IONameMatch</key><array><string>pci14e4,43b1</string><string>other</string></array></dict></dict>";

#[test]
fn info_plist_reading() {
    let meta = read(INFO, &["Contents/MacOS/Example"]).unwrap();
    assert_eq!((meta.identifier.as_str(), meta.version.as_str()), ("org.example.Kext", "1.2"));
    assert_eq!(meta.executable, Some(path("Contents/MacOS/Example")));
    assert_eq!(meta.libraries["as.vit9696.Lilu"], "1.2.0");
    let text: Vec<_> = meta.pci.iter().map(PciMatch::to_string).collect();
    assert_eq!(text, ["0x15f38086", "0x43a014e4", "0x43b114e4"]);
    let json = serde_json::to_string(&meta).unwrap();
    assert_eq!(serde_json::from_str::<BundleMeta>(&json).unwrap(), meta);

    // A personality for a whole class: the list of ids would not be complete.
    let by_class = INFO.replace("<key>B</key>", "<key>C</key><dict><key>IOPCIClassMatch</key><string>0x02000000</string></dict><key>B</key>");
    assert!(read(&by_class, &[]).unwrap().pci.is_empty());
    // Not built, no name, or a name that leaves the folder.
    assert!(read(&INFO.replace("org.example.Kext", "$(PRODUCT_BUNDLE_IDENTIFIER)"), &[]).is_err());
    assert!(read("<key>CFBundleVersion</key><string>1</string>", &[]).is_err());
    assert!(read(&INFO.replace("<string>Example<", "<string>../Example<"), &[]).is_err());
}

#[test]
fn a_download_must_match_the_catalogue() {
    let meta = read(INFO, &["Contents/MacOS/Example"]).unwrap();
    assert_eq!(meta.confirm(&meta), Ok(()));
    // U6: the executable is gone.
    assert!(matches!(meta.confirm(&read(INFO, &[]).unwrap()), Err(KextError::Broken { .. })));
    let other = |from: &str, to: &str| read(&INFO.replace(from, to), &["Contents/MacOS/Example"]).unwrap();
    assert!(meta.confirm(&other("org.example", "org.other")).is_err());
    assert!(meta.confirm(&other(">1.2<", ">1.3<")).is_err());
    assert!(meta.confirm(&other("as.vit9696.Lilu", "as.vit9696.Other")).is_err());
}

#[test]
fn the_catalogue_check() {
    let mut own = catalogue();
    assert_eq!(check_catalogue(&own).unwrap(), Vec::<String>::new());
    let mut plugin = own.get(&"voodooi2c".parse().unwrap(), &path("VoodooI2C.kext")).unwrap().clone();
    plugin.path = path("VoodooI2C.kext/Contents/PlugIns/New.kext");
    own.bundles.push(plugin);
    own.bundles.retain(|bundle| bundle.path.as_str() != "Lilu.kext");
    let problems = check_catalogue(&own).unwrap();
    assert!(problems.len() == 2 && problems[0].contains("Lilu") && problems[1].contains("New.kext"));
}

#[test]
fn the_wifi_settings_of_itlwm() {
    let sample = "<dict><key>CFBundleIdentifier</key><string>com.zxystd.itlwm</string><key>IOKitPersonalities</key><dict><key>itlwm</key><dict>
        <key>WiFiConfig</key><dict><key>WiFi_1</key><dict><key>ssid</key><string>Sample</string><key>password</key><string>sample-password</string></dict>
        <key>WiFi_12</key><dict/><key>Other</key><true/></dict></dict></dict></dict>";
    let networks = |file: &Private<Vec<u8>>| {
        let list = Plist::read(file.expose()).unwrap();
        list.get("IOKitPersonalities").unwrap().get("itlwm").unwrap().get("WiFiConfig").unwrap().clone()
    };
    // T4: no sample network stays.
    let clean = clean_itlwm_plist(&xml(sample), None).unwrap();
    assert_eq!(networks(&clean), Plist::Dict(vec![("Other".into(), Plist::Bool(true))]));
    // U15: with consent, one network, and it never shows up in a log.
    let login = WifiLogin { ssid: Private::new("Example <net>".into()), password: Private::new("S3cret!".into()) };
    let file = clean_itlwm_plist(&xml(sample), Some(&login)).unwrap();
    let network = networks(&file);
    assert_eq!(network.get("WiFi_1").unwrap().get("password").unwrap().text(), Some("S3cret!"));
    assert_eq!(network.get("WiFi_1").unwrap().get("ssid").unwrap().text(), Some("Example <net>"));
    assert!(!format!("{login:?} {file:?}").contains("S3cret"));
    assert!(clean_itlwm_plist(&xml("<dict/>"), None).is_err());
    // An update of the driver keeps the networks of the person, and nothing of the sample.
    let updated = keep_itlwm_networks(file.expose(), &xml(sample)).unwrap();
    assert_eq!(Plist::read(updated.expose()), Plist::read(file.expose()));
    assert!(keep_itlwm_networks(&xml("<dict/>"), &xml(sample)).is_none());
}

fn port(index: u8, speed: UsbSpeed, plug: UsbPlug) -> UsbMapPort {
    UsbMapPort { index, speed, plug, used_in_check: false }
}

fn map(matcher: ControllerMatch, ports: Vec<UsbMapPort>) -> UsbMapController {
    UsbMapController { matcher, xhci: true, ports }
}

#[test]
fn usb_maps() {
    let by_id = || ControllerMatch::PciId { id: pci("8086-06ED"), subsystem: Some(SubsystemId::new(0x1043, 0x8694)) };
    let ports = vec![port(17, UsbSpeed::Super, UsbPlug::TypeAUsb3), port(1, UsbSpeed::High, UsbPlug::Internal)];
    let mut pc = Pc::desktop(MacRelease::Ventura);
    let place = map(ControllerMatch::Place(0, 20, 0), vec![port(3, UsbSpeed::High, UsbPlug::TypeAUsb2)]);
    pc.usb_map = Some(UsbMap { controllers: vec![map(by_id(), ports), place], ..UsbMap::default() });
    let plan = pc.plan(); // U17
    assert!(has(&plan, "HackbookUSB") && !has(&plan, "UTBDefault") && !has(&plan, "USBToolBox") && !notices(&plan).contains(&"usbNotMapped"));
    assert_eq!(find(&plan, "HackbookUSB").component, None);
    assert_eq!(plan.generated.len(), 1);
    assert_eq!(plan.generated[0].path.as_str(), "EFI/OC/Kexts/HackbookUSB.kext/Contents/Info.plist");
    let FileSource::Generated(bytes) = &plan.generated[0].source else { panic!() };
    let info = Plist::read(bytes).unwrap();
    let first = info.get("IOKitPersonalities").unwrap().get("Controller 1").unwrap();
    // Apple's driver, for the Mac model that goes into the settings.
    let word = |entry: &Plist, key: &str| entry.get(key).and_then(Plist::text).map(str::to_owned);
    assert_eq!(word(first, "CFBundleIdentifier").as_deref(), Some("com.apple.driver.AppleUSBHostMergeProperties"));
    assert_eq!(word(first, "IOClass").as_deref(), Some("AppleUSBHostMergeProperties"));
    assert_eq!(word(first, "IOProviderClass").as_deref(), Some("AppleUSBHostController"));
    assert_eq!(word(first, "model"), Some(pc.smbios.model.to_string()));
    let same = first.get("IOParentMatch").unwrap().get("IOPropertyMatch").unwrap();
    for (key, id) in [("vendor-id", [0x86, 0x80]), ("device-id", [0xed, 0x06]), ("subsystem-vendor-id", [0x43, 0x10]), ("subsystem-id", [0x94, 0x86])] {
        assert_eq!(same.get(key), Some(&Plist::Data(vec![id[0], id[1], 0, 0])), "{key}");
    }
    let second = info.get("IOKitPersonalities").unwrap().get("Controller 2").unwrap();
    assert_eq!(second.get("IOParentMatch").unwrap().get("IOPropertyMatch").unwrap().get("pcidebug").unwrap().text(), Some("0:20:0"));
    assert_eq!(info.get("OSBundleLibraries"), Some(&Plist::Dict(vec![])));
    let merged = first.get("IOProviderMergeProperties").unwrap();
    assert_eq!(merged.get("port-count"), Some(&Plist::Data(vec![0x11, 0, 0, 0]))); // U16
    let fast = merged.get("ports").unwrap().get("SS01").unwrap();
    assert_eq!(fast.get("port"), Some(&Plist::Data(vec![0x11, 0, 0, 0])));
    assert_eq!(fast.get("UsbConnector"), Some(&Plist::Integer(3)));
    // The names in macOS Tahoe. Without them it switches every port off.
    assert_eq!(fast.get("usb-port-number"), fast.get("port"));
    assert_eq!(fast.get("usb-port-type"), fast.get("UsbConnector"));
    assert_eq!(merged.get("ports").unwrap().get("HS01").unwrap().get("UsbConnector"), Some(&Plist::Integer(255)));
    // The metadata in the plan is what the reader finds in the file.
    let read = BundleMeta::read("hackbook".parse().unwrap(), path("HackbookUSB.kext"), path("Contents/Info.plist"), bytes, |_| false);
    assert_eq!(Some(read.unwrap().identifier), find(&plan, "HackbookUSB").identifier);

    let same = UsbMap { controllers: vec![map(by_id(), vec![port(1, UsbSpeed::High, UsbPlug::TypeAUsb2)]); 2], ..UsbMap::default() };
    let plist = |map: &UsbMap| usb_map_plist(map, &pc.smbios.model, MacRelease::Ventura);
    assert!(plist(&same).is_err() && plist(&UsbMap::default()).is_err());
}

/// Find Out Why may see the files on another PC, so they say that the person has chosen the ports.
#[test]
fn a_usb_map_made_by_hand_says_so() {
    let place = map(ControllerMatch::Place(0, 20, 0), vec![port(3, UsbSpeed::High, UsbPlug::TypeAUsb2)]);
    let usual = UsbMap { controllers: vec![place], ..UsbMap::default() };
    let by_hand = UsbMap { by_hand: true, ..usual.clone() };
    let info = |map: &UsbMap| Plist::read(&usb_map_plist(map, &"iMac19,1".parse().unwrap(), MacRelease::Sequoia).unwrap()).unwrap();
    assert_eq!((info(&usual).get(USB_BY_HAND), info(&by_hand).get(USB_BY_HAND)), (None, Some(&Plist::Bool(true))));
    let bytes = |map: &UsbMap| usb_map_plist(map, &"iMac19,1".parse().unwrap(), MacRelease::Sequoia).unwrap();
    assert!(is_usb_map_by_hand(&bytes(&by_hand)) && !is_usb_map_by_hand(&bytes(&usual)) && !is_usb_map_by_hand(b"no list"));
    // This key is all that is different.
    let Plist::Dict(mut keys) = info(&by_hand) else { panic!() };
    keys.retain(|(key, _)| key != USB_BY_HAND);
    assert_eq!(Plist::Dict(keys), info(&usual));
    // Files with it are other files. Whether a port was used in the check makes no difference to them.
    let mut seen = usual.clone();
    seen.controllers[0].ports[0].used_in_check = true;
    assert!(!usual.makes_the_same(&by_hand) && usual.makes_the_same(&seen));
    // The files come with a word about it, and Find Out Why looks for the key in the same place.
    let plan_with = |map: &UsbMap| {
        let mut pc = Pc::desktop(MacRelease::Ventura);
        pc.usb_map = Some(map.clone());
        pc.plan()
    };
    assert!(notices(&plan_with(&by_hand)).contains(&"usbByHand") && !notices(&plan_with(&usual)).contains(&"usbByHand"));
    assert_eq!(plan_with(&by_hand).generated[0].path.as_str(), USB_MAP_INFO);
    // An older Hackbook has kept a map without it.
    let mut old = serde_json::to_value(&by_hand).unwrap();
    old.as_object_mut().unwrap().remove("by_hand");
    assert_eq!(serde_json::from_value::<UsbMap>(old).unwrap(), usual);
}

/// So Hackbook sees after a restart whether finished files have the last choice.
#[test]
fn a_usb_map_is_found_again_in_the_files() {
    let place = |device, ports| map(ControllerMatch::Place(0, device, 0), ports);
    let first = || place(20, vec![port(3, UsbSpeed::High, UsbPlug::TypeAUsb2), port(4, UsbSpeed::High, UsbPlug::Internal)]);
    let second = || place(21, vec![port(1, UsbSpeed::Super, UsbPlug::TypeAUsb3)]);
    let both = UsbMap { controllers: vec![first(), second()], ..UsbMap::default() };
    for apple_names in [false, true] {
        let with = UsbMap { apple_names, open: vec![ControllerMatch::Place(0, 26, 0)], ..both.clone() };
        let bytes = usb_map_plist(&with, &"iMac19,1".parse().unwrap(), MacRelease::Sequoia).unwrap();
        // The order of the controllers makes no difference, and neither does who has chosen the ports.
        let turned = UsbMap { controllers: vec![second(), first()], by_hand: true, ..with.clone() };
        assert!(turned.controllers != with.controllers && UsbMap { by_hand: false, ..turned.clone() }.makes_the_same(&with));
        assert_eq!((is_usb_map_of(&bytes, &with), is_usb_map_of(&bytes, &turned)), (Some(true), Some(true)));
        let mut fewer = with.clone();
        fewer.controllers[0].ports.pop();
        let mut other_plug = with;
        other_plug.controllers[0].ports[0].plug = UsbPlug::TypeCUsb2;
        assert_eq!((is_usb_map_of(&bytes, &fewer), is_usb_map_of(&bytes, &other_plug)), (Some(false), Some(false)));
        assert!(!fewer.makes_the_same(&both) && !both.makes_the_same(&fewer));
    }
    assert_eq!(is_usb_map_of(b"no list", &both), None);
}

/// Before Catalina, macOS has another driver for maps.
#[test]
fn a_usb_map_for_old_macos() {
    for (release, class) in [(MacRelease::HighSierra, "AppleUSBMergeNub"), (MacRelease::Mojave, "AppleUSBMergeNub"), (MacRelease::Catalina, "AppleUSBHostMergeProperties"), (MacRelease::Tahoe, "AppleUSBHostMergeProperties")] {
        let place = map(ControllerMatch::Place(0, 20, 0), vec![port(3, UsbSpeed::High, UsbPlug::TypeAUsb2)]);
        let bytes = usb_map_plist(&UsbMap { controllers: vec![place], ..UsbMap::default() }, &"iMac19,1".parse().unwrap(), release).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains(&format!("<string>com.apple.driver.{class}</string>")) && text.contains(&format!("<string>{class}</string>")), "{release:?}");
        assert!(!text.contains("USBToolBox"));
    }
}

/// Apple's driver would add its own map for a controller called `XHC1` to ours. USBToolBox clears it away.
#[test]
fn a_controller_with_a_name_of_apple_needs_usbtoolbox() {
    let name = |path: &str| is_name_of_apple(&path.parse().unwrap());
    assert!(["\\_SB.PCI0.XHC1", "\\_SB.PCI0.EHC1", "\\_SB.PCI0.EHC2", "\\_SB.PCI0.GP17.XHC1"].into_iter().all(name));
    assert!(!["\\_SB.PCI0.XHC", "\\_SB.PCI0.XHCI", "\\_SB.PCI0.GP17.XHC0", "\\_SB.PCI0.PTXH", "\\_SB.PCI0.XH00"].into_iter().any(name));
    let mut pc = Pc::desktop(MacRelease::Tahoe);
    let place = map(ControllerMatch::Place(0, 20, 0), vec![port(3, UsbSpeed::High, UsbPlug::TypeAUsb2)]);
    let open = vec![ControllerMatch::Place(0, 26, 0)];
    pc.usb_map = Some(UsbMap { controllers: vec![place], open: open.clone(), ..UsbMap::default() });
    let personalities = |plan: &KextPlan| {
        let FileSource::Generated(bytes) = &plan.generated[0].source else { panic!() };
        String::from_utf8(bytes.to_vec()).unwrap()
    };
    let plan = pc.plan();
    assert!(!has(&plan, "USBToolBox"));
    assert_eq!(personalities(&plan).matches("IOProviderClass").count(), 1, "nothing to say about the other controller");
    pc.usb_map.as_mut().unwrap().apple_names = true;
    let plan = pc.plan();
    let names: Vec<_> = plan.ordered.iter().map(|kext| kext.bundle_path.as_str()).collect();
    let at = |name| names.iter().position(|n| *n == name);
    assert!(at("USBToolBox.kext").unwrap() < at("HackbookUSB.kext").unwrap() && at("UTBDefault.kext").is_none());
    let text = personalities(&plan);
    assert!(text.contains("com.dhinakg.USBToolBox.kext") && text.contains("usb-port-number") && !text.contains("AppleUSBHostMergeProperties"));
    assert_eq!(text.matches("IOProviderClass").count(), 2);
}

#[test]
fn only_fifteen_usb_ports() {
    let mut ports: Vec<_> = (1..=10).map(|n| port(n, UsbSpeed::High, UsbPlug::TypeAUsb2)).collect();
    ports.extend((11..=18).map(|n| port(n, UsbSpeed::Super, UsbPlug::TypeAUsb3)));
    ports[8].plug = UsbPlug::Internal;
    ports[9].used_in_check = true;
    let controller = map(ControllerMatch::AcpiName("\\_SB.PCI0.XHC".parse().unwrap()), ports);
    let (kept, left_out) = controller.split_ports();
    let numbers = |ports: &[UsbMapPort]| ports.iter().map(|port| port.index).collect::<Vec<_>>();
    assert_eq!(numbers(&kept), [1, 2, 3, 4, 5, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18]);
    assert_eq!(numbers(&left_out), [6, 7, 8]);
    let mut pc = Pc::desktop(MacRelease::Ventura);
    pc.usb_map = Some(UsbMap { controllers: vec![controller], ..UsbMap::default() });
    assert!(notices(&pc.plan()).contains(&"usbPortsLeftOut"));
}
