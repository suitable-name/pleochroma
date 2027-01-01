//! Tests for the Angle Sweep dialog's rules: the form, the dialog state, the table and chart
//! views, the sentences and the view contracts the browser shares.

use super::*;
use crate::{
    EditorSession, ResultBasis,
    sweep::{
        RowMetrics, SweepMetric, SweepOutcome, SweepRow, TiltAverages,
        apply_sweep_angle, chart_path,
    },
};
use pleochroma_cut_core::{ConstraintTier, Design, History, PreformSpec, ScheduleMeta};

mod follow;
mod steps;

// --- the form --------------------------------------------------------------------------

const CROWN_MAIN: usize = 2;
const PAVILION_MAIN: usize = 5;

fn round_brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.ensure_tier_ids();
    design
}

fn fields(from: &str, to: &str, step: &str) -> Fields {
    Fields {
        from: from.to_owned(),
        to: to.to_owned(),
        step: step.to_owned(),
    }
}

fn session() -> EditorSession {
    EditorSession::with_history(round_brilliant(), History::new())
}

/// Refine restores the combos from the result's tier ids, not from whatever the combos show
/// now.
#[test]
fn the_combo_position_of_a_result_tier_is_found_by_tier_id() {
    let tiers = [1, CROWN_MAIN, 3, PAVILION_MAIN, 6];
    assert_eq!(combo_index_of(&tiers, PAVILION_MAIN), Some(3));
    assert_eq!(combo_index_of(&tiers, CROWN_MAIN), Some(1));
    assert_eq!(
        combo_index_of(&tiers, 4),
        None,
        "a tier that is not offered"
    );
    // The seam of Refine: the combos go back to the pair of the results (here the second
    // axis' tier first), and a vanished tier refuses.
    assert_eq!(
        refine_combos(&tiers, CROWN_MAIN, PAVILION_MAIN),
        Some((1, 3))
    );
    assert_eq!(refine_combos(&tiers, CROWN_MAIN, 4), None);
    assert_eq!(refine_combos(&tiers, 4, CROWN_MAIN), None);
}

#[test]
fn the_combo_lists_the_sweepable_tiers_with_their_row_numbers_and_angles() {
    let choices = tier_choices(&round_brilliant());
    let tiers: Vec<usize> = choices.iter().map(|choice| choice.tier).collect();
    assert_eq!(tiers, vec![1, CROWN_MAIN, 3, PAVILION_MAIN, 6]);
    let crown = choices
        .iter()
        .find(|choice| choice.tier == CROWN_MAIN)
        .expect("the crown main");
    assert_eq!(crown.label, "3. Crown Main (34.50\u{b0})");
    let pavilion = choices
        .iter()
        .find(|choice| choice.tier == PAVILION_MAIN)
        .expect("the pavilion main");
    assert_eq!(
        pavilion.label, "6. Pavilion Main (41.00\u{b0})",
        "the stored -41 reads as 41"
    );
}

#[test]
fn the_dialog_opens_on_the_selected_tier_when_it_can_be_swept() {
    let choices = tier_choices(&round_brilliant());
    assert_eq!(
        choices[default_choice(&choices, Some(PAVILION_MAIN))].tier,
        PAVILION_MAIN
    );
    // The table cannot be swept; so does no selection at all: the first entry.
    assert_eq!(default_choice(&choices, Some(0)), 0);
    assert_eq!(default_choice(&choices, None), 0);
    assert_eq!(default_choice(&[], Some(3)), 0);
}

#[test]
fn a_tier_starts_with_five_degrees_either_side_as_positive_numbers() {
    assert_eq!(
        default_fields(34.5),
        fields("29.5", "39.5", "0.5"),
        "a crown tier"
    );
    assert_eq!(
        default_fields(-41.0),
        fields("36", "46", "0.5"),
        "a pavilion tier stored at -41 starts with positive numbers"
    );
}

#[test]
fn a_relation_is_named_in_the_hint_under_the_form() {
    let design = round_brilliant();
    assert_eq!(left_out_notice(&design), "");
    let mut session =
        crate::EditorSession::with_history(design, pleochroma_cut_core::History::new());
    session
        .set_tier_relation(3, "[Crown Main] + 6.5")
        .expect("a relation");
    let notice = left_out_notice(&session.design);
    assert_eq!(
        notice,
        "Not listed, because their angles follow a relation: Upper Girdle."
    );
}

