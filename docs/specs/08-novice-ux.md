# 08 - The beginner's experience

Status: draft for implementation. Sources read on 22 December 2026. British English.

Labels on rules:

- **VERIFIED (source)**: confirmed in a primary source listed in section 9.
- **REFERENCE-ONLY**: seen only in OpCore Simplify.
- **UNCERTAIN**: inferred, or sources disagree. Must be tested before release.
- **DESIGN**: our own product decision, not a claim about hardware.

`{app}` is the product name. The demo uses "Pome". Text in quotation marks is final copy. Text in braces is filled in by the app.

## 1. Purpose

Take a person who has never opened a BIOS from "what is this?" to "macOS is installed", or tell them early and kindly that their PC cannot do it.

This spec owns the journey, screens, wording, glossary, dead ends, waiting states, BIOS checklist, the guide used while the PC is restarting, the USB port check, the help finder, the post-install checklist, and the rules for illustration, motion and accessibility. The other specs own the technical decisions. This spec only decides how to show them.

### 1.1 Six principles

1. **Look before asking.** Checking the PC comes first, changes nothing, and needs no agreement.
2. **One screen, one question, one main action.** Everything else is secondary or behind "Details".
3. **We choose, you confirm.** Ask only when the app cannot know the answer. Always offer "I don't know" where that is a fair answer.
4. **Never trap the user.** Before any step that can stop Windows from starting or erase a drive, make sure they have a way back.
5. **Never scold.** The problem is the hardware, the firmware or our app, never the person.
6. **Say the true thing early.** Licence, risk, no guarantee, and "Tahoe is the end of the line" are said before the user has spent an evening on it.

### 1.2 What we learned from the reference and its users

The reference is a numbered text menu. Selecting a hardware report runs compatibility, macOS version, device selection, Mac model, ACPI tables, kexts and Wi-Fi questions in one go. The user then chooses "Build". Afterwards it prints BIOS changes and manual USB mapping steps that need two more tools, opens a folder, and stops. Making the USB stick and installing macOS are left to external links.

Evidence from its public issue tracker (654 issues on 22 December 2026; 64 open, 590 closed). The numbers below are search hits, so they show themes, not exact counts.

| Pain point | Evidence | Our answer |
|---|---|---|
| "Why is my GPU not supported?" is the most common dead end. 82 issues match "unsupported GPU" | #470, #300, #346, #341, #608 | Dead-end screens that explain, offer what would work, and never blame (5.2) |
| VMD message appears but the BIOS has no such setting | #604, #737, #135 | A "I can't find this setting" path (3.7) |
| The installer needs internet, and the user finds out inside macOS | #532, #425, #410 | Internet is planned before anything is downloaded (S09) |
| The stick starts but no macOS entry is visible. One maintainer answer is "press Space" | #345, #666 | We show the entry, name it clearly, and picture the menu (G4) |
| The boot stops at a line of white text and nobody knows if it is frozen | #757, #284, #410 | "Is this normal?" rules and the help finder (3.9, 3.10) |
| Users ask where to get macOS | #324, #532 | The app downloads Apple's recovery itself |
| Black screen after install | #638, #463, #78 | Help finder H09 and H10 |
| Download errors 429 and 404 shown as raw text | #443, #620, #731 | Messages that say whose job it is to fix and what happens next (5.3) |
| Program closes at once, or fears of malware | #495, #282 | Signed builds, a clear "we only look" promise, plain crash screen |
| Hardware report rejected with a list of schema errors | #537, #396 | No report files on the main path; F01, F02 in spec 01 |
| Users ask others to "fix my EFI" and post files | #638, #300 | Safe support bundle without serial numbers (3.13) |

The reference also shows Wi-Fi passwords on screen, asks the user to type `yes` in full, lists 96 kexts to toggle by number, picks the default audio layout **at random**, and ends the program on a blocker. We do none of these.

### 1.3 The largest gap: the user leaves our app

About half of the journey happens while the PC is restarting or running macOS. Our window cannot be seen then. So the product has two parts:

- **The app**, on the PC.
- **The guide**, on the user's phone or on paper (3.6). It must work without the app and without an account.

## 2. Inputs and outputs

### 2.1 Inputs

| From | What we need |
|---|---|
| 01 Hardware detection | `HardwareProfile`, `Issue` codes E, W and F, questions Q01 to Q05 |
| 02 Compatibility | `CompatReport`: `outcome`, `blockers`, `devices`, `releases`, `suggested`, `warnings`, then `ResolvedPlan` |
| 03 SMBIOS | `SmbiosDecision.reason`, `SerialCheck` |
| 04 Kexts | reasons per kext, notices, Wi-Fi and SSD questions, USB map types |
| 05 Config | variants V-01 to V-09, notices N-01 to N-07, `Install` and `Daily` profiles |
| 06 ACPI | messages M-01 to M-15 |
| 07 Downloads, build and USB | `JobEvent`, `JobSnapshot`, `UserError` codes `DL-`, `BD-`, `RC-`, `US-`, eligible sticks, `DataState` |

### 2.2 Types

```rust
/// Everything the interface needs to resume. Saved after every transition.
pub struct Journey {
    pub schema: u32,
    pub id: Uuid,                         // random, local, never sent
    pub screen: ScreenId,
    pub host: HostRole,                   // ThisPc | AnotherPc
    pub scan: Option<ScanRef>,            // file reference plus hash
    pub consent: Option<Consent>,
    pub drive_plan: Option<DrivePlan>,
    pub release: Option<MacRelease>,
    pub answers: BTreeMap<QuestionId, Answer>,
    pub internet: Option<InternetPlan>,
    pub usb_check: UsbCheckState,         // NotOffered | Offered | Skipped | Done(UsbMap)
    pub build: Option<BuildRef>,          // folder, content hash, inputs hash
    pub stick: Option<StickRef>,          // our marker id, label, size. No USB serial number
    pub guide_done: BTreeSet<GuideStepId>,
    pub attempts: Vec<InstallAttempt>,
    pub post: BTreeMap<PostItem, PostState>,
}

pub struct Consent { pub text_version: u16, pub accepted_at: DateTime<Utc> }

pub enum DrivePlan {
    SeparateDrive { target: DriveCard },  // macOS gets its own internal drive
    WholePc { target: DriveCard },        // the only drive is erased, Windows goes
    Undecided,                            // allowed until S11
}

/// What the user must recognise later in Disk Utility.
pub struct DriveCard {
    pub key: DeviceKey,
    pub model: String,                    // "Samsung SSD 970 EVO 500GB"
    pub size_decimal_gb: u32,             // Apple counts in decimal: 500
    pub holds_windows: bool,
    pub look_alike: bool,                 // see 3.5
}

pub enum InternetPlan { Cable, WifiInInstaller, UsbAdapter, NotSolved }

pub struct ScreenSpec {
    pub id: ScreenId,
    pub stage: Stage,                     // Check | Plan | MakeStick | Install | Finish
    pub title: CopyKey,
    pub body: Vec<Block>,
    pub primary: Action,                  // exactly one, enforced by the type
    pub secondary: Vec<Action>,           // at most two
    pub details: Option<DetailsRef>,
    pub scene: SceneId,
    pub announce: CopyKey,                // read by screen readers on arrival
}

// Progress uses `JobEvent` and `JobSnapshot` from spec 07, section 2.5. Do not define a second type.

pub enum InstallOutcome { Installed, Stuck(SymptomId), NotTried, GaveUp }
pub struct InstallAttempt { pub at: DateTime<Utc>, pub outcome: InstallOutcome, pub variant: Option<VariantId> }

pub struct GuideBundle {
    pub url: Option<String>,              // for the QR code, at most 300 characters
    pub print_html: PathBuf,              // self-contained, also used for "Save as PDF"
    pub stick_html: PathBuf,              // same file, copied to the stick as "START HERE.html"
}
```

### 2.3 Outputs

- `Journey` state on disk, in the user's application data folder.
- `Choices` for spec 02 `resolve`, and answers for specs 01, 04 and 05.
- A `GuideBundle`.
- One message catalogue, `copy/en.ftl` or equal, holding every user-visible string by key. No string is written in screen code.

## 3. Rules and algorithms

### 3.1 The journey

| Stage (always visible) | Screens in the app | Guide steps on the phone |
|---|---|---|
| 1. Check | S01 Welcome, S02 Which PC (only if asked for), S03 Checking, S04 Result, S05 Fix one thing | |
| 2. Plan | S06 Before you go further, S07 Where macOS will live, S08 Choose macOS, S09 Internet, S10 Questions, S11 USB ports | |
| 3. Make the stick | S12 Ready, S13 Building, S14 Pick the stick, S15 Erase?, S16 Writing | |
| 4. Install | S17 A way back, S18 Get the guide, S19 BIOS changes, S20 Restart | G1 to G10 |
| 5. Finish | S21 How did it go?, S22 Help finder, S23 Finishing touches, S24 Start without the stick (later), S25 All done | G11 |

The stage rail shows the five names, marks finished ones with a tick **and** the word "Done", and is not a menu. Users go back with "Back".

### 3.2 Order of decisions

1. S01 to S04 need no agreement, no internet and no account.
2. If `outcome` is `NotPossible`, stop at S04 with the matching dead end (5.2). Do not show later stages.
3. If `NeedsUserFix`, go to S05 for each blocker. One blocker per screen, in this order: scan problems, cable or port, drive mode, drive firmware.
4. S06 is shown once per `text_version`. Nothing is downloaded or built before it is accepted.
5. S10 shows each unanswered question on its own page. If there are none, the screen does not exist.
6. S11 is offered by the rule in 3.8.
7. S14 to S16 are the first steps that change anything, and they change only the stick.
8. S17 must be completed before S19 when Windows is on the PC.

### 3.3 Invalidation

When an input changes, everything that depended on it is cleared, and the user is told in one line. Never carry on silently with old results.

| Change | Cleared | Text |
|---|---|---|
| New scan differs in GPU, CPU, board, network, storage or audio | release, answers, build, stick content | "Your PC has changed since last time, so we checked your choices again." |
| Another macOS chosen | version-specific answers, build, stick content | "We'll rebuild your files for {macOS}." |
| Drive plan changed | guide | "We've updated your guide." |
| BIOS version changed since the build (06 M-13) | build | M-13 text |
| App rule data updated | nothing; offer a rebuild | "New fixes are available for your PC. Rebuild your stick when you're ready." |

The Mac identity (spec 03) is **not** cleared by a rebuild.

### 3.4 Resuming

