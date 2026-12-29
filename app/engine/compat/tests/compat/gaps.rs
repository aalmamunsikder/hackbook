//! Gaps that the study of the reference found.

use hackbook_compat::{resolve, texts, why_not};
use hackbook_types::CpuCodename as C;
use hackbook_types::MacRelease::*;
use hackbook_types::*;

use crate::pcs::*;

fn desktop() -> Pc {
    Pc::desktop(C::CoffeeLakeS, "Intel Core i5-8400").igpu("8086-3E92")
}

/// Title, meaning and next step in one line.
fn words(message: &Message) -> String {
    let text = texts::fill(message).unwrap();
    format!("{}. {} {}", text.title, text.body, text.next)
}

fn verdict(report: &CompatReport, category: DeviceCategory) -> &DeviceVerdict {
    report.devices.iter().find(|device| device.category == category).unwrap()
}

fn warning<'a>(report: &'a CompatReport, key: &str) -> &'a Message {
    report.warnings.iter().find(|message| message.key.as_str() == key).unwrap()
}

// --- AMD processors with macOS 26 -----------------------------------------------------

/// KC-07: the patches for 26.4 and later are new, so it is an experiment that people are told about.
#[test]
fn tahoe_is_an_experiment_on_an_amd_processor() {
    let old = Pc::desktop(C::Vermeer, "AMD FX-8350").no_avx2().edit(|p| {
        p.cpu.codename = Fact::default();
        p.cpu.signature = Some(CpuSignature { family: 0x15, model: 2, stepping: 0 });
    });
    // The maker is missing in some reports, but the code name tells it.
    let nameless = Pc::desktop(C::Raphael, "AMD Ryzen 5 7600").edit(|p| p.cpu.vendor = Fact::default());
    let pcs = [
        Pc::desktop(C::Vermeer, "AMD Ryzen 5 5600X").card("1002-73FF"),
        Pc::desktop(C::Vermeer, "AMD Ryzen 5 5600X").card("10DE-1004"),
        Pc::desktop(C::Vermeer, "AMD Ryzen 5 5600X").card("10DE-2503"),
        Pc::laptop(C::Cezanne, "AMD Ryzen 5 5600H").igpu("1002-1638").panel(igpu()),
        old.card("1002-67DF"),
        nameless.card("1002-73BF"),
    ];
    for pc in pcs {
        let report = pc.assess();
        let tahoe = report.release(Tahoe).unwrap();
        assert_eq!(tahoe.status, ReleaseStatus::Experimental);
        assert!(matches!(tahoe.offer, Offer::NotYet { .. }), "{:?}", tahoe.offer);
        assert!(has_problem(&report, Tahoe, "compat.release.tahoeProcessor"));
        assert_ne!(report.suggested, Some(Tahoe));
        assert!(report.consents.iter().any(|request| request.releases.contains(&Tahoe)));
    }
    let intel = desktop().assess();
    assert!(matches!(intel.release(Tahoe).unwrap().offer, Offer::NotYet { .. }));
    assert!(intel.consents.iter().any(|request| request.releases.contains(&Tahoe)));
}

// --- graphics that need a driver from volunteers ------------------------------------------

#[test]
fn graphics_with_a_driver_from_volunteers_do_not_simply_work() {
    let cards = [
        (Pc::desktop(C::Cezanne, "AMD Ryzen 7 5700G").igpu("1002-1638"), Sonoma),
        (Pc::desktop(C::Vermeer, "AMD Ryzen 5 5600X").card("10DE-2503"), Sequoia),
    ];
    for (pc, release) in cards {
        let report = pc.assess();
        let device = verdict(&report, DeviceCategory::Graphics);
        assert_eq!(device.message.key.as_str(), "compat.device.graphicsHard");
        assert!(!words(&device.message).contains("should work"));
        // The facts stay.
        assert!(device.support.contains_key(&release));
        assert_ne!(report.release(release).unwrap().features.graphics, FeatureState::Good);
        for key in ["compat.reason.notExperimental", "compat.reason.appleGraphics"] {
            assert!(!report.suggestion_reasons.iter().any(|reason| reason.as_str() == key), "{key}");
        }
    }
    let report = Pc::desktop(C::Cezanne, "AMD Ryzen 7 5700G").igpu("1002-1638").assess();
    assert!(has_problem(&report, Sonoma, "compat.release.communityGraphics"));
    // Apple has a driver for these up to some release, and the text names only those.
    for (pc, last) in [
        (Pc::desktop(C::Haswell, "Intel Core i5-4590").igpu("8086-0412"), "Monterey"),
        (desktop().card("10DE-1004").edit(|p| p.gpus.retain(|gpu| gpu.key == card())), "Big Sur"),
    ] {
        let message = verdict(&pc.assess(), DeviceCategory::Graphics).message.clone();
        assert_eq!((message.key.as_str(), message.args["releases"].as_str()), ("compat.device.some", &*format!("High Sierra to {last}")));
    }
}

