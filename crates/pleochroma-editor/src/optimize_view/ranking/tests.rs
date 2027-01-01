//! Tests of the ranked candidate list, the run status and the pattern rows.

use super::*;
use crate::{
    EditorSession,
    optimize_view::{
        look_badge::attach_look_badges,
        test_support::{change, components, sample_result},
    },
};
use pleochroma_cut_core::LookReport;

fn tone(l_star: f32, chroma: f32) -> FaceUpTone {
    FaceUpTone {
        l_star,
        chroma,
        srgb: [10, 20, 30],
        ..FaceUpTone::NONE
    }
}

/// `sample_result` with tones: the start at L* 50 / C* 20; the best is lighter and
/// weaker, the second darker and stronger.
fn toned_result(goal: Option<ToneGoal>) -> OptimizeResult {
    let mut result = sample_result();
    result.tone_before = Some(tone(50.0, 20.0));
    result.tone_goal = goal;
    result.candidates[0].tone = Some(tone(62.3, 15.0));
    result.candidates[1].tone = Some(tone(40.0, 30.0));
    result
}

/// `sample_result`'s outcome and figures with two candidates certified against the
/// returned design: the fixture stretches four free tiers and moves their relation
/// follower, so applying either candidate changes all five tiers.
fn certified_result() -> (Design, OptimizeResult) {
    let (original, _, candidate) = crate::optimize_view::certified_candidate(true, 1.03);
    let mut result = sample_result();
    result.candidates = vec![candidate.clone(), candidate];
    (original, result)
}

/// `sample_result` with its outcome replaced by a certified candidate's outcome (source,
/// score identity and geometry facts) and that candidate as the only one: a result that
/// carries provenance.
fn provenanced_result() -> (Design, OptimizeResult) {
    let (original, _, candidate) = crate::optimize_view::certified_candidate(true, 1.03);
    let mut result = sample_result();
    result.outcome = candidate_outcome(&result.outcome, &candidate);
    result.candidates = vec![candidate];
    (original, result)
}

#[test]
fn each_ending_of_a_run_has_its_own_message() {
    for has_candidates in [false, true] {
        for best_gains in [false, true] {
            assert_eq!(
                run_ending(true, has_candidates, best_gains),
                RunEnding::Stopped
            );
        }
    }
    assert_eq!(run_ending(false, false, false), RunEnding::Nothing);
    assert_eq!(run_ending(false, false, true), RunEnding::Nothing);
    assert_eq!(run_ending(false, true, false), RunEnding::NoGain);
    assert_eq!(run_ending(false, true, true), RunEnding::Found);

    let summary = "Found 2 candidates.";
    let warned = "The best candidate scores no better than the starting stone, so applying it \
                  is not recommended. Found 2 candidates.";
    for (ending, status, message) in [
        (
            RunEnding::Found,
            summary,
            "Optimize finished. Found 2 candidates.",
        ),
        (RunEnding::NoGain, warned, warned),
        (RunEnding::Nothing, summary, summary),
        (RunEnding::Stopped, summary, summary),
    ] {
        let shown = run_status(ending, summary);
        assert_eq!(shown, status, "{ending:?}");
        assert_eq!(run_message(ending, &shown), message, "{ending:?}");
    }
}

#[test]
fn the_applied_texts_count_and_name_the_candidate() {
    assert_eq!(
        applied_status(Some((2, 5)), 3),
        "Applied: candidate 2 of 5, 3 tiers changed."
    );
    assert_eq!(applied_status(None, 1), "Applied: 1 tier changed.");
    assert_eq!(
        applied_status(Some((1, 1)), 1),
        "Applied: candidate 1 of 1, 1 tier changed."
    );
    assert_eq!(applied_message(1), "Applied 1 tier change from Optimize.");
    assert_eq!(applied_message(3), "Applied 3 tier changes from Optimize.");
}

