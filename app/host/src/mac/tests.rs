use super::read::*;
use super::sleep::last_rest;
use super::*;
use std::collections::BTreeMap;

const PROFILES: [&str; 2] = [include_str!("samples/profile-15.json"), include_str!("samples/profile-26.json")];

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

/// These virtual machines have a picture with a driver, sound that goes nowhere, and a Bluetooth chip that is not there.
#[test]
fn the_real_lists_of_macos_15_and_26() {
    for text in PROFILES {
        let profile = json(text);
        assert_eq!(graphics(&profile), [Graphics { name: "Apple Paravirtualized Graphics Device".into(), driver: true, vram: Some("64 MB".into()) }]);
        assert_eq!(sound(&profile), Some(Sound { own: false, output: Some("Null Audio Device".into()) }));
        assert_eq!(bluetooth(&profile), None);
    }
    for (ports, root, disks) in [
        (&include_bytes!("samples/ports-15.plist")[..], &include_bytes!("samples/root-15.plist")[..], &include_bytes!("samples/disks-15.plist")[..]),
        (include_bytes!("samples/ports-26.plist"), include_bytes!("samples/root-26.plist"), include_bytes!("samples/disks-26.plist")),
    ] {
        assert_eq!(usb(ports), Some(Usb { ports: 15, too_many: false }));
        assert_eq!(home_partition(root).as_deref(), Some("disk0s2"));
        assert_eq!(whole_disk("disk0s2").as_deref(), Some("disk0"));
        let list = plist::Value::from_reader_xml(disks).unwrap();
        let id = list.as_dictionary().unwrap()["AllDisksAndPartitions"].as_array().unwrap()[0].as_dictionary().unwrap()["Partitions"].as_array().unwrap()[0].as_dictionary().unwrap()["DiskUUID"].as_string().unwrap().to_owned();
        assert_eq!(disk_with(disks, &id.to_ascii_lowercase()).as_deref(), Some("disk0"));
        assert_eq!(disk_with(disks, "00000000-0000-0000-0000-000000000000"), None);
    }
}

#[test]
fn pictures_with_and_without_a_driver() {
    let cards = graphics(&json(r#"{"SPDisplaysDataType": [
        {"_name": "kHW_AMDRadeonRX6600Item", "sppci_model": "Radeon RX 6600", "spdisplays_mtlgpufamilysupport": "spdisplays_metal3"},
        {"_name": "NVIDIA GeForce GTX 770", "sppci_model": "NVIDIA GeForce GTX 770", "spdisplays_vram": "7 MB"},
        {"_name": "Intel HD Graphics 630", "sppci_model": "Intel HD Graphics 630", "spdisplays_metal": "spdisplays_supported"},
        {"_name": "Old", "spdisplays_metal": "spdisplays_notsupported"}]}"#));
    assert_eq!(cards.iter().map(|card| (card.name.as_str(), card.driver)).collect::<Vec<_>>(),
        [("Radeon RX 6600", true), ("NVIDIA GeForce GTX 770", false), ("Intel HD Graphics 630", true), ("Old", false)]);
    assert!(graphics(&serde_json::Value::Null).is_empty());
}