#[test]
fn opening_starts_on_the_selected_tier_with_its_range_and_a_ready_form() {
    let design = round_brilliant();
    let opening = open(&design, Some(PAVILION_MAIN), false, 4).expect("tiers to sweep");
    assert_eq!(opening.choices[opening.chosen].tier, PAVILION_MAIN);
    assert_eq!(opening.fields, fields("36", "46", "0.5"));
    assert_eq!(opening.notice, "");
    assert!(matches!(opening.checked, Checked::Ready { .. }));

    let (fields_for_crown, checked) =
        retier(&design, CROWN_MAIN, false, 4).expect("the crown main");
    assert_eq!(fields_for_crown, fields("29.5", "39.5", "0.5"));
    assert!(matches!(checked, Checked::Ready { .. }));
    assert!(retier(&design, 99, false, 4).is_none());
}

#[test]
fn a_design_with_nothing_to_sweep_does_not_open() {
    let mut design = round_brilliant();
    design.tiers.clear();
    assert!(open(&design, None, false, 4).is_none());
}

#[test]
fn a_good_form_gives_the_plan_and_a_summary_line() {
    let design = round_brilliant();
    let Checked::Ready { plan, summary } =
        check(&design, PAVILION_MAIN, &fields("39", "43", "1"), false, 4)
    else {
        panic!("the form is fine");
    };
    // The tier is stored at -41, so its angles carry the pavilion side; the summary
    // is read by a person and shows positive numbers, flattest first.
    assert_eq!(plan.angles, vec![-39.0, -40.0, -41.0, -42.0, -43.0]);
    assert!(
        summary.starts_with("5 angles from 39.00 to 43.00 degrees."),
        "{summary}"
    );
    assert!(summary.contains("This takes"), "{summary}");
}

#[test]
fn a_signed_entry_and_an_unsigned_entry_make_the_same_sweep() {
    let design = round_brilliant();
    let ready = |from: &str, to: &str| match check(
        &design,
        PAVILION_MAIN,
        &fields(from, to, "1"),
        false,
        4,
    ) {
        Checked::Ready { plan, summary } => (plan, summary),
        Checked::Refused(message) => panic!("the form should run: {message}"),
    };
    assert_eq!(ready("39", "43"), ready("-39", "-43"));
    assert_eq!(ready("39", "43"), ready("43", "39"));
    // The same numbers are fine for a crown tier: the side comes from the tier.
    assert!(matches!(
        check(&design, CROWN_MAIN, &fields("-33", "-36", "0.5"), false, 4),
        Checked::Ready { .. }
    ));
}

#[test]
fn a_form_that_cannot_run_says_why_in_words() {
    let design = round_brilliant();
    let refusal = |tier: usize, from: &str, to: &str, step: &str| match check(
        &design,
        tier,
        &fields(from, to, step),
        false,
        4,
    ) {
        Checked::Refused(message) => message,
        Checked::Ready { .. } => panic!("the form should be refused"),
    };
    assert!(refusal(PAVILION_MAIN, "abc", "-39", "1").starts_with("From"));
    assert_eq!(
        refusal(PAVILION_MAIN, "-43", "-39", "0"),
        "The step must be more than 0."
    );
    assert!(refusal(PAVILION_MAIN, "-43", "-39", "0.01").contains("at most 200"));
    assert_eq!(
        refusal(PAVILION_MAIN, "-43", "-39", "0.001"),
        "The step must be at least 0.01 degrees."
    );
    assert!(refusal(CROWN_MAIN, "95", "39", "1").contains("outside what a sweep takes"));
    assert!(refusal(99, "-43", "-39", "1").contains("not in the design"));
}

// --- the dialog state and the views ------------------------------------------------------

fn figures(
    brilliance_pct: f32,
    windowing_pct: f32,
    yield_pct: Option<f64>,
    tilt: bool,
) -> RowMetrics {
    RowMetrics {
        brilliance_pct,
        windowing_pct,
        extinction_pct: 5.0,
        fire_index: 1.0,
        scintillation_pct: 20.0,
        yield_pct,
        warning_count: 0,
        has_girdle: true,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        aset: None,
        tilt: tilt.then_some(TiltAverages {
            brilliance_pct: 70.0,
            windowing_pct: 12.0,
            extinction_pct: 8.0,
        }),
    }
}

