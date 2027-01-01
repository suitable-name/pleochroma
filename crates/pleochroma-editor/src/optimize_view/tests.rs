//! Optimize view-model tests: the result table and status line, the preview
//! candidates, the tone rows, the change rows and the facet count.

use super::*;
use crate::optimize_view::test_support::tier;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{AngleChange, ConstraintTier, ObjectiveComponents};

mod material;
mod outcome_preview;
mod weights;

fn scale_reference_tier(value: f64) -> ConstraintTier {
    tier("T", 0.0, MeetConstraint::ScaleReference(value))
}

/// A hand-built [`OptimizeOutcome`] whose `after` makes extinction worse while windowing
/// and tilt brilliance improve. [`optimize_result_rows`] must report each component, not
/// only the blended score.
fn sample_outcome(changed: bool, cancelled: bool) -> OptimizeOutcome {
    OptimizeOutcome {
        provenance: None,
        before: ObjectiveComponents {
            windowing_pct: 12.5,
            extinction_pct: 8.0,
            tilt_brilliance_pct: 60.0,
        },
        before_score: 20.0,
        before_yield_loss_pct: 30.0,
        after: ObjectiveComponents {
            windowing_pct: 9.25,
            extinction_pct: 11.0,
            tilt_brilliance_pct: 65.0,
        },
        after_score: 15.0,
        after_yield_loss_pct: 25.0,
        evaluations: 42,
        changes: if changed {
            vec![AngleChange {
                index: 3,
                from_deg: -40.0,
                to_deg: -41.5,
            }]
        } else {
            Vec::new()
        },
        cancelled,
        polish_evaluations: 0,
        polish_improvement: 0.0,
    }
}

#[test]
fn optimize_result_rows_reports_each_component_separately_never_collapsed() {
    let outcome = sample_outcome(true, false);
    let rows = optimize_result_rows(&outcome);
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].label.as_str(), "Windowing");
    assert_eq!(rows[0].before.as_str(), "12.50%");
    // Lower windowing is better -- a negative delta reads as "better".
    assert_eq!(rows[0].after.as_str(), "9.25% (-3.25%, better)");
    // Worse extinction is shown as worse, even when the blended score improves.
    assert_eq!(rows[1].label.as_str(), "Extinction");
    assert_eq!(rows[1].before.as_str(), "8.00%");
    assert_eq!(rows[1].after.as_str(), "11.00% (+3.00%, worse)");
    assert_eq!(rows[2].label.as_str(), "Tilt brilliance");
    assert_eq!(rows[2].before.as_str(), "60.00%");
    // Higher tilt brilliance is better -- a positive delta reads as "better".
    assert_eq!(rows[2].after.as_str(), "65.00% (+5.00%, better)");
    // Less yield loss (less preform thrown away) reads as better.
    assert_eq!(rows[3].label.as_str(), "Yield loss");
    assert_eq!(rows[3].before.as_str(), "30.00%");
    assert_eq!(rows[3].after.as_str(), "25.00% (-5.00%, better)");
    assert_eq!(rows[4].label.as_str(), "Blended score");
    // The blended score shows 100 minus the internal loss, so a better candidate has a
    // positive delta; the verdict still follows the loss.
    assert_eq!(rows[4].before.as_str(), "80.00");
    assert_eq!(rows[4].after.as_str(), "85.00 (+5.00, better)");
    assert_eq!(rows[4].direction, 1);
}

#[test]
fn the_blended_score_row_clamps_a_penalised_loss_but_keeps_the_loss_verdict() {
    // A "keep the look" penalty can lift the loss above 100: both cells read 0, yet the
    // verdict still follows the real loss difference.
    let mut outcome = sample_outcome(true, false);
    outcome.before_score = 130.0;
    outcome.after_score = 120.0;
    let rows = optimize_result_rows(&outcome);
    assert_eq!(rows[4].before.as_str(), "0.00");
    assert_eq!(rows[4].after.as_str(), "0.00 (off the scale, better)");
    assert_eq!(rows[4].direction, 1);

    outcome.before_score = 15.0;
    outcome.after_score = 20.0;
    let rows = optimize_result_rows(&outcome);
    assert_eq!(rows[4].before.as_str(), "85.00");
    assert_eq!(rows[4].after.as_str(), "80.00 (-5.00, worse)");
    assert_eq!(rows[4].direction, -1);
}

