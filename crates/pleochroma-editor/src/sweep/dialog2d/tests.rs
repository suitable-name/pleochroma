//! Tests for the Angle Sweep dialog's Two Tiers mode: the form, the mode's state, the heat
//! map views, the readout, the sentences and the view contracts the browser shares.

use super::*;
use crate::{
    EditorSession, ResultBasis,
    sweep::{
        Fields, RowMetrics, Sweep2dCell, Sweep2dOutcome, Sweep2dPlan, SweepMetric, SweepRange,
        TiltAverages, apply_sweep_angles, heatmap::CellFigure, plan_sweep_2d, refine_around,
    },
};
use pleochroma::color::metrics::AsetAreaShares;
use pleochroma_cut_core::{ConstraintTier, Design, History, PreformSpec, ScheduleMeta};
use std::time::Duration;

mod status;

fn session() -> EditorSession {
    EditorSession::with_history(round_brilliant(), History::new())
}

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

fn row_figures(brilliance_pct: f32) -> RowMetrics {
    RowMetrics {
        brilliance_pct,
        windowing_pct: 10.0,
        extinction_pct: 5.0,
        fire_index: 1.0,
        scintillation_pct: 20.0,
        yield_pct: None,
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
        tilt: None,
    }
}

fn pair_figures(brilliance_pct: f32, windowing_pct: f32) -> RowMetrics {
    RowMetrics {
        brilliance_pct,
        windowing_pct,
        extinction_pct: 5.0,
        fire_index: 1.0,
        scintillation_pct: 20.0,
        yield_pct: None,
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
        tilt: None,
    }
}

/// A 3 by 2 grid: columns are crown angles 34.0, 34.5, 35.0, rows are pavilion angles
/// -40.0 and -41.0; the design's own pair is column 1, row 1; the pair at column 0,
/// row 0 gives no stone.
fn two_tier_outcome() -> Sweep2dOutcome {
    let plan = Sweep2dPlan {
        tier_a: CROWN_MAIN,
        tier_a_name: "Crown Main".to_owned(),
        current_a_deg: 34.5,
        angles_a: vec![34.0, 34.5, 35.0],
        step_a_deg: 0.5,
        current_col: 1,
        tier_b: PAVILION_MAIN,
        tier_b_name: "Pavilion Main".to_owned(),
        current_b_deg: -41.0,
        angles_b: vec![-40.0, -41.0],
        step_b_deg: 1.0,
        current_row: 1,
    };
    let mut cells = Vec::new();
    for row in 0..2 {
        for col in 0..3 {
            cells.push(Sweep2dCell {
                col,
                row,
                angle_a: plan.angles_a[col],
                angle_b: plan.angles_b[row],
                metrics: (col + row > 0).then(|| row_figures(70.0 + (col + row) as f32)),
                notes: Vec::new(),
                is_current: col == 1 && row == 1,
            });
        }
    }
    Sweep2dOutcome {
        plan,
        requested: 6,
        cancelled: false,
        tilt_average: false,
        cells,
    }
}

/// Two columns (crown 34.5, 35.0) by two rows (pavilion -40.0, -41.0); the design's own
/// pair is column 0, row 1; the pair at column 1, row 0 gives no stone.
fn grid_outcome() -> Sweep2dOutcome {
    let plan = Sweep2dPlan {
        tier_a: 2,
        tier_a_name: "Crown Main".to_owned(),
        current_a_deg: 34.5,
        angles_a: vec![34.5, 35.0],
        step_a_deg: 0.5,
        current_col: 0,
        tier_b: 5,
        tier_b_name: "Pavilion Main".to_owned(),
        current_b_deg: -41.0,
        angles_b: vec![-40.0, -41.0],
        step_b_deg: 1.0,
        current_row: 1,
    };
    let cell = |col: usize, row: usize, metrics: Option<RowMetrics>, notes: &[&str]| Sweep2dCell {
        col,
        row,
        angle_a: plan.angles_a[col],
        angle_b: plan.angles_b[row],
        metrics,
        notes: notes.iter().map(|note| (*note).to_owned()).collect(),
        is_current: col == 0 && row == 1,
    };
    let cells = vec![
        cell(0, 0, Some(pair_figures(70.0, 20.0)), &[]),
        cell(1, 0, None, &["The girdle vanishes"]),
        cell(0, 1, Some(pair_figures(75.0, 10.0)), &[]),
        cell(
            1,
            1,
            Some(pair_figures(80.0, 4.0)),
            &["A facet is very small"],
        ),
    ];
    Sweep2dOutcome {
        plan,
        requested: 4,
        cancelled: false,
        tilt_average: false,
        cells,
    }
}