fn row(angle_deg: f64, is_current: bool, metrics: Option<RowMetrics>) -> SweepRow {
    SweepRow {
        angle_deg,
        is_current,
        metrics,
        notes: Vec::new(),
    }
}

fn outcome_of(rows: Vec<SweepRow>, cancelled: bool) -> SweepOutcome {
    SweepOutcome {
        tier: 5,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: -41.0,
        requested: 4,
        cancelled,
        tilt_average: false,
        rows,
    }
}

/// A pavilion sweep, flattest first like the engine's: 40, 41 (the current one) and 42
/// degrees, stored negative.
fn three_rows() -> Vec<SweepRow> {
    vec![
        row(-40.0, false, None),
        row(-41.0, true, Some(figures(80.0, 10.0, Some(30.0), false))),
        row(-42.0, false, Some(figures(78.0, 12.0, Some(30.0), false))),
    ]
}

fn dialog_with(rows: Vec<SweepRow>, tilt_average: bool) -> SweepDialog {
    let mut dialog = SweepDialog::new();
    dialog.outcome = Some(SweepOutcome {
        tier: 5,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: -41.0,
        requested: rows.len(),
        cancelled: false,
        tilt_average,
        rows,
    });
    dialog
}

/// A pavilion sweep as the engine returns it: the flattest angle first (40, 41, 42
/// degrees), every angle stored negative.
fn sample() -> SweepOutcome {
    let mut invalid = row(-40.0, false, None);
    invalid.notes.push("The facets do not close.".to_owned());
    outcome_of(
        vec![
            invalid,
            row(-41.0, true, Some(figures(80.0, 10.0, Some(30.0), false))),
            row(-42.0, false, Some(figures(78.0, 12.0, Some(30.0), false))),
        ],
        false,
    )
}

fn dialog_of(outcome: SweepOutcome) -> SweepDialog {
    let mut dialog = SweepDialog::new();
    dialog.outcome = Some(outcome);
    dialog
}

#[test]
fn the_chart_starts_with_the_three_main_lines() {
    let dialog = dialog_with(three_rows(), false);
    assert_eq!(
        dialog.lines(),
        vec![
            SweepMetric::Brilliance,
            SweepMetric::Windowing,
            SweepMetric::Extinction
        ]
    );
    assert_eq!(
        SweepDialog::default().shown,
        DEFAULT_SHOWN.to_vec(),
        "a fresh dialog shows the three main lines"
    );
}

#[test]
fn a_line_is_toggled_on_and_off_and_needs_a_column() {
    let mut dialog = dialog_with(three_rows(), false);
    dialog.toggle(SweepMetric::Fire);
    assert!(dialog.lines().contains(&SweepMetric::Fire));
    dialog.toggle(SweepMetric::Fire);
    assert!(!dialog.lines().contains(&SweepMetric::Fire));
    // A tilt line is asked for but the sweep has no tilt column, so nothing is drawn.
    dialog.toggle(SweepMetric::TiltBrilliance);
    assert!(!dialog.lines().contains(&SweepMetric::TiltBrilliance));
}

#[test]
fn tilt_columns_only_come_with_a_tilt_sweep_and_yield_only_with_a_value() {
    let plain = dialog_with(three_rows(), false).columns();
    assert_eq!(plain.len(), 6);
    assert!(!plain.contains(&SweepMetric::TiltBrilliance));
    let tilted = dialog_with(three_rows(), true).columns();
    assert_eq!(tilted.len(), 9);

    let mut no_volume = row(-41.0, true, Some(figures(80.0, 10.0, Some(30.0), false)));
    if let Some(metrics) = &mut no_volume.metrics {
        metrics.yield_pct = None;
    }
    let columns = dialog_with(vec![no_volume], false).columns();
    assert!(!columns.contains(&SweepMetric::Yield));
    assert_eq!(SweepDialog::new().columns(), Vec::<SweepMetric>::new());
}

#[test]
fn contrast_has_a_column_only_when_a_row_measured_it() {
    let plain = dialog_with(three_rows(), false).columns();
    assert!(!plain.contains(&SweepMetric::Contrast));
    let mut rows = three_rows();
    if let Some(metrics) = &mut rows[1].metrics {
        metrics.aset = Some(pleochroma::color::metrics::AsetAreaShares {
            red_pct: 44.0,
            green_pct: 19.0,
            blue_pct: 16.0,
            leak_pct: 9.0,
            lost_pct: 12.0,
            contrast: 27.5,
        });
    }
    let measured = dialog_with(rows, false).columns();
    assert_eq!(measured.last(), Some(&SweepMetric::Contrast));
    assert_eq!(measured.len(), plain.len() + 1);
}