#[test]
fn build_optimize_preview_design_rejects_an_uncertified_outcome() {
    // A hand-built outcome carries no provenance, so it cannot be previewed: the ghost preview
    // shows only states the optimizer certified, and never mutates the design it is given. The
    // positive case (a certified outcome rebuilds exactly the accepted state, moving only the
    // changed tiers) is in `outcome_preview`.
    let mut design = Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        pleochroma_cut_core::ScheduleMeta::default(),
        vec![
            scale_reference_tier(0.5),
            scale_reference_tier(0.6),
            scale_reference_tier(0.7),
            ConstraintTier {
                angle_deg: -40.0,
                name: "P1".to_string(),
                indices: vec![0.0, 24.0],
                constraint: MeetConstraint::ScaleReference(0.8),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            },
        ],
    );
    design.tiers[3].angle_deg = -40.0;
    let outcome = sample_outcome(true, false); // changes tier index 3 to -41.5
    let preview = build_optimize_preview_design(&design, &outcome);
    assert!(preview.is_err(), "uncertified outcomes must be rejected");
    // The original design is never mutated.
    assert!((design.tiers[3].angle_deg - (-40.0)).abs() < 1e-9);
}

#[test]
fn build_optimize_preview_design_refuses_an_out_of_range_change_index() {
    // A design edited after the run can shrink the tier list under a stale outcome. The
    // change must be refused with an error, never skipped or panicked on.
    let design = Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        pleochroma_cut_core::ScheduleMeta::default(),
        vec![scale_reference_tier(0.5)],
    );
    let outcome = sample_outcome(true, false); // names tier index 3, out of range
    let preview = build_optimize_preview_design(&design, &outcome);
    assert!(preview.is_err(), "stale indices cannot be silently skipped");
}

#[test]
fn after_with_delta_reports_unchanged_when_the_value_did_not_move() {
    assert_eq!(
        after_with_delta(5.0, 5.0, false, "%"),
        ("5.00% (0.00%, unchanged)".to_string(), 0)
    );
}

#[test]
fn a_change_lost_in_rounding_reads_unchanged() {
    let row = metric_row("Windowing", 12.341, 12.338, false, "%");
    assert_eq!(row.before, "12.34%");
    assert_eq!(row.after, "12.34% (0.00%, unchanged)");
    assert_eq!(row.direction, 0);
}

#[test]
fn optimize_status_text_reports_the_change_and_evaluation_count() {
    let text = optimize_status_text(&sample_outcome(true, false));
    assert!(text.contains("1 tier "));
    assert!(text.contains("42 evaluations"));
    assert!(!text.contains("cancelled"));
}

#[test]
fn optimize_status_text_reports_no_improving_move_when_nothing_changed() {
    let text = optimize_status_text(&sample_outcome(false, false));
    assert!(text.contains("no improving move"));
}

#[test]
fn optimize_status_text_stops_a_cancelled_run_first_and_keeps_the_partial_result() {
    // The partial result stays in `after` and `changes`; a cancelled run says first that
    // it was stopped and that the best result found so far is shown.
    let text = optimize_status_text(&sample_outcome(true, true));
    assert_eq!(
        text,
        "Optimize was stopped after 42 evaluations; showing the best result found so far."
    );
}

#[test]
fn a_cancelled_run_without_changes_does_not_claim_a_local_optimum() {
    let text = optimize_status_text(&sample_outcome(false, true));
    assert!(
        text.starts_with("Optimize was stopped after 42 evaluations"),
        "{text}"
    );
    assert!(!text.contains("local optimum"), "{text}");
}

#[test]
fn optimize_status_text_names_the_polish_stages_own_contribution_when_it_ran() {
    // The polish stage's own contribution must be visible to the cutter, with a real plural.
    let mut outcome = sample_outcome(true, false);
    outcome.polish_evaluations = 31;
    outcome.polish_improvement = 0.42;
    let text = optimize_status_text(&outcome);
    assert!(
        text.contains("The polish stage added 0.42 points in 31 evaluations."),
        "{text}"
    );
    outcome.polish_evaluations = 1;
    let text = optimize_status_text(&outcome);
    assert!(
        text.contains("The polish stage added 0.42 points in 1 evaluation."),
        "{text}"
    );
}

