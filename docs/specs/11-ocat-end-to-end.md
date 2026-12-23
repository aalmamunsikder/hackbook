# 11. OCAT, end to end, and an "existing EFI" part for Hackbook

Studied: OCAT, "OpenCore Auxiliary Tools" (Qt, C++). Two copies, read only:

| Name here | Folder | Commit |
|---|---|---|
| original | `OCAT/original` (ic005k) | `d9c7744`, 2025-09-10 |
| fork | `OCAT/fork` (YBronst) | `e845ff4`, 2026-12-17 |

Date of this study: 2026-12-23.

**How we know this.**
- READ: almost all of the code that opens, changes, saves, downloads and copies. File and line are those of the original, in `OCAT/original/src/`, unless the text says "fork". `mw` is `mainwindow.cpp`, `Method` is `Method.cpp`, `sync` is `syncocdialog.cpp`, `newkey` is `dlgnewkeyfield.cpp`.
- COMPARED: the two copies, and the list of settings in OCAT with our own in `engine/config/src/schema.rs`.
- NOT DONE: nothing was built or started. So "it loses this value" means that the code does it, not that we watched it. The search and the copy and paste of table rows were only skimmed.
- Our own code was read on the morning of 2026-12-23. Other work was going on, so look again before you start.

## 0. What was decided and built (2026-12-23)

The owner decided against the order in 6.3 and 9.2: **the editor comes now**, because Hackbook can't be right for every PC, and then people need a way to change the files themselves. The check-up is part of it: it is the first page. This section counts where the rest of this document says something else.

Built, for Linux: `app/engine/efi` (`hackbook-efi`), `app/src-tauri/src/editor.rs`, `app/ui/js/pages/editor.js`. Design: screens E1 to E4 in `design/hackbook.figcraft`.

- **Ways in:** "Edit Startup Files..." on the first page (our own files, any folder, a USB stick) and "Edit..." on the page with the finished files, on all of its tabs.
- **Pages:** Overview (mistakes with a button that repairs them), Start Options, Drivers, Hardware Tables, Devices, Mac Model, Start Menu, All Settings, and a search over everything. Every setting of OpenCore 1.0.8 has our own plain words beside its real name.
- **Drivers:** the ones of our catalogue with one press, checked by hash, or files from this computer. Newer versions of drivers that are there are offered.
- **Undo and redo** for every change. Nothing is written before "Review and Save...", which lists every change and asks OpenCore's own `ocvalidate`.
- **Saving:** files that Hackbook made are never changed. A save makes a new set (`BuildFolder::save_edit`), and the old one is the way back. Files from elsewhere are changed where they are, after a copy: copies are kept by their hash in `backups`, each file is written beside the old one, read back and then swapped, `config.plist` last. After a fault everything is put back. If another program changed the files meanwhile, nothing is written.
- **Only for looking:** files with a seal (Vault), a setting that is there twice, links or names that can't be copied.

Not built: new versions of OpenCore itself for files from elsewhere, the EFI partition inside the PC (only folders and mounted sticks), Windows, a check whether `OpenRuntime.efi` is from the same version as `OpenCore.efi`. The version of `OpenCore.efi` is only known by its hash, and only for 1.0.8. For any other the names of settings are not judged, and `ocvalidate` is not asked.

## 1. In short

- OCAT is an editor for `config.plist` with a store of OpenCore files beside it. It is made for people who know what a quirk is.
- Its good ideas: one place to open an EFI folder, see what is in it, add a file and get its entry, update OpenCore and the drivers, and check with `ocvalidate`.
- Its weak side is safety. It throws away what it does not know, it writes over the EFI without a copy, it loads files without checking them, and it can say "OK" when nothing was checked.
- Hackbook can make files for this PC, but it can't open files that exist. That is the gap that OCAT shows us.
- **Our answer is not an editor. It is a check-up:** open, explain, repair with a way back. The full list of settings comes last, for those who ask for it.

## 2. What OCAT does

### 2.1 Opening a file (`mw:232-338`)

| Step | What happens |
|---|---|
| Test | `PListSerializer::fileValidation` (`plistserializer.cpp:166-185`) only asks if some reader can read it. It never asks if it is an OpenCore config |
| Read | A second reader builds a map (`plistparser.cpp:10-98`). Keys are sorted, so their order is lost. Comments in the XML are lost. A key that is there twice becomes one |
| Types | integer: 64 bit. real: read as a short float, so digits are lost (`:53`). An unknown type becomes "nothing" (`:60-62`) |
| Show | Eight functions `ParserACPI` to `ParserUEFI` fill tables, boxes and fields |
| After | It marks missing files in colour, and runs `ocvalidate` |

Only top-level keys that begin with `#` are carried along (`mw:268-276`, `1690-1692`). Any other unknown section is gone after the next save.

### 2.2 Saving a file (`mw:1676-1726`)

1. The file becomes `oldConfig.plist` in the same folder. The one from before is deleted first. Nobody looks if the copy worked (`1677-1681`).
2. Eight sections are built again from the window.
3. The real file is deleted (`1703-1704`) and then written anew in the same place (`plistserializer.cpp:119-139`). Errors are not shown.
4. `ocvalidate` runs, missing files are marked, and the window says "saved".

What a section may hold does not come from the file. It comes from `SampleCustom.plist` in OCAT's own store (`mw:10137-10147`, `5475-5489`). A key that is not in there is not written.

### 2.3 The section editors

