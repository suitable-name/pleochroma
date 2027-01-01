use super::{
    super::{preparation::prepare, test_page},
    clear_page, page_matches, push_marks, push_page, push_steps,
};
use crate::{CmChip, CmScheduleRow, CmWheelMark, CuttingModeModel, MainWindow};
use pleochroma_cut_core::{Design, StoneRenderEffects};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::cutting_mode::{
    CuttingPlan,
    axis_picture::AxisPicture,
    progress::{MarkChange, Progress},
};
use slint::{ComponentHandle, Model, SharedString};
use std::{cell::Cell, rc::Rc};

/// The plan of `design` with the built-in materials.
fn plan_of(design: &Design) -> CuttingPlan {
    prepare(design, &[]).expect("the design solves")
}

/// A window with the schedule of `plan` and the page of step `position`.
fn window_at(plan: &CuttingPlan, progress: &Progress, position: usize) -> MainWindow {
    let ui = MainWindow::new().expect("the window builds");
    push_steps(&ui, plan, progress);
    push_page(&ui, plan, progress, position, "x");
    ui
}

/// Everything of the page that the marks can move.
#[derive(Debug, PartialEq)]
struct Marked {
    schedule: Vec<CmScheduleRow>,
    chips: Vec<CmChip>,
    wheel: Vec<CmWheelMark>,
    step_state: i32,
    state_text: SharedString,
    done_count: i32,
    progress_text: SharedString,
}

fn marked(ui: &MainWindow) -> Marked {
    let model = ui.global::<CuttingModeModel>();
    Marked {
        schedule: model.get_schedule().iter().collect(),
        chips: model.get_chips().iter().collect(),
        wheel: model.get_wheel_marks().iter().collect(),
        step_state: model.get_step_state(),
        state_text: model.get_state_text(),
        done_count: model.get_done_count(),
        progress_text: model.get_progress_text(),
    }
}

fn apply(progress: &mut Progress, changes: &[MarkChange]) {
    assert_ne!(changes, []);
    progress.apply(changes);
}

#[test]
fn cut_mode_closes_without_a_focus_counter() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<CuttingModeModel>();
        let closed = Rc::new(Cell::new(0));
        let count = Rc::clone(&closed);
        model.on_closed(move || count.set(count.get() + 1));
        model.set_open(true);
        model.set_confirm_reset(true);
        model.invoke_handle_key(SharedString::from(slint::platform::Key::Tab), false);
        assert_eq!(model.get_focus_index(), 0);
        model.set_busy(true);
        for _ in 0..2 {
            model.invoke_close();
            assert!(!model.get_open());
            assert!(!model.get_confirm_reset());
            assert!(!model.get_busy());
            assert_eq!(model.get_focus_index(), -1);
            assert_eq!(closed.get(), 1);
        }
    });
}

#[test]
fn the_rows_after_a_mark_equal_a_fresh_page() {
    on_ui_thread(|| {
        let plan = plan_of(&test_page::round());
        let mut progress = Progress::default();
        let short = window_at(&plan, &progress, 0);
        let long = MainWindow::new().expect("the window builds");
        let model = short.global::<CuttingModeModel>();
        let models = (
            model.get_schedule(),
            model.get_chips(),
            model.get_wheel_marks(),
        );
        for change in 0..4 {
            let changes = match change {
                0 => progress.toggle_chip(&plan.steps[0], 2),
                1 | 2 => progress.toggle_done(&plan.steps[0]),
                _ => progress.toggle_done(&plan.steps[3]),
            };
            apply(&mut progress, &changes);
            assert!(push_marks(&short, &plan, &progress, 0), "change {change}");
            push_steps(&long, &plan, &progress);
            push_page(&long, &plan, &progress, 0, "x");
            assert_eq!(marked(&short), marked(&long), "change {change}");
            assert!(models.0 == model.get_schedule(), "change {change}");
            assert!(models.1 == model.get_chips(), "change {change}");
            assert!(models.2 == model.get_wheel_marks(), "change {change}");
        }
    });
}