- On start: no journey, show S01. A journey in progress, show Home: "Welcome back" with the next step as the main action and "Start again" as secondary.
- If the last screen was S20, open S21 "How did it go?" straight away. This is the most common return.
- If the app was closed during S13, continue the build. If during S16, after erasing began, show `US-INTERRUPTED` and go to S14. Never offer that stick as usable (07, E5).
- If started from the stick's saved journey on a different PC, set `host` to `AnotherPc` and skip scanning.

### 3.5 The erase problem

The most dangerous action in the whole journey, erasing a drive, happens inside Apple's Disk Utility, where we cannot protect the user. Rules, all DESIGN unless marked:

1. S07 makes the user pick the target **before** the build, and records model and decimal size in `DriveCard`. Nothing is preselected (02, 6.1).
2. G7 repeats the model and size in large type, with "If you can't see a drive with this name and size, stop here."
3. `look_alike` is true when another internal drive has the same model, or a size within 5%. Then S07 and G7 say: "You have two drives that look almost the same. Shut down and unplug the other one before you install. If you can't, stop and ask for help."
4. For a desktop with more than one internal drive, always suggest unplugging the others, as an optional safer step. VERIFIED as advice for shared-disk installs (DOR-MB: "disconnect or disable other drives if possible").
5. Version 1 does not guide an installation next to Windows on the **same** drive. Reason: it needs partition changes, macOS expects a 200 MB EFI partition while Windows often makes 100 MB, and the result is the "not enough space" error. VERIFIED (DOR-USER).
6. Never tell the user to empty an EFI partition. The Dortania page on moving OpenCore to the drive says its contents can be wiped. That page does not discuss Windows, and on a shared drive this removes the Windows start-up files. See 9.3.
7. Never write to an internal drive in version 1. Spec 07 (P1, 12.3) forbids it on every route.

### 3.6 The guide on phone or paper

Delivery, in this order on S18:

1. **QR code.** Opens `https://<project site>/g/#1.<payload>`. The payload sits after `#`, so the browser does not send it to the server. The page is static, has no analytics, no cookies and no third-party files, and makes no network calls after loading (`connect-src 'none'`). A service worker keeps it available offline after the first visit.
2. **Print or save as PDF.** Same content, black on white, tick boxes.
3. **On the stick** as `START HERE.html`. Spec 07 must add it to its file list, because its check rejects extra files. Useful on another computer. It cannot be read on this PC during the BIOS steps, and we say so.

Payload fields, compact binary then base64url: schema version, language, `BoardMaker`, laptop or desktop, target release, ordered list of BIOS item IDs with known states, internet plan, drive model and size, laptop pointer warning, audio notice. Target: at most 300 characters in the URL so that the code stays easy to scan.

Never include: serial numbers, Mac identity, MAC addresses, Wi-Fi names or passwords, user name, `Journey.id`.

Text under the code: "The code holds your PC's maker, your drive's name and your steps. It has no personal details, and nothing is sent to us."

If the user has no phone, printing becomes the main action. If neither: "Take a photo of these steps, or write them down" with a short one-page version.

### 3.7 BIOS changes: rules

1. **One visit.** Collect every change into one list, done after the stick is ready. A user should not enter the BIOS twice without need.
2. **Remember the old values.** The first line is always: "Before you change a setting, take a photo of it. You can put it back later."
3. **Must** items first, then "Good to change if you see them". Missing optional items are normal. VERIFIED: Dortania says many options may not exist and not to worry (DOR-BIOS).
4. Each item has: what to look for, other names it may have, the value, why in one sentence, what it does to Windows, and "I can't find it".
5. Known-good items are shown as "Already right" and are not a task. Only Secure Boot and the boot mode can be known (01, 3.8). Above 4G can never be known (01, 3.5.4).
6. **Never include** settings that hurt Windows without a confirmed need. Dortania's list also has Intel Platform Trust, SGX, VT-d and others. We leave out Intel Platform Trust, because turning off a TPM is a listed cause of BitLocker recovery (VERIFIED, MS-BL) and Windows 11 depends on it. We leave out VT-d on Intel, because `DisableIoMapper` is set (05 KQ-06; VERIFIED, DOR-BIOS). Settings that are normally on already (VT-x, Hyper-Threading, Execute Disable) appear only in the help finder.
7. **Windows and BitLocker come first.** S17 is a gate, not a tip.

#### The drive-mode trap (VMD and RAID)

Turning off VMD or RAID can stop the installed Windows from starting. VERIFIED (DELL). Spec 02 locks the build until a new scan shows the drives. For a beginner this is a trap: they change the setting, Windows no longer starts, and they can neither scan again nor make the stick.

Proposed order (DESIGN, needs agreement from 01 and 02):

1. If the scan can identify the drive behind VMD or RAID by model, allow the build with `pending_drive_mode_change = true` and treat the storage gate as passed.
2. Make the stick first, while Windows works.
3. Change the drive mode in the same BIOS visit as everything else.
4. If the drive cannot be identified, S05 explains the choice and asks for a second computer or a full backup before the user changes anything.

If the user wants to keep Windows:

- Way back, always shown: "If Windows doesn't start, go back to the BIOS and turn the setting on again. Windows should start as before." UNCERTAIN: reported by users, not promised by a maker.
- Preparing Windows: Dell documents setting Windows to start in Safe Mode, changing the BIOS setting, letting Windows start once, then returning to normal start. VERIFIED for Dell PCs with its own encryption software; UNCERTAIN elsewhere. Another Dell article says a mode change requires reinstalling Windows. Version 1 does not run these commands and does not present them as safe. It links to the PC maker's page and suggests keeping the drive mode and using a different PC, unless Windows is going to be erased anyway.

"I can't find it" for VMD, in order: other names (Intel VMD, VMD controller, Intel RST, Rapid Storage, RAID, "SATA operation"); update the BIOS from the maker's site and look again (worked for the reporter in #604); then the dead end D06. Do not suggest hidden key combinations or tools that edit firmware memory. Those can damage a PC.

### 3.8 USB port check: when to offer it

macOS supports at most 15 ports for each USB controller, and a USB 3 socket uses two. VERIFIED (DOR-USB, 04 section 3.13). A map can be made in Windows before macOS is installed. VERIFIED (UTB). Dortania strongly advises mapping before installing macOS 12 or later. VERIFIED (DOR-WIN).

| Situation | Behaviour |
|---|---|
| Every controller reports 15 ports or fewer | Skip S11. List the check in S23 as optional |
| Any controller reports more than 15 | Show S11 before the build, recommended |
| Port count unknown | Show S11, recommended |
| `DrivePlan::WholePc` | Show S11 in all cases. Windows, which the check needs, will be erased |
| App runs on Linux or on another PC | Skip. Explain in S23. Mapping from Linux is later (04, section 8) |

Skipping is always possible. Never mention or enable `XhciPortLimit` (04, 3.13).

Check procedure:

1. "Have one USB stick or mouse ready. A USB 3 stick is best. They often have blue plastic inside."
2. Draw the PC outline with a list of ports we can see. Internal devices, such as Bluetooth and webcam, are recognised and marked "Built in".
3. The user plugs the device into each socket. Each new port lights up within a second and gets a tick. Keep the device's port in view until it is unplugged.
4. In Windows, one USB 3 device is enough to find both halves of a USB 3 socket. VERIFIED (UTB).
5. "I've tried every socket" ends the check. No timer.
6. More than 15: use the order in 04, 3.13, then say: "macOS can use 15 of your 17 ports. We've switched off the two you didn't use." If used ports had to be dropped, name them.

### 3.9 Progress and waiting

| Rule | Detail |
|---|---|
| Real numbers only | Bars follow bytes or finished items. If the total is unknown, show an activity indicator and what is happening |
| Never go backwards | A retry keeps the bar and changes the text |
| Name the step | "Downloading macOS from Apple", not "Processing" |
| Time left | Show only after 10 seconds of data and only if the estimate is stable. Round: "about 10 minutes". Never show seconds |
| Under 1 second | No indicator. 1 to 10 seconds: indicator. Over 10 seconds: steps, bar and a way to cancel |
| Safe to leave | Say whether the user may keep using the PC, and whether the stick must stay in |
| Finished while away | System notification and taskbar badge. No sound by default |
| Cancel | Follow `can_cancel` in the event (07). Erasing cannot be cancelled. Cancelling while writing warns that the stick must be made again |
| Keep awake | Prevent sleep during S13 and S16. Warn if a laptop is on battery |
| No fake waiting | Never slow a step down so that an animation can finish. S03 may show each found part for at least 120 ms, at most 1.5 s in total |

Waiting outside the app. Times are DESIGN limits, not promises. All must be tuned with real installs (UNCERTAIN).

| Moment | What is normal | When to worry |
|---|---|---|
| White text after choosing the installer | Fast text, then pauses | The **same last line** for 10 minutes |
| Line mentioning `Forcing CS_RUNTIME` | Long silence. macOS is sealing its system files. Do not restart. VERIFIED (DOR-KERNEL) | 45 minutes |
| Apple's download in the installer | The installer image we download is about 500 MB, and the rest comes from Apple. VERIFIED (DOR-INST). The full system is roughly 13 to 15 GB (UNCERTAIN, third-party figures) | The bar has not moved for 30 minutes and other devices are online |
| Restarts | Several, on their own. The screen may stay black for minutes. VERIFIED (APPLE-REINSTALL) | Back at the same menu more than 5 times |
| "2 minutes remaining" | Can be slow | 60 minutes. Dortania links a permanent stop here to stored start-up settings. VERIFIED (DOR-USER) |

### 3.10 Help finder

Asked on S21 and available from Home and the guide at any time. It starts with pictures, not words. One change at a time (05, 3.14).

Before the list, if the app is running on the same PC, offer: "Put your stick in and we'll look for clues." Reading logs from the stick is later (05, section 8). In version 1 this only checks that the stick is still intact.