fn two_tier() -> TwoTierDialog {
    let mut state = TwoTierDialog::new();
    state.outcome = Some(two_tier_outcome());
    state
}

// --- the mode's state and form ----------------------------------------------------------

/// A pair with an unreal angle (infinite, not a number or beyond a vertical facet) is never
/// offered for Use, even though its cell carries figures.
#[test]
fn a_pair_with_an_unreal_angle_cannot_be_used() {
    for angle in [f64::INFINITY, f64::NAN, -1.0e40, 90.0, -95.0] {
        for across in [true, false] {
            let mut state = two_tier();
            if let Some(outcome) = &mut state.outcome {
                let cell = outcome
                    .cells
                    .iter_mut()
                    .find(|cell| cell.col == 2 && cell.row == 0);
                if let Some(cell) = cell {
                    if across {
                        cell.angle_a = angle;
                    } else {
                        cell.angle_b = angle;
                    }
                }
            }
            assert!(state.select(2, 0));
            assert_eq!(state.pick(), None, "{angle} across {across}");
        }
    }
    let mut good = two_tier();
    assert!(good.select(2, 0));
    assert!(good.pick().is_some(), "a real pair is still offered");
}

/// The names behind the shown cells are the plan's, so Use and Refine can compare them with
/// the tiers now at those positions.
#[test]
fn the_cells_remember_the_pair_they_were_swept_for() {
    assert_eq!(
        two_tier().swept_pair_names(),
        Some(("Crown Main", "Pavilion Main"))
    );
    assert_eq!(TwoTierDialog::new().swept_pair_names(), None);
}

#[test]
fn a_tier_starts_with_two_degrees_either_side_as_positive_numbers() {
    assert_eq!(default_fields_2d(34.5), fields("32.5", "36.5", "0.5"));
    assert_eq!(default_fields_2d(-41.0), fields("39", "43", "0.5"));
    assert_eq!(default_fields_2d(1.0).from, "0.5", "kept off flat");
}

#[test]
fn the_down_tier_starts_on_the_other_side_of_the_girdle() {
    let design = round_brilliant();
    let tiers = [1, CROWN_MAIN, 3, PAVILION_MAIN, 6];
    // The crown main (entry 1) pairs with the first tier below the girdle.
    assert_eq!(tiers[default_b_choice(&design, &tiers, 1)], PAVILION_MAIN);
    // A pavilion tier pairs with the first crown-side tier.
    assert_eq!(tiers[default_b_choice(&design, &tiers, 3)], 1);
    // A single tier has nothing to pair with: it names itself, and the form says why not.
    assert_eq!(default_b_choice(&design, &[CROWN_MAIN], 0), 0);
    assert_eq!(default_b_choice(&design, &[], 4), 0);
}

