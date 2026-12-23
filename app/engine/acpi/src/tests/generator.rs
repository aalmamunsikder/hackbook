//! Makes up correct tables by chance, as bytes and as ASL at the same time. It has its
//! own encoder, written from the grammar. For everything that `aml/writer.rs` can write
//! too, both can be used, and the bytes must be equal.

use super::decoder::{path_text, Names, Seg, OPERATORS};
use super::fixtures::Random;
use crate::aml::{writer, Path};

/// ASL and AML of the same thing.
#[derive(Clone, Debug, Default)]
pub struct Piece {
    pub asl: String,
    pub aml: Vec<u8>,
}

fn piece(asl: impl Into<String>, aml: impl Into<Vec<u8>>) -> Piece {
    Piece { asl: asl.into(), aml: aml.into() }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Encoder {
    /// `aml/writer.rs` where it can, otherwise `Shortest`.
    Writer,
    /// Our own, with the shortest form of everything.
    Shortest,
    /// Our own, with lengths and names that are longer than they need to be. The
    /// grammar allows them, and real firmware contains them.
    Roomy,
}

pub struct Generator {
    random: Random,
    /// Only for the form of lengths and names, so that all encoders get the same program.
    form: Random,
    encoder: Encoder,
    next: usize,
    /// Methods that the tables will contain, and how many arguments they take.
    methods: Vec<(Names, u8)>,
    written: usize,
    devices: Vec<Names>,
    values: Vec<Names>,
    regions: Vec<Names>,
}

const WINDOWS: [&str; 3] = ["Windows 2015", "Darwin", "Linux"];

impl Generator {
    pub fn new(seed: u64, encoder: Encoder) -> Self {
        let mut own = Generator {
            random: Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            form: Random(seed | 1 << 40),
            encoder,
            next: 0,
            methods: Vec::new(),
            written: 0,
            devices: vec![vec![*b"_SB_"]],
            values: vec![vec![*b"_OS_"]],
            regions: Vec::new(),
        };
        // The first numbers of close seeds are close too.
        for _ in 0..20 {
            own.random.next(2);
        }
        own
    }

    /// The contents of `count` tables that belong together.
    pub fn tables(&mut self, count: usize) -> Vec<Piece> {
        let mut tables = Vec::new();
        for left in (0..count).rev() {
            for _ in 0..3 {
                let path = [self.pick(|own| &own.devices), vec![self.fresh()]].concat();
                let arguments = self.random.next(8) as u8;
                self.methods.push((path, arguments));
            }
            let mut all = self.objects(&Vec::new(), 4, 8);
            // Methods are often used before they are declared, also across tables.
            let end = if left == 0 { self.methods.len() } else { self.methods.len() - 2 };
            while self.written < end {
                let (path, arguments) = self.methods[self.written].clone();
                let method = self.method(&path, arguments);
                all.push(self.block("Scope", &[0x10], &path[..path.len() - 1], &[], vec![method], &Vec::new()));
                self.written += 1;
            }
            tables.push(join(all, " "));
        }
        tables
    }

    // --- small pieces ----------------------------------------------------------

    fn chance(&mut self, one_in: usize) -> bool {
        self.random.next(one_in) == 0
    }

    fn pick(&mut self, list: impl Fn(&Self) -> &Vec<Names>) -> Names {
        let at = self.random.next(list(self).len());
        list(self)[at].clone()
    }

    fn fresh(&mut self) -> Seg {
        self.next += 1;
        let n = self.next;
        let letter = char::from(b'A' + (n / 256 % 26) as u8);
        // Some names are shorter and filled up.
        let text = if n % 3 == 0 { format!("{letter}{:02X}_", n % 256) } else { format!("{letter}{:03X}", n % 4096) };
        text.into_bytes().try_into().unwrap()
    }

    /// A length. `counts_itself` is false for the units of a field.
    fn length(&mut self, value: usize, counts_itself: bool) -> Vec<u8> {
        let total = |extra: usize| value + if counts_itself { 1 + extra } else { 0 };
        let fits = |extra: &usize| total(*extra) < if *extra == 0 { 64 } else { 16 << (8 * extra) };
        let shortest = (0..4).find(fits).unwrap();
        let extra = if self.encoder == Encoder::Roomy { shortest + self.form.next(4 - shortest) } else { shortest };
        let number = total(extra);
        if extra == 0 {
            return vec![number as u8];
        }
        let high = (0..extra).map(|n| (number >> (4 + 8 * n)) as u8);
        std::iter::once((extra << 6) as u8 | (number % 16) as u8).chain(high).collect()
    }

    fn sized(&mut self, op: &[u8], body: Vec<u8>) -> Vec<u8> {
        let length = self.length(body.len(), true);
        [op, &length, &body].concat()
    }

    /// The letters of a path, without `\` or `^`.
    fn letters(&mut self, segs: &[Seg]) -> Vec<u8> {
        let roomy = self.encoder == Encoder::Roomy && self.form.next(3) == 0;
        let head = match segs.len() {
            0 => vec![0x00],
            1 if !roomy => vec![],
            2 if !roomy => vec![0x2E],
            count => vec![0x2F, count as u8],
        };
        [head, segs.concat()].concat()
    }

    /// A name for something at `path`, seen from `scope`, in one of the forms that lead there.
    fn name(&mut self, path: &[Seg], scope: &Names) -> Piece {
        let plain = path_text(path)[1..].to_owned();
        let common = path.iter().zip(scope).take_while(|(a, b)| a == b).count();
        let above = path.split_last().map_or(0, |(_, parent)| parent.len());
        let choice = self.random.next(4);
        // A single name is found from everywhere below its parent.
        if choice == 0 && common == above && above < path.len() {
            let last = &path[above..];
            return piece(&path_text(last)[1..], self.letters(last));
        }
        // From the scope itself downwards.
        if choice == 1 && common == scope.len() && common < path.len() {
            let below = &path[common..];
            return piece(&path_text(below)[1..], self.letters(below));
        }
        // Up and then down again.
        if choice == 2 && common < scope.len() && common < path.len() {
            let up = scope.len() - common;
            let below = &path[common..];
            let asl = "^".repeat(up) + &path_text(below)[1..];
            return piece(asl, [vec![b'^'; up], self.letters(below)].concat());
        }
        if self.encoder == Encoder::Writer {
            return piece(format!("\\{plain}"), writer::path(&Path(path.to_vec())));
        }
        piece(format!("\\{plain}"), [vec![b'\\'], self.letters(path)].concat())
    }

    fn int(&mut self, value: u64) -> Piece {
        let asl = format!("0x{value:02X}");
        if self.encoder == Encoder::Writer && value != u64::MAX {
            return piece(asl, writer::int(value));
        }
        let aml = match value {
            0 | 1 => vec![value as u8],
            u64::MAX => vec![0xFF],
            2..=0xFF => vec![0x0A, value as u8],
            0x100..=0xFFFF => [&[0x0B], &(value as u16).to_le_bytes()[..]].concat(),
            0x1_0000..=0xFFFF_FFFF => [&[0x0C], &(value as u32).to_le_bytes()[..]].concat(),
            _ => [&[0x0E], &value.to_le_bytes()[..]].concat(),
        };
        piece(asl, aml)
    }

    fn some_int(&mut self) -> Piece {
        let bits = [1, 2, 8, 16, 32, 64][self.random.next(6)];
        let value = if self.chance(12) { u64::MAX } else { self.random.next(usize::MAX) as u64 >> (64 - bits) };
        self.int(value)
    }

    fn text(&mut self, value: &str) -> Piece {
        let aml = if self.encoder == Encoder::Writer {
            writer::text(value)
        } else {
            [&[0x0D], value.as_bytes(), &[0]].concat()
        };
        piece(format!("{value:?}"), aml)
    }

    fn some_text(&mut self) -> Piece {
        let text: String = (0..self.random.next(9)).map(|_| char::from(0x20 + self.random.next(95) as u8)).collect();
        self.text(&text)
    }

    fn buffer(&mut self, scope: &Names, depth: usize) -> Piece {
        let bytes: Vec<u8> = (0..self.random.next(80)).map(|_| self.random.next(256) as u8).collect();
        let inside = bytes.iter().map(|b| format!("0x{b:02X}")).collect::<Vec<_>>().join(", ");
        if depth == 0 || !self.chance(4) {
            let size = self.int(bytes.len() as u64);
            let asl = format!("Buffer ({}) {{ {inside} }}", size.asl);
            if self.encoder == Encoder::Writer {
                return piece(asl, writer::buffer(&bytes));
            }
            return piece(asl, self.sized(&[0x11], [size.aml, bytes].concat()));
        }
        let size = self.term(scope, depth - 1);
        piece(format!("Buffer ({}) {{ {inside} }}", size.asl), self.sized(&[0x11], [size.aml, bytes].concat()))
    }

    fn package(&mut self, scope: &Names, depth: usize) -> Piece {
        let mut items = Vec::new();
        for _ in 0..self.random.next(5) {
            items.push(match self.random.next(5) {
                0 => self.some_text(),
                1 => {
                    let path = if self.chance(2) { self.pick(|own| &own.values) } else { self.pick(|own| &own.devices) };
                    self.name(&path, scope)
                }
                2 if depth > 0 => self.package(scope, depth - 1),
                3 if depth > 0 => self.buffer(scope, 0),
                _ => self.some_int(),
            });
        }
        let count = items.len();
        let list = join(items.clone(), ", ");
        let asl = format!("Package (0x{count:02X}) {{ {} }}", list.asl);
        if self.encoder == Encoder::Writer {
            return piece(asl, writer::package(items.into_iter().map(|item| item.aml).collect()));
        }
        if self.encoder == Encoder::Shortest || depth == 0 || self.form.next(3) > 0 {
            return piece(asl, self.sized(&[0x12], [vec![count as u8], list.aml].concat()));
        }
        // The other package, whose count is a value.
        let size = self.int(count as u64);
        piece(asl, self.sized(&[0x13], [size.aml, list.aml].concat()))
    }

    // --- expressions and statements ---------------------------------------------

    fn arguments(&mut self, count: usize, scope: &Names, depth: usize) -> Vec<Piece> {
        (0..count).map(|_| self.term(scope, depth)).collect()
    }

    fn call(&mut self, scope: &Names, depth: usize) -> Piece {
        let at = self.random.next(self.methods.len());
        let (path, count) = self.methods[at].clone();
        let name = self.name(&path, scope);
        let list = join(self.arguments(count.into(), scope, depth), ", ");
        let asl = if count == 0 { name.asl } else { format!("{} ({})", name.asl, list.asl) };
        piece(asl, [name.aml, list.aml].concat())
    }

    fn question(&mut self) -> Piece {
        let windows = WINDOWS[self.random.next(3)];
        let asked = if self.chance(4) { piece("Arg0", [0x68]) } else { self.text(windows) };
        piece(format!("_OSI ({})", asked.asl), [b"_OSI".to_vec(), asked.aml].concat())
    }

    /// A TermArg.
    fn term(&mut self, scope: &Names, depth: usize) -> Piece {
        let small = depth == 0;
        match self.random.next(if small { 5 } else { 12 }) {
            0 | 1 => self.some_int(),
            2 => self.some_text(),
            3 => {
                let at = self.random.next(15) as u8;
                let asl = if at < 8 { format!("Local{at}") } else { format!("Arg{}", at - 8) };
                piece(asl, [0x60 + at])
            }
            4 => {
                let path = self.pick(|own| &own.values);
                self.name(&path, scope)
            }
            5 => self.buffer(scope, depth - 1),
            6 => self.package(scope, depth - 1),
            7 => self.call(scope, depth - 1),
            8 => self.question(),
            _ => self.operator(scope, depth - 1, true),
        }
    }

    fn operator(&mut self, scope: &Names, depth: usize, needs_value: bool) -> Piece {
        let row = loop {
            let row = &OPERATORS[self.random.next(OPERATORS.len())];
            if row.3 || !needs_value {
                break row;
            }
        };
        self.operator_of(row, scope, depth)
    }

    fn operator_of(&mut self, row: &(u16, &str, &str, bool), scope: &Names, depth: usize) -> Piece {
        let mut items = Vec::new();
        for operand in row.2.chars() {
            items.push(match operand {
                'T' => self.term(scope, depth),
                'G' if self.chance(3) => piece("", [0]),
                'S' | 'G' => self.super_name(scope, depth),
                'N' | 'P' => {
                    let path = self.pick(|own| &own.values);
                    self.name(&path, scope)
                }
                size => {
                    let size = [('B', 1), ('W', 2), ('D', 4)].iter().find(|(c, _)| *c == size).unwrap().1;
                    let bytes: Vec<u8> = (0..size).map(|_| self.random.next(256) as u8).collect();
                    let value = bytes.iter().rev().fold(0u64, |sum, b| sum << 8 | u64::from(*b));
                    piece(format!("0x{value:02X}"), bytes)
                }
            });
        }
        let op = if row.0 > 0xFF { row.0.to_be_bytes().to_vec() } else { vec![row.0 as u8] };
        let list = join(items, ", ");
        let asl = if row.2.is_empty() { row.1.to_owned() } else { format!("{} ({})", row.1, list.asl) };
        piece(asl, [op, list.aml].concat())
    }

    fn super_name(&mut self, scope: &Names, depth: usize) -> Piece {
        let special = ["Debug", "RefOf", "DerefOf", "Index"];
        match self.random.next(8) {
            0..=2 => {
                let at = self.random.next(15) as u8;
                let asl = if at < 8 { format!("Local{at}") } else { format!("Arg{}", at - 8) };
                piece(asl, [0x60 + at])
            }
            3 if self.chance(4) => piece("_OSI", *b"_OSI"),
            4 | 5 if depth > 0 => {
                let word = special[self.random.next(4)];
                let row = OPERATORS.iter().find(|row| row.1 == word).unwrap();
                self.operator_of(row, scope, depth - 1)
            }
            _ => {
                let path = if self.chance(3) { self.pick(|own| &own.devices) } else { self.pick(|own| &own.values) };
                self.name(&path, scope)
            }
        }
    }

    fn statements(&mut self, scope: &Names, depth: usize) -> Vec<Piece> {
        let mut all = Vec::new();
        for _ in 0..self.random.next(5) {
            match self.random.next(if depth == 0 { 5 } else { 8 }) {
                0 => all.push(self.call(scope, 1)),
                1 => {
                    let (word, op, count) = [
                        ("CreateDWordField", &[0x8A][..], 2),
                        ("CreateWordField", &[0x8B], 2),
                        ("CreateByteField", &[0x8C], 2),
                        ("CreateBitField", &[0x8D], 2),
                        ("CreateQWordField", &[0x8F], 2),
                        ("CreateField", &[0x5B, 0x13], 3),
                    ][self.random.next(6)];
                    all.push(self.buffer_field(word, op, count, scope));
                }
                2 => {
                    let own = self.fresh();
                    let value = self.term(scope, 1);
                    all.push(self.named(own, value));
                }
                3 | 4 => all.push(self.operator(scope, 2, false)),
                5 => {
                    let (test, body) = (self.term(scope, 2), self.statements(scope, depth - 1));
                    all.push(self.when("While", 0xA2, test, body));
                }
                _ => {
                    let (test, body) = (self.term(scope, 2), self.statements(scope, depth - 1));
                    all.push(self.when("If", 0xA0, test, body));
                    if self.chance(2) {
                        let body = self.statements(scope, depth - 1);
                        all.push(self.otherwise(body));
                    }
                }
            }
        }
        all
    }

    fn when(&mut self, word: &str, op: u8, test: Piece, body: Vec<Piece>) -> Piece {
        let body = braces(body);
        let asl = format!("{word} ({}) {}", test.asl, body.asl);
        if self.encoder == Encoder::Writer && op == 0xA0 {
            return piece(asl, writer::when(test.aml, body.aml));
        }
        piece(asl, self.sized(&[op], [test.aml, body.aml].concat()))
    }

    fn otherwise(&mut self, body: Vec<Piece>) -> Piece {
        let body = braces(body);
        let writer = self.encoder == Encoder::Writer;
        let aml = if writer { writer::otherwise(body.aml) } else { self.sized(&[0xA1], body.aml) };
        piece(format!("Else {}", body.asl), aml)
    }

    fn buffer_field(&mut self, word: &str, op: &[u8], count: usize, scope: &Names) -> Piece {
        let values = join(self.arguments(count, scope, 1), ", ");
        let own = self.fresh();
        let asl = format!("{word} ({}, {})", values.asl, path_text(&[own]).trim_start_matches('\\'));
        piece(asl, [op, &values.aml, &own].concat())
    }

    fn named(&mut self, own: Seg, value: Piece) -> Piece {
        let asl = format!("Name ({}, {})", path_text(&[own]).trim_start_matches('\\'), value.asl);
        if self.encoder == Encoder::Writer {
            return piece(asl, writer::name(own, value.aml));
        }
        piece(asl, [&[0x08], &own[..], &value.aml].concat())
    }

    // --- objects ---------------------------------------------------------------

    /// `Scope`, `Device` and the others: the name, fixed numbers, and the members.
    fn block(
        &mut self,
        word: &str,
        op: &[u8],
        path: &[Seg],
        numbers: &[(u64, usize)],
        body: Vec<Piece>,
        scope: &Names,
    ) -> Piece {
        let declares = word != "Scope";
        let own = path.last().copied().unwrap_or(*b"____");
        let own_name = piece(path_text(&[own]).trim_start_matches('\\'), own);
        let name = if declares { own_name } else { self.name(path, scope) };
        let fixed: Vec<u8> = numbers.iter().flat_map(|(value, size)| value.to_le_bytes()[..*size].to_vec()).collect();
        let list: String = numbers.iter().map(|(value, _)| format!(", 0x{value:02X}")).collect();
        let body = braces(body);
        let asl = format!("{word} ({}{list}) {}", name.asl, body.asl);
        let absolute = name.asl.starts_with('\\');
        let aml = match word {
            "Scope" if self.encoder == Encoder::Writer && absolute => writer::scope(&Path(path.to_vec()), body.aml),
            "Device" if self.encoder == Encoder::Writer => writer::device(own, body.aml),
            "Processor" if self.encoder == Encoder::Writer => {
                writer::processor(own, numbers[0].0 as u8, numbers[1].0 as u32, numbers[2].0 as u8, body.aml)
            }
            _ => self.sized(op, [name.aml, fixed, body.aml].concat()),
        };
        piece(asl, aml)
    }

    fn method(&mut self, path: &Names, arguments: u8) -> Piece {
        let body = braces(self.statements(path, 3));
        let own = *path.last().unwrap();
        let asl = format!("Method ({}, {arguments}) {}", path_text(&[own]).trim_start_matches('\\'), body.asl);
        if self.encoder == Encoder::Writer {
            return piece(asl, writer::method(own, arguments, body.aml));
        }
        piece(asl, self.sized(&[0x14], [&own[..], &[arguments], &body.aml].concat()))
    }

    fn region(&mut self, scope: &Names) -> Piece {
        let own = self.fresh();
        let (space, values) = (self.random.next(11) as u8, [self.some_int(), self.some_int()]);
        let values = join(values.to_vec(), ", ");
        self.regions.push([&scope[..], &[own]].concat());
        let text = path_text(&[own]);
        let asl = format!("OperationRegion ({}, 0x{space:02X}, {})", &text[1..], values.asl);
        piece(asl, [&[0x5B, 0x80], &own[..], &[space], &values.aml].concat())
    }

    fn field(&mut self, scope: &Names) -> Piece {
        if self.regions.is_empty() {
            return self.region(scope);
        }
        let region = self.pick(|own| &own.regions);
        let region = self.name(&region, scope);
        let (word, op, head) = match self.random.next(4) {
            0 if self.values.len() > 2 => {
                let (index, data) = (self.pick(|own| &own.values), self.pick(|own| &own.values));
                ("IndexField", 0x86, vec![self.name(&index, scope), self.name(&data, scope)])
            }
            1 => {
                let bank = self.pick(|own| &own.values);
                ("BankField", 0x87, vec![region, self.name(&bank, scope), self.some_int()])
            }
            _ => ("Field", 0x81, vec![region]),
        };
        let (flags, mut units) = (self.random.next(0x60) as u8, Vec::new());
        for _ in 0..1 + self.random.next(6) {
            let most = [8, 64, 300, 70_000][self.random.next(4)];
            let bits = self.random.next(most);
            let (a, b, c) = (self.random.next(16) as u8, self.random.next(256) as u8, self.random.next(33) as u8);
            units.push(match self.random.next(9) {
                0 => piece(format!(", {bits}"), [vec![0], self.length(bits, false)].concat()),
                1 => piece(format!("AccessAs ({a}, {b})"), [1, a, b]),
                2 => piece(format!("AccessAs ({a}, {b}, {c})"), [3, a, b, c]),
                3 => {
                    let link = if self.chance(2) {
                        self.buffer(scope, 0)
                    } else {
                        let path = self.pick(|own| &own.values);
                        self.name(&path, scope)
                    };
                    piece(format!("Connection ({})", link.asl), [vec![2], link.aml].concat())
                }
                _ => {
                    let own = self.fresh();
                    self.values.push([&scope[..], &[own]].concat());
                    let text = path_text(&[own]);
                    piece(format!("{}, {bits}", &text[1..]), [own.to_vec(), self.length(bits, false)].concat())
                }
            });
        }
        let (head, units) = (join(head, ", "), join(units, ", "));
        let asl = format!("{word} ({}, 0x{flags:02X}) {{ {} }}", head.asl, units.asl);
        piece(asl, self.sized(&[0x5B, op], [head.aml, vec![flags], units.aml].concat()))
    }

    /// Declarations. New names are only noted when they are finished, so that nothing
    /// refers to its own inside.
    fn objects(&mut self, scope: &Names, depth: usize, most: usize) -> Vec<Piece> {
        let mut all = Vec::new();
        for _ in 0..1 + self.random.next(most) {
            let choice = self.random.next(if depth == 0 { 9 } else { 16 });
            let own = self.fresh();
            let path = [&scope[..], &[own]].concat();
            let text = path_text(&[own])[1..].to_owned();
            match choice {
                0 | 1 => {
                    let value = match self.random.next(4) {
                        0 => self.some_text(),
                        1 => self.package(scope, 2),
                        2 => self.buffer(scope, 1),
                        _ => self.some_int(),
                    };
                    all.push(self.named(own, value));
                    self.values.push(path);
                }
                2 => {
                    let id = ["PNP0C09", "ACPI000E", "PNP0A08", "ACID0001"][self.random.next(4)];
                    let packed = id.starts_with("PNP");
                    let asl = format!("Name (_HID, {}{id:?}{})", if packed { "EisaId (" } else { "" }, if packed { ")" } else { "" });
                    let aml = if self.encoder == Encoder::Writer {
                        writer::name(*b"_HID", writer::eisa(id))
                    } else if packed {
                        // `PNP` is always 0x41D0. Then four digits, high byte first.
                        let digits = |at: usize| u8::from_str_radix(&id[at..at + 2], 16).unwrap();
                        [b"\x08_HID\x0C", &[0x41, 0xD0, digits(3), digits(5)][..]].concat()
                    } else {
                        [b"\x08_HID\x0D", id.as_bytes(), &[0]].concat()
                    };
                    all.push(piece(asl, aml));
                }
                3 => all.push(self.region(scope)),
                4 | 5 => all.push(self.field(scope)),
                6 => {
                    let level = self.random.next(16) as u8;
                    let mutex = self.chance(2);
                    let aml = if mutex { [&[0x5B, 0x01], &own[..], &[level]].concat() } else { [&[0x5B, 0x02], &own[..]].concat() };
                    all.push(piece(if mutex { format!("Mutex ({text}, 0x{level:02X})") } else { format!("Event ({text})") }, aml));
                    self.values.push(path);
                }
                7 => {
                    let old = self.pick(|own| &own.values);
                    let old = self.name(&old, scope);
                    all.push(piece(format!("Alias ({}, {text})", old.asl), [&[0x06], &old.aml[..], &own].concat()));
                    self.values.push(path);
                }
                8 => {
                    let at = self.random.next(self.methods.len());
                    let (path, count) = self.methods[at].clone();
                    let name = self.name(&path, &scope.clone());
                    all.push(piece(format!("External ({}, 8, {count})", name.asl), [&[0x15], &name.aml[..], &[8, count]].concat()));
                }
                9 | 10 => {
                    let (word, op, numbers): (_, _, Vec<(u64, usize)>) = match self.random.next(6) {
                        0 => ("Processor", 0x83, vec![(self.random.next(256) as u64, 1), (0x1810, 4), (6, 1)]),
                        1 => ("PowerResource", 0x84, vec![(self.random.next(6) as u64, 1), (300, 2)]),
                        2 => ("ThermalZone", 0x85, vec![]),
                        _ => ("Device", 0x82, vec![]),
                    };
                    let body = self.objects(&path, depth - 1, 5);
                    all.push(self.block(word, &[0x5B, op], &path, &numbers, body, scope));
                    self.devices.push(path);
                }
                11 | 12 => {
                    let target = self.pick(|own| &own.devices);
                    let body = self.objects(&target, depth - 1, 4);
                    all.push(self.block("Scope", &[0x10], &target, &[], body, scope));
                }
                13 => {
                    let count = self.random.next(8) as u8;
                    all.push(self.method(&path, count));
                }
                14 => {
                    let (test, body) = (self.term(scope, 2), self.objects(scope, depth - 1, 3));
                    all.push(self.when("If", 0xA0, test, body));
                    if self.chance(2) {
                        let body = self.objects(scope, depth - 1, 3);
                        all.push(self.otherwise(body));
                    }
                }
                _ => {
                    let values = join(vec![self.some_text(), self.some_text(), self.some_text()], ", ");
                    let asl = format!("DataTableRegion ({text}, {})", values.asl);
                    all.push(piece(asl, [&[0x5B, 0x88], &own[..], &values.aml].concat()));
                    self.regions.push(path);
                }
            }
        }
        all
    }
}

/// Several pieces, one after the other. Only the text gets something in between.
fn join(pieces: Vec<Piece>, between: &str) -> Piece {
    let asl: Vec<_> = pieces.iter().map(|piece| piece.asl.clone()).collect();
    piece(asl.join(between), pieces.into_iter().flat_map(|piece| piece.aml).collect::<Vec<_>>())
}

fn braces(pieces: Vec<Piece>) -> Piece {
    let all = join(pieces, " ");
    let asl = if all.asl.is_empty() { "{}".to_owned() } else { format!("{{ {} }}", all.asl) };
    piece(asl, all.aml)
}
