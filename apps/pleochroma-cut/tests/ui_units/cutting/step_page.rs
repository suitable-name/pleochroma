//! The step strip, the progress lines, the step's facts, the axis picture and the size report
//! of the stone picture.

use super::{opened, show, unit};
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, CmScheduleRow, ControlRules, CuttingModeModel, CuttingModeScreenUnit,
    ElementHandle, click, exists, find, on_ui_thread, pump,
};
use slint::{ComponentHandle, Model};

/// Whether `left` and `right` are within a pixel.
fn near(left: f32, right: f32) -> bool {
    (left - right).abs() <= 1.0
}

/// Gives the window the size `width` x `height`.
fn resize(ui: &CuttingModeScreenUnit, width: f32, height: f32) {
    pleochroma_cut_ui_units::resize!(ui, width, height);
    pump(0);
}

/// Gives the row at `row` of the schedule the state `state`.
fn mark(ui: &CuttingModeScreenUnit, row: usize, state: i32) {
    let schedule = ui.global::<CuttingModeModel>().get_schedule();
    let mut data = schedule.row_data(row).expect("a row of the schedule");
    data.state = state;
    schedule.set_row_data(row, data);
}

/// The visible button of step `number` with the code `S<number>`.
fn cell(ui: &CuttingModeScreenUnit, number: usize) -> ElementHandle {
    find(
        ui,
        AccessibleRole::Button,
        &format!("Go to Step {number}, S{number}"),
    )
}

/// The text element with this label.
fn text(ui: &CuttingModeScreenUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Text, label)
}

#[test]
fn a_drag_of_the_window_asks_for_one_picture() {
    on_ui_thread(|| {
        let ui = unit();
        let sizes = Calls::default();
        let sink = sizes.sink();
        ui.global::<CuttingModeModel>()
            .on_stone_resized(move |width, height| sink((width, height)));
        show(&ui, 8, 8);
        // From here on the wheel stands beside the stone at every width, so a wider window
        // always makes a wider picture.
        pleochroma_cut_ui_units::resize!(ui, 1520.0, 900.0);
        for _ in 0..4 {
            pump(60);
        }
        let first: Vec<(f32, f32)> = sizes.take();
        assert_eq!(first.len(), 1, "{first:?}");

        for width in [1560.0, 1600.0, 1640.0] {
            pleochroma_cut_ui_units::resize!(ui, width, 900.0);
            pump(60);
        }
        assert_eq!(sizes.take(), Vec::new(), "while the size moves");
        pump(60);
        pump(60);
        let rested = sizes.take();
        assert_eq!(rested.len(), 1, "{rested:?}");
        assert!(rested[0].0 > first[0].0, "{first:?} {rested:?}");
        for _ in 0..10 {
            pump(60);
        }
        assert_eq!(sizes.take(), Vec::new(), "nobody touches the screen");
        pleochroma_cut_ui_units::resize!(ui, 1640.0, 900.0);
        pump(60);
        pump(60);
        assert_eq!(sizes.take(), Vec::new(), "the same size");
    });
}

#[test]
fn the_axis_picture_says_as_the_crown_view_and_shows_the_number() {
    const ABOVE: &str = "From Above, as the Crown View";
    const SIDE: &str = "From the Side (Table Up)";
    const LEGEND: &str = "Dashed: Optic Axes";
    on_ui_thread(|| {
        let ui = opened(4, 8);
        resize(&ui, 1400.0, 1200.0);
        let model = ui.global::<CuttingModeModel>();
        model.set_axis_shown(true);
        model.set_axis_frame("M 0 0 L 1 1".into());
        model.set_axis_path("M 0 0 L 1 1".into());
        model.set_axis_index_label("88".into());
        model.set_axis_index_x(0.25);
        model.set_axis_index_y(10.0 / 190.0);
        pump(0);
        let picture = || find(&ui, AccessibleRole::Image, "Crystal Axis in the Stone");
        let middle = |element: &ElementHandle| {
            let (at, size) = (element.absolute_position(), element.size());
            (at.x + size.width / 2.0, at.y + size.height / 2.0)
        };

        // The number above a mark that points up.
        let (at, size) = (picture().absolute_position(), picture().size());
        let drawing = size.height - 44.0;
        assert!(exists(&ui, ABOVE) && exists(&ui, SIDE) && exists(&ui, "88"));
        assert!(!exists(&ui, LEGEND));
        assert!(!exists(&ui, "From Above (Index 0 at the Right)"));
        assert!((86.0..=216.0).contains(&drawing), "{drawing}");
        assert!(size.width >= 2.0 * drawing, "{} {drawing}", size.width);
        let (x, y) = middle(&text(&ui, "88"));
        assert!(near(x, at.x + size.width / 2.0 - drawing / 2.0), "{x}");
        assert!(near(y, at.y + 4.0 + drawing * 10.0 / 190.0), "{y}");
        assert!(text(&ui, "88").absolute_position().y >= at.y);
        for caption in [ABOVE, SIDE] {
            let top = text(&ui, caption).absolute_position().y;
            assert!(near(top, at.y + 4.0 + drawing + 8.0), "{caption}: {top}");
        }

        // A mark that points down keeps its number above the captions.
        model.set_axis_index_y(186.0 / 190.0);
        pump(0);
        let number = text(&ui, "88");
        let bottom = number.absolute_position().y + number.size().height;
        assert!(bottom < text(&ui, ABOVE).absolute_position().y, "{bottom}");
        let before = middle(&number);

        // A two-axis stone has a line more, under the captions.
        model.set_axis_optic_path("M 0 0 L 1 1".into());
        pump(0);
        assert!(exists(&ui, LEGEND));
        assert!(near(picture().size().height, size.height + 18.0));
        let after = middle(&text(&ui, "88"));
        assert!(near(after.0, before.0) && near(after.1, before.1), "{after:?}");
        let legend = text(&ui, LEGEND).absolute_position().y;
        assert!(near(legend, at.y + 4.0 + drawing + 40.0), "{legend}");
        assert!(legend > bottom);

        model.set_axis_index_label("".into());
        pump(0);
        assert!(!exists(&ui, "88"));
        assert!(exists(&ui, ABOVE) && exists(&ui, SIDE) && exists(&ui, LEGEND));

        model.set_axis_shown(false);
        pump(0);
        for gone in [ABOVE, SIDE, LEGEND, "88", "Crystal Axis in the Stone"] {
            assert!(!exists(&ui, gone), "{gone}");
        }
    });
}