| Section | What it offers | Lines in `mw` |
|---|---|---|
| ACPI | Add, Delete, Patch tables, quirk boxes | `482-533`, save `1728-1767` |
| Booter | MmioWhitelist, Patch, Quirks | save `1769-1790` |
| DeviceProperties | Devices at the left, values at the right. Knows only Data, String, Number | `599-603`, `1792-1851` |
| Kernel | Add, Block, Force, Patch, Emulate, Quirks, Scheme | `1853-1910` |
| Misc | Boot, Debug, Security, Serial, BlessOverride, Entries, Tools | `1912-1963` |
| NVRAM | Add, Delete, LegacySchema. Also knows Boolean | `927-931`, `1965-2051` |
| PlatformInfo | Generic, DataHub, Memory, PlatformNVRAM, SMBIOS | `2053-2113` |
| UEFI | APFS, AppleInput, Audio, Drivers, Input, Output, ProtocolOverrides, Quirks, ReservedMemory, Unload | `2115-2171` |

### 2.4 Presets and quick fill

- **Quirks for a processor generation** (`Method:2086-2180`, text files in `Database/preset`). They only make the suggested names bold. They set nothing.
- **ACPI patches, device properties, NVRAM values** from `PreSet.plist` (`dlgPreset.cpp`), and kernel patches from a folder of plists (`dlgkernelpatch.cpp`).
- **Start arguments** from a fixed list without a word of explanation (`dlgmisc.cpp:9-68`). Only an exact double is refused, so `alcid=1` and `alcid=69` can stand side by side.
- **Processor to pretend** (`mw:9992-10039`), a hex and text converter (`mw:9455-9577`).
- **Clover:** takes over serial numbers from an old Clover file, or writes them into one, line by line and without a copy (`mw:10041-10101`, `Method:2297-2339`).

### 2.5 Adding files by dropping them (`mw:3863-3948`)

It works only if the right tab is open, and only the first file decides what kind it is.

| Kind | How the entry is made |
|---|---|
| ACPI | Path is the file name (`mw:2684-2717`) |
| Kext | BundlePath is the folder name. PlistPath is always `Contents/Info.plist` (`Method:2738-2740`). **ExecutablePath is the last file found in `Contents/MacOS`**, not the name in `Info.plist` (`mw:2806-2840`) |
| Plug-ins inside a kext | One level of `Contents/PlugIns`, in the order of the folder (`mw:2846-2935`) |
| Driver | Every yes/no column of the new row is set to yes. If the list has `LoadEarly`, that is a yes too (`mw:3195-3196`) |
| Tool | Name is the file name without `.efi` (`mw:2993-3032`) |

**Order:** `sortForKexts` (`mw:2937-2962`) moves Lilu to the top and VirtualSMC below it. It knows no other rule. It never reads `OSBundleLibraries`, and it sets no kernel range.

OCAT also watches the four folders. If a file disappears, its row disappears with all its settings. For drivers, tools and kexts it compares with "contains" (`filesystemwatcher.cpp:254-312`), so a kext that holds the name of another one in its path goes as well.

### 2.6 OpenCore and driver updates

| Question | Answer |
|---|---|
| Where is the store? | `~/.ocat/Database`, with `DEBUG/` below, and `~/.ocat/devDatabase` for test builds (`mw:44-148`) |
| OpenCore from where? | GitHub, `acidanthera/OpenCorePkg`: newest or a chosen version, RELEASE or DEBUG (`sync:812-918`). Test builds: dortania's build list (`sync:437-449`, `866-877`). Or a zip of one's own (`920-946`) |
| Drivers from where? | 51 addresses in `preset/KextUrl.txt`, plus those of the user. It asks GitHub for the newest release (`Method:759-848`) |
| Which file of a release? | The **last** one with RELEASE in its name, or with the kext's name and no "debug" (`Method:811-835`) |
| How are versions compared? | As text (`sync:133`), so 1.10.0 is "older" than 1.9.0. The boxes are ticked if the MD5 differs (`sync:698`) |
| Checked how? | Not at all. No hash, no signature |
| What is written? | Straight into the opened EFI: kexts, `OpenCore.efi`, `BOOTx64.efi`, drivers, tools, and `Resources` (`sync:104-170`). OpenCore files are all ticked from the start (`sync:751-753`) |

### 2.7 Old config, new OpenCore

The project praises that one click on Save brings a config to the newest form. This is how:

1. `smart_UpdateKeyField` (`mw:10137-10307`) reads `SampleCustom.plist` of the store.
2. `check_SampleFile` (`newkey:365-564`) compares the sample with the window, section by section. A field that is not in the sample is hidden. For a key that has no field, a new one is made.
3. Save skips hidden fields (`mw:8820`, `8866`, `8881`).

So the "upgrade" means: **keys that the sample does not have are dropped, and new keys come in as no, 0 or empty.** The sample's own value is never used (`newkey:631` passes only name and type). There are a few fixed exceptions, such as `BootProtect` = `None` (`newkey:341-347`). A renamed key loses its value. Nothing is reported. The switch for this feature does nothing: `if (!SmartKey) {}` is empty (`mw:10138-10139`).

The form comes from the store, not from the `OpenCore.efi` that is in the EFI. The two can differ.

### 2.8 `ocvalidate`

`oc_Validate` (`mw:9176-9266`) starts the program from the store after opening and after saving. **The result is "OK" if the answer has at most 4 lines** (`9206`). A program that is missing or can't start gives no lines at all, so that is "OK" too. The version in the EFI is not compared with the version of the program.

### 2.9 Mac model and serial numbers

- `macserial -m <model>` from OpenCore's tools. OCAT takes the third line of its answer (`mw:3747-3805`).
- UUID: a new random one. ROM: the last part of another random UUID, so it is not a network address (`mw:9119-9127`).
- A button opens Apple's page with the serial number inside the address (`mw:10130-10135`). It then stands in the history of the browser.

### 2.10 The EFI partition

