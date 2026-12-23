//! Every file here is made up.

use hackbook_plist::{path, Change, ChangeError, Document, Kind, NewValue, PlistError, Step, Twice, Value, MOST_BYTES};

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n";

/// With a comment, strange keys, types that OpenCore doesn't have and numbers in two forms.
fn sample() -> String {
    format!(
        "{HEAD}<dict>
\t<key>#WARNING</key>
\t<string>a &amp; b &lt;c&gt; &#x41;</string>
\t<!-- mine -->
\t<key>Kernel</key>
\t<dict>
\t\t<key>Add</key>
\t\t<array>
\t\t\t<!-- first -->
\t\t\t<dict>
\t\t\t\t<key>BundlePath</key>
\t\t\t\t<string>Lilu.kext</string>
\t\t\t</dict>
\t\t\t<dict/> <!-- empty -->
\t\t\t<string>third</string>
\t\t</array>
\t\t<key>Scheme</key><dict></dict>
\t</dict>
\t<key>Hex</key>
\t<integer>0x10</integer>
\t<key>Big</key>
\t<integer>18446744073709551615</integer>
\t<key>Rom</key>
\t<data>
\tESIz
\tRFVm
\t</data>
\t<key>Never seen</key>
\t<real>1.50</real>
\t<key>When</key>
\t<date>2020-01-01T00:00:00Z</date>
\t<key>Yes</key>
\t<true/>
\t<key>No</key>
\t<false></false>
\t<key>Empty</key>
\t<string/>
</dict>
</plist>
"
    )
}

fn read(text: &str) -> Document {
    Document::read(text.as_bytes().to_vec()).unwrap()
}

fn value(document: &Document, path: &[Step]) -> Value {
    document.get(path).unwrap().unwrap().value()
}

fn text(document: &Document) -> &str {
    std::str::from_utf8(document.bytes()).unwrap()
}

/// What `changes` do to the sample.
fn changed(text_before: &str, changes: &[Change]) -> String {
    let mut document = read(text_before);
    document.apply(changes).unwrap();
    text(&document).to_owned()
}

#[test]
fn everything_is_read_as_it_is() {
    let document = read(&sample());
    let is = |path: &[Step], expected: Value| assert!(value(&document, path) == expected, "{path:?}");
    is(&path!["#WARNING"], Value::Text("a & b <c> A".into()));
    is(&path!["Hex"], Value::Integer(16));
    is(&path!["Big"], Value::Integer(u64::MAX.into()));
    is(&path!["Rom"], Value::Data(vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66]));
    is(&path!["Never seen"], Value::Real("1.50".into()));
    is(&path!["When"], Value::Date("2020-01-01T00:00:00Z".into()));
    is(&path!["Yes"], Value::Bool(true));
    is(&path!["No"], Value::Bool(false));
    is(&path!["Empty"], Value::Text(String::new()));
    is(&path!["Kernel", "Add", 0, "BundlePath"], Value::Text("Lilu.kext".into()));
    assert_eq!(document.get(&path!["Kernel", "Add"]).unwrap().unwrap().len(), 3);
    for nowhere in [&path!["Kernel", "Add", 3][..], &path!["kernel"], &path!["Hex", "x"], &path![0], &path!["Kernel", 0]] {
        assert!(document.get(nowhere).unwrap().is_none(), "{nowhere:?}");
    }
    assert_eq!(document.root().keys().next(), Some("#WARNING"));
}

#[test]
fn a_file_without_a_change_stays_the_same() {
    for text_before in [sample(), sample().replace('\n', "\r\n"), format!("\u{feff}{}", sample()), sample().replace(['\n', '\t'], ""), format!("{}\n<!-- end -->", sample())] {
        let mut document = read(&text_before);
        assert!(text(&document) == text_before);
        // Setting what is there already is no change either, also in another form.
        document
            .apply(&[
                Change::Set { path: path!["Hex"].into(), value: NewValue::Integer(16) },
                Change::Set { path: path!["Rom"].into(), value: NewValue::Data(vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66]) },
                Change::Set { path: path!["No"].into(), value: NewValue::Bool(false) },
                Change::Move { path: path!["Kernel", "Add"].into(), from: 1, to: 1 },
                Change::Rename { path: path!["Hex"].into(), key: "Hex".into() },
            ])
            .unwrap();
        assert!(text(&document) == text_before);
    }
}

