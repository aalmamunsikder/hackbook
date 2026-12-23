//! Names: from what the firmware says to what people can read.

/// People give their Bluetooth devices names of their own, often with their first name.
/// So the name of such a device is never kept.
pub(crate) const BLUETOOTH_DEVICE: &str = "Bluetooth device";

/// Collapses spaces, drops control characters and limits the length. The content is
/// not changed otherwise.
pub(crate) fn text(raw: &str) -> String {
    let words = raw.split(|c: char| c.is_whitespace() || c.is_control() || c == '\u{fffd}').filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ").chars().take(200).collect::<String>().trim_end().to_owned()
}

/// The same, and `None` for the fillers that board makers forget to replace.
pub(crate) fn name(raw: &str) -> Option<String> {
    let name = text(raw);
    (!is_placeholder(&name)).then_some(name)
}

fn is_placeholder(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let inside = ["to be filled by o.e.m", "default string", "system manufacturer", "system product name", "system version",
        "not applicable", "not specified", "type1productconfigid", "type2 - board"];
    let whole = ["", "o.e.m.", "oem", "o.e.m", "unknown", "undefined", "invalid", "none", "n/a", "base board", "base board product name",
        "base board manufacturer", "system name", "system family", "x.x", "empty", "null", "*"];
    whole.contains(&lower.as_str())
        || inside.iter().any(|phrase| lower.contains(phrase))
        // "0", "......", "0123456789" and "123456789".
        || lower.chars().all(|c| !c.is_alphanumeric() || c == '0')
        || lower == "0123456789"
        || lower == "123456789"
}

/// Short maker names for display. Rules must use the full text.
pub(crate) fn maker(name: &str) -> String {
    const KNOWN: &[(&str, &str)] = &[
        ("asustek", "ASUS"),
        ("asus", "ASUS"),
        ("micro-star", "MSI"),
        ("gigabyte", "Gigabyte"),
        ("asrock", "ASRock"),
        ("hewlett-packard", "HP"),
        ("hp", "HP"),
        ("lenovo", "Lenovo"),
        ("dell", "Dell"),
        ("intel", "Intel"),
        ("advanced micro devices", "AMD"),
        ("nvidia", "NVIDIA"),
        ("acer", "Acer"),
        ("samsung", "Samsung"),
        ("microsoft", "Microsoft"),
        ("toshiba", "Toshiba"),
        ("fujitsu", "Fujitsu"),
        ("huawei", "Huawei"),
        ("razer", "Razer"),
        ("google", "Google"),
        ("biostar", "Biostar"),
        ("realtek", "Realtek"),
        ("broadcom", "Broadcom"),
        ("qualcomm atheros", "Qualcomm Atheros"),
        ("mediatek", "MediaTek"),
        ("sandisk", "SanDisk"),
    ];
    let name = text(name);
    let lower = name.to_ascii_lowercase();
    let whole_word = |key: &str| lower.strip_prefix(key).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()));
    if let Some((_, short)) = KNOWN.iter().find(|(key, _)| whole_word(key)) {
        return (*short).to_owned();
    }
    // Unknown makers only lose the legal form at the end.
    let mut short = name.as_str();
    loop {
        let cut = short.trim_end_matches([' ', ',', '.']);
        let endings = ["inc", "corp", "corporation", "ltd", "co", "gmbh", "llc", "limited", "s.a", "b.v"];
        let ending = cut.rsplit_once([' ', ',']).filter(|(_, last)| endings.contains(&last.to_ascii_lowercase().as_str()));
        match ending {
            Some((rest, _)) => short = rest,
            None => return cut.to_owned(),
        }
    }
}

/// Maker and model without saying the maker twice: `ASUS TUF GAMING B550M-PLUS`.
pub(crate) fn maker_and_model(maker_name: Option<&str>, model: Option<&str>) -> String {
    let maker = maker_name.map(maker).unwrap_or_default();
    let mut model = text(&model.unwrap_or_default().replace('_', " "));
    if maker == "ASUS" {
        model = text(&model.replace("ASUSLaptop", "").replace("ASUS Laptop", ""));
    }
    // `Z999ZAB Z999ZA`: the short code only repeats the start of the long one.
    let words: Vec<&str> = model.split(' ').collect();
    if let [first @ .., long, short] = words.as_slice() {
        let is_code = |word: &str| word.len() >= 4 && word.bytes().any(|b| b.is_ascii_digit());
        if is_code(short) && long.starts_with(short) {
            model = first.iter().chain([long]).copied().collect::<Vec<_>>().join(" ");
        }
    }
    // `Qualcomm Atheros` and `Qualcomm QCA61x4A`: the shorter name of the same maker.
    let short = if maker == "Qualcomm Atheros" { "Qualcomm" } else { "" };
    for own in [maker_name.unwrap_or_default(), &maker, short] {
        let rest = model.get(..own.len()).filter(|start| !own.is_empty() && start.eq_ignore_ascii_case(own));
        if let Some(rest) = rest.and_then(|_| model.get(own.len()..)).filter(|rest| rest.starts_with(' ')) {
            model = rest.trim().to_owned();
        }
    }
    text(&format!("{maker} {model}"))
}