#[test]
fn a_good_form_gives_the_grid_and_a_summary_line() {
    let design = round_brilliant();
    let ready = check_2d(
        &design,
        (CROWN_MAIN, &fields("33.5", "35.5", "0.5")),
        (PAVILION_MAIN, &fields("40", "42", "1")),
        false,
        4,
    );
    let Checked2d::Ready { plan, summary } = ready else {
        panic!("the form is fine");
    };
    assert_eq!((plan.columns(), plan.rows()), (5, 3));
    assert!(
        summary.starts_with("5 \u{d7} 3 = 15 angle pairs \u{b7} "),
        "{summary}"
    );

    let mut single = two_tier_outcome().plan;
    single.angles_a.truncate(1);
    single.angles_b.truncate(1);
    assert_eq!(
        super::state::summary_line(&single, 1.0),
        format!(
            "1 \u{d7} 1 = 1 angle pair \u{b7} {}",
            crate::sweep::format_duration_estimate(1.0)
        )
    );
}

#[test]
fn a_form_that_cannot_run_says_which_tier_and_why() {
    let design = round_brilliant();
    let refusal = |a: usize, fa: Fields, b: usize, fb: Fields| match check_2d(
        &design,
        (a, &fa),
        (b, &fb),
        false,
        4,
    ) {
        Checked2d::Refused(message) => message,
        Checked2d::Ready { .. } => panic!("the form should be refused"),
    };
    let good_a = fields("33.5", "35.5", "0.5");
    let good_b = fields("40", "42", "1");
    assert!(
        refusal(
            CROWN_MAIN,
            fields("abc", "35", "1"),
            PAVILION_MAIN,
            good_b.clone()
        )
        .starts_with("Across tier: From")
    );
    assert!(
        refusal(
            CROWN_MAIN,
            good_a.clone(),
            PAVILION_MAIN,
            fields("40", "x", "1")
        )
        .starts_with("Down tier: To")
    );
    assert!(
        refusal(CROWN_MAIN, good_a.clone(), CROWN_MAIN, good_a.clone()).contains("named twice")
    );
    assert!(refusal(CROWN_MAIN, good_a, 99, good_b).starts_with("Down tier: "));
    // 31 by 31 is over the 900 pairs a two-tier sweep takes.
    assert!(
        refusal(
            CROWN_MAIN,
            fields("30", "45", "0.5"),
            PAVILION_MAIN,
            fields("30", "45", "0.5")
        )
        .contains("at most 900")
    );
}

#[test]
fn a_long_tilt_sweep_asks_once_and_a_short_or_plain_one_does_not() {
    assert!(needs_tilt_confirm(101, true));
    assert!(!needs_tilt_confirm(100, true));
    assert!(!needs_tilt_confirm(900, false));
    assert_eq!(
        tilt_question(200.0),
        "This sweep takes about 3 minutes with Tilt Averages. Run it?"
    );
}

#[test]
fn a_grid_gives_back_its_fields() {
    let fields = axis_fields(&[-40.0, -40.5, -41.0, -41.5], "9");
    assert_eq!((fields.from.as_str(), fields.to.as_str()), ("40", "41.5"));
    assert_eq!(fields.step, "0.5");
    assert_eq!(axis_fields(&[34.5], "0.25").step, "0.25");
}

#[test]
fn the_map_offers_the_fast_figures_and_a_yield_or_tilt_only_with_a_value() {
    let plain = two_tier();
    assert_eq!(plain.figures().len(), 5);
    assert_eq!(plain.metric(), SweepMetric::Brilliance);
    let mut tilted = two_tier();
    if let Some(outcome) = &mut tilted.outcome {
        outcome.tilt_average = true;
        outcome.cells[1].metrics = outcome.cells[1].metrics.map(|mut m| {
            m.yield_pct = Some(30.0);
            m
        });
    }
    assert_eq!(tilted.figures().len(), 9);
    assert!(tilted.set_figure_index(5));
    assert_eq!(tilted.metric(), SweepMetric::Yield);
    assert!(!tilted.set_figure_index(40));
    assert_eq!(TwoTierDialog::new().figures(), Vec::<SweepMetric>::new());
}

#[test]
fn a_figure_the_sweep_lacks_falls_back_to_the_first() {
    let mut state = two_tier();
    state.figure = SweepMetric::TiltWindowing;
    assert_eq!(state.figure_position(), 0);
    assert_eq!(state.metric(), SweepMetric::Brilliance);
}

