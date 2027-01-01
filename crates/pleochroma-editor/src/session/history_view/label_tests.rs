//! History label tests: the Undo and Redo hints name the forward step, and every public
//! edit family keeps the words it was applied with, through the History list and the hints.

use super::*;
use crate::test_support::tier_with_indices as tier;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Edit, design::ConcaveTier};

fn flat(name: &str, angle_deg: f64) -> ConstraintTier {
    tier(name, angle_deg, &[], MeetConstraint::ScaleReference(0.5))
}

fn groove(name: &str) -> ConcaveTier {
    let mut tier = Design::concave_fixture().concave_tiers.remove(0);
    tier.name = name.to_string();
    tier
}

#[test]
fn the_undo_hint_names_the_step_that_will_be_undone() {
    let mut session = EditorSession::fresh();
    assert_eq!(session.undo_hint(), "", "nothing to undo");
    assert_eq!(session.redo_hint(), "", "nothing to redo");

    session
        .apply(Edit::AddTier {
            index: 0,
            tier: flat("Main", -40.0),
        })
        .unwrap();
    // The forward words of the step, as the History list shows them. The inverse edit
    // would describe itself as "Remove tier Main".
    assert_eq!(
        session.history_entries().last().unwrap().label,
        "Add tier Main"
    );
    assert_eq!(session.undo_hint(), "Add tier Main");
    assert_eq!(
        session.redo_hint(),
        "",
        "the last step has no following step"
    );
    session.undo().unwrap().unwrap();
    assert_eq!(
        session.undo_hint(),
        "",
        "the first step has no earlier step"
    );
    assert_eq!(session.redo_hint(), "Add tier Main");
    session.redo().unwrap().unwrap();
    assert_eq!(session.undo_hint(), "Add tier Main");
    assert_eq!(session.redo_hint(), "");

    // A labelled step keeps its own words in both hints.
    let words = "Open variant \"Steeper crown\"";
    session
        .try_apply_mapped(
            Edit::SetTierNote {
                index: 0,
                note: Some("first".to_string()),
            },
            Some(words),
        )
        .unwrap();
    assert_eq!(session.history_entries().last().unwrap().label, words);
    assert_eq!(session.undo_hint(), words);
    session.undo().unwrap().unwrap();
    assert_eq!(session.redo_hint(), words);
    session.redo().unwrap().unwrap();

    // In the middle of the history, Undo names the step before the position and Redo the
    // step after it, each in its forward words.
    session
        .apply(Edit::AddTier {
            index: 1,
            tier: flat("P1", -42.0),
        })
        .unwrap();
    session
        .apply(Edit::SetTierNote {
            index: 0,
            note: Some("second".to_string()),
        })
        .unwrap();
    session.jump_to(2).unwrap();
    assert_eq!(session.undo_hint(), words, "the step at position 2");
    assert_eq!(session.redo_hint(), "Add tier P1", "the step at position 3");
    session.jump_to(3).unwrap();
    assert_eq!(session.undo_hint(), "Add tier P1");
    assert_eq!(
        session.redo_hint(),
        "Set note for Main",
        "the step at position 4"
    );
    session.undo().unwrap().unwrap();
    assert_eq!(session.undo_hint(), words);
    assert_eq!(session.redo_hint(), "Add tier P1");
}

/// One edit family case: a session prepared for the edit, the edit, the caller's own words
/// when it has any, and the exact sentence the history must show for the step.
struct Case {
    name: &'static str,
    session: EditorSession,
    edit: Edit,
    label: Option<&'static str>,
    expected: &'static str,
}

fn entry(
    name: &'static str,
    session: EditorSession,
    edit: Edit,
    label: Option<&'static str>,
    expected: &'static str,
) -> Case {
    Case {
        name,
        session,
        edit,
        label,
        expected,
    }
}