// --- small devices ---------------------------------------------------------------------------

#[test]
fn small_devices_say_what_will_not_work() {
    let other = |kind, id| PeripheralDevice {
        key: DeviceKey::usb(1, &[3]),
        name: "Example part".into(),
        kind,
        bus: Bus::Usb,
        id,
        subsystem: None,
        pci: None,
        acpi_hid: None,
    };
    let category = |kind| if kind == PeripheralKind::CardReader { DeviceCategory::CardReader } else { DeviceCategory::FingerprintReader };
    let look = |kind, id| {
        let report = desktop().edit(|p| p.other.push(other(kind, id))).assess();
        let device = verdict(&report, category(kind));
        (device.known, device.support.is_empty(), device.message.key.to_string())
    };
    // Even without a number: macOS has a driver for none of them.
    assert_eq!(look(PeripheralKind::FingerprintReader, None), (true, true, "compat.device.fingerprintNo".into()));
    let reader = Some(HwId::Usb(UsbId::new(0x0bda, 0x0129)));
    assert_eq!(look(PeripheralKind::CardReader, reader), (true, false, "compat.device.cardReaderBeta".into()));
    // Nobody knows this one, and that is not a no.
    assert_eq!(look(PeripheralKind::CardReader, None), (false, true, "compat.device.notKnown".into()));

    let bluetooth = |vendor, product| {
        let report = desktop().bluetooth(vendor, product).assess();
        let device = verdict(&report, DeviceCategory::Bluetooth);
        (device.known, device.message.key.to_string())
    };
    assert_eq!(bluetooth(0x0489, 0xe036), (true, "compat.device.some".into()));
    assert_eq!(bluetooth(0x8087, 0x0029), (true, "compat.device.yes".into()));
    assert_eq!(bluetooth(0x0bda, 0xc822), (true, "compat.device.bluetoothYoung".into()));
    let realtek = desktop().bluetooth(0x0bda, 0xc822).assess();
    assert_eq!(verdict(&realtek, DeviceCategory::Bluetooth).support.len(), MacRelease::ALL.len());
    assert!(realtek.releases.iter().all(|release| release.features.bluetooth == FeatureState::Experimental));
    // Made by Intel as well, but the driver does not take it.
    assert_eq!(bluetooth(0x8087, 0x07da), (false, "compat.device.notKnown".into()));
    assert_eq!(bluetooth(0x0bda, 0xffff), (false, "compat.device.notKnown".into()));
    // OpCore Simplify has it, but version 1.0.2 of the driver does not take it.
    assert_eq!(bluetooth(0x0bda, 0xa728), (false, "compat.device.notKnown".into()));

    let report = desktop().edit(|p| p.audio[0].role = AudioRole::DspMicrophones).assess();
    assert_eq!(verdict(&report, DeviceCategory::Audio).message.key.as_str(), "compat.device.microphonesNo");
}

#[test]
fn intel_wifi_says_the_result_for_each_macos() {
    let report = desktop().wifi("8086-2723").assess();
    let about = |release| {
        let problems = &report.release(release).unwrap().problems;
        let mut found = problems.iter().filter(|p| p.key.as_str().starts_with("compat.release.intelWifi"));
        let message = found.next().unwrap();
        assert!(found.next().is_none() && words(message).contains("The usual driver has no AirDrop"), "{release}");
        assert!(!words(message).contains("AirDrop will not work"), "{release}");
        (message.key.to_string(), words(message).contains("HeliPort"))
    };
    let key = |end: &str| format!("compat.release.intelWifi{end}");
    for release in [BigSur, Monterey, Ventura] {
        assert_eq!(about(release), (key(""), false), "{release}");
    }
    // The planner uses the driver with its own app there (kexts, row itlwm).
    for release in [HighSierra, Mojave, Catalina, Sequoia, Tahoe] {
        assert_eq!(about(release), (key("Afterwards"), true), "{release}");
    }
    // The limit from 14.4 on is in this text, so no other macOS may get it.
    assert_eq!(about(Sonoma), (key("InstallerOpen"), false));

    let text = words(&verdict(&report, DeviceCategory::WiFi).message);
    let spans = "macOS Big Sur to Sonoma. In macOS High Sierra to Catalina and Sequoia to Tahoe, it works only after";
    assert!(text.contains("A test driver can do it with newer Intel cards (AX200 and later)."), "{text}");
    // The guide for Tahoe is about a newer card.
    assert!(has_problem(&desktop().wifi("8086-24FD").assess(), Tahoe, "compat.release.intelWifiOpen"));
    assert!(text.contains(spans) && text.contains("USB network adapter made for Mac"), "{text}");
}