| System | How | Rights |
|---|---|---|
| Windows | Starts `FindESP.exe -mount:*` and then an old file manager, `winfile.exe` (`mw:3967-3985`). This mounts **every** EFI partition, and nothing takes them away again | Administrator, for both programs |
| macOS | `diskutil mount` through AppleScript (`Method:1851-1880`) | Administrator |
| Linux | **Nothing.** The function is empty and the menu is grey (`mw:3983-3985`, `5455`) | |

### 2.11 Numbers made of bits

There are boxes for `ScanPolicy` (18 bits, `mw:4238-4291`), `ExposeSensitiveData` (4, `4198-4236`), `PickerAttributes` (8, `4373-4414`), `DisplayLevel` (19, `4318-4371`) and `Target` (7, `9002-9029`). One click adds up the known boxes again, so **a bit that has no box is lost**. `ScanPolicy` is read as a small signed number: from 2147483648 on it becomes 0 (`mw:4279`).

There is **no** helper for `csr-active-config`. A menu entry only adds the empty name.

If OpenCore 1.0.8 has more bits than OCAT shows: not checked. The manual inside both copies is still that of 0.8.8.

### 2.12 The rest

| Function | What is there |
|---|---|
| Search | Over names, values and tables (`mw:7005-7093`). Good, and it jumps to the place |
| Undo | For table rows only (`commands.cpp`) |
| Compare | None. The menu "Differences" opens a PDF |
| Backup | By hand. A zip in `Desktop/Backup EFI` (`Method:2027-2084`). It never says if it worked. There is **no restore** |
| Make an EFI | `Method:1331-1395`, from the store to `Desktop/EFI` |
| Ready configs | 41 in the original. A `return` in front of the window (`mw:9145-9155`) makes them unreachable. The fork opens it again, with 4 left |
| Themes | `PickerVariant` as text, and copying of `Resources`. No preview, no installing |
| Vault | macOS only (`dlgOCValidate.cpp:117-147`) |
| Password for the start menu | With OpenCore's `ocpasswordgen` (`mw:9031-9093`) |
| Update of OCAT | Section 3, D9 |

## 3. Defects

Each one was read in the code around it. The worst come first.

### 3.1 Data can be lost

- **D1. Unknown settings vanish on save.** Keys that are not in the sample are not written: in sections, in groups, and in table rows (`mw:1728-2171`, `Method:2486-2612`). This is not a rare case. `SampleCustom.plist` is the same file in both copies, and it lacks 11 keys that our list for 1.0.8 has: `ClearTaskSwitchBit`, `FixupAppleEfiImages`, `DisableIoMapperMapping`, `InstanceIdentifier`, `Unload`, `ConsoleFont`, `GopBurstMode`, `InitialMode`, `PciIo`, `ResizeUsePciRbIo`, `ShimRetainProtocol`. With the store as it ships, save drops all of them (for `Unload`: `mw:10278-10283`, `2166`). An update of the store brings the sample of the new version.
- **D2. Values of one file end up in the next.** `getEditValue` writes a field only if the new value is not empty (`mw:8786-8793`). Opening clears only three fields, the UUID and the two serials (`mw:260-262`), and the tables. A section that is missing is skipped, and its boxes stay as they were. So open A, open B, save B: B can hold texts and boxes of A.
- **D3. A binary property list is taken for a config.** The test accepts it (`Plist.cpp:718-729`). The reader can't read it and returns an empty map (`plistparser.cpp:18-24`). The window is then empty or shows the file from before, and Save writes that over the file.
- **D4. The file is deleted before the new one is there** (`mw:1703-1704`). A full drive or a power cut in between leaves no config. The one copy, `oldConfig.plist`, lies on the same drive, and the second save already overwrites it, so the state before the visit is gone.
- **D5. The sync writes into the EFI without a copy** (`sync:104-170`). `OpenCore.efi` is removed and then copied (`145-146`). `ok` holds only the result of the last file. Kexts are poured over the old ones, file by file (`mw:6148-6179`): what a new version no longer has stays inside.
- **D6. Make an EFI deletes `Desktop/EFI` without a question** (`Method:1342-1344`).
- **D7. Values that OCAT does not know are dropped or bent.** A yes/no, date or list in `DeviceProperties` (`mw:1808-1819`). A text that contains `*|*`, which OCAT uses as its own separator (`Method:1759-1818`). Hex with an odd number of digits loses the last one, and wrong digits become 0 (`mw:2188-2201`). A number that can't be read becomes 0 (`mw:8841-8843`).

### 3.2 Changes that nobody asked for

- **D8.** Opening alone writes `V1.2.3 | ` into the comment of every kext (`mw:426-444`). The next save keeps it.
- Spaces are taken out of the names of kexts and ACPI files, **on the drive**, during save (`mw:1734-1747`, `1859-1874`).
- A ROM that is longer than 12 digits is **replaced by a new random one** (`mw:2065`). Then iMessage may see another Mac.
- `DataHub`, `PlatformNVRAM` and `SMBIOS` are left out unless a box is set or `Automatic` is off (`mw:2079`, `2101`, `2108`). `Memory` is left out if it lists no modules (`2095`).
- `ShowPicker` and `KeySupport`: old forms are turned into fixed words, not into what they meant (`mw:825-826`, `1609`).

### 3.3 Trust