/// A record whose angle is not a real angle (infinite, not a number or beyond a vertical
/// facet) is never offered for Use, even when it carries figures.
#[test]
fn a_record_with_an_unreal_angle_cannot_be_used() {
    for angle in [f64::INFINITY, f64::NAN, -1.0e40, -90.0, 95.0] {
        let valid = Some(figures(80.0, 10.0, Some(30.0), false));
        let mut dialog = dialog_with(vec![row(angle, false, valid)], false);
        assert!(dialog.select(0));
        assert_eq!(dialog.pick(), None, "{angle}");
    }
}

/// Use edits only the tier the rows were swept for: the dialog names that tier.
#[test]
fn use_edits_only_the_tier_the_rows_were_swept_for() {
    let dialog = dialog_with(three_rows(), false);
    assert_eq!(dialog.swept_tier_name(), Some("Pavilion Main"));
    assert_eq!(SweepDialog::new().swept_tier_name(), None, "no rows");
}

#[test]
fn only_a_valid_row_other_than_the_current_one_can_be_used() {
    let mut dialog = dialog_with(three_rows(), false);
    assert_eq!(dialog.pick(), None, "nothing is selected");
    assert!(dialog.select(1));
    assert_eq!(
        dialog.pick(),
        None,
        "the current angle is already the design's"
    );
    assert!(dialog.select(0));
    assert_eq!(dialog.pick(), None, "the angle gives no stone");
    assert!(dialog.select(2));
    assert_eq!(
        dialog.pick(),
        Some(Pick {
            row: 2,
            tier: 5,
            angle_deg: -42.0
        }),
        "the pick keeps the stored sign, which is what the edit takes"
    );
    assert!(!dialog.select(3), "there is no fourth row");
    assert_eq!(dialog.selected, Some(2));
}

#[test]
fn each_mode_keeps_its_status_line_when_its_results_are_cleared() {
    let mut dialog = SweepDialog::new();
    assert_eq!(dialog.status, "");
    dialog.status = "Done: 3 angles, 2 valid.".to_owned();
    dialog.clear_results();
    assert_eq!(dialog.status, "Done: 3 angles, 2 valid.");
}

#[test]
fn a_row_that_cannot_be_used_says_why() {
    const CURRENT: &str = "The design already has this angle. Select another one.";
    const NO_STONE: &str = "This angle gives no stone. Select another one.";
    let check = |dialog: &SweepDialog, expected: &str| {
        assert_eq!(use_refusal(dialog), expected);
        assert_eq!(
            use_refusal(dialog).is_empty(),
            dialog.pick().is_some(),
            "{expected}"
        );
    };
    check(&SweepDialog::new(), "Run a sweep first.");
    let mut dialog = dialog_with(three_rows(), false);
    check(&dialog, "Select an angle first, in the table or on the chart.");
    assert!(dialog.select(1));
    check(&dialog, CURRENT);
    assert!(dialog.select(0));
    check(&dialog, NO_STONE);
    assert!(dialog.select(2));
    check(&dialog, "");
    dialog.mark_applied(2, ResultBasis::of(&session()));
    check(&dialog, CURRENT);

    let mut vertical = three_rows();
    vertical[2].angle_deg = 90.0;
    let mut dialog = dialog_with(vertical, false);
    assert!(dialog.select(2));
    check(&dialog, NO_STONE);

    let mut dialog = dialog_with(vec![row(-40.0, true, None)], false);
    assert!(dialog.select(0));
    check(&dialog, CURRENT);
}

#[test]
fn the_pointer_finds_the_nearest_row_and_reports_a_change_only_once() {
    let mut dialog = dialog_with(three_rows(), false);
    assert!(dialog.hover_at(Some(0.0)));
    assert_eq!(dialog.hover, Some(0));
    assert!(!dialog.hover_at(Some(0.05)), "still the first row");
    assert!(dialog.hover_at(Some(1.0)));
    assert_eq!(dialog.hover, Some(2));
    assert!(dialog.hover_at(None), "the pointer left the plot");
    assert_eq!(dialog.hover, None);
    assert!(!dialog.hover_at(None));
}