/// Other people have a driver for these, so "there is none" would be wrong. Hackbook adds none of them.
#[test]
fn wifi_with_a_test_driver_of_other_people_says_so() {
    let look = |id: HwId| {
        let report = desktop().no_network().edit(|p| p.network.push(NetworkDevice::new(pci(4, 0), NetKind::WiFi, id))).assess();
        let device = verdict(&report, DeviceCategory::WiFi);
        assert!(device.support.is_empty() && has_problem(&report, Sequoia, "compat.release.noInternet"));
        (device.message.key.to_string(), words(&device.message))
    };
    for text in ["14C3-7920", "14C3-7961", "14C3-0608", "14C3-7922", "14C3-0616"] {
        let (key, words) = look(HwId::Pci(id(text)));
        assert!(key == "compat.device.wifiMediaTek" && words.contains("Apple has no driver. There is a free test driver for macOS 15 and 26 by other people"), "{text}: {words}");
    }
    for text in ["14C3-7925", "14C3-0717"] {
        assert!(look(HwId::Pci(id(text))).1.contains("github.com/watchthelight-labs/WTLWireless"), "{text}");
    }
    for text in ["14C3-7902", "14C3-7927", "14C3-7663"] {
        assert_eq!(look(HwId::Pci(id(text))).0, "compat.device.no", "{text}");
    }
    let (_, words) = look(HwId::Usb(UsbId::new(0x0bda, 0x8812)));
    assert!(words.contains("A free test driver can make it work after the installation") && words.contains("github.com/chris1111/macOS-RTL-WIFI"), "{words}");
    // A stick of Ralink.
    assert_eq!(look(HwId::Usb(UsbId::new(0x07d1, 0x3c0a))).0, "compat.device.no");
}

/// The camera hangs on the processor there. Whether a USB camera is plugged in changes nothing about the sentence.
#[test]
fn a_camera_on_the_processor_is_told_once() {
    let with = |text: &str, twice: bool| {
        desktop().edit(|p| {
            let mut part = p.pci[0].clone();
            (part.key, part.id, part.name) = (pci(0, 5), id(text), "Imaging unit".into());
            p.pci.push(part.clone());
            if twice {
                (part.key, part.name) = (pci(0, 6), "Example USB camera".into());
                p.pci.push(part);
            }
        }).assess()
    };
    let told = |report: &CompatReport| report.warnings.iter().filter(|w| w.key.as_str() == "compat.cameraNo").count();
    for id in ["8086-9A19", "8086-4E19", "8086-465D", "8086-462E", "8086-A75D", "8086-7D19", "8086-645D", "8086-B05D", "8086-D719"] {
        assert_eq!((told(&with(id, false)), told(&with(id, true))), (1, 1), "{id}");
    }
    assert_eq!((told(&desktop().assess()), told(&with("1022-9A19", false))), (0, 0));
    assert!(words(warning(&with("8086-9A19", false), "compat.cameraNo")).contains("The built-in camera will not work. macOS has no driver for it. A USB camera does work."));
}

/// One Realtek chip for 100 Mbit has no driver. It is like any other socket without one: every macOS stays possible, and the person needs an adapter.
#[test]
fn a_cable_without_a_driver_needs_an_adapter() {
    let report = desktop().no_network().cable("10EC-8137").assess();
    let device = verdict(&report, DeviceCategory::Ethernet);
    assert_eq!(device.message.key.as_str(), "compat.device.cableNo");
    assert!(words(&device.message).contains("USB network adapter made for Mac"));
    for release in [Mojave, Ventura, Sequoia] {
        assert!(report.release(release).unwrap().status != ReleaseStatus::NotPossible, "{release}");
        assert!(has_problem(&report, release, "compat.release.noInternet"), "{release}");
    }
}

/// The table says that this driver is not stable on every PC. That is no plain "should work".
#[test]
fn a_cable_with_an_unstable_driver_is_no_plain_yes() {
    let alone = desktop().cable("8086-1539");
    let report = alone.assess();
    let device = verdict(&report, DeviceCategory::Ethernet);
    assert_eq!(device.message.key.as_str(), "compat.device.cableUnstable");
    assert_eq!(device.message.args["releases"], "Monterey to Tahoe");
    assert!(words(&device.message).contains("USB network adapter made for Mac"));
    for release in [Monterey, Sonoma, Sequoia] {
        assert!(has_problem(&report, release, "compat.release.cableUnstable"), "{release}");
    }
    assert!(!has_problem(&report, BigSur, "compat.release.cableUnstable"), "it has no driver there at all");
    // Another cable socket keeps the connection.
    let mut other = desktop().0.network;
    other[0].key = pci(5, 0);
    let both = alone.edit(|p| p.network.extend(other)).assess();
    assert!(!has_problem(&both, Sonoma, "compat.release.cableUnstable"));
}

