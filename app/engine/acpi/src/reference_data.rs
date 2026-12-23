//! Tables taken over from OpCore Simplify, file `Scripts/acpi_guru.py`, commit
//! 14a09b815a2125b6ac080542338a1117759098b8. Copyright (c) 2024, lzhoang2601,
//! BSD 3-Clause: see `LICENSE-OpCore-Simplify.txt` in this crate. That code builds
//! on SSDTTime by CorpNewt (MIT). Only the values were converted.

/// What Windows versions answer to `_OSI`. `Windows 2001 SP3` was added from
/// Dortania's list. MISSING: the check against Microsoft's own page.
pub(crate) const OSI_STRINGS: [&str; 23] = [
    "Windows 2000",
    "Windows 2001",
    "Windows 2001 SP1",
    "Windows 2001.1",
    "Windows 2001 SP2",
    "Windows 2001.1 SP1",
    "Windows 2001 SP3",
    "Windows 2006",
    "Windows 2006 SP1",
    "Windows 2006.1",
    "Windows 2009",
    "Windows 2012",
    "Windows 2013",
    "Windows 2015",
    "Windows 2016",
    "Windows 2017",
    "Windows 2017.2",
    "Windows 2018",
    "Windows 2018.2",
    "Windows 2019",
    "Windows 2020",
    "Windows 2021",
    "Windows 2022",
];

/// A repair for a known mistake in a firmware: something is declared twice, and the
/// second one gets another name.
pub(crate) struct Repair {
    pub comment: &'static str,
    pub find: &'static str,
    pub replace: &'static str,
}

pub(crate) const REPAIRS: [Repair; 4] = [
    Repair {
        comment: "Gigabyte: second _PRW of GPP7 to XPRW",
        find: "3708584847500A021406535245470214065350525701085F505257",
        replace: "3708584847500A0214065352454702140653505257010858505257",
    },
    Repair {
        comment: "Gigabyte: second UP00 of GPP7 to UPXX",
        find: "1047052F035F53425F50434930475050375B82450455503030",
        replace: "1047052F035F53425F50434930475050375B82450455505858",
    },
    Repair {
        comment: "ASRock: second _PRW of GPP6 to XPRW",
        find: "47505036085F4144520C04000200140F5F505257",
        replace: "47505036085F4144520C04000200140F58505257",
    },
    Repair {
        comment: "MSI: second PTXH of GPP1 to XTXH",
        find: "50545848085F41445200140F",
        replace: "58545848085F41445200140F",
    },
];
