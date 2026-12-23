//! The cases of spec 03, sections 7.2 and 7.3. The numbers were computed a second time with
//! a separate script. They are examples: `is_published` knows them, so they are never used.

use std::collections::BTreeSet;

use super::*;

fn id(text: &str) -> MacModelId {
    text.parse().unwrap()
}

/// Repeatable "random" bytes (SplitMix64).
struct Dice(u64);
impl Dice {
    fn bytes(&mut self) -> [u8; RANDOM_LEN] {
        let mut out = [0; RANDOM_LEN];
        for part in out.chunks_mut(8) {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut mixed = self.0;
            mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            part.copy_from_slice(&(mixed ^ (mixed >> 31)).to_be_bytes()[..part.len()]);
        }
        out
    }
}

fn identity(model: &str, seed: u64) -> MacIdentity {
    MacIdentity::create(&id(model), &Dice(seed).bytes(), &[]).unwrap()
}

fn problem<T>(result: Result<T, IdentityError>) -> Option<Problem> {
    match result {
        Err(IdentityError::Invalid { problem, .. }) => Some(problem),
        _ => None,
    }
}

#[test]
fn board_checksum() {
    assert!(checksum_ok("C02733401J9JG36A8") && checksum_ok("C02839303QXH69FJA"));
    // One digit wrong, a letter O, and the constant that the reference falls back to.
    for bad in ["C02733401J9JG36A9", "C02733401OPJG36A8", "A000000000000000Z", "é"] {
        assert!(!checksum_ok(bad), "{bad}");
    }
}

#[test]
fn lines_and_copies() {
    let spellings = |line| (0..34).filter_map(|copy| line_text(line, copy)).collect::<Vec<_>>();
    let line_939 = "0TM 1RM 2PM 3MM 4KM 5HM 6FM 7DM 8BM 99M A7M B5M C3M D1M";
    assert_eq!(spellings(939).join(" "), line_939);
    assert_eq!((first_copy(939), first_copy(1155), first_copy(1156)), (0, 0, 1));
    assert_eq!((first_copy(3399), line_text(3399, 33).as_deref()), (33, Some("ZZZ")));

    let late: Vec<_> = late_copies().collect();
    assert_eq!(late.len(), 15_912);
    assert_eq!((late[0].0, late[late.len() - 1].0), (544, 2855));
    // Every pair has its own spelling, and none of them is the number 0 to 7 of its line.
    let texts: BTreeSet<_> = late.iter().map(|(line, copy)| line_text(*line, *copy).unwrap()).collect();
    assert_eq!(texts.len(), late.len());
}

#[test]
fn known_serials() {
    let cases = [
        ("iMac19,1", 2019, 10, 939, 8, "C02YC8BMJV3Q", 45, "C02909", Some("C029092004NLNV91M")),
        ("iMac20,1", 2020, 30, 2000, 21, "C02D4MGUPN5T", 42, "C02029", Some("C020292004NPHC18C")),
        ("MacBookPro16,2", 2020, 1, 1000, 9, "C02C19BEML7H", 38, "C02952", None),
    ];
    for (model, year, week, line, copy, expected, boards, start, example) in cases {
        let mac = mac(&id(model)).unwrap();
        let date = Date { year, week };
        let serial = serial_text(mac, date, line, copy).unwrap();
        assert_eq!(serial, expected);
        assert_eq!(serial_date(mac, &serial), Ok(date));
        // They are in the spec, so nobody may use them.
        assert_eq!(problem(check_serial(&id(model), &serial)), Some(Problem::Published));
        let found = board_serials(mac, date);
        // The published example is left out.
        assert_eq!(found.len() + usize::from(example.is_some()), boards, "{model}");
        assert!(found.iter().all(|text| text.starts_with(start) && Some(text.as_str()) != example));
        assert!(example.is_none_or(|text| checksum_ok(text) && is_published(text)));
    }
}