/// The installer can't use this Wi-Fi, and the socket works nowhere. A cable is no advice then.
#[test]
fn nobody_is_sent_to_a_socket_that_does_not_work() {
    let report = Pc::laptop(C::CometLakeU, "Intel Core i5-10210U").igpu("8086-9B41").cable("10EC-8137").wifi("8086-02F0").assess();
    let problem = |key: &str| report.release(Sequoia).unwrap().problems.iter().find(|p| p.key.as_str() == key).unwrap();
    let text = words(problem("compat.release.noInternetInInstaller"));
    assert!(text.contains("Get a USB network adapter made for Mac") && !text.contains("cable"), "{text}");
    // These come with every kind of socket.
    for text in texts::TEXTS.iter().filter(|text| text.key.contains("ntelWifi") && text.next.contains("cable")) {
        assert!(text.next.starts_with("Have a USB network adapter") && text.next.contains("that works in macOS"), "{}", text.key);
    }
}

/// These limits follow from the PC alone, so nobody should learn them only after the build.
#[test]
fn limits_are_told_before_the_build() {
    let says = |report: &CompatReport, key: &str| -> Vec<MacRelease> {
        MacRelease::ALL.into_iter().filter(|release| has_problem(report, *release, key)).collect()
    };
    let (sound, unsure) = ("compat.release.oldLaptopSound", "compat.release.processorNotSure");
    let old = Pc::laptop(C::IvyBridge, "Intel Core i5-3320M").no_avx2().igpu("8086-0166");
    assert!(says(&old.assess(), sound).contains(&Catalina) && !says(&old.assess(), sound).contains(&Tahoe));
    let silent = old.edit(|p| p.audio.clear());
    let new = Pc::laptop(C::CometLakeU, "Intel Core i5-10210U").igpu("8086-9B41");
    for pc in [silent, new, Pc::desktop(C::Haswell, "Intel Core i5-4590").igpu("8086-0412")] {
        let report = pc.assess();
        assert!(says(&report, sound).is_empty() && says(&report, unsure).is_empty());
    }

    let small = |code, name: &str| {
        Pc::desktop(code, name).card("1002-67DF").edit(|p| p.cpu.segment = Fact::measured(CpuSegment::Desktop, "test")).assess()
    };
    let pentium = small(C::KabyLake, "Intel Pentium G4560");
    assert_eq!(says(&pentium, unsure).len(), MacRelease::ALL.iter().filter(|r| pentium.release(**r).unwrap().status != ReleaseStatus::NotPossible).count());
    assert!(says(&pentium, unsure).contains(&Monterey));
    // It gets the id of a processor that macOS knows, and a source says so.
    assert_eq!(says(&small(C::CometLakeS, "Intel Pentium G6400"), unsure).first(), Some(&Catalina));
    assert!(says(&small(C::IvyBridge, "Intel Pentium G2020"), unsure).is_empty());
}

#[test]
fn a_part_that_nobody_can_do_without_gets_other_advice() {
    let report = Pc::laptop(C::StrixPoint, "AMD Ryzen AI 9 HX 370").card("1002-73FF").assess();
    let message = &verdict(&report, DeviceCategory::Processor).message;
    assert_eq!(message.key.as_str(), "compat.device.processorHard");
    let bad = desktop().no_drives().nvme(2, "144D-A808", "PM981").assess();
    let drive = &verdict(&bad, DeviceCategory::Drive).message;
    for message in [message, drive] {
        assert!(!words(message).contains("do without it"), "{message:?}");
    }
}

/// Some people run Sequoia and Tahoe on these desktops. For the older versions, and for laptops, we found nobody.
#[test]
fn the_newest_desktops_are_no_experiment_in_the_newest_versions() {
    for (code, name) in [(C::GraniteRidge, "AMD Ryzen 7 9700X"), (C::ArrowLakeS, "Intel Core Ultra 7 265K")] {
        let report = Pc::desktop(code, name).card("1002-73FF").assess();
        let device = verdict(&report, DeviceCategory::Processor);
        for release in MacRelease::ALL {
            let new = release >= Sequoia;
            let cell = &device.support[&release];
            assert_eq!(cell.stability == Stability::Community, new, "{name} {release}");
            assert!(!new || cell.evidence == Evidence::ReferenceOnly);
            assert_eq!(cell.needs.contains(&Need::CometLakeCpuIdentity), code == C::ArrowLakeS);
            assert_eq!(has_problem(&report, release, "compat.release.processorUntried"), !new && report.release(release).unwrap().status != ReleaseStatus::NotPossible, "{name} {release}");
        }
        assert!(words(&device.message).contains("Few of them have written down how, so expect to try some settings."), "{name}");
        assert!(!words(&device.message).contains("experiment"), "{name}");
        assert_eq!((report.suggested, report.release(Sequoia).unwrap().status == ReleaseStatus::Experimental), (Some(Sequoia), false), "{name}");
        // The same processor in a laptop.
        let laptop = Pc::laptop(code, name).card("1002-73FF").assess();
        assert_eq!(verdict(&laptop, DeviceCategory::Processor).message.key.as_str(), "compat.device.processorHard", "{name}");
    }
    for (code, name) in [(C::ShimadaPeak, "AMD Ryzen Threadripper 9970X"), (C::ArrowLakeHx, "Intel Core Ultra 9 275HX"), (C::MeteorLakeH, "Intel Core Ultra 7 155H"), (C::LunarLake, "Intel Core Ultra 7 258V")] {
        let report = Pc::desktop(code, name).card("1002-73FF").assess();
        assert!(verdict(&report, DeviceCategory::Processor).support.values().all(|cell| cell.stability == Stability::Experimental), "{name}");
    }
}