/// `MM/DD/YYYY`, `MM/DD/YY` or `YYYYMMDD...` to `YYYY-MM-DD`.
pub(crate) fn date(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let number = |text: &str, range: std::ops::RangeInclusive<u16>| {
        let ok = (1..=4).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
        text.parse::<u16>().ok().filter(|n| ok && range.contains(n))
    };
    let (year, month, day) = if let Some((month, rest)) = raw.split_once('/') {
        let (day, year) = rest.split_once('/')?;
        let year = match year.len() {
            4 => number(year, 1980..=2099)?,
            // Two digits are from the time around the year 2000.
            2 => number(year, 0..=99).map(|year| if year >= 80 { 1900 + year } else { 2000 + year })?,
            _ => return None,
        };
        (year, number(month, 1..=12)?, number(day, 1..=31)?)
    } else if raw.get(4..5) == Some("-") {
        (number(raw.get(..4)?, 1980..=2099)?, number(raw.get(5..7)?, 1..=12)?, number(raw.get(8..10)?, 1..=31)?)
    } else {
        (number(raw.get(..4)?, 1980..=2099)?, number(raw.get(4..6)?, 1..=12)?, number(raw.get(6..8)?, 1..=31)?)
    };
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

/// The product name if the names belong to a virtual computer.
pub(crate) fn virtual_machine(maker: Option<&str>, model: Option<&str>) -> Option<String> {
    let both = format!("{} {}", maker.unwrap_or_default(), model.unwrap_or_default()).to_ascii_lowercase();
    let known = [("qemu", "QEMU"), ("vmware", "VMware"), ("virtualbox", "VirtualBox"), ("innotek gmbh", "VirtualBox"),
        ("parallels", "Parallels"), ("xen ", "Xen")];
    let found = known.iter().find(|(key, _)| both.contains(key)).map(|(_, name)| (*name).to_owned());
    // Microsoft also makes real PCs, so its name alone means nothing.
    found.or_else(|| both.contains("microsoft corporation virtual machine").then(|| "Hyper-V".to_owned()))
}

/// A name that only a Mac has: `iMac19,1`.
pub(crate) fn is_mac_model(name: &str) -> bool {
    name.trim().parse::<hackbook_types::MacModelId>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fillers_are_dropped_and_real_names_stay() {
        for filler in ["", "  ", "To Be Filled By O.E.M.", "Default string", "System Product Name", "O.E.M.", "0", "......", "Not Specified",
            "0123456789", "UNKNOWN"] {
            assert_eq!(name(filler), None, "{filler}");
        }
        for real in ["B550 Product Edition", "Manufacturer X", "MS-7C02", "0A58", "OEMaster 5"] {
            assert_eq!(name(real).as_deref(), Some(real));
        }
        assert_eq!(name("  X570   AORUS\tELITE \0").as_deref(), Some("X570 AORUS ELITE"));
        assert_eq!(text(&"é".repeat(1000)).chars().count(), 200);
    }

    #[test]
    fn makers_and_models_read_well() {
        for (maker, model, expected) in [
            ("ASUSTeK COMPUTER INC.", "TUF GAMING B550M-PLUS", "ASUS TUF GAMING B550M-PLUS"),
            ("ASUSTeK COMPUTER INC.", "Example_ASUSLaptop Z999ZAB_Z999ZA", "ASUS Example Z999ZAB"),
            ("Micro-Star International Co., Ltd.", "B450 TOMAHAWK MAX (MS-7C02)", "MSI B450 TOMAHAWK MAX (MS-7C02)"),
            ("Dell Inc.", "XPS 13 9300", "Dell XPS 13 9300"),
            ("HP", "HP EliteBook 840 G5", "HP EliteBook 840 G5"),
            ("HPE", "ProLiant", "HPE ProLiant"),
            ("Qualcomm Atheros", "Qualcomm QCA61x4A Example", "Qualcomm Atheros QCA61x4A Example"),
            ("Example Works Co., Ltd.", "One", "Example Works One"),
        ] {
            assert_eq!(maker_and_model(Some(maker), Some(model)), expected);
        }
        assert_eq!(maker_and_model(None, None), "");
        assert_eq!(maker("Inc."), "Inc");
    }

    #[test]
    fn dates() {
        assert_eq!(date("05/29/2023").as_deref(), Some("2023-05-29"));
        assert_eq!(date("5/9/09").as_deref(), Some("2009-05-09"));
        assert_eq!(date("20190312000000.000000+000").as_deref(), Some("2019-03-12"));
        assert_eq!(date("2021-02-03").as_deref(), Some("2021-02-03"));
        for bad in ["", "13/01/2020", "1/1", "é/é/é", "2020", "99999999", "+1/+2/2020", "ééééé"] {
            assert_eq!(date(bad), None, "{bad}");
        }
    }

    #[test]
    fn virtual_computers() {
        assert_eq!(virtual_machine(Some("QEMU"), Some("Standard PC")).as_deref(), Some("QEMU"));
        assert_eq!(virtual_machine(Some("Microsoft Corporation"), Some("Virtual Machine")).as_deref(), Some("Hyper-V"));
        assert_eq!(virtual_machine(Some("Microsoft Corporation"), Some("Surface Pro 7")), None);
        assert_eq!(virtual_machine(None, None), None);
    }
}