#[test]
fn the_arrow_keys_start_at_the_current_pair_and_stop_at_the_edge() {
    let mut state = two_tier();
    assert!(state.step_selection(1, 0));
    assert_eq!(
        state.selected,
        Some((2, 1)),
        "one step right of the current pair"
    );
    assert!(!state.step_selection(1, 0), "the edge");
    assert!(state.step_selection(0, -1));
    assert_eq!(state.selected, Some((2, 0)));
    assert!(state.step_selection(-5, 0));
    assert_eq!(state.selected, Some((0, 0)));
    assert!(!state.step_selection(0, -1));
    assert!(!TwoTierDialog::new().step_selection(1, 0));
}

/// The pointer rests on the map after a click. Fails when the readout would go on naming the
/// pointed pair while the keys move the selection, or a key at the edge leaves it there.
#[test]
fn an_arrow_key_takes_the_readout_from_the_pointer() {
    let mut state = two_tier();
    assert!(state.select(2, 1));
    assert!(state.hover_at(Some((2, 1))));
    assert!(
        state.step_selection(1, 0),
        "the edge, with the pointer on the map"
    );
    assert_eq!((state.selected, state.hover), (Some((2, 1)), None));
    assert!(state.hover_at(Some((2, 1))));
    assert!(state.step_selection(-1, 0));
    assert_eq!((state.selected, state.hover), (Some((1, 1)), None));
}

#[test]
fn the_pointer_reports_a_change_only_once() {
    let mut state = two_tier();
    assert!(state.hover_at(Some((1, 0))));
    assert!(!state.hover_at(Some((1, 0))));
    assert!(
        state.hover_at(Some((9, 9))),
        "no such cell: the pointer is off the map"
    );
    assert!(!state.hover_at(None));
    assert_eq!(state.hover, None);
}

#[test]
fn only_a_valid_pair_other_than_the_current_one_can_be_used() {
    let mut state = two_tier();
    assert_eq!(state.pick(), None, "nothing is selected");
    assert!(state.select(0, 0));
    assert_eq!(state.pick(), None, "the pair gives no stone");
    assert!(state.select(1, 1));
    assert_eq!(
        state.pick(),
        None,
        "the current pair is already the design's"
    );
    assert!(state.select(2, 0));
    assert_eq!(
        state.pick(),
        Some(Pick2d {
            col: 2,
            row: 0,
            tier_a: CROWN_MAIN,
            angle_a: 35.0,
            tier_b: PAVILION_MAIN,
            angle_b: -40.0,
        }),
        "the pick keeps the stored signs, which is what the edit takes"
    );
    assert!(!state.select(3, 0), "there is no fourth column");
}

#[test]
fn results_are_usable_again_after_undo_and_redo() {
    let mut session = session();
    let mut state = two_tier();
    state.basis = Some(ResultBasis::of(&session));
    assert!(!state.is_old(&session.current_design_id()));
    session
        .nudge_displayed_angles(&[CROWN_MAIN], 0.5, Duration::ZERO)
        .expect("nudged");
    assert!(state.is_old(&session.current_design_id()));
    session.undo().expect("undo");
    assert!(!state.is_old(&session.current_design_id()));
    apply_sweep_angles(&mut session, (CROWN_MAIN, 35.0), (PAVILION_MAIN, -40.0))
        .expect("applied");
    state.mark_applied(2, 0, ResultBasis::of(&session));
    assert!(!state.is_old(&session.current_design_id()));
    session.undo().expect("undo");
    assert!(state.is_old(&session.current_design_id()));
    session.redo().expect("redo");
    assert!(!state.is_old(&session.current_design_id()));

    assert!(!TwoTierDialog::new().is_old(&session.current_design_id()));
    assert!(!two_tier().is_old(&session.current_design_id()));
    let outcome = state.outcome.as_ref().expect("cells");
    assert_eq!(
        outcome.cells.iter().filter(|cell| cell.is_current).count(),
        1
    );
    assert!(outcome.cell_at(2, 0).is_some_and(|cell| cell.is_current));
    assert_eq!((outcome.plan.current_col, outcome.plan.current_row), (2, 0));
    assert!((outcome.plan.current_b_deg + 40.0).abs() < 1e-12);
}

