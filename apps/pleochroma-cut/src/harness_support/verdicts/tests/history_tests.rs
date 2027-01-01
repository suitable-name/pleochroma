//! The verdict of the History lesson's "new change after Undo" step.

use crate::harness_support::verdicts::{
    HistoryEditor, LIBRARY_STEPS, LibraryStep, TierFace, angles_read, check_library_steps,
    edit_after_undo, new_history_branch,
};

/// An editor at the restored step whose input goes to the tier `typed_into` (`None`: the
/// input does nothing).
struct Fake {
    tiers: Vec<TierFace>,
    redo: bool,
    typed_into: Option<usize>,
    /// Why every input is refused.
    refuses: Option<&'static str>,
}

impl HistoryEditor for Fake {
    fn tiers(&self) -> Vec<TierFace> {
        self.tiers.clone()
    }

    fn history(&self) -> (bool, bool) {
        (true, self.redo)
    }

    fn type_angle(&mut self, _tier: &str, angle: &str) -> Result<(), String> {
        if let Some(why) = self.refuses {
            return Err(why.to_owned());
        }
        if let Some(row) = self.typed_into {
            angle.clone_into(&mut self.tiers[row].angle);
            self.redo = false;
        }
        Ok(())
    }

    fn wait_until_no_redo(&mut self) -> bool {
        !self.redo
    }
}

/// The step's behaviour drives an editor: it passes only when its input
/// reaches Crown Main at the restored step. Fails when the step accepts a hold, another tier
/// or another starting state.
#[test]
fn the_library_step_passes_only_for_the_crown_edit_at_the_restored_step() {
    let run = |pavilion: &str, redo, typed_into| {
        edit_after_undo(&mut Fake {
            tiers: tiers("36.00", pavilion),
            redo,
            typed_into,
            refuses: None,
        })
    };
    assert_eq!(run("40.00", true, Some(0)), Ok(()));
    assert!(run("40.00", true, None).is_err(), "a hold");
    assert!(run("40.00", true, Some(1)).is_err(), "the wrong tier");
    assert!(
        run("41.00", true, Some(0)).is_err(),
        "not the restored step"
    );
    assert!(run("40.00", false, Some(0)).is_err(), "nothing to drop");
}

/// The sentence the UI harness compares with comes only from an edit of another tier.
#[test]
fn the_wrong_tier_and_a_missing_tier_are_told_apart() {
    // Pavilion Main first, as the template has it.
    let mut table = tiers("36.00", "40.00");
    table.swap(0, 1);
    let mut wrong = Fake {
        tiers: table,
        redo: true,
        typed_into: Some(0),
        refuses: None,
    };
    assert_eq!(
        edit_after_undo(&mut wrong),
        Err("the edit also changed Pavilion Main".to_owned())
    );
    let mut missing = Fake {
        tiers: tiers("36.00", "40.00"),
        redo: true,
        typed_into: Some(0),
        refuses: Some("there is no tier No Such Tier"),
    };
    assert_eq!(
        edit_after_undo(&mut missing),
        Err("there is no tier No Such Tier".to_owned())
    );
}

/// The video target's own registry names each library step by its id and
/// holds no other action for that step. The target runs no tests, so its source is read here.
/// Fails when the row is replaced by a hold, moved or removed.
#[test]
fn the_video_registry_runs_every_library_step() {
    let source = concat!(
        include_str!("../../../../tests/tutorial_videos/scripts/script_table.rs"),
        include_str!("../../../../tests/tutorial_videos/scripts/script_table/viewing_actions.rs"),
    );
    let flat: String = source
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .replace(",)", ")");
    for &(id, at, step) in LIBRARY_STEPS {
        let row = format!("Row::library(\"{id}\",{at},LibraryStep::{step:?})");
        assert_eq!(flat.matches(&row).count(), 1, "{row}");
        let other = format!("Row::new(\"{id}\",{at},");
        assert!(!flat.contains(&other), "{other}");
    }
}

/// The lesson's registry must run the library step at its index. Fails when
/// the step is replaced by a hold (same title, same count of rows) or moved.
#[test]
fn a_registry_with_a_hold_in_place_of_the_step_is_refused() {
    assert_eq!(
        LIBRARY_STEPS,
        [("solving-history", 7, LibraryStep::EditAfterUndo)]
    );
    let step = Some(LibraryStep::EditAfterUndo);
    let check =
        |rows: &[(usize, Option<LibraryStep>)]| check_library_steps("solving-history", rows);
    assert_eq!(check(&[(6, None), (7, step)]), Ok(()));
    assert!(check(&[(6, None), (7, None)]).is_err(), "a hold");
    assert!(check(&[(6, step), (7, None)]).is_err(), "another index");
    assert_eq!(
        check_library_steps("solving-variants", &[(7, None)]),
        Ok(())
    );
}

fn tiers(crown: &str, pavilion: &str) -> Vec<TierFace> {
    [
        ("Crown Main", crown, "0 12 24"),
        ("Pavilion Main", pavilion, "3 15 27"),
    ]
    .map(|(name, angle, indices)| TierFace {
        name: name.to_owned(),
        angle: angle.to_owned(),
        indices: indices.to_owned(),
    })
    .to_vec()
}

/// The step passes only with the restored input, the one edit and no redo
/// left. A hold instead of the edit, an edit of another tier and a redo that survived all fail.
#[test]
fn only_the_crown_edit_that_drops_the_redo_passes() {
    let before = tiers("36.00", "40.00");
    assert!(angles_read(&before, &[("Crown Main", 36.0), ("Pavilion Main", 40.0)]).is_ok());
    assert!(angles_read(&tiers("36.00", "41.00"), &[("Pavilion Main", 40.0)]).is_err());
    let judge = |after: &[TierFace], history| {
        new_history_branch(&before, after, ("Crown Main", 37.0), history)
    };
    assert_eq!(judge(&tiers("37.00", "40.00"), (true, false)), Ok(()));
    assert!(judge(&before, (true, true)).is_err(), "a hold");
    assert!(judge(&before, (true, false)).is_err(), "no edit");
    assert!(
        judge(&tiers("36.00", "37.00"), (true, false)).is_err(),
        "the wrong tier"
    );
    assert!(judge(&tiers("37.00", "41.00"), (true, false)).is_err());
    assert!(judge(&tiers("37.00", "40.00"), (true, true)).is_err());
    assert!(judge(&tiers("37.00", "40.00"), (false, false)).is_err());
    let already = new_history_branch(
        &tiers("37.00", "40.00"),
        &tiers("37.00", "40.00"),
        ("Crown Main", 37.0),
        (true, false),
    );
    assert!(already.is_err(), "nothing was changed");
}
