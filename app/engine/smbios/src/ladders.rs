//! The model ladders of spec 03, section 3.5, as data.
//!
//! A ladder lists Mac models for one kind of PC, best match first. The first model that
//! the chosen macOS supports wins. Which releases a model supports comes from
//! `HardwareData::mac_models`, never from here.

use hackbook_types::{Evidence, MacRelease, RuleId};

pub(crate) struct Ladder {
    pub rule: RuleId,
    /// How sure we are inside `from..=to`. Outside it the pairing of model and PC is a guess.
    pub evidence: Evidence,
    pub from: MacRelease,
    pub to: MacRelease,
    pub models: &'static [&'static str],
}

impl Ladder {
    /// Tahoe is experimental, so no ladder claims more than a guess there.
    pub fn evidence_for(&self, release: MacRelease) -> Evidence {
        if release != MacRelease::Tahoe && (self.from..=self.to).contains(&release) {
            self.evidence
        } else {
            Evidence::Uncertain
        }
    }
}

macro_rules! ladders {
    ($($id:ident $rule:literal $evidence:ident $from:ident $to:ident : $($model:literal)+;)+) => {
        $(pub(crate) static $id: Ladder = Ladder {
            rule: RuleId::from_static(concat!("03.", $rule)),
            evidence: Evidence::$evidence,
            from: MacRelease::$from,
            to: MacRelease::$to,
            models: &[$($model),+],
        };)+

        pub(crate) static ALL: &[&Ladder] = &[$(&$id),+];
    };
}

