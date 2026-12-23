// Made by tools/make_identity_table.py. Do not edit by hand.
//
// Source: OpenCorePkg, commit f2b0aba812becc2b66659dabead73737230d2e69:
// AppleModels/DataBase and Utilities/macserial/modelinfo.h (macserial by vit9696 and
// contributors). BSD 3-Clause, see LICENSE-OpenCorePkg.txt in this crate's folder.
// Nobody at Apple confirmed any of it.

use super::Mac;

const fn mac(
    id: &'static str,
    location: &'static str,
    model_code: &'static str,
    board_code: &'static str,
    years: &'static [u16],
) -> Mac {
    Mac { id, location, model_code, board_code, years }
}

/// Every model of the ladders in use, sorted by name.
#[rustfmt::skip]
pub(super) static MACS: [Mac; 39] = [
    mac("MacBookAir9,1", "FVF", "MNHP", "0000", &[2020]),
    mac("MacBookPro10,1", "C02", "DKQ1", "DY3V", &[2012, 2013]),
    mac("MacBookPro10,2", "C02", "DR53", "F16P", &[2012, 2013]),
    mac("MacBookPro11,1", "C02", "FH00", "FH31", &[2013, 2014, 2015]),
    mac("MacBookPro11,4", "C02", "G8WN", "GDQP", &[2015, 2016, 2017, 2018]),
    mac("MacBookPro12,1", "C02", "H1DP", "GDVV", &[2015, 2016, 2017]),
    mac("MacBookPro13,1", "C17", "GVC1", "HMHK", &[2016, 2017]),
    mac("MacBookPro13,3", "C02", "GTFN", "HCF9", &[2016, 2017]),
    mac("MacBookPro14,1", "C02", "HV29", "HWVP", &[2017, 2018, 2019]),
    mac("MacBookPro14,3", "C02", "HTD5", "J1JH", &[2017, 2018]),
    mac("MacBookPro15,1", "C02", "KGYG", "JP4F", &[2018, 2019]),
    mac("MacBookPro15,2", "C02", "JHCC", "JH4R", &[2018, 2019, 2020]),
    mac("MacBookPro16,1", "C02", "MD6N", "N9PR", &[2019, 2020, 2021]),
    mac("MacBookPro16,2", "C02", "ML7H", "P8PG", &[2020, 2021]),
    mac("MacBookPro16,3", "C02", "P3XY", "0000", &[2020]),
    mac("MacBookPro8,1", "W89", "DH2G", "DM6D", &[2011, 2012]),
    mac("MacBookPro8,2", "C02", "DF8X", "DMMN", &[2011, 2012]),
    mac("MacPro6,1", "F5K", "F9VM", "FHDD", &[2013, 2014, 2015, 2016, 2017, 2018, 2019]),
    mac("MacPro7,1", "F5K", "P7QM", "K3F7", &[2019, 2020, 2021, 2022, 2023]),
    mac("Macmini5,1", "C07", "DJD0", "DKP2", &[2011, 2012]),
    mac("Macmini5,3", "C07", "DKDJ", "DHDN", &[2011, 2012]),
    mac("Macmini6,1", "C07", "DY3H", "F1HC", &[2012, 2013, 2014]),
    mac("Macmini6,2", "C07", "DWYN", "DVF9", &[2012, 2013, 2014]),
    mac("Macmini7,1", "C02", "G1J0", "G0MC", &[2014, 2015, 2016, 2017, 2018]),
    mac("Macmini8,1", "C07", "JYVX", "KXPG", &[2018, 2019, 2020, 2021, 2022, 2023]),
    mac("iMac12,2", "W88", "DHJQ", "DJWM", &[2011, 2012]),
    mac("iMac13,1", "C02", "DNCT", "DYWF", &[2012, 2013, 2014]),
    mac("iMac13,2", "C02", "DNCW", "F2FR", &[2012, 2013]),
    mac("iMac14,4", "D25", "FY0T", "G36D", &[2014, 2015]),
    mac("iMac15,1", "C02", "FY10", "G2Y7", &[2014, 2015]),
    mac("iMac16,1", "C02", "GF1J", "GH34", &[2015, 2016, 2017]),
    mac("iMac16,2", "DGK", "GG7F", "GQRY", &[2015, 2016, 2017]),
    mac("iMac17,1", "C02", "GG7L", "GPF7", &[2015, 2016, 2017]),
    mac("iMac18,1", "C02", "H7JY", "H69F", &[2017, 2018, 2019, 2020, 2021]),
    mac("iMac18,3", "C02", "J1GJ", "J0PG", &[2017, 2018, 2019]),
    mac("iMac19,1", "C02", "JV3Q", "LNV9", &[2019, 2020]),
    mac("iMac20,1", "C02", "PN5T", "PHC1", &[2020, 2021, 2022]),
    mac("iMac20,2", "C02", "046M", "0000", &[2020, 2021, 2022]),
    mac("iMacPro1,1", "C02", "HX87", "JG36", &[2017, 2018, 2019, 2020, 2021]),
];