/// The report offered these, and then no files could be made.
#[test]
fn a_processor_that_nobody_started_macos_on_is_a_clear_no() {
    for code in [C::SapphireRapids, C::EmeraldRapids, C::GraniteRapids] {
        let report = Pc::desktop(code, "Intel Xeon w5-2465X").card("1002-73FF").assess();
        assert_eq!((report.outcome, report.suggested), (Outcome::NotPossible, None));
        assert!(MacRelease::ALL.iter().all(|release| has_problem(&report, *release, "compat.release.noProcessor")));
        let why = words(why_not(&report).unwrap());
        assert!(why.contains("Nobody we know of has started macOS on Intel Xeon w5-2465X.") && !why.contains("64-bit"), "{why}");
        assert_eq!(verdict(&report, DeviceCategory::Processor).message.key.as_str(), "compat.device.processorNo");
    }
}

/// There is no guide in the app that a person could follow at this point.
#[test]
fn the_way_out_of_raid_stands_in_the_text() {
    for (key, setting) in [("compat.intelVmd", "VMD to Off"), ("compat.intelRaid", "AHCI"), ("compat.amdRaid", "AHCI")] {
        let next = texts::TEXTS.iter().find(|text| text.key == key).unwrap().next;
        for part in ["Back up your files", "BitLocker recovery key", "open the BIOS", setting, "check this PC again", "If Windows does not start"] {
            assert!(next.contains(part), "{key}: {part}");
        }
    }
    assert!(texts::TEXTS.iter().all(|text| !text.next.contains("our guide") && !text.next.contains("can again")));
}

/// AppleALC takes some chips only in some versions. The number alone does not say that sound works.
#[test]
fn a_sound_chip_in_another_version_has_no_sound() {
    let with = |revision| {
        desktop().edit(|p| {
            p.audio[0].id = Some(HwId::Codec(id("10EC-0892")));
            p.audio[0].revision = revision;
        }).assess()
    };
    let (taken, other, unread) = (with(Some(0x10_0302)), with(Some(0x10_0303)), with(None));
    let look = |report: &CompatReport| {
        let device = verdict(report, DeviceCategory::Audio);
        (device.message.key.to_string(), device.support.get(&Sequoia).map(|cell| cell.evidence))
    };
    assert_eq!(look(&other), ("compat.device.soundVersionNo".into(), None));
    assert_eq!(other.release(Sequoia).unwrap().features.audio, FeatureState::No);
    // An older macOS is no way to get it back.
    assert!(!has_problem(&other, Tahoe, "compat.release.tahoeSound") && has_problem(&taken, Tahoe, "compat.release.tahoeSound"));
    assert_eq!(look(&taken).1, Some(Evidence::ReferenceOnly));
    // Nobody could read the version: that is no "no", and no plain "yes" either.
    assert_eq!(look(&unread).1, Some(Evidence::Uncertain));
    assert_ne!(look(&unread).0, look(&other).0);
}

/// The box says RX 580, and most cards with that name work.
#[test]
fn an_rx_580_with_another_chip_is_explained() {
    let message = |id: &str| {
        let report = Pc::desktop(C::CoffeeLakeS, "Intel Core i5-8400").card(id).assess();
        verdict(&report, DeviceCategory::Graphics).message.clone()
    };
    assert_eq!(message("1002-6FDF").key.as_str(), "compat.device.radeonOtherChip");
    assert!(words(&message("1002-6FDF")).contains("RX 580"));
    assert_ne!(message("1002-67DF").key.as_str(), "compat.device.radeonOtherChip");
    // A card with nearly the same name works, or an older one of the same maker does.
    for id in ["1002-7480", "1002-744C"] {
        assert_eq!(message(id).key.as_str(), "compat.device.radeonTooNew", "{id}");
    }
    // Only what Hackbook knows, and nothing about other apps.
    for id in ["1002-7480", "1002-744C"] {
        let words = words(&message(id));
        assert!(words.contains("Hackbook knows no setting and no driver that changes that.") && !words.contains("other app"), "{words}");
    }
    // Volunteers have a driver for the RX 9000 series, so "Hackbook knows no driver" would be wrong.
    for id in ["1002-7550", "1002-7590"] {
        let words = words(&message(id));
        assert!(words.contains("Volunteers are writing a driver for this card. It is new, and Hackbook does not add it yet.") && !words.contains("knows no"), "{words}");
    }
    // The last two have experimental drivers, so "never" would be wrong.
    for id in ["1002-73FF", "10DE-1C03", "1002-73DF", "1002-743F", "10DE-2503"] {
        assert!(!hackbook_compat::WHY_NEVER.contains(&message(id).key.as_str()), "{id}");
    }
}

