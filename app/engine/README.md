# Hackbook engine

The engine looks at a PC, says which macOS releases it can run, and prepares the OpenCore files. It is our own work. `OpCore-Simplify` is only a source of facts.

State: it goes from the check of a PC to a finished EFI folder. It can check the USB ports of the PC, get macOS from Apple, all of it if the person wants, and write the USB stick. It never asks for administrator rights itself: for a stick, UDisks2 does. Only `fetch` uses the network. Only `fetch` and `build` write files, below folders that the app names, and only `usb` writes to a drive. **One real PC has started macOS with files from it**, an Intel laptop, after one driver was added by hand. Everything else is tested with made-up PCs only, and no result may say more than that.

Numbers in comments, such as (07, section 3.7), are places in the working notes of the project. The notes are not in this repository.

## Crates

```
types  <-  data   <-  detect, compat, smbios, kexts, config
types  <-  acpi, fetch, build
build, offline  <-  usb
plist, build, config, smbios  <-  efi
kexts  <-  ports
all but detect, ports and usb    <-  prepare
```

| Folder | Package | What it does | Main entry points |
|---|---|---|---|
| `types` | `hackbook-types` | Shared words: ids, releases, hardware profile, reports, plans. No input or output, no decisions | `HardwareProfile`, `CompatReport`, `ResolvedPlan` |
| `data` | `hackbook-data` | Tables and lookups, built in from JSON files | `HardwareData::bundled()` |
| `detect` | `hackbook-detect` | Reads a Linux system, Windows, or a Hardware Sniffer report | `detect_linux(root)`, `detect_windows()` (only there), `import_sniffer_report(json)`, `cpu::decode` |
| `compat` | `hackbook-compat` | Compares the PC with all nine releases, then checks the user's choices | `assess`, `resolve` |
| `smbios` | `hackbook-smbios` | Chooses the Mac model | `choose_model` |
| `acpi` | `hackbook-acpi` | Reads the hardware tables of the PC and plans the small tables that macOS needs | `plan`, `refused_without_tables` |
| `kexts` | `hackbook-kexts` | Chooses the drivers, their order and the sound layout | `plan_kexts` |
| `config` | `hackbook-config` | Makes one checked `config.plist` | `generate` |
| `fetch` | `hackbook-fetch` | The catalogue, checked downloads, a cache and unpacking. See `fetch/CATALOGUE.md` | `Catalogue::bundled()`, `Fetcher`, `Cache` |
| `ports` | `hackbook-ports` | Watches the USB ports while the person tries the sockets, and chooses the ports for the USB map. Reads only. | `read(root)`, `PortCheck` |
| `menu` | `hackbook-menu` | Our look for OpenCore's start menu: the pictures and letters, as files for the folder `Resources` | `files()`, `NAME` |
| `plist` | `hackbook-plist` | Reads and changes property lists that somebody else made, and keeps every byte that is not changed. For the editor of startup files. | `Document`, `Change` |
| `offline` | `hackbook-offline` | Reads Apple's `InstallAssistant.pkg` and plans a Mac volume with the installer app in it. Writes to no drive. | `Installer::read`, `Installer::write` |
| `usb` | `hackbook-usb` | Finds USB sticks, erases one after a yes, writes and reads back. | `Drives`, `drives_of_this_computer` |
| `efi` | `hackbook-efi` | The editor for finished startup files: opens them, finds mistakes, changes, undo, review, and saves with a way back. Holds the plain words for every OpenCore setting. No network: the app gives it the files of a new driver | `find`, `Editor`, `Edit`, `save::Copies` |
| `build` | `hackbook-build` | Puts the planned files into one new folder and checks everything | `BuildFolder` |
| `prepare` | `hackbook-prepare` | The one path from a checked PC to a finished EFI folder. Asks all the others in order and decides nothing. | `rehearse`, `select`, `fetch_for_plan`, `plan` (writes nothing), `build` |

