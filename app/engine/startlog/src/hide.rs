//! Takes numbers out that belong to one PC or to the made-up Mac.

/// Names of settings, the same on every PC. They help to read the log.
const SHARED: [&str; 8] = [
    "4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102",
    "4D1EDE05-38C7-4A6A-9CC6-4BCCA8B38C14",
    "7C436110-AB2A-4BBB-A880-FE41995C9F82",
    "8BE4DF61-93CA-11D2-AA0D-00E098032B8C",
    "5EDDA193-A070-416A-85EB-2A1181F45B18",
    "36C2AB38-6CA8-4E5A-A0AF-6B4EB1DBB7C1",
    "D719B2CB-3D3A-4596-A3BC-DAD00E67656F",
    "605DAB50-E046-4300-ABB6-3DD810DD8B23",
];
const HIDDEN: &str = "[hidden]";

/// Whatever follows these words, up to the next space.
const BEFORE: [&str; 14] = [
    "Setting SSN ", "Setting HW_SSN ", "Setting MLB ", "Setting HW_MLB ", "Setting ROM ", "Setting HW_ROM ", "Setting HW_BID ", "Setting system-id ",
    "SB uuid ", "ApECID ", ":MLB = ", ":ROM = ", ":SSN = ", ":HW_",
];

/// Whatever follows these words, up to the end of the line. Numbers of the maker can have spaces in them.
const BEFORE_ALL: [&str; 4] = ["MLB from NVRAM took precedence: ", "SSN from NVRAM took precedence: ", "SMBIOS product serial ", "SMBIOS board serial "];

pub(crate) struct Hide {
    private: Vec<String>,
    /// Drives and other parts, so that the same one can still be recognised.
    known: Vec<String>,
}

/// The end of a number such as `0A1B2C3D-....` that begins here.
fn guid(text: &str) -> Option<&str> {
    let part = text.get(..36)?;
    let right = part.bytes().enumerate().all(|(at, byte)| if [8, 13, 18, 23].contains(&at) { byte == b'-' } else { byte.is_ascii_hexdigit() });
    let after = text.as_bytes().get(36).is_none_or(|byte| !byte.is_ascii_hexdigit() && *byte != b'-');
    (right && after).then_some(part)
}

/// `00:11:22:33:44:55` with `:` or `-`.
fn network(text: &str) -> Option<&str> {
    let part = text.get(..17)?;
    let bytes = part.as_bytes();
    let sign = bytes[2];
    let right = matches!(sign, b':' | b'-') && bytes.iter().enumerate().all(|(at, byte)| if at % 3 == 2 { *byte == sign } else { byte.is_ascii_hexdigit() });
    let after = text.as_bytes().get(17).is_none_or(|byte| !byte.is_ascii_hexdigit() && *byte != sign);
    (right && after).then_some(part)
}

impl Hide {
    /// Very short values, such as an empty one, would hide half of the text.
    pub fn new(private: &[String]) -> Hide {
        let mut private: Vec<String> = private.iter().map(|value| value.trim().to_owned()).filter(|value| value.len() >= 6).collect();
        private.sort_by_key(|value| std::cmp::Reverse(value.len()));
        Hide { private, known: Vec::new() }
    }

    pub fn line(&mut self, line: &str) -> String {
        // Nobody should be able to change the screen of a terminal with a file.
        let clean: String = line.chars().filter(|sign| *sign == '\t' || !sign.is_control()).collect();
        let mut text = clean;
        for before in BEFORE {
            if let Some(at) = text.find(before) {
                let from = at + before.len();
                let to = text[from..].find(' ').map_or(text.len(), |space| from + space);
                text.replace_range(from..to, HIDDEN);
            }
        }
        for before in BEFORE_ALL {
            if let Some(at) = text.find(before) {
                text.replace_range(at + before.len().., HIDDEN);
            }
        }
        // "Setting NVRAM GUID:platform-uuid = <...>"
        if ["serial", "uuid", "mlb"].iter().any(|word| text.to_lowercase().split_once(" = ").is_some_and(|(name, _)| name.starts_with("oc: setting nvram") && name.contains(word))) {
            if let Some((name, _)) = text.split_once(" = ") {
                text = format!("{name} = {HIDDEN}");
            }
        }
        for value in &self.private {
            text = replace(&text, value);
        }
        self.numbers(&text)
    }

    fn numbers(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        let mut before = ' ';
        while let Some(rest) = text.get(at..).filter(|rest| !rest.is_empty()) {
            if !before.is_ascii_hexdigit() {
                if let Some(found) = guid(rest) {
                    let upper = found.to_ascii_uppercase();
                    if SHARED.contains(&upper.as_str()) {
                        out.push_str(found);
                    } else {
                        let index = self.known.iter().position(|known| *known == upper).unwrap_or_else(|| {
                            self.known.push(upper);
                            self.known.len() - 1
                        });
                        out.push_str(&format!("GUID-{}", index + 1));
                    }
                    (at, before) = (at + 36, '0');
                    continue;
                }
                if network(rest).is_some() {
                    out.push_str(HIDDEN);
                    (at, before) = (at + 17, '0');
                    continue;
                }
                // The address of a network adapter in a path: "MAC(001122334455,0x1)"
                if let Some(inside) = rest.strip_prefix("MAC(").and_then(|rest| rest.split([',', ')']).next()) {
                    out.push_str("MAC(");
                    out.push_str(HIDDEN);
                    (at, before) = (at + 4 + inside.len(), ' ');
                    continue;
                }
            }
            let Some(sign) = rest.chars().next() else { break };
            out.push(sign);
            (at, before) = (at + sign.len_utf8(), sign);
        }
        out
    }
}

/// Without a difference between large and small letters.
fn replace(text: &str, value: &str) -> String {
    let (lower, value) = (text.to_ascii_lowercase(), value.to_ascii_lowercase());
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (at, _) in lower.match_indices(&value) {
        out.push_str(&text[last..at]);
        out.push_str(HIDDEN);
        last = at + value.len();
    }
    out + &text[last..]
}