/// The Radeon RX 6000 cards that Apple left out run with our own driver, only in Sequoia, and nobody promises a picture.
#[test]
fn radeon_cards_that_apple_left_out_get_our_driver() {
    let ryzen = || Pc::desktop(C::Vermeer, "AMD Ryzen 5 5600X");
    let need = Need::GraphicsDriver(GraphicsDriver::HackbookRadeon);
    let with_revision = |revision| ryzen().card("1002-73FF").edit(|p| {
        p.pci.iter_mut().filter(|function| function.id.device == 0x73ff).for_each(|function| function.revision = Some(revision));
    });
    let cards = ["1002-73DF", "1002-73C3", "1002-743F", "1002-7422", "1002-7424", "1002-73A1"].map(|id| ryzen().card(id));
    // The RX 6600 LE, and the RX 6750 GRE 10GB with the chip of the RX 6700. Both say that they are an RX 6600.
    for pc in cards.into_iter().chain([with_revision(0xcf), with_revision(0xdf)]) {
        let report = pc.assess();
        let device = verdict(&report, DeviceCategory::Graphics);
        assert_eq!(device.support.keys().collect::<Vec<_>>(), [&Sequoia]);
        let cell = &device.support[&Sequoia];
        assert!(cell.needs == [need].into() && cell.stability == Stability::Experimental && cell.minimum == Some(MacVersion::new(15, 8, 5)));
        assert_eq!(device.message.key.as_str(), "compat.device.radeonTest");
        assert!(words(&device.message).contains("nobody has reported a picture on a real card yet"));
        assert!(has_problem(&report, Sequoia, "compat.release.radeonTest") && !has_problem(&report, Sequoia, "compat.release.communityGraphics"));
        assert_eq!(report.outcome, Outcome::ExperimentalOnly);
        // It runs with every protection on, so nobody is asked to give one up.
        assert_eq!(pc.resolve(Sequoia, &[Consent::ExperimentalRelease]).unwrap().needs.contains(&need), true);
    }
    // The other ones run with Apple's drivers, as before.
    for pc in [with_revision(0xc1), with_revision(0xc7), ryzen().card("1002-73EF"), ryzen().card("1002-73A5"), ryzen().card("1002-73BF")] {
        let report = pc.assess();
        let device = verdict(&report, DeviceCategory::Graphics);
        assert!(device.support.values().all(|cell| !cell.needs.contains(&need)) && device.support.contains_key(&Sonoma));
    }
    // Apple's drivers in Sequoia need AVX2.
    let old = Pc::desktop(C::IvyBridge, "Intel Core i5-3570").no_avx2().card("1002-73DF").assess();
    let card = old.devices.iter().find(|device| device.device == card()).unwrap();
    assert!(card.support.is_empty() && card.message.key.as_str() == "compat.device.radeonNeedsNewerPc", "{:?}", card.message);
}

/// Volunteers have test drivers for these. Nobody gets a date or an advice to buy something.
#[test]
fn built_in_graphics_that_volunteers_work_on() {
    let message = |id: &str| {
        let report = Pc::laptop(C::MeteorLakeH, "Intel Core Ultra 7 155H").igpu(id).panel(igpu()).assess();
        verdict(&report, DeviceCategory::Graphics).message.clone()
    };
    for id in ["8086-7D55", "8086-7D45", "8086-7D67", "8086-7D51", "8086-7D41", "1002-15BF", "1002-15C8", "1002-1900", "1002-1901"] {
        assert!(words(&message(id)).contains("There is no driver that works on most PCs yet. Volunteers are working on one."), "{id}");
    }
    for id in ["8086-64A0", "1002-150E", "1002-1681"] {
        assert_eq!(message(id).key.as_str(), "compat.device.graphicsNo", "{id}");
    }
}

