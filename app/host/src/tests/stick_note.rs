use super::*;
use crate::StickNote;

#[test]
fn a_stick_that_was_left_half_finished_is_told_once() {
    let folder = TestFolder::new();
    assert!(!StickNote::left(&folder.0));

    let note = StickNote::begin(&folder.0).unwrap();
    assert!(!StickNote::left(&folder.0), "the work still goes on");
    // Hackbook ends in the middle.
    drop(note);
    assert!(StickNote::left(&folder.0));
    assert!(!StickNote::left(&folder.0));

    StickNote::begin(&folder.0).unwrap().end();
    assert!(!StickNote::left(&folder.0));
}