#[test]
fn the_starting_stone_has_a_row_of_its_own() {
    let line = baseline_line(&sample_result());
    assert_eq!(line.rank, "Start");
    assert_eq!(line.tone, "-", "no tone measured shows a dash");
    assert_eq!(line.tone_srgb, None);
    assert_eq!(line.score, "80.00", "the loss 20 reads 100 - 20");
    assert_eq!(line.windowing, "12.5%");
    assert_eq!(line.brilliance, "60.0%");
    assert_eq!(line.extinction, "8.0%");
    assert_eq!(line.yield_loss, "30.0%");
    assert_eq!(line.changed, "-");
    assert_eq!(line.score_direction, 0);
    assert_eq!(line.windowing_direction, 0);
}

#[test]
fn a_candidate_row_shows_rank_figures_and_the_number_of_changed_tiers() {
    let (original, _, mut best) = crate::optimize_view::certified_candidate(true, 1.03);
    let mut second = best.clone();
    best.after = components(9.3, 11.0, 65.0);
    best.score = 15.0;
    best.yield_loss_pct = 25.0;
    second.after = components(12.5, 8.0, 60.0);
    second.score = 19.0;
    second.yield_loss_pct = 28.0;
    let mut result = sample_result();
    result.candidates = vec![best, second];
    let lines = candidate_lines(&result, &original);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].rank, "1");
    assert_eq!(lines[0].score, "85.00", "the loss 15 reads 100 - 15");
    assert_eq!(lines[0].windowing, "9.3%");
    assert_eq!(lines[0].brilliance, "65.0%");
    assert_eq!(lines[0].extinction, "11.0%");
    assert_eq!(lines[0].yield_loss, "25.0%");
    assert_eq!(
        lines[0].changed, "5",
        "four angle changes and their relation follower"
    );
    assert_eq!(lines[1].rank, "2");
    assert_eq!(lines[1].changed, "5");
}

#[test]
fn each_cell_says_whether_it_beats_the_starting_stone() {
    let design = EditorSession::fresh().design;
    let lines = candidate_lines(&sample_result(), &design);
    let best = &lines[0];
    assert_eq!(
        best.score_direction, 1,
        "a higher displayed score (a lower loss) is better"
    );
    assert_eq!(best.windowing_direction, 1, "less windowing is better");
    assert_eq!(best.brilliance_direction, 1, "more brilliance is better");
    assert_eq!(best.extinction_direction, -1, "more extinction is worse");
    assert_eq!(best.yield_direction, 1, "less yield loss is better");

    let second = &lines[1];
    assert_eq!(
        second.windowing_direction, 0,
        "the same figure is unchanged"
    );
    assert_eq!(second.brilliance_direction, 0);
    assert_eq!(second.extinction_direction, 0);
    assert_eq!(second.yield_direction, 1);
}

#[test]
fn a_cell_that_reads_the_same_is_not_coloured() {
    let mut result = sample_result();
    result.outcome.before.windowing_pct = 12.31;
    result.candidates[0].after.windowing_pct = 12.34;
    let design = EditorSession::fresh().design;
    let start = baseline_line(&result);
    let lines = candidate_lines(&result, &design);
    assert_eq!(start.windowing, "12.3%");
    assert_eq!(lines[0].windowing, "12.3%");
    assert_eq!(
        lines[0].windowing_direction, 0,
        "both cells read 12.3%, so neither is better or worse"
    );
}

#[test]
fn the_tone_cell_shows_lightness_and_the_swatch() {
    let result = toned_result(None);
    let start = baseline_line(&result);
    assert_eq!(start.tone, "L* 50.0");
    assert_eq!(start.tone_srgb, Some([10, 20, 30]));
    let lines = candidate_lines(&result, &EditorSession::fresh().design);
    assert_eq!(lines[0].tone, "L* 62.3");
    assert_eq!(lines[0].tone_srgb, Some([10, 20, 30]));
    assert_eq!(
        lines[0].tone_direction, 0,
        "an unweighted tone is not judged"
    );
    assert_eq!(lines[1].tone_direction, 0);
}

#[test]
fn the_tone_direction_follows_the_goal() {
    let lighter = candidate_lines(
        &toned_result(Some(ToneGoal::Lighter)),
        &EditorSession::fresh().design,
    );
    assert_eq!(lighter[0].tone_direction, 1, "L* rose");
    assert_eq!(lighter[1].tone_direction, -1, "L* fell");
    let deeper = candidate_lines(
        &toned_result(Some(ToneGoal::Deeper)),
        &EditorSession::fresh().design,
    );
    assert_eq!(deeper[0].tone_direction, -1, "chroma fell");
    assert_eq!(deeper[1].tone_direction, 1, "chroma rose");
}

