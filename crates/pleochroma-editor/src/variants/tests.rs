//! Exact restoration through the same session and history used to open a variant, and the
//! Variants view's shared list, forms, text comparison, capture and sentences.
//!
//! The fixtures are here; the tests of the view's shared parts are in the child modules: the
//! rows, names and compare boxes ([`listing`]), the forms, branch book and text comparison
//! ([`forms`]), the design text and history step ([`design_text`]) and the sentences and
//! picture labels ([`sentences`]).

mod design_text;
mod forms;
mod ids;
mod listing;
mod sentences;

use super::{rows::VariantEntry, *};
use crate::test_support::{brilliant_session, tier};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, CrystalAxisPlan, MaterialSelection, OrientationRule, OrientationRuleKind,
    PlanRuleOrigin, PreformSpec, RuleStrength, ScheduleMeta, design::ConcaveFrame,
    native::RiRangeChoice,
};

const UUID_A: &str = "6f1c2b7e-0a1d-4c8e-9b21-3d5e7f9a1c4b";
const UUID_B: &str = "0f9e8d7c-6b5a-4938-8271-605f4e3d2c1b";

fn brilliant() -> Design {
    let mut design = brilliant_session().design;
    design.ensure_tier_ids();
    design
}

/// The standard round brilliant, named Diamond, as the Variants view reads it.
fn round_brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::default()
    };
    design
}

/// [`round_brilliant`] with the crown mains steepened from 34.5 to 37 degrees.
fn steeper_crown() -> Design {
    let mut design = round_brilliant();
    let main = design
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Crown Main")
        .expect("the standard round brilliant has a Crown Main tier");
    main.angle_deg = 37.0;
    design
}

/// A design with no scale-reference anchor at all: it cannot solve.
fn unsolvable_design() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "A".to_string(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design
}

/// One variant of the list, built from the fields every front end's summary has.
fn entry(
    id: i64,
    name: &str,
    created_at: i64,
    parent: Option<i64>,
    note: Option<&str>,
) -> VariantEntry {
    VariantEntry {
        variant_id: id,
        name: name.to_owned(),
        parent_variant_id: parent,
        created_at,
        note: note.map(str::to_owned),
    }
}

fn session_of(design: Design) -> EditorSession {
    EditorSession::with_history(design, History::new())
}

fn assert_restored(actual: &Design, saved: &Design, counter: u64) {
    assert_eq!(actual, saved);
    assert_eq!(actual.ri_range_choice, saved.ri_range_choice);
    assert_eq!(actual.crystal_axis_plan, saved.crystal_axis_plan);
    assert_eq!(actual.tier_relations, saved.tier_relations);
    assert_eq!(actual.tier_ids, saved.tier_ids);
    assert_eq!(actual.concave_tier_ids, saved.concave_tier_ids);
    assert_eq!(actual.next_tier_id, counter);
    for (a, b) in actual.tiers.iter().zip(&saved.tiers) {
        assert_eq!(a.angle_deg.to_bits(), b.angle_deg.to_bits());
    }
    assert_eq!(
        exact_authoring(actual).expect("delivered design saves"),
        exact_authoring(saved).expect("original design saves")
    );
}

fn round_trip(current: &Design, saved: &Design, counter: u64) -> (Edit, EditorSession) {
    let edit = replacement_edit(current, saved)
        .expect("exact restoration")
        .expect("a change");
    let mut session = EditorSession::with_history(current.clone(), History::new());
    let label = open_label("Saved");
    session
        .try_apply_mapped(edit.clone(), Some(&label))
        .expect("the editor accepts the edit");
    assert_eq!(session.history_entries().len(), 1);
    assert_eq!(session.undo_hint(), label);
    assert_restored(&session.design, saved, counter);
    assert!(session.undo().expect("undo").is_some());
    assert_restored(&session.design, current, counter);
    assert!(session.undo().expect("no earlier step").is_none());
    assert!(session.redo().expect("redo").is_some());
    assert_restored(&session.design, saved, counter);
    assert!(session.redo().expect("no further step").is_none());
    (edit, session)
}

fn plan() -> CrystalAxisPlan {
    CrystalAxisPlan {
        rule: Some(OrientationRule {
            kind: OrientationRuleKind::InTablePlane,
            tolerance_deg: 20.0,
            strength: RuleStrength::Required,
        }),
        origin: PlanRuleOrigin::Design,
        reason: "keeps the best color".to_owned(),
    }
}

