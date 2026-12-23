//! The tables of 06, section 4.5, byte by byte or by their hash. They use the
//! placeholder ids of the spec. No `iasl` was used for them yet.

use hackbook_types::*;

use super::fixtures::*;
use crate::aml::writer::*;
use crate::table::{OUR_CREATOR_ID, OUR_OEM_ID};

pub const EC: &str = "53534454680000000 23B45464941505045430000000000000010000045464941010000001043045C2F035F53425F504349304C50
    43425B823045435F5F085F4849440D414349443030303100141B5F53544100A0105F4F53490D44617277696E00A40A0FA103A400";
pub const AWAC: &str = "5353445443000000024945464941505041574143535441530000000045464941010000 00101E5C00141A5F494E4900A0135F
    4F53490D44617277696E00700153544153";
pub const PLUG: &str = "5353445466000000028B45464941505043505550 4C554700003000004546494101000000104104 5C2E5F53425F50523030
    14345F44534D04A0285F4F53490D44617277696E00A008926AA41103010 3A41210020D706C7567696E2D747970650001A411030100";

pub fn hex(text: &str) -> Vec<u8> {
    text.split_whitespace().collect::<String>().parse::<Bytes>().unwrap().0
}

/// (table, size, hash)
fn check(plan: &AcpiPlan, file: &str, size: usize, hash: &str) {
    let bytes = bytes(plan, file);
    assert_eq!((bytes.len(), sha256(bytes).as_str()), (size, hash), "{file}");
}

#[test]
fn ec_awac_and_plug_equal_the_spec_byte_by_byte() {
    // T-03
    let pc = TestPc::desktop(CpuCodename::Haswell, pci0([lpcb([clock()])]));
    let plan = pc.plan();
    assert_eq!(bytes(&plan, "EC"), hex(EC));
    assert!(plan.patches.is_empty());
    // T-10
    let body = join([switch(), pci0([lpcb(two_clocks())])]);
    assert_eq!(bytes(&TestPc::desktop(CpuCodename::CoffeeLakeS, body).plan(), "AWAC"), hex(AWAC));

    let body = join([processors(4), pci0([lpcb([clock()])])]);
    assert_eq!(bytes(&TestPc::desktop(CpuCodename::Haswell, body).plan(), "PLUG"), hex(PLUG));
}

#[test]
fn the_other_tables_have_the_hashes_of_the_spec() {
    // T-04
    let plan = TestPc::desktop(CpuCodename::Skylake, pci0([lpcb([clock(), controller(None)])])).plan();
    check(&plan, "EC", 153, "9f2e6cfac29eac9c05ce6241cf0b6681c523df15ff959b2f42682575309ba910");
    check(&plan, "USBX", 216, "20cbfc451133aba1d42b50d127a9b26f1ba1bb91482eee96f3882e844fd7d31f");

    let plan = TestPc::desktop(CpuCodename::CoffeeLakeS, pci0([lpcb([])])).bridge(0xA305).plan();
    check(&plan, "PMC", 123, "df88ba63bd516f3a6022c7a49f3b58803f90449cda333b0709452747bdbc7e4d");
    check(&plan, "RTC0", 122, "f30de96efccee13cd9bb298e9403db2287979ddf6cb1b591c48806ca8542302c");

    let body = pci0([lpcb([clock()]), device(*b"GFX0", adr(0x2_0000))]);
    let plan = TestPc::laptop(CpuCodename::CoffeeLakeH, body).igpu(GpuFamily::CoffeeLake).plan();
    check(&plan, "PNLF", 123, "340a544f05e86411b2d56902266841ba31c10952028157eb31aee0e062164999");
    check(&plan, "ALS0", 133, "d71472b5ef95b43fe5b7c3b7ba9c5136f862bc378e73aabdcb1332784e9933db");

    let plan = TestPc::desktop(CpuCodename::SandyBridge, pci0([lpcb([clock()])]))
        .with(function("0000:00:16.0", 0x8086, 0x1E3A, 0x07_8000))
        .plan();
    check(&plan, "IMEI", 93, "8e559f74b3b135dcb821cfc19f5816f956db490753a8352c5c188faf6402eb9b");

    // T-24 and T-25
    let hub = |status: Option<Vec<u8>>| {
        let hub = device(*b"RHUB", join([adr(0)].into_iter().chain(status)));
        let body = pci0([lpcb([clock()]), device(*b"XHC_", join([adr(0x14_0000), hub]))]);
        let pc = TestPc::desktop(CpuCodename::CometLakeS, body).chipset(ChipsetClass::Intel400);
        pc.board("ASUSTeK COMPUTER INC.").with(function("0000:00:14.0", 0x8086, 0x06ED, 0x0C_0330)).plan()
    };
    check(&hub(None), "USBRHUB", 85, "c95d61759fb1c6f94ddb840985ffa49559c37846278245ac332ad3ab72cc0b61");
    let own = method(*b"_STA", 0, give(int(15)));
    check(&hub(Some(own)), "USBRHUB", 107, "4a91eb47362bee767904ed0655fbc6de5bfaf7bda9251688a5b783e79fd319b2");
}

#[test]
fn real_builds_carry_our_own_id_and_the_same_contents() {
    let pc = TestPc::desktop(CpuCodename::CoffeeLakeS, join([processors(2), pci0([lpcb([])])])).bridge(0xA305);
    let (sample, ours) = (pc.plan(), pc.plan_by(Maker::OURS));
    assert_eq!(files(&ours), ["EC", "USBX", "PLUG", "RTC0", "PMC"]);
    for (sample, ours) in sample.tables.iter().zip(&ours.tables) {
        assert_eq!(sample.bytes[36..], ours.bytes[36..]);
        assert_eq!((&ours.bytes[10..16], &ours.bytes[28..32]), (&OUR_OEM_ID[..], &OUR_CREATOR_ID[..]));
        assert_eq!(crate::table::checksum(&ours.bytes), 0);
    }
}