#[test]
fn optimize_status_text_omits_the_polish_note_when_the_stage_never_ran() {
    let text = optimize_status_text(&sample_outcome(true, false));
    assert!(!text.contains("polish"));
}

fn meet_existing_tier(name: &str) -> ConstraintTier {
    tier(name, -40.0, MeetConstraint::MeetExisting)
}

fn fresh_design() -> Design {
    crate::EditorSession::fresh().design
}

#[test]
fn optimize_hint_is_unavailable_when_every_tier_is_pinned() {
    // With only `ScaleReference` tiers there is no free tier; the hint explains this rather
    // than reporting an error.
    // The tiers sit at a real angle. An angle of 0 is a table, which no
    // search moves, and its own hint says no independent angle can change.
    let mut design = fresh_design();
    for mast in [0.5, 0.8] {
        design.tiers.push(ConstraintTier {
            angle_deg: -41.0,
            ..scale_reference_tier(mast)
        });
    }

    let (available, hint) = optimize_hint(&design, 200);
    assert!(!available);
    assert_eq!(
        hint,
        "Every available angle is pinned. Turn on \"Vary Anchored Tiers\", or adopt a meet."
    );
}

#[test]
fn optimize_hint_is_available_once_a_tier_is_free_to_move() {
    let mut design = fresh_design();
    design.tiers.push(scale_reference_tier(0.5));
    design.tiers.push(meet_existing_tier("P1"));

    let (available, hint) = optimize_hint(&design, 200);
    assert!(available);
    assert!(
        hint.contains('1'),
        "expected the free-tier count in: {hint}"
    );
    assert!(hint.to_lowercase().contains("cancel"));
}

#[test]
fn optimize_hint_quotes_the_configured_budget_not_a_hardcoded_number() {
    let mut design = fresh_design();
    design.tiers.push(scale_reference_tier(0.5));
    design.tiers.push(meet_existing_tier("P1"));

    let (_, hint) = optimize_hint(&design, 750);
    assert!(hint.contains("750"), "expected the budget in: {hint}");
    assert!(!hint.contains("200-evaluation"));
}

#[test]
fn optimize_hint_names_the_grading_tray() {
    let mut design = fresh_design();
    design.tiers.push(scale_reference_tier(0.5));
    design.tiers.push(meet_existing_tier("P1"));

    let (_, hint) = optimize_hint(&design, 200);
    assert!(hint.contains("under the grading tray"));
}

fn design_with_named_tiers(names: &[&str]) -> Design {
    let mut design = fresh_design();
    for &name in names {
        let mut tier = meet_existing_tier(name);
        tier.indices = vec![0.0];
        design.tiers.push(tier);
    }
    design
}

#[test]
fn facet_count_from_solved_excludes_the_preform_s_own_planes() {
    // A design with no tiers must show zero facets, not the preform's own plane count.
    let design = fresh_design();
    let solved = design.solve().expect("a tierless design still solves");
    assert_eq!(
        facet_count_from_solved(&design, &solved),
        0,
        "an uncut preform has no facets of its own to count"
    );
}

#[test]
fn optimize_change_rows_formats_one_row_per_angle_change_with_the_tiers_own_name() {
    let design = design_with_named_tiers(&["G1", "P1"]);
    let mut preview = design.clone();
    preview.tiers[1].angle_deg = -41.5;
    let rows = change_rows_between(&design, &preview);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tier_number.as_str(), "#2");
    assert_eq!(rows[0].name.as_str(), "P1");
    // The tier is stored at -40 and moves to -41.5: a person reads 40.00 and 41.50 (the
    // pavilion side comes from the block), and the tier got 1.5 degrees steeper.
    assert_eq!(rows[0].from_angle.as_str(), "40.00\u{b0}");
    assert_eq!(rows[0].to_angle.as_str(), "41.50\u{b0}");
    assert_eq!(rows[0].delta.as_str(), "+1.50\u{b0}");
    assert_eq!(rows[0].follows.as_str(), "");
}