#[test]
fn clearing_the_results_forgets_the_selection_too() {
    let mut state = two_tier();
    assert!(state.select(2, 1));
    state.hover_at(Some((0, 1)));
    state.clear_results();
    assert!(state.outcome.is_none());
    assert_eq!((state.selected, state.hover), (None, None));
}

// --- the heat map views and texts -------------------------------------------------------

#[test]
fn a_figure_has_a_title_case_name() {
    assert_eq!(figure_label(SweepMetric::Brilliance), "Brilliance");
    assert_eq!(figure_label(SweepMetric::TiltExtinction), "Tilt Extinction");
}

#[test]
fn the_cells_become_blocks_hatches_and_gaps() {
    let mut stopped = grid_outcome();
    stopped.cells.pop();
    stopped.cancelled = true;
    let figures = cell_figures(&stopped, SweepMetric::Brilliance);
    assert_eq!(
        figures,
        vec![
            CellFigure::Value(70.0),
            CellFigure::Invalid,
            CellFigure::Value(75.0),
            CellFigure::Pending,
        ]
    );
    // A valid cell without a yield has no value for it.
    assert_eq!(
        cell_figures(&stopped, SweepMetric::Yield)[0],
        CellFigure::Pending
    );
}

#[test]
fn the_legend_names_the_dark_and_the_bright_end_in_the_figures_units() {
    assert_eq!(
        legend_texts(SweepMetric::Brilliance, Some((70.0, 80.0))),
        ("70.0 %".to_owned(), "80.0 %".to_owned())
    );
    // Lower is better: the bright end is the low value.
    assert_eq!(
        legend_texts(SweepMetric::Windowing, Some((4.0, 20.0))),
        ("20.0 %".to_owned(), "4.0 %".to_owned())
    );
    assert_eq!(
        legend_texts(SweepMetric::Fire, Some((1.0, 2.0))),
        ("1.0 %".to_owned(), "2.0 %".to_owned())
    );
    assert_eq!(
        legend_texts(SweepMetric::Fire, None),
        (String::new(), String::new())
    );
}

#[test]
fn the_view_marks_the_best_pair_of_the_figure() {
    let outcome = grid_outcome();
    let brilliance = heat_view(&outcome, SweepMetric::Brilliance, true);
    assert_eq!(brilliance.best, Some((1, 1)));
    let windowing = heat_view(&outcome, SweepMetric::Windowing, false);
    assert_eq!(windowing.best, Some((1, 1)), "lowest windowing");
    assert!(brilliance.heat.width > 0 && brilliance.heat.width == brilliance.heat.height);
    assert!(brilliance.legend_note.contains("outline"));
    assert!(!windowing.legend_note.contains("outline"));
}

#[test]
fn an_axis_names_the_tier_and_its_range_as_magnitudes() {
    assert_eq!(
        axis_label("Pavilion Main", &[-40.0, -41.0, -42.5]),
        "Pavilion Main, 40.00\u{b0} to 42.50\u{b0}"
    );
    assert_eq!(axis_label("Crown Main", &[]), "Crown Main");
}

#[test]
fn the_title_and_status_lines_count_the_pairs() {
    let mut outcome = grid_outcome();
    assert_eq!(
        result_title(&outcome),
        "Crown Main and Pavilion Main: 4 angle pairs, 3 valid"
    );
    assert_eq!(finished_status(&outcome), "Done: 4 angle pairs, 3 valid.");
    assert_eq!(running_status(1, 4), "1 of 4 angle pairs done");
    outcome.cancelled = true;
    outcome.cells.truncate(2);
    assert_eq!(
        finished_status(&outcome),
        "Stopped: 2 of 4 angle pairs done."
    );
    assert!(result_title(&outcome).ends_with("(stopped, 4 were planned)"));
}

