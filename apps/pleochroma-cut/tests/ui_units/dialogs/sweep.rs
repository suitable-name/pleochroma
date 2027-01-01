//! The Angle Sweep dialog: the line above old results, the keyboard, the frame of both modes,
//! the figures in columns and the keys of the chart and the table.

use crate::sweep_unit::{sweep_dialog, tab_to};
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, SweepColumnItem, SweepDialogUnit, SweepLegendItem,
    SweepModel, SweepRowItem, click, exists, find, focus_path, keyboard_is_held, keys,
    on_ui_thread, pump, wheel,
};
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, VecModel};
use std::rc::Rc;

mod buttons;

const TILT: &str = "Also Average the Tilt Performance (Slower)";
const MAP: &str = "Angle Pair on the Heat Map";
const CHART: &str = "Angle on the Chart";

fn model_of<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// Where the text `label` stands.
fn text(ui: &SweepDialogUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Text, label)
}

/// Puts finished pairs on the map.
fn pairs_on_the_map(model: &SweepModel<'_>) {
    model.set_has_results_2d(true);
    model.set_heat_cols(5);
    model.set_heat_rows(3);
    model.set_heat_aspect(1.67);
}

/// Three rows of a One Tier sweep.
fn rows_in_the_table(model: &SweepModel<'_>) {
    model.set_has_results(true);
    let rows = ["40.00", "41.00", "42.00"]
        .into_iter()
        .map(|angle| SweepRowItem {
            angle: angle.into(),
            ..SweepRowItem::default()
        })
        .collect();
    model.set_rows(model_of(rows));
}

/// Whether the button `label` is on, and its description.
fn button(ui: &SweepDialogUnit, label: &str) -> (Option<bool>, String) {
    let found = find(ui, AccessibleRole::Button, label);
    let described = found
        .accessible_description()
        .map_or_default(|text| text.to_string());
    (found.accessible_enabled(), described)
}

#[test]
fn a_line_above_the_results_says_that_they_are_old() {
    on_ui_thread(|| {
        let ui = sweep_dialog(0, 900, 640);
        let model = ui.global::<SweepModel>();
        model.set_use_label("Use This Angle".into());
        model.set_has_results(true);
        model.set_selected_usable(false);
        model.set_stale_text("Old.".into());
        pump(0);
        assert!(exists(&ui, "Old."));
        assert_eq!(
            button(&ui, "Use This Angle"),
            (Some(false), "Old.".to_owned())
        );

        model.set_stale_text("".into());
        model.set_selected_usable(true);
        pump(0);
        assert!(!exists(&ui, "Old."));
        assert_eq!(button(&ui, "Use This Angle").0, Some(true));

        model.set_mode(1);
        model.set_has_results_2d(true);
        model.set_cell_selected(true);
        model.set_cells_usable(false);
        model.set_stale_text_2d("Old pairs.".into());
        pump(0);
        assert!(exists(&ui, "Old pairs."));
        for label in ["Use These Angles", "Refine Around This"] {
            assert_eq!(
                button(&ui, label),
                (Some(false), "Old pairs.".to_owned()),
                "{label}"
            );
        }

        model.set_stale_text_2d("".into());
        pump(0);
        assert!(!exists(&ui, "Old pairs."));
        assert_eq!(button(&ui, "Refine Around This").0, Some(true));
    });
}