#[test]
fn optimize_change_rows_reads_a_flatter_pavilion_move_as_a_negative_change() {
    let mut design = design_with_named_tiers(&["G1", "P1"]);
    design.tiers[1].angle_deg = -41.5;
    let mut preview = design.clone();
    preview.tiers[1].angle_deg = -40.0;
    let rows = change_rows_between(&design, &preview);
    // Stored -41.5 to -40: flatter by 1.5, so the change keeps its explicit minus sign while
    // both angles are positive.
    assert_eq!(rows[0].from_angle.as_str(), "41.50\u{b0}");
    assert_eq!(rows[0].to_angle.as_str(), "40.00\u{b0}");
    assert_eq!(rows[0].delta.as_str(), "-1.50\u{b0}");
}

#[test]
fn optimize_change_rows_leaves_a_crown_angle_as_it_is() {
    let mut design = design_with_named_tiers(&["C1"]);
    design.tiers[0].angle_deg = 34.0;
    let mut preview = design.clone();
    preview.tiers[0].angle_deg = 35.25;
    let rows = change_rows_between(&design, &preview);
    assert_eq!(rows[0].from_angle.as_str(), "34.00\u{b0}");
    assert_eq!(rows[0].to_angle.as_str(), "35.25\u{b0}");
    assert_eq!(rows[0].delta.as_str(), "+1.25\u{b0}");
}

#[test]
fn optimize_change_rows_names_an_old_style_tier_by_its_standard_code() {
    use crate::deep_solve::{TierMastDelta, deep_solve_row_texts};
    use pleochroma_cut_core::TierId;
    // Tiers named the old way (`1`, `2`) show the same code the tier table shows.
    let design = design_with_named_tiers(&["1", "2"]);
    let codes = pleochroma_cut_core::compute_tier_labels(&design.tiers);
    let mut preview = design.clone();
    preview.tiers[1].angle_deg = -41.0;
    let rows = change_rows_between(&design, &preview);
    assert_eq!(rows[0].name.as_str(), codes[1].code.as_str());
    assert_ne!(rows[0].name.as_str(), "2");
    let deltas = [
        TierMastDelta {
            tier_index: 1,
            tier_id: TierId(1),
            before_mast: 1.0,
            after_mast: 1.1,
        },
        TierMastDelta {
            tier_index: 9,
            tier_id: TierId(9),
            before_mast: 1.0,
            after_mast: 1.1,
        },
    ];
    let names: Vec<String> = deep_solve_row_texts(&deltas, &design)
        .into_iter()
        .map(|row| row.name)
        .collect();
    assert_eq!(names[0], codes[1].code);
    assert_eq!(names[1], "", "a vanished tier has no name");
}

#[test]
fn facet_count_from_solved_is_the_length_of_the_designs_expanded_planes() {
    let mut design = design_with_named_tiers(&["G1"]);
    design.tiers[0].constraint = MeetConstraint::ScaleReference(1.0);
    let solved = design
        .solve()
        .expect("a single scale-reference tier always solves");
    assert_eq!(
        facet_count_from_solved(&design, &solved),
        design.planes_from_solved(&solved).len()
            - design.preform.planes_offset(design.preform_y_offset).len()
    );
    assert!(
        facet_count_from_solved(&design, &solved) > 0,
        "a solved design always has at least one facet plane"
    );
}

#[test]
fn the_start_and_progress_status_lines_name_the_stage() {
    assert_eq!(
        optimize_start_status(None),
        "Optimizing... 0 evaluations, 0.0s elapsed"
    );
    let coordinate = optimize_progress_status(SearchStage::Coordinate, 12, 220, None, 1.26);
    assert_eq!(
        coordinate,
        "Optimizing... 12 of ~220 evaluations, 1.3s elapsed"
    );
    assert!(optimize_progress_status(SearchStage::Polish, 3, 10, None, 0.0).contains("(polish)"));
    assert!(
        optimize_progress_status(SearchStage::BaselineFull, 0, 10, None, 0.0)
            .contains("starting point")
    );
    assert!(
        optimize_progress_status(SearchStage::FinalFull, 0, 10, None, 0.0).contains("the result")
    );
}

