use std::collections::BTreeSet;
use std::io::ErrorKind;

use hackbook_prepare::TablesError;
use hackbook_types::UserError;

use crate::texts::{text, TEXTS};
use crate::{AdminError, FoldersError, StoreError};

fn all() -> Vec<UserError> {
    use AdminError::*;
    let admin = [Declined, NotAllowed, NoPasswordWindow, CouldNotStart, Broken, TooSlow, Incomplete, NotYet];
    let store = [
        StoreError::UnknownPc,
        StoreError::NoRandomSource,
        StoreError::Damaged,
        StoreError::FromNewerApp,
        StoreError::NotMade(hackbook_smbios::identity::IdentityError::BadRandomSource),
        StoreError::Disk(ErrorKind::Other),
    ];
    let folders = [FoldersError::NoHome, FoldersError::Disk(ErrorKind::Other), FoldersError::NotYet];
    let admin = admin.into_iter().map(AdminError::user_error);
    admin.chain(store.iter().map(StoreError::user_error)).chain(folders.into_iter().map(FoldersError::user_error)).collect()
}

#[test]
fn every_error_has_words() {
    let used: BTreeSet<String> = all().iter().map(|error| error.message.key.as_str().to_owned()).collect();
    for error in all() {
        assert!(text(&error.message.key).is_some(), "{error:?}");
    }
    assert_eq!(used.len(), TEXTS.len());
    // These two have their words in `hackbook-prepare`.
    for error in [AdminError::Stopped, AdminError::Tables(TablesError::Empty)] {
        assert!(hackbook_prepare::texts::text(&error.user_error().message.key).is_some());
    }
}

#[test]
fn the_words_are_plain() {
    let jargon = ["acpi", "efi", "pkexec", "polkit", "root", "ocvalidate", "smbios", "plist", "uuid", "\u{2014}", "{"];
    for text in TEXTS {
        let all = format!("{} {} {}", text.title, text.body, text.next).to_lowercase();
        assert!(jargon.iter().all(|word| !all.contains(word)), "{}", text.key);
        assert!(!text.title.ends_with('.') && text.body.ends_with('.') && text.next.ends_with('.'));
    }
}
