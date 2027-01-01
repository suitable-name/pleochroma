//! Deep Solve availability gates, the status text, the per-tier row text and the mast
//! movements between a plain solve and Deep Solve.

use super::*;
use pleochroma::{
    geometry::meet_solver::{SolveStrategy, VerificationScore, VerificationScores},
    observation::{Observation, ObservationCoverage, ObservationStatus},
};
use pleochroma_cut_core::design::ConcaveTier;

const FLAT_HINT: &str = "Slow. Runs in the background and can be cancelled. \
                         Verification never edits constraints.";

fn printed() -> ExternalProportions {
    ExternalProportions {
        vol_w3: Some(1.2),
        lw: Some(1.0),
        ..ExternalProportions::default()
    }
}

/// The concave fixture with its first pavilion tier following a meet, so Deep Solve has
/// something to repair. A design built from an `.asc` schedule has every tier pinned.
fn concave_with_a_meet_tier() -> Design {
    let mut design = Design::concave_fixture();
    design.tiers[1].constraint = MeetConstraint::MeetExisting;
    design
}

fn flat_with_a_meet_tier() -> Design {
    let mut design = concave_with_a_meet_tier();
    design.concave_tiers.clear();
    design
}

/// A fully measured score: one proportion sample and one mast, both complete.
fn measured_score(value: f64) -> VerificationScore {
    let measured = ObservationCoverage::new(ObservationStatus::Measured, 1, 1);
    VerificationScore {
        proportions: Observation::new(Some(value), measured),
        masts: measured,
    }
}

fn report(accepted: bool) -> VerifiedSolveReport {
    VerifiedSolveReport {
        scores: VerificationScores {
            initial: measured_score(0.2),
            calibrated: measured_score(0.1),
            final_score: measured_score(0.01),
        },
        initial_score: 0.2,
        score_after_calibration: 0.1,
        final_score: 0.01,
        accepted,
        overrides_applied: 1,
        anchor_moves_applied: 0,
        pipeline_runs: 7,
    }
}

// --- availability ---

#[test]
fn without_printed_proportions_deep_solve_is_unavailable() {
    let (available, hint) = availability(&flat_with_a_meet_tier(), None);
    assert!(!available);
    assert!(hint.contains("printed proportions"), "{hint}");
}

#[test]
fn proportions_that_are_all_absent_or_not_positive_are_refused() {
    let design = flat_with_a_meet_tier();
    for targets in [
        ExternalProportions::default(),
        ExternalProportions {
            vol_w3: Some(0.0),
            ..ExternalProportions::default()
        },
        ExternalProportions {
            lw: Some(-1.0),
            ..printed()
        },
        ExternalProportions {
            hw: Some(f64::NAN),
            ..printed()
        },
        ExternalProportions {
            cw: Some(f64::INFINITY),
            ..printed()
        },
    ] {
        let (available, hint) = availability(&design, Some(&targets));
        assert!(!available);
        assert!(hint.contains("finite positive"), "{hint}");
    }
}

#[test]
fn a_design_without_an_index_gear_or_tiers_is_refused() {
    let mut no_gear = flat_with_a_meet_tier();
    no_gear.meta.gear_teeth = 0;
    let (available, hint) = availability(&no_gear, Some(&printed()));
    assert!(!available);
    assert!(hint.contains("index gear"), "{hint}");

    let mut no_tiers = flat_with_a_meet_tier();
    no_tiers.tiers.clear();
    let (available, hint) = availability(&no_tiers, Some(&printed()));
    assert!(!available);
    assert!(hint.contains("index gear"), "{hint}");
}

#[test]
fn a_design_with_every_tier_pinned_has_nothing_to_repair() {
    let mut design = flat_with_a_meet_tier();
    for tier in &mut design.tiers {
        tier.constraint = MeetConstraint::ScaleReference(0.5);
    }
    let (available, hint) = availability(&design, Some(&printed()));
    assert!(!available);
    assert!(hint.contains("pinned") && hint.contains("Adopt"), "{hint}");
}