/// Once a point is applied, the same point offers no "Use"; the presenter reads this state
/// through `push_pointer` after every `push_results`.
#[test]
fn the_applied_point_is_no_longer_offered_for_use() {
    let mut dialog = dialog_with(three_rows(), false);
    assert!(dialog.select(2));
    assert!(dialog.pick().is_some(), "an other angle can be used");
    dialog.mark_applied(2, ResultBasis::of(&session()));
    assert_eq!(dialog.pick(), None, "the current angle is not offered");
}

#[test]
fn clearing_the_results_forgets_the_selection_too() {
    let mut dialog = dialog_with(three_rows(), false);
    assert!(dialog.select(0));
    dialog.hover_at(Some(0.5));
    dialog.clear_results();
    assert_eq!(dialog.rows(), Vec::<SweepRow>::new().as_slice());
    assert_eq!((dialog.selected, dialog.hover), (None, None));
}

#[test]
fn a_row_says_whether_it_is_the_current_angle_or_not_valid() {
    let outcome = sample();
    let labels: Vec<&str> = outcome.rows.iter().map(status_label).collect();
    assert_eq!(labels, vec!["Not valid", "Current", ""]);
    let mut broken_current = row(-41.0, true, None);
    broken_current.notes.clear();
    assert_eq!(status_label(&broken_current), "Current (not valid)");
}

#[test]
fn the_table_has_a_cell_per_column_and_marks_the_best_ones() {
    let outcome = sample();
    let columns = columns_of(&outcome);
    let rows = table_views(&outcome, &columns);
    assert_eq!(rows.len(), 3);
    // The angles are stored negative and read as positive numbers.
    let angles: Vec<&str> = rows.iter().map(|row| row.angle.as_str()).collect();
    assert_eq!(angles, vec!["40.00", "41.00", "42.00"]);
    assert_eq!(rows[1].cells.len(), columns.len());
    // Brilliance is the first column: 80 beats 78; windowing 10 beats 12.
    let cell = |row: usize, column: usize| &rows[row].cells[column];
    assert_eq!(cell(1, 0).text.as_str(), "80.00");
    assert!(cell(1, 0).best && !cell(2, 0).best);
    assert!(cell(1, 1).best && !cell(2, 1).best);
    // An invalid row has dashes and no mark.
    assert_eq!(cell(0, 0).text.as_str(), "-");
    assert!(!cell(0, 0).best);
    assert_eq!(rows[0].notes, "The facets do not close.");
    assert!(!rows[0].is_valid && rows[1].is_current);
}

#[test]
fn the_columns_tell_the_pills_which_lines_are_drawn() {
    let outcome = sample();
    let columns = columns_of(&outcome);
    let items = column_views(&columns, &[SweepMetric::Brilliance, SweepMetric::Fire]);
    assert_eq!(items[0].title, "Brilliance %");
    assert!(items[0].shown && !items[1].shown);
    let fire = items.iter().find(|item| item.series == 3).expect("fire");
    assert!(fire.shown);
}

#[test]
fn a_line_is_drawn_per_shown_figure_and_a_figure_without_values_is_not() {
    let outcome = sample();
    let paths = path_views(
        &outcome.rows,
        &[SweepMetric::Brilliance, SweepMetric::TiltBrilliance],
        DEFAULT_PLOT_PX,
    );
    assert_eq!(paths.len(), 1, "the sweep has no tilt figures");
    assert_eq!(paths[0].series, 0);
    assert!(paths[0].commands.starts_with("M "));
    let legend = legend_views(&outcome.rows, &[SweepMetric::Brilliance]);
    assert_eq!(legend[0].text, "Brilliance 78.00 to 80.00 %");
}

fn count_of(text: &str, command: &str) -> usize {
    text.split_whitespace()
        .filter(|token| *token == command)
        .count()
}

#[test]
fn a_dashed_line_has_one_segment_per_dash_of_its_pixel_length() {
    // 100 px long on a 100 by 100 px plot; 8 px dashes with 4 px gaps start every 12 px
    // (0, 12, ... 96), the last one cut short by the end of the line.
    let dashed = dash_path("M 0 0 L 100 0", (100.0, 100.0), 8.0, 4.0);
    assert_eq!(count_of(&dashed, "M"), 9);
    assert!(dashed.starts_with("M 0.00 0.00 L 8.00 0.00 M 12.00 0.00"));
    assert!(dashed.ends_with("M 96.00 0.00 L 100.00 0.00"), "{dashed}");
    // The length is in pixels: on a plot twice as wide the same line has twice the dashes.
    let wide = dash_path("M 0 0 L 100 0", (200.0, 100.0), 8.0, 4.0);
    assert_eq!(count_of(&wide, "M"), 17);
}