fn tier_cases() -> Vec<Case> {
    // Tier: additions and removals word their own action. The inverse of the add would
    // describe itself as "Remove tier P1", and the inverse of the removal as "Add tier P1".
    let mut cases = vec![entry(
        "add tier",
        EditorSession::fresh(),
        Edit::AddTier {
            index: 0,
            tier: flat("P1", -40.0),
        },
        None,
        "Add tier P1",
    )];
    let mut two_tiers = EditorSession::fresh();
    for (index, (name, angle)) in [("P1", -40.0), ("P2", -42.0)].into_iter().enumerate() {
        two_tiers
            .apply(Edit::AddTier {
                index,
                tier: flat(name, angle),
            })
            .unwrap();
    }
    cases.push(entry(
        "remove tier",
        two_tiers,
        Edit::RemoveTier { index: 0 },
        None,
        "Remove tier P1",
    ));
    let mut one_tier = EditorSession::fresh();
    one_tier
        .apply(Edit::AddTier {
            index: 0,
            tier: flat("P1", -40.0),
        })
        .unwrap();
    cases.push(entry(
        "change meet target",
        one_tier,
        Edit::SetConstraint {
            index: 0,
            constraint: MeetConstraint::ScaleReference(0.4),
        },
        None,
        "Change meet target for P1",
    ));
    cases
}

fn concave_cases() -> Vec<Case> {
    let mut with_groove = EditorSession::fresh();
    with_groove
        .apply(Edit::AddConcaveTier {
            index: 0,
            tier: groove("Groove1"),
        })
        .unwrap();
    vec![
        entry(
            "add concave tier",
            EditorSession::fresh(),
            Edit::AddConcaveTier {
                index: 0,
                tier: groove("Groove1"),
            },
            None,
            "Add concave tier Groove1",
        ),
        entry(
            "remove concave tier",
            with_groove,
            Edit::RemoveConcaveTier { index: 0 },
            None,
            "Remove concave tier Groove1",
        ),
    ]
}

fn design_cases() -> Vec<Case> {
    vec![
        entry(
            "design setting",
            EditorSession::fresh(),
            Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.5),
            },
            None,
            "Set girdle width to 6.50 mm",
        ),
        entry(
            "batch",
            EditorSession::fresh(),
            Edit::Batch(vec![
                Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(6.5),
                },
                Edit::SetDesignText {
                    headers: vec!["Round".to_string()],
                    footnotes: Vec::new(),
                },
            ]),
            None,
            "2 combined edits",
        ),
        entry(
            "labelled step",
            EditorSession::fresh(),
            Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.5),
            },
            Some("Open variant \"Wider crown\""),
            "Open variant \"Wider crown\"",
        ),
    ]
}

fn edit_cases() -> Vec<Case> {
    let mut cases = tier_cases();
    cases.extend(concave_cases());
    cases.extend(design_cases());
    cases
}

#[test]
fn every_edit_kind_describes_as_before() {
    for Case {
        name,
        mut session,
        edit,
        label,
        expected,
    } in edit_cases()
    {
        let before = session.history_entries();
        match label {
            Some(words) => {
                session
                    .try_apply_mapped(edit, Some(words))
                    .expect("the labelled edit applies");
            }
            None => {
                session.apply(edit).expect("the edit applies");
            }
        }
        let entries = session.history_entries();
        assert_eq!(entries.len(), before.len() + 1, "{name}: one undo step");
        let step = entries.last().unwrap();
        assert_eq!(step.label, expected, "{name}: the History list's words");
        assert!(!step.undone, "{name}: the new step is done");
        assert_eq!(session.undo_hint(), expected, "{name}: the Undo hint");
        assert_eq!(session.redo_hint(), "", "{name}: nothing to redo yet");

        session
            .undo()
            .expect("undo works")
            .expect("one step to undo");
        let undone = session.history_entries();
        let step = undone.last().expect("the undone step is still listed");
        assert_eq!(step.label, expected, "{name}: the words stay after undo");
        assert!(step.undone, "{name}: the step is marked undone");
        assert_eq!(session.redo_hint(), expected, "{name}: the Redo hint");
        let earlier = if before.is_empty() {
            String::new()
        } else {
            before[before.len() - 1].label.clone()
        };
        assert_eq!(session.undo_hint(), earlier, "{name}: the step before");

        session
            .redo()
            .expect("redo works")
            .expect("one step to redo");
        assert_eq!(session.undo_hint(), expected, "{name}: back again");
        assert_eq!(session.redo_hint(), "", "{name}: nothing left to redo");
    }
}