#[test]
fn a_flat_design_with_a_meet_tier_is_available_with_the_unchanged_hint() {
    let (available, hint) = availability(&flat_with_a_meet_tier(), Some(&printed()));
    assert!(available);
    assert_eq!(hint, FLAT_HINT);
}

#[test]
fn a_concave_design_is_available_and_says_it_verifies_the_flat_stone() {
    let design = concave_with_a_meet_tier();
    assert_ne!(design.concave_tiers, [] as [ConcaveTier; 0]);
    let (available, hint) = availability(&design, Some(&printed()));
    assert!(available, "{hint}");
    assert!(hint.starts_with(FLAT_HINT), "{hint}");
    assert!(hint.contains("flat stone"), "{hint}");
    assert!(hint.contains("not part of printed proportions"), "{hint}");
}

#[test]
fn a_concave_design_still_meets_every_other_gate() {
    let design = concave_with_a_meet_tier();
    assert!(!availability(&design, None).0);

    let mut pinned = design.clone();
    for tier in &mut pinned.tiers {
        tier.constraint = MeetConstraint::ScaleReference(0.5);
    }
    let (available, hint) = availability(&pinned, Some(&printed()));
    assert!(!available);
    assert!(hint.contains("pinned"), "{hint}");

    let mut no_gear = design;
    no_gear.meta.gear_teeth = 0;
    assert!(!availability(&no_gear, Some(&printed())).0);
}

// --- status text ---

#[test]
fn the_report_text_without_concave_tiers_is_the_plain_text() {
    for accepted in [true, false] {
        for stale in [true, false] {
            let plain = format_deep_solve_report(&report(accepted), stale);
            assert_eq!(
                plain,
                format_deep_solve_report_for(&report(accepted), stale, 0)
            );
            assert!(!plain.contains("flat stone"), "{plain}");
        }
    }
}

#[test]
fn the_report_text_names_the_concave_tiers_that_are_not_verified() {
    let text = format_deep_solve_report_for(&report(true), false, 2);
    assert!(
        text.ends_with("(flat stone; 2 concave tiers are not part of the printed proportions)"),
        "{text}"
    );
    assert!(text.starts_with("Deep Solve: ACCEPTED"), "{text}");
}

#[test]
fn the_concave_note_comes_before_the_stale_note() {
    let text = format_deep_solve_report_for(&report(false), true, 1);
    let concave = text.find("(flat stone;").expect("the concave note");
    let stale = text
        .find("NOTE: the design changed")
        .expect("the stale note");
    assert!(concave < stale, "{text}");
}

#[test]
fn the_refused_report_keeps_its_diagnostics_when_stale() {
    let report = report(false);
    let fresh = format_deep_solve_report(&report, false);
    assert_eq!(
        fresh,
        "Deep Solve: not accepted -- still deviates from the printed figures. \
         combined deviation 0.2000 -> 0.0100 (1 vertex-level repair, \
         0 anchor calibration moves, 7 pipeline runs)."
    );
    let stale = format_deep_solve_report(&report, true);
    assert_eq!(
        stale,
        format!(
            "{fresh} NOTE: the design changed while this ran -- re-run Deep Solve \
             for a result that reflects the design as it is now."
        )
    );
}

#[test]
fn the_report_counts_in_real_plurals() {
    let text = format_deep_solve_report(&report(true), false);
    assert!(
        text.contains("(1 vertex-level repair, 0 anchor calibration moves, 7 pipeline runs)"),
        "{text}"
    );
}

#[test]
fn a_report_without_measurable_overlap_is_unverifiable() {
    let report = VerifiedSolveReport {
        initial_score: f64::INFINITY,
        ..report(false)
    };
    let text = format_deep_solve_report(&report, false);
    assert!(text.starts_with("Deep Solve: not accepted"), "{text}");
    assert!(text.contains("overlapped what could be measured"), "{text}");
    assert!(text.ends_with("unverifiable."), "{text}");
}