#[test]
fn the_dash_pattern_carries_across_data_points() {
    // The point at 50 px falls inside the dash from 48 to 56: it continues round the
    // point instead of starting afresh.
    let dashed = dash_path("M 0 0 L 50 0 L 100 0", (100.0, 100.0), 8.0, 4.0);
    assert_eq!(count_of(&dashed, "M"), 9);
    assert!(
        dashed.contains("M 48.00 0.00 L 50.00 0.00 L 56.00 0.00"),
        "{dashed}"
    );
    // A corner of a bent line keeps the phase too: 30 px along each leg of a right angle.
    let bent = dash_path("M 0 0 L 30 0 L 30 30", (100.0, 100.0), 8.0, 4.0);
    assert!(
        bent.contains("M 24.00 0.00 L 30.00 0.00 L 30.00 2.00"),
        "{bent}"
    );
    // A new `M` starts a new pattern.
    let two = dash_path("M 0 0 L 10 0 M 0 50 L 10 50", (100.0, 100.0), 8.0, 4.0);
    assert!(two.contains("M 0.00 50.00 L 8.00 50.00"), "{two}");
}

#[test]
fn a_vertical_line_is_cut_by_the_plot_height() {
    // 170 px tall on a 900 px wide plot: dashes of 6 px start every 10 px (17 of them).
    let dashed = dash_path("M 50 0 L 50 100", (900.0, 170.0), DASH_PX, GAP_PX);
    assert_eq!(count_of(&dashed, "M"), 17);
    assert!(dashed.starts_with("M 50.00 0.00 L 50.00 3.53"), "{dashed}");
}

#[test]
fn an_empty_or_one_point_line_draws_no_dashes() {
    assert_eq!(dash_path("", (100.0, 100.0), 8.0, 4.0), "");
    assert_eq!(dash_path("M 5 5", (100.0, 100.0), 8.0, 4.0), "");
    // A size that is not known leaves the path as it is.
    assert_eq!(
        dash_path("M 0 0 L 9 9", (0.0, 100.0), 8.0, 4.0),
        "M 0 0 L 9 9"
    );
}

#[test]
fn only_contrast_is_dashed() {
    let outcome = sample();
    assert!(is_dashed(SweepMetric::Contrast));
    assert_eq!(SweepMetric::Contrast.index(), 9);
    let dashed: Vec<SweepMetric> = SweepMetric::ALL
        .into_iter()
        .filter(|&metric| is_dashed(metric))
        .collect();
    assert_eq!(dashed, [SweepMetric::Contrast]);
    let solid = chart_path(&outcome.rows, SweepMetric::Brilliance);
    let items = path_views(&outcome.rows, &[SweepMetric::Brilliance], DEFAULT_PLOT_PX);
    assert_eq!(items[0].commands, solid);
}

#[test]
fn the_axis_runs_over_the_swept_angles() {
    let outcome = sample();
    // Flattest on the left, magnitudes: the stored -40 and -42 read 40 and 42.
    assert_eq!(
        axis_labels(&outcome.rows),
        ("40.00\u{b0}".to_owned(), "42.00\u{b0}".to_owned())
    );
    assert_eq!(axis_labels(&[]), (String::new(), String::new()));
}

#[test]
fn the_title_and_status_count_the_angles_and_say_when_it_was_stopped() {
    let outcome = sample();
    assert_eq!(result_title(&outcome), "Pavilion Main: 3 angles, 2 valid");
    assert_eq!(finished_status(&outcome), "Done: 3 angles, 2 valid.");
    let stopped = outcome_of(
        vec![row(
            -41.0,
            true,
            Some(figures(80.0, 10.0, Some(30.0), false)),
        )],
        true,
    );
    assert_eq!(
        result_title(&stopped),
        "Pavilion Main: 1 angle, 1 valid (stopped, 4 were planned)"
    );
    assert_eq!(finished_status(&stopped), "Stopped: 1 of 4 angles done.");
    let hopeless = outcome_of(vec![row(-41.0, true, None)], false);
    assert!(finished_status(&hopeless).contains("none gives a stone"));
    assert_eq!(running_status(3, 21), "3 of 21 angles done");
}

