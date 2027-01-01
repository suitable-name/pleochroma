//! Tests for the retarget dialog's Slint-free decision logic.
//!
//! They span [`super::material`], [`super::proposal_view`], [`super::apply`] and
//! [`super::snapshot`]. See "Slint-free view-model split" in `mod.rs`.

use super::{
    material::{
        TargetForm, initial_target_index, resolve_target, resolve_target_selection,
        target_display_name,
    },
    proposal_view::{candidate_row_views, plan_view, search_summary_line},
    snapshot::compare_row_items,
};
use crate::{
    BaselineDiffItem, BaselineDiffStatus,
    gui::editor::{
        retarget::{CrownShift, RetargetMode},
        state::{design_material_index_from_name, design_material_options},
    },
};
use pleochroma::{
    geometry::meet_solver::{MeetConstraint, SolveStrategy, SolvedTier},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, MaterialSelection, OptimizeConfig, PreformSpec, ScheduleMeta,
};
use pleochroma_editor::{
    material_lookup::StoneMaterial,
    retarget::{
        metrics::RetargetMetrics,
        search::{
            CandidateKind, CandidateNumbers, CandidateRole, Removed, SearchCandidate, SearchReport,
            StartPoint,
        },
        validity::{InvalidReason, RetargetValidity, ValidityStatus},
    },
    snapshot::{DesignSnapshot, SnapshotOrigin, compare_rows},
};
use std::sync::Arc;

mod figures;
mod original;

/// The production resolution ([`resolve_target`]) against the list the dialog shows, with the
/// error unwrapped. The tests check the resolved material.
fn resolve_target_material(
    design: &Design,
    custom: &[GemMaterial],
    combo_index: i32,
    ri_override_text: &str,
) -> StoneMaterial {
    let options = design_material_options(custom);
    let form = TargetForm {
        options: &options,
        combo_index,
        ri_override_text,
    };
    resolve_target(design, custom, form)
        .expect("the fixture target resolves")
        .1
}