- **D9. Everything is loaded without a check, and then started or put into the EFI.** That is true for OpenCore, the drivers, the tools `ocvalidate` and `macserial`, and OCAT itself. OCAT loads its own update with `aria2c` or `wget`, writes a script and runs it (`autoupdatedialog.cpp:121-206`, `375-427`).
- **D10. Other people's servers in between.** `ghproxy.com`, `download.fastgit.org`, `gh.flyinbug.top`. The last one is the default for a Chinese system (`dlgpreference.cpp:38-45`). With no hash, that server decides what starts the PC.
- **D11. A wrong file can be chosen.** `AirportItlwm` has one file for each macOS, and the last one in the list wins. In the test build list, an unknown name loads **the first project of the list** (`sync:1034-1050`, `index = 0`).
- The GitHub token of the user is saved as plain text (`dlgpreference.cpp:52`, `90`).
- We found no download over plain `http`.

### 3.4 Wrong answers

- **D12.** "OK" without a check (2.8).
- **D13.** Text comparison of versions, for OpenCore, drivers and OCAT itself (`sync:133`, `mw:6030`).
- **D14.** A failed download, or one under 1000 bytes, never ends. The program spins in a loop until Stop is pressed (`Method:323-325`, `337-340`, `518-519`, `529-532`, `751-756`).
- **D15.** The tools of the store are deleted before the new package was looked at (`Method:570-575`). After a bad download `ocvalidate` is missing, and then D12 says "OK".

### 3.5 System

- Windows: two closed or old programs run as administrator (2.10). All EFI partitions of the PC stay open to every program with these rights.
- Windows: at every start OCAT writes itself into `HKEY_CLASSES_ROOT\.plist` (`mw:3657-3694`, `5450`), and under the name of another program, `QtiASL`.
- Windows: the option "Tab" writes the file a second time without saying UTF-8 (`Method:1726-1737`). With Qt 5 on Windows, letters that are not English then come out in the local code page, and the header still says UTF-8. Line ends are CRLF on Windows and LF elsewhere.
- Backup on Windows writes `bak.bat` into the program's own folder, and that needs rights there. On Linux it needs `zip`. Without it there is no backup, and no message.

## 4. What the fork changed

| Change | Worth knowing |
|---|---|
| No Chinese texts and no foreign servers. Everything comes from github.com | D10 is solved for new users |
| `oldConfig.plist` is made only if the opened file itself is saved (fork `mw:1676-1684`) | D4 stays |
| Rows can be moved with the mouse (fork `mw:3327`, `8732-8775`) | |
| Backup also for an EFI partition that was just mounted (fork `Method:2025-2026`) | Still no message and no restore |
| Mount window: a mistake with lower case in paths is repaired | |
| Newer OpenCore files, and a Windows `ocvalidate` of 1.0.5 | **`ocvalidate` for Linux and macOS is still 0.8.8** (same file as in the original). `SampleCustom.plist` did not change either. See D1 |
| 66 lines of driver addresses instead of 51 | 5 names are there twice with different authors: AirportItlwm, IntelBluetoothFirmware, itlwm, RealtekCardReaderFriend, VoodooInput. Both are loaded, the last one wins (`Method:291-327`) |
| Ready configs: 4 instead of 41, and the window opens again | Desktops only |

Not repaired: D1 to D9 and D11 to D15. The mount on Linux is still missing.

## 5. OCAT and Hackbook

"Useful" means: for a person without technical background.

| OCAT function | Do we have it? | Useful? | How Hackbook should do it |
|---|---|---|---|
| Open an EFI folder | No. `build` only knows its own folders (`BuildFolder`) | **Yes**, as "Check my startup files" | Read only. Explain in plain words. Section 6 |
| Read `config.plist` | Partly. `config::plist::read` sorts keys and refuses `real` and `date`. `OcConfig::read` needs every key of 1.0.8 and no other (`engine/config/src/schema.rs:677-681`). `build::config` reads only what its checks need | | A reader that keeps everything, O1 to O4 |
| Section editors | No | No | Expert view, last slice |
| Presets for quirks | Better: `config::generate` decides and gives a reason for each setting | No | Offer "Make new files for this PC" instead |
| Start arguments | `config` decides. `variants` are the named tries | Only as tries | Each argument gets a sentence. Unknown ones are named as unknown |
| Drop a file | No | Hardly | Expert view. Entry from `Info.plist` with `BundleMeta::read` |
| Order of kexts | Yes: `kexts/src/order.rs`, and the check in `build` (`KextOrder`) | Yes, unseen | Use the same order for foreign files |
| Update OpenCore and drivers | For our own stick only: new build, then `usb::Sticks::update` | **Yes** | One step for all parts that belong together, with a copy before |
| Old config to new form | No | **Yes**, unseen | A real table of changes, with a list of what changes. O11 to O13 |
| `ocvalidate` | Yes: `host/src/checker.rs`. Right version, by hash, 15 seconds, and "could not run" is never a pass. **Linux only** | Yes, unseen | Add Windows. Section 8 |
| Serial numbers | Yes: `smbios::identity` and `host::IdentityStore`. Made once, saved, used again. No other program | Yes | Take over an identity from the person's own EFI (planned in 03, line 703) |
| Look at Apple's page | A step in the guide | Yes | Never put the number into an address |
| Mount the EFI partition | No. `usb` hides every drive that is not a stick | **Yes, but risky** | Section 8 and slice 6 |
| Ready configs | No, on purpose | No, harmful | A config of another PC is no start. Never offer it |
| Bit helpers | No | No | Expert view. Unknown bits stay |
| `csr-active-config` | Fixed to 0, and a check for it (CK-13) | No | Only explain in the check-up: "macOS protection is partly off" |
| Themes | One: BsxM1, chosen by the owner, downloaded from its author and never shipped. The editor offers OpenCanopy with it | Nice to have | More themes later |
| Search | No | No | Expert view |
| Compare | No, and OCAT has none | **Yes** | "What will change", before every write |
| Backup | For a stick: `EFI.old`, and kept as `EFI.backup-` if the person had changed it (`usb/src/update.rs:21-24`) | **Yes** | Always, by itself, and with a button to go back. O6 to O8 |
| Update of the app | No | Yes | Not part of this document. Needs signing keys first |
| Clover import | No | Hardly | Leave out |
| Kernel patches, emulated processor, vault | `config` does what is needed | No | Leave out. Vault files in an EFI are found and respected, O20 |

