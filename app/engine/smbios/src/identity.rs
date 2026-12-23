//! The identity that goes with a Mac model: serial number, board serial, UUID and ROM
//! (spec 03, sections 3.8 to 3.10).
//!
//! The format was worked out by acidanthera and is described in `FORMAT.md` of their tool
//! `macserial` (vit9696 and contributors, BSD 3-Clause). Apple never confirmed it.
//!
//! Nobody can prove here that a number does not belong to a real Mac. We only make it
//! unlikely, and the user checks it on Apple's page before signing in. This module never
//! asks Apple, and makes one identity at a time.
//!
//! The values are private. They appear in no debug text, error or message, and
//! [`MacIdentity`] cannot be serialized, so it cannot end up in a report by accident.
//! Only the config writer and the identity store may read them.

use std::fmt;

use hackbook_types::{Bus, MacModelId, NetKind};

mod table;

/// How many random bytes one identity needs.
pub const RANDOM_LEN: usize = 54;

/// Saved next to an identity. Raise it when the same bytes would give other values.
pub const GENERATOR_VERSION: u16 = 1;

/// Digits and letters without I and O. The position is the value.
const BASE34: &[u8; 34] = b"0123456789ABCDEFGHJKLMNPQRSTUVWXYZ";
/// Two letters for each year from 2010 on: first half, second half. Starts again in 2020.
const YEARS: &[u8; 20] = b"CDFGHJKLMNPQRSTVWXYZ";
/// The weeks 1 to 26 of half a year. The zero is never used.
const WEEKS: &[u8; 27] = b"0123456789CDFGHJKLMNPQRTVWX";

const LINES: usize = 3400;
/// One production line can be written in several ways, its copies. Real Macs mostly have the
/// first ones, so we skip those. That is a theory with known exceptions, not a guarantee.
/// If it is ever raised, `check_serial` must keep the old value, or saved identities break.
const FIRST_COPY: usize = 8;

/// What the formats need to know about a model.
struct Mac {
    id: &'static str,
    /// Where it was made.
    location: &'static str,
    model_code: &'static str,
    /// `0000` if Apple's code is not known.
    board_code: &'static str,
    /// The years in which it was made. Never more than ten, so the last digit is enough.
    years: &'static [u16],
}

fn mac(model: &MacModelId) -> Result<&'static Mac, IdentityError> {
    let found = table::MACS.iter().find(|mac| mac.id == model.as_str());
    found.ok_or_else(|| IdentityError::UnknownModel { model: model.clone() })
}

/// The board serial of this model carries no real board code. macOS does not care, but
/// Apple services might. False for models without identity data.
pub fn has_placeholder_board_code(model: &MacModelId) -> bool {
    mac(model).is_ok_and(|mac| mac.board_code == "0000")
}

/// Never contains the value that is wrong.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IdentityError {
    #[error("there is no identity data for {model}")]
    UnknownModel { model: MacModelId },
    /// All bytes are the same. A working random source never does that.
    #[error("the random source does not work")]
    BadRandomSource,
    #[error("the identity data for {model} is damaged")]
    ModelDataInvalid { model: MacModelId },
    #[error("the {part} is not usable: {problem}")]
    Invalid { part: Part, problem: Problem },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Part {
    #[error("serial number")]
    Serial,
    #[error("board serial")]
    BoardSerial,
    #[error("UUID")]
    Uuid,
    #[error("ROM value")]
    Rom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    #[error("wrong length")]
    Length,
    #[error("a character that is not allowed")]
    Character,
    #[error("made for another Mac model")]
    OtherModel,
    #[error("wrong check digits")]
    Checksum,
    #[error("a date when this Mac was not made")]
    Date,
    /// It looks like the serials of real Macs.
    #[error("too likely to belong to a real Mac")]
    MayBeReal,
    #[error("somebody published it")]
    Published,
    /// The serial and the board serial do not belong together.
    #[error("does not go with the serial number")]
    Mismatch,
    /// Not a random UUID (version 4), or not in upper case with hyphens.
    #[error("wrong form")]
    Form,
    /// Not the address of one network port, or not of the kind that was claimed.
    #[error("not a usable network address")]
    Address,
}

fn invalid<T>(part: Part, problem: Problem) -> Result<T, IdentityError> {
    Err(IdentityError::Invalid { part, problem })
}

/// The permanent address of a network port. Hidden in debug text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct NetworkAddress([u8; 6]);

impl NetworkAddress {
    pub const fn new(bytes: [u8; 6]) -> Self {
        NetworkAddress(bytes)
    }
}