#[test]
fn the_readout_gives_the_change_against_the_design_s_own_pair() {
    let mut outcome = grid_outcome();
    let at_or_inside = readout(&outcome, Some((1, 1)), false);
    assert_eq!(at_or_inside.items[0], ("Bril. 80.0 % (+5.0)".to_owned(), 0));
    assert!(
        at_or_inside
            .items
            .contains(&("Wind. 4.0 % (\u{2212}6.0)".to_owned(), 0))
    );

    outcome.cells[0].metrics = Some(pair_figures(68.0, 20.0));
    outcome.cells[3].metrics = Some(pair_figures(82.0, 3.0));
    let better = readout(&outcome, Some((1, 1)), false);
    assert_eq!(
        better.head,
        "Selected: Crown Main 35.00\u{b0}, Pavilion Main 41.00\u{b0}"
    );
    let brilliance = &better.items[0];
    assert_eq!(brilliance.0, "Bril. 82.0 % (+7.0)");
    assert_eq!(brilliance.1, 1, "seven points more is better");
    let windowing = better
        .items
        .iter()
        .find(|(text, _)| text.starts_with("Wind."))
        .expect("a windowing item");
    assert_eq!(windowing.0, "Wind. 3.0 % (\u{2212}7.0)");
    assert_eq!(windowing.1, 1, "less windowing is better");
    assert_eq!(better.notes, "A facet is very small");
    let worse = readout(&outcome, Some((0, 0)), true);
    assert!(worse.head.starts_with("Crown Main 34.50"), "{}", worse.head);
    assert_eq!(worse.items[0], ("Bril. 68.0 % (\u{2212}7.0)".to_owned(), 2));
}

#[test]
fn the_readout_of_the_own_pair_and_of_an_invalid_pair() {
    let outcome = grid_outcome();
    let own = readout(&outcome, Some((0, 1)), true);
    assert!(
        own.head.ends_with("(the design's own pair)"),
        "{}",
        own.head
    );
    assert!(own.items.iter().all(|(_, tone)| *tone == 0));
    let invalid = readout(&outcome, Some((1, 0)), false);
    assert_eq!(invalid.items.len(), 0);
    assert_eq!(
        invalid.notes,
        "This pair gives no stone: The girdle vanishes."
    );
    let none = readout(&outcome, None, false);
    assert_eq!(none.head, READOUT_HINT_2D);
    assert!(none.items.is_empty() && none.notes.is_empty());
}

#[test]
fn the_cells_are_centered_as_fractions_of_the_image() {
    assert_eq!(center_of(Some((0, 0)), 4, 2), (0.125, 0.25));
    assert_eq!(center_of(Some((3, 1)), 4, 2), (0.875, 0.75));
    assert_eq!(center_of(Some((4, 0)), 4, 2), (NOT_SHOWN, NOT_SHOWN));
    assert_eq!(center_of(None, 4, 2), (NOT_SHOWN, NOT_SHOWN));
}

#[test]
fn the_csv_is_offered_under_the_tiers_names() {
    let name = csv_file_name_2d("Fancy", "Crown Main", "Pavilion Main");
    assert!(
        std::path::Path::new(&name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("csv"))
    );
    assert!(
        name.contains("Crown Main") && name.contains("Pavilion Main"),
        "{name}"
    );
}

// --- the sentences and the shared refine factor -----------------------------------------