#[test]
fn the_readout_follows_the_pointer_then_the_selection_then_hints() {
    let mut dialog = dialog_of(sample());
    assert_eq!(readout(&dialog), READOUT_HINT);
    dialog.select(2);
    let selected = readout(&dialog);
    assert!(
        selected.starts_with("Selected: 42.00\u{b0}: Brilliance 78.00 %"),
        "{selected}"
    );
    dialog.hover_at(Some(0.0));
    let hovered = readout(&dialog);
    assert!(hovered.starts_with("40.00\u{b0}: not valid"), "{hovered}");
    assert!(hovered.contains("The facets do not close."), "{hovered}");
    assert_eq!(readout(&SweepDialog::new()), READOUT_HINT);
}

#[test]
fn use_this_angle_names_the_angle_once_one_is_picked() {
    let mut dialog = dialog_of(sample());
    assert_eq!(use_label(&dialog), "Use This Angle");
    dialog.select(2);
    assert_eq!(use_label(&dialog), "Use 42.00\u{b0}");
    dialog.select(1);
    assert_eq!(
        use_label(&dialog),
        "Use This Angle",
        "the current angle needs no use"
    );
}

#[test]
fn the_csv_is_offered_under_a_safe_name() {
    assert_eq!(
        csv_file_name("Round: Test", "Pavilion Main"),
        "Round_ Test Pavilion Main angle sweep.csv"
    );
    assert_eq!(csv_file_name("", "Crown"), "Crown angle sweep.csv");
}

#[test]
fn the_chart_position_of_a_row_is_none_when_it_is_not_shown() {
    let outcome = sample();
    assert_eq!(chart_x(&outcome.rows, None), None);
    assert_eq!(chart_x(&outcome.rows, Some(9)), None);
    // The rows sit at 40, 41 and 42 degrees: 2, 50 and 98 percent of the plot width.
    assert_eq!(chart_x(&outcome.rows, Some(0)), Some(2.0));
    assert_eq!(chart_x(&outcome.rows, Some(1)), Some(50.0));
    assert_eq!(chart_x(&outcome.rows, Some(2)), Some(98.0));
}

// --- the browser's view contracts ---------------------------------------------------------

#[test]
fn a_used_row_becomes_current_and_the_button_names_the_next_pick() {
    let rows = vec![
        row(-40.0, false, Some(figures(79.0, 12.0, Some(30.0), false))),
        row(-41.0, true, Some(figures(80.0, 10.0, Some(30.0), false))),
        row(-42.0, false, Some(figures(81.0, 9.0, Some(30.0), false))),
    ];
    let mut dialog = dialog_with(rows, false);
    assert!(dialog.select(2));
    assert_eq!(use_label(&dialog), "Use 42.00\u{b0}");
    let basis = ResultBasis::of(&session());
    dialog.mark_applied(2, basis.clone());
    assert!(dialog.rows()[2].is_current);
    assert_eq!(dialog.pick(), None);
    assert_eq!(use_label(&dialog), "Use This Angle");
    assert_eq!(dialog.basis, Some(basis));
}

#[test]
fn the_table_views_mark_the_best_cell_of_each_column() {
    let outcome = outcome_of(
        vec![
            row(-40.0, false, Some(figures(40.0, 20.0, Some(30.0), false))),
            row(-41.0, true, Some(figures(45.0, 10.0, Some(30.0), false))),
        ],
        false,
    );
    let columns = columns_of(&outcome);
    let views = table_views(&outcome, &columns);
    assert_eq!(views.len(), 2);
    assert!(!views[0].cells[0].best, "brilliance 40 is not the best");
    assert!(views[1].cells[0].best, "brilliance 45 is the best");
}

#[test]
fn the_csv_name_uses_the_editor_file_name_rule() {
    assert_eq!(
        csv_file_name("A/B", "Pavilion Main"),
        "A_B Pavilion Main angle sweep.csv"
    );
}

#[test]
fn the_used_angle_text_names_the_magnitude() {
    assert_eq!(
        angle_used_text("Pavilion Main", -41.0),
        "Pavilion Main is now 41.00\u{b0}. Undo (Ctrl+Z) puts it back."
    );
}