#[test]
fn opening_a_variant_carries_its_index_range_choice_and_crystal_axis_plan() {
    let current = brilliant();
    let mut saved = current.clone();
    saved.ri_range_choice = RiRangeChoice::Designer {
        low: 1.7,
        high: Some(2.15),
    };
    saved.crystal_axis_plan = Some(plan());
    let (edit, _) = round_trip(&current, &saved, current.next_tier_id);
    assert_eq!(
        edit,
        Edit::Batch(vec![
            Edit::SetRiRangeChoice {
                choice: saved.ri_range_choice,
            },
            Edit::SetCrystalAxisPlan { plan: Some(plan()) },
        ])
    );
    round_trip(&saved, &current, current.next_tier_id);
}

#[test]
fn either_setting_alone_needs_one_edit_and_no_schedule_replacement() {
    let mut current = brilliant();
    current.ri_range_choice = RiRangeChoice::Designer {
        low: 1.65,
        high: None,
    };
    let mut saved = current.clone();
    saved.ri_range_choice = RiRangeChoice::Estimate;
    let (edit, _) = round_trip(&current, &saved, current.next_tier_id);
    assert_eq!(
        edit,
        Edit::SetRiRangeChoice {
            choice: RiRangeChoice::Estimate,
        }
    );

    saved.ri_range_choice = current.ri_range_choice;
    saved.crystal_axis_plan = Some(plan());
    let (edit, _) = round_trip(&current, &saved, current.next_tier_id);
    assert_eq!(edit, Edit::SetCrystalAxisPlan { plan: Some(plan()) });
}

#[test]
fn rough_width_material_and_effects_restore_without_touching_the_schedule() {
    let current = brilliant();
    let mut saved = current.clone();
    saved.preform = PreformSpec::block(2.5, 1.2, 4.0);
    saved.preform_y_offset = 0.1;
    saved.girdle_diameter_mm = Some(8.5);
    saved.material.name = Some("Sapphire".to_owned());
    saved.render_effects.girdle_frosted = !current.render_effects.girdle_frosted;
    let (edit, _) = round_trip(&current, &saved, current.next_tier_id);
    let Edit::Batch(parts) = edit else {
        panic!("one batch of setting changes");
    };
    assert!(matches!(
        parts.as_slice(),
        [
            Edit::SetPreform { .. },
            Edit::SetPreformYOffset { .. },
            Edit::SetGirdleDiameterMm { .. },
            Edit::SetMaterial { .. },
            Edit::SetRenderEffects { .. },
        ]
    ));
}

#[test]
fn identical_designs_need_no_step_and_a_changed_concave_frame_is_refused() {
    let current = brilliant();
    let mut saved = current.clone();
    assert_eq!(replacement_edit(&current, &saved), Ok(None));
    saved.next_tier_id += 20;
    assert_eq!(replacement_edit(&current, &saved), Ok(None));
    assert_eq!(current.concave_frame, ConcaveFrame::V1);
    saved.concave_frame = ConcaveFrame::V0;
    assert_eq!(
        replacement_edit(&current, &saved),
        Err(ReplacementRefusal::OtherConcaveFrame)
    );
}

fn crowns() -> Design {
    let mut session = EditorSession::fresh();
    for (index, (name, angle)) in [("C1", 40.0), ("C2", 38.0)].into_iter().enumerate() {
        session
            .apply(Edit::AddTier {
                index,
                tier: tier(name, angle, MeetConstraint::ScaleReference(0.5)),
            })
            .expect("valid crown tier");
    }
    session.design
}

#[test]
fn opening_a_variant_refuses_a_driven_angle_that_the_editor_would_correct() {
    let current = crowns();
    let mut saved = current.clone();
    let relation = saved.parse_relation("C1 - 5").expect("C1 is the driver");
    saved.tier_relations.insert(saved.tier_ids[1], relation);
    let edit = Edit::ReplaceSchedule(Box::new(ScheduleState::of(&saved)));
    let mut raw = current.clone();
    raw.apply_edit(edit.clone()).expect("valid raw schedule");
    assert_eq!(raw.tiers[1].angle_deg.to_bits(), 38.0_f64.to_bits());
    assert_eq!(raw.tier_relations, saved.tier_relations);

    let mut checked = EditorSession::with_history(current.clone(), History::new());
    checked
        .try_apply_mapped(edit.clone(), None)
        .expect("session folds the relation");
    assert_eq!(
        checked.design.tiers[1].angle_deg.to_bits(),
        35.0_f64.to_bits()
    );
    assert_eq!(checked.design.tier_relations, saved.tier_relations);
    // Exercise the post-application check even on a writer that rejects the mismatch first.
    assert_eq!(
        checked_design(&current, &edit, &saved, current.next_tier_id),
        Err(ReplacementRefusal::Inexact)
    );
    let refusal = replacement_edit(&current, &saved).expect_err("38 cannot be delivered");
    match exact_authoring(&saved) {
        Ok(_) => assert_eq!(refusal, ReplacementRefusal::Inexact),
        Err(error) => assert_eq!(refusal, error),
    }

    saved.tiers[1].angle_deg = 35.0;
    let (_, session) = round_trip(&current, &saved, current.next_tier_id);
    assert!(session.is_driven(1));
    assert_eq!(
        session.design.tiers[1].angle_deg.to_bits(),
        35.0_f64.to_bits()
    );
}

