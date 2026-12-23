# Mac model and identity

**What it is for.** macOS starts only on a computer that calls itself a Mac. `choose_model` picks the model name that fits the PC and the chosen macOS. `identity` makes the four values that go with it: serial number, board serial, UUID and ROM. Nothing here was tested on real hardware.

**It must not be a real Mac's.** A number that belongs to somebody can harm that person's Mac and account. So:

- Never copy an identity from a Mac, a forum, a guide or another EFI, and never make lists of serials.
- We skip the first eight copies of each production line, because real Macs mostly have those. Numbers that were published are refused too. They are stored as hashes only.
- This makes a clash unlikely, not impossible. Some published samples use late copies as well. Only Apple can tell, so the user checks the serial on Apple's page before signing in. The app never asks Apple itself.
- Make an identity once for each PC and model, save it, and use it again. The store must be private to the user. `Debug` hides the values, and the type cannot be serialized on purpose.
- The random bytes come from the operating system. If that fails, stop.

**Where the rules come from.** The number formats and `src/identity/table.rs` come from OpenCorePkg (BSD 3-Clause, `LICENSE-OpenCorePkg.txt`). They were reverse engineered, and Apple never confirmed them. `tools/make_identity_table.py` makes the table again.

These rules are taken only from OpCore Simplify and carry `ReferenceOnly`:

| Rule | What it says |
|---|---|
| 3.2, name test | A board whose name starts with "NUC" is a mini PC |
| D2 | iMac Pro or Mac Pro for processors without graphics (F models) and for 11th generation and newer. For high-end platforms Dortania says so too |
| D5, L16 | Models for PCs and laptops that use the graphics of an AMD processor |
| M8 | Laptop models for Ice Lake mini PCs |

Our own guesses carry `Uncertain`: a desktop with a laptop processor is a mini PC, old NVIDIA cards suit the 2013 Mac Pro, every ladder step outside the releases that its source covers, and all of macOS 26.

**PCs without a Mac model.** This is the whole list. `choose_model` gives each its own error, and `SmbiosError::no_model()` gives the message key. A report must not call such a release possible, so `hackbook_compat::assess_with_models` asks `choose_model` before the user chooses, and tries the other graphics devices first. `src/texts.rs` has the wording. If only the shape of the PC is missing and no shape has a model, the answer is the reason for a desktop and not a question. The test `every_pc_gets_a_model_or_a_listed_reason` checks a grid of made-up PCs against the real tables and against this list.

| Message key | Error | Which PCs | What helps |
|---|---|---|---|
| `smbios.noModel.firstGeneration` | `GenerationUnsupported` | First generation Core and older (Core 2, i7-920, i5-540M), with any graphics. Their Macs have an older number format (03, section 8) | Nothing yet |
| `smbios.noModel.newGraphics` | `BuiltInGraphicsTooNew` | 11th generation Core and newer on their own graphics (i5-12400, N100), if a card may fit. No Mac has such graphics | A supported card |
| `smbios.noModel.graphicsCannotChange` | `GraphicsCannotChange` | The same graphics, or graphics in the chipset, in a laptop, an all-in-one PC or any other PC with a built-in screen (i7-1165G7) | Nothing |
| `smbios.noModel.smallProcessor` | `AtomUnsupported` | Atom, and Celeron and Pentium of the same kind, on their own graphics. No Mac had one | Nothing |
| `smbios.noModel.iceLakeDesktop` | `IceLakeDesktop` | All-in-one PCs and desktops with an Ice Lake laptop processor on its own graphics. Only laptops from Apple had one, and we use those for mini PCs only | Nothing yet |
| `smbios.noModel.chipsetGraphics` | `ChipsetGraphics` | Graphics in the chipset, from NVIDIA or an unknown maker | A supported card |
| `smbios.noModel.laptopScreenOnCard` | `LaptopScreenOnCard` | Laptops whose screen hangs on the separate graphics chip (00, B05) | A BIOS setting on some laptops |
| `smbios.noModel.laptopOnlyOnCard` | `LaptopOnlyOnCard` | The same with a processor whose own graphics have no Mac either: 11th generation Core and newer, Ryzen 6000 and newer | Nothing yet |
| `smbios.noModel.macosTooNew` | `NoNativeModel` | 2nd to 5th generation Core on their own graphics, after the last macOS of their Macs. Desktops: 10.13 (2nd), 11 (3rd), 13 (4th, 5th). Mini PCs: 10.13, then 12, then 13. Laptops: 10.13, then 12, then 13 | An older macOS |
| `smbios.noModel.macosTooOld` | `ReleaseTooOld` | Ice Lake on its own graphics, and laptops with AMD graphics, before 10.15 | A newer macOS |
| `smbios.noModel.screenOnIntelGraphics` | `PictureFromIntelGraphics` | Desktops with a card, where the Intel graphics show the picture although only an iMac Pro or Mac Pro is left: 2nd to 5th generation Core with a newer macOS, and Atom, Ice Lake or newer with any | Connect the screen to the card |
| `smbios.noModel.partsDoNotFit` | `NoRule` | Parts that are never together, such as Intel graphics in an AMD PC. The scan or the report is wrong | Scan again |

If the reason for an old release is one of these, but the user's own card works in a newer release, `hackbook-compat` shows its own key `compat.release.cardNeedsNewer` instead.

**Missing facts.** The shape of the PC and the number of cores are questions that the user can answer, so they keep a release open, but only if one of the answers leads to a model. Nobody can answer how old a processor is that we can't place. `no_model()` then gives `smbios.missing.processor`, so the release does not look possible, and `hackbook-compat` keeps the PC open with `compat.cpuNotInList` instead of a no.

**Would a new card help?** Before the report tells anybody to buy a card, `hackbook-compat` asks with a plan whose display is a made-up Radeon RX 6600 (`Gpu::made_up_card` in the shared types). `choose_model` never returns a model for it, only the reason why there would be none.

Other errors are no verdict about the PC: a pinned version or an own model that does not fit, a plan of another PC, or damaged tables.

The test `what_a_report_calls_possible_really_has_a_mac` in `tests/with_compat.rs` checks both crates together. Only that test may use `hackbook-compat`.
