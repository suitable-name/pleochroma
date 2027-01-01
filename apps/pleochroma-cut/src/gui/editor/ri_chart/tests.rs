use super::{view::tests::range as made_up_range, *};
use crate::gui::{model_sync::watch::watch, window_local};
use pleochroma_cut_test_support::app_source::source;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::ri_range::test_ranges;
use slint::Model as _;
use std::collections::BTreeSet;

/// A traced range with a low bound.
fn traced() -> Arc<RiRange> {
    Arc::new(test_ranges::range(1.5, Some(1.6), None))
}

#[test]
fn the_setup_needs_only_the_window() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        setup(&ui);
        let chart = ui.global::<RiChartModel>();

        chart.invoke_open_chart();
        assert_eq!(
            ui.get_toast_message().as_str(),
            "Open a design to see its RI chart."
        );
        assert!(!chart.get_open());

        ui.global::<EditorModel>().set_has_design(true);
        ui.global::<ViewportModel>().set_shows_editor_design(true);
        chart.invoke_open_chart();
        assert!(chart.get_open());
        assert!(!chart.get_computing(), "no editor is registered");

        chart.invoke_plot_resized();
        assert!(chart.get_open() && !chart.get_ready());
        window_local::release_all();
    });
}

#[test]
fn the_check_set_is_offered_as_soon_as_a_design_is_open() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let chart = ui.global::<RiChartModel>();
        for (has_design, shown, offered) in [
            (false, false, false),
            (true, false, false),
            (true, true, true),
            (false, true, false),
            (true, true, true),
        ] {
            ui.global::<EditorModel>().set_has_design(has_design);
            ui.global::<ViewportModel>().set_shows_editor_design(shown);
            assert_eq!(
                chart.get_can_queue_check_set(),
                offered,
                "{has_design} {shown}"
            );
        }
        window_local::release_all();
    });
}

#[test]
fn an_older_opening_does_not_answer_the_chart() {
    let question = Question::default();
    let first = question.ask();
    let second = question.ask();
    assert!(answer_for(&first, Settled::Ended(WaitEnd::Superseded)).is_none());
    assert!(matches!(
        answer_for(&second, Settled::Ended(WaitEnd::Failed)),
        Some(ChartStep::Unavailable(text)) if text == ended_text(WaitEnd::Failed)
    ));
    let range = traced();
    assert!(matches!(
        answer_for(&second, Settled::Ready(Arc::clone(&range))),
        Some(ChartStep::Show(shown)) if Arc::ptr_eq(&shown, &range)
    ));
}

#[test]
fn the_chart_starts_no_timer() {
    let file = source("src/gui/editor/ri_chart/mod.rs");
    for word in ["Timer", "set_can_queue_check_set"] {
        assert!(!file.code().contains(word), "the chart holds `{word}`");
    }
}

#[test]
fn the_plot_has_the_label_rows_that_rust_fills() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        assert_eq!(present::label_rows(&ui), 4);
        window_local::release_all();
    });
}

#[test]
fn the_chart_says_that_the_design_is_not_solved() {
    assert_eq!(
        NOT_SOLVED,
        "The design is not solved yet. Its RI range is shown here once it is."
    );
    let solve = Admission::Wait(WaitFor::Solve);
    let trace = Admission::Wait(WaitFor::Trace);
    let ready = Admission::Ready(traced());
    assert_eq!(waiting_text(&solve), Some(NOT_SOLVED));
    assert_eq!(waiting_text(&trace), None);
    assert_eq!(waiting_text(&Admission::Ended), None);
    assert_eq!(waiting_text(&ready), None);

    assert!(starts_computing(NOT_SOLVED, &trace));
    assert!(!starts_computing(NOT_SOLVED, &solve));
    assert!(!starts_computing(NOT_SOLVED, &Admission::Ended));
    assert!(!starts_computing(NOT_SOLVED, &ready));
    assert!(!starts_computing("", &trace));
    assert!(!starts_computing(ended_text(WaitEnd::Failed), &trace));
}

#[test]
fn a_chart_that_said_not_solved_goes_over_to_computing() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let chart = ui.global::<RiChartModel>();
        let trace = Admission::Wait(WaitFor::Trace);
        let still_said = |step: &str| {
            assert!(!chart.get_computing(), "{step}");
            assert_eq!(chart.get_message(), NOT_SOLVED, "{step}");
        };

        present::push_unavailable(&ui, NOT_SOLVED);
        follow(&ui, Some(&trace));
        still_said("a closed chart");
        chart.set_open(true);
        follow(&ui, None);
        still_said("no editor");
        follow(&ui, Some(&Admission::Wait(WaitFor::Solve)));
        still_said("the solve is still due");
        chart.set_ready(true);
        follow(&ui, Some(&trace));
        chart.set_ready(false);
        still_said("a chart that shows a range");
        standing_changed(&ui);
        still_said("no window's editor");

        follow(&ui, Some(&trace));
        assert!(chart.get_computing());
        assert_eq!(chart.get_message(), "");

        present::push_unavailable(&ui, ended_text(WaitEnd::Failed));
        follow(&ui, Some(&trace));
        assert!(!chart.get_computing());
        assert_eq!(
            chart.get_message(),
            "No RI range could be traced for this design."
        );
    });
}

