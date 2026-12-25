//! Hackbook's own look for OpenCore's start menu: every macOS is its number, filled with its picture.
//!
//! OpenCanopy reads the files from the folder `Resources` beside `OpenCore.efi`. They are part of the
//! program, so nothing has to be downloaded. The folder is called [`NAME`].

mod files;

/// The folder below `Resources/Image`, and the name that people see.
pub const NAME: &str = "Hackbook";

/// Every picture and the letters, with their paths in OpenCore's folder.
pub fn files() -> impl Iterator<Item = (String, &'static [u8])> {
    files::FILES.iter().map(|(name, bytes)| {
        let path = name.strip_prefix("Image/").map_or_else(|| format!("Resources/{name}"), |icon| format!("Resources/Image/{NAME}/{icon}"));
        (path, *bytes)
    })
}

#[cfg(test)]
mod tests {
    use super::files;

    /// The pictures of an `.icns` file, and their sizes. OpenCanopy takes `ic07` for a usual screen
    /// and `ic13` for one with fine dots.
    fn sizes(bytes: &[u8]) -> Vec<(String, u32, u32)> {
        let number = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!((&bytes[..4], number(4) as usize), (b"icns".as_slice(), bytes.len()));
        let (mut at, mut found) = (8, Vec::new());
        while at < bytes.len() {
            let picture = at + 8;
            assert!(bytes[picture..].starts_with(b"\x89PNG\r\n\x1a\n"));
            found.push((String::from_utf8(bytes[at..at + 4].to_vec()).unwrap(), number(picture + 16), number(picture + 20)));
            at += number(at + 4) as usize;
        }
        assert_eq!(at, bytes.len());
        found
    }

    /// One picture with a wrong size, and OpenCore shows only words: `GuiApp.c` of OpenCore 1.0.8.
    #[test]
    fn every_picture_has_the_size_that_opencanopy_wants() {
        let mut seen = 0;
        for (path, bytes) in files().filter(|(path, _)| path.ends_with(".icns")) {
            let name = path.rsplit('/').next().unwrap().trim_end_matches(".icns");
            let both = sizes(bytes);
            assert_eq!(both.iter().map(|(kind, ..)| kind.as_str()).collect::<Vec<_>>(), ["ic07", "ic13"], "{name}");
            let (width, height) = (both[0].1, both[0].2);
            assert_eq!((both[1].1, both[1].2), (2 * width, 2 * height), "{name}");
            match name {
                "Background" => {}
                "Cursor" => assert!(width <= 144 && height <= 144, "{name}"),
                "Selected" => assert_eq!((width, height), (144, 144), "{name}"),
                "Selector" | "SetDefault" => assert!(width <= 144 && height <= 40, "{name}"),
                "Left" | "Right" => assert_eq!((width, height), (40, 40), "{name}"),
                "ShutDown" | "Restart" | "BtnFocus" | "Password" | "Dot" | "Enter" | "Lock" => assert!(width <= 256 && height <= 144, "{name}: {width} x {height}"),
                _ => assert_eq!((width, height), (128, 128), "{name}"),
            }
            seen += 1;
        }
        assert_eq!(seen, 72);
        assert_eq!(files().filter(|(path, _)| path.starts_with("Resources/Font/Font_")).count(), 4);
    }

    /// Every macOS that Hackbook installs has its number, for the system and for its installer, inside and on a stick.
    #[test]
    fn every_macos_has_its_number() {
        let there: Vec<String> = files().map(|(path, _)| path).collect();
        for version in ["10_13", "10_14", "10_15", "11", "12", "13", "14", "15", "26"] {
            for name in ["Apple", "AppleRecv", "ExtApple", "ExtAppleRecv"] {
                assert!(there.contains(&format!("Resources/Image/Hackbook/{name}{version}.icns")), "{name}{version}");
            }
        }
    }
}