#[test]
fn sound_of_the_pc_itself() {
    let heard = sound(&json(r#"{"SPAudioDataType": [{"_items": [
        {"_name": "Built-in Output", "coreaudio_default_audio_output_device": "spaudio_yes", "coreaudio_device_output": 2,
         "coreaudio_device_transport": "coreaudio_device_type_builtin", "coreaudio_output_source": "Headphones"},
        {"_name": "Built-in Input", "coreaudio_device_input": 2, "coreaudio_device_transport": "coreaudio_device_type_builtin"}]}]}"#));
    assert_eq!(heard, Some(Sound { own: true, output: Some("Headphones".into()) }));
    // Only a microphone is no sound.
    let screen = sound(&json(r#"{"SPAudioDataType": [{"_items": [
        {"_name": "LG HDR 4K", "coreaudio_default_audio_output_device": "spaudio_yes", "coreaudio_device_output": 2,
         "coreaudio_device_transport": "coreaudio_device_type_displayport", "coreaudio_output_source": "spaudio_default_source"},
        {"_name": "Built-in Input", "coreaudio_device_input": 2, "coreaudio_device_transport": "coreaudio_device_type_builtin"}]}]}"#));
    assert_eq!(screen, Some(Sound { own: false, output: Some("LG HDR 4K".into()) }));
    assert_eq!(sound(&json(r#"{"SPAudioDataType": []}"#)), Some(Sound::default()));
    assert_eq!(sound(&serde_json::Value::Null), None);
}

#[test]
fn radios() {
    let new = |state: &str| json(&format!(r#"{{"SPBluetoothDataType": [{{"controller_properties": {{"controller_address": "00:1A:7D:00:00:01", "controller_state": "{state}"}}}}]}}"#));
    assert_eq!((bluetooth(&new("attrib_on")), bluetooth(&new("attrib_off"))), (Some(true), Some(false)));
    let old = json(r#"{"SPBluetoothDataType": [{"local_device_title": {"general_address": "00-1A-7D-00-00-01", "general_power": "attrib_On"}}]}"#);
    assert_eq!(bluetooth(&old), Some(true));

    let ports = "\nHardware Port: Ethernet\nDevice: en0\nEthernet Address: 00:00:00:00:00:00\n\nHardware Port: Wi-Fi\nDevice: en1\nEthernet Address: 00:00:00:00:00:00\n";
    assert_eq!(wifi_device(ports).as_deref(), Some("en1"));
    assert_eq!(wifi_device("\nHardware Port: Ethernet\nDevice: en0\n"), None);
    assert_eq!(wifi_on("Wi-Fi Power (en1): On\n"), Some(true));
    assert_eq!(wifi_on("Wi-Fi Power (en1): Off\n"), Some(false));
    assert_eq!(wifi_on("en0 is not a Wi-Fi interface.\n"), None);
}

#[test]
fn versions_and_the_place_of_opencore() {
    assert_eq!(macos_version("15.8.4\n").as_deref(), Some("15.8.4"));
    assert_eq!(macos_version("not found"), None);
    let line = "4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102:opencore-version\tREL-108-2026-09-28\n";
    assert_eq!(opencore_version(line).as_deref(), Some("1.0.8"));
    assert_eq!(opencore_version("x\tDBG-107-2026-06-01").as_deref(), Some("1.0.7"));
    assert_eq!(opencore_version("x\tsomething"), None);
    let path = r"x	PciRoot(0x0)/Pci(0x1D,0x0)/Pci(0x0,0x0)/NVMe(0x1,00-00-00-00-00-00-00-00)/HD(1,GPT,69a8af57-a334-4e4e-a7d7-b8d79450e169,0x28,0x64000)/\EFI\OC\OpenCore.efi";
    assert_eq!(partition_uuid(path).as_deref(), Some("69A8AF57-A334-4E4E-A7D7-B8D79450E169"));
    assert_eq!(partition_uuid("x\tHD(1,MBR,0x12345678,0x800,0x1000)"), None);
    let info = |bus: &str| format!(r#"<plist version="1.0"><dict><key>MediaName</key><string>SanDisk  Ultra Media</string><key>BusProtocol</key><string>{bus}</string></dict></plist>"#);
    assert_eq!(drive(info("USB").as_bytes()), Some(Drive { name: "SanDisk Ultra".into(), usb: true }));
    assert!(!drive(info("PCI-Express").as_bytes()).unwrap().usb);
}

#[test]
fn macos_leaves_out_ports_after_the_fifteenth() {
    let ports = |controller: u64, count: u64| (1..=count).map(move |port| format!("<dict><key>locationID</key><integer>{}</integer></dict>", controller << 24 | port << 20));
    let list = |ports: Vec<String>| usb(format!(r#"<plist version="1.0"><array>{}</array></plist>"#, ports.concat()).as_bytes());
    assert_eq!(list(ports(0x14, 11).collect()), Some(Usb { ports: 11, too_many: false }));
    assert_eq!(list(ports(0x14, 12).chain(ports(0x02, 12)).collect()), Some(Usb { ports: 24, too_many: false }));
    // More than fifteen need a second digit.
    let many = (0..16).map(|port: u64| format!("<dict><key>locationID</key><integer>{}</integer></dict>", 0x14 << 24 | port << 20)).collect();
    assert_eq!(list(many), Some(Usb { ports: 16, too_many: true }));
    assert_eq!(list(vec!["<dict><key>locationID</key><integer>336658432</integer></dict>".into()]), None);
    assert_eq!(list(Vec::new()), None);
}

const NIGHT: &str = "\
2026-12-20 18:00:00 +0100 Sleep               \tEntering Sleep state due to 'Software Sleep pid=140':TCPKeepAlive=active Using AC (Charge:0%) 300 secs
2026-12-20 18:05:00 +0100 Wake                \tWake from Normal Sleep [CDNVA] : due to PWRB/UserActivity Assertion Using AC (Charge:0%)
2026-12-20 23:10:12 +0100 Sleep               \tEntering Sleep state due to 'Software Sleep pid=140':TCPKeepAlive=active Using AC (Charge:0%) 9115 secs
2026-12-21 00:30:00 +0100 DarkWake            \tDarkWake from Normal Sleep [CDN] : due to RTC/Maintenance Using AC (Charge:0%) 45 secs
2026-12-21 00:30:45 +0100 Sleep               \tEntering Sleep state due to 'Maintenance Sleep':TCPKeepAlive=active Using AC (Charge:0%)
2026-12-21 01:42:07 +0100 Assertions          \tPID 1(x) Created InternalPreventSleep \"x\" due to XHC1
2026-12-21 01:42:07 +0100 Wake                \tDarkWake to FullWake from Normal Sleep [CDNVA] : due to XHC1/HID Activity Using AC (Charge:0%)
2026-12-21 01:42:09 +0100 Wake Requests       \t[process=powerd request=Maintenance deltaSecs=3600]
2026-12-21 01:52:00 +0100 Sleep               \tEntering Sleep state due to 'Idle Sleep':TCPKeepAlive=active Using AC (Charge:0%) 4980 secs
2026-12-21 07:30:44 +0100 Wake                \tWake from Normal Sleep [CDNVA] : due to PWRB/UserActivity Assertion Using AC (Charge:0%)
2026-12-21 12:00:00 +0100 Sleep               \tEntering Sleep state due to 'Software Sleep pid=140':TCPKeepAlive=active Using AC (Charge:0%) 60 secs
2026-12-21 12:01:00 +0100 Wake                \tWake from Normal Sleep [CDNVA] : due to PWRB/UserActivity Assertion Using AC (Charge:0%)
2026-12-21 13:00:00 +0100 Sleep               \tEntering Sleep state due to 'Software Sleep pid=140':TCPKeepAlive=active Using AC (Charge:0%)
";

#[test]
fn the_night_and_not_the_minute_at_noon() {
    let rest = last_rest(NIGHT).unwrap();
    assert_eq!(rest.day, "2026-12-20");
    let moments: Vec<_> = rest.moments.iter().map(|m| (m.at.as_str(), m.woke, m.alone)).collect();
    assert_eq!(moments, [("23:10", None, false), ("01:42", Some(Cause::Usb), true), ("01:52", None, false), ("07:30", Some(Cause::PowerButton), false)]);
    assert_eq!((rest.asleep / 60, rest.long / 60), (8, 8));
    assert_eq!(rest.long - rest.asleep, 10);
    // A log without any sleep, such as the one of a virtual machine.
    assert_eq!(last_rest("Time stamp  Domain\n2026-12-24 13:15:27 +0000 Start  \tpowerd process is started\n"), None);
    assert_eq!(last_rest(""), None);
}

#[test]
fn the_clocks_change_at_night() {
    let log = "2026-10-25 01:30:00 +0200 Sleep \tEntering Sleep state due to 'x'\n2026-10-25 02:30:00 +0100 Wake \tWake from Normal Sleep [C] : due to RTC/x\n";
    assert_eq!(last_rest(log).unwrap().long, 120);
}

struct Made(BTreeMap<String, Vec<u8>>);

impl Programs for Made {
    fn ask(&self, program: &str, arguments: &[&str]) -> Option<Vec<u8>> {
        self.0.get(&format!("{} {}", program.rsplit('/').next()?, arguments.join(" "))).cloned()
    }
}

#[test]
fn all_of_it_together_and_nothing_at_all() {
    assert_eq!(look(&Made(BTreeMap::new())), Seen::default());
    let answer = |text: &str| text.as_bytes().to_vec();
    let id = |bytes: &[u8]| {
        let text = std::str::from_utf8(bytes).unwrap();
        text.split("<key>DiskUUID</key>").nth(1).unwrap().split("<string>").nth(1).unwrap()[..36].to_owned()
    };
    let disks = include_bytes!("samples/disks-15.plist").to_vec();
    let drive = r#"<plist version="1.0"><dict><key>MediaName</key><string>WD Blue SN570</string><key>BusProtocol</key><string>PCI-Express</string></dict></plist>"#;
    let made = Made(BTreeMap::from([
        ("sw_vers -productVersion".into(), answer("15.8.4\n")),
        (format!("nvram {OPENCORE}:opencore-version"), answer("x\tREL-108-2026-09-28\n")),
        (format!("nvram {OPENCORE}:boot-path"), answer(&format!("x\tHD(1,GPT,{},0x28,0x64000)/x", id(&disks)))),
        ("diskutil list -plist".into(), disks),
        ("diskutil info -plist /".into(), include_bytes!("samples/root-15.plist").to_vec()),
        ("diskutil info -plist disk0".into(), answer(drive)),
        ("networksetup -listallhardwareports".into(), answer("Hardware Port: Wi-Fi\nDevice: en1\n")),
        ("networksetup -getairportpower en1".into(), answer("Wi-Fi Power (en1): On\n")),
        ("pmset -g log".into(), answer(NIGHT)),
    ]));
    let seen = look(&made);
    assert_eq!((seen.macos.as_deref(), seen.opencore.as_deref(), seen.wifi), (Some("15.8.4"), Some("1.0.8"), Some(true)));
    assert_eq!(seen.home, seen.started);
    assert_eq!(seen.home.unwrap().name, "WD Blue SN570");
    assert_eq!(seen.rest.unwrap().moments.len(), 4);
}

/// Two drives with a start area, and a stick with the old scheme whose first partition has startup files.
/// The folders of macOS begin with a slash, so real folders of Windows do not fit here.
#[cfg(unix)]
fn drives(folder: &std::path::Path, open: bool) -> Made {
    let text = |bytes: &str| bytes.as_bytes().to_vec();
    let plist = |inside: String| text(&format!("<plist version=\"1.0\">{inside}</plist>"));
    let part = |id: &str, content: &str, uuid: &str, place: Option<&str>| format!("<dict><key>DeviceIdentifier</key><string>{id}</string><key>Content</key><string>{content}</string>{uuid}{}</dict>",
        place.map(|place| format!("<key>MountPoint</key><string>{place}</string>")).unwrap_or_default());
    let uuid = |digit: &str| format!("<key>DiskUUID</key><string>{}-0000-0000-0000-000000000000</string>", digit.repeat(8));
    let disk = |parts: &[String]| format!("<dict><key>Partitions</key><array>{}</array></dict>", parts.concat());
    let stick = folder.join("stick");
    let list = [
        disk(&[part("disk0s1", "EFI", &uuid("a"), None), part("disk0s2", "Microsoft Basic Data", &uuid("b"), Some("/Volumes/Windows"))]),
        disk(&[part("disk1s1", "EFI", &uuid("c"), None), part("disk1s2", "Apple_APFS", &uuid("d"), None)]),
        disk(&[part("disk3s1", "DOS_FAT_32", "", Some(stick.to_str().unwrap()))]),
    ];
    let drive = |name: &str, bus: &str| plist(format!("<dict><key>MediaName</key><string>{name}</string><key>BusProtocol</key><string>{bus}</string></dict>"));
    let place = if open { format!("<key>MountPoint</key><string>{}</string>", folder.join("efi").display()) } else { "<key>MountPoint</key><string></string>".into() };
    Made(BTreeMap::from([
        ("diskutil list -plist".into(), plist(format!("<dict><key>AllDisksAndPartitions</key><array>{}</array></dict>", list.concat()))),
        ("diskutil info -plist /".into(), plist("<dict><key>APFSPhysicalStores</key><array><dict><key>APFSPhysicalStore</key><string>disk1s2</string></dict></array></dict>".into())),
        ("diskutil info -plist disk0".into(), drive("Crucial MX500", "SATA")),
        ("diskutil info -plist disk1".into(), drive("WD Blue SN570", "PCI-Express")),
        ("diskutil info -plist disk1s1".into(), plist(format!("<dict>{place}</dict>"))),
        ("diskutil info -plist disk3".into(), drive("SanDisk Ultra", "USB")),
        ("osascript -e do shell script \"/usr/sbin/diskutil mount disk1s1\" with prompt \"Hackbook wants to open the startup files of this PC.\" with administrator privileges".into(), text("Volume EFI on disk1s1 mounted")),
    ]))
}

#[cfg(unix)]
#[test]
fn where_the_startup_files_can_be() {
    let folder = std::env::temp_dir().join(format!("hackbook-areas-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("stick/EFI/OC")).unwrap();
    let mut made = drives(&folder, true);
    let names = |made: &Made| disks::areas(made).into_iter().map(|area| (area.partition, area.home, area.started, area.drive.usb)).collect::<Vec<_>>();
    // The drive of macOS comes first, and the stick last. The part with Windows is none.
    assert_eq!(names(&made), [("disk1s1".into(), true, false, false), ("disk0s1".into(), false, false, false), ("disk3s1".into(), false, false, true)]);
    made.0.insert(format!("nvram {OPENCORE}:boot-path"), b"x\tHD(1,GPT,AAAAAAAA-0000-0000-0000-000000000000,0x28,0x64000)/x".to_vec());
    assert_eq!(names(&made)[0], ("disk0s1".into(), false, true, false));
    assert_eq!(disks::open(&made, "disk1s1"), Some(folder.join("efi")));
    // The person said no, and a name that is none never becomes a command.
    assert_eq!(disks::open(&made, "disk0s1"), None);
    made.0.insert("osascript".into(), Vec::new());
    for name in ["disk1s1; ls", "disk1", "disk1s", "sdb1", "disk1s1s2", ""] {
        assert_eq!(disks::open(&made, name), None);
    }
    assert_eq!(disks::folder(&drives(&folder, false), "disk1s1"), None);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_apple_offers() {
    let list = "Software Update Tool\n\nFinding available software\nSoftware Update found the following new or updated software:\n* Label: macOS Sequoia 15.8.5-24H510\n\tTitle: macOS Sequoia 15.8.5, Version: 15.8.5, Size: 1573241KiB, Recommended: YES, Action: restart, \n* Label: Safari18-18.6\n\tTitle: Safari, Version: 18.6, Size: 150000KiB, Recommended: YES, \n* Label: macOS Tahoe 26.7.5-25G500\n\tTitle: macOS Tahoe 26.7.5, Version: 26.7.5, Size: 8573241KiB, Recommended: YES, Action: restart, \n";
    assert_eq!(read::offers(list).into_iter().map(|offer| (offer.title, offer.version)).collect::<Vec<_>>(), [("macOS Sequoia 15.8.5".into(), "15.8.5".into()), ("macOS Tahoe 26.7.5".into(), "26.7.5".into())]);
    assert!(read::offers("No new software available.").is_empty());
}

#[test]
fn the_sound_chip_the_tables_and_the_start() {
    let chips = |ids: &[u32]| format!("<plist version=\"1.0\"><array>{}</array></plist>", ids.iter().map(|id| format!("<dict><key>IOHDACodecVendorID</key><integer>{id}</integer></dict>")).collect::<String>());
    // The graphics card is asked first, and has no sockets.
    assert_eq!(read::sound_chip(chips(&[0x8086_280B, 0x10EC_0897]).as_bytes()), Some((0x10EC, 0x0897)));
    assert_eq!(read::sound_chip(chips(&[0x1002_AA01]).as_bytes()), None);
    let all = r#"<plist version="1.0"><array><dict><key>ACPI Tables</key><dict><key>SSDT-10</key><data>Mw==</data><key>SSDT</key><data>MQ==</data><key>DSDT</key><data>MA==</data><key>SSDT-2</key><data>Mg==</data></dict></dict></array></plist>"#;
    assert_eq!(read::tables(all.as_bytes()), [b"0", b"1", b"2", b"3"]);
    assert!(read::tables(b"").is_empty());
    assert_eq!(boot_time("{ sec = 1766570000, usec = 551233 } Thu Dec 24 09:53:20 2026"), Some(1_766_570_000));
    assert_eq!(boot_time("?"), None);
}

#[test]
fn wake_requests_are_not_wakes_and_ioaudiohda_reports_codec() {
    let log = "\
2026-12-22 00:19:00 -0300 Sleep               \tEntering Sleep state due to 'Idle Sleep': Using AC (Charge:100%) 290 secs
2026-12-22 00:19:02 -0300 Wake Requests       \t[process=PowerUIAgent request=Maintenance deltaSecs=298 wakeAt=2026-12-22 00:24:00]
2026-12-22 00:23:50 -0300 DarkWake            \tDarkWake from Normal Sleep [CDN] : due to RTC/Maintenance Using AC (Charge:100%) 45 secs
2026-12-22 00:24:35 -0300 Sleep               \tEntering Sleep state due to 'Maintenance Sleep': Using AC (Charge:100%) 258 secs
2026-12-22 00:24:36 -0300 Wake Requests       \t[process=powerd request=UserWake deltaSecs=252 wakeAt=2026-12-22 00:28:49]
2026-12-22 00:32:30 -0300 Wake                \tWake from Normal Sleep [CDNVA] : due to PBTN/User Using AC (Charge:100%)
";
    let rest = sleep::last_rest(log).unwrap();
    assert_eq!(rest.day, "2026-12-22");
    assert_eq!(rest.asleep, 13);
    assert_eq!(rest.long, 13);
    assert_eq!(rest.moments.len(), 2);
    assert_eq!(rest.moments[0].woke, None);
    assert_eq!(rest.moments[1].woke, Some(Cause::PowerButton));
    assert!(!rest.moments[1].alone);

    let ioaudiohda = r#"<plist version="1.0"><array><dict><key>IOAudioHDACodecs</key><array>
        <dict><key>Address</key><integer>2</integer><key>VendorID</key><string>0x8086280b</string></dict>
        <dict><key>Address</key><integer>0</integer><key>VendorID</key><string>0x10ec0295</string></dict>
    </array></dict></array></plist>"#;
    assert_eq!(read::sound_chip_ioaudiohda(ioaudiohda.as_bytes()), Some((0x10EC, 0x0295)));

    let vtd_xml = r#"<plist version="1.0"><array><dict><key>IOInterruptControllers</key><array><string>IOPCIMessagedInterruptController</string><string>IOPCIMessagedInterruptController</string></array></dict></array></plist>"#;
    assert_eq!(read::vtd(vtd_xml.as_bytes()), Some(Vtd { active: true, drhd_units: 2 }));
    assert_eq!(read::vtd(b"<plist version=\"1.0\"><array/></plist>"), None);
    assert_eq!(read::thermal_limit("2026-12-25 CPU Power notify\n\tCPU_Speed_Limit \t= 100\n"), Some(100));
    assert_eq!(read::thermal_limit("Note: No thermal warning level has been recorded"), None);
    let nvme_yes = json(r#"{"SPNVMeDataType": [{"_items": [{"spnvme_trim_support": "spnvme_trim_yes"}]}]}"#);
    assert_eq!(read::nvme_trim(&nvme_yes), Some(true));
    assert_eq!(read::nvme_trim(&serde_json::Value::Null), None);
    let tb_xml = r#"<plist version="1.0"><array><dict><key>IOObjectClass</key><string>AppleThunderboltNHIType3</string></dict></array></plist>"#;
    assert_eq!(read::thunderbolt(tb_xml.as_bytes(), "AppleThunderboltNHI"), Some(Thunderbolt { active: true, driver: "AppleThunderboltNHIType3".into() }));
    assert_eq!(read::thunderbolt(b"<plist version=\"1.0\"><array/></plist>", "OpenUSB4"), None);
}
