//! The English wording, in the same form as in `hackbook-prepare`: a short title, what it
//! means, and what to do next. Words in braces are filled from the message.

use hackbook_types::{Message, MessageKey};

/// One text with its gaps still open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    pub key: &'static str,
    pub title: &'static str,
    pub body: &'static str,
    /// The one next step. Empty if there is nothing to do.
    pub next: &'static str,
}

/// A text that is ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filled {
    pub title: String,
    pub body: String,
    pub next: String,
}

pub fn text(key: &MessageKey) -> Option<&'static Text> {
    TEXTS.iter().find(|text| text.key == key.as_str())
}

/// The text of a message, with its gaps filled.
pub fn fill(message: &Message) -> Option<Filled> {
    let text = text(&message.key)?;
    // The only gap that this crate uses is `{size}`, and its value is made by us.
    let fill = |template: &str| {
        message.args.iter().fold(template.to_owned(), |text, (name, value)| text.replace(&format!("{{{name}}}"), value))
    };
    Some(Filled { title: fill(text.title), body: fill(text.body), next: fill(text.next) })
}

const fn t(key: &'static str, title: &'static str, body: &'static str, next: &'static str) -> Text {
    Text { key, title, body, next }
}

/// Under the button that erases (07, U7).
pub const ERASE_WARNING: &str = "Everything on this stick will be permanently deleted. This cannot be undone. Your computer's own drives will not be changed.";
pub const ERASE_WARNING_EXTERNAL: &str = "Everything on this drive, on all its partitions, will be permanently deleted. This cannot be undone. Your computer's own drives will not be changed.";
/// Beside the tick.
pub const SAVED_EVERYTHING: &str = "I have saved everything I need from this stick";
pub const SAVED_EVERYTHING_EXTERNAL: &str = "I have saved everything I need from this drive";