What touches this computer in a real build (password window, folders, OpenCore's check program) is in `../host`. The maintainers' tool that makes the catalogue is in `../tools/catalogue`.

The usual order is `detect` (profile), `assess_with_models` (report), `rehearse` (which releases Hackbook can't build today), the user's choices, `select`, `plan`, `build`.

`hackbook_compat::assess_with_models(profile, data, no_model)` is the only way to make a report that a person sees. For every possible release it asks `no_model(&plan)`, which the caller fills with `choose_model(..).err().and_then(|e| e.no_model())`. If the best display device has no Mac model, it tries the other allowed ones, and only then lowers the release. Without this step a PC is told yes and refused later. Three more things to know:

- Before it advises buying a graphics card, it asks the same question with a made-up supported card (`Gpu::made_up_card`). If no release has a Mac model even then, the message is `compat.cardNotEnough`, which does not advise buying one.
- An Intel processor that no table knows is not a no. The PC stays open, with the blocker `compat.cpuNotInList`.
- A release with `Offer::Never`, for example Tahoe on AMD, keeps its status, but it is never suggested, never named in a hint, and no consent is asked for it.

**A build that nobody has tested** needs a yes to a question of its own, asked with nothing else. The app then sets `PlanInput::untested_accepted`. Without it, `build` refuses a release with `Offer::NotYet`. The yes never changes the offer. It goes into `BuildPlan::untested_accepted`, and `BuildInfo::untested` and the notice `build.untested` say so in every finished folder. `Offer::Never` is refused with or without a yes.

## Who decides what

One owner for each decision. Everybody else only reads the result (00, section 6.1).

| Decision | Owner |
|---|---|
| What is in the PC | `detect` |
| What is offered | the support matrix in `data`, applied by `compat` |
| macOS release, graphics roles, target drive, devices to switch off | `compat` |
| Mac model and identity | `smbios` |
| Kexts and sound layout | `kexts` |
| Which USB ports macOS gets | `ports`, or the general set-up in `kexts` if nobody has checked them |
| Which drives are offered as a stick, and when one may be erased | `usb` |
| Kext versions and hashes | the catalogue in `fetch` |
| ACPI tables, patches, quirks and hints | `acpi` |
| Everything else in `config.plist` | `config` |
| Files in the finished folder, stages, checks | `build` |
| Wording and which message is shown | the engine has the English words for its keys (`texts` in `compat`, `smbios` and `prepare`). The app decides what is shown and where |

"Can macOS run here?" (`ReleaseStatus`), "can the app set it up?" (`Offer`) and "how sure are we?" (`Evidence`) are three answers. Never mix them.

## Rules

1. **Planning is pure.** No clock, files, network or chance in `compat`, `smbios`, `acpi`, `kexts` and `config`. `prepare::plan` writes nothing. The order of lists in the input does not change the result.
2. **Unknown is never no, and never yes.** Use `Tri` and `Fact`. Hardware enums have `Unknown` or `Other`, and every `match` handles it.
3. **No panics on any input.** No `unwrap`, `expect`, unchecked index or unchecked arithmetic outside tests.
4. **Nothing personal.** No serial numbers, network addresses, user names or machine ids in types, logs, errors, files or test data. Test data is made up, never copied from a real PC.
5. **Evidence travels with every result.** `HardwareTested` needs a recorded installation. Tahoe is experimental.
6. **Named sets, not positions in a list.**
7. **Ids become text only in `types/src/ids.rs`.**
8. **Data from others keeps its licence.** Each file names source, commit and licence, with the licence text beside it.
9. As few packages as possible: `serde`, `serde_json` and `thiserror`, and where there is no way around it `ureq`, `zip` and `sha2` (downloads), `plist` and `rustix` (build) and `windows-sys` (check on Windows). Warnings are errors.

## Working on it

```
cd app
cargo test --offline -p hackbook-types
```

GitHub runs all tests on Windows too. On a real PC with Windows, only the check and the build were tried, not writing a stick. What was tested, what is only a guess and what somebody has to try there is in `detect/WINDOWS.md`. This checks the types of the Windows code on Linux:

```
RUSTFLAGS="--cfg hackbook_check_windows" CARGO_TARGET_DIR=target/check-windows \
    cargo check --offline -p hackbook-detect -p hackbook-host -p hackbook-ports -p hackbook-usb
```

The sound layouts belong to one version of AppleALC, the one in the catalogue. When that version changes, make the table again with `data/convert.py --apple-alc`. The tests of `hackbook-catalogue-tool` compare it with the real kext, if the downloads are on this computer.

A shared type is missing something? Ask for the change in `types`. Do not make a second one.