/// 03, section 3.8: between 32 and 52 board serials for every model and week.
#[test]
fn every_model_and_week_has_board_serials() {
    let mut counts = BTreeSet::new();
    for mac in &table::MACS {
        assert!(!mac.years.is_empty() && mac.years.windows(2).all(|pair| pair[0] + 1 == pair[1]), "{}", mac.id);
        assert!(mac.years.len() <= 10, "the last digit of the year must be enough: {}", mac.id);
        for year in mac.years.iter().copied() {
            for week in [1, 2, 13, 26, 27, 28, 40, 52] {
                let date = Date { year, week };
                let serial = serial_text(mac, date, 939, 8).unwrap();
                assert_eq!(serial_date(mac, &serial), Ok(date), "{}", mac.id);
                counts.insert(board_serials(mac, date).len());
            }
        }
    }
    let (fewest, most) = (counts.first().unwrap(), counts.last().unwrap());
    // One less than in the spec, because a published one can be missing.
    assert!(*fewest >= 31 && *most <= 52, "{fewest} to {most}");
}

#[test]
fn many_identities() {
    make_many(2_000);
}

/// 03, section 7.3. Slow without `--release`:
/// `cargo test --release -p hackbook-smbios -- --ignored`
#[test]
#[ignore]
fn a_hundred_thousand_identities() {
    make_many(100_000);
}

fn make_many(count: usize) {
    let (mut dice, mut uuids, mut serials) = (Dice(1), BTreeSet::new(), BTreeSet::new());
    for at in 0..count {
        let mac = &table::MACS[at % table::MACS.len()];
        // `create` ends with `restore`, so all checks have passed.
        let made = MacIdentity::create(&id(mac.id), &dice.bytes(), &[]).unwrap();
        assert!(made.serial().starts_with(mac.location) && made.serial().ends_with(mac.model_code));
        assert_eq!(made.rom()[0] & 0b11, 0b10);
        uuids.insert(made.uuid().to_owned());
        serials.insert(made.serial().to_owned());
    }
    assert_eq!(uuids.len(), count);
    // One model has 15,912 lines for each of 52 weeks a year, so a clash is rare.
    assert!(serials.len() > count - count / 200, "{}", serials.len());
}

#[test]
fn the_same_bytes_give_the_same_identity() {
    let one = identity("iMac19,1", 7);
    assert!(one == identity("iMac19,1", 7) && one != identity("iMac19,1", 8));
    assert!(one.shares_a_value_with(&identity("iMac19,1", 7)));
    assert!(!one.shares_a_value_with(&identity("iMac19,1", 8)));
}

#[test]
fn draws_reach_both_ends() {
    let draw_from = |byte| draw(&mut [byte; 8].into_iter(), 52);
    assert_eq!((draw_from(0), draw_from(0xff)), (0, 51));
    assert_eq!(draw(&mut [0xff; 8].into_iter(), 0), 0);
    // Extreme bytes still give a valid identity.
    for (first, rest) in [(0, 0xff), (0xff, 0), (1, 0), (0, 1)] {
        let mut random = [rest; RANDOM_LEN];
        random[..32].fill(first);
        MacIdentity::create(&id("iMacPro1,1"), &random, &[]).unwrap();
    }
}

#[test]
fn a_broken_random_source_gives_nothing() {
    for byte in [0, 0xff, 7] {
        let result = MacIdentity::create(&id("iMac19,1"), &[byte; RANDOM_LEN], &[]);
        assert_eq!(result, Err(IdentityError::BadRandomSource));
    }
    let model = id("MacPro5,1");
    let unknown = MacIdentity::create(&model, &Dice(1).bytes(), &[]);
    assert_eq!(unknown, Err(IdentityError::UnknownModel { model }));
}