#[test]
fn a_run_without_candidates_has_no_rows() {
    let mut result = sample_result();
    result.candidates.clear();
    assert_eq!(
        candidate_lines(&result, &EditorSession::fresh().design),
        Vec::<CandidateLine>::new()
    );
}

#[test]
fn selecting_a_candidate_gives_the_outcome_with_its_changes_and_figures() {
    let result = sample_result();
    let outcome = candidate_outcome(&result.outcome, &result.candidates[1]);
    assert_eq!(outcome.changes, result.candidates[1].changes);
    assert_eq!(outcome.after, result.candidates[1].after);
    assert_eq!(outcome.after_score, 19.0);
    assert_eq!(outcome.after_yield_loss_pct, 28.0);
    // Everything that describes the start and the run stays.
    assert_eq!(outcome.before, result.outcome.before);
    assert_eq!(outcome.before_score, 20.0);
    assert_eq!(outcome.evaluations, 42);
}

#[test]
fn the_best_candidate_is_the_plain_outcome() {
    let result = sample_result();
    assert_eq!(
        candidate_outcome(&result.outcome, &result.candidates[0]),
        result.outcome
    );
}

#[test]
fn a_candidate_outcome_takes_the_candidates_provenance_and_changes() {
    let (_, _, mut base) = crate::optimize_view::test_support::certified_outcome();
    assert!(base.provenance.is_some(), "the fixture carries provenance");
    base.cancelled = true;
    base.evaluations = 77;
    let (_, _, mut chosen) = crate::optimize_view::certified_candidate(true, 1.03);
    chosen.provenance = None;
    chosen.changes = vec![change(3, -40.0, -41.5)];
    let outcome = candidate_outcome(&base, &chosen);
    assert_eq!(
        outcome.provenance, None,
        "the candidate's absent provenance wins"
    );
    assert_eq!(outcome.changes, chosen.changes);
    assert_eq!(outcome.before, base.before);
    assert_eq!(outcome.before_score, base.before_score);
    assert_eq!(outcome.evaluations, 77);
    assert!(outcome.cancelled);
}

#[test]
fn the_status_counts_candidates_and_the_tiers_the_best_changes() {
    let (design, result) = certified_result();
    let text = optimize_run_status(&result, &design, Some(12.34));
    assert_eq!(
        text,
        "Found 2 candidates in 42 evaluations, 12.3 s. The best changes 5 tiers."
    );
    assert!(!optimize_run_status(&result, &design, None).contains(" s."));
}

#[test]
fn the_changed_cell_and_the_status_count_the_followers() {
    let (original, result) = certified_result();
    let lines = candidate_lines(&result, &original);
    assert_eq!(
        lines[0].changed, "5",
        "four angle changes and their relation follower"
    );
    let status = optimize_run_status(&result, &original, None);
    assert!(status.contains("The best changes 5 tiers"), "{status}");
}

#[test]
fn a_candidate_that_no_longer_fits_shows_a_dash_and_says_so() {
    let (original, result) = certified_result();
    let mut moved = original;
    moved.tiers[0].name = "Edited since search".to_string();
    let lines = candidate_lines(&result, &moved);
    assert_eq!(lines[0].changed, "-");
    let status = optimize_run_status(&result, &moved, None);
    assert!(
        status.contains("The best candidate no longer fits this design."),
        "{status}"
    );
}

#[test]
fn a_run_with_several_starts_says_how_many_and_where_the_best_came_from() {
    let (design, mut result) = certified_result();
    result.starts_run = 8;
    result.best_start = 3;
    assert_eq!(
        optimize_run_status(&result, &design, Some(12.34)),
        "Found 2 candidates in 42 evaluations across 8 starts (the best came from \
         start 4), 12.3 s. The best changes 5 tiers."
    );
    result.candidates.clear();
    result.outcome.changes.clear();
    let text = optimize_run_status(&result, &design, None);
    assert!(
        text.starts_with("No better arrangement found in 42 evaluations across 8 starts."),
        "{text}"
    );
}