#[test]
fn a_change_replaces_only_its_own_bytes() {
    let set = |path: &[Step], value| [Change::Set { path: path.into(), value }];
    let hex = changed(&sample(), &set(&path!["Hex"], NewValue::Integer(-3)));
    assert_eq!(hex, sample().replace("<integer>0x10</integer>", "<integer>-3</integer>"));
    let yes = changed(&sample(), &set(&path!["Yes"], NewValue::Bool(false)));
    assert_eq!(yes, sample().replace("<true/>", "<false/>"));
    let words = changed(&sample(), &set(&path!["Kernel", "Add", 0, "BundlePath"], NewValue::Text("A&B<>.kext".into())));
    assert_eq!(words, sample().replace("Lilu.kext", "A&amp;B&lt;&gt;.kext"));
    let name = changed(&sample(), &[Change::Rename { path: path!["Never seen"].into(), key: "Now & seen".into() }]);
    assert_eq!(name, sample().replace("Never seen", "Now &amp; seen"));
    let gone = changed(&sample(), &[Change::Remove { path: path!["Kernel"].into() }]);
    let (from, to) = (sample().find("\n\t<key>Kernel").unwrap(), sample().find("\n\t<key>Hex").unwrap());
    assert_eq!(gone, format!("{}{}", &sample()[..from], &sample()[to..]), "the comment stays");
}

#[test]
fn new_values_look_like_their_neighbours() {
    let entry = NewValue::Dict(vec![("BundlePath".into(), NewValue::Text("New.kext".into())), ("Enabled".into(), NewValue::Bool(true)), ("Rest".into(), NewValue::Array(vec![]))]);
    let push = |at| [Change::Push { path: path!["Kernel", "Add"].into(), at, value: entry.clone() }];
    let written = "\n\t\t\t<dict>\n\t\t\t\t<key>BundlePath</key>\n\t\t\t\t<string>New.kext</string>\n\t\t\t\t<key>Enabled</key>\n\t\t\t\t<true/>\n\t\t\t\t<key>Rest</key>\n\t\t\t\t<array/>\n\t\t\t</dict>";
    for (at, before) in [(0, "\n\t\t\t<!-- first -->"), (1, "\n\t\t\t<dict/> <!-- empty -->"), (2, "\n\t\t\t<string>third"), (3, "\n\t\t</array>")] {
        assert_eq!(changed(&sample(), &push(at)), sample().replace(before, &format!("{written}{before}")), "at {at}");
        let windows = sample().replace('\n', "\r\n");
        assert_eq!(changed(&windows, &push(at)), sample().replace(before, &format!("{written}{before}")).replace('\n', "\r\n"));
    }
    // Behind the last value, and behind its comment.
    let insert = |text_before: &str| changed(text_before, &[Change::Insert { path: vec![], key: "Z".into(), value: NewValue::Integer(1) }]);
    assert_eq!(insert(&sample()), sample().replace("\n</dict>\n</plist>", "\n\t<key>Z</key>\n\t<integer>1</integer>\n</dict>\n</plist>"));
    let noted = sample().replace("<string/>\n", "<string/> <!-- why -->\n");
    assert_eq!(insert(&noted), noted.replace("<!-- why -->", "<!-- why -->\n\t<key>Z</key>\n\t<integer>1</integer>"));
    // In an empty list, with spaces instead of tabs, and in a file without lines.
    let empty = changed(&sample(), &[Change::Insert { path: path!["Kernel", "Add", 1].into(), key: "A".into(), value: NewValue::Bool(true) }]);
    assert_eq!(empty, sample().replace("<dict/>", "<dict>\n\t\t\t\t<key>A</key>\n\t\t\t\t<true/>\n\t\t\t</dict>"));
    let spaces = sample().replace('\t', "  ");
    let push = changed(&spaces, &[Change::Insert { path: path!["Kernel", "Add", 1].into(), key: "A".into(), value: NewValue::Bool(true) }]);
    assert_eq!(push, spaces.replace("<dict/>", "<dict>\n        <key>A</key>\n        <true/>\n      </dict>"));
    assert_eq!(insert("<plist><dict><key>a</key><true/></dict></plist>"), "<plist><dict><key>a</key><true/><key>Z</key><integer>1</integer></dict></plist>");
    assert_eq!(insert("<plist>\n<dict>\n<!-- mine -->\n</dict>\n</plist>"), "<plist>\n<dict>\n<!-- mine -->\n\t<key>Z</key>\n\t<integer>1</integer>\n</dict>\n</plist>");
}

#[test]
fn a_value_moves_with_its_comment() {
    let moved = changed(&sample(), &[Change::Move { path: path!["Kernel", "Add"].into(), from: 0, to: 2 }]);
    let first = "\n\t\t\t<!-- first -->\n\t\t\t<dict>\n\t\t\t\t<key>BundlePath</key>\n\t\t\t\t<string>Lilu.kext</string>\n\t\t\t</dict>";
    assert_eq!(moved, sample().replace(first, "").replace("<string>third</string>", &format!("<string>third</string>{first}")));
    let back = changed(&moved, &[Change::Move { path: path!["Kernel", "Add"].into(), from: 2, to: 0 }]);
    assert_eq!(back, sample());
}