#[test]
fn bad_serials() {
    let model = id("iMac19,1");
    let good = identity("iMac19,1", 3).serial().to_owned();
    assert_eq!(check_serial(&model, &good), Ok(()));
    let check = |text: &str| problem(check_serial(&model, text));
    let with = |at: usize, new: &str| format!("{}{new}{}", &good[..at], &good[at + new.len()..]);
    for short in ["", "C02", &good[1..], &format!("{good}0"), "éééééé0"] {
        assert_eq!(check(short), Some(Problem::Length), "{} characters", short.len());
    }
    for bad in [with(5, "O"), with(5, "I"), with(0, "c"), with(0, "é")] {
        assert_eq!(check(&bad), Some(Problem::Character));
    }
    assert_eq!(problem(check_serial(&id("iMac20,1"), &good)), Some(Problem::OtherModel));
    // 2018, a letter that is no year, and week 0. This Mac was made in 2019 and 2020.
    for bad in [with(3, "W"), with(3, "A"), with(4, "0"), with(4, "S")] {
        assert_eq!(check(&bad), Some(Problem::Date));
    }
    // The first copies of a line are the ones that real Macs have.
    for early in ["0TM", "7DM", "ZZZ"] {
        assert_eq!(check(&with(5, early)), Some(Problem::MayBeReal));
    }
}

#[test]
fn bad_board_serials() {
    let (one, other) = (identity("iMac19,1", 3), identity("iMac19,1", 4));
    let model = id("iMac19,1");
    let good = one.board_serial();
    let check = |text: &str| problem(check_board_serial(&model, text));
    assert_eq!(check_board_serial(&model, good), Ok(()));
    assert_eq!(check(&good[1..]), Some(Problem::Length));
    assert_eq!(check(&good.replace("LNV9", "LNVO")), Some(Problem::Character));
    assert_eq!(check(&good.replace("LNV9", "PHC1")), Some(Problem::OtherModel));
    let last = if good.ends_with('0') { "1" } else { "0" };
    assert_eq!(check(&format!("{}{last}", &good[..16])), Some(Problem::Checksum));
    assert_eq!(problem(check_board_serial(&id("iMacPro1,1"), "C02733401J9JG36A8")), Some(Problem::Published));

    // Both are fine, but they do not belong together.
    assert_ne!(good[..6], other.board_serial()[..6]);
    let mixed = MacIdentity::restore(
        model,
        one.serial().into(),
        other.board_serial().into(),
        one.uuid().into(),
        one.rom(),
        one.rom_source(),
    );
    assert_eq!(problem(mixed), Some(Problem::Mismatch));
}

#[test]
fn uuids() {
    let text = uuid_text([0xff; 16]);
    assert_eq!(text, "FFFFFFFF-FFFF-4FFF-BFFF-FFFFFFFFFFFF");
    assert_eq!(uuid_text([0; 16]), "00000000-0000-4000-8000-000000000000");
    assert_eq!(check_uuid(&text), Ok(()));
    assert_eq!(problem(check_uuid(&text[1..])), Some(Problem::Length));
    let zero = "00000000-0000-0000-0000-000000000000".to_owned();
    for bad in [zero, text.to_lowercase(), text.replace('-', "F"), text.replace("-4", "-1"), text.replace("-B", "-C")] {
        assert_eq!(problem(check_uuid(&bad)), Some(Problem::Form), "{bad}");
    }
}