#[test]
fn marks_of_another_page_are_not_patched() {
    on_ui_thread(|| {
        let plan = plan_of(&test_page::round());
        assert_eq!((plan.steps.len(), plan.steps[0].indices.len()), (8, 16));
        for (shown, position, rows, expected) in [
            (0, 0, (8, 16, 16), true),
            (1, 0, (8, 16, 16), false),
            (-1, 0, (8, 16, 16), false),
            (0, 0, (7, 16, 16), false),
            (0, 0, (8, 8, 16), false),
            // A gear without teeth draws no marks.
            (0, 0, (8, 16, 0), false),
            (8, 8, (8, 0, 0), false),
        ] {
            assert_eq!(
                page_matches(shown, position, rows, &plan),
                expected,
                "{shown} {position} {rows:?}"
            );
        }

        let mut progress = Progress::default();
        let ui = window_at(&plan, &progress, 0);
        let before = marked(&ui);
        for step in [0, 1] {
            let changes = progress.toggle_done(&plan.steps[step]);
            apply(&mut progress, &changes);
        }
        assert!(!push_marks(&ui, &plan, &progress, 1));
        assert_eq!(marked(&ui), before);
    });
}

#[test]
fn the_schedule_is_written_once_per_plan() {
    on_ui_thread(|| {
        let plan = plan_of(&test_page::round());
        let progress = Progress::default();
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<CuttingModeModel>();
        push_steps(&ui, &plan, &progress);
        let rows: Vec<CmScheduleRow> = model.get_schedule().iter().collect();
        assert_eq!(rows.len(), 8);
        assert_eq!((rows[0].code.as_str(), rows[0].side, rows[0].state), ("G1", 1, 0));
        let sides: Vec<i32> = rows.iter().map(|row| row.side).collect();
        assert_eq!(sides, [1, 0, 0, 0, 2, 2, 2, 2]);
        assert_eq!(model.get_step_count(), 8);

        let code = || model.get_schedule().row_data(2).expect("a third row").code;
        let mut third = model.get_schedule().row_data(2).expect("a third row");
        third.code = "x".into();
        model.get_schedule().set_row_data(2, third);
        for position in 0..3 {
            push_page(&ui, &plan, &progress, position, "x");
            assert_eq!(code(), "x", "step {position}");
        }
        push_steps(&ui, &plan, &progress);
        assert_eq!(code(), "P2");

        push_page(&ui, &plan, &progress, 8, "x");
        assert_eq!(model.get_heading(), "");
    });
}

#[test]
fn the_orientation_is_no_note_of_the_cutter() {
    on_ui_thread(|| {
        let mut design = test_page::round();
        design.material.name = Some("Sapphire".to_owned());
        design.render_effects = StoneRenderEffects {
            c_axis_override_enabled: true,
            c_axis_tilt_deg: 40.0,
            c_axis_azimuth_deg: 90.0,
            ..StoneRenderEffects::default()
        };
        let mut plan = plan_of(&design);
        plan.steps[0].notes = "check meet here".into();
        let orientation = plan.orientation_note().expect("an axis is set");
        assert!(
            orientation.starts_with("Orient the rough so the crystal axis"),
            "{orientation}"
        );
        let progress = Progress::default();
        let ui = window_at(&plan, &progress, 0);
        let model = ui.global::<CuttingModeModel>();
        let texts = || (model.get_notes_text(), model.get_orientation_text());
        assert_eq!(
            texts(),
            ("check meet here".into(), orientation.as_str().into())
        );
        push_page(&ui, &plan, &progress, 1, "x");
        assert_eq!(texts(), (SharedString::new(), SharedString::new()));

        plan.steps[0].notes.clear();
        push_page(&ui, &plan, &progress, 0, "x");
        assert_eq!(
            texts(),
            (SharedString::new(), orientation.as_str().into())
        );
        clear_page(&ui);
        assert_eq!(texts(), (SharedString::new(), SharedString::new()));

        push_page(&ui, &plan_of(&test_page::round()), &progress, 0, "x");
        assert_eq!(model.get_orientation_text(), "");
    });
}

