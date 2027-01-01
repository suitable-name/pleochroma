//! The names under the RI chart's plot and the labels of the range's ends on their real layout.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, RiChartModel, RiChartTick, RiChartUnit, exists, find, find_id,
    on_ui_thread, pump,
};
use slint::{ComponentHandle as _, Model as _, ModelRc, VecModel};
use std::rc::Rc;

const LOW: &str = "Works from 1.90";
const HIGH: &str = "to 2.10 (uncalibrated)";

/// The unit with both end labels written.
fn labelled_unit() -> RiChartUnit {
    let ui = RiChartUnit::new().expect("the unit is built");
    let model = ui.global::<RiChartModel>();
    model.set_low_text(LOW.into());
    model.set_high_text(HIGH.into());
    ui
}

/// Puts the two ends at these percent positions; -1 takes an end away.
fn set_ends(ui: &RiChartUnit, low: f32, high: f32) {
    let model = ui.global::<RiChartModel>();
    model.set_band_low_x(low);
    model.set_high_x(high);
    pump(0);
}

/// The left and top edge of the element `id` in the plot, and its width.
fn placed(ui: &RiChartUnit, id: &str) -> (f32, f32, f32) {
    let plot = find(ui, AccessibleRole::Image, "RI chart").absolute_position();
    let label = find_id(ui, id);
    let at = label.absolute_position();
    (at.x - plot.x, at.y - plot.y, label.size().width)
}

fn near(found: f32, expected: f32) -> bool {
    (found - expected).abs() < 0.5
}

/// The low end's label turns to the left of its line where it would leave the plot, and the high
/// end's label takes the third line where the two would touch.
#[test]
fn the_end_labels_of_the_ri_chart_stay_inside_and_apart() {
    struct Case {
        ends: (f32, f32),
        low_x: Option<f32>,
        high: Option<(f32, f32)>,
    }
    let case = |low: f32, high: f32, low_x, high_at| Case {
        ends: (low, high),
        low_x,
        high: high_at,
    };
    on_ui_thread(move || {
        let ui = labelled_unit();
        pump(0);
        let width = ui.global::<RiChartModel>().get_plot_width();
        assert!(near(width, 1000.0), "{width}");
        for Case { ends, low_x, high } in [
            case(38.0, 54.0, Some(385.0), Some((337.0, 32.0))),
            case(15.0, 85.0, Some(155.0), Some((647.0, 2.0))),
            case(10.0, 44.8, Some(105.0), Some((245.0, 32.0))),
            case(10.0, 45.0, Some(105.0), Some((247.0, 2.0))),
            case(85.7, -1.0, Some(862.0), None),
            case(85.9, -1.0, Some(719.0), None),
            case(92.0, -1.0, Some(780.0), None),
            case(-1.0, 10.0, None, Some((6.0, 2.0))),
        ] {
            set_ends(&ui, ends.0, ends.1);
            if let Some(expected) = low_x {
                let (x, y, own) = placed(&ui, "RiChartPlot::low-label");
                assert!(near(x, expected) && near(y, 2.0), "{ends:?}: {x}, {y}");
                assert!(x + own <= width, "{ends:?}: ends at {}", x + own);
            }
            if let Some((left, top)) = high {
                let (x, y, own) = placed(&ui, "RiChartPlot::high-label");
                assert!(near(x, left) && near(y, top), "{ends:?}: {x}, {y}");
                assert!(x + own <= width, "{ends:?}: ends at {}", x + own);
            }
        }

        // Too narrow for the label on either side of its line.
        pleochroma_cut_ui_units::resize!(ui, 140.0, 400.0);
        pump(0);
        set_ends(&ui, 50.0, -1.0);
        let (x, y, _) = placed(&ui, "RiChartPlot::low-label");
        assert!(near(x, 6.0) && near(y, 2.0), "narrow: {x}, {y}");
    });
}

/// An end without a value draws no label.
#[test]
fn a_label_without_its_line_is_not_drawn() {
    on_ui_thread(|| {
        let ui = labelled_unit();
        for (low, high, low_drawn, high_drawn) in [
            (-1.0, -1.0, false, false),
            (0.0, -1.0, true, false),
            (-1.0, 0.0, false, true),
        ] {
            set_ends(&ui, low, high);
            assert_eq!(exists(&ui, LOW), low_drawn, "{low}, {high}");
            assert_eq!(exists(&ui, HIGH), high_drawn, "{low}, {high}");
        }
    });
}

/// Each name reports its drawn width when it appears and when that width changes; a new label
/// row alone reports nothing.
#[test]
fn a_drawn_name_reports_its_width_once() {
    on_ui_thread(|| {
        let ui = RiChartUnit::new().expect("the unit is built");
        let calls = Calls::<(i32, f32)>::default();
        let sink = calls.sink();
        ui.global::<RiChartModel>()
            .on_label_measured(move |index, width| sink((index, width)));
        let tick = |x: f32, label: &str, row: i32, state: i32| RiChartTick {
            x,
            label: label.into(),
            row,
            state,
        };
        let ticks = Rc::new(VecModel::from(vec![
            tick(10.0, "Opal", 0, 0),
            tick(50.0, "Quartz", -1, 1),
        ]));
        ui.global::<RiChartModel>()
            .set_ticks(ModelRc::from(Rc::clone(&ticks)));
        // A repeater creates and updates its elements when the tree is walked.
        let settle = || {
            assert!(exists(&ui, "RI chart"));
            pump(0);
        };

        settle();
        let mut first = calls.take();
        first.sort_by_key(|&(index, _)| index);
        // 9 px for each letter of the fixed test font, also for the folded name.
        assert_eq!(first, [(0, 36.0), (1, 54.0)]);

        ticks.set_row_data(0, tick(10.0, "Opal", 2, 0));
        settle();
        assert_eq!(calls.take(), []);

        ticks.set_row_data(1, tick(50.0, "Sapphire", -1, 1));
        settle();
        assert_eq!(calls.take(), [(1, 72.0)]);
    });
}
