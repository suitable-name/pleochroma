//! `EditorState`'s history/dirty-tracking tests: undo/redo, angle-nudge coalescing,
//! multi-select pruning, the inline-set-angle reject-before-apply contract, the
//! generation/design-epoch counters, and the Deep Solve result basis.

use super::super::*;
use super::outcome_for_test;
use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_editor::{ResultBasis, session::HistoryDesignId};
use pleochroma_cut_core::{
    ConstraintTier, Edit, FreshDesignSpec, MaterialSelection,
    native::{DesignMetadata, RiRangeChoice},
};

#[test]
fn editor_state_add_tier_then_undo_then_redo_round_trips() {
    let mut state = EditorState::fresh();
    let before = state.design.clone();

    state
        .apply(Edit::AddTier {
            index: 0,
            tier: ConstraintTier {
                angle_deg: 0.0,
                name: "T".to_string(),
                indices: vec![],
                constraint: pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(0.32),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            },
        })
        .expect("add must apply");
    assert_eq!(state.design.tiers.len(), 1);
    assert!(state.history().can_undo());
    assert!(!state.history().can_redo());

    assert!(state.undo().unwrap().is_some());
    assert_eq!(state.design, before);
    assert!(!state.history().can_undo());
    assert!(state.history().can_redo());

    assert!(state.redo().unwrap().is_some());
    assert_eq!(state.design.tiers.len(), 1);
}

#[test]
fn editor_state_undo_on_an_empty_history_is_a_harmless_no_op() {
    let mut state = EditorState::fresh();
    assert!(state.undo().unwrap().is_none());
    assert!(state.redo().unwrap().is_none());
}

#[test]
fn an_edited_file_note_makes_the_design_unsaved() {
    let mut state = EditorState::fresh();
    state.mark_saved();
    assert!(!state.is_dirty());

    state.mark_metadata_edited();
    assert!(state.is_dirty());
    assert!(!state.session.is_dirty());

    let epoch = std::sync::Arc::clone(state.document_epoch());
    let revision = state.content_revision();
    let point = state.save_point();
    assert!(state.record_saved_revision(&epoch, 1, revision, point));
    assert!(!state.is_dirty());

    state.mark_metadata_edited();
    let revision = state.content_revision();
    let point = state.save_point();
    assert!(!state.record_saved_revision(&epoch, 1, revision, point));
    assert!(state.is_dirty());

    let mut edited = EditorState::fresh();
    edited.mark_saved();
    apply_haze(&mut edited);
    assert!(edited.session.is_dirty());
    assert!(edited.is_dirty());
}

// --- EditorState::fresh_from_template ---

#[test]
fn a_new_design_takes_gear_symmetry_mirror_and_material_from_its_spec() {
    let spec = FreshDesignSpec {
        gear_teeth: 80,
        symmetry_order: 5,
        mirror: false,
        material: MaterialSelection {
            name: Some("Quartz".to_string()),
            specific_gravity_override: None,
            refractive_index_override: Some(1.55),
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        },
        preform: pleochroma_cut_core::PreformSpec::cylinder(80, 1.4, 1.0, 1.3),
    };
    let state = EditorState::fresh_from_template(spec, 0).expect("the spec is usable");
    assert_eq!(state.design.meta.gear_teeth, 80);
    assert_eq!(state.design.meta.symmetry_order, 5);
    assert!(!state.design.meta.mirror);
    assert_eq!(state.design.material.name.as_deref(), Some("Quartz"));
    assert_eq!(state.design.material.refractive_index_override, Some(1.55));
    assert_eq!(state.design.tiers.len(), 0);
    assert!(!state.history().can_undo());
}

// A `SetMaterial` edit never touches tier geometry, so the ONLY thing that could
// invalidate a material-keyed cache (in `bridge::render_thread`) is the material
// itself changing.

