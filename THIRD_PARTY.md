# Work by others

The [licence of Hackbook](LICENSE) covers our own code, texts and drawings. What is listed here belongs to others.

## In this repository

| What | Where | From | Licence |
|---|---|---|---|
| Hardware data and the drafts of some tables | `app/engine/{acpi,config,data,kexts}` | [OpCore Simplify](https://github.com/lzhoang2801/OpCore-Simplify) | BSD 3-Clause, text beside the data |
| Mac models and catalogue data | `app/engine/{data,fetch,smbios}` | [OpenCorePkg](https://github.com/acidanthera/OpenCorePkg) | BSD 3-Clause, text beside the data |
| Sound layouts | `app/engine/data/tables` | [AppleALC](https://github.com/acidanthera/AppleALC) | BSD 3-Clause, text beside the data |
| Names of PCI devices | `app/engine/data/tables` | [The PCI ID Repository](https://pci-ids.ucw.cz/) | text beside the data |
| The font Inter | `app/ui/fonts`, and as pictures of letters in `app/engine/menu/files/Font` | [Inter](https://github.com/rsms/inter) | SIL Open Font License 1.1, text beside the font |
| Shapes of the Linux logos in the start menu | `app/engine/menu/files/Image` | [Simple Icons](https://github.com/simple-icons/simple-icons) | CC0 1.0. The logos are marks of their owners |
| **Pictures of the macOS versions** | `app/ui/art`, `docs/images`, and inside the numbers of the start menu in `app/engine/menu/files/Image` | Apple's wallpapers, see [the list](#pictures-of-the-macos-versions) | **Apple's copyright.** Not free, and not covered by our licence. They only show which version is meant |

The Rust packages that Hackbook is built with are listed in `app/Cargo.lock`, each with its own licence.

## Downloaded by your PC, not in this repository

OpenCore and the drivers come from their authors when files are built. The full list is in [the catalogue](app/engine/fetch/CATALOGUE.md). The macOS installer comes from Apple.

## Studied, not copied

OpCore Simplify, [OCAT](https://github.com/ic005k/OCAuxiliaryTools), [USBToolBox](https://github.com/USBToolBox/tool), and the guides by [Dortania](https://dortania.github.io/).

## Pictures of the macOS versions

Apple's default wallpapers, cropped to a square and made smaller. The originals came from [512 Pixels](https://512pixels.net/projects/default-mac-wallpapers-in-5k/) on 22 December 2026.

| Image | Original file |
|---|---|
| tahoe.webp | 26-Tahoe-Light-6K-thumb.jpeg |
| sequoia.webp | 15-Sequoia-Light-6K.jpg |
| sonoma.webp | 14-Sonoma-Light.jpg |
| ventura.webp | 13-Ventura-Light.jpg |
| monterey.webp | 12-Monterey-Light.jpg |
| big-sur.webp | 11-Big-Sur-Color-Day-6k.jpg |
| catalina.webp | 10-15-Day-6k.jpg |
| mojave.webp | 10-14-Day-6k.jpg |
| high-sierra.webp | 10-13-6k.jpg |

## Names

Apple, macOS, Windows, Linux, Claude, ChatGPT and other names and logos are marks of their owners. The start menu shows the logos of Windows and Linux only to say which system starts. The logos of Claude and ChatGPT are not in this repository; the window shows the names as text. If you own something here and want it changed or removed, please open an issue.