/// The toast "Use These Angles" shows names both tiers and their angles as magnitudes, without
/// the signs the design stores them with.
#[test]
fn the_pair_used_text_names_both_tiers_as_magnitudes() {
    let text = pair_used_text("Crown Main", 34.5, "Pavilion Main", -41.0);
    assert_eq!(
        text,
        "Crown Main is now 34.50\u{b0} and Pavilion Main is now 41.00\u{b0}. Undo (Ctrl+Z) puts \
         them back."
    );
    assert!(
        text.contains("34.50\u{b0}") && text.contains("41.00\u{b0}"),
        "{text}"
    );
    assert!(
        !text.contains("-41"),
        "the stored sign is not shown: {text}"
    );
}

/// The sentences the Two Tiers mode shows to its cutter, and the save toasts with their
/// path.
#[test]
fn the_two_tier_sentences_read_as_plain_words() {
    assert_eq!(
        SWEEP_STOPPED_UNEXPECTEDLY,
        "The sweep stopped unexpectedly."
    );
    assert_eq!(STOPPING, "Stopping...");
    assert_eq!(NO_CHANGE, "No change.");
    assert_eq!(
        READOUT_HINT_2D,
        "Move the pointer over the map, or click a pair."
    );
    assert_eq!(csv_saved_text("sweep.csv"), "Saved the sweep to sweep.csv.");
}

/// Changes the figures of the cell at `index`; a cell without a stone stays one.
fn change_cell(outcome: &mut Sweep2dOutcome, index: usize, change: impl FnOnce(&mut RowMetrics)) {
    if let Some(metrics) = &mut outcome.cells[index].metrics {
        change(metrics);
    }
}

/// The room for the readout is counted from the figures any pair of the sweep has.
#[test]
fn the_readout_has_room_for_every_figure_of_the_sweep() {
    let check = |outcome: &Sweep2dOutcome, expected: usize| {
        let figures = readout_figures(outcome);
        assert_eq!(figures, expected);
        for cell in &outcome.cells {
            let items = readout(outcome, Some((cell.col, cell.row)), true).items;
            assert!(items.len() <= figures, "{items:?}");
        }
    };
    let mut outcome = grid_outcome();
    check(&outcome, 6);
    change_cell(&mut outcome, 0, |m| m.yield_pct = Some(30.0));
    check(&outcome, 7);
    change_cell(&mut outcome, 2, |m| {
        m.tilt = Some(TiltAverages {
            brilliance_pct: 70.0,
            windowing_pct: 12.0,
            extinction_pct: 8.0,
        });
    });
    check(&outcome, 10);
    change_cell(&mut outcome, 3, |m| {
        m.aset = Some(AsetAreaShares {
            red_pct: 44.0,
            green_pct: 19.0,
            blue_pct: 16.0,
            leak_pct: 9.0,
            lost_pct: 12.0,
            contrast: 27.5,
        });
    });
    check(&outcome, 11);

    let mut stoneless = grid_outcome();
    for cell in &mut stoneless.cells {
        cell.metrics = None;
    }
    check(&stoneless, 0);
    let mut empty = grid_outcome();
    empty.cells.clear();
    check(&empty, 0);
}

/// "Refine Around This" makes the grid's step finer by the shared factor on both axes.
#[test]
fn the_refine_grid_is_finer_by_the_shared_factor() {
    let design = round_brilliant();
    let range = |from_deg: f64, to_deg: f64, step_deg: f64| SweepRange {
        from_deg,
        to_deg,
        step_deg,
    };
    let plan = plan_sweep_2d(
        &design,
        CROWN_MAIN,
        &range(33.5, 35.5, 0.5),
        PAVILION_MAIN,
        &range(40.0, 42.0, 1.0),
    )
    .expect("a 5 by 3 grid");
    let cell = (plan.current_col, plan.current_row);
    let refined = refine_around(&plan, &design, cell, REFINE_TIMES_FINER).expect("a finer grid");
    assert_eq!(plan.step_a_deg, 0.5);
    assert_eq!(plan.step_b_deg, 1.0);
    assert_eq!(refined.step_a_deg, 0.25, "the across step");
    assert_eq!(refined.step_b_deg, 0.5, "the down step");
}
