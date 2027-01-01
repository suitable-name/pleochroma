//! The open dialog's callbacks: the mode pills, the line pills, the readout's room and the
//! keys of the chart and the table.

use super::{CROWN_MAIN, PAVILION_MAIN, angle_of, fields, metrics, sweep_on};
use crate::{
    SweepModel,
    gui::editor::{
        callbacks::test_window::TestWindow,
        state::EditorState,
        sweep::{
            Controller,
            harness::{publish_sweep, publish_sweep_2d},
        },
    },
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::sweep::{
    Sweep2dCell, Sweep2dOutcome, SweepOutcome, SweepRange, SweepRow, default_fields_2d,
    plan_sweep_2d,
};
use slint::{ComponentHandle, Model};
use std::rc::Rc;

/// The window with the dialog open, and its controller.
fn open_sweep() -> (TestWindow, Rc<Controller>) {
    let (window, controller) = sweep_on();
    window.ui.global::<SweepModel>().invoke_open_dialog();
    (window, controller)
}

/// Rows at -40, -41 (the design's own), -42 and -43 (without a stone).
fn four_rows(state: &EditorState) -> SweepOutcome {
    let row = |angle_deg: f64, is_current: bool, brilliance: Option<f32>| SweepRow {
        angle_deg,
        is_current,
        metrics: brilliance.map(metrics),
        notes: Vec::new(),
    };
    SweepOutcome {
        tier: PAVILION_MAIN,
        tier_name: pleochroma_editor::retarget::plan::tier_display_name(
            &state.design,
            PAVILION_MAIN,
        ),
        current_deg: -41.0,
        requested: 4,
        cancelled: false,
        tilt_average: false,
        rows: vec![
            row(-40.0, false, Some(70.0)),
            row(-41.0, true, Some(50.0)),
            row(-42.0, false, Some(50.0)),
            row(-43.0, false, None),
        ],
    }
}

/// A 5 by 3 grid around the design's own pair, the pair at column 4, row 2 without a stone.
fn pairs(state: &EditorState) -> Sweep2dOutcome {
    let range = |angle: f64, step_deg: f64| SweepRange {
        from_deg: angle.abs() - 1.0,
        to_deg: angle.abs() + 1.0,
        step_deg,
    };
    let angle = |tier: usize| state.design.tiers[tier].angle_deg;
    let plan = plan_sweep_2d(
        &state.design,
        CROWN_MAIN,
        &range(angle(CROWN_MAIN), 0.5),
        PAVILION_MAIN,
        &range(angle(PAVILION_MAIN), 1.0),
    )
    .expect("a grid");
    let mut cells = Vec::new();
    for (row, &angle_b) in plan.angles_b.iter().enumerate() {
        for (col, &angle_a) in plan.angles_a.iter().enumerate() {
            cells.push(Sweep2dCell {
                col,
                row,
                angle_a,
                angle_b,
                metrics: ((col, row) != (4, 2)).then(|| metrics(50.0)),
                notes: Vec::new(),
                is_current: (col, row) == (plan.current_col, plan.current_row),
            });
        }
    }
    Sweep2dOutcome {
        requested: cells.len(),
        cancelled: false,
        tilt_average: false,
        plan,
        cells,
    }
}

#[test]
fn a_click_on_the_chosen_mode_changes_nothing() {
    on_ui_thread(|| {
        let (window, controller) = open_sweep();
        let model = window.ui.global::<SweepModel>();
        model.set_from_text("12".into());
        model.invoke_mode_changed();
        assert_eq!(model.get_from_text().as_str(), "12");

        model.set_mode(1);
        model.invoke_mode_changed();
        let across = controller
            .dialog
            .borrow()
            .tier_at(model.get_tier_index())
            .expect("an across tier");
        let starting = default_fields_2d(angle_of(&window, across)).from;
        assert_eq!(model.get_from_text().as_str(), starting);
        model.set_from_b_text("33".into());
        model.invoke_mode_changed();
        assert_eq!(model.get_from_b_text().as_str(), "33");

        model.set_mode(0);
        model.invoke_mode_changed();
        model.set_mode(1);
        model.invoke_mode_changed();
        assert_eq!(model.get_from_b_text().as_str(), "33");
        assert_eq!(fields(&window.ui)[0], starting);
    });
}

#[test]
fn switching_a_line_writes_into_the_models_that_are_there() {
    on_ui_thread(|| {
        let (window, _controller) = open_sweep();
        let model = window.ui.global::<SweepModel>();
        let outcome = four_rows(&window.state.borrow());
        assert!(publish_sweep(outcome));
        let columns = model.get_columns();
        let paths = model.get_paths();
        let legend = model.get_legend();
        let same = || {
            model.get_columns() == columns
                && model.get_paths() == paths
                && model.get_legend() == legend
        };
        let first_shown = || columns.row_data(0).expect("a column").shown;

        model.invoke_toggle_series(0);
        assert!(same());
        assert!(!first_shown());
        assert_eq!(legend.row_count(), 2);
        model.invoke_toggle_series(0);
        assert!(same());
        assert!(first_shown());
        assert_eq!(legend.row_count(), 3);
        model.invoke_toggle_series(-1);
        model.invoke_toggle_series(99);
        assert!(same());
        assert!(first_shown());
        assert_eq!(legend.row_count(), 3);
    });
}

#[test]
fn the_dialog_is_told_how_many_figures_a_pair_can_show() {
    on_ui_thread(|| {
        let (window, _controller) = open_sweep();
        let model = window.ui.global::<SweepModel>();
        model.set_mode(1);
        model.invoke_mode_changed();
        assert_eq!(model.get_readout_figures(), 0);
        let outcome = pairs(&window.state.borrow());
        let own = (outcome.plan.current_col, outcome.plan.current_row);
        assert!(publish_sweep_2d(outcome));
        assert_eq!(model.get_readout_figures(), 6);
        let hover = |col: usize, row: usize| {
            let cell = |at: usize| f32::from(u8::try_from(at).expect("a small grid"));
            let x = (cell(col) + 0.5) / 5.0;
            let y = (cell(row) + 0.5) / 3.0;
            model.invoke_heat_pointer(x, y, 0);
        };
        hover(own.0, own.1);
        assert_eq!(model.get_readout_figures(), 6);
        hover(4, 2);
        assert_eq!(model.get_readout_figures(), 6);
        model.invoke_close_dialog();
        assert_eq!(model.get_readout_figures(), 0);
    });
}

#[test]
fn a_step_on_the_desktop_moves_band_table_and_sentence_together() {
    on_ui_thread(|| {
        let (window, _controller) = open_sweep();
        let model = window.ui.global::<SweepModel>();
        model.invoke_step_row(1);
        assert_eq!(model.get_selected_row(), -1);

        let outcome = four_rows(&window.state.borrow());
        assert!(publish_sweep(outcome));
        model.invoke_select_row(1);
        model.invoke_chart_hover(0.34);
        model.invoke_step_row(1);
        assert_eq!(model.get_selected_row(), 2);
        assert_eq!(model.get_hover_row(), -1);
        assert!((model.get_hover_x() + 1.0).abs() < f32::EPSILON);
        let readout = model.get_readout_text();
        assert!(readout.starts_with("Selected: 42.00\u{b0}"), "{readout}");
        assert_eq!(model.get_use_label().as_str(), "Use 42.00\u{b0}");

        model.invoke_step_row(9);
        assert_eq!(model.get_selected_row(), 2);
        assert_eq!(model.get_readout_text(), readout);
        model.invoke_step_row(3);
        assert_eq!(model.get_selected_row(), 3);
    });
}