#[test]
fn a_report_with_no_measurable_figure_says_it_is_unverifiable() {
    let report = VerifiedSolveReport {
        initial_score: f64::NAN,
        ..report(false)
    };
    assert_eq!(
        format_deep_solve_report(&report, false),
        "Deep Solve: not accepted -- still deviates from the printed figures. \
         none of this design's printed figures overlapped what could be measured -- \
         unverifiable."
    );
}

// --- the printed figures and the caveat ---

#[test]
fn the_printed_figures_are_named_as_on_the_controls() {
    let all = ExternalProportions {
        vol_w3: Some(0.6013),
        lw: Some(1.0),
        cw: Some(0.1489),
        pw: Some(0.431),
        hw: Some(0.61),
    };
    assert_eq!(
        format_verification_targets(&all, Some("RBC-445.asc")),
        " Verified against the printed proportions (from \"RBC-445.asc\"): \
         Vol/W\u{b3} 0.6013, L/W 1.0000, C/W 0.1489, P/W 0.4310, H/W 0.6100."
    );
    let some = ExternalProportions {
        vol_w3: Some(0.6013),
        cw: Some(0.1489),
        ..ExternalProportions::default()
    };
    assert_eq!(
        format_verification_targets(&some, None),
        " Verified against the printed proportions: Vol/W\u{b3} 0.6013, C/W 0.1489."
    );
    assert_eq!(
        format_verification_targets(&ExternalProportions::default(), Some("RBC-445.asc")),
        ""
    );
}

#[test]
fn the_caveat_is_said_after_an_edit_only() {
    assert_eq!(edited_since_load_caveat(false), "");
    assert_eq!(
        edited_since_load_caveat(true),
        " Note: this design has been edited since it was loaded -- these targets may no \
         longer describe the design you are holding."
    );
}

// --- per-tier rows ---

fn delta(tier_index: usize, before_mast: f64, after_mast: f64) -> TierMastDelta {
    TierMastDelta {
        tier_index,
        tier_id: TierId(tier_index as u64),
        before_mast,
        after_mast,
    }
}

#[test]
fn row_text_has_one_row_per_delta_with_the_shared_number_formats() {
    let design = flat_with_a_meet_tier();
    let rows = deep_solve_row_texts(&[delta(1, 1.0, 1.25), delta(2, 2.0, 1.9)], &design);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].tier_number, "#2");
    assert_eq!(rows[0].name, crate::tier_label::shown_tier_name(&design, 1));
    assert_eq!(rows[0].before_mast, "1.0000");
    assert_eq!(rows[0].after_mast, "1.2500");
    assert_eq!(rows[0].delta, "+0.2500");
    assert_eq!(rows[1].tier_number, "#3");
    assert_eq!(rows[1].delta, "-0.1000");
}

#[test]
fn row_text_is_empty_for_no_deltas_and_blank_for_a_vanished_tier() {
    let design = flat_with_a_meet_tier();
    assert_eq!(
        deep_solve_row_texts(&[], &design),
        [] as [DeepSolveRowText; 0]
    );
    let rows = deep_solve_row_texts(&[delta(99, 1.0, 1.1)], &design);
    assert_eq!(rows[0].name, "");
    assert_eq!(rows[0].tier_number, "#100");
}

#[test]
fn the_disagreement_suffix_names_tiers_like_the_table() {
    let design = flat_with_a_meet_tier();
    let deltas = [delta(1, 1.0, 1.25), delta(99, 1.0, 0.9)];
    assert_eq!(
        format_tier_mast_deltas(&deltas, &design),
        format!(
            " Disagrees with the last solve on: {} (+0.2500), #100 (-0.1000).",
            crate::tier_label::shown_tier_name(&design, 1)
        )
    );
    assert_eq!(format_tier_mast_deltas(&[], &design), "");
}