#[test]
fn the_check_boxes_of_the_sweep_write_the_model_and_ask_again() {
    on_ui_thread(|| {
        let ui = sweep_dialog(0, 1048, 900);
        let model = ui.global::<SweepModel>();
        let one = Calls::<()>::default();
        let two = Calls::<()>::default();
        let outline = Calls::<()>::default();
        let sink = one.sink();
        model.on_form_changed(move || sink(()));
        let sink = two.sink();
        model.on_form_changed_2d(move || sink(()));
        let sink = outline.sink();
        model.on_contour_changed(move || sink(()));
        let tick = |label: &str| {
            click(&find(&ui, AccessibleRole::Checkbox, label));
            pump(600);
        };

        tick(TILT);
        assert!(model.get_tilt_average());
        assert_eq!((one.take().len(), two.take().len()), (1, 0));

        model.set_mode(1);
        model.set_has_results_2d(true);
        pump(600);
        tick(TILT);
        assert!(!model.get_tilt_average());
        assert_eq!(two.take().len(), 1);
        tick("Outline the Best Cells");
        assert!(!model.get_contour());
        assert_eq!(outline.take().len(), 1);

        model.set_running(true);
        pump(600);
        let tilt = find(&ui, AccessibleRole::Checkbox, TILT);
        assert_eq!(tilt.accessible_enabled(), Some(false));
        tick(TILT);
        tick("Outline the Best Cells");
        assert!(!model.get_tilt_average());
        assert_eq!(two.take().len(), 0);
        assert!(model.get_contour());
        assert_eq!(outline.take().len(), 1);
    });
}

/// What has to happen to the open dialog before Escape is pressed.
#[derive(Clone, Copy, Debug)]
enum Gone {
    Map,
    Chart,
    Form,
    Question,
}

/// Gives the keyboard to a part of the dialog, takes the part away and presses Escape;
/// returns how often Cancel and Close were asked for.
fn escape_after(gone: Gone) -> (usize, usize) {
    let mode = i32::from(matches!(gone, Gone::Map | Gone::Question));
    let ui = sweep_dialog(mode, 1048, 900);
    let model = ui.global::<SweepModel>();
    let cancelled = Calls::<()>::default();
    let closed = Calls::<()>::default();
    let sink = cancelled.sink();
    model.on_cancel(move || sink(()));
    let sink = closed.sink();
    model.on_close_dialog(move || sink(()));
    match gone {
        Gone::Map => {
            pairs_on_the_map(&model);
            pump(100);
            click(&find(&ui, AccessibleRole::Slider, MAP));
            model.set_has_results_2d(false);
            model.set_running(true);
        }
        Gone::Chart => {
            rows_in_the_table(&model);
            pump(100);
            click(&find(&ui, AccessibleRole::Slider, CHART));
            model.set_has_results(false);
            model.set_running(true);
        }
        Gone::Form => {
            click(&find(&ui, AccessibleRole::TextInput, "From (degrees)"));
            model.set_mode(1);
        }
        Gone::Question => {
            model.set_confirm_tilt_text("Run it?".into());
            pump(100);
            tab_to(&ui, "SweepTwoTier::drop_run");
            model.set_confirm_tilt_text("".into());
        }
    }
    pump(100);
    pump(100);
    assert!(keyboard_is_held(&ui), "{gone:?}");
    keys(&ui, "Escape");
    (cancelled.take().len(), closed.take().len())
}

#[test]
fn the_sweep_dialog_gets_a_lost_keyboard_back() {
    on_ui_thread(|| {
        for (gone, expected) in [
            (Gone::Map, (1, 0)),
            (Gone::Chart, (1, 0)),
            (Gone::Form, (0, 1)),
            (Gone::Question, (0, 1)),
        ] {
            assert_eq!(escape_after(gone), expected, "{gone:?}");
        }
    });
}

#[test]
fn a_figure_pill_keeps_the_keyboard_when_its_line_goes_on_and_off() {
    on_ui_thread(|| {
        let ui = sweep_dialog(0, 1048, 900);
        let model = ui.global::<SweepModel>();
        model.set_has_results(true);
        let columns = Rc::new(VecModel::from(
            (0..3)
                .map(|series| SweepColumnItem {
                    title: SharedString::from(format!("c{series}")),
                    series,
                    shown: true,
                })
                .collect::<Vec<_>>(),
        ));
        model.set_columns(ModelRc::from(Rc::clone(&columns)));
        let toggled = Calls::<i32>::default();
        let sink = toggled.sink();
        let held = Rc::clone(&columns);
        model.on_toggle_series(move |series| {
            sink(series);
            let at = usize::try_from(series).expect("a series");
            let mut column = held.row_data(at).expect("a column");
            column.shown = !column.shown;
            held.set_row_data(at, column);
        });
        pump(100);
        tab_to(&ui, "SweepChart::series_pill_title");
        let path = focus_path(&ui);
        let checked = || find(&ui, AccessibleRole::Button, "c0").accessible_checked();
        for expected in [false, true] {
            keys(&ui, "Space");
            pump(100);
            assert_eq!(focus_path(&ui), path);
            assert_eq!(checked(), Some(expected));
        }
        assert_eq!(toggled.take(), [0, 0]);
    });
}