#[test]
fn the_progress_line_names_the_start_and_the_best_score_of_a_multi_start_run() {
    let start = StartProgress {
        index: 2,
        count: 8,
        best_fast_score: 12.411,
    };
    assert_eq!(
        optimize_progress_status(SearchStage::Coordinate, 412, 983, Some(start), 6.24),
        "Optimizing... start 3 of 8, best 87.59, 412 of ~983 evaluations, 6.2s elapsed"
    );
    assert_eq!(
        optimize_progress_status(SearchStage::Polish, 900, 983, Some(start), 9.0),
        "Optimizing (polish)... start 3 of 8, best 87.59, 900 of ~983 evaluations, 9.0s elapsed"
    );
    assert_eq!(
        optimize_progress_status(SearchStage::Screening, 24, 983, Some(start), 0.44),
        "Optimizing... screening 24 of 28 starting points, 0.4s elapsed"
    );
    assert_eq!(
        optimize_progress_status(SearchStage::Screening, 24, 983, None, 0.44),
        "Optimizing... screening starting points, 24 drawn, 0.4s elapsed"
    );
    // The full-fidelity stages say nothing about starts.
    assert!(
        !optimize_progress_status(SearchStage::FinalFull, 0, 983, Some(start), 1.0)
            .contains("start 3")
    );
}

#[test]
fn optimize_hint_mentions_the_starts() {
    let mut design = fresh_design();
    design.tiers.push(scale_reference_tier(0.5));
    design.tiers.push(meet_existing_tier("P1"));
    let (_, hint) = optimize_hint(&design, 800);
    assert!(hint.contains("starting arrangements"), "{hint}");
}

#[test]
fn direction_of_follows_the_metrics_own_polarity() {
    assert_eq!(direction_of(1.0, 0.0, 2, false), 1);
    assert_eq!(direction_of(0.0, 1.0, 2, false), -1);
    assert_eq!(direction_of(0.0, 1.0, 2, true), 1);
    assert_eq!(direction_of(1.0, 0.0, 2, true), -1);
    assert_eq!(direction_of(1.0, 1.0, 2, true), 0);
    assert_eq!(
        direction_of(12.31, 12.34, 1, false),
        0,
        "both figures read 12.3 at the precision shown"
    );
}

// --- the face-up tone ---

fn tone_of(l_star: f32, chroma: f32) -> pleochroma::color::metrics::FaceUpTone {
    pleochroma::color::metrics::FaceUpTone {
        l_star,
        chroma,
        ..pleochroma::color::metrics::FaceUpTone::NONE
    }
}

/// A result whose best candidate is lighter (L* 50 to 60) and weaker (C* 20 to 10).
fn toned_result(goal: Option<ToneGoal>) -> (OptimizeResult, OptimizeCandidate) {
    let candidate = OptimizeCandidate {
        provenance: None,
        preservation_baseline: None,
        changes: Vec::new(),
        mast_changes: Vec::new(),
        after: sample_outcome(false, false).after,
        score: 15.0,
        yield_loss_pct: 25.0,
        tone: Some(tone_of(60.0, 10.0)),
        look: None,
    };
    let result = OptimizeResult {
        outcome: sample_outcome(false, false),
        mast_changes: Vec::new(),
        candidates: vec![candidate.clone()],
        tone_before: Some(tone_of(50.0, 20.0)),
        tone_goal: goal,
        lighting: pleochroma_cut_core::CANONICAL_LIGHTING_PRESET,
        starts_run: 1,
        best_start: 0,
        keep_look: false,
    };
    (result, candidate)
}

#[test]
fn tone_rows_judge_only_the_figure_the_goal_pulls_on() {
    let (result, candidate) = toned_result(Some(ToneGoal::Lighter));
    let rows = tone_result_rows(&result, &candidate);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].label, "Face-Up Lightness L*");
    assert_eq!(rows[1].label, "Face-Up Color Strength C*");
    assert_eq!(rows[0].direction, 1, "L* rose under a lighter goal");
    assert_eq!(
        rows[1].direction, 0,
        "chroma is not judged by a lighter goal"
    );

    let (result, candidate) = toned_result(Some(ToneGoal::Deeper));
    let rows = tone_result_rows(&result, &candidate);
    assert_eq!(rows[0].direction, 0);
    assert_eq!(rows[1].direction, -1, "chroma fell under a deeper goal");

    let (result, candidate) = toned_result(None);
    let rows = tone_result_rows(&result, &candidate);
    assert_eq!(rows.len(), 2, "an unweighted tone is still reported");
    assert!(rows.iter().all(|row| row.direction == 0));
    assert_eq!(rows[0].before, "50.00");
    assert!(
        rows[0].after.starts_with("60.00 (+10.00)"),
        "{}",
        rows[0].after
    );
}