#[test]
fn the_strip_counts_its_cells_with_their_real_width() {
    on_ui_thread(|| {
        let ui = unit();
        let rules = ui.global::<ControlRules>();
        for (width, plain, marked) in [(100.0, 3, 3), (620.0, 11, 9), (2000.0, 20, 18)] {
            assert_eq!(rules.invoke_fit_plain(width, 230.0), plain, "{width}");
            assert_eq!(rules.invoke_fit_marked(width, 230.0, 34.0), marked, "{width}");
        }
        for (step, start) in [(0, 0), (4, 0), (5, 1), (15, 11), (29, 21)] {
            assert_eq!(rules.invoke_strip_start(step, 9, 30), start, "{step}");
        }
    });
}

#[test]
fn a_strip_cell_says_code_angle_and_state() {
    on_ui_thread(|| {
        let ui = opened(3, 4);
        let model = ui.global::<CuttingModeModel>();
        let rows: Vec<CmScheduleRow> = [
            ("G1", "90.00\u{b0}", 1, 1),
            ("P1", "42.80\u{b0}", 0, 0),
            ("C1", "34.50\u{b0}", 2, 2),
        ]
        .into_iter()
        .map(|(code, angle, side, state)| CmScheduleRow {
            code: code.into(),
            angle: angle.into(),
            indices: "96".into(),
            side,
            state,
        })
        .collect();
        model.set_schedule(slint::ModelRc::new(slint::VecModel::from(rows.clone())));
        pump(50);
        let words = [
            "90.00\u{b0}, Girdle, done.",
            "42.80\u{b0}, Pavilion, not done yet.",
            "34.50\u{b0}, Crown, changed since you marked it.",
        ];
        let button = |number: usize, code: &str| {
            find(
                &ui,
                AccessibleRole::Button,
                &format!("Go to Step {number}, {code}"),
            )
        };
        for (position, (row, said)) in rows.iter().zip(words).enumerate() {
            assert_eq!(model.invoke_step_words(row.clone()).as_str(), said);
            let described = button(position + 1, &row.code).accessible_description();
            assert_eq!(described.as_deref(), Some(said));
        }
        let jumps = Calls::<i32>::default();
        model.on_jump_to(jumps.sink());
        click(&button(3, "C1"));
        button(2, "P1").invoke_accessible_default_action();
        assert_eq!(jumps.take(), [2, 1]);
    });
}

/// Every code of a strip cell that shows.
fn codes(ui: &CuttingModeScreenUnit) -> Vec<ElementHandle> {
    ElementHandle::find_by_element_id(ui, "CmStripCell::code-text").collect()
}

/// The one "!" of the strip.
fn change_mark(ui: &CuttingModeScreenUnit) -> ElementHandle {
    ElementHandle::find_by_element_id(ui, "CmStripCell::change-mark")
        .next()
        .expect("a changed cell")
}