impl fmt::Debug for NetworkAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NetworkAddress([hidden])")
    }
}

/// A network port of this PC. Read it only for this purpose. `address` must be the one the
/// maker burned in, because Windows can use a random one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetworkPort {
    pub kind: NetKind,
    pub bus: Bus,
    pub address: NetworkAddress,
}

/// Where the ROM value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RomSource {
    /// The address of a network port in this PC. Apple may see it after sign-in.
    ThisPc,
    /// Random, and marked so that no maker can have given it to a device.
    Random,
}

/// Everything that makes this PC look like one certain Mac. Make it once for each PC and
/// model, save it, and use it again for every rebuild: with new values, the PC would look
/// like another computer to macOS and Apple.
#[derive(Clone, PartialEq, Eq)]
pub struct MacIdentity {
    model: MacModelId,
    serial: String,
    board_serial: String,
    uuid: String,
    rom: [u8; 6],
    rom_source: RomSource,
}

impl fmt::Debug for MacIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MacIdentity({}, [hidden])", self.model)
    }
}

impl MacIdentity {
    /// Makes an identity. The same input gives the same identity, so `random` must be fresh
    /// bytes from the random source of the operating system. If that source fails, stop:
    /// never use the time, a hash of the PC or a constant instead.
    ///
    /// Leave `ports` empty if the user does not want this PC's network address in the files.
    pub fn create(
        model: &MacModelId,
        random: &[u8; RANDOM_LEN],
        ports: &[NetworkPort],
    ) -> Result<MacIdentity, IdentityError> {
        let mac = mac(model)?;
        if random.windows(2).all(|pair| pair[0] == pair[1]) {
            return Err(IdentityError::BadRandomSource);
        }
        let damaged = || IdentityError::ModelDataInvalid { model: model.clone() };
        let random = &mut random.iter().copied();

        let year = *mac.years.get(draw(random, mac.years.len())).ok_or_else(damaged)?;
        let date = Date { year, week: draw(random, 52) + 1 };
        let pairs = late_copies().count();
        let first = draw(random, pairs);
        // The next one if somebody published this one.
        let serial = late_copies().cycle().skip(first).take(pairs);
        let mut serial = serial.filter_map(|(line, copy)| serial_text(mac, date, line, copy));
        let serial = serial.find(|text| !is_published(text)).ok_or_else(damaged)?;

        let boards = board_serials(mac, date);
        let board_serial = boards.get(draw(random, boards.len())).cloned().ok_or_else(damaged)?;
        let uuid = uuid_text(take(random));
        let (rom, rom_source) = match rom_of_this_pc(ports) {
            Some(rom) => (rom, RomSource::ThisPc),
            None => (random_rom(take(random)), RomSource::Random),
        };
        // Runs all checks, so that a mistake above cannot reach a config file.
        MacIdentity::restore(model.clone(), serial, board_serial, uuid, rom, rom_source)
    }

    /// Checks saved values and puts them together. If this fails, do not repair the values:
    /// tell the user, and make a new identity only if they agree.
    pub fn restore(
        model: MacModelId,
        serial: String,
        board_serial: String,
        uuid: String,
        rom: [u8; 6],
        rom_source: RomSource,
    ) -> Result<MacIdentity, IdentityError> {
        check_serial(&model, &serial)?;
        check_board_serial(&model, &board_serial)?;
        // Same place, and a board from the week before.
        let date = serial_date(mac(&model)?, &serial)?;
        if !board_serial.starts_with(&board_start(serial.get(..3).unwrap_or_default(), date)) {
            return invalid(Part::BoardSerial, Problem::Mismatch);
        }
        check_uuid(&uuid)?;
        check_rom(rom, rom_source)?;
        Ok(MacIdentity { model, serial, board_serial, uuid, rom, rom_source })
    }

    pub fn model(&self) -> &MacModelId {
        &self.model
    }

    /// Private. `SystemSerialNumber` in the config.
    pub fn serial(&self) -> &str {
        &self.serial
    }

    /// Private. `MLB` in the config.
    pub fn board_serial(&self) -> &str {
        &self.board_serial
    }

    /// Private. `SystemUUID` in the config, in upper case with hyphens.
    pub fn uuid(&self) -> &str {
        &self.uuid
    }

    /// Private. `ROM` in the config: these six bytes, not their text.
    pub fn rom(&self) -> [u8; 6] {
        self.rom
    }

    pub fn rom_source(&self) -> RomSource {
        self.rom_source
    }