/// Known values for three parts of a board serial, each once.
#[rustfmt::skip]
pub(super) const ITEMS: &[&str] = &["100", "101", "102", "104", "108", "130", "200", "207", "270", "300", "301", "303", "306", "310", "401", "403", "404", "405", "500", "501", "600", "609", "700", "701", "802", "902"];
pub(super) const INFIXES: &[&str] = &["4N", "CD", "GU", "J9", "QX"];
pub(super) const SUFFIXES: &[&str] = &["1F", "1H", "1M", "8C", "A8", "AD", "CB", "FB", "JA", "JC", "UE"];

/// FNV-1a hashes of serials and board serials that somebody published. They are never used.
pub(super) static PUBLISHED: [u64; 62] = [
    0x0036d8640a46a260,
    0x00e3e76588807f40,
    0x02d2eefc03a65c6f,
    0x08307b58e6f0ddbd,
    0x0966f1b2c5e94650,
    0x0ac774085438a633,
    0x0b51f724a5e63d74,
    0x0b51f824a5e63f27,
    0x0b9b0f1f44a63346,
    0x0f9eb2a50fa88781,
    0x1023977576f48650,
    0x1114bbbc1e0c42dd,
    0x173579659749bcad,
    0x190d7d2bae3a8701,
    0x199592aa46f0c96e,
    0x1a6c6eec1099f6a4,
    0x1b35cee04550e6c0,
    0x1df46450745055df,
    0x1ff3559159b4bb52,
    0x20ce94416a8e2cca,
    0x21265a77f38274d6,
    0x29359e1224b441db,
    0x31f161ddcc40cab1,
    0x34a5f0b22ceb9afb,
    0x3ce0a447a173c7bb,
    0x419c0dd603cad376,
    0x4529a17c1901586d,
    0x4af87a2e04c06fe2,
    0x5010b28405fd6efd,
    0x60608233754b3228,
    0x62820455ccbf1f9f,
    0x628f43b0c74f003c,
    0x6ad41bec61462300,
    0x6d1021c024e37258,
    0x6e18d2e51b4d8fbd,
    0x84cc96295784545c,
    0x86d30e480a5c18aa,
    0x8f35617ac152e4ef,
    0x9b786f7f43dea3c9,
    0xa0bb4fbf6bd80120,
    0xa18ba7082cba14f4,
    0xafe8760b07070c12,
    0xb2556450e0972872,
    0xb5f37203405c3885,
    0xba7db721de0c7533,
    0xc00b6b400e504edc,
    0xc5c15f2e4ff9e859,
    0xcb16c3695110afa1,
    0xcb9fbd097c06b831,
    0xcc96f6df3e0eb9ca,
    0xccc161cf012c80d3,
    0xccf59438e9f60eff,
    0xce729a0d438ba4a4,
    0xda94cb8a07adcf81,
    0xde3483aae7011edd,
    0xdf8c5c2d493d18f4,
    0xe493f32184f01980,
    0xe621830d5ee1164b,
    0xeb401995fa392f94,
    0xed970071b9108fc5,
    0xf48453fb767d0db5,
    0xf86142b83d86301d,
];