// Name, row in the spec, evidence and the releases it holds for, then the models.
ladders! {
    // Desktop or mini PC where only a card shows a picture. D0 and L0 are for the first Core
    // processors. Their own Macs have an older serial number format, so these are the next ones.
    D0 "D0" ReferenceOnly HighSierra Sequoia: "MacPro6,1" "iMacPro1,1" "MacPro7,1";
    D1 "D1" Verified HighSierra Sequoia: "MacPro6,1" "iMacPro1,1" "MacPro7,1";
    D2 "D2" ReferenceOnly HighSierra Sequoia: "iMacPro1,1" "MacPro7,1";
    D2_HEDT "D2" Verified HighSierra Sequoia: "iMacPro1,1" "MacPro7,1";
    D3 "D3" Verified HighSierra Sequoia: "MacPro7,1" "iMacPro1,1";
    D4 "D4" Verified HighSierra Sequoia: "MacPro6,1" "iMacPro1,1" "MacPro7,1";
    D5 "D5" ReferenceOnly HighSierra Sequoia: "iMacPro1,1" "MacPro7,1";

    // Desktop or mini PC with a card and running Intel graphics.
    P1 "P1" Verified HighSierra Monterey: "iMac12,2" "MacPro6,1" "iMacPro1,1" "MacPro7,1";
    P2 "P2" Verified HighSierra Monterey: "iMac13,2" "iMac15,1" "MacPro6,1" "iMacPro1,1" "MacPro7,1";
    P3 "P3" Verified HighSierra Ventura: "iMac15,1" "iMac17,1" "iMacPro1,1" "MacPro7,1";
    P4 "P4" Verified HighSierra Ventura: "iMac17,1" "iMacPro1,1" "MacPro7,1";
    P5 "P5" Verified HighSierra Ventura: "iMac17,1" "iMac18,3" "iMac19,1" "iMac20,1";
    P6 "P6" Verified HighSierra Ventura: "iMac18,3" "iMac19,1" "iMac20,1";
    P7 "P7" Verified HighSierra Sequoia: "iMac19,1" "iMac18,3" "iMac20,1";
    P8 "P8" Verified Catalina Sequoia: "iMac20,1" "iMac19,1" "iMac18,3";
    P9 "P9" Verified Catalina Sequoia: "iMac20,2" "iMac19,1" "iMac18,3";

    // Desktop with Intel graphics only.
    // The later models of I1 to I4 are for macOS versions without a driver of Apple. OpenCore Legacy Patcher looks at
    // the graphics and not at the model, and a model that the version supports gets its updates.
    I1 "I1" Verified HighSierra HighSierra: "iMac12,2" "iMac14,4" "iMac18,1" "iMac19,1" "iMac20,1";
    I2 "I2" Verified HighSierra BigSur: "iMac13,1" "iMac14,4" "iMac18,1" "iMac19,1" "iMac20,1";
    I3 "I3" Verified HighSierra Monterey: "iMac14,4" "iMac16,2" "iMac18,1" "iMac19,1" "iMac20,1";
    I4 "I4" Verified HighSierra Monterey: "iMac16,2" "iMac18,1" "iMac19,1" "iMac20,1";
    I5 "I5" Verified HighSierra Ventura: "iMac17,1" "iMac18,1" "iMac19,1" "iMac20,1";
    I6 "I6" Verified HighSierra Ventura: "iMac18,1" "iMac19,1" "iMac20,1";
    I7 "I7" Verified HighSierra Sequoia: "iMac19,1" "iMac18,3" "iMac20,1";
    I8 "I8" Verified Catalina Sequoia: "iMac20,1" "iMac19,1" "iMac18,3";
    I9 "I9" Verified Catalina Sequoia: "iMac20,2" "iMac19,1" "iMac18,3";

    // Mini PC with Intel graphics only.
    M1_TWO_CORES "M1" Verified HighSierra HighSierra: "Macmini5,1" "Macmini7,1" "iMac18,1" "Macmini8,1" "iMac20,1";
    M1_FOUR_CORES "M1" Verified HighSierra HighSierra: "Macmini5,3" "Macmini7,1" "iMac18,1" "Macmini8,1" "iMac20,1";
    M2_TWO_CORES "M2" Verified HighSierra Monterey: "Macmini6,1" "Macmini7,1" "iMac18,1" "Macmini8,1" "iMac20,1";
    M2_FOUR_CORES "M2" Verified HighSierra Monterey: "Macmini6,2" "Macmini7,1" "iMac18,1" "Macmini8,1" "iMac20,1";
    M3 "M3" Verified HighSierra Monterey: "Macmini7,1" "iMac18,1" "Macmini8,1" "iMac20,1";
    M4 "M4" Verified HighSierra Monterey: "iMac16,1" "iMac18,1" "Macmini8,1" "iMac20,1";
    M5 "M5" Verified HighSierra Monterey: "iMac17,1" "iMac18,1" "Macmini8,1" "iMac20,1";
    M6 "M6" Verified HighSierra Ventura: "iMac18,1" "Macmini8,1" "iMac20,1";
    M7 "M7" Verified Mojave Sequoia: "Macmini8,1" "iMac18,1" "iMac20,1";
    // Laptop models, because Apple never made a desktop Mac with Ice Lake.
    M8 "M8" ReferenceOnly Catalina Sequoia: "MacBookAir9,1" "MacBookPro16,2";

    // Laptop whose Intel graphics drive the screen.
    L0 "L0" Uncertain HighSierra HighSierra: "MacBookPro8,1" "MacBookPro11,4" "MacBookPro14,1" "MacBookPro15,2" "MacBookPro16,2";
    // As for I1 to I4.
    L1_LOW "L1" Verified HighSierra HighSierra: "MacBookPro8,1" "MacBookPro11,4" "MacBookPro14,1" "MacBookPro15,2" "MacBookPro16,2";
    L1_HIGH "L1" Verified HighSierra HighSierra: "MacBookPro8,2" "MacBookPro11,4" "MacBookPro14,1" "MacBookPro15,1" "MacBookPro16,1";
    L2 "L2" Verified HighSierra BigSur: "MacBookPro10,2" "MacBookPro11,1" "MacBookPro11,4" "MacBookPro14,1" "MacBookPro15,2" "MacBookPro16,2";
    L3 "L3" Verified HighSierra BigSur: "MacBookPro10,1" "MacBookPro11,4" "MacBookPro14,1" "MacBookPro15,1" "MacBookPro16,1";
    L4 "L4" Verified HighSierra Ventura: "MacBookPro11,1" "MacBookPro11,4" "MacBookPro14,1" "MacBookPro15,2" "MacBookPro16,2";
    L5 "L5" Verified HighSierra Ventura: "MacBookPro11,4" "MacBookPro14,1" "MacBookPro15,1" "MacBookPro16,1";
    L6_LOW "L6" Verified HighSierra Ventura: "MacBookPro12,1" "MacBookPro14,1" "MacBookPro15,2" "MacBookPro16,2";
    L6_HIGH "L6" Verified HighSierra Ventura: "MacBookPro11,4" "MacBookPro14,1" "MacBookPro15,1" "MacBookPro16,1";
    L7 "L7" Verified HighSierra Ventura: "MacBookPro13,1" "MacBookPro14,1" "MacBookPro15,2" "MacBookPro16,2";
    L8 "L8" Verified HighSierra Ventura: "MacBookPro13,3" "MacBookPro14,1" "MacBookPro15,1" "MacBookPro16,1";
    L9 "L9" Verified HighSierra Ventura: "MacBookPro14,1" "MacBookPro15,2" "MacBookPro16,2";
    L10 "L10" Verified HighSierra Ventura: "MacBookPro14,3" "MacBookPro15,1" "MacBookPro16,1";
    L11 "L11" Verified Mojave Sequoia: "MacBookPro15,2" "MacBookPro14,1" "MacBookPro16,2";
    L12 "L12" Verified Mojave Sequoia: "MacBookPro15,1" "MacBookPro14,3" "MacBookPro16,1";
    L13 "L13" Verified Catalina Sequoia: "MacBookPro16,3" "MacBookPro15,2" "MacBookPro14,1" "MacBookPro16,2";
    L14 "L14" Verified Catalina Sequoia: "MacBookPro16,1" "MacBookPro15,1" "MacBookPro14,3";
    L15 "L15" Verified Catalina Sequoia: "MacBookAir9,1" "MacBookPro16,2";

    // Intel Xe graphics alone, with the driver WhateverXe. No Mac ever had them. These two run a desktop with it,
    // although they expect no graphics of Intel.
    X1 "X1" ReferenceOnly BigSur Sequoia: "iMacPro1,1" "MacPro7,1";
    X2 "X2" ReferenceOnly BigSur Sequoia: "MacBookPro16,2";
    // Laptop with AMD graphics in the processor.
    L16 "L16" ReferenceOnly Catalina Sequoia: "MacBookPro16,2";
    // Laptop whose screen hangs on the separate graphics chip. The Macs have both kinds too.
    L17 "L17" Uncertain HighSierra Sequoia: "MacBookPro16,1" "MacBookPro15,1" "MacBookPro14,3";
}