/// The rows depend only on the entries' fields and `now_unix`, never on the store they came
/// from: a parent in the list reads "from: ...", a deleted parent reads nothing, the Working
/// From branch is marked, and ages and exact times are fixed by `now_unix`.
#[test]
fn a_variant_list_reads_the_same_from_any_store() {
    // Fixed Unix seconds: first, an hour later, and two minutes after that; the third entry
    // was saved three days before now.
    let first = 1_709_618_828_i64;
    let second = first + 3_600;
    let now_unix = second + 120;
    let third = now_unix - 3 * 86_400;
    let entries = vec![
        entry(1, "First", first, None, None),
        entry(2, "Second", second, Some(1), Some("Steeper crown")),
        entry(3, "Third", third, Some(9), None),
    ];
    let built = rows::build_rows(&entries, Some(2), now_unix, &|seconds| seconds);
    let ids: Vec<i64> = built.iter().map(|row| row.id).collect();
    assert_eq!(ids, vec![2, 1, 3], "newest first");

    assert_eq!(built[0].name, "Second");
    assert_eq!(built[0].age, "2 minutes ago");
    assert_eq!(built[0].exact, "2024-03-05 07:07:08");
    assert_eq!(built[0].note, "Steeper crown");
    assert_eq!(built[0].parent, "from: First");

    assert_eq!(built[1].name, "First");
    assert_eq!(built[1].age, "1 hour ago");
    assert_eq!(built[1].exact, "2024-03-05 06:07:08");
    assert_eq!(built[1].note, "");
    assert_eq!(built[1].parent, "");

    assert_eq!(built[2].name, "Third");
    assert_eq!(built[2].age, "3 days ago");
    assert_eq!(built[2].exact, "2024-03-02 07:09:08");
    assert_eq!(built[2].note, "");
    assert_eq!(built[2].parent, "", "a deleted parent says nothing");

    let marked: Vec<bool> = built.iter().map(|row| row.opened_from).collect();
    assert_eq!(
        marked,
        vec![true, false, false],
        "Working From marks the branch"
    );
}

/// Comparing two designs as cutting-instruction text marks a changed tier angle as one
/// removed line and one added line.
#[test]
fn compare_text_marks_added_and_removed_lines() {
    let view = diff::compare_designs(
        (&round_brilliant(), "Current design"),
        (&steeper_crown(), "Steeper"),
        &[],
    );
    let added: Vec<&diff::DiffLine> = view.rows.iter().filter(|row| row.kind == 1).collect();
    let removed: Vec<&diff::DiffLine> = view.rows.iter().filter(|row| row.kind == 2).collect();
    assert_eq!(added.len(), 1, "{:?}", view.summary);
    assert_eq!(removed.len(), 1, "{:?}", view.summary);
    assert!(added[0].text.starts_with("a 37 "), "{}", added[0].text);
    assert_eq!(
        added[0].old_line, "",
        "an added line has only a new line number"
    );
    assert_ne!(added[0].new_line, "");
    assert!(
        removed[0].text.starts_with("a 34.5 "),
        "{}",
        removed[0].text
    );
    assert_ne!(removed[0].old_line, "");
    assert_eq!(
        removed[0].new_line, "",
        "a removed line has only an old line number"
    );
    assert!(
        view.summary.starts_with("1 line added, 1 line removed, "),
        "{}",
        view.summary
    );
    assert!(view.summary.contains("\"Steeper\""), "{}", view.summary);
    assert_eq!(
        view.title,
        "Cutting instructions: \"Current design\" and \"Steeper\""
    );
}
