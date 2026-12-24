//! Graphics that need something installed in macOS: a driver from volunteers, NVIDIA's own old one, or the parts
//! that Apple has taken out. The startup files alone are not enough for them, so the stick brings a program for it.

use std::collections::BTreeSet;

use hackbook_fetch::Catalogue;
use hackbook_types::{GraphicsDriver, MacRelease, Need};

use crate::guide::{line, Line};
use crate::pc::{catalogue, Pc};
use crate::report::Tone;
use crate::versions::Release;
use crate::words::short;
use serde::Serialize;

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

/// The two pages about it: what it means, and what to do in macOS.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Graphics {
    pub text: String,
    pub rows: Vec<Row>,
    /// A macOS that needs none of this.
    pub instead: Option<Instead>,
    /// `value` is a name to look for: a file, or a button in the other app.
    pub steps: Vec<Line>,
    /// The button of the other app that would do harm.
    pub never: Option<&'static str>,
    pub notes: Vec<Row>,
    /// The person has done the steps.
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub icon: &'static str,
    pub title: &'static str,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Instead {
    pub id: Release,
    pub name: &'static str,
}

/// The name of the program on the stick, as the Finder shows it.
const FILE: &str = "Set up the graphics";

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

    /// Why the graphics need more, for the first of the two pages.
    fn about(self, gpu: &str, name: &str) -> String {
        match self {
            Driver::Patches { .. } => format!("Apple removed the driver for your {gpu}. A free app, OpenCore Legacy Patcher, brings it back in macOS {name}."),
            Driver::WhateverXe | Driver::NullMoth => format!("Apple never made a driver for your {gpu}. Volunteers made one for macOS {name}, and it is an experiment."),
            Driver::Nvidia => format!("Apple never made a driver for your {gpu}. NVIDIA made one for macOS {name}."),
        }
    }

    fn rows(self) -> Vec<Row> {
        let row = |icon, title, text: String| Row { icon, title, text };
        let size = catalogue().and_then(|all| self.package(all)).map_or(0, |package| package.size / 1_000_000);
        let first = match self {
            Driver::Patches { .. } => row("shield", "It lowers the protection of macOS", "The app changes the system itself, so one protection stays off.".into()),
            Driver::Nvidia => row("again", "Install every update of macOS first", "The driver fits only the newest High Sierra.".into()),
            _ => row("shield", "It lowers the protection of macOS", "The driver does not come from Apple, so one protection stays off.".into()),
        };
        let what = if matches!(self, Driver::Patches { .. }) { "app" } else { "driver" };
        vec![
            first,
            row("again", "Repeat it after every macOS update", "An update takes the driver away, and the picture is slow again.".into()),
            row("download", "It needs the internet in macOS", format!("The {what} is {size} MB. If the Wi-Fi does not work yet, use a cable.")),
        ]
    }

    /// What to do in macOS, with the names of the files and buttons. The program on the stick says the same.
    fn clicks(self) -> Vec<Line> {
        let step = |title: &str, detail: &str, value| line(title, detail, value);
        let back = step("Go back to the first window", "Type yes there. The startup files on the stick then fit the driver.", Some("yes"));
        let restart = step("Restart from the stick", "If macOS starts without it already, open Start without the stick again after that.", None);
        let mut steps = match self {
            Driver::Patches { .. } => vec![
                step("Open this file on the stick", "It gets the app and checks it. Then follow the installer.", Some(FILE)),
                step("Choose this in the app", "OpenCore Legacy Patcher is in the folder Applications.", Some("Post-Install Root Patch")),
                step("Then click this", "macOS asks for your password. Wait until the app is done.", Some("Start Root Patching")),
                step("Don't restart in the app yet", "When it asks, choose this.", Some("Ignore")),
            ],
            Driver::NullMoth => vec![
                step("Open this file on the stick", "It gets the driver and checks it.", Some(FILE)),
                step("Type your password in the second window", "You see nothing while you type it. Then press Return.", None),
                step("Press Return at every question", "That takes the usual answer. Don't restart yet.", Some("Return")),
            ],
            Driver::WhateverXe | Driver::Nvidia => vec![
                step("Open this file on the stick", "It gets the driver and checks it.", Some(FILE)),
                step("Follow the installer to the end", if self == Driver::Nvidia { "If macOS blocks something, allow it in System Preferences under Security & Privacy." } else { "macOS asks for your password." }, None),
                step("Don't restart yet", "One more thing comes first.", None),
            ],
        };
        steps.extend([back, restart]);
        steps
    }

    fn pages(self, gpu: &str, name: &str, instead: Option<Instead>) -> Graphics {
        let row = |icon, title, text: &str| Row { icon, title, text: text.to_owned() };
        let patches = matches!(self, Driver::Patches { .. });
        Graphics {
            text: self.about(gpu, name),
            rows: self.rows(),
            instead,
            steps: self.clicks(),
            never: patches.then_some("Build and Install OpenCore"),
            notes: vec![
                row("again", "After a macOS update", "Open the file on the stick again and repeat all steps."),
                row("help", "If it does not work", if patches { "Ask us. The makers of the app help only with real Macs." } else { "Ask us, and say which graphics you have." }),
            ],
            done: false,
        }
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

impl Pc {
    /// The pages about the graphics. `None` if macOS needs nothing for them.
    pub fn graphics(&self, release: Release, drive: &str) -> Option<Graphics> {
        let driver = self.graphics_driver(release, drive)?;
        let gpu = self.display(Some(release))?;
        // The newest one that has the driver for this card and needs nothing else for it.
        let easy = |r: &Release| *r != release && !r.experimental() && self.can_make(*r).is_some() && self.graphics_driver(*r, drive).is_none()
            && self.display(Some(*r)).is_some_and(|other| other.key == gpu.key) && self.gpu(Some(*r)).tone == Tone::Good;
        let instead = Release::PREFERRED.into_iter().find(easy).map(|id| Instead { id, name: id.name() });
        Some(driver.pages(&short(&gpu.name), release.name(), instead))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_driver_has_its_pages() {
        for driver in [Driver::WhateverXe, Driver::NullMoth, Driver::Patches { tahoe: false }, Driver::Patches { tahoe: true }, Driver::Nvidia] {
            let pages = driver.pages("GeForce GTX 770", "Sequoia", None);
            assert!(pages.text.contains("GeForce GTX 770") && pages.text.contains("macOS Sequoia"));
            assert_eq!(pages.rows.len(), 3);
            assert!(!pages.rows[2].text.contains(" 0 MB"), "{driver:?}: {}", pages.rows[2].text);
            assert_eq!(pages.steps[0].value.as_deref(), Some(FILE), "{driver:?}");
            assert!(pages.steps.iter().any(|step| step.value.as_deref() == Some("yes")) && pages.steps.last().unwrap().title.starts_with("Restart"));
            assert!((4..=6).contains(&pages.steps.len()));
            assert_eq!(pages.never.is_some(), matches!(driver, Driver::Patches { .. }));
            // The program on the stick says the same words.
            for name in pages.steps.iter().filter_map(|step| step.value.as_deref()).filter(|name| matches!(driver, Driver::Patches { .. }) && *name != FILE) {
                assert!(PROGRAM.contains(name), "{name}");
            }
        }
        assert!(PROGRAM.contains("Never choose Build and Install OpenCore"));
    }
}
