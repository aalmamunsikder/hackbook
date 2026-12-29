//! The English wording of the errors and steps of this crate, in the same form as in
//! `hackbook-compat`. An error or a [`crate::Summary`] can also bring a message of the crates
//! below. `acpi`, `kexts`, `config`, `fetch` and `build` have no texts of their own, so all
//! their messages are here too. The keys `compat.*` and `smbios.*` have their texts in those
//! crates.
//!
//! Each text has three parts: a short title, what it means, and what to do next. The next
//! step is empty when there is nothing to do. Words in braces are filled from the message.
//! The app may bring its own wording or another language; the keys stay the same.

use hackbook_types::{Message, MessageKey};

/// One text with its gaps still open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    pub key: &'static str,
    pub title: &'static str,
    pub body: &'static str,
    /// The one next step. Empty if the user has nothing to do.
    pub next: &'static str,
}

/// A text that is ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filled {
    pub title: String,
    pub body: String,
    pub next: String,
}

/// `None` for a key of `hackbook-compat` or `hackbook-smbios`, and for the reasons of single
/// decisions such as `acpi.reason.*`.
pub fn text(key: &MessageKey) -> Option<&'static Text> {
    TEXTS.iter().find(|text| text.key == key.as_str())
}

/// The text of a message, with its gaps filled.
pub fn fill(message: &Message) -> Option<Filled> {
    let text = text(&message.key)?;
    // Goes through the text once, so a device name with braces cannot open a new gap.
    let fill = |template: &str| {
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some((before, after)) = rest.split_once('{') {
            out.push_str(before);
            let Some((name, tail)) = after.split_once('}') else {
                rest = after;
                break;
            };
            out.push_str(message.args.get(name).map_or("?", String::as_str));
            rest = tail;
        }
        out.push_str(rest);
        out
    };
    Some(Filled { title: fill(text.title), body: fill(text.body), next: fill(text.next) })
}

const fn t(key: &'static str, title: &'static str, body: &'static str, next: &'static str) -> Text {
    Text { key, title, body, next }
}