#[test]
fn set_material_edit_leaves_every_tier_untouched_but_bumps_generation() {
    let mut state = EditorState::fresh();
    state
        .apply(Edit::AddTier {
            index: 0,
            tier: ConstraintTier {
                angle_deg: -40.0,
                name: "P1".to_string(),
                indices: vec![0.0, 12.0],
                constraint: pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(0.5),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            },
        })
        .unwrap();
    let tiers_before = state.design.tiers.clone();
    let generation_before = state.generation.load(std::sync::atomic::Ordering::Relaxed);

    state
        .apply(Edit::SetMaterial {
            material: Box::new(MaterialSelection {
                name: Some("Quartz".to_string()),
                specific_gravity_override: None,
                refractive_index_override: None,
                body_color_override: None,
                body_color_bands_override: None,
                absorption_path_scale_override: None,
                color_pattern_override: None,
                color_variant_override: None,
            }),
        })
        .unwrap();

    assert_eq!(
        state.design.tiers, tiers_before,
        "SetMaterial must not touch geometry"
    );
    assert!(
        state.generation.load(std::sync::atomic::Ordering::Relaxed) > generation_before,
        "SetMaterial must still bump generation, which is what a material-keyed cache checks"
    );
}

// --- angle_nudge_coalesce_key ---

#[test]
fn angle_nudge_coalesce_key_is_order_independent() {
    assert_eq!(
        angle_nudge_coalesce_key(&[3, 4]),
        angle_nudge_coalesce_key(&[4, 3]),
    );
}

#[test]
fn angle_nudge_coalesce_key_distinguishes_a_single_tier_from_a_group_containing_it() {
    // Nudging tier 3 alone must never coalesce with nudging {3, 4} together, even
    // though the same tier is involved in both.
    assert_ne!(
        angle_nudge_coalesce_key(&[3]),
        angle_nudge_coalesce_key(&[3, 4]),
    );
}

#[test]
fn angle_nudge_coalesce_key_distinguishes_disjoint_targets() {
    assert_ne!(
        angle_nudge_coalesce_key(&[0]),
        angle_nudge_coalesce_key(&[1]),
    );
}

// --- EditorState::nudge_angles: the arrows move the SHOWN number ---

/// The tier table prints a pavilion tier's angle without its minus sign, so the inline cell's
/// Up arrow and the Offset box have to make that shown number bigger for a pavilion tier too.
#[test]
fn the_nudge_path_moves_the_shown_angle_of_a_pavilion_tier_up_on_up() {
    let mut state = EditorState::fresh();
    for (index, (name, angle)) in [("C1", 34.5), ("P1", -40.0)].into_iter().enumerate() {
        state
            .apply(Edit::AddTier {
                index,
                tier: ConstraintTier {
                    angle_deg: angle,
                    name: name.to_string(),
                    indices: vec![],
                    constraint: pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(
                        0.5,
                    ),
                    imported_meet: None,
                    original_notes: None,
                    detached: Vec::new(),
                },
            })
            .unwrap();
    }
    state.nudge_angles(&[0, 1], 0.5).unwrap().unwrap();
    let shown: Vec<f64> = state
        .design
        .tiers
        .iter()
        .map(|tier| tier.angle_deg.abs())
        .collect();
    assert_eq!(shown, [35.0, 40.5]);
    assert!(
        state.design.tiers[1].angle_deg.is_sign_negative(),
        "the pavilion tier keeps its stored sign"
    );
}

#[test]
fn two_nudges_in_a_burst_are_one_step() {
    let mut state = EditorState::fresh();
    state
        .apply(Edit::AddTier {
            index: 0,
            tier: pavilion_tier("P1", -41.0),
        })
        .unwrap();
    let entries = state.history_entries().len();

    state.nudge_angles(&[0], 0.5).unwrap().unwrap();
    state.nudge_angles(&[0], 0.5).unwrap().unwrap();
    assert_eq!(state.design.tiers[0].angle_deg, -42.0);
    assert_eq!(state.history_entries().len(), entries + 1);

    assert!(state.undo().unwrap().is_some());
    assert_eq!(state.design.tiers[0].angle_deg, -41.0);
}

// --- EditorState::apply_coalescing / multi_selected pruning ---

