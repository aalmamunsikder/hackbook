//! The English wording of every message in this crate.
//!
//! Each text has three parts: a short title, what it means, and what to do next. The next
//! step is empty when there is nothing to do. Words in braces are filled from the message.
//! The app may bring its own wording or another language; the keys stay the same.

use hackbook_types::{Message, MessageKey};

/// For Wi-Fi that the installer can't use. Whether the socket for a cable works is another question.
const ONLINE: &str = "Have a USB network adapter made for Mac ready. If this PC has a socket for a network cable that works in macOS, a cable is enough.";

/// The driver that Hackbook adds has none. ForbiddenItlwm is the other one.
macro_rules! airdrop {
    () => {
        "The usual driver has no AirDrop. A test driver can do it with newer Intel cards (AX200 and later)."
    };
}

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

/// `None` for a key of another crate.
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
    // --- what stops the user -----------------------------------------------------------
    t(
        "compat.noGpuInReport",
        "We could not find your graphics hardware",
        "The scan did not list any graphics device. That is a problem with the scan, not with your PC.",
        "Please check this PC again.",
    ),
    t(
        "compat.gpuNotKnown",
        "We don't know this graphics part yet",
        "Our list does not have {gpus} yet. That does not mean that it can't work, but we won't guess.",
        "Save the report so that we can add it, and look for a newer version of this app.",
    ),
    t(
        "compat.panelNotKnown",
        "We are not sure which chip runs your screen",
        "Your PC has two graphics chips. macOS can use {other}, but not {gpu}. We could not tell which of them your built-in screen is connected to.",
        "Please check this PC again with only the built-in screen in use.",
    ),
    t(
        "compat.noStorageInReport",
        "We could not find any drives",
        "The scan did not list any drives.",
        "Please check this PC again. If this PC has no drive inside, add one first.",
    ),
    t(
        "compat.cpuNotKnown",
        "We need another look at your processor",
        "Some details about {cpu} are missing. Without them, we can't say whether macOS will start.",
        "If you used a saved report, check that PC with this app itself. If you did that already, save the report so that we can look at it.",
    ),
    t(
        "compat.cpuNotInList",
        "We don't know this processor yet",
        "{cpu} is not in our list yet. That does not mean that it can't work, but we won't guess.",
        "Save the report so that we can add it, and look for a newer version of this app.",
    ),
    t(
        "compat.startedThroughOpenCore",
        "Start your PC the normal way first",
        "This PC was started through an OpenCore or Clover menu. That menu changes what programs see, so the scan may not describe your real PC.",
        "Restart, choose your normal system in the BIOS start menu, and check this PC again.",
    ),
    t(
        "compat.cpuNotSupported",
        "This processor cannot run macOS",
        "macOS for PCs needs a 64-bit Intel or AMD processor. {cpu} is a different kind.",
        "No setting can change this. macOS needs another PC.",
    ),
    t(
        "compat.cpuNobody",
        "macOS does not start on this processor",
        "Nobody we know of has started macOS on {cpu}.",
        "No setting can change this. macOS needs another PC.",
    ),
    t(
        "compat.cpuTooOld",
        "This processor is too old",
        "{cpu} is missing features that macOS needs.",
        "No setting can change this. macOS needs a PC with a newer processor.",
    ),
    t(
        "compat.noSupportedGpu",
        "macOS cannot use your graphics",
        "There is no working macOS driver for {gpus}, so the screen would stay black.",
        "If your PC has a slot for a graphics card, a supported one solves this, for example a Radeon RX 6600. Check the exact name before you buy: the RX 6500 XT and RX 7600 do not work. Without such a slot, this PC can't run macOS.",
    ),
    t(
        "compat.cardNotEnough",
        "macOS cannot use your graphics",
        "There is no working macOS driver for {gpus}, so the screen would stay black.",
        "Don't buy a graphics card for this. It may not be enough for this PC.",
    ),
    t(
        "compat.noSupportedGpuBuiltIn",
        "macOS cannot use the graphics of this PC",
        "There is no working macOS driver for {gpus}, and built-in graphics can't be swapped.",
        "This PC can't run macOS. You need another one for it.",
    ),
    t(
        "compat.laptopPanel",
        "Your built-in screen will not work in macOS",
        "The screen is connected to {gpu}, which macOS cannot use. The other graphics chip, {other}, can't show a picture on it.",
        "This PC can't run macOS. You need another one for it.",
    ),
    t(
        "compat.intelVmd",
        "A BIOS setting is hiding your drives",
        "A setting called Intel VMD is on. macOS can't see drives behind it, and we can't tell which drives you have. Windows may stop starting if you turn it off.",
        "Back up your files and save your BitLocker recovery key first. Then open the BIOS, set VMD to Off, save, and check this PC again. If Windows does not start, set VMD back to On.",
    ),
    t(
        "compat.intelRaid",
        "Your drives are in RAID mode",
        "macOS needs a mode called AHCI, and in RAID mode we can't tell which drives you have. Windows may stop starting if you change it.",
        "Back up your files and save your BitLocker recovery key first. Then open the BIOS, set the SATA mode to AHCI, save, and check this PC again. If Windows does not start, set it back to RAID.",
    ),
    t(
        "compat.amdRaid",
        "Your drives are in RAID mode",
        "macOS can't see drives in RAID mode, and we can't tell which drives you have. On AMD boards the setting is often called SATA Mode or NVMe RAID Mode. Windows may stop starting if you change it, and drives that are joined into one can lose their files.",
        "Back up your files and save your BitLocker recovery key first. Then open the BIOS, turn the RAID mode off or set it to AHCI, save, and check this PC again. If Windows does not start, set it back to RAID.",
    ),
    t(
        "compat.noUsableDrive",
        "macOS cannot use your drive",
        "macOS can't be installed on {drives}. Your files are fine.",
        "Another internal SSD solves this.",
    ),
    t(
        "compat.noInternalDrive",
        "macOS needs a drive inside your PC",
        "We found only drives that are connected from outside.",
        "Add an internal SSD of 120 GB or more, and check this PC again.",
    ),
    t(
        "compat.driveTooSmall",
        "Your drive is too small",
        "macOS needs a drive of at least 60 GB. We found only {drives}, and that is not enough.",
        "Add an internal SSD of 120 GB or more.",
    ),
    t(
        "compat.problemDrive",
        "Something has to come out first",
        "{drives} can crash macOS, even if macOS is on another drive. Your files are not changed.",
        "Take out what we named, or switch off its slot in the BIOS. Then check this PC again. If Windows is on it, Windows will not start until you undo this.",
    ),
    // --- one device ----------------------------------------------------------------------
    t("compat.device.yes", "{device} should work", "There is a macOS driver for it in every version we cover.", ""),
    t("compat.device.processorYes", "{device} should work", "Every macOS version we cover runs on it.", ""),
    t(
        "compat.device.processorPosed",
        "{device} should work",
        "No Mac has a processor like this, so Hackbook tells macOS that it is an older one. Every macOS version we cover should start that way. It may save less power than in Windows.",
        "",
    ),
    t(
        "compat.device.processorFew",
        "{device} should work in some versions",
        "People run macOS on this processor, in {releases}. Few of them have written down how, so expect to try some settings.",
        "Choose one of these versions.",
    ),
    t(
        "compat.device.processorNo",
        "{device} can't run macOS",
        "We know of nobody who has started macOS on it. It works in the system you use now as before.",
        "",
    ),
    t("compat.device.driveYes", "{device} should work", "Every macOS version we cover can use this drive.", ""),
    t(
        "compat.device.graphicsOff",
        "{device} will be off in macOS",
        "Your built-in screen is connected to the other graphics chip, and macOS can't switch between the two. It can still use some power. It works in Windows as before.",
        "",
    ),
    t(
        "compat.device.some",
        "{device} should work in some versions",
        "It should work without extra steps in macOS {releases}.",
        "Choose one of these versions if you need it.",
    ),
    t(
        "compat.device.hard",
        "{device} needs extra work",
        "It has no simple way to work in macOS. In macOS {releases} it needs an unfinished driver or changes to the system.",
        "Plan to do without it, or use another device.",
    ),
    t(
        "compat.device.processorHard",
        "{device} is an experiment",
        "We have no good source that says macOS runs well on it.",
        "Expect problems, and keep another system on this PC.",
    ),
    t(
        "compat.device.bluetoothYoung",
        "Bluetooth with {device} is an experiment",
        "Its driver is new and was tried with only a few chips. It is for macOS {releases}.",
        "Keep a mouse and a keyboard with a cable ready.",
    ),
    t(
        "compat.device.driveHard",
        "{device} is an experiment",
        "Drives like this have known problems in macOS, or we could not check it.",
        "Another internal SSD is safer.",
    ),
    t(
        "compat.device.graphicsHard",
        "{device} has no driver from Apple",
        "In macOS {releases}, it needs a driver from somebody else. Such a driver can be unfinished or change parts of the system.",
        "The list of versions shows what this app can prepare for your PC.",
    ),
    t(
        "compat.device.radeonTest",
        "{device} needs our test driver",
        "Apple left this card out. For macOS {releases}, Hackbook adds a driver of its own. It passes our checks, but nobody has reported a picture on a real card yet.",
        "The way back is easy: switch the PC off and take the stick out.",
    ),
    t(
        "compat.device.networkOpen",
        "{device} may not work",
        "Our sources do not agree about it in macOS {releases}. It may work or not.",
        "Have a USB network adapter made for Mac ready.",
    ),
    t(
        "compat.device.intelWifi",
        "{device} works with limits",
        concat!("It should work in macOS {releases}. In macOS {app}, it works only after the installation, with a small free app called HeliPort. ", airdrop!()),
        ONLINE,
    ),
    t(
        "compat.device.bluetoothNo",
        "Bluetooth will not work",
        "We have no macOS driver for {device}. The rest of your PC is not affected.",
        "Use a mouse, keyboard and headphones with a cable or with their own USB receiver.",
    ),
    t(
        "compat.device.fingerprintNo",
        "The fingerprint reader will not work",
        "macOS has no driver for {device}. The rest of your PC is not affected.",
        "Sign in with your password instead.",
    ),
    t(
        "compat.device.cardReaderBeta",
        "The card reader may not work",
        "The only macOS driver for {device} is still a test version.",
        "Have a USB card reader ready if you need one.",
    ),
    t(
        "compat.device.microphonesNo",
        "The built-in microphone will not work",
        "macOS has no driver for {device}. The speakers are a separate question.",
        "Use a USB headset, or a headset with a cable.",
    ),
    t(
        "compat.device.no",
        "{device} will not work",
        "We have no macOS driver for it. The rest of your PC is not affected, and it still works in the system you use now.",
        "",
    ),
    t(
        "compat.device.graphicsNo",
        "{device} will not work",
        "There is no macOS driver for it. If your PC has other graphics that work, this device is switched off in macOS only. It can still use some power.",
        "",
    ),
    t(
        "compat.device.radeonOtherChip",
        "{device} will not work",
        "Cards with this chip are sold as RX 580 or RX 590, but it is not the chip of the other cards with these names. macOS has no driver for it.",
        "",
    ),
    t(
        "compat.device.radeonNeedsNewerPc",
        "{device} will not work in this PC",
        "Apple left this card out. Hackbook has a driver for it, but only for macOS Sequoia. The graphics of Sequoia need a processor with a feature called AVX2, and Hackbook did not find it in yours.",
        "",
    ),
    t(
        "compat.device.radeonTooNew",
        "{device} will not work",
        "The macOS drivers for Radeon cards end with the RX 6000 series, and this card is newer. Hackbook knows no setting and no driver that changes that.",
        "",
    ),
    t(
        "compat.device.radeonNewest",
        "{device} will not work yet",
        "Volunteers are writing a driver for this card. It is new, and Hackbook does not add it yet.",
        "",
    ),
    t(
        "compat.device.graphicsVolunteers",
        "{device} will not work yet",
        "There is no driver that works on most PCs yet. Volunteers are working on one.",
        "",
    ),
    t(
        "compat.device.wifiMediaTek",
        "Hackbook has no driver for {device}",
        "Apple has no driver. There is a free test driver for macOS 15 and 26 by other people, AirportMtkWlan. Hackbook does not add it.",
        ONLINE,
    ),
    t(
        "compat.device.wifiMediaTekNew",
        "Hackbook has no driver for {device}",
        "Apple has no driver. Other people work on one for macOS 15 and 26. Hackbook does not add it. You can read about it at github.com/watchthelight-labs/WTLWireless.",
        ONLINE,
    ),
    t(
        "compat.device.wifiStick",
        "Hackbook has no driver for {device}",
        "Apple has no driver. A free test driver can make it work after the installation, in macOS Big Sur and newer: github.com/chris1111/macOS-RTL-WIFI.",
        ONLINE,
    ),
    t(
        "compat.device.cableNo",
        "The network cable will not work with {device}",
        "We have no macOS driver for it. The rest of your PC is not affected.",
        "If this is your only way to the internet, get a USB network adapter made for Mac before you start installing.",
    ),
    t(
        "compat.device.cableUnstable",
        "{device} may lose its connection",
        "In macOS {releases}, it has a driver that is not stable on every PC. In other versions it has none.",
        "Have a USB network adapter made for Mac ready.",
    ),
    t(
        "compat.device.soundVersionNo",
        "The built-in sound will not work",
        "There are several versions of {device}, and the macOS sound driver does not work with this one. Sound over HDMI, DisplayPort or USB does not need it.",
        "Use a USB headset or speakers.",
    ),
    t(
        "compat.device.driveNo",
        "macOS can't use {device}",
        "macOS can't be installed on this drive or read it. Your files on it are fine.",
        "Use another drive for macOS.",
    ),
    t(
        "compat.device.driveKeptAway",
        "Hackbook hides {device} from macOS",
        "Drives of this kind can crash macOS, so macOS will not see it. Your files on it are fine, and other systems still use it. We have not tried this on a real PC.",
        "If macOS stops while it starts, take this drive out or switch off its slot in the BIOS.",
    ),
    t(
        "compat.device.driveMayNotShow",
        "{device} may stay invisible",
        "It is connected to a kind of SATA port that macOS Big Sur and newer do not know. Hackbook adds a driver for it, but we can't tell whether it works here. If not, the installer does not show the drive. Your files on it are fine.",
        "Try it before you buy anything. If the installer does not show it, use another SATA port or an internal NVMe drive.",
    ),
    t(
        "compat.device.notKnown",
        "We don't know {device}",
        "It is not in our list. It may work or not. We can't tell.",
        "Save the report so that we can add it.",
    ),
    t(
        "compat.device.driveUnchecked",
        "We could not check {device}",
        "Some drives of this kind crash macOS and others are fine. The scan did not show which kind yours is.",
        "Use another drive for macOS if you can.",
    ),
    t(
        "compat.device.driveNameOnly",
        "We could not check {device}",
        "The scan shows its name, but not everything that we compare. Some drives crash macOS. We know nothing bad about this one.",
        "If you have a drive that we could check, it is the safer choice.",
    ),
    // --- why a release is not possible ------------------------------------------------------
    t(
        "compat.release.noProcessor",
        "{release} does not run on your processor",
        "{cpu} is not able to run this version.",
        "",
    ),
    t(
        "compat.release.noGraphics",
        "No picture in {release}",
        "This version has no working driver for {gpus}.",
        "Choose another version if one is offered.",
    ),
    t(
        "compat.release.graphicsNotKnown",
        "We can't tell if {release} would show a picture",
        "We don't know enough about the graphics of this PC.",
        "Please check this PC again.",
    ),
    t(
        "compat.release.noDrive",
        "No drive for {release}",
        "None of the drives in this PC can take this version.",
        "Another internal SSD solves this.",
    ),
    t(
        "compat.noMacModel",
        "No Mac fits this PC with {release}",
        "macOS runs only on a PC that presents itself as a certain Mac. We know none that fits this PC and {release}.",
        "Choose another version if one is offered.",
    ),
    t(
        "compat.release.cardNeedsNewer",
        "Your graphics card needs a newer macOS",
        "It does not work in {release}, and no Mac fits the other graphics of this PC.",
        "Choose a newer macOS. Your graphics card should work there.",
    ),
    // --- what to know about a release that is possible -----------------------------------------
    t(
        "compat.release.cableMove",
        "Move your monitor cable",
        "In {release}, the picture comes from {to}. With the cable in {from}, the screen stays black.",
        "Plug your monitor into a socket of {to} before you start macOS.",
    ),
    t(
        "compat.release.plugMonitor",
        "Check where your monitor is plugged in",
        "In {release}, the picture comes from {gpu}. We could not see which socket your monitor uses.",
        "Plug your monitor into a socket of {gpu} before you start macOS.",
    ),
    t(
        "compat.release.secondScreenDark",
        "Your second screen will stay dark",
        "It is connected to {gpu}, which has to be off in {release}. The built-in screen is not affected.",
        "Use the built-in screen, or try another socket.",
    ),
    t(
        "compat.release.panelNotSure",
        "This version needs a certain chip for your screen",
        "{release} works here only if your built-in screen is connected to {gpu}. We could not see whether it is. If not, the screen stays black.",
        "Check this PC again with only the built-in screen in use before you choose this version.",
    ),
    t(
        "compat.release.vgaOnly",
        "The VGA socket will not work",
        "Your monitor uses VGA, the old blue plug. macOS shows no picture there.",
        "Use HDMI, DVI or DisplayPort instead.",
    ),
    t(
        "compat.release.rootPatch",
        "The graphics need a changed system",
        "Apple removed the driver for {gpu}. A tool called OpenCore Legacy Patcher can bring it back in {release}, but it turns off some protections, and you have to repeat it after updates.",
        "Choose an older version if you want to avoid this.",
    ),
    t(
        "compat.release.driverPackage",
        "The graphics need an extra driver",
        "{gpu} works in {release} only after you install a driver package inside macOS. Until then, the picture is slow and plain.",
        "Plan time for this step after the installation.",
    ),
    t(
        "compat.release.communityGraphics",
        "The graphics need an unofficial driver",
        "Apple has no driver for {gpu}. In {release}, it shows a picture only with a driver that volunteers wrote. Picture errors and crashes are possible.",
        "Choose a version without this note if there is one.",
    ),
    t(
        "compat.release.radeonTest",
        "Your graphics card runs with a test driver",
        "Apple left {gpu} out, so Hackbook adds a driver of its own. Nobody has reported a picture on a real card yet, and the screen may stay black.",
        "If it stays black, look under What do you see? in your startup files. There is a way to start with a plain picture.",
    ),
    t(
        "compat.release.slowGraphics",
        "The graphics will be slow",
        "In {release}, {gpu} can't use Metal, the graphics system that modern Mac apps need. Many apps will be slow or won't open.",
        "Choose a version without this note if there is one.",
    ),
    t(
        "compat.release.graphicsUntried",
        "The graphics are an experiment",
        "Support for {gpu} in {release} is new or unproven. The screen may stay black.",
        "Choose a version without this note if there is one.",
    ),
    t(
        "compat.release.needsVersion",
        "{device} needs version {minimum} or newer",
        "The first versions of {release} do not know it. The installer downloads the newest version, so this is normally no problem.",
        "",
    ),
    t(
        "compat.release.tahoeAmd",
        "Radeon graphics can still have problems in Tahoe",
        "The drivers that Hackbook adds repair a known crash at the start of macOS Tahoe. On some PCs, {gpu} may still show no picture.",
        "macOS Sequoia is the safer choice.",
    ),
    t(
        "compat.release.tahoeProcessor",
        "Tahoe on AMD processors is new",
        "macOS needs special changes to run on {cpu}. Those for Tahoe are newer than the others, and we have not tried them on a real PC.",
        "macOS Sequoia is the safer choice.",
    ),
    t(
        "compat.release.oldProcessor",
        "This version was not made for your processor",
        "{cpu} is missing a feature that {release} expects. There is a way around it, but updates are large, and Apple can break it at any time.",
        "Choose macOS Monterey or older if you can.",
    ),
    t(
        "compat.release.processorUntried",
        "Your processor is an experiment",
        "We have no good source that says {release} runs well on {cpu}.",
        "Expect problems, and keep another system on this PC.",
    ),
    t(
        "compat.release.boardMayStop",
        "macOS may need a second try on this mainboard",
        "Some mainboards for {cpu} need a setting that nobody can know in advance. Without it, macOS stops at the start.",
        "If that happens, Hackbook has other settings to try. Keep another system on this PC.",
    ),
    t(
        "compat.release.processorNotSure",
        "We are not sure about your processor",
        "macOS does not know {cpu}, so the files make it look like another one. We found no proof that this works in {release}.",
        "Keep another system on this PC.",
    ),
    t(
        "compat.release.oldLaptopSound",
        "Sound may not work on this laptop",
        "Laptops of this age need a correction, and Hackbook adds it. We have no report yet that it was enough.",
        "If you hear nothing in macOS, use a USB headset or speakers.",
    ),
    t(
        "compat.release.driveUntried",
        "Your drive is an experiment",
        "Every drive that {release} could use here has known problems, or we could not check it.",
        "Another internal SSD is safer.",
    ),
    t(
        "compat.release.driveMayNotShow",
        "The installer may not show your drive",
        "{release} does not know the SATA port that your drive uses. Hackbook adds a driver, but it may not help here. Then the installer does not show the drive.",
        "If so, use another SATA port or an NVMe drive.",
    ),
    t(
        "compat.release.tahoe",
        "macOS Tahoe is an experiment",
        "Support for Tahoe on PCs is still new. Expect problems.",
        "Choose another version for important work.",
    ),
    t(
        "compat.release.tahoeSound",
        "Speakers and headphone socket may stay silent",
        "Apple removed the driver for built-in PC sound in macOS Tahoe. Hackbook adds an unofficial one that does not work in every PC. Sound through HDMI, DisplayPort and USB does not need it.",
        "Have a USB headset or speakers ready, or choose macOS Sequoia.",
    ),
    t(
        "compat.release.tahoeSoundPatched",
        "Sound needs one more step",
        "Apple removed the driver for built-in PC sound in macOS Tahoe. The tool that brings back the graphics can bring it back too, but nobody has confirmed that on this PC.",
        "Have a USB headset or speakers ready, or choose macOS Sequoia.",
    ),
    t(
        "compat.release.noInternetInInstaller",
        "The installer has no internet",
        "The installer downloads macOS from Apple. Your network devices work in {release} only after it is installed.",
        "Get a USB network adapter made for Mac before you start.",
    ),
    t(
        "compat.release.noInternet",
        "No internet in {release}",
        "None of your network devices work in this version. The installer needs internet to download macOS.",
        "Get a USB network adapter made for Mac before you start.",
    ),
    t(
        "compat.release.internetNotSure",
        "We are not sure about the internet",
        "The installer downloads macOS from Apple. We can't tell whether a network device of this PC works in {release}.",
        "Have a USB network adapter made for Mac ready, just in case.",
    ),
    t(
        "compat.release.cableUnstable",
        "The network cable may lose its connection",
        "The installer downloads macOS from Apple through {cable}. Its driver is not stable on every PC, and a lost connection can stop the installation.",
        "Have a USB network adapter made for Mac ready before you start.",
    ),
    t(
        "compat.release.intelWifi",
        "Wi-Fi works, also while installing",
        "In {release}, {wifi} should work in the installer and afterwards, with the normal Wi-Fi menu. The usual driver has no AirDrop.",
        "Have your Wi-Fi password ready.",
    ),
    t(
        "compat.release.intelWifiInstallerOpen",
        "Wi-Fi may not work while installing",
        "{wifi} should work in {release}, with the normal Wi-Fi menu. We can't tell whether the installer can use it too. The usual driver has no AirDrop. From macOS 14.4 on, iMessage and FaceTime may not work either, as the project behind the driver reports.",
        ONLINE,
    ),
    t(
        "compat.release.intelWifiAfterwards",
        "Wi-Fi works only after installing",
        concat!("The installer of {release} can't use {wifi}. Afterwards you connect with a small free app called HeliPort. ", airdrop!()),
        ONLINE,
    ),
    t(
        "compat.release.intelWifiOpen",
        "Wi-Fi may not work",
        "The installer of {release} can't use {wifi}. We can't tell whether it works afterwards. The usual driver has no AirDrop.",
        ONLINE,
    ),
    t(
        "compat.release.wifiRemoved",
        "Wi-Fi will not work in this version",
        "Apple removed the driver for {wifi}. We leave it off, because the usual way to bring it back changes the system. For newer cards of this kind there is also a young driver. If yours is one of them, Hackbook offers it after you have installed macOS.",
        "Use a USB network adapter made for Mac, or a network cable if your socket for it works in macOS. Or choose macOS Ventura or older if {wifi} matters to you.",
    ),
    t(
        "compat.release.wifiPatched",
        "Wi-Fi works only after one more step",
        "Apple removed the driver for {wifi}. The tool that brings back the graphics in {release} brings back this Wi-Fi too, after macOS is installed.",
        "Until then, use a USB network adapter made for Mac, or a network cable if your socket for it works in macOS.",
    ),
    t(
        "compat.release.noUpdates",
        "No more security updates",
        "Apple has stopped fixing security problems in {release}.",
        "Don't use it for banking or important accounts.",
    ),
    // --- why we suggest a release ---------------------------------------------------------------
    t("compat.reason.offered", "We can set it up", "This app can prepare this version for your kind of PC.", ""),
    t("compat.reason.notExperimental", "Not an experiment", "All important parts use well-known ways.", ""),
    t("compat.reason.appleGraphics", "Apple's own graphics driver", "Your graphics should run at full speed.", ""),
    t("compat.reason.securityUpdates", "Security updates", "Apple still fixes security problems in it.", ""),
    t("compat.reason.soundOrBluetooth", "Sound or Bluetooth", "Built-in sound, Bluetooth or both should work.", ""),
    t("compat.reason.bestOfAll", "The best match", "It fits this PC better than the other versions.", ""),
    // --- about the whole report -------------------------------------------------------------------
    t(
        "compat.notTested",
        "This is a prediction",
        "It comes from published lists and guides. Nobody on our side has tried macOS on a PC like yours.",
        "Keep a backup, and keep a way back to your present system.",
    ),
    t(
        "compat.suggestionHasNoUpdates",
        "The best match is an old macOS",
        "{release} suits your hardware best, but Apple has stopped fixing security problems in it.",
        "Don't use it for banking or important accounts.",
    ),
    t(
        "compat.newerPossible",
        "A newer macOS may be possible",
        "{release} may also run on this PC, but it needs more work or is less certain than {suggested}.",
        "Look at its notes before you choose it.",
    ),
    t(
        "compat.openCoreNotChecked",
        "Did this PC start the normal way?",
        "We could not tell whether an OpenCore or Clover menu was used. Such a menu changes what the scan sees.",
        "If you used one, start without it and check this PC again.",
    ),
    t(
        "compat.virtualMachine",
        "This looks like a virtual computer",
        "The scan describes a computer that exists only as a program, not your real PC.",
        "Run this app directly on the PC that you want to use.",
    ),
    t(
        "compat.realMac",
        "This looks like a Mac",
        "This app is for PCs. A Mac gets macOS from Apple directly. If Apple has no newer macOS for your Mac, the free app OpenCore Legacy Patcher may bring one.",
        "Use Apple's own installer. If Apple offers nothing newer, look at OpenCore Legacy Patcher.",
    ),
    t(
        "compat.repairSystem",
        "The scan ran in a repair system",
        "The Windows repair system does not show all devices.",
        "Start Windows normally and check this PC again.",
    ),
    t(
        "compat.legacyStart",
        "Your PC starts in an older mode",
        "macOS needs the newer mode, called UEFI. If Windows was installed in the old mode, it will not start after you switch.",
        "Don't change this setting yet. Back up your files first.",
    ),
    t(
        "compat.shapeNotKnown",
        "Is this a laptop or a desktop?",
        "We could not tell, so we treated it as a desktop. Laptops need other settings.",
        "Please tell us which one it is.",
    ),
    t(
        "compat.server",
        "This looks like a server",
        "Servers often have parts that macOS was never made for. Our result is less certain here.",
        "",
    ),
    t(
        "compat.cameraNo",
        "The built-in camera will not work",
        "macOS has no driver for it. A USB camera does work.",
        "",
    ),
    t(
        "compat.surface",
        "A Surface is an experiment",
        "Its keyboard, touchpad and battery need a special driver. Hackbook adds it, but nobody has tried it with Hackbook yet. The cameras do not work.",
        "Keep a USB keyboard and mouse ready.",
    ),
    t(
        "compat.screenOnCard",
        "This kind of laptop is an experiment",
        "Its screen hangs on the graphics card. Few laptops like this have run macOS, and the screen may stay black.",
        "Have another monitor ready to try.",
    ),
    t(
        "compat.panelGuessed",
        "We are not sure which chip runs your screen",
        "We expect {gpu}, which is the usual choice.",
        "Check this PC again with only the built-in screen in use if you want to be sure.",
    ),
    t(
        "compat.keplerUnstable",
        "This graphics card can be unstable",
        "{gpu} has a known memory problem in macOS.",
        "Another card is safer.",
    ),
    t(
        "compat.driveKeptAway",
        "Hackbook keeps macOS away from a drive",
        "{drives} can crash macOS, so Hackbook hides {drives} there. Your files are fine, and other systems still work as before. We have not tried this on a real PC.",
        "If macOS stops while it starts, take out what we named, or switch off its slot in the BIOS.",
    ),
    t(
        "compat.driveHidden",
        "A BIOS setting has to change later",
        "macOS can't see {drives} as long as a setting called VMD or RAID is on. Windows may stop starting after the change.",
        "Don't change it yet. We tell you when, after your files and your BitLocker recovery key are safe.",
    ),
    t(
        "compat.driveModeNotKnown",
        "One BIOS setting to look at later",
        "The scan does not show how this PC connects {drives}. That is common and often means nothing. Only if a setting called VMD or RAID turns out to be on, it has to change, and Windows may stop starting after that.",
        "You don't have to do anything now. We tell you when to look, after your files and your BitLocker recovery key are safe.",
    ),
    t(
        "compat.driveModeSeen",
        "A BIOS setting may have to change later",
        "A setting called VMD or RAID is on in this PC. It may hide {drives} from macOS, and then it has to change. Windows may stop starting after that.",
        "Don't change it yet. We tell you when, after your files and your BitLocker recovery key are safe.",
    ),
    t(
        "compat.driveNotFullyRead",
        "We could not read a drive completely",
        "A setting may hide {drives} from macOS, and the scan did not show both name and size. You could erase the wrong drive later.",
        "Choose another drive for macOS, or check this PC again.",
    ),
    t(
        "compat.driveUnchecked",
        "We could not check a drive",
        "Some drives like {drives} crash macOS and others are fine. The scan did not show which kind you have.",
        "Use another drive for macOS if you can.",
    ),
    t(
        "compat.driveRisky",
        "This drive may cause crashes",
        "Some people have crashes with {drives} in macOS. There is a known way around it, but it does not always help.",
        "Use another drive for macOS if you can.",
    ),
    t(
        "compat.driveMayNotShow",
        "macOS may not see a drive",
        "macOS Big Sur and newer do not know the SATA port of {drives}. Hackbook adds a driver, but it may not help here. Then the installer does not show the drive.",
        "If so, use another SATA port or an NVMe drive.",
    ),
    t(
        "compat.drive.intel600p",
        "This drive often causes problems",
        "Many people had problems with {drives} in macOS.",
        "Use another drive for macOS if you can.",
    ),
    t(
        "compat.drive.samsung970",
        "Update your Samsung drive first",
        "With {drives}, macOS runs reliably only after an update of the software inside the drive.",
        "Back up your files, then install the update with Samsung's Magician program.",
    ),
    t(
        "compat.driveTight",
        "Your drive is a little small",
        "macOS fits on {drives}, but updates need a lot of free space.",
        "We recommend 120 GB or more.",
    ),
    t(
        "compat.driveSizeNotKnown",
        "The drive size is not in the scan",
        "That is normal and no sign of a problem. We could not see the size of {drives}. macOS needs at least 60 GB.",
        "If you are not sure, look up the size before you choose the drive for macOS.",
    ),
    t(
        "compat.lastForPcs",
        "macOS 27 is not for this PC",
        "Apple made it only for its own chips. Volunteers have started it on a few PCs. Hackbook does not support it, and it is not for daily use.",
        "",
    ),
    // --- questions that need a yes ------------------------------------------------------------------
    t(
        "compat.consent.experimental",
        "Try an experimental version?",
        "Something important in it is new or unproven. It may not start, or stop working after an update.",
        "Say yes only if this PC has no important work on it.",
    ),
    t(
        "compat.consent.rootPatching",
        "Change protected parts of macOS?",
        "Your graphics need it in this version. Some protections of macOS are then off, small updates stop working, and you repeat the step after each update.",
        "Say no if an older version is good enough for you.",
    ),
    t(
        "compat.consent.trustDriver",
        "Use a graphics driver from a volunteer?",
        "Your graphics need it, because Apple has no driver for them. Some protections of macOS are then off, and macOS trusts everything that the person who made the driver has signed. An update of macOS can stop it.",
        "Say yes only if this PC has no important work or accounts on it.",
    ),
    t(
        "compat.consent.lessProtection",
        "Use a graphics driver from volunteers?",
        "Your graphics need it, because Apple has no driver for them. Several protections of macOS are then off, so harmful programs have it easier. An update of macOS can stop the driver.",
        "Say yes only if this PC has no important work or accounts on it.",
    ),
    t(
        "compat.consent.noSecurityUpdates",
        "Use a macOS without security updates?",
        "Apple has stopped fixing security problems in it.",
        "Say yes only if you don't use it for banking or important accounts.",
    ),
    t(
        "compat.consent.externalDrive",
        "Install on a drive outside the PC?",
        "We found no proof that your PC has {drives} inside its case. macOS crashes if its drive is unplugged, and drives outside are often slow.",
        "An internal drive is better.",
    ),
    t(
        "compat.consent.riskyDrive",
        "Use a drive with known problems?",
        "macOS may crash with {drives}, and files could be damaged.",
        "Use another drive if you can. If not, keep good backups.",
    ),
    t(
        "compat.consent.driveModeChange",
        "Change the drive mode in the BIOS later?",
        "macOS can't see {drives} until a setting called VMD or RAID is changed. Windows may stop starting after that.",
        "Say yes only after your files and your BitLocker recovery key are safe.",
    ),
    t(
        "compat.consent.driveModeCheck",
        "Check the drive mode in the BIOS later?",
        "The scan does not show how this PC connects {drives}. Only if a setting called VMD or RAID turns out to be on, it has to change, and Windows may stop starting after that.",
        "Say yes only after your files and your BitLocker recovery key are safe.",
    ),
    t(
        "compat.consent.driveModeSeen",
        "Change the drive mode in the BIOS later?",
        "A setting called VMD or RAID is on in this PC. It may hide {drives} from macOS, and then it has to change. Windows may stop starting after that.",
        "Say yes only after your files and your BitLocker recovery key are safe.",
    ),
    // --- why there is no plan yet ----------------------------------------------------------------------
    t(
        "compat.choice.notAvailable",
        "{release} can't be set up on this PC",
        "Something in this PC stands in its way. The result page shows what it is.",
        "Choose another version, or solve the problem on the result page first.",
    ),
    t(
        "compat.choice.wrongVersion",
        "That number belongs to another macOS",
        "{version} is not a version of {release}.",
        "Choose a matching version number, or leave the field empty.",
    ),
    t(
        "compat.choice.versionTooEarly",
        "That version is too early",
        "{device} needs macOS {minimum} or newer.",
        "Choose a newer version number, or leave the field empty.",
    ),
    t(
        "compat.choice.noDrive",
        "Where should macOS live?",
        "You have not chosen a drive yet. We never choose one for you.",
        "Choose the drive for macOS.",
    ),
    t(
        "compat.choice.driveNotUsable",
        "macOS can't go on this drive",
        "{drive} is too small for this version, does not work with it, or is no longer there.",
        "Choose another drive.",
    ),
    t(
        "compat.choice.driveNotIdentified",
        "We can't be sure which drive this is",
        "A setting may hide this drive from macOS, and its name or size is missing. You could erase the wrong drive later, so we stop here.",
        "Check this PC again, or choose another drive.",
    ),
    t(
        "compat.choice.displayNotAllowed",
        "This device can't show the picture",
        "{gpu} does not work in this version, or your screen is not connected to it.",
        "Go back to our own choice.",
    ),
    t(
        "compat.choice.agreeExperimental",
        "Please read the note about experiments",
        "This version is experimental on your PC. We need your yes before we go on.",
        "Read the note and decide.",
    ),
    t(
        "compat.choice.agreeRootPatching",
        "Please read the note about the graphics",
        "This version changes protected parts of macOS. We need your yes before we go on.",
        "Read the note and decide.",
    ),
    t(
        "compat.choice.agreeLessProtection",
        "Please read the note about the graphics driver",
        "This version needs a driver from volunteers, and macOS with less protection. We need your yes before we go on.",
        "Read the note and decide.",
    ),
    t(
        "compat.choice.agreeNoUpdates",
        "Please read the note about security updates",
        "Apple no longer updates this version. We need your yes before we go on.",
        "Read the note and decide.",
    ),
    t(
        "compat.choice.agreeExternalDrive",
        "Please read the note about this drive",
        "The drive is outside your PC, or we could not tell. We need your yes before we go on.",
        "Read the note and decide.",
    ),
    t(
        "compat.choice.agreeRiskyDrive",
        "Please read the note about this drive",
        "The drive is known for problems in macOS. We need your yes before we go on.",
        "Read the note and decide.",
    ),
    t(
        "compat.choice.agreeDriveModeChange",
        "Please read the note about the drive mode",
        "A BIOS setting has to change, or may have to, before macOS can use this drive. Windows may stop starting then. We need your yes before we go on.",
        "Read the note and decide.",
    ),
    t(
        "compat.choice.internal",
        "Something went wrong on our side",
        "The app made a plan that contradicts itself, so it stopped. Nothing on your PC was changed.",
        "Please check this PC again. If it happens again, send us a report.",
    ),
    t(
        "compat.dataMissing",
        "This app is incomplete",
        "A part of our hardware list is missing. Nothing on your PC was changed.",
        "Download the app again.",
    ),
    // --- what the plan does ------------------------------------------------------------------------------
    t("compat.decision.processor", "Your processor", "The settings follow your kind of processor.", ""),
    t("compat.decision.displayBest", "The picture", "The best supported graphics device shows the picture.", ""),
    t("compat.decision.displayBuiltIn", "The picture", "The chip behind your built-in screen shows the picture.", ""),
    t("compat.decision.displayByUser", "The picture", "The graphics device that you chose shows the picture.", ""),
    t(
        "compat.decision.displayForModel",
        "The picture",
        "macOS runs only on a PC that presents itself as a certain Mac. One fits here only if this device shows the picture.",
        "",
    ),
    t(
        "compat.decision.graphicsOff",
        "Other graphics are off in macOS",
        "macOS can't use them, or they would disturb the picture. They can still use some power. Windows uses them as before.",
        "",
    ),
    t(
        "compat.decision.graphicsHelper",
        "Built-in graphics help out",
        "They speed up video but show no picture.",
        "Don't plug a monitor into them.",
    ),
    t(
        "compat.decision.cable",
        "The monitor cable has to move",
        "The picture comes from another socket than now.",
        "Move the cable before you start macOS.",
    ),
    t("compat.decision.drive", "The drive for macOS", "You chose this drive.", ""),
    t(
        "compat.decision.driveModeLater",
        "The drive mode changes later",
        "We prepare everything first. The BIOS setting changes in the last step.",
        "Don't change it yet.",
    ),
    t(
        "compat.decision.driveModeCheck",
        "The drive mode is checked later",
        "The scan does not show how this PC connects the drive. We prepare everything first. You look at the BIOS in the last step.",
        "Don't change it yet.",
    ),
    t(
        "compat.decision.internetCable",
        "Internet through a cable",
        "The installer should get online through your network cable.",
        "Connect the cable before you start.",
    ),
    t(
        "compat.decision.internetWifi",
        "Internet through Wi-Fi",
        "Your Wi-Fi should work in the installer.",
        "Have your Wi-Fi password ready.",
    ),
    t(
        "compat.decision.internetOpen",
        "Internet is still open",
        "No network device of this PC is sure to work in the installer.",
        "Get a USB network adapter made for Mac before you start.",
    ),
    // --- the answer of an empty support list --------------------------------------------------------------
    t(
        "support.notListed",
        "It may be possible, but we can't set it up yet",
        "We offer a version only after a complete installation on a PC of the same kind. That has not happened yet for yours.",
        "Look for a newer version of this app later.",
    ),
    t(
        "support.ring1NotTested",
        "Your kind of PC is next in line",
        "We plan to offer this version for PCs like yours first. No complete installation has been done yet.",
        "Look for a newer version of this app soon.",
    ),
    t(
        "support.notTested",
        "Planned, but not ready",
        "This should be possible, but no complete installation has been done on a PC like yours.",
        "Look for a newer version of this app later.",
    ),
    t(
        "support.tahoeExperimental",
        "macOS Tahoe is not ready yet",
        "Tahoe on PCs is still an experiment, and no complete installation has been done.",
        "Choose another version, or wait for a newer version of this app.",
    ),
];
