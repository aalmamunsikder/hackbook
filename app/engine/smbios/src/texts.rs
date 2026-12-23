//! The English wording of every message in this crate, in the same form as the texts of
//! `hackbook-compat`. The app looks up a key in both.
//!
//! Each text has three parts: a short title, what it means, and what to do next. The next
//! step is empty when there is nothing to do. Words in braces are filled from the message.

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

/// `None` for a key of another crate.
pub fn text(key: &MessageKey) -> Option<&'static Text> {
    TEXTS.iter().find(|text| text.key == key.as_str())
}

/// The text of a message, with its gaps filled.
pub fn fill(message: &Message) -> Option<Filled> {
    let text = text(&message.key)?;
    // Goes through the text once, so a name with braces cannot open a new gap.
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

/// Only for PCs that may have room for a card. The card itself starts with version 12.1.
const CARD_TIP: &str = "If your PC has a slot for a graphics card, a supported one solves this, for example a Radeon RX 6600 with macOS Monterey or newer.";
/// The same words as in `hackbook-compat`.
const NEVER: &str = "This PC can't run macOS. You need another one for it.";

pub const TEXTS: &[Text] = &[
    // --- no Mac model for this kind of PC. The only gap here is {release}, because the report of
    // --- hackbook-compat carries nothing else ----------------------------------------------------
    t(
        "smbios.noModel.firstGeneration",
        "This processor is older than we cover",
        "macOS runs only on a PC that presents itself as a certain Mac. We have none yet for the first Core processors and older ones.",
        "Look for a newer version of this app later.",
    ),
    t(
        "smbios.noModel.newGraphics",
        "No Mac has graphics like these",
        "The graphics inside your processor are newer than those of every Mac with an Intel processor. So no Mac fits as long as they show the picture.",
        CARD_TIP,
    ),
    t(
        "smbios.noModel.graphicsCannotChange",
        "No Mac has graphics like these",
        "macOS runs only on a PC that presents itself as a certain Mac. None fits the graphics of this PC, and built-in graphics can't be swapped.",
        NEVER,
    ),
    t(
        "smbios.noModel.smallProcessor",
        "No Mac has a processor like this",
        "It is a small processor that saves power. Apple never used this kind, so no Mac fits.",
        NEVER,
    ),
    t(
        "smbios.noModel.iceLakeDesktop",
        "Apple used this processor only in laptops",
        "Your PC is not a laptop, so we have no Mac that fits yet.",
        "Look for a newer version of this app later.",
    ),
    t(
        "smbios.noModel.chipsetGraphics",
        "No Mac fits these built-in graphics",
        "The graphics are part of the main board, and we have no Mac that fits them.",
        CARD_TIP,
    ),
    t(
        "smbios.noModel.laptopScreenOnCard",
        "We can't set up this laptop yet",
        "Its screen is connected to the separate graphics chip.",
        "Some laptops can switch this in the BIOS. If yours can, switch it and check this PC again.",
    ),
    t(
        "smbios.noModel.laptopOnlyOnCard",
        "We can't set up this laptop yet",
        "Its screen is connected to the separate graphics chip. No Mac fits the graphics inside your processor either, so a change in the BIOS does not help.",
        "Look for a newer version of this app later.",
    ),
    t(
        "smbios.noModel.macosTooNew",
        "{release} is too new for this PC",
        "Every Mac like this PC stopped at an older macOS.",
        "Choose an older macOS.",
    ),
    t(
        "smbios.noModel.macosTooOld",
        "{release} is too old for this PC",
        "The first Mac like this PC came with a newer macOS.",
        "Choose a newer macOS.",
    ),
    t(
        "smbios.noModel.screenOnIntelGraphics",
        "{release} needs your screen on the graphics card",
        "Every Mac that fits here gets its picture from a graphics card, not from the processor.",
        "Let the card show the picture, and plug your monitor into the card.",
    ),
    t(
        "smbios.noModel.partsDoNotFit",
        "Something in the scan does not add up",
        "It names a processor and graphics that are never in the same PC. The scan is probably wrong, not your PC.",
        "Please check this PC again.",
    ),
    // --- a fact is missing ---------------------------------------------------------------------------
    t(
        "smbios.missing.shape",
        "Is this a laptop or a desktop?",
        "We could not tell, and the matching Mac depends on it.",
        "Please tell us which one it is.",
    ),
    t(
        "smbios.missing.graphicsKind",
        "Which kind of graphics is this?",
        "We could not tell whether a graphics device is a separate card or part of the processor. The matching Mac depends on it.",
        "Please check this PC again.",
    ),
    t(
        "smbios.missing.graphicsFamily",
        "Which graphics card is this?",
        "The scan did not show the exact kind of your graphics card. The matching Mac depends on it.",
        "Please check this PC again.",
    ),
    t(
        "smbios.missing.processor",
        "We don't know this processor yet",
        "We can't tell how old your processor is. The matching Mac depends on it, and we won't guess.",
        "Save the report so that we can add it, and look for a newer version of this app.",
    ),
    t(
        "smbios.missing.cores",
        "How many cores does your processor have?",
        "The scan did not show it, and the matching Mac depends on it.",
        "Please tell us the number. The maker's page about your processor has it. Don't use the number of threads, which is often twice as high.",
    ),
    t(
        "smbios.missing.other",
        "We need one more detail",
        "The scan is missing something that we need to find the matching Mac.",
        "Please check this PC again.",
    ),
    // --- a choice that does not fit ---------------------------------------------------------------------
    t(
        "smbios.versionTooOld",
        "That version is too early for this PC",
        "The matching Mac is {model}. It needs macOS {needs} or newer.",
        "Choose a newer version number, or leave the field empty.",
    ),
    t(
        "smbios.wrongVersion",
        "That number belongs to another macOS",
        "{version} is not a version of {release}.",
        "Choose a matching version number, or leave the field empty.",
    ),
    t(
        "smbios.modelNotAllowed",
        "{model} does not fit here",
        "This Mac does not go with your PC and the macOS version that you chose.",
        "Go back to our own choice.",
    ),
    // --- something went wrong -------------------------------------------------------------------------------
    t(
        "smbios.noGraphics",
        "Nothing would show a picture",
        "All graphics of this PC are off in this plan, so we can't choose a matching Mac.",
        "Go back to our own choice of graphics, or check this PC again.",
    ),
    t(
        "smbios.planMismatch",
        "The plan belongs to another scan",
        "It names parts that the scan of this PC does not have. Nothing on your PC was changed.",
        "Please check this PC again.",
    ),
    t(
        "smbios.dataMissing",
        "This app is incomplete",
        "A part of our list of Macs is missing. Nothing on your PC was changed.",
        "Download the app again.",
    ),
    // --- notes beside the model ---------------------------------------------------------------------------------
    t(
        "smbios.uncertain",
        "We had to guess one setting",
        "macOS runs only on a PC that presents itself as a certain Mac. We chose the one that seems to fit best, but no good source says that it does. Your PC may not start with it.",
        "If it doesn't, look for a newer version of this app.",
    ),
    t(
        "smbios.placeholderBoardCode",
        "One number is a stand-in",
        "We don't know one part of the numbers that belong to {model}, so we use a neutral value. macOS does not need it. Apple's online services might.",
        "",
    ),
    t(
        "smbios.builtInGraphicsOff",
        "Only the graphics card is used",
        "{model} has no graphics inside its processor, so macOS leaves yours alone. The card shows the picture.",
        "Plug your monitor into the card.",
    ),
    // --- why this model --------------------------------------------------------------------------------------------
    t("smbios.matchesProcessor", "It matches your processor", "This Mac has a processor of the same kind.", ""),
    t(
        "smbios.closestSupported",
        "The closest Mac for this macOS",
        "Macs that are more like your PC do not run this version.",
        "",
    ),
    t(
        "smbios.noBuiltInGraphics",
        "It suits a PC with a graphics card",
        "This Mac gets its picture from a graphics card, like your PC.",
        "",
    ),
    t("smbios.chosenByUser", "You chose this Mac", "It is not our own choice, so nobody vouches for it.", ""),
];