## 6. The "existing EFI" part

### 6.1 What the person sees

A second way on the first page: **"I already have startup files"**.

1. **Choose.** "On this USB stick", "In a folder", and later "On this computer's drive".
2. **Look.** Hackbook reads, and changes nothing. Then one page: which OpenCore, for which Mac model, how many drivers, and one sentence on top: "These files look complete", "3 things need attention", or "This is not an OpenCore folder".
3. **Explain.** Each finding has a title, one or two sentences, and a mark: *stops the start*, *can cause trouble*, *good to know*.
4. **Repair.** The person ticks what to do. The page "What will change" lists every change in words. Details show the names of the settings.
5. **Do it.** Copy first, then write, then read back, then check again.
6. **Go back.** "Undo the last change" stays there. It works after a restart, and on another PC with Hackbook if the person has saved the copy.

What it finds, with examples of the words:

| Finding | Words | What we offer |
|---|---|---|
| A file named in the config is missing | "The driver Lilu is listed, but its file is not there." | Get it, if the catalogue has it. Otherwise switch the entry off, after a question |
| A file is there, but not listed | "WhateverGreen is in the folder, but it is not used." | Nothing by itself |
| Letters differ (`lilu.kext`, `Lilu.kext`) | "The name is written in two ways." | Correct the entry |
| A driver comes before one that it needs | "Two drivers are in the wrong order." | Sort |
| OpenCore, `OpenRuntime.efi` and the config are not from one version | "Parts of OpenCore are from different versions." | Update all of them together |
| A setting is missing or not known in this version | "4 settings are missing for this version." | Add them, O12 |
| Sample serial number | "These files use an example serial number." | Make one, after a question |
| Protection is lowered | "macOS protection is partly off. Some graphics cards need this." | Nothing by itself |
| Not in our list | "Hackbook does not know this file. That does not mean that it is bad." | Nothing |

### 6.2 Three kinds of rules. Do not mix them

Our checks in `config/src/check.rs` were written for files that we make. They would call many good EFIs wrong. For example they want `ScanPolicy` 0, `Vault` Optional and `csr-active-config` 0 (CK-08, CK-13). So every rule needs a kind:

| Kind | Example | For foreign files |
|---|---|---|
| **Form**: OpenCore can't work with it | wrong type, missing file, wrong length of a patch, order against `OSBundleLibraries` | error |
| **Fit**: right or wrong only for a certain PC | AMD patches, `SetupVirtualMap`, graphics id | only if the files are for this PC and the person says so. Then a hint, never an error |
| **House rule**: our own taste | `ScanPolicy` 0, no `LoadEarly`, text menu | not shown, or "good to know" |

### 6.3 Where I disagree

- **With the wish for "a better OCAT inside".** An editor for all settings does not help our people, and it gives them every way to break a working PC. The check-up helps them. The expert view should come last and be built on the same safe writing. If there is only time for half of it, leave out the expert view.
- **With "open the EFI partition" as part of the first version.** Reading it is useful soon. Writing to it is another matter: 07, section 12.3 says "not planned", and asks for its own safety review. A mistake there also takes away Windows or Linux. So: stick and folder first, partition only to read, and writing after a decision of the owner. This decision is also needed for 00, B10, because today the stick has to stay in the PC.
- **With repairing at any price.** If the files are for this PC and much is wrong, new files from `prepare` are safer than twenty repairs. We should say so, and take over the serial numbers and the person's own drivers.
- **With "update everything" as a habit.** A PC that runs does not need every new driver. We should say what an update is good for, and not show a red mark for age alone.
- **With a promise of support for every OpenCore version.** We know the form of one version, 1.0.8. For another one we can say what is there, but not "correct".

## 7. Rules for our implementation

**Reading and writing the config**

- **O1.** What is not changed stays the same, byte for byte. Save without a change writes nothing.
- **O2.** Unknown keys, sections, types and comments stay. They are shown as "not known", and never removed because we don't know them.
- **O3.** Order of keys, line ends, indents and the way a number was written stay as they were. Our own new files are always UTF-8 with LF, on every system.
- **O4.** The type of a value never changes by itself. A value that can't be read is shown as such, and is never 0 or empty.
- **O5.** No state between two files. Each open file is its own object. Binary property lists, damaged files, keys that are there twice, and files that are no OpenCore config are refused for changes, with a clear reason.

**Copies and going back**

- **O6.** No write without a copy that was read back and compared. If the copy fails, nothing is written.
- **O7.** Copies are on the computer, not on the EFI partition or the stick. The first one of an EFI is never removed by itself. They hold serial numbers, so they are in a private folder and in no report.
- **O8.** Going back is tested like writing: it also makes a copy first, and reads back.

**Writing**

- **O9.** New files go beside the old ones, are read back, and then change places by renaming. After a power cut at any point, the old or the new state can be brought back. On FAT a rename does not always survive a power cut, so the marker from `usb/src/marker.rs` is needed here too.
- **O10.** On a partition that others use, only `EFI/OC` is ever changed, and `EFI/BOOT/BOOTx64.efi` only if its hash says that it is OpenCore's. **Never rename or replace the whole folder `EFI` there.** Windows lives in `EFI/Microsoft`. `usb::Sticks::update` renames all of `EFI`. That is right for our stick and wrong here.
- **O11.** `OpenCore.efi`, `BOOTx64.efi`, the drivers that belong to OpenCore, the form of the config and the check program are one unit. Either all of them are changed, or none.
- **O12.** A new key gets the value of OpenCore's own sample, or ours with a reason. Never just "no" or 0.
- **O13.** Every key that is renamed, moved or gone is in the list "What will change", with its old value unless it is private.
- **O14.** A kext is replaced as a whole folder, never mixed with the old one.
- **O15.** Free space is checked before the first byte. EFI partitions of 100 MB are common, and they already hold other systems.

