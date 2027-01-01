//! The design text a variant keeps, and the design at a history step.

use super::{UUID_A, UUID_B, round_brilliant, session_of, steeper_crown};
use crate::{
    EditorSession,
    variants::{
        capture,
        origin::{OpenDesign, edit_stamp},
        replacement_edit, texts,
    },
};

/// A session on the round brilliant with one step, which steepens the crown.
fn one_step_session() -> EditorSession {
    let base = round_brilliant();
    let edit = replacement_edit(&base, &steeper_crown())
        .expect("accepted")
        .expect("differs");
    let mut session = session_of(base);
    session.try_apply(edit).expect("applied");
    session
}

/// Revisions count from zero in every new history, so step 1 of design A and step 1 of design
/// B can be the very same `(position, revision)`. The save form must not take one for the
/// other.
#[test]
fn a_step_form_opened_for_one_design_does_not_save_a_step_of_another() {
    let session = one_step_session();
    let revision = session.history_entries()[0].revision;
    let opened_for = (UUID_A, 1);
    let open = |uuid: Option<&str>, epoch: u64| OpenDesign {
        uuid: uuid.map(str::to_owned),
        epoch,
        stamp: edit_stamp(&session),
    };
    let here = open(Some(UUID_A), 1);
    let capture_at = |now: &OpenDesign, step: Option<(usize, Option<u64>)>| {
        capture::capture_for_save(&session, now, step, opened_for)
    };

    for (step, design, is_current) in [
        (Some((1, Some(revision))), steeper_crown(), true),
        (None, steeper_crown(), true),
        (Some((0, None)), round_brilliant(), false),
    ] {
        let saved = capture_at(&here, step).expect("saved");
        assert_eq!(saved.uuid, UUID_A);
        assert_eq!(saved.epoch, 1);
        assert_eq!(saved.design, design);
        assert_eq!(saved.is_current, is_current);
    }

    let refused = |now: &OpenDesign, step: Option<(usize, Option<u64>)>| {
        capture_at(now, step).map(|saved| saved.uuid).unwrap_err()
    };
    for (now, step) in [
        (open(Some(UUID_B), 2), Some((1, Some(revision)))),
        (open(Some(UUID_A), 2), Some((1, Some(revision)))),
        (open(Some(UUID_B), 2), None),
    ] {
        assert_eq!(refused(&now, step), texts::FORM_DESIGN_CHANGED_TEXT);
    }
    assert_eq!(refused(&open(None, 0), None), texts::NO_DESIGN_TEXT);
    assert_eq!(
        refused(&here, Some((1, Some(revision + 100)))),
        texts::STEP_CHANGED_TEXT
    );
    let error = refused(&here, Some((9, None)));
    assert!(
        error.starts_with("The design at that step could not be worked out."),
        "{error}"
    );
}

#[test]
fn the_newest_step_is_the_design_as_it_stands() {
    let mut session = one_step_session();
    let mut third = session.design.clone();
    third
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Crown Main")
        .expect("the standard round brilliant has a Crown Main tier")
        .angle_deg = 38.0;
    let edit = replacement_edit(&session.design, &third)
        .expect("accepted")
        .expect("differs");
    session.try_apply(edit).expect("applied");
    assert!(session.undo().expect("undo").is_some());
    assert_eq!(session.history_position(), 1);

    let open = OpenDesign {
        uuid: Some(UUID_A.to_owned()),
        epoch: 1,
        stamp: edit_stamp(&session),
    };
    for (step, is_current) in [
        (None, true),
        (Some((1, None)), true),
        (Some((2, None)), false),
        (Some((0, None)), false),
    ] {
        let saved =
            capture::capture_for_save(&session, &open, step, (UUID_A, 1)).expect("saved");
        assert_eq!(saved.is_current, is_current, "{step:?}");
    }
}

#[test]
fn a_history_step_is_named_for_the_form() {
    let session = one_step_session();
    let entry = session.history_entries().remove(0);
    assert_eq!(
        capture::step_info(&session, 0),
        Ok(capture::StepInfo {
            number: 0,
            label: String::new(),
            revision: None,
        })
    );
    assert_eq!(
        capture::step_info(&session, 1),
        Ok(capture::StepInfo {
            number: 1,
            label: entry.label,
            revision: Some(entry.revision),
        })
    );
    assert_eq!(
        capture::step_info(&session, 5),
        Err("That step is not in the history any more.".to_owned())
    );
}

#[test]
fn a_design_written_as_text_reads_back_the_same() {
    let design = steeper_crown();
    let text = capture::design_text(&design).expect("written");
    let back = capture::design_from_text(&text).expect("read");
    assert_eq!(back.tiers.len(), design.tiers.len());
    for (read, written) in back.tiers.iter().zip(&design.tiers) {
        assert_eq!(read.name, written.name);
        assert_eq!(read.angle_deg.to_bits(), written.angle_deg.to_bits());
        assert_eq!(read.indices, written.indices);
    }
    assert_eq!(back.preform, design.preform);
    assert_eq!(back.material, design.material);
    // Writing what was read changes nothing, so a variant stays what it was saved as.
    assert_eq!(capture::design_text(&back).expect("written again"), text);
}

/// A variant's text with a value the loader cannot use reads back with the note on it; a
/// whole text has none.
#[test]
fn a_variants_load_notes_come_with_the_design() {
    let text = capture::design_text(&steeper_crown()).expect("written");
    let (_, _, notes) = capture::stored_design_with_notes(&text).expect("read");
    assert_eq!(notes, "");
    let damaged =
        format!("{text}\n[render_effects.inclusions]\npreset = \"Future Silk\"\ndensity = 0.5\n");
    let (_, _, notes) = capture::stored_design_with_notes(&damaged).expect("read");
    assert!(notes.starts_with(" Notes: "), "{notes}");
    assert!(notes.contains("Future Silk"), "{notes}");
}

#[test]
fn text_that_is_not_a_design_is_refused_in_words() {
    let error = capture::design_from_text("this is not a design").unwrap_err();
    assert!(
        error.starts_with("The saved variant could not be read."),
        "{error}"
    );
}

#[test]
fn history_steps_and_the_current_design_can_both_be_kept() {
    let base = round_brilliant();
    let mut session = session_of(base.clone());
    let edit = replacement_edit(&base, &steeper_crown())
        .expect("accepted")
        .expect("differs");
    session.try_apply(edit).expect("applied");
    assert_eq!(
        capture::design_at_step(&session, None).expect("now"),
        steeper_crown()
    );
    assert_eq!(
        capture::design_at_step(&session, Some(1)).expect("the last step"),
        steeper_crown()
    );
    assert_eq!(
        capture::design_at_step(&session, Some(0)).expect("the start"),
        base
    );
    assert!(capture::design_at_step(&session, Some(9)).is_err());
    // The session itself did not move.
    assert_eq!(session.design, steeper_crown());
    assert_eq!(session.history_position(), 1);
}