/// The footer buttons of `mode` lie inside the card of the 1048 by 480 window, on one line.
fn assert_footer_inside(ui: &SweepDialogUnit, mode: i32, state: &str) {
    let labels: &[&str] = if mode == 1 {
        &[
            "Use These Angles",
            "Refine Around This",
            "Copy CSV",
            "Save CSV...",
            "Close",
        ]
    } else {
        &["Use This Angle", "Copy CSV", "Save CSV...", "Close"]
    };
    let mut line = None;
    for label in labels {
        let button = find(ui, AccessibleRole::Button, label);
        let (at, size) = (button.absolute_position(), button.size());
        assert!(
            at.x >= 40.0 && at.x + size.width <= 1008.0,
            "{state}: {label}"
        );
        assert!(
            at.y >= 40.0 && at.y + size.height <= 440.0,
            "{state}: {label} at y {}",
            at.y
        );
        let first = *line.get_or_insert(at.y);
        assert!((at.y - first).abs() < 0.5, "{state}: {label}");
    }
}

#[test]
fn both_modes_keep_their_footer_in_the_lowest_window() {
    on_ui_thread(|| {
        for (mode, state) in [
            (0, "empty"),
            (0, "results"),
            (0, "running"),
            (1, "empty"),
            (1, "results"),
            (1, "running"),
            (1, "question"),
        ] {
            let ui = sweep_dialog(mode, 1048, 480);
            let model = ui.global::<SweepModel>();
            match state {
                "results" if mode == 1 => {
                    pairs_on_the_map(&model);
                    model.set_readout_items(model_of(vec!["a".into(), "b".into(), "c".into()]));
                    model.set_readout_tones(model_of(vec![0, 0, 0]));
                }
                "results" => rows_in_the_table(&model),
                "running" => model.set_running(true),
                "question" => model.set_confirm_tilt_text("Run it?".into()),
                _ => {}
            }
            pump(600);
            assert_footer_inside(&ui, mode, state);
        }
    });
}

/// The y of the across combo, of Close and of the status line, and the map's height.
fn frame_places(ui: &SweepDialogUnit) -> (f32, f32, f32, f32) {
    let combo = find(ui, AccessibleRole::Combobox, "Across Tier to Sweep");
    let close = find(ui, AccessibleRole::Button, "Close");
    let status = text(ui, "Done: 15 angle pairs, 14 valid.");
    let map = find(ui, AccessibleRole::Slider, MAP);
    assert!(status.absolute_position().y + status.size().height <= close.absolute_position().y);
    (
        combo.absolute_position().y,
        close.absolute_position().y,
        status.absolute_position().y,
        map.size().height,
    )
}

#[test]
fn the_two_tier_body_scrolls_and_the_footer_stays() {
    on_ui_thread(|| {
        let open = |height: u32| {
            let ui = sweep_dialog(1, 1048, height);
            let model = ui.global::<SweepModel>();
            pairs_on_the_map(&model);
            model.set_status_text("Done: 15 angle pairs, 14 valid.".into());
            pump(600);
            ui
        };
        let turn = |ui: &SweepDialogUnit| {
            wheel(
                &find(ui, AccessibleRole::Combobox, "Across Tier to Sweep"),
                -400.0,
            );
            pump(500);
        };

        let low = open(480);
        let before = frame_places(&low);
        let body_end = find(&low, AccessibleRole::Button, "Close")
            .absolute_position()
            .y;
        assert!(before.2 < body_end);
        // The form leaves the view as the body scrolls, and a query sees only what is in view:
        // the travel is read off the map under it.
        let map_top = || {
            find(&low, AccessibleRole::Slider, MAP)
                .absolute_position()
                .y
        };
        let top = map_top();
        turn(&low);
        let close = find(&low, AccessibleRole::Button, "Close");
        assert!((close.absolute_position().y - before.1).abs() < 0.5);
        assert!(top - map_top() > 100.0, "{top} {}", map_top());
        assert!(!exists(&low, "Across Tier to Sweep"), "scrolled away");

        let tall = open(900);
        let at_rest = frame_places(&tall);
        turn(&tall);
        let after = frame_places(&tall);
        assert!((at_rest.0 - after.0).abs() < 0.5, "nothing to scroll");
        assert!(at_rest.3 > before.3, "the map takes the spare height");
    });
}