**Trust**

- **O16.** New files come only from our catalogue, with size and SHA-256. No "newest", no other server, no choice by a part of the name.
- **O17.** A version is known by the hash of the file, or by `CFBundleVersion` for a kext. Versions are compared as numbers. "Not known" is an answer.
- **O18.** `ocvalidate` counts only if it is the one for the OpenCore in these files. Missing, too old or not started is "not checked". It is never "OK".
- **O19.** Nothing inside a foreign EFI is ever started. Its texts, such as comments and names, are only shown, with everything special taken out.
- **O20.** If the EFI has a vault (`vault.plist`, `vault.sig`), Hackbook reads it but changes nothing, because every change would stop the start.

**The person and the computer**

- **O21.** Looking never writes, not even a time stamp. A stick is mounted for reading only.
- **O22.** Writing to the EFI that this computer starts from needs its own yes, with nothing else asked in it, and only after a stick that can start the PC exists. No automatic repairs there.
- **O23.** Only the partition that the person chose is mounted. It is taken away again at the end, also after an error. If somebody else had mounted it, it stays as it was.
- **O24.** Administrator rights go to a small helper with fixed commands. It takes no path from outside. The window never has these rights. No scripts, no command line, no foreign program.
- **O25.** Serial numbers, UUID and ROM are never changed by themselves, and are never in logs, addresses, reports or error texts.
- **O26.** Never delete or replace a folder that the person has. New results get a new name.
- **O27.** Number fields made of bits keep every bit that we don't know.
- **O28.** Finding nothing wrong means "The files are complete". It never means "This PC will start".

## 8. Windows and Linux

Points without a source are general knowledge and were **not tried**. "Seen" means that we looked at this Linux computer.

| Part | Windows | Linux |
|---|---|---|
| Find the EFI partition | GPT type `C12A7328-F81F-11D2-BA4B-00A0C93EC93B`, with `IOCTL_DISK_GET_DRIVE_LAYOUT_EX`. `detect` already asks for the drives | UDisks2 gives the type of each partition. No rights needed |
| Which one starts this PC | `HKLM\SYSTEM\Setup`, `SystemPartition`. `detect` reads this already (`detect/WINDOWS.md`) | `BootCurrent` and `Boot####` in `/sys/firmware/efi/efivars`, or what is mounted at `/boot/efi` |
| Read it | Needs administrator rights. `mountvol X: /S` gives a letter, and then every program with these rights sees it. Better: the helper opens the volume by its name `\\?\Volume{...}\`, without a letter. To be tried first | If the system has mounted it, some systems let everybody read it (seen: `fmask=0022`), others only root. Otherwise `Filesystem.Mount`. For a drive in the computer it asks for the administrator's password (seen in the UDisks2 policy: `filesystem-mount-system` is `auth_admin_keep`) |
| Write to it | The same helper | Mounted by UDisks2 for this user: like a normal folder. Already mounted at `/boot/efi`: a helper with `pkexec`, as for the tables |
| A stick | Normal rights for reading and writing files. Only erasing needs the helper (07, 7.4) | UDisks2 without a password (07, 7.5) |
| Asking for rights | `runas` for a signed helper, talk through a named pipe (07, W1 and W2) | `pkexec` with a fixed program and a policy file, as in `host/polkit` |
| Change places | `MoveFileEx`. A virus scanner can hold a file for a moment, so try again, as `build` does (`store.rs:765`) | `rename`, then `syncfs` |
| Read back from the drive | `FILE_FLAG_NO_BUFFERING` (07, V4) | Unmount, mount for reading, read |
| BitLocker | A change of the start files can make Windows ask for the recovery key at the next start. The person must hear this **before** the change | No counterpart in common use |
| Paths | `\`, 260 characters, forbidden names such as `CON`. `RelPath` and `build/src/place.rs` know these | `/`. Upper and lower case differ, but not on FAT |
| Line ends | Write bytes, never "text". Then there is no CRLF | The same |
| Other people's config | May have CRLF or a BOM. Both stay (O3) | The same |
| `ocvalidate` | `ocvalidate.exe` from the same archive. It is a 32-bit program in both OCAT copies. Hide its console window | `ocvalidate.linux` |

### 8.1 What our code still lacks for Windows

Searched for `target_os`, `cfg(windows)`, `cfg(unix)`, `NotYetHere` and "not yet" in `app/`. Paths are below `app/`.

**The worst one: a build can't end on Windows, but the app says that it can.** `can_build()` only asks for the folders, and Windows has them (`src-tauri/src/real.rs:174-176`). So the first page says "You can check your PC and make the files now" (`core/src/pc.rs:145`). But the check program is Linux only (`host/src/checker.rs:46-50` and `59-61`). Then `opencore_version()` is `None`, and every build stops with `NoValidator` (`engine/build/src/store.rs:328-329`). That is right for safety, but the person learns it only after the questions and the download of OpenCore. Until W1 is done, `can_build()` has to say no on Windows.

| # | Missing | Where |
|---|---|---|
| W1 | Start `ocvalidate` on Windows | `host/src/checker.rs:37-50`, `58-61` |
| W2 | `ocvalidate.exe` is not in the catalogue | `engine/fetch/catalogue/sources.json:67`, `catalogue.json:86` |
| W3 | Finding, erasing and writing sticks: `NotYetHere` | `engine/usb/src/lib.rs:67-71`, `engine/usb/src/drive.rs:346-359`, `core/src/pc.rs:137` |
| W4 | `usb` can't tell if a folder still belongs to the stick (`device_of` is `None`) | `engine/usb/src/drive.rs:321-325` |
| W5 | The clock for sticks does not notice sleep | `engine/usb/src/sticks.rs:56-63` |
| W6 | The USB port check reads only `/sys`. On Windows it finds nothing, and the page does not appear | `engine/ports/src/read.rs:113-114` |
| W7 | "Is this program running as administrator?" always says no | `host/src/helper.rs:41-48` |
| W8 | "Can others change this program?" says yes to safety without looking. Fine while there is no helper. Wrong as soon as there is one | `host/src/admin.rs:95-98`, `147-151` |
| W9 | Hard links in the cache can't be seen, and "is it the same file" compares only the length | `engine/fetch/src/cache.rs:294-296`, `300-307` |
| W10 | Links are not refused while opening a file | `engine/build/src/host.rs:70-79` |
| W11 | "Is this folder private?" is unknown | `engine/build/src/host.rs:214-220` |
| W12 | The Windows part of `build` was never compiled. The type check covers only `detect` and `host` | `engine/build/src/host.rs:262-263`, `engine/README.md:90` |
| W13 | No installer and no signature. The helper needs both | `src-tauri/tauri.conf.json:30` |
| W14 | The page is loaded again after a fault of the window only on Linux | `src-tauri/src/redraw.rs:65` |
| W15 | Reading the PC and its tables was written, but never ran on Windows | `engine/detect/WINDOWS.md` |

Not a gap: `src-tauri/src/frame.rs:10-18`. Windows draws the shadow itself.

## 9. Proposed crates and order of work

### 9.1 Crates

```
types <- plist                      new, pure: a property list that keeps everything
plist, config, kexts, fetch, build <- efi     new, pure: what is in an EFI, findings, changes
efi, build <- host                  copies, helper, EFI partition, ocvalidate
usb                                 gets a second job: change EFI/OC on a stick that we did not make
```

We have three readers today: `config/src/plist.rs`, `kexts/src/plist.rs` and the crate `plist` in `build`. None of them keeps everything, and they don't have to. `build` should keep its own as a second opinion. The name `hackbook-plist` is free.

The main idea of the new reader: it keeps the **bytes** of the file and a tree of places in it. A change replaces only the bytes of that one value. So O1 to O3 need no extra work.

```rust
// engine/plist
pub struct Document { /* bytes, tree of places, line end, indent */ }
impl Document {
    pub fn read(bytes: Vec<u8>) -> Result<Document, PlistError>;      // no text of the file in errors
    pub fn get(&self, path: &KeyPath) -> Option<Node<'_>>;            // type, raw text, comment before it
    pub fn apply(&mut self, change: &Change) -> Result<(), ChangeError>; // Set, Insert, Remove, Move, Rename
    pub fn bytes(&self) -> &[u8];
}