/// The round brilliant of a sapphire whose crystal axis leans 40 degrees.
fn sapphire() -> Design {
    let mut design = test_page::round();
    design.material.name = Some("Sapphire".to_owned());
    design.render_effects = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 40.0,
        c_axis_azimuth_deg: 90.0,
        ..StoneRenderEffects::default()
    };
    design
}

#[test]
fn the_first_page_pushes_the_number_of_the_index_mark() {
    on_ui_thread(|| {
        let plan = plan_of(&sapphire());
        let block = plan.orientation.as_ref().expect("an axis is set");
        let expected = AxisPicture::new(block);
        let progress = Progress::default();
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<CuttingModeModel>();
        let mark = || {
            (
                model.get_axis_shown(),
                model.get_axis_index_label(),
                model.get_axis_index_x(),
                model.get_axis_index_y(),
            )
        };
        let paths = || (model.get_axis_path(), model.get_axis_dots_path());
        let empty = (false, SharedString::new(), 0.0, 0.0);
        let no_paths = (SharedString::new(), SharedString::new());

        for position in [0, 1, 0] {
            push_page(&ui, &plan, &progress, position, "Round");
            if position == 0 {
                let (shown, label, x, y) = mark();
                assert!(shown);
                assert_eq!(label, "96");
                assert!((x - 0.25).abs() < 1e-6, "{x}");
                assert!((y - 10.0 / 190.0).abs() < 1e-6, "{y}");
                assert_eq!(
                    paths(),
                    (
                        expected.axis.as_str().into(),
                        expected.axis_dots.as_str().into()
                    )
                );
            } else {
                assert_eq!(mark(), empty);
                assert_eq!(paths(), no_paths);
            }
        }
        clear_page(&ui);
        assert_eq!(mark(), empty);
        assert_eq!(paths(), no_paths);

        push_page(&ui, &plan_of(&test_page::round()), &progress, 0, "Round");
        assert_eq!(mark(), empty);
    });
}

#[test]
fn the_page_gets_the_two_lines_apart() {
    on_ui_thread(|| {
        let plan = plan_of(&test_page::round());
        let key = plan.steps[0].key.clone();
        let mut progress = Progress::from_marks([(key, "0000000000000000".to_owned())]);
        let ui = window_at(&plan, &progress, 0);
        let model = ui.global::<CuttingModeModel>();
        let lines = || (model.get_progress_text(), model.get_changed_text());
        assert_eq!(
            lines(),
            (
                "0 of 8 steps done".into(),
                "1 step changed since you marked it".into()
            )
        );

        let changes = progress.toggle_done(&plan.steps[0]);
        apply(&mut progress, &changes);
        assert!(push_marks(&ui, &plan, &progress, 0));
        assert_eq!(lines(), ("1 of 8 steps done".into(), SharedString::new()));

        clear_page(&ui);
        assert_eq!(lines(), (SharedString::new(), SharedString::new()));
    });
}

#[test]
fn the_page_pushes_depth_and_mast_apart() {
    on_ui_thread(|| {
        let mut design = Design::concave_fixture();
        design.cheater_offsets_deg.insert(1, 1.5);
        let plan = plan_of(&design);
        let progress = Progress::default();
        let ui = MainWindow::new().expect("the window builds");
        let model = ui.global::<CuttingModeModel>();
        let facts = || {
            [
                ("depth", model.get_depth_text()),
                ("mast", model.get_mast_text()),
                ("cheater", model.get_cheater_text()),
                ("tool", model.get_tool_text()),
            ]
        };
        for (position, step) in plan.steps.iter().enumerate() {
            push_page(&ui, &plan, &progress, position, "x");
            for (label, value) in facts() {
                assert!(!value.to_lowercase().starts_with(label), "{label}: {value}");
            }
            let [depth, mast, _, tool] = facts().map(|(_, value)| !value.is_empty());
            let tooled = step.tool_line.is_some();
            assert_eq!((depth, mast, tool), (!tooled, !tooled, tooled), "{position}");
        }
        clear_page(&ui);
        for (label, value) in facts() {
            assert_eq!(value, "", "{label}");
        }
    });
}
