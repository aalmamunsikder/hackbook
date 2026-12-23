# What a real build still needs

`hackbook-prepare` runs from a checked PC to a finished EFI folder. Today it has done that only with made-up PCs, tables and downloads, in the tests. **No folder from it has ever started a PC.**

## Downloads

- **A signed and complete catalogue.** The one in the app is not signed, and no person has reviewed it. See `fetch/CATALOGUE.md`. A driver that is not in it stops the plan only if macOS needs it to start. Any other one is left out, and a notice (`kexts.without.*`) says which part will not work. That is also so for a network driver: a USB network adapter helps, and the notices say to get one before installing.
- A damaged list of withdrawn files is never forgotten: `CatalogueStore::revoked_incomplete` says so at every start. The app has to show it.
- The catalogue has to use these names: the component `opencore` with the outputs `BOOTx64.efi`, `OpenCore.efi`, `OpenRuntime.efi`, `ResetNvramEntry.efi` and `ocvalidate`; other drivers under their file name, for example `HfsPlus.efi`, each in exactly one download; kexts as in `kexts/data/kexts.json`; pictures for the menu below `Resources/`.
- **The roles of the AMD patches.** The list in `config/data/amd_patches.json` was filled from the comments in the pinned file. It counts only for that file, and nobody has tried it on a PC. The tests here bring a made-up list.
- **A complete list of devices for each kext.** The catalogue has only `pciMatches`. Devices that a kext takes by name or by class are not in it, so the planner can think that a driver does not fit.
- `START HERE.html` and the licence texts. The app brings them.

## Before the choice of a macOS

- `rehearse` goes through the same steps as `plan`, once for each possible macOS, and says why Hackbook can't build it today. It has no tables, so a PC can still be refused later because of them. The tests compare it with the real plan for 31 made-up PCs.
- It uses made-up serial numbers and a stand-in for the AMD patches. Both end inside the function.
- A PC that starts in the old way (Legacy) is refused by `hackbook-config`. The rehearsal says so for each macOS that would work otherwise.

## Permissions

- **The ACPI tables.** On Linux only an administrator can read `/sys/firmware/acpi/tables`. This crate asks for nothing. The app needs a small helper that copies the tables (never `MSDM` and `SLIC`) and implements `AcpiTables`, or the user picks a folder with a copy: `TableFolder`. Other files in that folder are skipped, but a whole table counts under any name. A damaged main table stops with its name, and is never left out in silence. Somebody has to compare that copy with the scanned PC first, for `same_pc`.
- A way to read the tables on Windows, if the app comes to Windows.
- Permission to pass on or link some downloads (00, B14).

## Tools

- **`ocvalidate`.** It is part of the OpenCore download. The app gets the unpacked download in `Workshop::validator`, has to compare the hash of the program, start it, and hand on only the number of errors, because its text can contain serial numbers.
- The random source of the system, for `MacIdentity::create`, and a safe place to keep the identity.
- Somebody has to compare our tables with `iasl` and our settings with the real `ocvalidate`.

## Hardware

- **The support list offers nothing**, because nobody has installed macOS with our files yet. A row may change only after a complete installation on a real PC of that kind has been recorded.
- **An untested build needs a clear yes.** For a row with `Offer::NotYet` the plan can be shown, but `build` answers `prepare.notOffered`, until the app sets `PlanInput::untested_accepted`. The app may do that only after a question of its own that says that nobody has tested this, and a yes to exactly that question. The yes never changes the offer. It goes into `BuildPlan`, and `BuildInfo::untested` and the notice `build.untested` say so in every finished folder. `Offer::Never` stays refused, with or without a yes. The message has the reason of the support list, or `prepare.neverOffered` if there are no words for it.
- First candidates are the three kinds of PC in the tests: an Intel desktop with a Radeon, a Ryzen desktop, and an Ice Lake laptop.

## Not done here

- Getting Apple's installer and writing the stick. This crate ends with the folder.
- The words for the reasons of single decisions (`acpi.reason.*`, `kexts.why.*` and the reasons in `config`). All notices in `Summary::notices` have words, and a test reads the keys from the source of those crates.
- `next_step` gives the advice of a message without "choose another macOS" if Hackbook can make none for this PC. The app has to ask it, because a message alone doesn't know that.
- `try_words` gives the name of a change and what the person sees as separate texts. Show the symptom only for a change that is not in the files.
- If another program holds the finished folder, `Stopped::kept` has it. The app should offer `finish_kept`, or call `KeptBuild::discard`. A folder that was only dropped is removed at the start of the next build.