#[test]
fn rom_values() {
    assert_eq!(random_rom([0xff; 6]), [0xfe, 0xff, 0xff, 0xff, 0xff, 0xff]);
    assert_eq!(random_rom([0x00, 0x11, 0x22, 0x33, 0x44, 0x55]), [0x02, 0x11, 0x22, 0x33, 0x44, 0x55]);

    let port = |kind, bus, address| NetworkPort { kind, bus, address: NetworkAddress::new(address) };
    let wifi = port(NetKind::WiFi, Bus::Pci, [0xa4, 0xb1, 0xc1, 0, 0, 1]);
    let usb = port(NetKind::Ethernet, Bus::Usb, [0x10, 0, 0, 0, 0, 2]);
    let cable = port(NetKind::Ethernet, Bus::Pci, [0xb0, 0, 0, 0, 0, 3]);
    let second = port(NetKind::Ethernet, Bus::Pci, [0xc0, 0, 0, 0, 0, 4]);
    // An address chosen by Windows, one for a group of devices, and two empty ones.
    let bad = [[0xda, 0xa1, 0x19, 0, 0, 1], [0x01, 0, 0x5e, 0, 0, 1], [0; 6], [0xff; 6]];
    let bad = bad.map(|address| port(NetKind::Ethernet, Bus::Pci, address));

    let rom = |ports: &[NetworkPort]| {
        let made = MacIdentity::create(&id("iMac19,1"), &Dice(1).bytes(), ports).unwrap();
        (made.rom_source() == RomSource::ThisPc).then(|| made.rom())
    };
    assert_eq!(rom(&[usb, wifi]), Some(wifi.address.0));
    assert_eq!(rom(&[usb, wifi, second, cable]), Some(cable.address.0));
    assert_eq!(rom(&[cable, second, wifi, usb]), Some(cable.address.0));
    assert_eq!(rom(&[&bad[..], &[usb]].concat()), None);
    assert_eq!(rom(&[]), None);

    assert_eq!(check_rom(wifi.address.0, RomSource::ThisPc), Ok(()));
    assert_eq!(problem(check_rom(wifi.address.0, RomSource::Random)), Some(Problem::Address));
    for port in bad {
        assert_eq!(problem(check_rom(port.address.0, RomSource::ThisPc)), Some(Problem::Address));
    }
}

#[test]
fn a_saved_identity_can_be_restored() {
    let made = identity("MacBookPro16,3", 5);
    let restore = |serial: &str, rom| {
        let (board, uuid) = (made.board_serial().to_owned(), made.uuid().to_owned());
        MacIdentity::restore(made.model().clone(), serial.to_owned(), board, uuid, rom, made.rom_source())
    };
    assert_eq!(restore(made.serial(), made.rom()).as_ref(), Ok(&made));
    // Empty values would make OpenCore use the PC's own ones.
    assert_eq!(problem(restore("", made.rom())), Some(Problem::Length));
    assert_eq!(problem(restore(made.serial(), [0; 6])), Some(Problem::Address));
}

#[test]
fn no_text_shows_the_values() {
    let made = identity("iMac20,1", 11);
    let text = format!("{made:?} {made:#?}");
    let rom = format!("{:02X}", made.rom()[1]);
    for secret in [made.serial(), made.board_serial(), made.uuid(), "rom", &rom, &made.serial()[..5]] {
        assert!(!text.contains(secret));
    }
    assert!(text.contains("iMac20,1") && text.contains("[hidden]"));
    let port = NetworkPort {
        kind: NetKind::Ethernet,
        bus: Bus::Pci,
        address: NetworkAddress::new([0xa4, 0xb1, 0xc1, 0xd2, 0xe3, 0xf4]),
    };
    let text = format!("{port:?}").to_lowercase();
    assert!(["a4", "164", "b1", "177"].iter().all(|part| !text.contains(part)), "{text}");

    // Error texts name the problem, never the value.
    let serial = made.serial().replace("PN5T", "PN5O");
    let error = check_serial(made.model(), &serial).unwrap_err();
    assert!(!format!("{error} {error:?}").contains(&serial[..5]));
}

#[test]
fn placeholder_board_codes() {
    let ids = table::MACS.iter().map(|mac| mac.id);
    let known: Vec<_> = ids.filter(|name| has_placeholder_board_code(&id(name))).collect();
    assert_eq!(known, ["MacBookAir9,1", "MacBookPro16,3", "iMac20,2"]);
    assert!(!has_placeholder_board_code(&id("MacPro5,1")));
}