/// The chart's reaction to the worker's answer, without a window. A
/// traced range is drawn; a superseded or failed wait ends on its own text, so the dialog never
/// stays on "computing".
#[test]
fn the_chart_draws_a_traced_range_and_explains_an_ended_wait() {
    let range = traced();
    match chart_step(Settled::Ready(Arc::clone(&range))) {
        ChartStep::Show(shown) => assert!(Arc::ptr_eq(&shown, &range)),
        ChartStep::Unavailable(text) => panic!("a traced range must be drawn, got: {text}"),
    }
    let mut texts = BTreeSet::new();
    for end in [WaitEnd::Superseded, WaitEnd::Failed, WaitEnd::Unsolved] {
        match chart_step(Settled::Ended(end)) {
            ChartStep::Unavailable(text) => {
                assert_eq!(text, ended_text(end));
                texts.insert(text);
            }
            ChartStep::Show(_) => panic!("an ended wait must not draw a chart"),
        }
    }
    assert_eq!(texts.len(), 3, "the three endings say different things");
    assert_eq!(
        ended_text(WaitEnd::Unsolved),
        "This design has no solved facets to trace. Open the chart again once it is solved."
    );
    assert_eq!(
        ended_text(WaitEnd::Superseded),
        "The design changed before its RI range was traced. Open the chart again."
    );
}

#[test]
fn a_chart_without_a_solved_design_says_what_is_missing() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        setup(&ui);
        ui.global::<EditorModel>().set_has_design(true);
        ui.global::<ViewportModel>().set_shows_editor_design(true);
        let chart = ui.global::<RiChartModel>();
        chart.invoke_open_chart();
        assert!(chart.get_open());
        assert!(!chart.get_computing() && !chart.get_ready());
        assert_eq!(chart.get_message(), ended_text(WaitEnd::Unsolved));
        window_local::release_all();
    });
}

/// A window with a plot of 900 by 170 pixels.
fn window_with_a_plot() -> MainWindow {
    let ui = MainWindow::new().expect("the window is built");
    let chart = ui.global::<RiChartModel>();
    chart.set_plot_width(900.0);
    chart.set_plot_height(170.0);
    ui
}

fn sapphire() -> OwnMaterial {
    OwnMaterial::Named("Sapphire".to_owned())
}

#[test]
fn a_resize_keeps_the_lists_on_screen() {
    on_ui_thread(|| {
        let ui = window_with_a_plot();
        let chart = ui.global::<RiChartModel>();

        refit(&ui);
        assert!(!chart.get_ready());
        assert_eq!(chart.get_ticks().row_count(), 0);

        show_range(&ui, &made_up_range(Some(1.63), None), &sapphire());
        assert!(chart.get_ready() && !chart.get_computing());
        assert_eq!(chart.get_message(), "");
        assert!(!chart.get_summary_text().is_empty());
        assert_eq!(chart.get_lines().row_count(), 4);
        let (ticks, lines, chips) = (chart.get_ticks(), chart.get_lines(), chart.get_chip_rows());
        let line_rows = |model: &slint::ModelRc<crate::RiChartLine>| {
            model.iter().collect::<Vec<_>>()
        };
        let notes = watch(&ticks);

        refit(&ui);
        assert_eq!(notes.calls.get(), 0);

        let low_rows = line_rows(&lines);
        chart.set_plot_height(230.0);
        refit(&ui);
        assert_eq!(chart.get_chip_rows(), chips);
        assert_ne!(line_rows(&lines), low_rows);

        chart.set_plot_width(400.0);
        refit(&ui);
        assert_eq!(chart.get_ticks(), ticks);
        assert_eq!(chart.get_lines(), lines);
        assert_eq!(
            (notes.added.get(), notes.removed.get(), notes.resets.get()),
            (0, 0, 0)
        );
        assert_ne!(chart.get_chip_rows(), chips);

        show_range(&ui, &made_up_range(None, None), &sapphire());
        for step in ["shown", "refitted"] {
            assert!(!chart.get_ready(), "{step}");
            assert_eq!(
                chart.get_message(),
                "No RI range can be traced for this design: it has no facets to trace.",
                "{step}"
            );
            refit(&ui);
        }
        window_local::release_all();
    });
}

#[test]
fn the_reported_widths_move_the_names_of_the_open_chart() {
    on_ui_thread(|| {
        let ui = window_with_a_plot();
        setup(&ui);
        let chart = ui.global::<RiChartModel>();
        show_range(&ui, &made_up_range(Some(1.63), None), &sapphire());
        let count = i32::try_from(built_in_materials().len()).expect("a small list");
        let rows = || chart.get_ticks().iter().map(|tick| tick.row).collect::<Vec<_>>();
        let folded = || rows().iter().filter(|&&row| row == -1).count();
        let before = folded();
        let notes = watch(&chart.get_ticks());

        for index in 0..count - 1 {
            chart.invoke_label_measured(index, 200.0);
        }
        assert_eq!(notes.calls.get(), 0);

        chart.invoke_label_measured(count - 1, 200.0);
        assert!(folded() > before);
        assert_eq!(
            (notes.added.get(), notes.removed.get(), notes.resets.get()),
            (0, 0, 0)
        );
        let (calls, placed) = (notes.calls.get(), rows());

        chart.invoke_label_measured(0, 200.0);
        chart.invoke_label_measured(-1, 5.0);
        assert_eq!(notes.calls.get(), calls);

        show_range(&ui, &made_up_range(Some(1.70), None), &sapphire());
        assert_eq!(rows(), placed);
        window_local::release_all();
    });
}