#[test]
fn a_run_that_found_nothing_better_says_so_plainly() {
    let mut result = sample_result();
    result.candidates.clear();
    result.outcome.changes.clear();
    let text = optimize_run_status(&result, &EditorSession::fresh().design, None);
    assert!(
        text.starts_with("No better arrangement found in 42 evaluations."),
        "{text}"
    );
    assert!(text.contains("nothing was changed"), "{text}");
}

#[test]
fn a_run_with_no_free_tier_says_nothing_could_move() {
    let mut result = sample_result();
    result.candidates.clear();
    result.outcome.changes.clear();
    result.outcome.evaluations = 0;
    let text = optimize_run_status(&result, &EditorSession::fresh().design, None);
    assert!(
        text.starts_with("Nothing could be changed with these settings"),
        "{text}"
    );
    assert!(text.contains("Only Selected Tiers"), "{text}");
}

#[test]
fn the_status_notes_cancellation_and_the_polish_stage() {
    let (design, mut result) = certified_result();
    result.outcome.cancelled = true;
    result.outcome.polish_evaluations = 9;
    result.outcome.polish_improvement = 0.25;
    let text = optimize_run_status(&result, &design, None);
    assert_eq!(
        text,
        "Optimize was stopped after 42 evaluations. It kept 2 candidates; the best changes 5 tiers."
    );
    let details = optimize_run_details(&result);
    assert!(
        details
            .iter()
            .any(|line| line == "The polish stage added 0.25 points in 9 evaluations."),
        "{details:?}"
    );
}

#[test]
fn a_run_stopped_before_its_first_evaluation_says_so() {
    let mut result = sample_result();
    result.candidates.clear();
    result.outcome.changes.clear();
    result.outcome.evaluations = 0;
    result.outcome.cancelled = true;
    assert_eq!(
        optimize_run_status(&result, &EditorSession::fresh().design, None),
        "Optimize was stopped before its first evaluation; nothing was changed."
    );
}

#[test]
fn the_status_is_one_sentence_and_the_geometry_goes_to_the_details() {
    let (design, result) = provenanced_result();
    let status = optimize_run_status(&result, &design, Some(12.34));
    assert_eq!(
        status,
        "Found 1 candidate in 42 evaluations, 12.3 s. The best changes 5 tiers."
    );
    for word in ["projection", "quick optics", "(s)"] {
        assert!(!status.contains(word), "{word} in {status}");
    }
    let details = optimize_run_details(&result);
    assert!(
        details.iter().any(|line| {
            line == "Largest meet gap 0.0000 mm." || line == "Largest meet gap 0.0000 design units."
        }),
        "{details:?}"
    );
    assert!(
        details.iter().any(|line| {
            line.ends_with(" original meets kept.") || line == "1 original meet kept."
        }),
        "{details:?}"
    );
    assert!(
        details.iter().all(|line| !line.contains("e-")),
        "fixed-point figures only: {details:?}"
    );
}

#[test]
fn counters_lost_in_transit_are_not_reported() {
    let (_, mut result) = provenanced_result();
    result
        .outcome
        .provenance
        .as_mut()
        .expect("the fixture carries provenance")
        .diagnostics = pleochroma_cut_core::meet_preservation::SearchDiagnostics::default();
    let details = optimize_run_details(&result);
    assert!(
        details
            .iter()
            .all(|line| !line.contains("refused before rating")),
        "{details:?}"
    );
    assert!(!details.is_empty(), "the geometry facts are still reported");
}

