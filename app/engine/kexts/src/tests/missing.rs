//! What happens when the catalogue does not have a kext yet.

use hackbook_types::*;

use super::*;
use MacRelease::{Monterey, Sequoia, Sonoma, Tahoe};
use NetKind::{Ethernet, WiFi};

impl Pc {
    fn without(mut self, components: &[&str]) -> Pc {
        self.catalogue.bundles.retain(|bundle| !components.contains(&bundle.component.as_str()));
        self
    }
}

fn refused(pc: &Pc) -> (String, String) {
    match pc.try_plan() {
        Err(error @ KextError::NotYet { .. }) => {
            let message = error.message();
            (message.key.to_string(), message.args["name"].clone())
        }
        other => panic!("{other:?}"),
    }
}

fn said(plan: &KextPlan) -> Vec<&str> {
    let keys = plan.notices.iter().map(|notice| notice.key.as_str());
    keys.filter(|key| key.starts_with("kexts.without.") || key.starts_with("kexts.net") || key.starts_with("kexts.internet")).collect()
}

fn has(plan: &KextPlan, id: &str) -> bool {
    plan.ordered.iter().any(|entry| entry.id == kext(id))
}

/// Everything of the tier `boot`, by what it is for.
#[test]
fn what_macos_needs_to_start_is_never_left_out() {
    for (component, key) in [("lilu", "base"), ("virtualsmc", "base"), ("whatevergreen", "graphics"), ("usbtoolbox", "usb")] {
        let (found, _) = refused(&Pc::desktop(Sonoma).without(&[component]));
        assert_eq!(found, format!("kexts.missing.{key}"), "{component}");
    }
    let mut old = Pc::desktop(Sonoma).without(&["cryptexfixup"]);
    old.profile.cpu.features.avx2 = Tri::No;
    assert_eq!(refused(&old), ("kexts.missing.processor".into(), "CryptexFixup".into()));
    let usb = Pc::desktop(Sonoma).usb("8086-06ED").without(&["xhci-unsupported"]);
    assert_eq!(refused(&usb), ("kexts.missing.usb".into(), "XHCI-unsupported".into()));
    // From Tahoe on, a PC can start without this one.
    assert!(!has(&Pc::desktop(Tahoe).without(&["whatevergreen"]).plan(), "WhateverGreen"));
}

/// `config` refuses a plan without it if the drive needs it, so say it here with better words.
#[test]
fn a_drive_that_needs_its_driver_stops_the_plan() {
    let mut pc = Pc::desktop(Sonoma).nvme().without(&["nvmefix"]);
    let plan = pc.plan();
    assert!(!has(&plan, "NVMeFix"));
    assert_eq!(said(&plan), ["kexts.netNone", "kexts.without.drive"]);
    pc.plan.needs.insert(Need::NvmeFix);
    assert_eq!(refused(&pc), ("kexts.missing.drive".into(), "NVMeFix".into()));
}

/// A chip that has no driver at all does not stop the plan, so one whose driver we don't have
/// yet doesn't either. The person learns to get a USB network adapter.
#[test]
fn the_only_way_to_the_internet_does_not_stop_the_plan() {
    let mut cable = Pc::desktop(Sonoma).net(3, Ethernet, "10EC-8125").without(&["rtl812xlucy"]);
    for internet in [InternetPlan::Cable { device: key("pci:0000:03:00.0") }, InternetPlan::UsbAdapter] {
        cable.plan.internet = internet;
        let plan = cable.plan();
        assert!(!has(&plan, "RTL812xLucy"));
        assert_eq!(said(&plan), ["kexts.netNone", "kexts.without.cable"]);
        let notice = plan.notices.iter().find(|notice| notice.key.as_str() == "kexts.without.cable").unwrap();
        assert_eq!(notice.args["device"], "Example network 10EC-8125");
        assert!(plan.notices.iter().all(|notice| notice.severity != Severity::Blocker));
    }
    let wifi = Pc::laptop(Sonoma).net(3, WiFi, "8086-02F0");
    let wifi = Pc { catalogue: without_wifi(&wifi), ..wifi };
    assert_eq!(said(&wifi.plan()), ["kexts.netNone", "kexts.without.wifi"]);
    // The other one works only in macOS, so its note is a warning.
    let both = Pc::laptop(Sequoia).net(3, WiFi, "8086-02F0").net(4, Ethernet, "10EC-8125").without(&["rtl812xlucy"]);
    let plan = both.plan();
    assert_eq!(said(&plan), ["kexts.netNoneInstalling", "kexts.without.cable"]);
    assert!(plan.notices.iter().any(|n| n.key.as_str() == "kexts.wifiAfterwards" && n.severity == Severity::Warning));
}