/// The place of the text `label` relative to `origin`.
fn offset(ui: &SweepDialogUnit, label: &str, origin: &str) -> (f32, f32) {
    let (at, from) = (
        text(ui, label).absolute_position(),
        text(ui, origin).absolute_position(),
    );
    (at.x - from.x, at.y - from.y)
}

/// The entries `prefix0` to `prefix{count}` stand in `per_line` columns of `column` by
/// `line` pixels.
fn assert_columns(
    ui: &SweepDialogUnit,
    prefix: &str,
    count: u16,
    per_line: u16,
    (column, line): (f32, f32),
) {
    let first = format!("{prefix}0");
    for index in 0..count {
        let (x, y) = offset(ui, &format!("{prefix}{index}"), &first);
        let wanted = (
            f32::from(index % per_line) * column,
            f32::from(index / per_line) * line,
        );
        assert!(
            (x - wanted.0).abs() < 0.5 && (y - wanted.1).abs() < 0.5,
            "{prefix}{index} at {x}, {y}, wanted {wanted:?}"
        );
    }
}

#[test]
fn the_figures_of_a_pair_flow_in_columns() {
    on_ui_thread(|| {
        for (width, per_line, below) in [(1200, 5, 48.0), (720, 3, 64.0), (200, 1, 176.0)] {
            let ui = sweep_dialog(1, width, 1000);
            let model = ui.global::<SweepModel>();
            model.set_has_results_2d(true);
            let items = (0..11).map(|at| SharedString::from(format!("f{at}")));
            model.set_readout_items(model_of(items.collect()));
            model.set_readout_tones(model_of(vec![0; 11]));
            model.set_readout_figures(11);
            model.set_readout_notes("n".into());
            pump(600);
            // The window is tall enough for the whole body. Nothing is turned: in the narrowest
            // window the column beside the map lies outside the card.
            assert_columns(&ui, "f", 11, per_line, (176.0, 16.0));
            assert!(offset(&ui, "n", "f0").1 >= below, "{width}");
            assert!((text(&ui, "f0").size().width - 22.0).abs() < 0.5);
        }
    });
}

#[test]
fn the_map_does_not_move_under_the_pointer() {
    on_ui_thread(|| {
        let ui = sweep_dialog(1, 1200, 800);
        let model = ui.global::<SweepModel>();
        pairs_on_the_map(&model);
        model.set_readout_figures(6);
        let place = |items: usize, note: &str| {
            let items_of = (0..items).map(|at| SharedString::from(format!("f{at}")));
            model.set_readout_items(model_of(items_of.collect()));
            model.set_readout_tones(model_of(vec![0; items]));
            model.set_readout_notes(note.into());
            pump(600);
            let map = find(&ui, AccessibleRole::Slider, MAP);
            let (at, size) = (map.absolute_position(), map.size());
            (at.x, at.y, size.width, size.height)
        };
        let full = place(6, &"n".repeat(20));
        assert_eq!(place(0, &"n".repeat(300)), full);
        assert_eq!(place(0, ""), full);
        model.set_readout_figures(0);
        let without = place(0, "");
        assert!(
            (without.3 - full.3 - 32.0).abs() < 0.5,
            "{full:?} {without:?}"
        );
    });
}

/// A legend of `count` entries "g0", "g1", ...
fn legend(count: u16) -> ModelRc<SweepLegendItem> {
    model_of(
        (0..count)
            .map(|at| SweepLegendItem {
                text: SharedString::from(format!("g{at}")),
                series: i32::from(at),
            })
            .collect(),
    )
}