    /// True if two identities have any value in common. If one of them belongs to another
    /// PC, make a new one.
    pub fn shares_a_value_with(&self, other: &MacIdentity) -> bool {
        self.serial == other.serial
            || self.board_serial == other.board_serial
            || self.uuid == other.uuid
            || self.rom == other.rom
    }
}

/// 12 characters: 3 place, 1 half year, 1 week, 3 line and copy, 4 model.
pub fn check_serial(model: &MacModelId, text: &str) -> Result<(), IdentityError> {
    let mac = mac(model)?;
    check_text(Part::Serial, text, 12)?;
    if !text.ends_with(mac.model_code) {
        return invalid(Part::Serial, Problem::OtherModel);
    }
    serial_date(mac, text)?;
    let mut digits = text.bytes().skip(5).filter_map(value);
    let (Some(copy), Some(high), Some(low)) = (digits.next(), digits.next(), digits.next()) else {
        return invalid(Part::Serial, Problem::Character);
    };
    if copy < first_copy(copy * 68 + high * 34 + low) + FIRST_COPY {
        return invalid(Part::Serial, Problem::MayBeReal);
    }
    if is_published(text) {
        return invalid(Part::Serial, Problem::Published);
    }
    Ok(())
}

/// 17 characters: 3 place, 1 year, 2 week, 3 item, 2 unknown, 4 board, 2 check.
pub fn check_board_serial(model: &MacModelId, text: &str) -> Result<(), IdentityError> {
    let mac = mac(model)?;
    check_text(Part::BoardSerial, text, 17)?;
    if text.get(11..15) != Some(mac.board_code) {
        return invalid(Part::BoardSerial, Problem::OtherModel);
    }
    if !checksum_ok(text) {
        return invalid(Part::BoardSerial, Problem::Checksum);
    }
    if is_published(text) {
        return invalid(Part::BoardSerial, Problem::Published);
    }
    Ok(())
}

/// A random UUID (version 4), in upper case with hyphens.
pub fn check_uuid(text: &str) -> Result<(), IdentityError> {
    let form = |(at, byte): (usize, u8)| match at {
        8 | 13 | 18 | 23 => byte == b'-',
        14 => byte == b'4',
        19 => matches!(byte, b'8' | b'9' | b'A' | b'B'),
        _ => matches!(byte, b'0'..=b'9' | b'A'..=b'F'),
    };
    if text.len() != 36 {
        return invalid(Part::Uuid, Problem::Length);
    }
    if text.bytes().enumerate().all(form) { Ok(()) } else { invalid(Part::Uuid, Problem::Form) }
}

pub fn check_rom(rom: [u8; 6], source: RomSource) -> Result<(), IdentityError> {
    let ok = match source {
        RomSource::ThisPc => is_from_a_maker(rom),
        RomSource::Random => rom[0] & 0b11 == 0b10,
    };
    if ok { Ok(()) } else { invalid(Part::Rom, Problem::Address) }
}

/// The next eight bytes as a number below `count`. With 64 bits and counts this small, the
/// numbers are not perfectly even, but far beyond anything one could measure.
fn draw(random: &mut impl Iterator<Item = u8>, count: usize) -> usize {
    let number = u128::from(u64::from_be_bytes(take(random)));
    ((number * count as u128) >> 64) as usize
}

/// [`RANDOM_LEN`] covers all calls, so the zero never comes up.
fn take<const N: usize>(random: &mut impl Iterator<Item = u8>) -> [u8; N] {
    std::array::from_fn(|_| random.next().unwrap_or(0))
}

/// Value of a base 34 character.
fn value(byte: u8) -> Option<usize> {
    BASE34.iter().position(|digit| *digit == byte)
}

fn check_text(part: Part, text: &str, length: usize) -> Result<(), IdentityError> {
    if text.len() != length {
        return invalid(part, Problem::Length);
    }
    if text.bytes().all(|byte| value(byte).is_some()) { Ok(()) } else { invalid(part, Problem::Character) }
}

/// Examples and samples from OpenCorePkg, the guides and our own specs.
fn is_published(text: &str) -> bool {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    table::PUBLISHED.contains(&hash)
}

/// When a Mac was made. The weeks go from 1 to 52. Week 53 is too rare to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Date {
    year: u16,
    week: usize,
}

/// The first copy digit with which a line can be written.
fn first_copy(line: usize) -> usize {
    line.saturating_sub(1155).div_ceil(68)
}