pub const TEXTS: &[Text] = &[
    // --- the steps, for the progress list ----------------------------
    t(
        "prepare.step.choices",
        "Checking your choices",
        "We make sure that everything you picked goes together.",
        "",
    ),
    t(
        "prepare.step.macModel",
        "Choosing a Mac model",
        "We pick the Mac that is most like your PC.",
        "",
    ),
    t(
        "prepare.step.pcTables",
        "Reading how your PC is built",
        "Your PC describes its own parts to the system. We read that description.",
        "",
    ),
    t(
        "prepare.step.acpi",
        "Planning small corrections for your PC",
        "macOS expects some parts to be described in another way.",
        "",
    ),
    t(
        "prepare.step.kexts",
        "Choosing drivers",
        "We look for a driver for each part that needs one.",
        "",
    ),
    t(
        "prepare.step.amdPatches",
        "Reading the changes for AMD processors",
        "Apple never made a Mac with an AMD processor, so macOS needs some help here.",
        "",
    ),
    t(
        "prepare.step.config",
        "Writing the settings",
        "All decisions go into one settings file.",
        "",
    ),
    t(
        "prepare.step.planCheck",
        "Checking the plan",
        "We make sure that nothing is missing.",
        "",
    ),
    t(
        "prepare.step.folder",
        "Checking the folder",
        "We look at the place for the finished files.",
        "",
    ),
    t(
        "prepare.step.download",
        "Downloading",
        "We get the files from their makers and compare each one with our list.",
        "",
    ),
    t(
        "prepare.step.unpack",
        "Unpacking",
        "We take the needed files out of the downloads.",
        "",
    ),
    t(
        "prepare.step.checkDownloads",
        "Checking the downloads",
        "We make sure that the drivers are the ones in the plan.",
        "",
    ),
    t(
        "prepare.step.buildStart",
        "Getting ready",
        "We check the plan and the free space.",
        "",
    ),
    t(
        "prepare.step.buildFiles",
        "Putting the files together",
        "We copy each file to its place.",
        "",
    ),
    t(
        "prepare.step.buildConfig",
        "Saving the settings",
        "We write the settings file.",
        "",
    ),
    t(
        "prepare.step.buildCheck",
        "Checking the result",
        "We read every file again.",
        "",
    ),
    t(
        "prepare.step.buildFinish",
        "Finishing",
        "This takes only a moment and cannot be stopped.",
        "",
    ),
    // --- what stops the user in this crate ---------------------------
    t(
        "prepare.notOffered",
        "Nobody has tested {release} on a PC like yours",
        "It may not start, or it may not work well. We make the files only if you know that and want to try it.",
        "Go back and confirm that you want to try it, or choose another macOS.",
    ),
    t(
        "prepare.neverOffered",
        "Hackbook does not set up {release} on this PC",
        "This macOS might run, but our support list says no for a PC like yours, so we do not make the files.",
        "Choose another macOS.",
    ),
    t(
        "prepare.otherIdentity",
        "The serial numbers belong to another Mac model",
        "Your plan now uses the model {model}. Serial numbers fit only the model that they were made for.",
        "Go back one step. The app then makes new ones.",
    ),
    t(
        "prepare.tablesNotRead",
        "We don't know enough about your PC yet",
        "Your PC keeps a description of its own parts, and we have not read it. We never guess what is in it.",
        "Check this PC again, and allow the app to read it.",
    ),
    t(
        "prepare.tablesNeedRights",
        "We need your permission to read one thing",
        "Your PC keeps a description of its own parts. Only an administrator may read it. We only read it and change nothing.",
        "Try again, and enter your password when your system asks for it.",
    ),
    t(
        "prepare.tablesNotInFolder",
        "This folder does not have what we need",
        "We looked for the files that describe a PC, and found none.",
        "Choose the folder that was saved on the PC for macOS.",
    ),
    t(
        "prepare.tablesTooLarge",
        "This does not look like the right folder",
        "The files in it are too many or too large to describe a PC.",
        "Choose the folder that was saved on the PC for macOS.",
    ),
    t(
        "prepare.tableFileNamed",
        "One file in the folder cannot be used",
        "The file for {file} is damaged, not complete, or cannot be opened. Without it we do not know enough about your PC.",
        "Copy the files from the PC again, or choose another folder.",
    ),
    t(
        "prepare.tableFile",
        "One file in the folder cannot be opened",
        "Its name ends in .aml, .dat or .bin, so it could be a part of the description of your PC.",
        "If it does not belong to the PC, move it out of the folder. If it does, copy it again.",
    ),
    t(
        "prepare.tablesNotReadable",
        "We could not read the description of your PC",
        "Your system reported an error while we read the files.",
        "Please try again.",
    ),
    t(
        "prepare.fileMissing",
        "A file is missing",
        "Your PC needs {file} to start macOS, and Hackbook does not have it yet. We stopped, because the PC would not start without it.",
        "Look for a newer version of Hackbook later.",
    ),
    t(
        "prepare.installerDriver",
        "The driver that reads the installer is missing",
        "macOS might run on this PC, but the installer comes in a format that the PC can't read by itself. Hackbook does not have the driver for it yet that fits your processor.",
        "Look for a newer version of Hackbook later.",
    ),
    t(
        "prepare.otherCatalogue",
        "There is a newer list of downloads",
        "The list changed after your plan was made. Both have to match.",
        "Please try again. The app then makes the plan with the new list.",
    ),
    t(
        "prepare.diskFull",
        "Your disk is full",
        "There is not enough space to unpack the downloads.",
        "Free some space and try again.",
    ),
    t(
        "prepare.temporaryFolder",
        "We can't unpack the downloads",
        "The folder of this app cannot be used at the moment.",
        "Close other windows of this app and try again.",
    ),
    t(
        "prepare.ourMistake",
        "Something went wrong on our side",
        "A check in this app found a mistake in our own plan, so it stopped. That is not the fault of your PC.",
        "Please send us the report so that we can correct it.",
    ),
    t(
        "prepare.cancelled",
        "Stopped",
        "You stopped the work. Finished downloads are kept, so the next try is quicker.",
        "Start again when you are ready.",
    ),
    t(
        "prepare.oldBiosMode",
        "Your PC starts in the old way",
        "OpenCore, the program that starts macOS, needs the modern way of starting, called UEFI. Your PC uses the older one now.",
        "Look for UEFI, CSM or Legacy in the settings of the PC (BIOS), and write down the old value first. If your system no longer starts after the change, change it back. This PC then needs a system that was installed in the new way before Hackbook can go on. If it starts, check the PC again.",
    ),
    t(
        "prepare.processorNotKnown",
        "We don't know this processor yet",
        "macOS might run on this PC, but the right settings depend on the processor, and we won't guess.",
        "Send us the report, and look for a newer version of Hackbook later.",
    ),
    t(
        "prepare.chipsetNotKnown",
        "We don't know this mainboard yet",
        "macOS might run on this PC, but the right settings depend on the main chip of the board, and we won't guess.",
        "Send us the report, and look for a newer version of Hackbook later.",
    ),
    t(
        "prepare.factMissing",
        "One fact about your PC is missing",
        "We can't choose the settings without the {fact}, and we won't guess.",
        "Please check this PC again.",
    ),
    t(
        "prepare.noGraphicsSettings",
        "Hackbook has no settings for your graphics yet",
        "macOS might be able to use {device}, but we don't know how to set it up.",
        "Choose another macOS, or look for a newer version of Hackbook later.",
    ),
    t(
        "prepare.deviceNotReached",
        "We can't reach one part of your PC",
        "The plan has to change or switch off {device}, but the scan does not say where it is connected.",
        "Please check this PC again.",
    ),
    t(
        "prepare.graphicsNotReady",
        "Hackbook can't set up your graphics for this macOS yet",
        "macOS might run on this PC, but the graphics need a special driver or setting that Hackbook does not have. Without it, the screen would stay black.",
        "Choose another macOS, or look for a newer version of Hackbook later.",
    ),
    t(
        "prepare.driverNotThere",
        "Hackbook does not have a driver that your PC needs",
        "macOS might run on this PC, but it needs a driver for the processor or for a drive, and we can't add it to this version.",
        "Choose another macOS, or look for a newer version of Hackbook later.",
    ),
    t(
        "prepare.driverCannotLoad",
        "A driver does not fit this macOS",
        "{name} cannot start with the version and settings that you chose.",
        "Go back and choose another macOS, or undo your changes to the drivers.",
    ),
    t(
        "prepare.amdPatches",
        "The changes for AMD processors are not ready",
        "macOS does not start on an AMD processor without them, and this version of Hackbook can't use the file that has them.",
        "Look for a newer version of Hackbook later.",
    ),
    t(
        "prepare.amdPatchesNotForThis",
        "Hackbook can't prepare this macOS for AMD processors yet",
        "macOS might run on this PC, but it needs changes for your processor, and we have none for this version.",
        "Choose another macOS, or look for a newer version of Hackbook later.",
    ),
    t(
        "prepare.networkPatches",
        "The changes for your network adapter are not ready",
        "Apple's driver does not take this adapter without them, and this version of Hackbook can't use the file that has them.",
        "Look for a newer version of Hackbook later, or take the adapter out.",
    ),
    t(
        "prepare.identityNotUsable",
        "The serial numbers cannot be used",
        "One of the saved values is missing or damaged.",
        "Go back one step and make new ones.",
    ),
    t(
        "prepare.variantDoesNotFit",
        "This alternative does not fit your PC",
        "The change that you want to try is made for other parts.",
        "Go back and choose another one.",
    ),
    t(
        "prepare.openCoreVersion",
        "The app and its downloads do not match",
        "This version of the app knows the settings of another version of the start program OpenCore.",
        "Update the app and try again.",
    ),
    // --- acpi: only what stops a plan --------------------------------
    t(
        "acpi.tablesNotRead",
        "The description of your PC is not complete",
        "Your PC keeps a description of its own parts. The main part of it is missing.",
        "Please check this PC again.",
    ),
    t(
        "acpi.tablesDamaged",
        "The description of your PC cannot be read",
        "Your PC keeps a description of its own parts. The copy that we have is damaged or not complete.",
        "Please check this PC again.",
    ),
    t(
        "acpi.ownResultWrong",
        "Something went wrong on our side",
        "A check in this app found a mistake in a correction for your PC, so it stopped.",
        "Please send us the report so that we can correct it.",
    ),
    t(
        "acpi.otherComputer",
        "These files come from another PC",
        "The saved description does not fit the PC that you scanned. Files for the wrong PC would not start.",
        "Choose the folder that was saved on the PC for macOS.",
    ),
    t(
        "acpi.alreadyPatched",
        "Your PC was started through OpenCore",
        "OpenCore changes how the PC describes itself. We need to see it without those changes.",
        "Restart the PC, choose your usual system in its own start menu, and check this PC again.",
    ),
    t(
        "acpi.confirmDirectStart",
        "How was this PC started?",
        "If it was started through OpenCore, we would see a changed description of it. The scan does not say.",
        "Go back and answer the question about the last start.",
    ),
    t(
        "acpi.processorNotKnown",
        "We don't know this processor yet",
        "macOS might run on this PC, but the corrections for it depend on the processor, and we won't guess.",
        "Send us the report, and look for a newer version of Hackbook later.",
    ),
    t(
        "acpi.sockets",
        "We found no safe way to set up this board",
        "It lists parts for processors that it does not have, and macOS stops because of them. Your PC describes them in a way that we cannot change safely.",
        "macOS Catalina and older do not have this problem. Please send us the report so that we can add it.",
    ),
    t(
        "acpi.clock",
        "We found no safe way to set up the clock",
        "macOS does not start without a clock that it knows. Your PC describes its clock in a way that we cannot change safely.",
        "Please send us the report so that we can add it.",
    ),
    t(
        "acpi.driveNotHidden",
        "A drive has to be hidden, and we could not do it",
        "macOS can stop with an error because of the drive {drive}. We found no safe way to hide it.",
        "Take this drive out, or switch off its slot in the BIOS. Then check this PC again.",
    ),
    t(
        "acpi.processors",
        "We could not set up the processor",
        "Your PC describes its processor in a way that we do not understand well enough.",
        "Please send us the report so that we can add it.",
    ),
    t(
        "acpi.firmwareFault",
        "Your PC describes itself wrongly",
        "There is a mistake in the software of the mainboard, and we could not correct it safely.",
        "Look on the website of the maker of your PC or mainboard for a newer BIOS. If there is none, or it does not help, send us the report.",
    ),
    t(
        "acpi.usbPorts",
        "We could not set up the USB ports",
        "Your PC describes its USB ports in a way that we cannot change safely. The installer needs them.",
        "Please send us the report so that we can add it.",
    ),
    t(
        "acpi.nvram",
        "Your PC could not remember its start settings",
        "macOS saves some settings in the PC itself. We found no safe way to make that work on this mainboard.",
        "Please send us the report so that we can add it.",
    ),
    t(
        "acpi.controller",
        "We could not add a part that macOS looks for",
        "macOS stops if one small controller is missing. We found no safe place to add it.",
        "Please send us the report so that we can add it.",
    ),
    // --- kexts: only what stops a plan -------------------------------
    t(
        "kexts.ourMistake",
        "Something went wrong on our side",
        "Our list of drivers has a mistake, so we stopped.",
        "Please send us the report so that we can correct it.",
    ),
    t(
        "kexts.notInCatalogue",
        "A driver is not available",
        "Your PC needs the driver {name}, but our list of downloads does not have it.",
        "Look for a newer version of this app.",
    ),
    t(
        "kexts.missing.base",
        "A driver that macOS needs is missing",
        "macOS might run on this PC, but it does not start without the driver {name}, and Hackbook does not have it yet.",
        "Look for a newer version of Hackbook later.",
    ),
    t(
        "kexts.missing.graphics",
        "The driver for your graphics is missing",
        "macOS might run on this PC, but the screen would stay black without this driver, and Hackbook does not have it yet.",
        "Look for a newer version of Hackbook later.",
    ),
    t(
        "kexts.missing.processor",
        "A driver for your processor is missing",
        "macOS might run on this PC, but this version does not start on your processor without the driver {name}. Hackbook does not have it yet.",
        "Choose another macOS, or look for a newer version of Hackbook later.",
    ),
    t(
        "kexts.missing.usb",
        "The driver for your USB ports is missing",
        "macOS might run on this PC, but your USB ports need the driver {name}. Without it, macOS can't read the stick or a USB keyboard, and Hackbook does not have it yet.",
        "Look for a newer version of Hackbook later.",
    ),
    t(
        "kexts.missing.drive",
        "The driver for your drive is missing",
        "macOS might run on this PC, but it can stop working with your drive without the driver {name}. Hackbook does not have it yet.",
        "Choose another macOS, or look for a newer version of Hackbook later.",
    ),
    t(
        "kexts.broken",
        "A driver is not as expected",
        "The driver {name} is damaged, or is not the one in our list.",
        "Please send us the report so that we can check it.",
    ),
    t(
        "kexts.dependencyMissing",
        "A driver needs another one",
        "The driver {name} works only together with a driver that is not in your plan.",
        "Go back and undo your changes to the drivers.",
    ),
    t(
        "kexts.notForRelease",
        "A driver does not work with this macOS",
        "The driver {name} does not support {macos}.",
        "Go back and choose another macOS, or undo your changes to the drivers.",
    ),
    t(
        "kexts.choiceConflict",
        "Two drivers do not go together",
        "{a} and {b} do the same work. Only one of them can be used.",
        "Go back and choose one of them.",
    ),
    t(
        "kexts.internetNoDriver",
        "The installer would have no internet",
        "The plan uses {device} to get online, but we have no driver for it that works in the installer.",
        "Go back and choose another way to get online, for example a USB network adapter made for Mac.",
    ),
    t(
        "kexts.surfaceUntried",
        "A Surface is an experiment",
        "One driver runs its keyboard, touchpad, battery and buttons. Its author names Surface Pro 4 to 7, Laptop 1 to 3, Laptop Go and Book 2 and 3. The cameras do not work.",
        "Keep a USB keyboard and mouse ready, also while you install macOS.",
    ),
    t(
        "kexts.touchIdProgram",
        "The fingerprint reader needs one more step",
        "Its driver works with a small program that you install in macOS yourself.",
        "After macOS is installed, follow the guide at github.com/lzhoang2801/NativeTouchID.",
    ),
    t(
        "acpi.surface",
        "The battery display may not work",
        "The tables of this Surface already use a name that its driver needs.",
        "macOS can start without it. Watch the charge in another way.",
    ),
    // --- fetch: the downloads ----------------------------------------
    t(
        "fetch.offline",
        "There is no internet connection",
        "We need it to get the files for your PC.",
        "Check your connection and try again.",
    ),
    t(
        "fetch.interrupted",
        "The connection was interrupted",
        "What we already have is kept.",
        "Please try again. The download goes on from there.",
    ),
    t(
        "fetch.portal",
        "Your network wants you to sign in first",
        "We got a web page instead of the file. That is common in hotels and at airports.",
        "Open your web browser, sign in to the network, and try again.",
    ),
    t(
        "fetch.busyUntil",
        "The download server is busy",
        "It asks us to wait {seconds} seconds.",
        "Wait a little and try again.",
    ),
    t(
        "fetch.busy",
        "The download server is busy",
        "Too many people use it at the moment.",
        "Wait a few minutes and try again.",
    ),
    t(
        "fetch.gone",
        "A download is not there any more",
        "The maker has removed or moved {name}.",
        "Look for a newer version of this app.",
    ),
    t(
        "fetch.refusedAddress",
        "We stopped a download",
        "The server sent us to an address that we do not trust. That can also come from your network.",
        "Try again, if possible in another network.",
    ),
    t(
        "fetch.wrongHash",
        "A download is not the right file",
        "{name} is not exactly the file in our list, so we did not use it.",
        "Please try again. If it happens again, send us the report.",
    ),
    t(
        "fetch.tls",
        "No safe connection",
        "We could not make sure that we talk to the right server. A wrong clock, a security program or a network at work can be the reason.",
        "Check the date and time of your PC and try again. If it stays, try another network.",
    ),
    t(
        "fetch.noSpace",
        "There is not enough free space",
        "{bytes} bytes more are needed for the downloads.",
        "Free some space and try again.",
    ),
    t(
        "fetch.diskFull",
        "Your disk is full",
        "There is not enough space for the downloads.",
        "Free some space and try again.",
    ),
    t(
        "fetch.unpack",
        "A download cannot be unpacked",
        "{name} is damaged or not built as expected, so we did not use it.",
        "Please try again. If it happens again, send us the report.",
    ),
    t(
        "fetch.revoked",
        "A file was withdrawn",
        "{name} must not be used any more.",
        "Look for a newer version of this app.",
    ),
    t(
        "fetch.partMissing",
        "A download is missing in our list",
        "Your plan needs {name}, but our list does not have it.",
        "Look for a newer version of this app.",
    ),
    t(
        "fetch.appUpdate",
        "This app is too old",
        "The list of downloads needs a newer version of the app.",
        "Update the app and try again.",
    ),
    t(
        "fetch.catalogue",
        "Our list of downloads cannot be used",
        "This version of the app has no complete list, or the list is damaged.",
        "Look for a newer version of this app.",
    ),
    t(
        "fetch.storage",
        "We could not use the folder for downloads",
        "Your system reported an error while we read or saved a file.",
        "Please try again.",
    ),
    t(
        "fetch.alreadyRunning",
        "The app is already working",
        "Another window of this app uses the downloads.",
        "Close the other window and try again.",
    ),
    t(
        "fetch.folderNotOurs",
        "There are other files in our folder",
        "The folder for downloads has files that this app did not make. We do not touch them.",
        "Please send us the report.",
    ),
    t(
        "fetch.cancelled",
        "Stopped",
        "You stopped the download. What we already have is kept.",
        "Start again when you are ready.",
    ),
    // --- build: the finished folder ----------------------------------
    t(
        "build.folderRefused",
        "We can't use this folder",
        "It has to be a normal folder of yours on this PC, not a system folder, a stick or a network drive.",
        "Choose a folder inside your own user folder.",
    ),
    t(
        "build.notOffered",
        "We did not make the files for this macOS",
        "Either it does not fit your PC, or nobody has tested it on a PC like yours and you have not said yes to trying it.",
        "Go back and look at the choices for this macOS again.",
    ),
    t(
        "build.missingPart",
        "A part is missing",
        "One of the needed downloads or our check program is not there.",
        "Please try again. If it happens again, look for a newer version of this app.",
    ),
    t(
        "build.checkerDidNotRun",
        "The files could not be checked",
        "Our check program did not give an answer, so the files were not saved. A virus scanner may have stopped it, or programs may not start in Hackbook's own folder.",
        "Please try again. If it happens again, allow Hackbook in your virus scanner.",
    ),
    t(
        "build.damagedPart",
        "A download was changed",
        "{name} is not the same file any more as after the download, so we did not use it.",
        "Please try again.",
    ),
    t(
        "build.noSpace",
        "There is not enough free space",
        "The finished files do not fit on this drive.",
        "Free some space and try again.",
    ),
    t(
        "build.checkFailed",
        "The finished files did not pass our checks",
        "We found a mistake, so we removed them again. A PC might not start with them.",
        "Please send us the report so that we can correct it.",
    ),
    t(
        "build.locked",
        "Another program is using the files",
        "Everything is ready, but we could not give the folder its final name. An antivirus program may still be looking at it.",
        "Wait a moment and try again.",
    ),
    t(
        "build.cancelled",
        "Stopped",
        "You stopped the work. Nothing that you had before was changed.",
        "Start again when you are ready.",
    ),
    t(
        "build.diskError",
        "Your drive reported an error",
        "We could not read or write one of the files.",
        "Try again, or choose a folder on another drive.",
    ),
    // These do not stop anything. They come with a finished folder.
    t(
        "build.untested",
        "Nobody has tested these files",
        "We made them for {release}, but no one has installed it on a PC like yours with this app. It may not start.",
        "Keep a backup of your files and a way back to the system that you use now.",
    ),
    t(
        "build.noLicences",
        "The licences are missing",
        "The folder works without them, but whoever passes it on has to add the licence texts.",
        "",
    ),
    t(
        "build.privacyUnknown",
        "Others may be able to read this folder",
        "It contains the serial numbers for your Mac. We could not find out whether other users of this PC can open it.",
        "Keep the folder private.",
    ),
    t(
        "build.spaceUnknown",
        "We could not see how much space is free",
        "Your system did not tell us. The finished folder is complete all the same.",
        "",
    ),
    t(
        "build.driveUnknown",
        "We could not see what kind of drive this is",
        "The finished folder is complete. It should be on a drive inside your PC, not on a stick.",
        "",
    ),
    t(
        "build.flushUnknown",
        "Please don't switch off the PC right now",
        "The folder is finished, but we could not find out whether the drive has saved its name yet.",
        "Wait a minute before you switch off the PC.",
    ),
    // --- acpi: does not stop anything -----------------------------
    t(
        "acpi.checkComputer",
        "Do these files come from this PC?",
        "You chose a folder with a saved description of a PC. We could not find out whether it fits the PC that you scanned. Files for another PC may not start.",
        "Make sure that the folder was saved on the PC for macOS.",
    ),
    t(
        "acpi.tablesUnusual",
        "Your PC describes itself in an unusual way",
        "There is a small fault in its own description. Some PCs come like that, and it usually does no harm.",
        "",
    ),
    t(
        "acpi.optionalLeftOut",
        "We left out one small correction",
        "A check in this app did not accept it. Your PC should start without it, but one part may not work fully.",
        "",
    ),
    t(
        "acpi.firmwareMistake",
        "Your PC has a mistake in its own description",
        "Some names in it are there twice. We could not correct all of them. macOS can often start all the same.",
        "If macOS does not start, look for a newer BIOS from the maker of your PC.",
    ),
    t(
        "acpi.fieldsNotCertain",
        "We could not read all of your PC's own description",
        "A part of it seems to be missing, or we did not understand it. It is possible that macOS does not start.",
        "If that happens, look for a newer BIOS from the maker of your PC, or send us the report.",
    ),
    t(
        "acpi.partTooEarly",
        "Some parts of your PC may not work in macOS",
        "There was a mistake in your PC's own description. We corrected it so that macOS can start. But macOS may skip a whole section of the description, and then everything in that section is missing.",
        "If something does not work, look for a newer BIOS from the maker of your PC.",
    ),
    t(
        "acpi.brightnessLimited",
        "The screen brightness may be hard to change",
        "We could not set up everything that macOS needs for the built-in screen. The picture itself is not affected.",
        "",
    ),
    t(
        "acpi.clockAdded",
        "We added a clock for macOS",
        "macOS cannot use the clock of this PC as it is, so the files describe another one.",
        "",
    ),
    t(
        "acpi.oldProcessorTables",
        "Start Windows from the menu of your PC",
        "We leave out some descriptions of your processor, because macOS stops with them. If you start Windows from the OpenCore menu, it may run slower.",
        "For Windows, use the start menu of the PC itself.",
    ),
    t(
        "acpi.powerManagement",
        "Your processor may use more power",
        "We could not set up how macOS controls its speed. macOS can start without it.",
        "",
    ),
    t(
        "acpi.processorsExperimental",
        "A new correction for your processor",
        "Your mainboard describes the processor in a way that macOS does not understand. We made a correction for it, but nobody has tried it on a real PC.",
        "If macOS does not start, please send us the report.",
    ),
    t(
        "acpi.touchpadLater",
        "The touchpad may not work at first",
        "We could not set up everything that macOS needs for it.",
        "Keep a USB mouse ready for the installation.",
    ),
    t(
        "acpi.touchpadNotSure",
        "Touch may not work at first",
        "The files switch the touchpad or the touch screen on in the way that Windows does. We can't tell in advance whether macOS then finds it.",
        "Keep a USB mouse ready, also while you install macOS.",
    ),
    t(
        "acpi.clockSettings",
        "The BIOS may show error 005 after macOS",
        "macOS can change settings that the BIOS of this PC keeps beside its clock, and we found no safe way to stop that.",
        "If the error comes, confirm it in the BIOS and check that date and time are right.",
    ),
    t(
        "acpi.sensors",
        "Some sensors of this laptop may not show anything",
        "The software of the mainboard does not hand their values on, and we found no safe way to correct it.",
        "",
    ),
    t(
        "acpi.oldLaptopSound",
        "Sound may not work on this laptop",
        "Laptops of this age need a correction, and the tables of this one do not allow it.",
        "If you hear nothing in macOS, use a USB headset or speakers.",
    ),
    t(
        "acpi.twoBatteries",
        "macOS may show the battery wrongly",
        "Your laptop has two batteries, and macOS expects one. It may show only one of them, or a wrong charge.",
        "Save your work early, and don't rely on the number that macOS shows.",
    ),
    t(
        "acpi.graphicsHelper",
        "The built-in graphics may have problems",
        "macOS looks for a small helper chip that your PC describes in another way. We found no safe place to add it.",
        "",
    ),
    t(
        "acpi.usbPower",
        "USB devices may charge slowly",
        "We could not tell macOS how much power your USB ports can give.",
        "",
    ),
    // --- kexts: does not stop anything ----------------------------
    t(
        "kexts.netUnknown",
        "We don't know one of your network parts",
        "{device} is not in our list, so we cannot say whether it works in {macos}.",
        "",
    ),
    t(
        "kexts.netUnproven",
        "One network part may not work",
        "For {device} we have no clear answer about {macos}.",
        "",
    ),
    t(
        "kexts.netNoDriver",
        "One network part will not work",
        "We have no driver for {device} in {macos}.",
        "",
    ),
    t(
        "kexts.netTry",
        "One network part needs an experimental driver",
        "{device} works in {macos} only with a driver that is not tested well, so we left it out.",
        "To try it, look under What do you see? in your startup files once macOS runs. Use a network cable or a USB network adapter made for Mac until then.",
    ),
    t(
        "kexts.netTrying",
        "You are trying a driver for the network",
        "Nobody has told us yet whether {device} works with it in {macos}.",
        "",
    ),
    t(
        "kexts.netUnsure",
        "macOS may have no internet",
        "We are not sure about any network part of this PC. The installer needs the internet.",
        "Have a USB network adapter made for Mac ready before you start installing.",
    ),
    t(
        "kexts.netNone",
        "macOS will have no internet with this PC alone",
        "None of its network parts work in macOS. The installer needs the internet.",
        "Get a USB network adapter made for Mac before you start installing.",
    ),
    t(
        "kexts.netNoneInstalling",
        "The installer has no internet with this PC alone",
        "Your network works only after installing, and the installer downloads macOS from Apple.",
        "Get a USB network adapter made for Mac before you start installing.",
    ),
    t(
        "kexts.wifiRemovedByApple",
        "Apple removed support for your Wi-Fi card",
        "{device} does not work in {macos}. It worked up to macOS Ventura.",
        "Use a USB network adapter made for Mac, or a network cable if your socket for it works in macOS. Or go back and choose macOS Ventura.",
    ),
    t(
        "kexts.wifiRemovedTry",
        "Apple removed support for your Wi-Fi card",
        "{device} does not work in {macos} by itself. A young driver can bring it back. We left it out, because one person reports that macOS restarted again and again with it, one or two minutes after each start.",
        "While installing, use a USB network adapter made for Mac, or a network cable if your socket for it works in macOS. Once macOS runs, you can try the driver: look under What do you see? in your startup files. Or go back and choose macOS Ventura.",
    ),
    t(
        "kexts.wifiAfterPatches",
        "Wi-Fi works only after one more step",
        "Apple removed the driver for {device}. OpenCore Legacy Patcher brings it back together with the graphics.",
        "Have a USB network adapter made for Mac ready, or a network cable if your socket for it works in macOS. Then run Set up the graphics in macOS.",
    ),
    t(
        "kexts.wifiAfterwards",
        "Wi-Fi works only after installing",
        "The installer can't use {device}. Afterwards you connect with a small free app called HeliPort, because the normal Wi-Fi menu does not work with it. The usual driver has no AirDrop. A test driver can do it with newer Intel cards (AX200 and later).",
        "Have a USB network adapter made for Mac ready, or a network cable if your socket for it works in macOS. Install HeliPort when macOS is running.",
    ),
    t(
        "kexts.wifiMaybeAfterwards",
        "Wi-Fi may not work",
        "The installer can't use {device}, and we can't tell whether it works afterwards. If it does, you connect with a small free app called HeliPort. The usual driver has no AirDrop.",
        "Have a USB network adapter made for Mac ready, or a network cable if your socket for it works in macOS.",
    ),
    t(
        "kexts.wifiSonoma",
        "Wi-Fi works with limits",
        "The usual driver for {device} has no AirDrop. From macOS 14.4 on, iMessage and FaceTime may not work either, as the project behind the driver reports. We can't tell whether the installer can use this Wi-Fi.",
        "Have a USB network adapter made for Mac ready, or a network cable if your socket for it works in macOS.",
    ),
    t(
        "kexts.airdropNo",
        "Wi-Fi works without AirDrop",
        "The usual driver for {device} has no AirDrop. Normal Wi-Fi is not affected.",
        "",
    ),
    t(
        "kexts.cableUnstable",
        "One network cable socket may lose its connection",
        "The driver for {device} is not stable on every PC.",
        "If the connection breaks, use the other network connection of this PC.",
    ),
    t(
        "kexts.cableOnlyUnstable",
        "The network cable may lose its connection",
        "The driver for {device} is not stable on every PC. The installer needs the internet, and a lost connection can stop it.",
        "Have a USB network adapter made for Mac ready before you start installing.",
    ),
    t(
        "kexts.audioUnknown",
        "The speakers may stay silent",
        "We don't know the sound chip of this PC: {device}. Sound over HDMI, DisplayPort or USB does not need it.",
        "",
    ),
    t(
        "kexts.audioVersionNo",
        "The built-in sound will not work",
        "There are several versions of {device}, and the macOS sound driver does not work with this one. Sound over HDMI, DisplayPort or USB does not need it.",
        "Use a USB headset or speakers.",
    ),
    t(
        "kexts.audioTahoe",
        "No built-in sound in macOS Tahoe",
        "Apple removed the driver that {device} needs. Sound over HDMI, DisplayPort or USB does not need it.",
        "If you need the built-in sound, go back and choose macOS Sequoia.",
    ),
    t(
        "kexts.audioUnofficial",
        "Sound in macOS Tahoe is an experiment",
        "Apple removed the driver that {device} needs. Hackbook adds SimpleHDA, an unofficial driver that brings it back. It does not work in every PC.",
        "If there is no sound, use a USB headset or speakers. If macOS does not start, switch SimpleHDA off in the editor.",
    ),
    t(
        "kexts.audioAfterPatches",
        "Sound needs one more step",
        "Apple removed the driver that {device} needs. OpenCore Legacy Patcher can bring it back together with the graphics.",
        "Run Set up the graphics in macOS first. If there is no sound afterwards, use a USB headset or speakers.",
    ),
    t(
        "kexts.audioLayoutNotThere",
        "Your sound setting is not in our list",
        "There is no setting number {layout} for this sound chip, so we chose the most likely one.",
        "",
    ),
    t(
        "kexts.audioTry",
        "Sound may need a second try",
        "There are several settings for {device}, and we chose the most likely one.",
        "If you hear nothing in macOS, come back and try the next one.",
    ),
    t(
        "kexts.tahoeAmdGraphics",
        "Radeon graphics can still have problems in Tahoe",
        "The drivers that Hackbook adds repair a known crash at the start of macOS Tahoe. On some PCs, {device} may still show no picture.",
        "macOS Sequoia is the safer choice.",
    ),
    t(
        "kexts.keepUsbMouse",
        "Keep a USB mouse and keyboard ready",
        "The touchpad or the keyboard of a laptop may not work during the installation.",
        "",
    ),
    t(
        "kexts.roundKeyboard",
        "Keep a USB keyboard ready",
        "If your keyboard has a round plug, it may not work in macOS or its installer.",
        "",
    ),
    t(
        "kexts.touchpadLimited",
        "The touchpad may work only like a simple mouse",
        "Gestures with several fingers may not work, or the touchpad may not work at all.",
        "Keep a USB mouse ready.",
    ),
    t(
        "kexts.bluetoothYoung",
        "Bluetooth is an experiment",
        "The driver for {device} is new and was tried with only a few chips. Hackbook adds it.",
        "Keep a mouse and a keyboard with a cable ready. If macOS does not start, turn off the drivers whose names begin with Realtek in your startup files.",
    ),
    t(
        "kexts.bluetoothNoDriver",
        "Bluetooth will not work",
        "We have no driver for {device} in this macOS.",
        "",
    ),
    t(
        "kexts.usbNotMapped",
        "Some USB ports may not work yet",
        "macOS can use only a part of the ports until each of them was checked once.",
        "For the installation, use the ports directly on the PC. You can check the ports later.",
    ),
    t(
        "kexts.usbByHand",
        "You chose the USB ports yourself",
        "If the keyboard or the stick does nothing in macOS, use a socket that you left on.",
        "If that does not help, choose Use Automatic on the page USB Ports and make new files. Try them from the stick before you copy them to the drive.",
    ),
    t(
        "kexts.usbPortsLeftOut",
        "Not every USB socket is fast",
        "macOS allows only 15 connections for each USB controller, and a USB 3 socket needs two. There is not enough room for {count}.",
        "If a fast drive is slow in one of them, use another socket. To choose the fast ones, go back to the USB ports and try only the sockets that you use.",
    ),
    t(
        "kexts.experimentalChosen",
        "You chose an experimental driver",
        "It is not tested well and can make macOS unstable.",
        "If macOS does not start, go back and remove it.",
    ),
    t(
        "kexts.notInThisVersion",
        "We can't add one of the drivers yet",
        "We know {name}, but this version of the app cannot use it.",
        "",
    ),
    t(
        "kexts.notInTable",
        "We don't know one of the drivers",
        "{name} is not in our list, so it is not in the files.",
        "",
    ),
    t(
        "kexts.notNeeded",
        "One driver is not needed",
        "Your PC has nothing that {name} is for, so we left it out.",
        "",
    ),
    t(
        "kexts.cannotRemove",
        "One driver has to stay",
        "macOS would not start on this PC without {name}, so we kept it.",
        "",
    ),
    t(
        "kexts.removedTogether",
        "Another driver was removed too",
        "{name} works only together with {because}, which you removed.",
        "",
    ),
    t(
        "kexts.leftOut",
        "One driver was left out",
        "{name} does not support {macos}. Everything else stays the same.",
        "",
    ),
    t(
        "kexts.without.cable",
        "The network cable will not work",
        "Hackbook does not have the driver for {device} yet. macOS starts without it.",
        "Use another way to get online, also while you install macOS. A USB network adapter made for Mac does not need this driver.",
    ),
    t(
        "kexts.without.wifi",
        "Wi-Fi will not work",
        "Hackbook does not have the driver for {device} yet. macOS starts without it.",
        "Use another way to get online, also while you install macOS. A USB network adapter made for Mac does not need this driver.",
    ),
    t(
        "kexts.without.bluetooth",
        "Bluetooth will not work",
        "Hackbook does not have the driver for it yet. macOS starts without it.",
        "Use a mouse and a keyboard with a cable or with their own USB receiver.",
    ),
    t(
        "kexts.without.sound",
        "There will be no sound from this PC",
        "Hackbook does not have the driver for the sound chip yet. macOS starts without it.",
        "USB headphones usually work without this driver.",
    ),
    t(
        "kexts.without.touchpad",
        "The touchpad will not work",
        "Hackbook does not have the driver for it yet. macOS starts without it.",
        "Use a USB mouse, also while you install macOS.",
    ),
    t(
        "kexts.without.keyboard",
        "The keyboard and touchpad of your laptop will not work",
        "Hackbook does not have the driver for them yet. macOS starts without it.",
        "Use a USB keyboard and a USB mouse, also while you install macOS.",
    ),
    t(
        "kexts.without.battery",
        "macOS may not show the battery",
        "Hackbook does not have the driver for it yet. The battery itself works as before.",
        "Keep the charger connected while you install macOS.",
    ),
    t(
        "kexts.without.brightness",
        "The brightness keys will not work",
        "Hackbook does not have the driver for them yet.",
        "Change the brightness in the settings of macOS.",
    ),
    t(
        "kexts.without.cardReader",
        "The card reader will not work",
        "Hackbook does not have the driver for it yet.",
        "Use a USB card reader if you need one.",
    ),
    t(
        "kexts.without.drive",
        "Your drive may use more power",
        "Hackbook does not have a small extra for it yet. macOS works without it.",
        "",
    ),
    t(
        "kexts.without.other",
        "One small extra is missing",
        "Hackbook does not have {name} yet. macOS starts without it.",
        "",
    ),
    // --- config: does not stop anything ---------------------------
    t(
        "config.lessTested",
        "Some settings are less certain",
        "For a part of the settings for your PC, our sources do not agree or say little.",
        "If macOS does not start, there are other settings that you can try.",
    ),
    t(
        "config.processorNotProven",
        "We are not sure about your processor",
        "macOS does not know it, so the files make it look like an older one. We found no proof that this works in {macos}.",
        "If macOS does not start, choose another macOS if you can.",
    ),
    t(
        "config.threadNumbersUnknown",
        "One detail of your processor is missing",
        "The files were made from a report, and it does not say how your processor numbers its cores. On some laptops, macOS then restarts right after the start.",
        "Check this PC with Hackbook itself. Then the files fit.",
    ),
    t(
        "config.networkNeedsVtd",
        "One BIOS setting must stay on",
        "Your network adapter works only if the setting VT-d is on.",
        "Look for VT-d in the BIOS and turn it on.",
    ),
    t(
        "config.deviceStaysOn",
        "One part stays switched on",
        "We wanted to switch off {device} for macOS, but there is no setting for it. That can cause problems.",
        "If macOS is not stable, remove this part from the PC if you can.",
    ),
    t(
        "config.hiddenGraphicsPower",
        "The second graphics chip still uses power",
        "macOS can't use {device}, so the files hide it. It stays switched on, so the battery may be empty sooner than in Windows.",
        "",
    ),
    t(
        "config.naviOnTahoe",
        "Radeon graphics can still have problems in Tahoe",
        "The drivers that Hackbook adds repair a known crash at the start of macOS Tahoe. On some PCs, {device} may still show no picture.",
        "macOS Sequoia is the safer choice.",
    ),
    t(
        "config.cfgLock",
        "A BIOS setting that helps",
        "If the BIOS of your PC has a setting named CFG Lock, it is better to turn it off. The files also work around it.",
        "If you can't find it, just go on.",
    ),
    t(
        "config.whiteText",
        "You will see lines of white text",
        "They show up while the PC starts from the stick. That is normal, and it helps to find problems.",
        "",
    ),
    t(
        "config.processorNameWrong",
        "macOS may show a wrong processor name",
        "It appears only in the window About This Mac. Nothing else depends on it.",
        "",
    ),
    t(
        "config.chipsetGuessed",
        "We are not sure about your mainboard",
        "We could not find out its exact main chip, so we used the settings for the most likely one.",
        "If macOS does not start, please send us the report.",
    ),
    t(
        "config.memoryExceptionsMissing",
        "Your PC may need one more setting",
        "Some PCs of this kind need a list of memory areas that we cannot find out in advance. Without it, macOS may stop at the start.",
        "If macOS does not start, choose Fewer changes to the memory on the page with your startup files.",
    ),
    t(
        "config.turnOffResizableBar",
        "Turn off one BIOS setting",
        "macOS does not work well with Resizable BAR, which is also called Smart Access Memory.",
        "Look for it in the BIOS and turn it off.",
    ),
    t(
        "config.manyArguments",
        "There are unusually many start options",
        "They take {bytes} bytes, and there is little space left for more. That does no harm.",
        "",
    ),
    t(
        "config.checkFailed",
        "One setting is unusual",
        "A check in this app found a setting that may not be the best one. It does not stop macOS from starting as far as we know.",
        "If something does not work, please send us the report.",
    ),
    // --- config: what to try, by what the person sees, and what each change does ---
    t(
        "config.symptom.stopsAtOnce",
        "The white text stops after a few seconds",
        "It happens very early, and one of the last lines has EXITBS:START or #[EB in it.",
        "",
    ),
    t(
        "config.symptom.stopsAtPci",
        "The white text stops at Start Configuration",
        "One of the last lines on the screen has these two words.",
        "",
    ),
    t(
        "config.symptom.blackIntel",
        "The screen turns black after the text",
        "The picture comes from the graphics in your Intel processor.",
        "",
    ),
    t(
        "config.symptom.blackRadeon",
        "The screen turns black after the text",
        "The picture comes from your Radeon card.",
        "",
    ),
    t(
        "config.symptom.noSound",
        "macOS runs, but there is no sound",
        "The speakers or the headphone socket stay silent.",
        "",
    ),
    t(
        "config.symptom.freezesWithScreen",
        "macOS freezes with a second screen",
        "It stops when you connect another screen to the laptop.",
        "",
    ),
    t(
        "config.symptom.passwordRefused",
        "Your password is refused when macOS starts",
        "This is the password that opens the drive, before macOS itself is there.",
        "",
    ),
    t(
        "config.symptom.slowRadeon",
        "Your Radeon card is slow in macOS",
        "macOS works, but games and videos are not smooth.",
        "",
    ),
    t(
        "config.change.otherMemorySettings",
        "Other startup settings",
        "Uses another set of settings for the memory while macOS starts. Some PCs start only with it.",
        "",
    ),
    t(
        "config.change.fewerMemoryChanges",
        "Fewer changes to the memory",
        "Leaves out one setting that some mainboards for Threadripper processors do not accept.",
        "",
    ),
    t(
        "config.change.flipVirtualMap",
        "One more startup setting",
        "Changes a single setting for the memory. Try it if Other startup settings did not help.",
        "",
    ),
    t(
        "config.change.pciAddresses",
        "Another place for the parts in memory",
        "Does the work of the BIOS setting Above 4G Decoding.",
        "If your BIOS has this setting, turn it on there and don't use this change. Never use both.",
    ),
    t(
        "config.change.nextPlatformId",
        "Other settings for the Intel graphics",
        "Tells macOS in another way which sockets for screens your PC has.",
        "",
    ),
    t(
        "config.change.noStartText",
        "No white text",
        "Starts macOS without the white text. This helps with some Radeon cards.",
        "",
    ),
    t(
        "config.change.plainRadeon",
        "A plain picture, without the Radeon driver",
        "Starts macOS without the test driver for your card. The picture is slow, but you can finish the installation and get to your files.",
        "",
    ),
    t(
        "config.change.soundLayout",
        "Sound settings number {layout}",
        "Uses other settings for your sound chip. Often one of them fits.",
        "If there is still no sound, try the next one.",
    ),
    t(
        "config.change.secondScreenA",
        "Other settings for the second screen",
        "Changes how macOS sees the screen sockets of your laptop.",
        "",
    ),
    t(
        "config.change.secondScreenB",
        "A second set for the second screen",
        "Changes the screen sockets in another way. Try it if the first set did not help.",
        "",
    ),
    t(
        "config.change.driveDriver",
        "Another driver for the drive with macOS",
        "Opens the drive with another driver. We are not sure that it helps.",
        "",
    ),
    t(
        "config.change.fastGraphicsMemory",
        "Faster graphics memory",
        "Makes a Radeon card faster on AMD processors. The sound over the screen cable may stop working.",
        "",
    ),
    t(
        "config.symptom.noWifi",
        "macOS runs, but there is no Wi-Fi",
        "The Wi-Fi menu is missing, or it finds no networks.",
        "",
    ),
    t(
        "config.symptom.keysDoNothing",
        "Some special keys do nothing",
        "These are the keys for the light of the keyboard and other extras of your laptop.",
        "",
    ),
    t(
        "config.symptom.noCardReader",
        "Memory cards don't show up",
        "You put a card into the slot, and macOS shows nothing.",
        "",
    ),
    t(
        "config.symptom.slowProcessor",
        "macOS feels slower than Windows",
        "Your processor has fast and slow cores, and macOS mixes them up.",
        "",
    ),
    t(
        "config.symptom.usbDead",
        "Some USB sockets don't work",
        "What you plug in stays without power, or macOS does not see it.",
        "",
    ),
    t(
        "config.symptom.wakesAlone",
        "The PC wakes up by itself",
        "You put it to sleep, and after a few seconds it is on again.",
        "",
    ),
    t(
        "config.change.stayAsleep",
        "Only the power button wakes the PC",
        "Stops USB devices and the network from waking the PC. A key or the mouse does not wake it any more either.",
        "",
    ),
    t(
        "config.change.freshUsb",
        "macOS sets up the USB sockets itself",
        "Hides what the mainboard says about its USB sockets, so that macOS looks at them itself.",
        "",
    ),
    t(
        "acpi.wakesAlone",
        "We could not stop the PC from waking up by itself",
        "The tables of this mainboard leave no safe place for the change.",
        "",
    ),
    t(
        "config.symptom.touchpadGestures",
        "The touchpad knows only one finger",
        "The pointer moves, but scrolling with two fingers does not work.",
        "",
    ),
    t(
        "config.symptom.noFingerprint",
        "The fingerprint reader does nothing",
        "macOS works, but it does not offer to unlock with your finger.",
        "",
    ),
    t(
        "config.symptom.noSensors",
        "Apps show no fans or no light sensor",
        "macOS works, but some readings of your laptop are missing.",
        "",
    ),
    t(
        "config.change.driverSimpleHda",
        "Another sound driver",
        "Uses a young sound driver that brings built-in sound back to macOS Tahoe. Nobody has checked it well yet.",
        "",
    ),
    t(
        "config.change.driverForbiddenItlwm",
        "Another driver for Intel Wi-Fi",
        "Puts your Wi-Fi into the usual menu of macOS, without HeliPort, and AirDrop can work with newer Intel cards (AX200 and later). People report that it works on several cards, but it is still a test version.",
        "If macOS does not start with it, go back to the files from before.",
    ),
    t(
        "config.change.driverSimpleBcm",
        "A driver for your Broadcom Wi-Fi",
        "Brings back the Wi-Fi that Apple removed in macOS Sonoma. The driver is young, and one person reports that macOS restarted again and again with it, one or two minutes after each start. Wi-Fi comes about ten seconds later than usual.",
        "If macOS does not start or restarts by itself, go back to the files from before, even if all went well at first.",
    ),
    t(
        "config.change.driverAirPortRtw89",
        "A driver for your Realtek Wi-Fi",
        "Adds an early version of a driver for newer Realtek Wi-Fi. It needs less protection in macOS than usual.",
        "If macOS does not start with it, go back to the files from before.",
    ),
    t(
        "config.change.driverFeixiao",
        "A driver for your Realtek Wi-Fi",
        "Adds a driver for older Realtek Wi-Fi. Its author has tried it on one chip. The Wi-Fi menu of macOS does not work with it.",
        "You connect with a command in Terminal. The page of the driver on GitHub, JoMei9019-real/Feixiao, explains it.",
    ),
    t(
        "config.change.driverOldAtheros",
        "The old driver for your Atheros Wi-Fi",
        "Brings back the Wi-Fi that Apple removed in macOS Mojave.",
        "From macOS Monterey on, you also have to run OpenCore Legacy Patcher in macOS. Without it the Wi-Fi stays off.",
    ),
    t(
        "config.change.driverAsusKeys",
        "The special keys of ASUS laptops",
        "Adds a driver for the special keys and the light of the keyboard.",
        "",
    ),
    t(
        "config.change.driverLenovoKeys",
        "The special keys of Lenovo laptops",
        "Adds a driver for the special keys and for the battery settings of Lenovo.",
        "",
    ),
    t(
        "config.change.driverCardReader",
        "A driver for the card reader",
        "Adds a driver for card readers made by Realtek. It is still a test version.",
        "",
    ),
    t(
        "config.change.driverProcessorCores",
        "Fast and slow cores in order",
        "Tells macOS which cores of your processor are fast and which are slow. Its author reports that a start can fail with it now and then.",
        "If macOS stops at the start, simply start again.",
    ),
    t(
        "config.change.driverAmdUsb",
        "Another driver for the USB sockets",
        "Adds a driver for the USB sockets of some laptops with AMD processors. Its author calls it an experiment.",
        "",
    ),
    t(
        "config.change.driverAlpsGestures",
        "Another driver for the touchpad",
        "Adds a driver for touchpads made by Alps, so that two and more fingers work.",
        "If the touchpad stops working, use a USB mouse and go back to the files from before.",
    ),
    t(
        "config.change.driverDellFans",
        "The fans of Dell laptops",
        "Shows the speed of the fans of Dell laptops to apps in macOS.",
        "Some laptops become slow with it. Then go back to the files from before.",
    ),
    t(
        "config.change.driverOldCardReader",
        "Another driver for the card reader",
        "Uses an older driver for card readers made by Realtek. It is from 2021, and helps where the newer one does not.",
        "If macOS does not start with it, go back to the files from before.",
    ),
    t(
        "config.change.driverFingerprint",
        "The fingerprint reader made by Goodix",
        "Adds a driver so that you can unlock macOS with your finger. It is new, and few people have tried it.",
        "You also have to install a small program in macOS. The page of the driver on GitHub, lzhoang2801/NativeTouchID, explains it.",
    ),
    t(
        "config.change.driverRoomLight",
        "The sensor for the light of the room",
        "Lets macOS read the sensor that measures how bright the room is.",
        "",
    ),
];