#[test]
fn the_details_name_the_refused_and_rated_trial_stones() {
    let (_, mut result) = provenanced_result();
    {
        let diagnostics = &mut result
            .outcome
            .provenance
            .as_mut()
            .expect("the fixture carries provenance")
            .diagnostics;
        diagnostics.rejected = 17;
        diagnostics.phase_calls[4] = 640;
    }
    let details = optimize_run_details(&result);
    assert!(
        details
            .iter()
            .any(|line| line == "17 trial stones refused before rating; 640 rated."),
        "{details:?}"
    );
    {
        let diagnostics = &mut result
            .outcome
            .provenance
            .as_mut()
            .expect("the fixture carries provenance")
            .diagnostics;
        diagnostics.rejected = 1;
        diagnostics.phase_calls[4] = 1;
    }
    let details = optimize_run_details(&result);
    assert!(
        details
            .iter()
            .any(|line| line == "1 trial stone refused before rating; 1 rated."),
        "{details:?}"
    );
}

#[test]
fn a_keep_look_run_that_found_nothing_says_how_to_reshape() {
    let design = EditorSession::fresh().design;
    let mut result = sample_result();
    result.keep_look = true;
    result.candidates.clear();
    result.outcome.changes.clear();
    assert_eq!(
        optimize_run_status(&result, &design, Some(2.0)),
        "No better design keeps this look in 42 evaluations, 2.0 s. Turn off Keep the \
         Design's Look to let Optimize reshape it. No meets were relaxed."
    );
    result.outcome.evaluations = 0;
    let text = optimize_run_status(&result, &design, None);
    assert!(
        text.starts_with("Nothing could be changed with these settings"),
        "{text}"
    );
}

#[test]
fn a_keep_look_run_that_found_candidates_says_the_look_is_kept() {
    let (design, mut result) = certified_result();
    result.keep_look = true;
    assert_eq!(
        optimize_run_status(&result, &design, Some(12.34)),
        "Found 2 candidates in 42 evaluations, 12.3 s. The best changes 5 tiers and keeps \
         the design's look."
    );
}

fn figures(observer: f32, static_pct: f32, evenness: f32) -> PatternFigures {
    let mut figures = PatternFigures::default();
    figures.center.observer_pct = observer;
    figures.center.static_pct = static_pct;
    figures.center.zone_evenness = evenness;
    figures
}

#[test]
fn without_figures_there_are_no_pattern_rows() {
    assert_eq!(
        pattern_result_rows(None, Some((41.0, 37.0))),
        [] as [OptimizeResultLine; 0]
    );
}

#[test]
fn the_pattern_rows_compare_before_and_after_with_a_verdict() {
    let before = figures(27.0, 11.0, 0.42);
    let after = figures(58.0, 42.0, 0.40);
    let rows = pattern_result_rows(Some((&before, &after)), Some((41.0, 10.0)));
    let labels: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Contrast",
            "Viewer's reflection (center)",
            "Static area (center)",
            "Light mix (center)"
        ]
    );
    assert_eq!(rows[0].before, "41");
    assert_eq!(rows[0].after, "10 (-31, worse)");
    assert_eq!(rows[0].direction, -1);
    assert_eq!(rows[1].after, "58 (+31, worse)");
    assert_eq!(rows[1].direction, -1);
    assert_eq!(rows[2].after, "42 (+31, worse)");
    assert_eq!(rows[3].before, "42");
    assert_eq!(rows[3].after, "40 (-2, same)");
    assert_eq!(rows[3].direction, 0);
}

#[test]
fn a_fall_in_the_reflection_and_the_static_area_reads_better() {
    let before = figures(47.0, 37.0, 0.25);
    let after = figures(10.0, 5.0, 0.60);
    let rows = pattern_result_rows(Some((&before, &after)), None);
    assert_eq!(rows.len(), 3, "no Contrast row without a Contrast");
    assert!(rows.iter().all(|row| row.direction == 1), "{rows:?}");
    assert_eq!(rows[2].after, "60 (+35, better)");
}

#[test]
fn optimize_compares_the_rounded_endpoints_in_both_directions() {
    let unchanged = figures(20.0, 9.0, 0.5);
    // Round each endpoint first. Both the first and second raw changes exceed 29.1.
    for (before, after, rising, rising_direction, falling, falling_direction) in [
        (10.6, 40.4, "40 (+29, same)", 0, "11 (-29, same)", 0),
        (10.51, 40.6, "41 (+30, same)", 0, "11 (-30, same)", 0),
        (10.4, 40.6, "41 (+31, better)", 1, "10 (-31, worse)", -1),
    ] {
        let pair = Some((&unchanged, &unchanged));
        let rise = pattern_result_rows(pair, Some((before, after)));
        assert_eq!(
            (rise[0].after.as_str(), rise[0].direction),
            (rising, rising_direction)
        );
        let fall = pattern_result_rows(pair, Some((after, before)));
        assert_eq!(
            (fall[0].after.as_str(), fall[0].direction),
            (falling, falling_direction)
        );
    }
}