/// Every line with every copy that we accept.
fn late_copies() -> impl Iterator<Item = (usize, usize)> + Clone {
    (0..LINES).flat_map(|line| (first_copy(line) + FIRST_COPY..=(line / 68).min(33)).map(move |copy| (line, copy)))
}

/// Line and copy as three characters. `None` if the copy cannot write this line.
fn line_text(line: usize, copy: usize) -> Option<String> {
    let rest = line.checked_sub(copy * 68)?;
    let digits = [copy, rest / 34, rest % 34];
    digits.into_iter().map(|digit| BASE34.get(digit).map(|byte| char::from(*byte))).collect()
}

fn serial_text(mac: &Mac, date: Date, line: usize, copy: usize) -> Option<String> {
    let second_half = date.week > 26;
    let year = usize::from(date.year.checked_sub(2010)? % 10) * 2 + usize::from(second_half);
    let week = if second_half { date.week - 26 } else { date.week };
    let (year, week) = (char::from(*YEARS.get(year)?), char::from(*WEEKS.get(week)?));
    Some(format!("{}{year}{week}{}{}", mac.location, line_text(line, copy)?, mac.model_code))
}

/// Reads the date back. The letters start again every ten years, so the years of the model
/// decide which one is meant.
fn serial_date(mac: &Mac, serial: &str) -> Result<Date, IdentityError> {
    let position = |list: &[u8], at| list.iter().position(|byte| serial.as_bytes().get(at) == Some(byte));
    let read = || {
        let half = position(YEARS, 3)?;
        let year = mac.years.iter().find(|year| usize::from(**year % 10) == half / 2)?;
        let week = position(WEEKS, 4).filter(|week| *week > 0)?;
        Some(Date { year: *year, week: week + half % 2 * 26 })
    };
    match read() {
        Some(date) => Ok(date),
        None => invalid(Part::Serial, Problem::Date),
    }
}

/// Place and date of a board. It was made in the week before the Mac.
fn board_start(location: &str, mac_date: Date) -> String {
    let (year, week) = match mac_date.week {
        0 | 1 => (mac_date.year.saturating_sub(1), 52),
        week => (mac_date.year, week - 1),
    };
    format!("{location}{}{week:02}", year % 10)
}

/// Every board serial that fits the Mac, has the right check digits and was not published.
/// The three lists are the only values we know to exist, so there are only a few dozen.
fn board_serials(mac: &Mac, mac_date: Date) -> Vec<String> {
    let start = board_start(mac.location, mac_date);
    let mut found = Vec::new();
    for item in table::ITEMS {
        for infix in table::INFIXES {
            for suffix in table::SUFFIXES {
                let text = format!("{start}{item}{infix}{}{suffix}", mac.board_code);
                if checksum_ok(&text) && !is_published(&text) {
                    found.push(text);
                }
            }
        }
    }
    found
}

/// Counted from the end, the characters weigh 1, 3, 1, 3 and so on. The sum of all values
/// must be a multiple of 34. A character outside the alphabet always fails.
fn checksum_ok(text: &str) -> bool {
    let weighted = text.bytes().rev().zip([1, 3].into_iter().cycle()).map(|(byte, weight)| Some(value(byte)? * weight));
    weighted.sum::<Option<usize>>().is_some_and(|sum| sum % 34 == 0)
}

fn uuid_text(mut bytes: [u8; 16]) -> String {
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let mut text = String::with_capacity(36);
    for (at, byte) in bytes.iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text += &format!("{byte:02X}");
    }
    text
}

/// One device, and an address that its maker got assigned: not empty, not for a group of
/// devices, and not chosen by software.
fn is_from_a_maker(address: [u8; 6]) -> bool {
    address != [0; 6] && address[0] & 0b11 == 0
}

/// The address of a built-in Ethernet port, or else of a built-in Wi-Fi card. USB adapters
/// can be unplugged, and virtual ones are not real. With several good ports the lowest
/// address wins, so that the order of the list does not matter.
fn rom_of_this_pc(ports: &[NetworkPort]) -> Option<[u8; 6]> {
    let usable = |kind| {
        let ports = ports.iter().filter(move |port| port.kind == kind && port.bus == Bus::Pci);
        ports.map(|port| port.address.0).filter(|address| is_from_a_maker(*address)).min()
    };
    usable(NetKind::Ethernet).or_else(|| usable(NetKind::WiFi))
}

/// Marked as chosen by software, so it can never equal the address of a real device.
fn random_rom(mut bytes: [u8; 6]) -> [u8; 6] {
    bytes[0] = bytes[0] & 0xfc | 0x02;
    bytes
}

#[cfg(test)]
mod tests;