fn pavilion_tier(name: &str, angle_deg: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![],
        constraint: pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

#[test]
fn apply_coalescing_through_editor_state_merges_into_one_undo_step() {
    let mut state = EditorState::fresh();
    state
        .apply(Edit::AddTier {
            index: 0,
            tier: pavilion_tier("P1", -40.0),
        })
        .unwrap();
    let before_nudges = state.design.clone();
    let key = angle_nudge_coalesce_key(&[0]);

    state
        .apply_coalescing(
            Edit::ModifyTier {
                index: 0,
                tier: pavilion_tier("P1", -40.1),
            },
            key,
        )
        .expect("first nudge must apply");
    state
        .apply_coalescing(
            Edit::ModifyTier {
                index: 0,
                tier: pavilion_tier("P1", -40.2),
            },
            key,
        )
        .expect("second nudge must apply");
    assert_eq!(state.design.tiers[0].angle_deg, -40.2);

    // One undo reverts BOTH nudges, all the way back to before the burst started.
    assert!(state.undo().unwrap().is_some());
    assert_eq!(state.design, before_nudges);
}

#[test]
fn multi_selected_is_pruned_when_a_tier_it_names_is_removed() {
    let mut state = EditorState::fresh();
    state
        .apply(Edit::AddTier {
            index: 0,
            tier: pavilion_tier("P1", -40.0),
        })
        .unwrap();
    state
        .apply(Edit::AddTier {
            index: 1,
            tier: pavilion_tier("P2", -35.0),
        })
        .unwrap();
    state.multi_selected.insert(0);
    state.multi_selected.insert(1);

    state.apply(Edit::RemoveTier { index: 1 }).unwrap();

    assert!(
        state.multi_selected.contains(&0),
        "tier 0 still exists and must stay selected"
    );
    assert!(
        !state.multi_selected.contains(&1),
        "tier 1 no longer exists -- must be dropped from the selection, not left dangling"
    );
}

// --- inline_set_angle's own rejection path (`loading::tier_form::parse_angle_only`) ---

#[test]
fn inline_set_angle_rejection_leaves_the_design_and_history_untouched() {
    // Drives the very function the inline angle cell's callback calls
    // (`set_tier_angle_from_text`) with text that cannot be an angle: it must report
    // `Err` (which the callback shows as an error toast) and leave the design, the
    // undo history and the generation counter exactly as they were.
    let mut state = EditorState::fresh();
    state
        .apply(Edit::AddTier {
            index: 0,
            tier: pavilion_tier("P1", -40.0),
        })
        .unwrap();

    for bad in [
        "not-a-number",
        "",
        "NaN",
        "inf",
        "-inf",
        "1e999",
        "90.01",
        "-410",
    ] {
        let history_before = state.history().clone();
        let design_before = state.design.clone();
        let generation_before = state.generation.load(std::sync::atomic::Ordering::Relaxed);

        let outcome = state.set_tier_angle_from_text(0, bad);

        assert!(
            outcome.is_err(),
            "{bad:?} must be rejected, got {:?}",
            outcome.map(|_| ())
        );
        assert_eq!(
            *state.history(),
            history_before,
            "{bad:?} touched the history"
        );
        assert_eq!(state.design, design_before, "{bad:?} touched the design");
        assert_eq!(
            state.generation.load(std::sync::atomic::Ordering::Relaxed),
            generation_before,
            "{bad:?} bumped the generation"
        );
    }
}

#[test]
fn inline_set_angle_accepts_a_well_formed_value() {
    // The accept-path counterpart: a valid angle parses to the exact `f64` an
    // `Edit::ModifyTier` would then carry.
    assert_eq!(
        crate::gui::editor::loading::parse_angle_only(" -41.5 ").unwrap(),
        -41.5
    );
}

// --- design_epoch: telling an edit apart from a wholesale replacement ---
//
// A background Deep Solve/Optimize can only distinguish "the cutter edited this
// design" from "the cutter loaded a different one" if these two counters move
// independently -- see `EditorState::design_epoch`'s own doc comment and
// `callbacks::solve_actions::RunProvenance`.

fn a_tier() -> ConstraintTier {
    ConstraintTier {
        angle_deg: -40.0,
        name: "P1".to_string(),
        indices: vec![0.0, 12.0],
        constraint: pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

#[test]
fn an_ordinary_edit_bumps_generation_but_never_the_design_epoch() {
    let mut state = EditorState::fresh();
    let epoch_before = state
        .design_epoch
        .load(std::sync::atomic::Ordering::Relaxed);
    let generation_before = state.generation.load(std::sync::atomic::Ordering::Relaxed);

    state
        .apply(Edit::AddTier {
            index: 0,
            tier: a_tier(),
        })
        .unwrap();

    assert_ne!(
        state.generation.load(std::sync::atomic::Ordering::Relaxed),
        generation_before,
        "an edit must still look stale to a run in flight"
    );
    assert_eq!(
        state
            .design_epoch
            .load(std::sync::atomic::Ordering::Relaxed),
        epoch_before,
        "an edit is not a new design -- a finished run's verdict is still about this \
         one, and is shown with a caveat rather than discarded"
    );
}

#[test]
fn replace_wholesale_bumps_the_design_epoch_too() {
    let mut state = EditorState::fresh();
    let epoch_before = state
        .design_epoch
        .load(std::sync::atomic::Ordering::Relaxed);
    let generation_before = state.generation.load(std::sync::atomic::Ordering::Relaxed);

    state.replace_wholesale(EditorState::fresh());

    assert_ne!(
        state.generation.load(std::sync::atomic::Ordering::Relaxed),
        generation_before
    );
    assert_ne!(
        state
            .design_epoch
            .load(std::sync::atomic::Ordering::Relaxed),
        epoch_before,
        "New/Load must be distinguishable from an edit"
    );
}

#[test]
fn a_clone_captured_before_a_replacement_still_observes_the_epoch_bump() {
    // The whole point of carrying the `Arc` across the replacement instead of
    // adopting the replacement's own fresh one: a completion closure captured its
    // clone minutes ago and is the only thing that will ever read it.
    let mut state = EditorState::fresh();
    let captured = std::sync::Arc::clone(&state.design_epoch);
    let started = captured.load(std::sync::atomic::Ordering::Relaxed);

    state.replace_wholesale(EditorState::fresh());

    assert_ne!(
        captured.load(std::sync::atomic::Ordering::Relaxed),
        started,
        "a fresh Arc here would silently defeat the check for exactly the runs it \
         exists to catch"
    );
}

#[test]
fn the_epoch_keeps_counting_across_several_replacements() {
    let mut state = EditorState::fresh();
    let captured = std::sync::Arc::clone(&state.design_epoch);
    let started = captured.load(std::sync::atomic::Ordering::Relaxed);

    state.replace_wholesale(EditorState::fresh());
    state.replace_wholesale(EditorState::fresh());

    assert_eq!(
        captured.load(std::sync::atomic::Ordering::Relaxed),
        started + 2,
        "loading design B then design C must not land back on A's own epoch"
    );
}

#[test]
fn deep_solve_result_basis_starts_unset_on_a_fresh_state() {
    let state = EditorState::fresh();
    assert_eq!(state.deep_solve_result_basis, None);
}

#[test]
fn replace_wholesale_carries_over_the_replacements_own_unset_deep_solve_result() {
    let mut state = EditorState::fresh();
    state.deep_solve_result_basis = Some(ResultBasis::of(&state.session));
    state.replace_wholesale(EditorState::fresh());
    assert_eq!(state.deep_solve_result_basis, None);
}

/// Applies the design's own render effects with another haze: a finish-only edit.
fn apply_haze(state: &mut EditorState) {
    let mut effects = state.design.render_effects;
    effects.inclusion_sigma_s += 0.4;
    state
        .apply(Edit::SetRenderEffects { effects })
        .expect("the haze applies");
}

fn verdict_describes(state: &EditorState, design: &HistoryDesignId) -> bool {
    state
        .deep_solve_result_basis
        .as_ref()
        .is_some_and(|basis| basis.describes(design))
}

/// Whether the pending Optimize result describes `design`; `None` without a result.
fn optimize_describes(state: &EditorState, design: &HistoryDesignId) -> Option<bool> {
    state
        .pending_optimize
        .lock()
        .unwrap()
        .as_ref()
        .map(|(_, basis)| basis.describes(design))
}

/// A state whose Deep Solve verdict and Optimize result both describe the open design.
fn state_with_both_results() -> EditorState {
    let mut state = EditorState::fresh();
    let basis = ResultBasis::of(&state.session);
    state.deep_solve_result_basis = Some(basis.clone());
    *state.pending_optimize.lock().unwrap() = Some((outcome_for_test(), basis));
    state
}

#[test]
fn a_haze_edit_keeps_a_deep_solve_verdict_and_leaves_optimize_stale() {
    let mut state = state_with_both_results();
    let before = state.current_design_id();
    apply_haze(&mut state);
    state.keep_deep_solve_current(&before);
    let now = state.current_design_id();
    assert_ne!(now, before);
    assert!(verdict_describes(&state, &now));
    assert_eq!(optimize_describes(&state, &now), Some(false));

    let mut older = EditorState::fresh();
    older.deep_solve_result_basis = Some(ResultBasis::of(&older.session));
    older
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(8.0),
        })
        .expect("the edit applies");
    let before = older.current_design_id();
    apply_haze(&mut older);
    older.keep_deep_solve_current(&before);
    assert!(!verdict_describes(&older, &older.current_design_id()));
}

#[test]
fn an_ri_range_edit_keeps_both_results() {
    let mut state = state_with_both_results();
    let before = state.current_design_id();
    state
        .apply(Edit::SetRiRangeChoice {
            choice: STATED_RANGE,
        })
        .expect("the range applies");
    state.keep_results_current(&before);
    let now = state.current_design_id();
    assert_ne!(now, before);
    assert!(verdict_describes(&state, &now));
    assert_eq!(optimize_describes(&state, &now), Some(true));

    assert!(state.undo().unwrap().is_some());
    let back = state.current_design_id();
    assert!(verdict_describes(&state, &back));
    assert_eq!(optimize_describes(&state, &back), Some(true));
}

#[test]
fn a_deep_solve_verdict_is_not_carried_over_other_figures() {
    let mut state = EditorState::fresh();
    state.deep_solve_result_basis = Some(ResultBasis::of(&state.session));
    let before = state.current_design_id();
    state
        .set_printed_proportions(Some(ExternalProportions {
            lw: Some(1.1),
            ..ExternalProportions::default()
        }))
        .expect("the step applies");
    state.keep_deep_solve_current(&before);
    assert!(!verdict_describes(&state, &state.current_design_id()));
    assert!(state.undo().unwrap().is_some());
    assert!(verdict_describes(&state, &state.current_design_id()));

    let mut state = EditorState::fresh();
    state.deep_solve_result_basis = Some(ResultBasis::of(&state.session));
    let before = state.current_design_id();
    apply_haze(&mut state);
    state.keep_deep_solve_current(&before);
    assert!(verdict_describes(&state, &state.current_design_id()));
}

// --- the RI range choice ---

const STATED_RANGE: RiRangeChoice = RiRangeChoice::Designer {
    low: 1.63,
    high: None,
};

#[test]
fn the_ri_range_choice_undoes_and_redoes_like_any_design_setting() {
    let mut state = EditorState::fresh();
    assert_eq!(state.design.ri_range_choice, RiRangeChoice::Off);
    assert!(!state.is_dirty());

    state
        .apply(Edit::SetRiRangeChoice {
            choice: STATED_RANGE,
        })
        .expect("a range choice names no tier, so it applies");
    assert_eq!(state.design.ri_range_choice, STATED_RANGE);
    assert!(state.is_dirty());
    assert_eq!(state.undo_hint(), "Change RI range");

    assert!(state.undo().unwrap().is_some());
    assert_eq!(state.design.ri_range_choice, RiRangeChoice::Off);
    assert!(state.history().can_redo());

    assert!(state.redo().unwrap().is_some());
    assert_eq!(state.design.ri_range_choice, STATED_RANGE);
}

#[test]
fn a_save_after_an_undo_writes_the_reverted_choice() {
    let mut state = EditorState::fresh();
    state
        .apply(Edit::SetRiRangeChoice {
            choice: STATED_RANGE,
        })
        .expect("applies");

    // Every write goes through `file_extras_for_write`: the `[meta]` states the design's choice,
    // while the loaded extras are left as they were.
    assert_eq!(
        state.file_extras_for_write().metadata.ri_range_choice(),
        STATED_RANGE
    );
    assert_eq!(
        state.file_extras.metadata.ri_range_choice(),
        RiRangeChoice::Off
    );

    assert!(state.undo().unwrap().is_some());
    let reverted = state.file_extras_for_write();
    assert_eq!(reverted.metadata.ri_range_choice(), RiRangeChoice::Off);
    assert!(!reverted.metadata.unknown.contains_key("ri_min"));
    assert!(!reverted.metadata.unknown.contains_key("ri_range_source"));

    assert!(state.redo().unwrap().is_some());
    assert_eq!(
        state.file_extras_for_write().metadata.ri_range_choice(),
        STATED_RANGE
    );
}

/// A write of a design other than the open one states that design's own range choice.
#[test]
fn the_range_choice_of_a_file_is_the_saved_designs_own() {
    let designer = RiRangeChoice::Designer {
        low: 1.7,
        high: None,
    };
    let mut state = EditorState::fresh();
    let mut other = state.design.clone();
    other.ri_range_choice = designer;
    assert_eq!(
        state.file_extras_for(&other).metadata.ri_range_choice(),
        designer
    );
    // Metadata that agrees already is left as loaded.
    assert_eq!(
        state.file_extras_for(&state.design).metadata,
        state.file_extras.metadata
    );

    other.ri_range_choice = RiRangeChoice::Off;
    state.design.ri_range_choice = designer;
    assert_eq!(
        state.file_extras_for(&other).metadata.ri_range_choice(),
        RiRangeChoice::Off
    );
    assert_eq!(
        state.file_extras_for_write().metadata,
        state.file_extras_for(&state.design).metadata
    );
    assert_eq!(
        state.file_extras_for_write().metadata.ri_range_choice(),
        designer
    );
}

#[test]
fn a_design_that_never_touched_the_choice_writes_its_meta_as_loaded() {
    let state = EditorState::fresh();
    assert_eq!(
        state.file_extras_for_write().metadata,
        state.file_extras.metadata
    );
}

#[test]
fn a_row_is_found_by_its_identity_or_not_at_all() {
    let mut state = EditorState::fresh();
    state.design = pleochroma_cut_core::Design::concave_fixture();
    let flat = state.design.tiers.len();
    let found = |state: &EditorState, row: usize| {
        state.row_of_tier_identity(&state.tier_form_identity(row))
    };
    for row in 0..flat {
        assert_eq!(found(&state, row), Some(row));
    }
    assert_eq!(state.row_of_tier_identity(""), None);
    assert_eq!(found(&state, flat), None, "a concave row");

    let first = state.tier_form_identity(0);
    state
        .apply(Edit::MoveTier { from: 0, to: 1 })
        .expect("the move applies");
    assert_eq!(state.row_of_tier_identity(&first), Some(1));

    let gone = state.tier_form_identity(flat - 1);
    state
        .apply(Edit::RemoveTier { index: flat - 1 })
        .expect("the removal applies");
    assert_eq!(state.row_of_tier_identity(&gone), None);

    let old_document = state.tier_form_identity(0);
    state.replace_wholesale(EditorState::fresh());
    assert_eq!(state.row_of_tier_identity(&old_document), None);
}

#[test]
fn opening_a_design_takes_the_range_its_file_states_into_the_design() {
    let mut opened = EditorState::fresh();
    let mut metadata = DesignMetadata::default();
    metadata.set_ri_range_choice(STATED_RANGE);
    opened.file_extras = DesignFileExtras::new(metadata, Vec::new());

    let mut state = EditorState::fresh();
    state.replace_wholesale(opened);
    assert_eq!(state.design.ri_range_choice, STATED_RANGE);
    assert!(!state.history().can_undo(), "opening is not an edit");
    assert!(!state.is_dirty());
    // An Undo of the first edit goes back to what the file stated.
    state
        .apply(Edit::SetRiRangeChoice {
            choice: RiRangeChoice::Estimate,
        })
        .expect("applies");
    assert!(state.undo().unwrap().is_some());
    assert_eq!(state.design.ri_range_choice, STATED_RANGE);
    assert_eq!(
        state.file_extras_for_write().metadata.ri_range_choice(),
        STATED_RANGE
    );
}