#[test]
fn a_narrow_cell_shows_its_code_and_a_mark_in_the_corner() {
    on_ui_thread(|| {
        let ui = opened(40, 4);
        resize(&ui, 720.0, 600.0);
        let model = ui.global::<CuttingModeModel>();
        mark(&ui, 18, 1);
        mark(&ui, 20, 2);
        model.set_step_index(19);
        pump(0);
        assert!(exists(&ui, "Earlier Steps") && exists(&ui, "Later Steps"));
        assert!(!exists(&ui, "Go to Step 14, S14"));
        assert!(!exists(&ui, "Go to Step 25, S25"));
        let width = cell(&ui, 15).size().width;
        for number in 15..=24 {
            assert!(cell(&ui, number).size().width >= 30.0, "step {number}");
        }
        let shown = codes(&ui);
        assert_eq!(shown.len(), 10);
        for code in shown {
            assert!(near(code.size().width, width), "{}", code.size().width);
        }
        let marked = cell(&ui, 21);
        let (at, size) = (marked.absolute_position(), marked.size());
        let sign = change_mark(&ui);
        let (from, extent) = (sign.absolute_position(), sign.size());
        assert!(from.x + extent.width / 2.0 > at.x + size.width / 2.0);
        assert!(from.y + extent.height / 2.0 < at.y + size.height / 2.0);

        let jumps = Calls::<i32>::default();
        model.on_jump_to(jumps.sink());
        click(&find(&ui, AccessibleRole::Button, "Earlier Steps"));
        click(&find(&ui, AccessibleRole::Button, "Later Steps"));
        assert_eq!(jumps.take(), [13, 24]);

        model.set_step_index(0);
        pump(0);
        assert!(!exists(&ui, "Earlier Steps") && exists(&ui, "Later Steps"));

        let wide = opened(3, 4);
        mark(&wide, 0, 1);
        mark(&wide, 2, 2);
        pump(0);
        assert!(!exists(&wide, "Earlier Steps") && !exists(&wide, "Later Steps"));
        let third = cell(&wide, 3);
        let (at, size) = (third.absolute_position(), third.size());
        assert!(near(size.width, 96.0), "{}", size.width);
        let sign = change_mark(&wide);
        let (from, extent) = (sign.absolute_position(), sign.size());
        assert!(from.x + extent.width / 2.0 < at.x + size.width / 2.0);
        assert!(near(from.y + extent.height / 2.0, at.y + size.height / 2.0));
    });
}

#[test]
fn a_changed_step_is_said_on_a_line_of_its_own() {
    const DONE: &str = "1 of 4 steps done";
    const CHANGED: &str = "1 step changed since you marked it";
    on_ui_thread(|| {
        let ui = opened(4, 4);
        let model = ui.global::<CuttingModeModel>();
        model.set_progress_text(DONE.into());
        pump(0);
        let first = || cell(&ui, 1).absolute_position().x;
        assert!(exists(&ui, DONE) && !exists(&ui, CHANGED));
        assert!(near(first(), 262.0), "{}", first());

        model.set_changed_text(CHANGED.into());
        pump(0);
        let (done, changed) = (
            text(&ui, DONE).absolute_position(),
            text(&ui, CHANGED).absolute_position(),
        );
        assert!(near(done.x, changed.x) && changed.y > done.y);
        assert!(near(first(), 352.0), "{}", first());

        model.set_changed_text("".into());
        pump(0);
        assert!(!exists(&ui, CHANGED));
        assert!(near(first(), 262.0), "{}", first());
    });
}

#[test]
fn no_fact_begins_with_its_own_label() {
    const LABELS: [&str; 5] = ["Depth", "Mast", "Cheater", "Tool", "Your Note"];
    on_ui_thread(|| {
        let ui = opened(4, 4);
        resize(&ui, 1400.0, 1200.0);
        let model = ui.global::<CuttingModeModel>();
        for (values, labels) in [
            (["2.81 mm", "0.6700", "", "", ""], &["Depth", "Mast"][..]),
            (
                ["", "0.6700", "+1.50\u{b0}", "", "mine"],
                &["Mast", "Cheater", "Your Note"][..],
            ),
            (
                ["", "", "", "CYL  \u{b7}  azimuth +0.00\u{b0}", ""],
                &["Tool"][..],
            ),
        ] {
            let [depth, mast, cheater, tool, note] = values;
            model.set_depth_text(depth.into());
            model.set_mast_text(mast.into());
            model.set_cheater_text(cheater.into());
            model.set_tool_text(tool.into());
            model.set_notes_text(note.into());
            pump(0);
            for label in LABELS {
                assert_eq!(exists(&ui, label), labels.contains(&label), "{label}");
            }
            for value in values {
                assert!(value.is_empty() || exists(&ui, value), "{value}");
            }
            if !depth.is_empty() {
                let (above, below) = (
                    text(&ui, "Depth").absolute_position(),
                    text(&ui, "Mast").absolute_position(),
                );
                assert!(near(above.x, below.x) && below.y > above.y);
            }
        }
    });
}