#[test]
fn a_figure_that_is_not_a_number_leaves_its_row_out() {
    let before = figures(27.0, 11.0, 0.42);
    let after = figures(31.0, f32::NAN, 0.40);
    let rows = pattern_result_rows(Some((&before, &after)), Some((f32::NAN, 37.0)));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].label, "Viewer's reflection (center)");
    assert_eq!(rows[1].label, "Light mix (center)");
}

#[test]
fn a_run_without_candidates_offers_paths() {
    let mut result = sample_result();
    result.candidates.clear();
    result.outcome.changes.clear();
    assert_eq!(
        explore_paths_offer(&result).as_deref(),
        Some("Optimize found no better angles.")
    );
}

#[test]
fn a_small_gain_from_small_angle_changes_says_it_changed_little() {
    let mut result = sample_result();
    result.candidates.truncate(1);
    // Loss 20 to 19.8: a gain of 0.2 points from a 0.05 degree move.
    result.candidates[0].score = 19.8;
    result.candidates[0].changes = vec![change(3, -40.0, -40.05)];
    assert_eq!(
        explore_paths_offer(&result).as_deref(),
        Some(
            "Optimize changed little: the best candidate moves no tier by more than 0.1° \
             and gains 0.20 points."
        )
    );
}

#[test]
fn a_real_gain_from_small_angle_changes_offers_nothing() {
    let mut result = sample_result();
    result.candidates.truncate(1);
    result.candidates[0].changes = vec![change(3, -40.0, -40.5)];
    result.candidates[0].score = 15.0;
    assert_eq!(explore_paths_offer(&result), None);
}

#[test]
fn a_run_with_a_small_gain_offers_paths_and_a_real_gain_does_not() {
    let mut result = sample_result();
    // Loss 20 to 19.8: a gain of 0.2 points, with angle changes over a degree.
    result.candidates[0].score = 19.8;
    result.candidates[0].changes = vec![change(3, -40.0, -43.0)];
    let text = explore_paths_offer(&result).expect("a small gain is offered");
    assert!(
        text.starts_with("Optimize found only a small gain"),
        "{text}"
    );
    // Loss 20 to 15: five points.
    result.candidates[0].score = 15.0;
    assert_eq!(explore_paths_offer(&result), None);
}

#[test]
fn a_cancelled_run_offers_nothing() {
    let mut result = sample_result();
    result.candidates.clear();
    result.outcome.cancelled = true;
    assert_eq!(explore_paths_offer(&result), None);
}

#[test]
fn the_candidate_rows_carry_no_badge_until_it_is_attached() {
    assert!(
        candidate_lines(&sample_result(), &EditorSession::fresh().design)
            .iter()
            .all(|line| line.look.is_none())
    );
}

#[test]
fn attaching_badges_leaves_none_without_a_report() {
    let result = sample_result();
    let design = EditorSession::fresh().design;
    let mut lines = candidate_lines(&result, &design);
    attach_look_badges(&mut lines, &result, &design);
    assert!(lines.iter().all(|line| line.look.is_none()));
}

#[test]
fn attaching_badges_fills_the_rows_that_have_a_report() {
    let mut result = sample_result();
    result.candidates[1].look = Some(LookReport {
        kept: true,
        largest_share_change: None,
        order_swaps: Vec::new(),
        shape_limit: None,
    });
    let design = EditorSession::fresh().design;
    let mut lines = candidate_lines(&result, &design);
    attach_look_badges(&mut lines, &result, &design);
    assert_eq!(lines[0].look, None);
    let badge = lines[1].look.as_ref().expect("the second row has a badge");
    assert!(badge.kept);
    assert_eq!(badge.label, "Look kept");
}