| ID | "What do you see?" (picture and caption) | First advice | Then |
|---|---|---|---|
| H01 | "Windows starts as if nothing happened" | Use the start-up menu key or "Restart into the start-up menu" and pick the stick | Try another USB socket; check Secure Boot |
| H02 | "The PC says the stick can't be started, or shows a security message" | Turn Secure Boot off | Make the stick again |
| H03 | "The menu shows Windows, but no 'Install macOS'" | Press Space. VERIFIED (DOR-PROC) | Make the stick again |
| H04 | "My keyboard doesn't work in the menu" | Plug it straight into the PC, not a hub. Try a wired keyboard | 05 variant, if added |
| H05 | "White text that has stopped", last line has `EXITBS:START` | V-01, then V-02 | Above 4G, CSM |
| H06 | "White text that has stopped", last line has `PCI Start Configuration` | Turn on Above 4G Decoding | V-03 if the setting does not exist |
| H07 | "A circle with a line through it", or "Waiting for root device" | Move the stick to another socket. VERIFIED (DOR-KERNEL) | USB port check; drive mode |
| H08 | "White text that has stopped", something else | Take a photo. Type or pick the last line | Search our list; support bundle |
| H09 | "The screen went black after the text" | Wait 5 minutes. Move the cable to another output on the graphics card | V-04 (Intel) or V-05 (Radeon RX 6000) |
| H10 | "Black screen with a mouse pointer after installing" | On Tahoe, users report this can last 30 to 45 minutes (UNCERTAIN, #463). Wait once | Install Sequoia instead |
| H11 | "It says it can't contact the recovery server" | Check the cable and router. The installer must be online. VERIFIED (DOR-USER) | USB network adapter; try later |
| H12 | "My drive isn't in the list" | Choose View, then Show All Devices | Drive mode must be AHCI. VERIFIED (DOR-USER) |
| H13 | "It says there isn't enough space" | The whole drive must be chosen, not a part of it. VERIFIED (DOR-USER) | Go back to S07 |
| H14 | "It keeps going back to the start" | Pick the entry on your drive, not the stick (G9) | Support bundle |
| H15 | "Windows doesn't start any more" | See 3.11 | |
| H16 | "It asks for a BitLocker key" | See 3.11 | |

Each advice page has: the picture, one thing to try, main action "I've tried this", secondary "It didn't help" and "Show the next idea". If the change needs a new stick, the main action is "Update my stick". The app changes one setting, records the variant in `attempts`, and says: "We changed one thing. Try starting again."

After the last idea: "We've run out of safe things to try. That isn't your fault. You can save a report and ask people who know this hardware." Main action: "Save a report".

### 3.11 Getting Windows back

Always reachable from Home, the guide and H15, without going through the help finder.

1. "Take the stick out and restart." If Windows starts, stop here.
2. "Put your BIOS settings back, using your photos. Start with drive mode (VMD, RAID, AHCI), then Secure Boot."
3. BitLocker: "Windows is asking for a key because the BIOS changed. Your files are still there. On your phone, open aka.ms/myrecoverykey and sign in. Type the 48 numbers." VERIFIED (MS-BL, MS-KEY).
4. "Microsoft can't recreate a lost key." VERIFIED (MS-KEY). Do not soften this.
5. If the drive was erased in Disk Utility: "The files on that drive are gone. Windows can be installed again from Microsoft's website, on another computer." Say it plainly.

### 3.12 Message rules

A message has: **what happened**, **what it means for you**, **what to do**. Title at most 8 words. Body at most 45 words. Then one main action.

- Use "you", "we" and short verbs. No exclamation marks in errors. No jokes when something is lost.
- Say what did not change: "Nothing on your PC was changed."
- Take responsibility: "This is a problem in our app."
- Codes and technical text go in "Details", with a copy button.
- Do not write "simply", "just", "easy", "obviously", "please note", "oops", "fatal", "illegal", "invalid", "abort".
- Never promise success. Write "should", with a reason.

One word for one thing:

| Use | Do not use |
|---|---|
| PC | machine, system, target, Hackintosh |
| Mac | "real Mac" in main text |
| USB stick, then "stick" | USB drive, flash drive, thumb drive, pen drive |
| start-up files | EFI, EFI folder, bootloader, config |
| BIOS | UEFI, firmware, setup screen |
| start-up menu | boot menu, picker |
| start, restart | boot, reboot |
| driver | kext |
| graphics | GPU, dGPU, iGPU |
| drive | disk, volume (except when quoting Disk Utility) |
| check | scan, probe |
| erase | format, wipe, nuke |

When a technical word must appear because the user will see it on their screen, show it as a glossary term, or in quotation marks if it is a label to look for.

**Corrections other specs need** to meet these rules: 05 E-01, N-01 and N-02 say "PC's setup screen" where others say BIOS. 03 and 05 say "EFI" in M-04, M-13 and N texts. 01 E03 says "Hackintosh boot loader". 04 uses "USB drive". Move every message into the shared catalogue, where the lint in 7.3 will find these.

### 3.13 Privacy and support

- No telemetry. No account. The app contacts only the download sources it needs and shows the list in "Details".
- Version and rule checks send nothing about the PC.
- "Save a report" writes a ZIP the user can open: app version, scan without identifiers (01, 3.12), choices, build decisions, symptom and variants tried. It leaves out the Mac identity, `config.plist` values under `PlatformInfo`, Wi-Fi data and user name.
- Before saving, show the contents in a plain list. Text: "Have a look before you share it. We removed serial numbers and passwords."
- We never open an issue or post for the user.

### 3.14 It should feel like a desktop app, not a web page

Applies whatever toolkit is chosen. DESIGN.

- Fixed-size stages, not long scrolling pages. Default 1040 x 720, minimum 880 x 600. If content does not fit, split the screen or scroll one list inside it, never the whole window.
- System window controls, title bar behaviour, light and dark mode, text size, high contrast and accent settings are respected.
- System dialogs for files, printing and permission prompts. System notifications and taskbar progress.
- Labels are not selectable; codes and drive names are. No hand cursor on buttons. No link styling for actions inside the app.
- Links that open a browser say so: "Opens in your browser".
- Real menus on right-click only where they help (copy). No browser context menu, no page zoom, no "reload".
- Keys: Enter for the main action, Esc for Back or closing, Alt+Left for Back, F1 for the glossary. The main action is always bottom right, Back is always bottom left, and neither moves between screens.
- The window opens with content in under 1 second. No splash screen, no loading skeletons for local data.

## 4. Data tables

### 4.1 Screens

Each entry: purpose, copy, main action (**bold**), other actions, default, and what illustration and motion mean. "Default" is what happens if the user only presses Enter.

**S01 Welcome** - what is this?

> **Let's see if this PC can run macOS**
> macOS is the system Apple makes for Macs. Some PCs can run it too. {app} checks your hardware, chooses the settings and makes a USB stick to install from.
>
> - **Checking is safe.** We only look. Nothing on this PC changes.
> - **Not every PC can do this.** You'll know in about a minute.
> - **No technical knowledge needed.** We explain each step as you get there.
>
> **Check this PC**
> It's for a different PC · What is this?
>
> Small line: {app} is a community project. It isn't made or approved by Apple.

- "What is this?" opens a one-page answer: "Apple only makes macOS for its own computers, and its licence says so. People have found ways to run it on ordinary PCs. It can work well, but nobody guarantees it, and Apple won't help if something breaks. Tahoe (macOS 26) is the last version that can run on PCs like this. If you need a dependable Mac, buying a used one is the better choice."
- Scene: a desk with a dark PC and an unlit screen. Motion: none that repeats. The lamp comes on once.

**S02 Which PC** - only from "It's for a different PC"

> **Where will macOS run?**
> Settings must match the exact PC, so we have to check that one.
>
> - Run {app} on that PC (recommended)
> - Open a check file from that PC
>
> **Continue**

- Default: first choice, which shows how to copy the app over. The second accepts our own export or a `Report.json` (01, 3.15).

**S03 Checking**

> **Looking inside your PC**
> We're reading what's inside. Nothing is being changed.
>
> Rows: Processor, Graphics, Storage, Internet, Wi-Fi, Sound. Each goes from "Waiting" to the part's name.
>
> **Stop checking**

- If Windows asks for permission first: "Windows will ask for permission. We need it once, to read your PC's hardware description." (01, E04)
- When finished, move on by itself. This is the only screen besides S13 and S16 that does.
- Scene: the PC opens. Each part lights up **when it is really found**. A part that is missing stays dark. Meaning: progress and trust.

**S04 Result** - five variants, one layout

| Outcome | Title | Body | Main action |
|---|---|---|---|
| Ready, all good | "Good news: this PC can run macOS" | "Everything important should work." | **Plan my installation** |
| Ready, with limits | "This PC can run macOS, with limits" | "{n} parts work. {m} won't, or need something extra." List the limits first | **Plan my installation** |
| Needs a fix | "Almost there. One thing to sort out" | "{blocker title}" | **Show me how** |
| Experimental only | "Only experimental options exist for this PC" | "The graphics driver for {device} is new and unofficial. We don't make these yet, because they often fail." | **Save this result** |
| Not possible | from 5.2 | from 5.2 | from 5.2 |

- Part rows use an icon, the part's everyday name, its product name and a word: "Works", "Works with limits", "Won't work", "Not sure". Never colour alone.
- "Details" shows IDs, the release table and rule data date.
- Scene: the PC with working parts in full colour, limited parts outlined, unsupported parts dark. No confetti on "with limits".

**S05 Fix one thing** - one blocker per page

> **{Title from spec 02}**
> {Body}
>
> Steps, at most five, with pictures.
>
> **I've done this. Check again**
> I can't find it · Stop here

- VMD and RAID use 3.7 and show S17 first when Windows is present.
- "Stop here" saves everything and says: "Nothing was changed. You can come back any time."
- Cable or VGA blockers: the scene shows the back of the PC with the right socket glowing. Motion: the plug moves from the wrong socket to the right one, once, with a replay button.

**S06 Before you go further** - honesty and consent

> **Four things to know first**
>
> 1. **Apple doesn't allow this.** Apple's licence permits macOS only on Apple computers. Installing it on this PC breaks that agreement. Whether to go on is your decision. This isn't legal advice.
> 2. **It might not work.** We choose well-tested settings, but no app can promise success. Updates can break things later.
> 3. **You could lose files.** The USB stick will be erased. Later, so will the drive you choose for macOS. Back up anything you care about.
> 4. **There is an end date.** macOS Tahoe is the last version for PCs like this. Apple's newer versions need Apple's own chips. Security updates will stop some day.
>
> Don't use this for your only work computer.
>
> Checkbox: "I understand, and I want to continue."
>
> **Continue**
> Read Apple's licence (opens in your browser) · Not now

- The checkbox is never ticked for the user. If they press Continue without it, focus moves to it and it says "Tick this box if you'd like to continue."
- Licence facts VERIFIED (APPLE-SLA, Tahoe and Sequoia, sections 2A, 2B and 2J). Section 2J also covers helping others to do it. See Q-01.
- Version fact VERIFIED (02 LastIntelMacos, press reports in 9.2).
- Scene: calm, still. No playful art here.

**S07 Where macOS will live**

> **Which drive is for macOS?**
> macOS needs a drive of its own. Everything on that drive will be erased later. We don't erase it now.
>
> Drive cards: name, size, "Windows is here" or "No Windows found", free text of our verdict.
>
> - "I'll add another drive first"
> - "I'm not sure yet"
>
> **Use this drive**

- Default: nothing selected. The button names the choice: "Use Samsung 970 EVO".
- Drives that spec 02 rejects are shown greyed with the reason.
- Choosing the Windows drive when it is the only one opens a second page:

> **This will remove Windows**
> Windows, your programs and your files on this drive will be gone. You'll also need another computer if something goes wrong, because this one won't start until macOS works.
>
> Do you have another computer you can use?
> Yes · No
>
> **Keep Windows and stop here**
> Erase Windows later

  If "No": "We suggest waiting until you can borrow one. If the installation gets stuck, you'd have no way to fix the stick." The user may continue.
- Same-drive wish ("Keep both on this drive"): "We can't guide that safely yet. The safest way to keep Windows is a second drive. A small SSD is enough."
- Minimum size: 60 GB hard stop, recommend 120 GB. UNCERTAIN: third-party reports describe failures with 28 GB free and advise 50 to 60 GB.

**S08 Choose macOS**

> **Which macOS would you like?**
> Not sure? Keep the first one.
>
> Cards: suggested release first with "Recommended", then others that work, each with one honest line. Example: "macOS Tahoe. Newest, but built-in speakers and headphones won't work."
>
> **Continue**
> Why not the others?

- Default: `suggested`. Only `Works` releases can be chosen in version 1 (02, section 8).
- "Why not the others?" lists the rest with reasons.
- If the suggestion gets no security updates, show `OldMacosNoUpdates` and ask: "Use it anyway" or "Stop here".
- Art: one small original landscape per release. Do not copy Apple's wallpapers, icons or logo.

**S09 Internet in the installer**

> **How will macOS get online?**
> The stick starts the installation. macOS itself is downloaded from Apple while it installs, so the PC must be online.

| Plan | Text | Main action |
|---|---|---|
| Cable works and is plugged in | "Your network cable is connected and should work in macOS. You're all set." | **Continue** (or skip the screen and list it on S12) |
| Cable socket works, no cable | "Connect a network cable from this PC to your router before you install. Wi-Fi won't work until macOS is installed." | **I'll use a cable** |
| Wi-Fi works in the installer (04, 3.7) | "Your Wi-Fi should work during installation. Have your password ready." | **Continue** |
| Nothing works | "None of this PC's connections work in the macOS installer. You'll need a USB network adapter made for Mac." | **I have an adapter** / secondary "Save and come back later" |

- Networks with a sign-in page (hotels, offices), 802.1X or PPPoE on the PC do not work in recovery. VERIFIED (APPLE-REINSTALL). Show: "Hotel, school and office networks often don't work here."
- Do not suggest phone tethering until it is tested. Spec 04 suggests an iPhone by cable, but marks it unconfirmed. Issue #532 reports that USB tethering failed.
- Never offer to save Wi-Fi passwords unless 04 needs it. If so: one network, name shown, password never shown, default No.

**S10 Questions** - only what is needed, one per page

Sources: 01 Q02 to Q05, 02 decisions, 04 section 6.1. Pattern: question, picture choices, "I don't know", consequence line, **Continue**. Example:

> **Is this a laptop or a desktop?**
> We couldn't tell. It changes which settings we use.

**S11 USB ports**

> **Let's find your USB ports**
> macOS can only use a limited number, so we need to know which ones you use. Plug one USB stick into each socket, one after another. Takes about 10 minutes.
>
> **Start**
> Skip for now

- Running: "Found 6 ports. Try the next socket." Main action: **I've tried every socket**.
- Skip text: "Fine. Some sockets may not work in macOS at first."
- Scene: outline of the back and front of a PC. Each socket lights when found, with its number spoken to screen readers.

**S12 Ready to build**

> **Your plan is ready**
>
> - macOS {release}, on {drive} ({size} GB)
> - Your PC will appear as {Mac model, plain}
> - Online by {plan}
> - Won't work: {list, or "Nothing we know of"}
>
> Next we download the files and check each one. Still nothing changes on this PC.
>
> **Build my files**
> Change something · See every setting

- "See every setting" lists each automatic decision with its reason (05 `Decision`, 04 summary).

**S13 Building**

> **Getting everything ready**
> Downloading OpenCore and drivers · Writing your settings · Checking everything · Downloading the macOS installer from Apple
>
> You can keep using your PC. Your USB stick isn't needed yet.
>
> **Cancel**

- The Apple download happens here, before any stick is erased (07, U6). Its row says "Straight from Apple, about 500 MB".
- Ends in S14. If the final safety check fails: 05 E-08, 07 `BD-CHECK`. Never offer "continue anyway".
- Secondary, on S14 only: "Save the files instead" for people who make the stick themselves (07, "Save a copy").
- Scene: parts from S03 each hand over a small tile that joins a folder. Tiles appear per real file group.

**S14 Pick the stick**

> **Plug in your USB stick**
> If it's already in, take it out and put it back. That tells us which one is yours. You need a stick of 4 GB to 256 GB, and it will be erased.
>
> List updates by itself: name, size, "Has 214 files on it" or "Empty".
>
> **Use this stick**
> My stick isn't here · Save the files instead

- Which sticks can appear is decided by 07, section 7.2, and nothing here may loosen it. Only a stick that arrives while this screen is open can be chosen.
- Default: nothing selected, even with one stick.
- Hidden drives: "2 other drives are hidden to protect them. Why?"
- "My stick isn't here": "Try another socket, straight on the PC. Some sticks tell Windows they are hard drives, and we hide those to be safe. Try a different stick."
- Size: 4 GB is enough. VERIFIED (DOR-WIN, DOR-PRE).
- Empty state: "Waiting for a stick". Scene: a socket with a stick next to it. The stick moves in once when one arrives.

**S15 Erase?** - a dialog, not a page

> **Erase this stick?**
> {name}, {size} GB, {n} files, for example {up to 3 names}. Everything on this stick will be permanently deleted. This can't be undone. Your PC's own drives won't be changed.
>
> Checkbox: "I have saved everything I need from this stick."
> Type ERASE to confirm.
>
> **Erase and create** · Keep my files

- An empty stick needs only the button. A stick with files, or one we can't read, needs the tick and the word. A stick we made offers **Update without erasing** first (07, U6).
- Focus starts on "Keep my files". Enter does not erase unless the user has moved the focus to the erase button. This is the one deliberate exception to "Enter is the main action".
- The button stays off for 2 seconds after opening (07). Tell screen readers when it becomes available.
- Do not use press-and-hold. The demo has a hold button. It is hard for people with limited hand control, and it does not match 07.
- The drive is checked again just before writing. If it differs: `US-CHANGED`.

**S16 Writing the stick**

> **Making your install stick**
> Erasing the stick · Copying macOS setup · Copying your files · Reading it all back
>
> Leave the stick in until this is done.
>
> **Cancel**

- Windows asks for permission once. Say so first: "Windows will ask for permission to erase this stick."
- Finish only after the read-back check. Then: "Your USB stick is ready. The files are correct. Your PC still needs the right BIOS settings."
- Scene: the stick fills from left to right with real progress; then a tick is stamped.

**S17 A way back** - gate before BIOS changes, only if Windows is on this PC

> **Make sure you can get back into Windows**
> We're about to change BIOS settings. Windows may ask for a long key called a BitLocker recovery key. Without it you can't open your files.
>
> 1. Open **aka.ms/myrecoverykey** and sign in.
> 2. Take a photo of the key, or write it down. Keep it somewhere other than this PC.
> 3. Copy important files to another drive.
>
> - I have my key
> - My PC doesn't use BitLocker
> - I can't find a key
>
> **Continue**
> Open the page (opens in your browser)

- We never ask for the key, read it or store it.
- "I can't find a key": "Search Windows for 'Manage BitLocker'. If it says off, you don't need a key. If it's on, save a new copy there before you go on." Continue is still possible after a second notice.
- Facts VERIFIED (MS-BL): firmware changes, a changed start order and Secure Boot changes can trigger recovery. A pause of BitLocker ends at the next restart by default, so it does not replace having the key.

**S18 Get the guide**

> **Take the guide with you**
> You can't see this window while the PC restarts. Scan this with your phone's camera.
>
> [code] {privacy line from 3.6}
>
> **It's open on my phone**
> Print it · I don't have a phone

**S19 BIOS changes** - overview in the app, detail in the guide

> **What you'll change in the BIOS**
> The BIOS is a settings screen that is built into your PC. You'll change {n} things. Every BIOS looks different, so go by the names.
>
> List from 4.2, "Must change" and "Good to change if you see them".
>
> **Next: restart**

**S20 Restart**

> **Ready to restart?**
> Save your work. Leave the stick in. Your PC will open the BIOS by itself.
>
> If it doesn't, restart and tap **{key}** as soon as the screen goes dark.
>
> **Restart into the BIOS**
> I'll restart myself

- On Windows with UEFI: `shutdown /r /fw /t 0`, no `/f`, so programs can still ask to save. VERIFIED (MS-SHUTDOWN) that `/fw` with a restart opens the firmware screen. Whether it needs administrator rights is UNCERTAIN. If it fails, show the key instead.
- Save `Journey` with `screen = S21` before asking Windows to restart.

**S21 How did it go?**

> **Welcome back. How did it go?**
>
> - macOS is installed
> - I got stuck
> - I haven't tried yet
> - I want to stop and go back to Windows
>
> **Continue**

- No default. "Stuck" goes to S22, "stop" goes to 3.11.

**S22 Help finder** - see 3.10. Title: "**What do you see on the screen?**" Main action: **This is what I see**.

**S23 Finishing touches** - see 4.5. Title: "**Finish setting up your Mac**". Main action: the next open item, for example **Check the sound**.

**S24 Start without the stick** - not in version 1. See 4.5 P09.

**S25 All done**

> **You did it**
> This PC now runs macOS. Keep the stick somewhere safe. It can start your PC if something goes wrong.
>
> - Don't install big macOS updates the day they come out. Check here first.
> - Never choose macOS 27 or newer. It can't run on this PC.
> - Keep backups.
>
> **Close**
> Make a spare stick

- Scene: the desk from S01, now with light through the window and the screen on. A single 1.5 second celebration.

### 4.2 BIOS checklist

`Must` items are always listed unless known to be right. IDs are stable because the phone guide uses them.

| ID | Show when | Look for (other names) | Set to | Why, in one sentence | Effect on Windows | "I can't find it" | Tag |
|---|---|---|---|---|---|---|---|
| B01 Must | Not known to be off | "Secure Boot" | Off (Disabled) | Lets the PC start from your stick. | Windows still starts. Some games, such as Battlefield 6, need it on. BitLocker may ask for your key | "Look under Boot or Security. On some PCs you must first set an administrator password in the BIOS." Then H02 | VERIFIED (DOR-BIOS, EA) |
| B02 Must | Always | "CSM", "Legacy", "Legacy Support" | Off. "UEFI only" | Uses the modern way of starting up. | If Windows was installed in the old mode, it stops starting. We check this first (05 E-01) | "Many newer PCs don't have it. That's fine." | VERIFIED (DOR-BIOS) |
| B03 Must | W04, `IntelVmdOn` or `IntelRaidOn` | "Intel VMD", "VMD controller", "SATA mode", "Intel RST", "RAID" | VMD off. SATA mode "AHCI" | macOS can't see your drive otherwise. | **Can stop Windows from starting.** Turn it back to undo | 3.7 | AHCI VERIFIED (DOR-BIOS); VMD REFERENCE-ONLY; Windows risk VERIFIED (DELL) |
| B04 Must on AMD, else good | Desktops | "Above 4G Decoding", "Above 4G memory" | On | Gives your graphics card the room it needs. | None expected. On some Gigabyte, Aorus and ASRock AMD boards it can upset the network or other systems: turn it off again and choose H06 | "Leave it. If the start stops at 'PCI', the help finder fixes it from our side." | VERIFIED (DOR-BIOS, DOR-ZEN) |
| B05 Good | Desktops with B04 | "Resizable BAR", "Re-Size BAR", "Smart Access Memory" | Off | macOS can't use this feature. | Slightly slower games in Windows | "That's fine." | 05 BQ-12, N-02 |
| B06 Good | Always | "Fast Boot" | Off | Gives you time to press keys, and wakes USB devices. | Starts a little slower | "That's fine." | VERIFIED (DOR-BIOS); reasons UNCERTAIN |
| B07 Good | Always | "XHCI Hand-off", "EHCI Hand-off" | On | Lets macOS take over the USB ports. | None expected | "That's fine." | VERIFIED (DOR-BIOS) |
| B08 Good | Intel | "CFG Lock" | Off | Lets macOS manage the processor's power. | None expected | "Very common. We've added a workaround." | VERIFIED (DOR-BIOS), 05 N-01 |
| B09 Good | Intel graphics drive the screen | "DVMT Pre-Allocated", "iGPU memory" | 64 MB or more | Gives the built-in graphics enough memory. | None expected | "That's fine." | VERIFIED (DOR-BIOS) |
| B10 Good | Laptops, or a Thunderbolt socket found | "Thunderbolt" | Off for now | It can cause crashes while installing. You can turn it on again later. | Thunderbolt devices and some docks stop working | "That's fine." | VERIFIED (DOR-BIOS) |
| B11 Good | Desktops | "Serial port", "COM port", "Parallel port" | Off | Old sockets macOS doesn't know. | None, unless you use one | "That's fine." | VERIFIED (DOR-BIOS) |
| B12 Good | AMD | "IOMMU" | Off | Avoids a clash with macOS. | Turns off some virtual machine features | "That's fine." | VERIFIED (DOR-ZEN); reason UNCERTAIN |
| B13 Last | Always | "Save and exit" | | Usually F10. | | | UNCERTAIN per maker |

Show at most five "Good" items on the first page, in ID order. The rest sit under "More, only if you like".

BIOS keys. The app's own restart button is the main route. This table is the fallback. All UNCERTAIN: they come from general lists, not from each maker's site, and vary by model. Confirm before release. Always add "or look for a message like 'Press F2 for setup'".

| Maker | Open the BIOS | Start-up menu |
|---|---|---|
| ASUS | F2 or Delete | F8 on desktops, Esc on laptops |
| MSI | Delete | F11 |
| Gigabyte, Aorus | Delete | F12 |
| ASRock | F2 or Delete | F11 |
| Dell | F2 | F12 |
| HP | Esc, then F10 | Esc, then F9 |
| Lenovo | F1, F2 or Fn+F2 | F12 |
| Acer | F2 or Delete | F12 (may need turning on in the BIOS) |
| Anything else | Delete, F2, F10 or Esc | F12, F11, F8 or Esc |

### 4.3 Guide steps

Every step: a picture, one instruction, "What you should see", one main action **Done**, and "This isn't what I see", which opens the help finder.

| ID | Title | Text |
|---|---|---|
| G1 | "Open the BIOS" | "Restart the PC. As soon as the screen goes dark, tap **{key}** again and again until a settings screen appears. If Windows starts, restart and try again." |
| G2 | "Change these settings" | The B items, each with a tick box, picture, old-value photo reminder and "I can't find it". Ends with "Save and exit" |
| G3 | "Start from the stick" | "When the PC restarts, tap **{menu key}**. Choose the USB stick. It may have 'UEFI' in front of its name." |
| G4 | "Choose Install macOS" | "You'll see a few icons. Use the arrow keys to pick **{entry label}** and press Enter. Don't choose **Reset NVRAM**." If missing: "Press the space bar once." |
| G5 | "White text is normal" | "Lots of white text will rush past. It looks alarming, but it's normal. Wait until you see a window. If the same last line stays for 10 minutes, take a photo of it." |
| G6 | "Pick your language" | "Choose a language. Then you'll see a window with four choices." For laptops with limited pointer support: "If the touchpad doesn't work, plug in a USB mouse." |
| G7 | "Erase the drive for macOS" | See below |
| G8 | "Install macOS" | "Close Disk Utility. Choose **Install macOS** and follow the steps. Pick the drive called **Macintosh HD**. Apple will show its licence. Read it before you agree. The download can take an hour or more. Keep the PC plugged in." |
| G9 | "Let it restart" | "The PC restarts several times. That's normal. If the menu appears, choose the entry **without** 'USB' or 'dmg' in its name. It may be called **macOS Installer** or **Macintosh HD**. Don't choose **Install macOS** again." |
| G10 | "Set up your Mac" | "Choose your country and make a user name. Two things to skip for now: **Apple Account**: choose 'Set Up Later'. **FileVault**: choose 'Not now'. We'll explain both next." |
| G11 | "Back to the guide" | The post-install list, usable on the phone |

G7 in full, because it is the step that can lose data:

> **Erase the drive for macOS**
>
> This deletes everything on one drive. Go slowly.
>
> 1. Choose **Disk Utility**, then **Continue**.
> 2. At the top left, choose **View**, then **Show All Devices**.
> 3. Find this drive on the left. Click its **top** line:
>    ## {drive model}
>    ## {size} GB
> 4. Can't see a drive with this name and size? **Stop here.** Don't erase anything.
> 5. Choose **Erase**. Name: **Macintosh HD**. Format: **APFS**. Scheme: **GUID Partition Map**.
> 6. Check the name at the top once more. Then choose **Erase**.
>
> **I erased {drive model}**
> I can't find my drive · I'm not sure

Facts VERIFIED: show all devices, choose the top-level device, GUID scheme (APPLE-DU); GUID and APFS required (DOR-PROC). The name Disk Utility shows for a given drive may differ from the Windows name: UNCERTAIN, test on several makers and match on size as well.

**Entry label.** OpenCore uses the text of `.contentDetails` in `com.apple.recovery.boot` as the entry's name. Without it, the entry ends in "(dmg)". VERIFIED (OCC). Spec 07's file list does not have it yet. The stick writer must create it with the ASCII text `Install macOS {name}`, for example `Install macOS Sequoia`. The guide's `{entry label}` must be the same string. During installation the menu must show the entry without extra keys (`HideAuxiliary` false, 05).

**Menu time-out.** 05 Q-08 asks how long the menu should wait. From the beginner's side: five seconds is too short to read a guide on a phone. Request: no time-out until macOS setup has started, and afterwards at least 20 seconds. The trade-off is that unattended restarts wait for a key, which G9 would then have to say.

### 4.4 Glossary

Opened by F1, by choosing a marked term, or from the menu. One or two sentences. No entry may use another technical term without explaining it.

| Term | Plain explanation |
|---|---|
| Above 4G Decoding | A BIOS setting that gives a graphics card enough room to talk to the PC. |
| ACPI, DSDT, SSDT | The description of itself that a PC gives to the system it runs. We add small notes to it, so macOS understands your PC. |
| AHCI | The standard way for a PC to talk to its drives. macOS needs it. |
| AirDrop | Apple's way to send files to devices nearby. Often not available on PCs. |
| APFS | The way macOS organises files on a drive. Windows can't read it. |
| Apple Account | The account you use for the App Store, iCloud and iMessage. It used to be called Apple ID. |
| AppleALC, audio layout | The driver for your sound sockets. A layout is a numbered recipe. If you hear nothing, we try the next one. |
| Audio codec | The chip that makes sound. |
| BIOS, UEFI | The settings screen built into your PC. It runs before Windows. "UEFI" is its modern name. |
| BitLocker | Windows' lock for your drive. After BIOS changes it may ask for a 48-number key. |
| Boot arguments | Short instructions given to macOS when it starts. |
| Bootloader, OpenCore | The small program on your stick that gets the PC ready and then starts macOS. OpenCore is its name. |
| Broadcom Wi-Fi | A brand of Wi-Fi chip, like those in many Macs. |
| CFG Lock | A processor setting that some PCs keep locked. We can work around it. |
| Chipset | The part of the main board that connects everything. |
| Config.plist | The file with all your settings. You never need to open it. |
| CSM, Legacy mode | An old way of starting a PC, kept for very old systems. |
| Darwin version | macOS' internal version number. |
| Disk Utility | Apple's tool for preparing drives. |
| Driver | A small program that teaches the system to use a part. |
| dGPU, graphics card | A separate part for graphics, with its own memory. |
| EC, embedded controller | A small chip that looks after things like fans and batteries. |
| EFI folder, start-up files | The files your PC reads first. They help macOS understand your hardware. |
| EFI partition | A small hidden area on a drive that holds start-up files. |
| Ethernet | Internet through a cable. |
| FileVault | macOS' lock for your drive. |
| Firmware | Software stored inside a part, such as the BIOS or an SSD. |
| Framebuffer, platform ID | A setting that tells macOS which screen sockets your built-in graphics have. |
| GPT, GUID Partition Map | The modern table of contents of a drive. macOS needs it. |
| Hackintosh | A nickname for a PC that runs macOS. |
| HeliPort | A small free app that connects to Wi-Fi when the normal Wi-Fi menu can't. |
| iGPU, built-in graphics | Graphics that are part of the processor. |
| Intel RST, RAID | Ways of combining or speeding up drives. macOS can't see drives in these modes. |
| Intel VMD | A drive mode made for business PCs. macOS can't see any drive behind it. |
| IOMMU, VT-d | A feature that keeps devices apart, mostly for virtual machines. |
| Kernel panic | macOS' word for a crash that needs a restart. |
| Kext | macOS' word for a driver. |
| Mac model, SMBIOS | macOS only starts on something that looks like a Mac. We tell it which model your PC resembles most. |
| macOS Recovery | A small version of macOS that can erase drives and download the full system. It's what your stick starts. |
| MLB, ROM, UUID | Parts of the Mac identity we create for your PC. |
| NVMe, SSD, SATA | Kinds of drives and how they connect. An SSD has no moving parts. |
| NVRAM | A little memory that keeps start-up settings while the PC is off. |
| NVRAM reset | Clears those settings. Only do this when the help finder says so. |
| OpenCore Legacy Patcher, root patching | A tool that changes macOS itself to bring back old drivers. It lowers protection and has to be repeated after updates. We don't use it. |
| Partition | One drive split into sections. |
| Picker, start-up menu | The screen with icons where you choose what to start. |
| Quirk | A switch for one small fix. |
| Resizable BAR, Smart Access Memory | A speed feature for games. macOS can't use it. |
| Secure Boot | A lock that only lets approved systems start. It has to be off for your stick to work. |
| Serial number | The number that names one Mac. We make one up for your PC and help you check that nobody owns it. |
| SIP | macOS' own protection for its system files. We leave it on. |
| Thunderbolt | A very fast socket for docks and drives. |
| TPM | A security chip that Windows uses. Leave it on. |
| USB map | A list of the USB sockets you use, because macOS allows only 15 for each controller. |
| Verbose mode | The white text at the start. It helps find problems. |

### 4.5 Post-install checklist

Shown on the phone and in the app. Only relevant items appear. The order matters.

| ID | Item | Text | If it fails |
|---|---|---|---|
| P01 | Internet | "Open Safari and visit a page." | `NET_*` advice in 04. HeliPort for Intel Wi-Fi: "Your Wi-Fi uses a small app called HeliPort. We put the link here." |
| P02 | Picture | "Move a window. Is it smooth, and is the bar at the bottom see-through?" | H09, V-04 |
| P03 | Sound | "Play something. Try speakers, then headphones." | "Try the next sound setting" (V-06) |
| P04 | USB | "Try the sockets you use." | S11, if Windows is still there |
| P05 | Sleep | "Choose Sleep from the Apple menu. Wait a minute. Press a key." | Note only in version 1: "Some PCs can't wake up properly. Turn off sleep in System Settings for now." |
| P06 | Your Mac's number | "Before you sign in to an Apple Account, check that the number we made up isn't someone's Mac." Uses 03, section 3.11: copy button, Apple's page, then the user picks the answer they saw. **"Unable to check" is the good answer.** | New number, build again |
| P07 | Apple Account | "Signing in works for many people, but nobody can promise it. iMessage and FaceTime may not work. New accounts often fail, and Apple can lock an account. Don't risk one you can't lose." VERIFIED (DOR-ISVC) | "Only Apple can unlock an account." |
| P08 | Streaming video | "If a video stays black in Safari, try another browser." VERIFIED (DOR-DRM): built-in Intel graphics alone lack what Safari needs; Firefox and Chrome-based browsers work | Information |
| P09 | Keep the stick | See below | |
| P10 | Tidy the start | "Turn off the white text." Switches 05 from `Install` to `Daily` | Go back to `Install` |
| P11 | Backups | "Set up Time Machine with a spare drive." | |
| P12 | Updates | "Wait a week or two before a big update. Make a backup, and have your stick ready." Backup, spare stick and checking for known problems first: VERIFIED as advice (DOR-UPD). Waiting: DESIGN | Stick starts the old setup |
| P13 | Security back in Windows | "If you play games that need Secure Boot, turn it on in the BIOS when you use Windows, and off again for macOS." | |

**P06 warning for implementers.** The three answers are easy to mix up. Dortania's text says the first answer, that coverage cannot be checked, is the wanted one. VERIFIED by reading the page source. An automatic page summary used during this work reported the opposite. Test this copy with real users.

**P09 Start without the stick.** After installing, the stick is still needed at each start. Version 1 text:

> **Keep your stick in the PC**
> It works like a key. This PC needs it each time it starts macOS. Without it, Windows starts as before, or nothing starts if macOS is your only system. Make a spare, because sticks wear out.
>
> **Got it**
> Make a spare stick

Copying the start-up files to an internal drive is outside version 1, because spec 07 rules out writing to internal drives until there is a separate safety review. When it is designed (S24), these are the least guards:

- the target is the drive recorded in `DriveCard`, chosen again by the user;
- its EFI partition holds no `EFI/Microsoft` folder and no other system's start-up files;
- the partition is backed up first, files are read back, and Windows' own EFI partition is never touched;
- the stick keeps working as a spare key.

### 4.6 Icons, illustrations and motion

**One idea: a desk with your PC on it.** The scene follows the real state. It is never decoration that says something untrue: a part lights up only when the event arrives.

Custom icon set, one grid (24 px), one stroke, one filled shape. About 40 icons:

- Parts: processor, graphics, built-in graphics, laptop screen, storage, network cable, Wi-Fi, Bluetooth, sound, USB socket, USB stick, touchpad, keyboard, webcam, battery.
- States: works, works with limits, won't work, not sure, waiting, busy, done. Each state has its **own shape**, not only a colour.
- Actions: check, choose, build, erase, restart, print, phone, copy, open in browser, details, back, help.
- Ideas: safe, time, licence, backup, key (BitLocker), BIOS, Windows drive, macOS drive, way back.

Do not use Apple's logo, Finder face, system wallpapers or San Francisco symbols. Do not use the Windows logo. Use the words.

| Screen | Illustration and what it tells the user | Motion | With reduced motion |
|---|---|---|---|
| S01 | Desk, dark PC: nothing has happened yet | Lamp on, 600 ms, once | Lamp already on |
| S03 | Open PC, parts by name | Part lights on its event, 250 ms | Changes at once |
| S04 | PC with lit, outlined and dark parts | None | Same |
| S05 | Exact place to change: BIOS sketch or socket | Plug moves once, 900 ms, replay button | Two still pictures, "Now" and "Change to" |
| S06 | None. Text comes first | None | Same |
| S07 | Drive cards; chosen one gets a "macOS" tag, Windows drive a "Windows" tag | Tag slides on, 200 ms | Appears |
| S08 | Small landscape per release | Picture fades, 200 ms | Appears |
| S09 | PC to router to cloud, broken link shown at the real gap | Link closes when solved, 300 ms | Appears |
| S11 | Sockets, front and back | Socket fills on event, 200 ms | Appears |
| S13 | Tiles join a folder | One tile per finished group | Tiles appear |
| S14 | Socket and stick | None | Same |
| S15 | Stick with its files | None. Danger is never playful | Same |
| S16 | Stick fills with real progress, then a stamped tick | Follows data; tick 300 ms | Bar only |
| S17 | A key and a second drive: a way home | None | Same |
| S18 | Phone next to PC | None | Same |
| G2 | Neutral BIOS sketch with the word to find highlighted | None | Same |
| G4 | The start-up menu with the right entry ringed | None | Same |
| G5 | White text with a caption "This is normal" | None. No imitation of rushing text | Same |
| G7 | Disk Utility sketch, the top line ringed | None | Same |
| S22 | One picture per symptom | None | Same |
| S25 | Same desk, morning, screen on | One celebration, 1.5 s | Still picture |

Motion rules: standard changes take 150 to 300 ms. Nothing blocks input. Nothing loops for more than 5 seconds next to text unless it shows real work, and then it can be paused. VERIFIED (WCAG 2.2.2). Never more than three flashes in a second. VERIFIED (WCAG 2.3.1). Screen changes slide 12 px in the travel direction and fade. No parallax and no bounce on errors.

Pictures of BIOS, start-up menu and Disk Utility are our own simplified drawings with the real label words. Do not ship screenshots of makers' or Apple's software without permission.

### 4.7 Accessibility

Target: WCAG 2.2 level AA for the app, the phone page and the printed guide.

| Area | Rule |
|---|---|
| Contrast | Text at least 4.5:1, large text 3:1, icons, borders and focus 3:1. VERIFIED (WCAG 1.4.3, 1.4.11). Test both themes in CI |
| Colour | Every state has a word and a shape |
| Keyboard | Everything reachable. Visible focus ring of at least 2 px. Focus order follows reading order. Arrow keys within choice groups. No traps. Focus is not hidden by the bottom bar (WCAG 2.4.11) |
| Focus on arrival | Move to the title of the new screen. In S15, to "Keep my files" |
| Targets | At least 24 x 24 px (VERIFIED, WCAG 2.5.8). We use 40 px high buttons |
| Pointer | No action needs dragging, holding or hovering. WCAG 2.5.7 for dragging |
| Screen readers | Windows UI Automation names, roles and states on all controls. Scenes have one text alternative that gives the state, for example "Graphics found, 2 of 6 parts checked". Decorative parts are hidden |
| Announcements | Polite: each finished step, and progress at 25, 50, 75 and 100%. Urgent: errors only. Never read every percent |
| Reduced motion | Follow the system. Windows: `SystemParametersInfoW` with `SPI_GETCLIENTAREAANIMATION`. VERIFIED (MS-SPI). Also a switch in our settings |
| High contrast | Use system colours. Scenes become outlines. States stay visible |
| Text size | Works at 200% system text. Long German-style labels wrap, never cut off |
| Time | No screen times out |
| Errors | Say in text which field and why (WCAG 3.3.1) |
| Reading | Aim for reading age 12. One idea per sentence. Lists over paragraphs |
| Language | All strings in the catalogue from day one. Dates, sizes and numbers by locale. Right-to-left layout must be possible |
| Phone guide | Same rules. Works at 320 px width. Large tick boxes. Pictures have text alternatives |

Outside our app:

- A PC's BIOS usually has no screen reader. Say so on S18 when a screen reader is running: "The BIOS can't be read aloud. You may need someone who can see the screen for about 15 minutes."
- OpenCore has its own spoken menu (`PickerAudioAssist`, switched with Command+F5) and a setting for less motion. VERIFIED (OCC). It needs sound to work before macOS starts, so it is planned for later, except the reduced motion setting, which we should set from the user's preference now.
- macOS setup has VoiceOver. In the guide: "Press Command+F5 to have the screen read to you. On a PC keyboard, Command is the Windows key."

## 5. Failure cases

Codes from other specs keep their codes. Their texts live in the shared catalogue and are checked against 3.12. This section adds what those specs do not cover, and gives every dead end a page.

### 5.1 Where other specs' codes appear

| Codes | Screen | Main action |
|---|---|---|
| 01 E01, E02, E03 | instead of S04 | Close; Close; **How to start Windows directly** |
| 01 E04 | S03 | **Try again** |
| 01 E05, E06, W10 | S03 | **Check again** |
| 02 blockers | S04, S05 | from the outcome |
| 02 warnings | S08 card text, S12 list | none |
| 03 `NoUsableGpu`, `NoNativeModel` | should not reach the user, because 02 decides first; if it does, S08 | **Choose another macOS** |
| 04 Stop codes, 05 E-05 to E-12, 06 M codes | S13 | **Try again** if it can help, else **Save a report** |
| 04 `WIFI_*`, `NET_*` | S09 | S09 table |
| 05 N-01, N-02, N-04 | S19 | part of the checklist |
| 05 N-05, N-07, 04 `AUDIO_*` | S08 card, S12 list, P03 | none |
| 05 variants | S22 | **Update my stick** |

### 5.2 Dead ends

A dead end always has: the reason, that it is not the user's fault, what would change the answer, and one main action. "Nothing on this PC was changed" is on every page.

| ID | When | Title | Body | Main action |
|---|---|---|---|---|
| D01 | No supported graphics, desktop | "macOS can't use this graphics card" | "Apple never made a driver for {gpu}, so the screen would stay black. No setting can fix that. A supported card would. Ones that work include Radeon RX 6600, RX 6600 XT, RX 6800 and RX 6900 XT. Before you buy: macOS Tahoe is the last version for PCs, so it may not be worth it." | **Save this result** |
| D02 | No supported graphics, laptop | "macOS can't use this laptop's graphics" | "Apple never made a driver for {gpu}, and laptop graphics can't be swapped. This laptop can't run macOS well, whatever settings are used." | **Close** |
| D03 | `LaptopPanelGpuUnsupported` | "This laptop's screen won't work in macOS" | spec 02 text | **Close** |
| D04 | Unknown device | "We don't know this graphics part yet" | "{id} isn't in our list. That doesn't mean it can't work, but we won't guess. You can save a report to help us add it." | **Save a report** |
| D05 | `CpuTooOld`, `CpuNotSupported` | spec 02 text | spec 02 text | **Close** |
| D06 | VMD cannot be switched off | "This PC won't let macOS see its drive" | "Your PC keeps its drive in a mode called Intel VMD, and there's no setting to turn it off. We looked for ways around it and found none that are safe. An update to your BIOS sometimes adds the setting." | **Open the maker's support page** |
| D07 | `NoUsableDisk` | "macOS can't use this drive" | "{disk} is known to crash macOS. Another internal SSD would fix this. Your files here are fine." | **Save this result** |
| D08 | Legacy Windows installation | "Your PC starts in an older mode" | "macOS needs the newer mode, called UEFI. If you switch now, Windows won't start, because it was installed in the old one. Converting Windows is a separate job that we don't cover." | **Stop here** |
| D09 | No network in macOS | "Your PC would be offline in macOS" | "The installer downloads macOS, so it needs a connection that macOS understands. A USB network adapter made for Mac solves this." | **Save and come back later** |
| D10 | ARM or 32-bit PC, or a real Mac | 01 texts | | **Close** |
| D11 | Surface, workstation, legacy or other class outside version 1 | "We don't support this kind of PC yet" | "It might be able to run macOS, but we haven't tested settings for it, and a wrong setting can stop it from starting. We'd rather say no than guess." | **Save this result** |

D01 card names VERIFIED (DOR-GPU). The list must come from spec 02's rule data for the chosen release, not from this text. RX 6500 XT, RX 6400, RX 7000 and newer do not work, so always add: "Check the exact name. RX 6500 XT and RX 7600 don't work." VERIFIED for these (DOR-GPU).

D02 must not say "try an external graphics box".

### 5.3 Download and stick problems

Spec 07, section 8, owns these codes and texts. This table adds the screen, the main action and what a beginner needs beyond the message.

| 07 code | Screen | Main action | Extra help under "What can I do?" |
|---|---|---|---|
| `DL-OFFLINE` | S13 | **Try again** | "Checking your PC works without internet. Only building needs it." |
| `DL-PORTAL` | S13 | **Try again** | "Hotel, school and office networks often do this. A phone hotspot works for this step, but not for installing macOS." |
| `DL-BUSY` | S13 | **Try again** | "This isn't your fault. We'll try again by ourselves in {time}." Wait and retry automatically, show the time |
| `DL-GONE` | S13 | **Check for updates** | "This is ours to fix." |
| `DL-HASH`, `DL-UNPACK` | S13 | **Download again** | After the second time: "Try a different network, and send us a report." |
| `DL-TLS`, `DL-SPACE`, `DL-APPUPDATE` | S13 | from 07 | |
| `BD-MISSING`, `BD-CHECK` | S13 | **Try again**, **Save a report** | "Nothing on your PC was changed." |
| `RC-APPLE` | S13 | **Try again** | "Your start-up files are finished and saved. Only Apple's part is missing." |
| `RC-SIGNATURE` | S13 | **Download again** | |
| `US-NONE`, `US-REPLUG`, `US-SMALL`, `US-LARGE`, `US-READONLY`, `US-ENCRYPTED`, `US-IMPORTANT`, `US-UNSUPPORTED` | S14 | **Look again** | Never offer a way round |
| `US-BUSY`, `US-UACNO` | S16 | **Try again** | "Close File Explorer windows that show the stick." Never advise switching security software off |
| `US-PERMISSION` | S16 | **Save the files instead** | "This PC may belong to a company or school." |
| `US-CHANGED`, `US-FORMAT`, `US-REMOVED`, `US-INTERRUPTED` | S14 | **Start again** | Always say in the title that the stick is not ready |
| `US-VERIFY` | S14 | **Pick another stick** | "Sticks wear out. This happens." |

### 5.4 Our own crash

"**{app} had to stop.** This is a problem in our app. {Nothing on your PC was changed. | Your stick isn't finished, so don't use it yet.}" Choose the second sentence from the last saved stage. Main action: **Start again where I was**. Secondary: "Save a report".

## 6. Decisions

### 6.1 The user decides

| Decision | Screen | Safe default |
|---|---|---|
| Go on despite Apple's licence and the risks | S06 | Not ticked |
| Which drive macOS gets | S07 | None selected |
| Give up Windows | S07 | Keep Windows and stop |
| macOS version | S08 | Suggested one |
| Internet plan | S09 | Cable |
| Answers only a person can see (laptop or desktop, screen socket) | S10 | None, or "I don't know" |
| USB port check | S11 | Do it if recommended |
| Which stick, and erase it | S14, S15 | None; keep files |
| BitLocker key saved | S17 | None selected |
| When to restart | S20 | Not until pressed |
| Every BIOS change | G2 | We never change the BIOS |
| Which symptom fits | S22 | None |
| Sign in to an Apple Account | P07 | Later |
| Share a report | 3.13 | No |

### 6.2 We decide

Everything the reference asks about that a beginner cannot judge: Mac model, ACPI patches, drivers, sound layout, graphics driver choice, which Wi-Fi card, number of saved networks, UEFI or old mode, forcing drivers to load, root patching (never), boot arguments. See 9.1 for the full list of prompts and what happens to each.

### 6.3 Advanced mode

Off. Found in Settings, not on the main path. Turning it on shows: "These settings are for people who know OpenCore. A wrong one can stop macOS from starting." It adds panels described in 03, 04 and 05. It never removes S06, S15, S17 or the final safety check.

## 7. Test cases

### 7.1 Journeys

| ID | Input | Expected |
|---|---|---|
| J01 | i5-10400, RX 6600, one NVMe with Windows, second empty SSD, Realtek cable plugged in, 12 ports per controller | S01, S03, S04 Ready, S06, S07, S08 (Sequoia first), S09 skipped, no S10, no S11, S12 to S20. Must items B01 (if on) and B02; B04 as Good |
| J02 | J01 with one drive only | S07 second page. "Keep Windows and stop here" is main. After "Erase Windows later", S11 is offered although ports are 12 |
| J03 | Laptop i7-1165G7, Iris Xe only | S04 with D02. No later stage reachable |
| J04 | Desktop with RTX 4070 and no usable built-in graphics | D01. Text names RX 6600 and warns about RX 6500 XT and RX 7600 |
| J05 | Laptop i7-10750H, UHD 630 drives the panel, GTX 1650 | S04 "with limits". Limit: "Your NVIDIA graphics won't be used." S06 onwards works |
| J06 | VMD on, drive model known, Windows on it | S04 "One thing to sort out", S05 explains, stick is built first, S17 is shown, B03 in the one BIOS list with the Windows warning |
| J07 | VMD on, "I can't find it" twice | Names, then BIOS update, then D06 |
| J08 | MediaTek Wi-Fi, no cable socket | S09 "Nothing works". Main action never says Wi-Fi or tethering will work |
| J09 | Intel AX200 and cable socket without cable, Sequoia | S09 "Connect a network cable". P01 mentions HeliPort |
| J10 | Two identical 1 TB drives | `look_alike` true. S07 and G7 show the unplug text |
| J11 | Drives of 1000 GB and 960 GB | Difference 4%: `look_alike` true |
| J12 | Drives of 1000 GB and 500 GB | `look_alike` false |
| J13 | App killed at 40% of S16 | Next start: `US-INTERRUPTED`, then S14. Stick not offered as ready |
| J14 | Restart from S20, start app again | Opens S21 |
| J15 | GPU changed between sessions | Release, answers and build cleared, notice shown, identity kept |
| J16 | Windows in legacy mode | D08. No build |
| J17 | Network returns 429 with `Retry-After: 120` | `DL-BUSY` with "in 2 minutes", retry by itself. No raw code outside Details |
| J18 | macOS installed, app in Windows on another drive | S23 shows P09 "Keep your stick in the PC". No action offers to write to an internal drive |
| J19 | Tahoe chosen, Realtek sound | S08 card and S12 say built-in sound won't work |
| J20 | User presses only Enter from S01 | Stops at S06, because the box is not ticked. Nothing is downloaded or erased |
| J21 | Symptom: last line contains `EXITBS:START` | H05, V-01 on the stick, attempt recorded. Second visit offers V-02, not V-01 |
| J22 | P06, user picks "It shows a Mac or a purchase date" | Number rejected, new one made, stick rebuilt, check asked again |

### 7.2 Guide

| ID | Input | Expected |
|---|---|---|
| GT01 | J01 bundle | URL at most 300 characters. Decoding gives the same steps |
| GT02 | Any bundle | Search of payload, print file and stick file finds no serial, MLB, UUID, MAC address, network name, user name |
| GT03 | Open guide page, record network traffic | One page load, no request containing the payload, no later requests |
| GT04 | Offline after first load | Guide still opens |
| GT05 | Payload with unknown schema version | "This guide was made by a newer version. Open it from the stick or print it again." |
| GT06 | Damaged payload | General guide without PC details, clearly labelled |

### 7.3 Automatic checks in CI

1. Every `ScreenSpec` has one primary action and at most two secondary ones.
2. No main-path string contains a word from the "Do not use" column, or: ACPI, DSDT, SSDT, kext, SMBIOS, plist, NVRAM, SIP, EFI, GPU, boot. Allowed list: labels the user must find on screen.
3. Titles at most 8 words, bodies at most 45 words, except S06, S17, G7.
4. Every code from specs 01 to 07 has a catalogue entry, a screen and a main action.
5. Every glossary term used exists. No entry uses an unexplained term.
6. Contrast of all colour pairs in both themes.
7. Keyboard-only run of J01. Screen reader names present on all controls.
8. With reduced motion on, no animation longer than 0 ms except progress bars.
9. Each screen at 200% text and 880 x 600 has a visible main action.
10. S15: Enter right after opening does not erase, for empty and used sticks.

### 7.4 With people

Before the first release, watch at least five people who have never opened a BIOS. Pass marks: all can say what will be erased before S15 and G7; all can say that Apple does not allow this after S06; at least four of five find the right entry in a mock start-up menu; nobody picks "purchase date" as the good answer in P06.

## 8. Version 1 scope and later

**Version 1**

- Windows app. All screens above. English.
- Installation on its own internal drive, or replacing Windows.
- Phone guide, print, stick copy.
- Help finder H01 to H16 with 05's variants.
- USB port check in Windows.
- After installing, the stick stays in the PC. No writing to internal drives.
- Full keyboard, screen reader, high contrast and reduced motion support.

**Later**

- S24, starting without the stick, after its own safety review.
- Linux app, then a macOS edition that finishes setup and updates start-up files.
- Installing next to Windows on one drive.
- Guided preparation of Windows for a drive mode change.
- Reading the last start from the stick to suggest a symptom.
- Photo of the last line, read on the user's device.
- Spoken start-up menu. Translations. Buying advice. Phone tethering, once tested.

**Never**

- Telemetry without asking. Installing without S06. Automatic posting. Selling or bundling macOS. Tools that write to BIOS memory.

## 9. Provenance

### 9.1 OpCore Simplify (BSD 3-Clause, Copyright (c) 2024 lzhoang2601)

Commit `14a09b815a2125b6ac080542338a1117759098b8`. Used to study the flow and prompts. No text or code was copied.

| Behaviour or prompt | Location | What we do |
|---|---|---|
| Main menu of six numbered items | `OpCore-Simplify.py:344-377` | Fixed journey, 3.1 |
| Choose or export hardware report | `OpCore-Simplify.py:36-109` | Own scan. Import only in S02 |
| OCLP risk notice, yes or no | `OpCore-Simplify.py:111-136` | Never offered in version 1 |
| macOS version by Darwin number | `OpCore-Simplify.py:138-179` | Cards by name, S08 |
| Build progress, five steps | `OpCore-Simplify.py:181-296` | S13 with real progress |
| BIOS requirement rules | `OpCore-Simplify.py:298-316` | Extended in 4.2 |
| Manual USB mapping instructions | `OpCore-Simplify.py:318-342` | S11. No port limit patch |
| Raw traceback on errors | `OpCore-Simplify.py:448-456` | 5.4 |
| Blockers that end the program: CPU, GPU, storage missing, VMD, NVMe | `Scripts/compatibility_checker.py:93-100, 106-114, 237-244, 330-338, 353-360, 379-387` | S04, S05, 5.2 |
| Build for UEFI? | `Scripts/hardware_customizer.py:30-47` | Decided. D08 |
| Choose a GPU combination, or a Wi-Fi or Bluetooth device | `Scripts/hardware_customizer.py:117-297` | Decided by 02 |
| Intel Wi-Fi driver | `Scripts/kext_maestro.py:258` | Decided by 04 |
| AMD GPU driver, experimental driver notices, fingerprint notice | `Scripts/kext_maestro.py:394, 423, 438, 473` | Decided by 04 |
| Force unsupported drivers | `Scripts/kext_maestro.py:741-778` | Never |
| Driver list by number | `Scripts/kext_maestro.py:781-888` | "See every setting", read-only |
| ACPI folder and patch list by number | `Scripts/acpi_guru.py:3212-3224, 3313-3348` | Decided by 06 |
| Mac model list | `Scripts/smbios.py:163-235` | Decided by 03 |
| Audio layout, random default | `Scripts/config_prodigy.py:278-323` | Decided by 04 and 05, then P03 |
| Saved Wi-Fi networks, number to read, passwords on screen | `Scripts/wifi_profile_extractor.py:105-187, 288-350` | S09. One network at most, never shown |
| Update check before start | `updater.py:191-275` | Quiet check, never blocks |
| Feature and support statements | `README.md` | Not repeated. 02 decides |

Issue tracker themes: `github.com/lzhoang2801/OpCore-Simplify/issues`, numbers in 1.2. We cite the numbers only and copy no user content.

### 9.2 Sources

| Tag | Source |
|---|---|
| APPLE-SLA | Apple macOS licence agreements, Tahoe 26 and Sequoia, sections 2A, 2B, 2J (`apple.com/legal/sla/docs/macOSTahoe.pdf`, `macOSSequoia.pdf`), read as text |
| APPLE-REINSTALL | `support.apple.com/en-us/102655` |
| APPLE-DU | Disk Utility User Guide, erase and reformat a storage device |
| APPLE-27 | macOS 27 needs Apple silicon: MacRumors, TechRadar and others, June 2026. Press, not Apple's own page |
| DOR-PRE, DOR-WIN, DOR-INST, DOR-PROC | OpenCore Install Guide: prerequisites, Windows installer, creating the USB, installation process |
| DOR-BIOS | Same, Comet Lake desktop, "Intel BIOS settings". Other generations not re-read for this spec |
| DOR-ZEN | Same, AMD Zen, "AMD BIOS settings" |
| DOR-KERNEL, DOR-USER | Same, troubleshooting: kernel issues, userspace issues |
| DOR-USB, DOR-ISVC, DOR-DRM, DOR-UPD, DOR-HDD | OpenCore Post-Install: USB mapping, iServices, DRM, updating, moving off the USB |
| DOR-MB | OpenCore Multiboot, same disk |
| DOR-GPU | GPU Buyers Guide, AMD |
| OCC | OpenCorePkg `Docs/Configuration.tex`: `.contentDetails`, `PickerAudioAssist`, reduced motion attribute, `Timeout`, `XhciPortLimit` |
| UTB | USBToolBox tool README |
| MS-BL | Microsoft Learn: BitLocker FAQ, BitLocker recovery overview |
| MS-KEY | Microsoft Support: find your BitLocker recovery key |
| MS-SHUTDOWN, MS-SPI | Microsoft Learn: `shutdown`, `SystemParametersInfoW` |
| DELL | Dell articles 000216532 and 000124714. The first page refused our request, so both were read through search extracts only |
| EA | EA: Battlefield 6 Secure Boot information, through a search extract |
| WCAG | W3C WCAG 2.2 quick reference |

Several pages were read through a summarising tool, not as raw text: the OpenCore issues list, prerequisites, USB mapping, updating, same-disk installs, and the Apple and Microsoft support pages. These were read as source text: Dortania's iServices, DRM, moving off the USB, installation, installer, Windows installer, Comet Lake and Zen BIOS lists, the kernel and userspace entries quoted here, and the OpenCore manual. Because one summary was wrong (P06), re-read any page here before treating its detail as final.

### 9.3 Where a source looks wrong or risky for beginners

| Point | Why |
|---|---|
| Reference: turn on the port limit patch above 15 ports | OpenCore advises against it, and Dortania reports restarts in a loop from macOS 11.3. VERIFIED |
| Reference: VMD message tells the user to switch it off, with no warning about Windows | Windows may not start. VERIFIED (DELL) |
| Reference: BIOS advice comes after the build and omits SATA mode, CFG Lock, Fast Boot and BitLocker | The user finds out when it fails |
| Reference: only checks VMD on controllers that list drives | See 02, 4.1 |
| Reference: continues without AMD patches if their download fails | See 05, E-12. The result cannot start |
| Reference: "random" default audio layout | Two people with the same PC get different results |
| Dortania: disable Intel Platform Trust | Can trigger BitLocker recovery and affects Windows 11. We leave it out |
| Dortania: the EFI partition can be wiped when moving OpenCore | Removes other systems' start-up files on a shared drive |
| Dortania: the DRM note that Firefox and Chrome-based browsers work | Page may be old. Test P08 before relying on it |
| Specs 01 and 02: "change the setting, then scan again" for VMD | May leave the user without a working PC. See 3.7 |
| Spec 04: iPhone by cable as an alternative | Marked unconfirmed there. Not shown until tested |

## 10. Open questions

| ID | Question |
|---|---|
| Q-01 | Section 2J of Apple's licence also forbids enabling others to install macOS on other computers. The project should take legal advice on this, on downloading Apple's recovery for the user, and on the wording of S06 |
| Q-02 | Will 01 and 02 accept building while a drive mode change is still pending (3.7)? Can Windows show the model of a drive behind VMD without extra rights? |
| Q-03 | Who hosts the phone guide, on which address, and who keeps it running for years? Printing must stay a full replacement |
| Q-04 | How does a user without Windows change anything on the stick, such as fixing sound (P03) or turning off the white text (P10)? They need another computer, or a small signed macOS helper. This may be needed in version 1. Starting without the stick needs its own spec (07, 12.3) |
| Q-15 | Will 07 add `.contentDetails` and `START HERE.html` to the stick, and allow the app to read a saved journey from it on another computer? |
| Q-16 | S15 asks people to type a word when the stick has files (07, U6). Is that too hard for some users? Test it in 7.4 |
| Q-05 | Start-up menu time-out during installation (05 Q-08). Our request is in 4.3 |
| Q-06 | Does macOS' Disk Utility show drive names that match what Windows reports, for NVMe and SATA drives of common makers? |
| Q-07 | Does `shutdown /r /fw` work for standard users? What happens on PCs whose firmware lacks the feature? |
| Q-08 | Which time limits in 3.9 are right? Collect from real installs on at least ten PCs |
| Q-09 | Confirm each maker's keys in 4.2 on its own support pages |
| Q-10 | Does returning VMD or RAID to its old value always bring Windows back? Test on Dell, HP, Lenovo and ASUS |
| Q-11 | Is FileVault safe with our settings on macOS 13 to 15? If yes, change "Not now" in G10. Skipping it leaves the drive unencrypted, and we should say so |
| Q-12 | Specs 02 and 05 differ on Tahoe: a normal choice when the status is `Works`, or a preview without built-in sound. The beginner needs one label |
| Q-13 | Interface toolkit. The plan says Tauri, while the project also has a native Slint trial and 07 assumes a web view. Section 3.14 must be met either way, and screen reader support of the choice must be proven first |
| Q-14 | Is "{app}" allowed to use "macOS" in its text and landscape art in the way planned? Trademark check |