fn without_wifi(pc: &Pc) -> KextCatalogue {
    let mut catalogue = pc.catalogue.clone();
    catalogue.bundles.retain(|bundle| !bundle.path.as_str().starts_with("AirportItlwm"));
    catalogue
}

/// The cable works in the installer and in macOS, so the PC can do without Wi-Fi, and the other
/// way round. The person learns it in words about the part, and "macOS has no driver" would be
/// wrong.
#[test]
fn a_network_adapter_beside_a_working_one_is_left_out() {
    let pc = Pc::laptop(Sonoma).net(3, WiFi, "8086-02F0").net(4, Ethernet, "10EC-8168");
    let mut pc = Pc { catalogue: without_wifi(&pc), ..pc };
    pc.plan.internet = InternetPlan::Cable { device: key("pci:0000:04:00.0") };
    let plan = pc.plan();
    assert!(has(&plan, "RealtekRTL8111") && !has(&plan, "AirportItlwm") && !has(&plan, "itlwm"));
    assert_eq!(said(&plan), ["kexts.without.wifi"]);
    let notice = plan.notices.iter().find(|notice| notice.key.as_str() == "kexts.without.wifi").unwrap();
    assert_eq!((notice.severity, notice.args["device"].as_str()), (Severity::Warning, "Example network 8086-02F0"));

    // The plan wanted the cable, but Wi-Fi does the same work.
    let mut pc = Pc::laptop(Sonoma).net(3, WiFi, "8086-02F0").net(4, Ethernet, "10EC-8168").without(&["realtekrtl8111"]);
    pc.plan.internet = InternetPlan::Cable { device: key("pci:0000:04:00.0") };
    let plan = pc.plan();
    assert!(has(&plan, "AirportItlwm"));
    assert_eq!(said(&plan), ["kexts.without.cable"]);
}

/// The other driver of the group takes the place, and then nothing is missing.
#[test]
fn another_driver_for_the_same_device_steps_in() {
    let pc = Pc::desktop(Sonoma).net(3, Ethernet, "8086-0D4D").without(&["intelmausi"]);
    let plan = pc.plan();
    assert!(has(&plan, "IntelMausiEthernet"));
    assert_eq!(said(&plan), [""; 0]);
    let none = pc.without(&["intelmausiethernet"]);
    assert_eq!(said(&none.plan()), ["kexts.netNone", "kexts.without.cable"]);
}

/// One notice for each part, however many kexts it takes, and none about a removal that nobody
/// asked for.
#[test]
fn a_missing_extra_is_told_once_for_each_part() {
    let pc = Pc::laptop(Monterey).net(4, Ethernet, "10EC-8168").sound("10EC-0897").bluetooth("8087-0026");
    let pc = pc.touchpad("ELAN0001", Bus::I2c, Tri::Unknown);
    let full = pc.plan();
    assert_eq!(said(&full), [""; 0]);
    assert!(has(&full, "VoodooI2C") && has(&full, "IntelBTPatcher") && has(&full, "AppleALC"));
    let pc = pc.without(&["voodooi2c", "intelbluetoothfirmware", "brcmpatchram", "applealc", "brightnesskeys"]);
    let plan = pc.plan();
    let mut told = said(&plan);
    told.sort();
    assert_eq!(told, ["bluetooth", "brightness", "sound", "touchpad"].map(|part| format!("kexts.without.{part}")));
    assert!(!plan.notices.iter().any(|notice| notice.key.as_str() == "kexts.removedTogether"));
    assert!(plan.audio.is_none() && plan.requests.iter().all(|request| plan.has(&request.kext)));

    // Without the keyboard driver, the touchpad has none either.
    let mut told: Vec<_> = said(&pc_with_touchpad().without(&["voodoops2"]).plan()).into_iter().map(String::from).collect();
    told.sort();
    assert_eq!(told, ["kexts.without.keyboard", "kexts.without.touchpad"]);
}

fn pc_with_touchpad() -> Pc {
    Pc::laptop(Monterey).net(4, Ethernet, "10EC-8168").touchpad("ELAN0001", Bus::I2c, Tri::Unknown)
}

/// A driver that the person took out is their own choice, and not a gap.
#[test]
fn a_removed_kext_is_not_missing() {
    let mut pc = Pc::laptop(Monterey).net(4, Ethernet, "10EC-8168").without(&["brightnesskeys"]);
    pc.choices.remove.insert(kext("BrightnessKeys"));
    assert_eq!(said(&pc.plan()), [""; 0]);
}