#[test]
fn the_legend_of_the_chart_flows_in_columns() {
    on_ui_thread(|| {
        for (width, per_line, below) in [(1200, 5, 26.0), (720, 3, 52.0), (200, 1, 130.0)] {
            let ui = sweep_dialog(0, width, 1000);
            let model = ui.global::<SweepModel>();
            rows_in_the_table(&model);
            model.set_legend(legend(10));
            model.set_readout_text("r".into());
            pump(600);
            assert_columns(&ui, "g", 10, per_line, (190.0, 13.0));
            for at in 0..10 {
                let size = text(&ui, &format!("g{at}")).size();
                assert!((size.width - 18.0).abs() < 0.5, "g{at} {}", size.width);
            }
            assert!(offset(&ui, "r", "g0").1 >= below, "{width}");
        }
        let ui = sweep_dialog(0, 1200, 1000);
        let model = ui.global::<SweepModel>();
        rows_in_the_table(&model);
        model.set_readout_text("r".into());
        model.set_legend(legend(1));
        pump(600);
        assert!(offset(&ui, "r", "g0").1 >= 13.0);
        model.set_legend(legend(0));
        pump(600);
        assert!(exists(&ui, "r"));
        assert!(!exists(&ui, "g0"));
    });
}

/// The y of the pills "c0", "c1", ... relative to the first, in a dialog `width` wide.
fn pill_lines(count: u16, width: u32) -> Vec<f32> {
    let ui = sweep_dialog(0, width, 1000);
    let model = ui.global::<SweepModel>();
    model.set_has_results(true);
    model.set_columns(model_of(
        (0..count)
            .map(|at| SweepColumnItem {
                title: SharedString::from(format!("c{at}")),
                series: i32::from(at),
                shown: true,
            })
            .collect(),
    ));
    pump(600);
    let y = |at: u16| {
        find(&ui, AccessibleRole::Button, &format!("c{at}"))
            .absolute_position()
            .y
    };
    let first = y(0);
    (0..count).map(|at| y(at) - first).collect()
}

#[test]
fn the_pills_of_the_chart_stand_in_rows() {
    on_ui_thread(|| {
        let lines = |count: u16, per_row: u16| -> Vec<f32> {
            (0..count)
                .map(|at| f32::from(at / per_row) * 28.0)
                .collect()
        };
        assert_eq!(pill_lines(7, 780), lines(7, 7));
        assert_eq!(pill_lines(7, 779), lines(7, 5));
        assert_eq!(pill_lines(10, 780), lines(10, 5));
        assert_eq!(pill_lines(10, 1200), lines(10, 5));
    });
}

#[test]
fn the_keys_of_the_chart_and_the_table_ask_for_a_step() {
    on_ui_thread(|| {
        let ui = sweep_dialog(0, 1048, 1000);
        let model = ui.global::<SweepModel>();
        rows_in_the_table(&model);
        model.set_selected_row(-1);
        let stepped = Calls::<i32>::default();
        let selected = Calls::<i32>::default();
        model.on_step_row(stepped.sink());
        model.on_select_row(selected.sink());
        pump(100);

        let chart = find(&ui, AccessibleRole::Slider, CHART);
        click(&chart);
        stepped.clear();
        selected.clear();
        for key in ["Left", "Right", "Home", "End", "A"] {
            keys(&ui, key);
        }
        assert_eq!(stepped.take(), [0, 1, 2, 3]);
        chart.invoke_accessible_decrement_action();
        chart.invoke_accessible_increment_action();
        pump(0);
        assert_eq!(stepped.take(), [0, 1]);
        assert_eq!(selected.take(), Vec::<i32>::new());

        pump(600);
        click(&find(&ui, AccessibleRole::ListItem, "Angle 40.00"));
        assert_eq!(selected.take(), [0]);
        assert_eq!(stepped.take(), [] as [i32; 0]);
        for key in ["Up", "Down", "Home", "End", "A"] {
            keys(&ui, key);
        }
        assert_eq!(stepped.take(), [0, 1, 2, 3]);
        assert_eq!(selected.take(), Vec::<i32>::new());
    });
}
