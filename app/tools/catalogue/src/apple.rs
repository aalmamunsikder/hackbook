//! Asks Apple which image of macOS it has for each question in `sources.json`. It gets the
//! small signed list, never the image.

use std::fs;
use std::path::Path;

use hackbook_fetch::recovery::{look, AppleEfiKey, OsRandom};
use hackbook_fetch::{Cancel, Http, RecoveryRow};

use crate::{Naming, Stop};

/// The row with Apple's answer. It is kept in `answers`, for the same question only. To ask
/// again, delete the file.
pub fn answered(row: &RecoveryRow, answers: &Path, http: &dyn Http) -> Result<RecoveryRow, Stop> {
    let file = answers.join(format!("apple-{}.json", row.macos.name().replace(' ', "-")));
    let kept = fs::read(&file).ok().and_then(|json| serde_json::from_slice::<RecoveryRow>(&json).ok());
    if let Some(kept) = kept {
        if kept.seen.is_some() && *row == (RecoveryRow { seen: None, ..kept.clone() }) {
            return Ok(kept);
        }
    }
    let seen = look(http, &OsRandom, &AppleEfiKey, row, &Cancel::new()).named(row.macos)?;
    let new = RecoveryRow { seen: Some(seen), ..row.clone() };
    fs::write(&file, serde_json::to_vec_pretty(&new).named("the answers")?).named("the answers")?;
    Ok(new)
}