pub(super) fn diamond_design() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::default(),
        vec![ConstraintTier {
            angle_deg: -40.0,
            name: "P1".to_string(),
            indices: vec![0.0, 24.0],
            constraint: MeetConstraint::ScaleReference(0.5),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }],
    );
    design.material = MaterialSelection {
        name: Some("Diamond".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    design
}

/// A design whose only facet has no slope to shift, in the material of [`diamond_design`]:
/// without a material the dialog would stop at "no target" first.
pub(super) fn flat_design() -> Design {
    let mut flat = design_of(&[tier_for_diff("Table", 0.0)]);
    flat.material = diamond_design().material;
    flat
}

// --- resolve_target_material ---

#[test]
fn resolve_target_material_defaults_to_the_designs_own_current_material() {
    let design = diamond_design();
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let own_index = design_material_index_from_name(design.material.name.as_deref(), &options);
    let target = resolve_target_material(&design, &custom, own_index, "");
    assert_eq!(target.name(), "Diamond");
    assert!((target.n_d() - design.effective_refractive_index()).abs() < 1e-9);
}

#[test]
fn resolve_target_material_resolves_a_different_combo_selection() {
    let design = diamond_design();
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let quartz_index = design_material_index_from_name(Some("Quartz"), &options);
    let target = resolve_target_material(&design, &custom, quartz_index, "");
    assert_eq!(target.name(), "Quartz");
    assert!((target.n_d() - design.effective_refractive_index()).abs() > 0.1);
}

/// An unparseable index text is refused with the parser's sentence; it never falls back to
/// the design's own material.
#[test]
fn resolve_target_refuses_an_invalid_ri_override_text_instead_of_the_designs_material() {
    let design = diamond_design();
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let own_index = design_material_index_from_name(design.material.name.as_deref(), &options);
    let form = TargetForm {
        options: &options,
        combo_index: own_index,
        ri_override_text: "not-a-number",
    };
    let error = resolve_target(&design, &custom, form).expect_err("the text is not a number");
    assert!(error.contains("not-a-number"), "{error}");
}

/// A list that changed since the cutter saw it is refused: the index never names another
/// material.
#[test]
fn resolve_target_refuses_a_pick_made_against_a_list_that_changed() {
    let design = diamond_design();
    let custom: [GemMaterial; 0] = [];
    let mut shown = design_material_options(&custom);
    shown.swap(1, 2);
    let form = TargetForm {
        options: &shown,
        combo_index: 1,
        ri_override_text: "",
    };
    assert!(resolve_target(&design, &custom, form).is_err());
}

/// The dialog seeds the RI field from the design's own override and the combo's `selected`
/// handler clears it (`ui/components/retarget_dialog/target_section.slint`): with the field
/// cleared, a different material
/// resolves to its own `n_D`; left at the seeded number it would win over the material.
#[test]
fn choosing_a_material_changes_the_resolved_target_ri_once_the_seeded_override_is_cleared() {
    let mut design = diamond_design();
    design.material.refractive_index_override = Some(1.54);
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let sapphire = design_material_index_from_name(Some("Sapphire"), &options);

    let seeded = resolve_target_material(&design, &custom, sapphire, "1.54");
    assert!(
        (seeded.n_d() - 1.54).abs() < 1e-9,
        "override wins: {}",
        seeded.n_d()
    );

    let cleared = resolve_target_material(&design, &custom, sapphire, "");
    assert_eq!(cleared.name(), "Sapphire");
    assert!(
        (cleared.n_d() - 1.768).abs() < 0.02,
        "Sapphire n_D expected near 1.768, got {}",
        cleared.n_d()
    );
}

// --- the plan's table and the anchored refusal ---

#[test]
fn shift_plan_view_populates_rows_before_the_geometry_check() {
    let design = diamond_design();
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let quartz_index = design_material_index_from_name(Some("Quartz"), &options);
    let target = resolve_target_material(&design, &custom, quartz_index, "");
    let plan =
        pleochroma_editor::retarget::build_plan(&design, &target, CrownShift::default(), &[])
            .expect("the fixture design names Diamond");
    let view = plan_view(&plan);
    assert!(!view.rows.is_empty(), "the shift plan fills its rows");
    assert_eq!(view.solve_error, "");
    // Showing the preferred angles does not depend on permission to apply them;
    // the Apply tests cover the real preservation check.
}

#[test]
fn optimize_mode_refuses_the_anchored_tier_by_name() {
    // `diamond_design`'s one tier is a `ScaleReference` -- always anchored, so
    // `RetargetMode::Optimize` must refuse rather than silently seed-and-stop.
    let design = diamond_design();
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let quartz_index = design_material_index_from_name(Some("Quartz"), &options);
    let target = resolve_target_material(&design, &custom, quartz_index, "");
    let config = OptimizeConfig {
        max_evaluations: 4,
        ..OptimizeConfig::default()
    };
    let refusal = pleochroma_editor::retarget::build_proposal(
        &design,
        &target,
        CrownShift::default(),
        RetargetMode::Optimize(config),
        &[],
    )
    .expect_err("a pinned tier is refused");
    let pleochroma_editor::retarget::RetargetError::AnchoredTiers(tiers) = refusal else {
        panic!("expected the anchored refusal, got {refusal:?}");
    };
    assert!(tiers.iter().any(|(_, name)| name == "P1"), "{tiers:?}");
}

// --- initial_target_index ---

#[test]
fn initial_target_index_finds_the_designs_own_named_material() {
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let material = MaterialSelection {
        name: Some("Quartz".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let quartz_index = design_material_index_from_name(Some("Quartz"), &options);
    assert_eq!(initial_target_index(&material, &options), Ok(quartz_index));
}

#[test]
fn initial_target_index_seeds_the_custom_ri_sentinel_for_a_nameless_override() {
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let material = MaterialSelection {
        name: None,
        specific_gravity_override: None,
        refractive_index_override: Some(1.6),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    assert_eq!(
        initial_target_index(&material, &options),
        Ok(i32::try_from(options.len()).unwrap() - 1)
    );
    assert_eq!(
        options.last().map(String::as_str),
        Some("Custom RI...")
    );
}

#[test]
fn initial_target_index_falls_back_to_none_for_a_plain_nameless_material() {
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let material = MaterialSelection::default();
    assert_eq!(initial_target_index(&material, &options), Ok(0));
}

// --- resolve_target_selection ---

/// The dialog's own list and a form over it, as the production callers build them.
fn form_over<'a>(options: &'a [String], text: &'a str) -> TargetForm<'a> {
    TargetForm {
        options,
        combo_index: 0,
        ri_override_text: text,
    }
}

#[test]
fn resolve_target_selection_reports_an_unparseable_ri_override_instead_of_falling_back() {
    let design = diamond_design();
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let err = resolve_target_selection(&design, &custom, form_over(&options, "1,74."))
        .expect_err("a malformed RI override must be refused");
    assert!(
        err.contains("1,74."),
        "error should name the bad text: {err}"
    );
    let selection = resolve_target_selection(&design, &custom, form_over(&options, "1,74"))
        .expect("an RI override accepts a decimal comma");
    assert_eq!(selection.refractive_index_override, Some(1.74));
}

#[test]
fn resolve_target_selection_reports_a_non_positive_ri_override() {
    let design = diamond_design();
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let err = resolve_target_selection(&design, &custom, form_over(&options, "0.5"))
        .expect_err("an RI override of 0.5 is not physically valid");
    assert!(err.contains("greater than 1.0"), "got: {err}");
}

#[test]
fn resolve_target_selection_accepts_a_valid_ri_override() {
    let design = diamond_design();
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let selection = resolve_target_selection(&design, &custom, form_over(&options, "1.74"))
        .expect("a well-formed RI override must parse");
    assert_eq!(selection.refractive_index_override, Some(1.74));
}

// --- target_display_name ---

#[test]
fn target_display_name_shows_none_for_a_nameless_uncustomized_selection() {
    let selection = MaterialSelection::default();
    assert_eq!(target_display_name(&selection), "(none)");
}

#[test]
fn target_display_name_shows_custom_ri_for_a_nameless_override() {
    let selection = MaterialSelection {
        name: None,
        specific_gravity_override: None,
        refractive_index_override: Some(1.74),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    assert_eq!(target_display_name(&selection), "Custom RI");
}

#[test]
fn target_display_name_shows_the_picked_material_name() {
    let selection = MaterialSelection {
        name: Some("Quartz".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    assert_eq!(target_display_name(&selection), "Quartz");
}

// --- The Compare to Baseline rows (`compare_row_items` over `compare_rows`) ---

fn tier_for_diff(name: &str, angle_deg: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0],
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// The design that holds exactly `tiers`.
fn design_of(tiers: &[ConstraintTier]) -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::default(),
        tiers.to_vec(),
    )
}

/// The rows the dialog shows for `before` held as the Baseline against `after`, built by the
/// production row builder.
fn baseline_rows(
    before: &[ConstraintTier],
    before_solved: Option<Vec<SolvedTier>>,
    after: &[ConstraintTier],
    after_solved: Option<&[SolvedTier]>,
) -> Vec<BaselineDiffItem> {
    let snapshot = DesignSnapshot {
        design: design_of(before),
        solved: before_solved,
        label: "Baseline".to_owned(),
        origin: SnapshotOrigin::Taken,
    };
    compare_row_items(compare_rows(&snapshot, &design_of(after), after_solved))
}

#[test]
fn a_compare_row_labels_an_unchanged_position_same() {
    let before = vec![tier_for_diff("Table", 0.0)];
    let rows = baseline_rows(&before, None, &before, None);
    assert_eq!(rows[0].status_label.as_str(), "Same");
    assert_eq!(rows[0].status, BaselineDiffStatus::Same);
    assert_eq!(rows[0].mast_change.as_str(), "-");
}

#[test]
fn a_compare_row_labels_a_moved_angle_changed() {
    let before = vec![tier_for_diff("Star", 15.0)];
    let mut after = before.clone();
    after[0].angle_deg = 16.0;
    let rows = baseline_rows(&before, None, &after, None);
    assert_eq!(rows[0].status_label.as_str(), "Changed");
    assert_eq!(rows[0].status, BaselineDiffStatus::Changed);
    assert_eq!(rows[0].old_angle.as_str(), "15.00\u{b0}");
    assert_eq!(rows[0].new_angle.as_str(), "16.00\u{b0}");
}

#[test]
fn a_compare_row_reports_a_signed_mast_delta_when_both_masts_are_known() {
    let solved = |mast| {
        vec![SolvedTier {
            mast,
            strategy: SolveStrategy::ScaleReference,
            detail: String::new(),
        }]
    };
    let before = vec![tier_for_diff("Table", 0.0)];
    let rows = baseline_rows(&before, Some(solved(0.5)), &before, Some(&solved(0.55)));
    assert_eq!(rows[0].mast_change.as_str(), "+0.0500");
}

#[test]
fn compare_rows_label_added_and_removed_positions() {
    let before = vec![tier_for_diff("Table", 0.0)];
    let after = vec![tier_for_diff("Table", 0.0), tier_for_diff("Star", 15.0)];
    let rows = baseline_rows(&before, None, &after, None);
    assert_eq!(rows[0].status_label.as_str(), "Same");
    assert_eq!(rows[1].status_label.as_str(), "Added");
    assert_eq!(rows[1].status, BaselineDiffStatus::Added);

    let rows_reverse = baseline_rows(&after, None, &before, None);
    assert_eq!(rows_reverse[1].status_label.as_str(), "Removed");
    assert_eq!(rows_reverse[1].status, BaselineDiffStatus::Removed);
    assert!(rows_reverse[1].place.ends_with(" of the Baseline"));
}

#[test]
fn compare_rows_carry_the_tier_index_and_name_through() {
    let before = vec![tier_for_diff("Table", 0.0), tier_for_diff("Star", 15.0)];
    let mut after = before.clone();
    after[1].angle_deg = 16.0;
    let rows = baseline_rows(&before, None, &after, None);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].tier_index, 1);
    assert_eq!(rows[1].place.as_str(), "Tier #2");
    assert_eq!(rows[1].name.as_str(), "Star");
    assert_eq!(rows[1].status_label.as_str(), "Changed");
}

/// The Baseline compare rows read the same facets in another order as "Same" (for the
/// index list and the detached set), and a real index change as "Changed".
#[test]
fn compare_rows_read_reordered_indices_same_and_a_real_index_change_changed() {
    let mut before = vec![tier_for_diff("Table", 0.0), tier_for_diff("Star", 15.0)];
    before[1].indices = vec![0.0, 24.0, 48.0];
    before[1].detached = vec![12.0, 36.0];
    let mut after = before.clone();
    after[1].indices = vec![48.0, 0.0, 24.0];
    after[1].detached = vec![36.0, 12.0];
    let rows = baseline_rows(&before, None, &after, None);
    assert_eq!(rows[1].status_label.as_str(), "Same");

    after[1].indices = vec![0.0, 24.0, 47.0];
    let rows = baseline_rows(&before, None, &after, None);
    assert_eq!(rows[1].status_label.as_str(), "Changed");
}

// --- The Optimize candidate list ---

fn candidate_with(kind: CandidateKind, score: f32) -> SearchCandidate {
    let mut validity = RetargetValidity::unchecked(&InvalidReason::NotClosed);
    validity.status = ValidityStatus::Valid;
    validity.reasons.clear();
    SearchCandidate {
        preservation: None,
        kind,
        role: None,
        angles: Vec::new(),
        anchors: Vec::new(),
        validity,
        metrics: RetargetMetrics::default(),
        numbers: CandidateNumbers {
            score,
            windowing_pct: 4.5,
            brilliance_pct: 81.0,
            extinction_pct: 3.0,
            yield_loss_pct: 40.5,
        },
        design: diamond_design(),
    }
}

/// A closed bipyramid: a stone that closes and whose meets can be captured.
pub(super) fn closed_bipyramid() -> Design {
    let tiers = [45.0, -45.0]
        .into_iter()
        .enumerate()
        .map(|(index, angle_deg)| ConstraintTier {
            angle_deg,
            name: format!("Tier {index}"),
            indices: vec![0.0, 24.0, 48.0, 72.0],
            constraint: MeetConstraint::ScaleReference(0.5),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        })
        .collect();
    let meta = ScheduleMeta {
        symmetry_order: 4,
        ..ScheduleMeta::standard_round_brilliant()
    };
    let mut design = Design::new(PreformSpec::block(4.0, 4.0, 4.0), meta, tiers);
    design.ensure_tier_ids();
    design
}

/// A closed bipyramid baseline for the candidate-list tests.
fn report_baseline() -> Arc<pleochroma_cut_core::meet_preservation::MeetPreservationBaseline> {
    use pleochroma_cut_core::meet_preservation::MeetPreservationBaseline;
    let design = closed_bipyramid();
    Arc::new(MeetPreservationBaseline::capture(&design).expect("closed baseline"))
}

fn report_with(candidates: Vec<SearchCandidate>, evaluations: usize) -> SearchReport {
    SearchReport {
        start: StartPoint::Shift,
        shift_validity: RetargetValidity::unchecked(&InvalidReason::NotClosed),
        candidates,
        dropped: Vec::new(),
        removed: Removed::default(),
        evaluations,
        free_tiers: 4,
        keep_look: false,
        look_fallback: false,
        look_start: false,
        baseline: report_baseline(),
    }
}

#[test]
fn the_candidate_list_numbers_the_options_and_says_where_each_came_from() {
    let rows = candidate_row_views(&[
        candidate_with(CandidateKind::Optimized, 8.0),
        candidate_with(CandidateKind::Shift, 9.5),
        candidate_with(CandidateKind::Partial { percent: 40 }, 11.0),
    ]);
    assert_eq!(
        rows.iter().map(|row| row.rank).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert_eq!(rows[0].label, "Searched angles");
    assert_eq!(rows[1].label, "Shift result");
    assert_eq!(rows[2].label, "Part of the Shift change (40 %)");
    assert_eq!(rows[0].score, "92.0");
    assert_eq!(rows[0].windowing, "4.5 %");
    assert_eq!(rows[0].brilliance, "81.0 %");
    assert_eq!(rows[0].extinction, "3.0 %");
    assert_eq!(rows[0].yield_loss, "40.5 %");
    assert!(rows.iter().all(|row| row.verdict == "Valid"));
}

#[test]
fn the_candidate_score_is_shown_as_one_hundred_minus_the_loss_and_never_below_zero() {
    // The look penalty can push the internal loss above 100; the list clamps at the edge.
    let rows = candidate_row_views(&[
        candidate_with(CandidateKind::Optimized, 37.5),
        candidate_with(CandidateKind::Shift, 120.0),
    ]);
    assert_eq!(rows[0].score, "62.5");
    assert_eq!(rows[1].score, "0.0");
}

/// Real facts for a candidate: the identity validation of a closed bipyramid.
fn real_facts() -> pleochroma_cut_core::meet_preservation::PreservationFacts {
    use pleochroma_cut_core::meet_preservation::{MeetPreservationBaseline, PreservationPolicy};
    let design = closed_bipyramid();
    MeetPreservationBaseline::capture(&design)
        .expect("closed baseline")
        .validate(&design, PreservationPolicy::RETARGET)
        .expect("the design preserves its own meets")
}

#[test]
fn the_role_label_follows_the_selected_role_not_the_list_position() {
    let facts = real_facts();
    let with_role = |role: Option<CandidateRole>, kind: CandidateKind| {
        let mut candidate = candidate_with(kind, 8.0);
        candidate.preservation = Some(facts);
        candidate.role = role;
        candidate
    };
    // The closest option is listed FIRST here: a positional rule would call it "Best".
    let rows = candidate_row_views(&[
        with_role(Some(CandidateRole::Closest), CandidateKind::Optimized),
        with_role(Some(CandidateRole::BestOptics), CandidateKind::Shift),
        with_role(
            Some(CandidateRole::Balanced),
            CandidateKind::Partial { percent: 40 },
        ),
        with_role(None, CandidateKind::Optimized),
    ]);
    assert_eq!(rows[0].label, "Closest to original - Searched angles");
    assert_eq!(rows[1].label, "Best optics within limits - Shift result");
    assert_eq!(rows[2].label, "Balanced - Part of the Shift change (40 %)");
    // An option with no role is named by its origin alone, never called "Balanced".
    assert_eq!(rows[3].label, "Searched angles");
}

#[test]
fn an_option_without_preservation_facts_gets_no_role_label() {
    let mut candidate = candidate_with(CandidateKind::Optimized, 8.0);
    candidate.role = Some(CandidateRole::BestOptics);
    assert_eq!(
        candidate_row_views(&[candidate])[0].label,
        "Searched angles"
    );
}

#[test]
fn a_candidate_that_failed_the_check_says_not_valid() {
    let mut invalid = candidate_with(CandidateKind::Optimized, 8.0);
    invalid.validity.status = ValidityStatus::Invalid;
    let rows = candidate_row_views(&[invalid, candidate_with(CandidateKind::Shift, 9.5)]);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].verdict, "Not valid");
    assert_eq!(rows[1].verdict, "Valid");
}

#[test]
fn the_search_summary_counts_the_candidates_and_the_steps() {
    let two = report_with(
        vec![
            candidate_with(CandidateKind::Optimized, 8.0),
            candidate_with(CandidateKind::Shift, 9.5),
        ],
        120,
    );
    assert_eq!(
        search_summary_line(&two),
        "2 valid candidates, best score first (higher is better). The search used 120 steps."
    );
    let one = report_with(vec![candidate_with(CandidateKind::Shift, 9.5)], 40);
    assert!(search_summary_line(&one).starts_with("1 valid candidate, "));
    assert_eq!(
        search_summary_line(&report_with(Vec::new(), 40)),
        "No valid candidate was found."
    );
    let mut invalid = candidate_with(CandidateKind::Shift, 9.5);
    invalid.validity.status = ValidityStatus::Invalid;
    let headline = invalid.validity.headline();
    assert_eq!(
        search_summary_line(&report_with(vec![invalid], 40)),
        format!("No valid candidate was found. The first candidate: {headline}")
    );
}

/// A candidate whose look was read: kept, or changed by a pair of rows that swapped.
fn candidate_with_look(kind: CandidateKind, score: f32, kept: bool) -> SearchCandidate {
    let mut candidate = candidate_with(kind, score);
    candidate.validity.look = Some(pleochroma_cut_core::LookReport {
        kept,
        largest_share_change: None,
        order_swaps: if kept {
            Vec::new()
        } else {
            vec![pleochroma_cut_core::OrderSwap {
                steeper: 0,
                shallower: 1,
                inversion_deg: 0.5,
            }]
        },
        shape_limit: None,
    });
    candidate
}

#[test]
fn an_option_that_changes_the_look_is_marked_and_the_summary_says_how_the_list_is_ordered() {
    let kept = || candidate_with_look(CandidateKind::Shift, 9.5, true);
    let changed = || candidate_with_look(CandidateKind::Optimized, 8.0, false);
    let rows = candidate_row_views(&[kept(), changed()]);
    assert!(!rows[0].look_changed && rows[1].look_changed);
    // An option whose look was not read is not marked.
    assert!(!candidate_row_views(&[candidate_with(CandidateKind::Shift, 9.5)])[0].look_changed);

    assert_eq!(
        search_summary_line(&report_with(vec![kept(), changed()], 120)),
        "2 valid candidates, the ones that keep the design's look first, each group best score first (higher is better). The search used 120 steps."
    );
    assert_eq!(
        search_summary_line(&report_with(vec![changed()], 40)),
        "1 valid candidate, with a changed look. The search used 40 steps."
    );
    assert_eq!(
        search_summary_line(&report_with(vec![changed(), changed()], 40)),
        "2 valid candidates, best score first (higher is better), each with a changed look. The search used 40 steps."
    );
    assert_eq!(
        search_summary_line(&report_with(vec![kept(), kept()], 40)),
        "2 valid candidates, best score first (higher is better). The search used 40 steps."
    );
}