#[test]
fn tone_rows_are_empty_without_both_tones() {
    let (mut result, candidate) = toned_result(None);
    result.tone_before = None;
    let none: [OptimizeResultLine; 0] = [];
    assert_eq!(tone_result_rows(&result, &candidate), none);
    let (result, mut candidate) = toned_result(None);
    candidate.tone = None;
    assert_eq!(tone_result_rows(&result, &candidate), none);
}

fn blue_sapphire() -> GemMaterial {
    GemMaterial::sapphire().with_body_color(
        pleochroma::optics::materials::body_color::BODY_COLOR_PRESETS[1].absorption_rgb,
    )
}

#[test]
fn a_material_has_body_colour_only_with_a_positive_band() {
    assert!(!material_has_body_color(&GemMaterial::diamond()));
    assert!(material_has_body_color(&blue_sapphire()));
}

#[test]
fn the_scale_note_has_a_branch_for_colour_size_and_light() {
    let mut design = crate::EditorSession::fresh().design;
    assert_eq!(
        tone_scale_note(&design, &GemMaterial::diamond()),
        "The material has no body color, so the tone objective has nothing to work on. \
         Pick a color in the Stone tab."
    );

    let material = blue_sapphire();
    for width in [
        None,
        Some(0.0),
        Some(-1.0),
        Some(f64::NAN),
        Some(f64::INFINITY),
    ] {
        design.girdle_diameter_mm = width;
        assert_eq!(
            tone_scale_note(&design, &material),
            "No stone size set. Face-up color is worked out for a 7 mm stone (the swatch \
             calibration), under the grading tray. Set the Girdle Width in the Stone tab to \
             size it."
        );
    }

    design.girdle_diameter_mm = Some(6.5);
    assert_eq!(
        tone_scale_note(&design, &material),
        "Face-up color is worked out for a 6.5 mm stone (Stone tab), under the grading tray."
    );
}

#[test]
fn a_zoned_material_gets_the_zones_note() {
    let design = crate::EditorSession::fresh().design;
    assert_eq!(
        tone_scale_note(&design, &GemMaterial::ametrine()),
        "The tone objective does not see color zones yet: it rates the base color only. \
         Remove the stone's color pattern, or leave Tone at zero."
    );
}

#[test]
fn the_unset_size_sentence_names_seven_mm() {
    let design = crate::EditorSession::fresh().design;
    let note = tone_scale_note(&design, &blue_sapphire());
    assert!(note.contains("7 mm"), "{note}");
    assert!(!note.contains("model unit"), "{note}");
}

#[test]
fn only_an_unzoned_material_is_seen_by_the_tone_objective() {
    assert!(tone_sees_material(&GemMaterial::sapphire()));
    assert!(!tone_sees_material(&GemMaterial::ametrine()));
}

#[test]
fn the_swatch_caption_names_the_light() {
    assert_eq!(tone_lighting_label(), "under the grading tray");
}

#[test]
fn the_tone_caption_matches_the_canonical_light() {
    use pleochroma::color::metrics::{ToneIlluminant, canonical_environment};
    assert_eq!(
        pleochroma_cut_core::CANONICAL_LIGHTING_PRESET,
        pleochroma::optics::LightingPreset::IsoHemisphere
    );
    assert!(
        ToneIlluminant::for_environment(canonical_environment()).uses_preset_light(),
        "the canonical environment lights the tone with its own D65 preset light"
    );
}

#[test]
fn the_tone_note_names_the_grading_tray_whatever_the_viewport_shows() {
    let mut design = crate::EditorSession::fresh().design;
    let material = blue_sapphire();
    for width in [None, Some(0.0), Some(6.5), Some(12.0)] {
        design.girdle_diameter_mm = width;
        let note = tone_scale_note(&design, &material);
        assert!(note.contains("under the grading tray"), "{note}");
        for word in ["UV", "lamp", "daylight", "D65", "Live Render"] {
            assert!(!note.contains(word), "{word} in {note}");
        }
    }
    let caption = tone_lighting_label();
    assert_eq!(caption, "under the grading tray");
}