/// Every card that Dortania's GPU Buyers Guide (commit 63cad31236) names with its id, and the releases where Apple's
/// own drivers run it. The numbers are Darwin's: 17 is High Sierra and 25 is Tahoe, which the guide does not cover yet.
#[test]
fn cards_named_by_dortania_work_where_it_says() {
    let cards: [(u8, u8, &[&str]); 7] = [
        (21, 24, &["1002-73FF", "1002-73EF", "1002-73E3"]),
        (20, 24, &["1002-73BF", "1002-73AF", "1002-73A5", "1002-73A3"]),
        (19, 24, &["1002-7340", "1002-7341", "1002-731F", "1002-7312"]),
        (18, 24, &["1002-66AF", "1002-66A1"]),
        (17, 24, &["1002-687F", "1002-6861", "1002-6863", "1002-6868"]),
        (17, 24, &["1002-67DF", "1002-67EF", "1002-67FF", "1002-67C4", "1002-67C7", "1002-67E3"]),
        (17, 24, &["1002-6981", "1002-6985", "1002-6987", "1002-6995", "1002-699F"]),
    ];
    for (first, last, ids) in cards {
        for id in ids {
            let report = desktop().card(id).assess();
            let support = &device(&report, &card()).support;
            let own = |cell: &SupportCell| matches!(cell.path, SupportPath::Native | SupportPath::NativeTweaked);
            let found: Vec<_> = support.iter().filter(|(_, cell)| own(cell)).map(|(release, _)| release.darwin_major()).collect();
            assert!((first..=last).all(|major| found.contains(&major)) && found[0] == first, "{id}: {found:?}");
        }
    }
    for id in ["1002-7480", "1002-6FDF", "1002-744C", "1002-7550", "10DE-1D81"] {
        assert!(device(&desktop().card(id).assess(), &card()).support.is_empty(), "{id}");
    }
}

/// Dortania confirmed the other id for the first two Lexa cards, and only names it for the third.
#[test]
fn lexa_cards_get_the_id_of_their_sister() {
    let sequoia = |id: &str| device(&desktop().card(id).assess(), &card()).support[&Sequoia].clone();
    for (id, evidence) in [("1002-6981", Evidence::Verified), ("1002-6985", Evidence::Verified), ("1002-6987", Evidence::ReferenceOnly), ("1002-6980", Evidence::Uncertain)] {
        let cell = sequoia(id);
        assert_eq!((cell.path, cell.evidence), (SupportPath::NativeTweaked, evidence), "{id}");
        assert!(cell.needs.contains(&Need::GpuIdentity), "{id}");
    }
    assert_eq!(desktop().card("1002-6981").resolve(Sequoia, &[]).unwrap().gpu.display, card());
}

/// Two sources say that the HD Graphics P3000 works, and Linux lists it as the smaller part. That is no "no".
#[test]
fn hd_p3000_is_open_and_not_refused() {
    let report = Pc::desktop(C::SandyBridge, "Intel Xeon E3-1245").no_avx2().igpu("8086-010A").assess();
    let cell = &device(&report, &igpu()).support[&HighSierra];
    assert_eq!((cell.path, cell.evidence), (SupportPath::NativeTweaked, Evidence::Uncertain));
    assert_eq!(majors(&report, &igpu())[0], 17);
}

#[test]
fn an_open_question_about_a_network_device_stays_open() {
    let report = desktop().wifi("14E4-4311").assess();
    let message = &verdict(&report, DeviceCategory::WiFi).message;
    assert_eq!(message.key.as_str(), "compat.device.networkOpen");
    assert!(words(message).contains("may work or not") && !words(message).contains("unfinished"));
}

// --- drives -----------------------------------------------------------------------------------

/// KC-14: Big Sur has no driver for some SATA controllers.
#[test]
fn a_drive_on_some_sata_ports_may_stay_invisible() {
    let on = |controller: &str| {
        desktop().no_drives().sata(2, "Example SATA SSD").edit(|p| p.storage[0].id = Some(id(controller)))
    };
    let report = on("1022-7901").assess();
    let drive = device(&report, &drive_key(2));
    assert_eq!(drive.message.key.as_str(), "compat.device.driveMayNotShow");
    let text = words(&drive.message);
    assert!(text.contains("may stay invisible") && text.contains("NVMe drive") && text.contains("another SATA port"));
    assert_eq!(warning(&report, "compat.driveMayNotShow").devices, [drive_key(2)]);
    for release in MacRelease::ALL {
        let old = release < BigSur;
        assert_eq!(has_problem(&report, release, "compat.release.driveMayNotShow"), !old, "{release}");
        assert_eq!(drive.support[&release].evidence == Evidence::Uncertain, !old, "{release}");
    }
    // It is a doubt and no "no": most of these ports work for many people.
    assert_eq!((states(&report).as_str(), report.outcome), ("WWWWWWWWX", Outcome::Ready));

    // A better drive beside it is enough for the release. The drive itself keeps its note.
    let report = desktop().sata(6, "Example SATA SSD").edit(|p| p.storage[1].id = Some(id("1022-7901"))).assess();
    assert!(!has_problem(&report, Sequoia, "compat.release.driveMayNotShow"));
    assert_eq!(report.release(Sequoia).unwrap().evidence, desktop().assess().release(Sequoia).unwrap().evidence);
    assert_eq!(warning(&report, "compat.driveMayNotShow").devices, [drive_key(6)]);

    assert!(!has_warning(&on("1B21-0612").assess(), "compat.driveMayNotShow"));
    // RAID mode is in the same list, and there another text is right.
    assert!(!has_warning(&on("8086-2822").assess(), "compat.driveMayNotShow"));
}