#[test]
fn a_positive_delta_is_a_mast_that_grew() {
    assert_eq!(delta(0, 1.0, 1.25).delta(), 0.25);
}

#[test]
fn availability_and_diagnostics_leave_the_schedule_and_masts_unchanged() {
    let design = concave_with_a_meet_tier();
    let before = design.clone();
    assert!(availability(&design, Some(&printed())).0);
    assert!(!availability(&design, None).0);

    let solved_tier = |mast| SolvedTier {
        mast,
        strategy: SolveStrategy::DependencyOrder,
        detail: String::new(),
    };
    let current_masts = [1.0_f64, 2.0, 3.0];
    let verified_masts = [1.000_000_1_f64, 2.25];
    let current = current_masts.map(solved_tier);
    let verified = verified_masts.map(solved_tier);
    let deltas = tier_mast_deltas(&design, &current, &verified);
    let expected = TierMastDelta {
        tier_id: design.tier_id_at(1).expect("the fixture tier has an id"),
        ..delta(1, 2.0, 2.25)
    };
    assert_eq!(deltas, [expected]);
    assert_eq!(
        format_tier_mast_deltas(&deltas, &design),
        format!(
            " Disagrees with the last solve on: {} (+0.2500).",
            crate::tier_label::shown_tier_name(&design, 1)
        )
    );
    let rows = deep_solve_row_texts(&deltas, &design);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, crate::tier_label::shown_tier_name(&design, 1));
    assert_eq!(rows[0].delta, "+0.2500");

    assert_eq!(design, before);
    assert_eq!(
        current.each_ref().map(|tier| tier.mast.to_bits()),
        current_masts.map(f64::to_bits)
    );
    assert_eq!(
        verified.each_ref().map(|tier| tier.mast.to_bits()),
        verified_masts.map(f64::to_bits)
    );
}

// --- Mast movements between a plain solve and Deep Solve ---

fn dummy_solved_tier(mast: f64) -> SolvedTier {
    SolvedTier {
        mast,
        strategy: SolveStrategy::DependencyOrder,
        detail: String::new(),
    }
}

#[test]
fn tier_mast_deltas_reports_only_the_tiers_that_moved() {
    let current = vec![
        dummy_solved_tier(1.0),
        dummy_solved_tier(2.0),
        dummy_solved_tier(3.0),
    ];
    let verified = vec![
        dummy_solved_tier(1.0),
        dummy_solved_tier(2.5),
        dummy_solved_tier(3.0),
    ];
    let deltas = tier_mast_deltas(&Design::concave_fixture(), &current, &verified);
    assert_eq!(deltas.len(), 1);
    assert_eq!(deltas[0].tier_index, 1);
    assert_eq!(deltas[0].before_mast, 2.0);
    assert_eq!(deltas[0].after_mast, 2.5);
    assert!((deltas[0].delta() - 0.5).abs() < 1e-9);
}

#[test]
fn tier_mast_deltas_is_empty_when_every_tier_matches() {
    let masts = vec![dummy_solved_tier(1.0), dummy_solved_tier(2.0)];
    let deltas = tier_mast_deltas(&Design::concave_fixture(), &masts, &masts.clone());
    assert_eq!(
        deltas.len(),
        0,
        "identical solves must report no disagreement"
    );
}

#[test]
fn tier_mast_deltas_stops_at_the_shorter_slice_instead_of_panicking() {
    let current = vec![dummy_solved_tier(1.0), dummy_solved_tier(2.0)];
    let verified = vec![dummy_solved_tier(9.0)];
    let deltas = tier_mast_deltas(&Design::concave_fixture(), &current, &verified);
    assert_eq!(deltas.len(), 1);
    assert_eq!(deltas[0].tier_index, 0);
}