// engine/efi. Pure: the caller brings the files
pub trait EfiFiles { fn list(&self) -> Result<Vec<FileInfo>, ReadError>; fn read(&self, path: &RelPath, max: u64) -> Result<Vec<u8>, ReadError>; }
pub fn inspect(files: &dyn EfiFiles, known: &KnownFiles, stop: &dyn Fn() -> bool) -> Result<Efi, ReadError>;
pub fn findings(efi: &Efi, pc: Option<&HardwareProfile>) -> Vec<Finding>;   // kind, severity, message, repairs
pub fn plan(efi: &Efi, wanted: &[RepairId]) -> Result<ChangePlan, PlanError>; // files and settings, before and after
pub fn apply(efi: &Efi, plan: &ChangePlan, parts: &dyn PartSource) -> Result<NewEfi, PlanError>; // in memory

// host
pub struct CopyStore;   // keep(&Efi) -> CopyId, list, restore. Private folder, read back
pub trait EfiPlace;     // folder, stick, later the partition: read, exchange(NewEfi, &CopyId), repair
```

`KnownFiles` is a new list from `tools/catalogue`: the hashes of `OpenCore.efi`, `BOOTx64.efi` and OpenCore's drivers for each release of the last years. It holds no address, so nothing old can be loaded by mistake. We need it because the version is not readable in the file: a search for text in both copies of `OpenCore.efi` found only `UNK-000-0000-00-00`. If OpenCore stores it there in another way: not checked.

`FormChanges` is a second new list: which keys are new, gone, renamed or have another type from release to release. The tool makes a draft from the `Docs/Sample.plist` of each release. A person writes the renames, because no comparison can find them. The free parts (`FREE_PARTS` in `schema.rs`) are never touched.

Our schema has no `DataHub`, `Memory`, `PlatformNVRAM` and `SMBIOS` (`schema.rs:515-524`). We never write them, but foreign files have them. The new list needs them.

### 9.2 Slices

State on 2026-12-23:

- **Slice 0:** `can_build()` says no on Windows, because `hackbook_host::CAN_CHECK` is false there. So the first page offers only the check. W1, W2 and W12 are open.
- **Slice 1:** the reader `engine/plist` is there, with O1 to O5 as tests. It already has the changes that slice 4 needs. It was compared with Python's `plistlib` on 140 real property lists: all 44,678 values were the same, and each file was the same byte for byte after an addition was taken back. Nothing in the app uses it yet. `engine/efi` and the pages are open.

| # | What the person gets | What the tests prove |
|---|---|---|
| **0** | A build that ends on Windows (W1, W2, W12). First step today: `can_build()` says no there | Runs on a real Windows in CI. A missing or changed program is "could not run", as on Linux |
| **1** | "Check my startup files" for a folder or a stick, read only. It names OpenCore, model and drivers | Every sample file comes out the same, byte for byte: CRLF, BOM, comments, `real`, `date`, strange keys. Random damaged files give an error and never a crash. Two files opened in turn share nothing. The folder has the same hash and times after reading |
| **2** | Findings in plain words, and `ocvalidate` if the version fits | Each finding has one made-up EFI that has it and one that does not. EFIs made by our own `prepare` have no finding. EFIs that we put together by hand, the way the common guides say, give no false "stops the start". A missing check program is "not checked". No serial number in any output, by search |
| **3** | "Save a copy" and "Go back" | Every step fails once, as in the tests of `build`. After each one the EFI is the old or the new one, never a mixture. A damaged copy is refused |
| **4** | Repairs without downloads: missing entries, order, upper and lower case, switched off entries. Stick and folder only | The list "What will change" is exactly the difference between before and after, for random repairs. Unknown keys survive every repair. A power cut between any two writes can be repaired |
| **5** | "Update OpenCore and drivers" as one step. Foreign drivers stay as they are and are named | Configs of several older releases go to 1.0.8, pass `ocvalidate` 1.0.8, and every lost key is in the list. 1.10.0 is newer than 1.9.0. No kext holds a file of the old version. If one file is missing, nothing changes |
| **6a** | The EFI partition of this computer, read only | Linux: made-up UDisks2, then a loop device. Windows: a virtual drive. Only the chosen partition is mounted, and it is unmounted after every kind of error |
| **6b** | Moving the finished start files to the computer's drive, and updating them there. **Only after a yes of the owner** | `EFI/Microsoft`, `EFI/ubuntu` and all others have the same hash before and after, also with 60 power cuts at different points. A full partition stops before the first byte. Then tests on real PCs, with BitLocker on and off |
| **7** | Expert view: the whole config as a tree with search, types, a sentence for each known setting, boxes for bits, and the same list of changes before saving | A change of one value changes only its bytes. Bits that we don't know survive. Nothing is saved with a form error without a clear yes |

Slices 1 to 3 are useful alone. Slice 1 also helps us: people who ask for help can send a report without serial numbers.

The design comes first: the new pages go into the approved design file before the code.

### 9.3 Open questions for the owner

1. May Hackbook ever write to the drive in the computer (6b)? 07, 12.3 says no today. Without it, the stick has to stay in the PC (00, B10).
2. Do we want the expert view at all, and under which name?
3. May we keep hashes of older OpenCore releases, and how far back? Two years looks enough.
4. Which real EFI folders may we use as test files? They have to be made up or cleaned of serial numbers. Folders from the internet have no licence and must not go into our tree.

## 10. Licences

An engineering summary, not legal advice. Hackbook needs none of these files. **Nothing from the two clones goes into our tree.**

| Thing in the clone | Licence we found | Consequence |
|---|---|---|
| OCAT's own code | MIT, 2020 to 2022 ic005k (`LICENSE`) | Copying would be allowed with the notice. We don't copy it. We only learn |
| `boost/` | Boost Software License 1.0 (`boost/license.txt`) | Not needed |
| `pugixml` | MIT, in the file itself | Not needed |
| `Plist.cpp` (PlistCpp) | MIT style text in the file | Not needed |
| `plistparser.cpp`, `BalloonTip.cpp`, `tooltip.cpp`, `base64.hpp` | No notice in the file | Origin not checked. Do not copy |
| `ExtBin/aria2c.exe`, `Database/mac/aria2c` | GPL 2 by its project. No text beside it | Must not be copied |
| `ExtBin/zip.exe`, `unzip.exe` | Info-ZIP | Not needed: we unpack ourselves |
| `ExtBin/libssl`, `libcrypto` 1.1 | OpenSSL. This line gets no more repairs from its project | Never use |
| `ExtBin/msvcr100.dll` | Microsoft, its own terms | Must not be copied |
| `Database/win/FindESP.exe` | Closed program, no licence there | Must not be copied or started |
| `Database/win/Winfile.exe` | Microsoft's old File Manager. MIT by its project, no text beside it | Not needed |
| `ocvalidate`, `macserial`, `ocpasswordgen`, `OpenCore.efi` | OpenCorePkg, BSD 3-Clause. No text beside them | We take `ocvalidate` from the official archive, by hash. We make serial numbers ourselves |
| Kexts in `Database/EFI` | Mixed: BSD, GPL 2, GPL 3, Apple's own (07, 5.3) | Only from the authors, through our catalogue |
| `HfsPlus.efi` and similar | Apple's closed driver | Never bundle (07, L3) |
| `Resources`, pictures of the start menu | From OcBinaryData, no licence file (07, 5.3) | Do not copy |
| Ready SSDTs, `BaseConfigs`, `PreSet.plist`, quirk lists, `toolTip.txt` | No licence beside them. Some name other authors | **Do not copy, also not as a table.** Our rules come from our own specs and their sources |
| Icons and pictures | No licence beside them | Do not copy |

The texts of OpenCore's manual have their own licence. Write our sentences about settings ourselves.

## 11. Not checked

- Nothing of OCAT was started. The behaviour of D2 and D3 on the screen follows from the code only.
- If `mountvol` can be avoided on Windows, and what BitLocker does.
- What OpenCore itself does with a key that is there twice.
- How many bits `PickerAttributes` and `ScanPolicy` have in 1.0.8.
- The exact version of `OpenCore.efi` in the two stores.