/// 04, STO-4: a driver of its own from Big Sur to Sequoia, nothing before, and macOS 26 knows it.
#[test]
fn sk_hynix_drives_get_their_driver() {
    for (id, model) in [("1C5C-174A", "PC711 NVMe SK hynix 1TB"), ("1C5C-174A", "SHGP31-1000GM"), ("1C5C-1639", "Example drive")] {
        let pc = desktop().no_drives().nvme(2, id, model);
        let report = pc.assess();
        assert!(report.blockers.is_empty(), "{model}");
        assert!(report.consents.iter().any(|request| request.consent == Consent::RiskyDrive));
        assert_eq!(report.release(Catalina).unwrap().status, ReleaseStatus::NotPossible);
        let needs = |release| resolve(&pc.0, &report, &choices(release, &EVERY_CONSENT), data()).unwrap().needs;
        for (release, driver) in [(BigSur, true), (Sequoia, true), (Tahoe, false)] {
            assert_eq!(needs(release).contains(&Need::SkHynixDrive), driver, "{model} {release}");
        }
    }
    // macOS starts every drive, so it also counts beside a good one.
    let second = desktop().nvme(6, "1C5C-174A", "Example second SSD");
    let report = second.assess();
    assert!(report.blockers.is_empty());
    let plan = |release| resolve(&second.0, &report, &choices(release, &EVERY_CONSENT), data()).unwrap();
    assert!(plan(Sequoia).needs.contains(&Need::SkHynixDrive) && plan(Sequoia).disable.is_empty());
    // Older ones have no driver for it, so they must not see it.
    assert_ne!(report.release(Mojave).unwrap().status, ReleaseStatus::NotPossible);
    assert_eq!(plan(Mojave).disable.iter().map(|one| &one.device).collect::<Vec<_>>(), [&drive_key(6)]);
    // If it can't be hidden, they stay out of reach.
    let hidden = desktop().nvme(6, "1C5C-174A", "Example second SSD").edit(|p| p.drives[1].behind_vmd_or_raid = Tri::Yes).assess();
    assert_eq!(hidden.release(Mojave).unwrap().status, ReleaseStatus::NotPossible);
    // Another bad drive has nothing to do with that number.
    let other = desktop().no_drives().nvme(2, "1344-5410", "Example drive").assess();
    assert_eq!(why_not(&other).unwrap().key.as_str(), "compat.noUsableDrive");
}

#[test]
fn hints_say_what_they_are_about() {
    let pc = desktop().sata(6, "Example SSD").edit(|p| p.drives[1].bytes = Some(64_000_000_000));
    assert_eq!(warning(&pc.assess(), "compat.driveTight").devices, [drive_key(6)]);
    // Two drives with one name are one word in the text and two places in the app.
    let twins = desktop().sata(2, "Example SSD").sata(6, "Example SSD").edit(|p| {
        p.drives.iter_mut().for_each(|drive| drive.bytes = None);
        p.drives.remove(0);
    });
    let report = twins.assess();
    let message = warning(&report, "compat.driveSizeNotKnown");
    assert_eq!((message.args["drives"].as_str(), &message.devices[..]), ("Example SSD", &[drive_key(2), drive_key(6)][..]));

    let haswell = Pc::desktop(C::Haswell, "Intel Core i5-4590").igpu("8086-0412").assess();
    assert_eq!(warning(&haswell, "compat.newerPossible").release, Some(Sequoia));
    assert_eq!(warning(&haswell, "compat.suggestionHasNoUpdates").release, haswell.suggested);
}

/// Before Catalina, these processors get an id that no source names for them (config, 05.CE-09).
#[test]
fn new_processors_are_uncertain_before_catalina() {
    for name in [C::IceLakeU, C::TigerLakeH, C::RocketLakeS, C::AlderLakeS, C::RaptorLakeS, C::ArrowLakeS] {
        let report = Pc::desktop(name, "Intel Core i5").card("1002-67DF").assess();
        let cells = &verdict(&report, DeviceCategory::Processor).support;
        assert!([HighSierra, Mojave].iter().all(|release| cells[release].evidence == Evidence::Uncertain), "{name:?}");
        assert!(cells[&Sonoma].evidence > Evidence::Uncertain, "{name:?}");
    }
    let report = Pc::desktop(C::CoffeeLakeS, "Intel Core i5").card("1002-67DF").assess();
    assert_eq!(verdict(&report, DeviceCategory::Processor).support[&HighSierra].evidence, Evidence::Verified);
}