pub const TEXTS: &[Text] = &[
    // --- the list ----------------------------------------------------
    t(
        "usb.list.choose",
        "Choose your USB stick",
        "Plug in the USB stick you want to use. If it is already plugged in, take it out and put it back in.",
        "Choose the stick.",
    ),
    t(
        "usb.list.none",
        "Plug in a USB stick",
        "We cannot see a suitable USB stick yet. External hard drives and SSDs are hidden to protect your files.",
        "Plug in a normal USB stick of 4 GB or more. If it is already plugged in, take it out and put it back in.",
    ),
    t(
        "usb.list.chooseExternal",
        "Choose your USB stick or drive",
        "Plug in the one you want to use. If it is already plugged in, take it out and put it back in.",
        "Choose it here.",
    ),
    t(
        "usb.list.noneExternal",
        "Plug in a USB stick or an external drive",
        "We cannot see one that we can use yet.",
        "It needs 4 GB or more. If it is already plugged in, take it out and put it back in.",
    ),
    // --- why a stick can't be used -----------------------------------
    t(
        "usb.stick.needsReplug",
        "Take it out and put it back in",
        "It was already plugged in. This way we can be sure that we use the right one.",
        "Then choose it here.",
    ),
    t(
        "usb.stick.tooSmall",
        "This stick is too small",
        "Everything has to fit on it, with a little room to spare.",
        "Use a stick of {size} or more.",
    ),
    t(
        "usb.stick.tooLarge",
        "This drive is very large",
        "It may be a backup drive, so we do not use it by ourselves.",
        "Use a stick of 256 GB or less, or allow external drives in the settings.",
    ),
    t(
        "usb.stick.readOnly",
        "This stick is locked",
        "It does not allow any changes.",
        "Look for a small switch on its side, or use another stick.",
    ),
    t(
        "usb.stick.unsupported",
        "We cannot use this stick",
        "It stores its data in a way that we do not support.",
        "Use another stick.",
    ),
    t(
        "usb.stick.encrypted",
        "This stick has a password",
        "It is protected and may hold private files, so we do not use it.",
        "Use another stick.",
    ),
    t(
        "usb.stick.important",
        "This stick looks important",
        "It seems to hold a backup or a computer system. We will not erase it.",
        "Use another stick.",
    ),
    // --- a stick that can be used, but is not a good choice as it is --
    t(
        "usb.stick.unsteady",
        "It keeps losing its connection",
        "It came and went several times. Its cable or socket may have a bad contact.",
        "Try another cable, or another USB socket without a hub, before you go on.",
    ),
    // --- why a drive is hidden ---------------------------------------
    t("usb.hidden.notADisk", "Not a normal drive", "For example a CD drive, or several drives that work as one.", ""),
    t("usb.hidden.inUse", "In use by your computer", "Your computer needs this drive right now, so we never touch it.", ""),
    t("usb.hidden.notUsb", "Inside your computer", "It is not connected by USB. We only use USB sticks.", ""),
    t(
        "usb.hidden.notAStick",
        "External hard drive or SSD",
        "These often hold backups, so they are hidden until you allow them. A few USB sticks look the same to us.",
        "",
    ),
    t("usb.hidden.noMedium", "Empty", "For example a card reader without a card.", ""),
    t(
        "usb.hidden.notSure",
        "We are not sure",
        "We could not find out enough about it. To be safe, we do not use it.",
        "If this is your stick, take it out and put it back in, or try another one.",
    ),
    // --- the steps ---------------------------------------------------
    t("usb.step.checkFiles", "Checking your files", "We read everything once more before we touch the stick.", ""),
    t("usb.step.checkStick", "Checking the stick", "We make sure that it is still the stick you chose.", ""),
    t(
        "usb.step.erase",
        "Erasing the stick",
        "This step cannot be stopped. It takes a moment.",
        "Leave the stick plugged in.",
    ),
    t("usb.step.copyMacos", "Copying macOS", "This is the largest part. It can take several minutes.", ""),
    t("usb.step.copyStartup", "Copying your startup files", "Your guide goes on the stick too.", ""),
    t("usb.step.checkCopy", "Checking the stick", "We read everything back and compare it.", ""),
    t("usb.step.finish", "Finishing", "We make sure that you can take the stick out.", "Leave the stick plugged in."),
    // --- finished ----------------------------------------------------
    t(
        "usb.done.newStick",
        "Your USB stick is ready",
        "All files on it are correct. Your PC still needs the right BIOS settings before it can start from the stick.",
        "Go on with the guide.",
    ),
    t(
        "usb.done.updated",
        "Your USB stick is up to date",
        "The startup files are new. Everything else on the stick is as before, and we did not check it again.",
        "Go on with the guide.",
    ),
    t(
        "usb.done.repairedNew",
        "Your USB stick is ready again",
        "The new startup files were already complete, so we kept them.",
        "Go on with the guide.",
    ),
    t(
        "usb.done.repairedOld",
        "Your USB stick is as before",
        "The new startup files were not complete, so we brought the old ones back.",
        "You can start the update again.",
    ),
    t(
        "usb.done.keptOld",
        "Your own changes are safe",
        "Somebody had changed the startup files on this stick. The changed files are still on it, in a folder whose name begins with EFI.backup.",
        "",
    ),
    t(
        "usb.done.setAside",
        "Some files were set aside",
        "They were not as we wrote them, and they may be damaged. They are still on the stick, in a folder whose name begins with EFI.backup.",
        "",
    ),
    t(
        "usb.done.incomplete",
        "Something is missing on the stick",
        "The guide or a program for macOS was lost or damaged, so it is not on the stick now. The startup files are complete.",
        "To get it back, choose the stick again and replace its startup files.",
    ),
    t(
        "usb.done.unsteady",
        "The connection was not steady",
        "Everything that we wrote was read back and is right. But the stick lost its connection, or it did not answer in time. Its cable or socket may have a bad contact.",
        "Before you start from it, use another cable, or another USB socket without a hub, unless you have changed that already.",
    ),
    t(
        "usb.done.gone",
        "The stick is not connected any more",
        "Everything was written and checked before that. If you did not take it out, its cable or socket may have a bad contact.",
        "Then use another cable, or another USB socket without a hub, before you start from it.",
    ),
    t("usb.done.released", "You can take the stick out", "Nothing is being written any more.", ""),
    t(
        "usb.done.ejectFirst",
        "Eject the stick first",
        "Everything is written, but your computer is still holding the stick.",
        "Use the eject button of your file manager before you take it out.",
    ),
    // --- the state after an error. Shown below every error -----------
    t("usb.state.nothingChanged", "Nothing was changed", "Nothing on your computer or USB stick was changed.", ""),
    t(
        "usb.state.erased",
        "The stick is not ready",
        "What was on the stick is gone. It cannot start a PC. Nothing on your computer was changed.",
        "",
    ),
    t(
        "usb.state.maybeErased",
        "The stick is not ready",
        "The system could not erase it. What was on the stick may be gone. Do not start a PC with it. Nothing on your computer was changed.",
        "",
    ),
    t(
        "usb.state.partlyWritten",
        "The stick is not ready",
        "What was on the stick is gone, and the new files are not complete. Do not start a PC with it. Nothing on your computer was changed.",
        "",
    ),
    t(
        "usb.state.halfUpdated",
        "The stick is not ready",
        "Its startup files may not be complete. Everything else on the stick is still there. Nothing on your computer was changed.",
        "Put the stick back in and choose it again. If it needs a repair, we offer that.",
    ),
    // --- errors ------------------------------------------------------
    t(
        "usb.error.notYetHere",
        "Not available here yet",
        "Hackbook cannot make a USB stick on this system yet.",
        "Save the files to a folder instead.",
    ),
    t(
        "usb.error.noService",
        "We cannot see your USB sticks",
        "The part of your system that looks after drives does not answer.",
        "Restart your computer and try again, or save the files to a folder instead.",
    ),
    t("usb.error.working", "Already working", "A USB stick is being made or checked right now.", "Wait until it is finished."),
    t(
        "usb.error.notConfirmed",
        "Please confirm once more",
        "Your answer was not complete, or it was given more than two minutes ago.",
        "Look at the stick again and confirm.",
    ),
    t(
        "usb.error.changed",
        "The stick has changed",
        "It is not the same any more as when you chose it, so we stopped.",
        "Choose your stick again.",
    ),
    t(
        "usb.error.newFiles",
        "There is something new on the stick",
        "Files on it changed after you chose it, so we stopped.",
        "Save what you need from it, then choose your stick again.",
    ),
    t(
        "usb.error.files",
        "Your files are not complete",
        "Some files on this computer are missing or have changed, so we do not use them.",
        "Make the startup files again.",
    ),
    t(
        "usb.error.filesDoNotFit",
        "These files do not fit",
        "One of the files is too large for a USB stick that a PC can start from. This is our fault, not yours.",
        "Please report this.",
    ),
    t(
        "usb.error.busy",
        "The stick is in use",
        "Another program is using it.",
        "Close all files and windows that show the stick, then try again.",
    ),
    t(
        "usb.error.refused",
        "Not allowed on this computer",
        if cfg!(windows) {
            "Windows did not allow it. It asks you first whether Hackbook may change the drive."
        } else {
            "This computer does not let apps erase USB sticks."
        },
        if cfg!(windows) { "Try again and choose Yes when Windows asks, or save the files to a folder." } else { "Save the files to a folder instead." },
    ),
    t(
        "usb.error.noPassword",
        "Your computer has to allow this",
        "To write all of macOS to the stick, your computer asks for your password. It was not given, so Hackbook could not go on.",
        "Try again and type your password. Or go back and choose the installation with internet, which needs no password.",
    ),
    t(
        "usb.error.removed",
        "The connection to the stick was lost",
        "It was taken out, or its cable or socket has a bad contact.",
        "Plug it straight into the PC, with another cable or in another socket if you can, and begin again.",
    ),
    t(
        "usb.error.format",
        "We could not prepare the stick",
        if cfg!(windows) {
            "Something went wrong right after it was erased. The stick is not broken, but Windows may not open it until it is made again."
        } else {
            "Something went wrong while the stick was being erased."
        },
        "Take it out, put it back in and try again. If it fails again, use another stick.",
    ),
    t(
        "usb.error.write",
        "We could not write to the stick",
        "It may be faulty, or smaller than it says.",
        "Try again, with another cable or in another socket if you can. If it fails again, use another stick.",
    ),
    t(
        "usb.error.verify",
        "Some files on the stick are wrong",
        "We read everything back, and it was not the same. The stick may be faulty.",
        "Try once more, with another cable or in another socket if you can. If it fails again, use another stick.",
    ),
    t(
        "usb.error.cannotUpdate",
        "This stick cannot be updated",
        "The files on it do not fit your new ones.",
        "Make the stick again from the start. That erases it.",
    ),
    t(
        "usb.error.noRoom",
        "Not enough room",
        "The new startup files need more free space on the stick.",
        "Remove files that you do not need, or make the stick again from the start.",
    ),
    t("usb.error.stopped", "Stopped", "You stopped before the stick was ready.", "Choose a stick when you want to begin again."),
    t(
        "usb.error.interrupted",
        "The last stick was not finished",
        "Making the USB stick was interrupted last time. The stick is not ready to use.",
        "Choose the stick again and start from the beginning.",
    ),
];