#[test]
fn a_wrong_change_changes_nothing() {
    let good = Change::Set { path: path!["Hex"].into(), value: NewValue::Integer(5) };
    let no = NewValue::Bool(false);
    for (wrong, error) in [
        (Change::Set { path: path!["Hex"].into(), value: NewValue::Text("5".into()) }, ChangeError::OtherType),
        (Change::Set { path: path!["hex"].into(), value: no.clone() }, ChangeError::NotThere),
        (Change::Remove { path: vec![] }, ChangeError::OtherType),
        (Change::Remove { path: path![0].into() }, ChangeError::NotThere),
        (Change::Rename { path: path!["Hex"].into(), key: "Yes".into() }, ChangeError::ThereAlready),
        (Change::Rename { path: path!["Kernel", "Add", 0].into(), key: "Yes".into() }, ChangeError::OtherType),
        (Change::Insert { path: vec![], key: "Yes".into(), value: no.clone() }, ChangeError::ThereAlready),
        (Change::Insert { path: path!["Kernel", "Add"].into(), key: "a".into(), value: no.clone() }, ChangeError::OtherType),
        (Change::Insert { path: vec![], key: "a".into(), value: NewValue::Text("\u{1}".into()) }, ChangeError::Forbidden),
        (Change::Insert { path: vec![], key: "a".into(), value: NewValue::Dict(vec![("b".into(), no.clone()), ("b".into(), no.clone())]) }, ChangeError::Forbidden),
        (Change::Push { path: path!["Kernel"].into(), at: 0, value: no.clone() }, ChangeError::OtherType),
        (Change::Push { path: path!["Kernel", "Add"].into(), at: 4, value: no.clone() }, ChangeError::NotThere),
        (Change::Move { path: path!["Kernel", "Add"].into(), from: 0, to: 3 }, ChangeError::NotThere),
    ] {
        let mut document = read(&sample());
        assert_eq!(document.apply(&[good.clone(), wrong.clone()]), Err(error), "{wrong:?}");
        assert!(text(&document) == sample(), "the first change is not there either");
    }
    let replaced = changed(&sample(), &[Change::Replace { path: path!["Hex"].into(), value: NewValue::Text("5".into()) }]);
    assert_eq!(replaced, sample().replace("<integer>0x10</integer>", "<string>5</string>"));
}

#[test]
fn a_key_that_is_there_twice_is_told_and_never_changed() {
    let twice = sample().replace("<key>No</key>", "<key>Yes</key>");
    let mut document = read(&twice);
    assert_eq!(document.get(&path!["Yes"]).unwrap_err(), Twice);
    assert_eq!(document.twice(), [path!["Yes"].to_vec()]);
    assert_eq!(document.apply(&[Change::Set { path: path!["Hex"].into(), value: NewValue::Integer(1) }]), Err(ChangeError::Twice));
    assert!(text(&document) == twice);
    let mut document = read(&sample());
    assert!(document.twice().is_empty());
    assert_eq!(document.apply(&[]), Ok(()));
}

#[test]
fn a_value_that_can_not_be_read_is_told_as_such() {
    for (tag, raw, kind) in [
        ("integer", "", Kind::Integer), ("integer", "1.5", Kind::Integer), ("integer", "--1", Kind::Integer), ("integer", "0x", Kind::Integer),
        ("integer", "18446744073709551616", Kind::Integer), ("integer", "+-1", Kind::Integer), ("data", "abc", Kind::Data), ("data", "ab=c", Kind::Data),
        ("data", "a===", Kind::Data), ("data", "ab!d", Kind::Data), ("string", "a & b", Kind::Text), ("string", "&nbsp;", Kind::Text),
        ("string", "&#0;", Kind::Text), ("string", "&#xd800;", Kind::Text), ("string", "&#+65;", Kind::Text),
    ] {
        let document = read(&format!("<plist><{tag}>{raw}</{tag}></plist>"));
        assert!(document.root().value() == Value::Unreadable(kind), "{tag} {raw}");
        assert_eq!(document.root().raw(), raw);
    }
}

