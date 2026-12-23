//! Graphics that need something installed in macOS: a driver from volunteers, NVIDIA's own old one, or the parts
//! that Apple has taken out. The startup files alone are not enough for them, so the stick brings a program for it.

use std::collections::BTreeSet;

use hackbook_fetch::Catalogue;
use hackbook_types::{GraphicsDriver, MacRelease, Need};

use crate::guide::{line, Line};

const PROGRAM: &str = include_str!("set_up_graphics.sh");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Driver {
    WhateverXe,
    NullMoth,
    /// For macOS 26, their makers have a version of its own.
    Patches { tahoe: bool },
    /// Only for the last High Sierra. NVIDIA gives it only from its own address.
    Nvidia,
}

struct Package<'a> {
    name: &'a str,
    url: &'a str,
    size: u64,
    sum: String,
    file: &'a str,
}

impl Driver {
    pub fn of(needs: &BTreeSet<Need>, release: MacRelease) -> Option<Driver> {
        let has = |driver| needs.contains(&Need::GraphicsDriver(driver));
        Some(if has(GraphicsDriver::WhateverXe) {
            Driver::WhateverXe
        } else if has(GraphicsDriver::NullMoth) {
            Driver::NullMoth
        } else if has(GraphicsDriver::NvidiaWebDrivers) {
            Driver::Nvidia
        } else if needs.contains(&Need::RootPatcher) {
            Driver::Patches { tahoe: release >= MacRelease::Tahoe }
        } else {
            return None;
        })
    }

    fn component(self) -> Option<&'static str> {
        Some(match self {
            Driver::WhateverXe => "whateverxe-graphics",
            Driver::NullMoth => "nullmoth-nvk",
            Driver::Patches { tahoe: false } => "oclp",
            Driver::Patches { tahoe: true } => "oclp-tahoe",
            Driver::Nvidia => return None,
        })
    }

    fn package(self, catalogue: &Catalogue) -> Option<Package<'_>> {
        let Some(id) = self.component() else {
            return Some(Package {
                name: "the NVIDIA Web Driver 387.10.10.10.40.140",
                url: "https://images.nvidia.com/mac/pkg/387/WebDriver-387.10.10.10.40.140.pkg",
                size: 63_950_155,
                sum: String::new(),
                file: "WebDriver-387.10.10.10.40.140.pkg",
            });
        };
        let part = catalogue.component(&id.parse().ok()?)?;
        let output = part.payload.outputs().first()?.as_str();
        Some(Package {
            name: &part.display_name,
            url: part.urls.first()?.as_str(),
            size: part.size,
            sum: part.sha256.to_string(),
            file: output.rsplit('/').next()?,
        })
    }

    /// `Set up the graphics.command`. `None` if our list of downloads does not have what it needs.
    pub fn program(self, catalogue: &Catalogue) -> Option<Vec<u8>> {
        let package = self.package(catalogue)?;
        let kind = match self {
            Driver::WhateverXe => "xe",
            Driver::NullMoth => "nvidia",
            Driver::Patches { .. } => "patches",
            Driver::Nvidia => "web",
        };
        let size = package.size.to_string();
        let values = [
            ("@KIND@", kind), ("@NAME@", package.name), ("@URL@", package.url), ("@SIZE@", &size), ("@SUM@", &package.sum),
            ("@FILE@", package.file), ("@WAITING@", hackbook_config::special::WAITING),
        ];
        // They stand between single quotes in the program.
        if values.iter().any(|(_, value)| value.contains(|c: char| c == '\'' || c.is_control())) {
            return None;
        }
        Some(values.iter().fold(PROGRAM.to_owned(), |text, (name, value)| text.replace(name, value)).into_bytes())
    }

    /// What to do in macOS, before anything else.
    pub fn steps(self) -> Vec<Line> {
        let first = match self {
            Driver::Nvidia => "Install every update from the App Store first. Then open",
            _ => "Connect to the internet and open",
        };
        let more = match self {
            Driver::Patches { .. } => " It gets the free app OpenCore Legacy Patcher and says what to choose in it.",
            _ => " It gets the driver from its authors and says what to do.",
        };
        vec![
            line("The picture is slow at first", "That is normal. macOS uses your graphics fully only after the next step.", None),
            line("Set up the graphics", format!("{first} the stick in macOS and double-click the file Set up the graphics.{more} Then restart from the stick."), None),
            line("Do that again after an update of macOS", "An update takes the graphics driver away or stops it. Wait a few weeks before you install one.", None),
        ]
    }
}