#[test]
fn other_files_are_refused() {
    let error = |bytes: &[u8]| Document::read(bytes.to_vec()).unwrap_err();
    assert_eq!(error(b"bplist00abc"), PlistError::Binary);
    assert_eq!(error(b"\xff\xfe<\0"), PlistError::NotUtf8);
    assert_eq!(error(b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><plist><dict/></plist>"), PlistError::NotUtf8);
    assert_eq!(error(&vec![b' '; MOST_BYTES + 1]), PlistError::TooLarge);
    for damaged in [
        "", "hello", "<plist>", "<plist/>", "<plist></plist>", "<plist><dict/>", "<plist><dict/></plist>x", "<plist><dict/><dict/></plist>",
        "<plist><dict><true/></dict></plist>", "<plist><dict><key>a</key></dict></plist>", "<plist><dict><key>a</key><key>b</key><true/></dict></plist>",
        "<plist><array></dict></plist>", "<plist><array>text</array></plist>", "<plist><other/></plist>", "<plist><true>x</true></plist>",
        "<plist><string>a<b/></string></plist>", "<plist><string><![CDATA[a]]></string></plist>", "<plist><dict/><!-- </plist>", "<html><dict/></html>",
        "<!DOCTYPE plist [<!ENTITY a \"b\">]><plist><dict/></plist>", "<plist><dict a=\"b\"/></plist>", "</plist><dict/></plist>",
    ] {
        assert!(matches!(error(damaged.as_bytes()), PlistError::Damaged { .. }), "{damaged}");
    }
    let deep = |levels: usize| format!("<plist>{}{}</plist>", "<array>".repeat(levels), "</array>".repeat(levels));
    assert!(Document::read(deep(64).into_bytes()).is_ok());
    assert!(matches!(error(deep(65).as_bytes()), PlistError::Damaged { problem: "too many levels", .. }));
    assert!(matches!(error(deep(1_000_000).as_bytes()), PlistError::Damaged { .. }));
}

#[test]
fn nothing_of_the_file_is_in_errors_and_debug_texts() {
    let secret = "C02SECRET";
    let document = read(&sample().replace("Lilu.kext", secret));
    let found = document.get(&path!["Kernel", "Add", 0, "BundlePath"]).unwrap().unwrap();
    let new = Change::Set { path: vec![], value: NewValue::Text(secret.into()) };
    let error = Document::read(format!("<plist><dict><{secret}/></dict></plist>").into_bytes()).unwrap_err();
    let all = format!("{document:?} {found:?} {:?} {new:?} {error:?} {error}", found.value());
    assert!(!all.contains("C02") && all.contains("Text"), "{all}");
}

/// Always the same numbers, so a failure can be repeated.
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end as u64) as usize
    }
}

#[test]
fn damaged_files_never_end_the_program() {
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    let good = sample().into_bytes();
    let mut still_read = 0;
    for _ in 0..20_000 {
        let mut bytes = good.clone();
        for _ in 0..=dice.below(3) {
            let at = dice.below(bytes.len());
            match dice.below(4) {
                0 => bytes[at] = b"<>/&;\"= \n\xff\0a"[dice.below(12)],
                1 => bytes.truncate(at.max(1)),
                2 => drop(bytes.drain(at..(at + dice.below(40)).min(bytes.len()))),
                _ => {
                    let piece = bytes[at..(at + dice.below(40)).min(bytes.len())].to_vec();
                    let to = dice.below(bytes.len());
                    bytes.splice(to..to, piece);
                }
            }
            if bytes.is_empty() {
                break;
            }
        }
        let Ok(mut document) = Document::read(bytes.clone()) else { continue };
        still_read += 1;
        assert!(document.bytes() == bytes);
        let _ = document.apply(&[Change::Insert { path: vec![], key: "Z".into(), value: NewValue::Dict(vec![]) }, Change::Remove { path: path!["Hex"].into() }]);
        assert!(Document::read(document.bytes().to_vec()).unwrap() == document);
    }
    assert!(still_read > 1000, "{still_read}");
}

/// Adding something and taking it away again gives the first file, wherever it was.
#[test]
fn every_addition_can_be_taken_back() {
    for text_before in [sample(), sample().replace('\n', "\r\n"), sample().replace(['\n', '\t'], "")] {
        for at in 0..=3 {
            let mut document = read(&text_before);
            let value = NewValue::Array(vec![NewValue::Data(vec![1; 5]), NewValue::Dict(vec![("a".into(), NewValue::Integer(i64::MIN))])]);
            document.apply(&[Change::Push { path: path!["Kernel", "Add"].into(), at, value }]).unwrap();
            assert!(value_at(&document, at) == Value::Data(vec![1; 5]));
            document.apply(&[Change::Remove { path: path!["Kernel", "Add", at].into() }]).unwrap();
            assert!(text(&document) == text_before, "at {at}");
        }
    }
}

fn value_at(document: &Document, at: usize) -> Value {
    value(document, &path!["Kernel", "Add", at, 0])
}
