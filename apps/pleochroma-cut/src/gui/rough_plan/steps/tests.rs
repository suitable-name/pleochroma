//! The step lines follow the window's own values and the changes of the session.

use super::*;
use crate::{
    RoughPlannerWindow,
    gui::rough_plan::{
        editor_link::tests::memory_db,
        host::{apply_choices, close_planner_window, host_for_test},
    },
};
use pleochroma_cut_core::rough_plan::{RoughModel, saved::fixtures::plain_block};
use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};
use pleochroma_editor::rough_planner::inputs::MaterialChoice;
use slint::{Model as _, ModelRc, VecModel};

/// The four texts of one list of the window.
fn four(list: &ModelRc<SharedString>) -> [String; 4] {
    std::array::from_fn(|at| {
        list.row_data(at)
            .map_or_default(|text| text.to_string())
    })
}

/// What the window shows.
fn shown(host: &Host) -> StepsView {
    let model = host.window.global::<RoughPlanModel>();
    let done = model.get_step_done();
    StepsView {
        done: std::array::from_fn(|at| done.row_data(at).unwrap_or_default()),
        summary: four(&model.get_step_summary()),
        error: four(&model.get_step_error()),
        subtitle: model.get_rough_subtitle().to_string(),
    }
}

/// Lets the window's handler run and holds the lines against those of the facts as they are.
fn follow(host: &Host) -> StepsView {
    pump(0);
    let lines = shown(host);
    let facts = collect(host).expect("the session is free");
    assert_eq!(lines, build(&facts));
    lines
}

#[test]
fn a_step_line_follows_its_value_without_a_timer() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        host.session.borrow_mut().history.model = plain_block();
        refresh(&host);
        let model = host.window.global::<RoughPlanModel>();
        assert!(follow(&host).done[0]);

        model.set_model_error("Too thin.".into());
        let lines = follow(&host);
        assert_eq!(lines.error[0], "Too thin.");
        assert!(!lines.done[0]);
        model.set_model_error("".into());
        model.set_mesh_busy_text("Reading".into());
        model.set_mesh_busy(true);
        assert!(!follow(&host).done[0]);
        model.set_mesh_busy(false);
        assert!(follow(&host).done[0]);

        model.set_axis_available(true);
        model.set_axis_set(true);
        model.set_axis_sentence("Along Z.".into());
        assert_eq!(follow(&host).summary[1], "Along Z.");
        model.set_axis_note("No axis.".into());
        model.set_axis_note_level(3);
        assert_eq!(follow(&host).error[1], "No axis.");
        model.set_axis_note_level(2);
        assert_eq!(follow(&host).error[1], "");

        let cuts = Rc::new(VecModel::from(vec![RoughCutRow::default(); 2]));
        model.set_cuts(ModelRc::new(Rc::clone(&cuts)));
        assert_eq!(follow(&host).error[2], "");
        cuts.set_row_data(
            1,
            RoughCutRow {
                error: "Not a number.".into(),
                ..RoughCutRow::default()
            },
        );
        assert_eq!(follow(&host).error[2], "Not a number.");
        cuts.set_row_data(1, RoughCutRow::default());
        assert_eq!(follow(&host).error[2], "");

        model.set_max_designs(3);
        model.set_max_stones(2);
        model.set_use_filter(true);
        for count in ["7", "8"] {
            model.set_filter_count_text(count.into());
            assert_eq!(
                follow(&host).summary[3],
                format!(
                    "Up to 3 designs \u{b7} up to 2 stones \u{b7} current filter, {count} designs"
                )
            );
        }
        close_planner_window();
    });
}

#[test]
fn the_scan_and_the_material_reach_the_lines() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        host.session.borrow_mut().history.model = RoughModel::new(
            RoughBase::Hull {
                id: 1,
                x_mm: 10.0,
                y_mm: 8.0,
                z_mm: 6.0,
            },
            Vec::new(),
        );
        refresh(&host);
        let findings = Rc::new(VecModel::from(vec![RoughFinding {
            level: 2,
            ..RoughFinding::default()
        }]));
        model.set_scan_file("a.obj".into());
        model.set_scan_findings(ModelRc::new(Rc::clone(&findings)));
        assert_eq!(follow(&host).summary[0], "Scan a.obj \u{b7} 1 note");
        findings.set_row_data(0, RoughFinding::default());
        assert_eq!(follow(&host).summary[0], "Scan a.obj");

        host.session.borrow_mut().history.model = plain_block();
        apply_choices(
            &host,
            vec![MaterialChoice {
                name: "Mine".to_owned(),
                specific_gravity: 3.0,
            }],
        );
        assert!(shown(&host).subtitle.starts_with("Mine block"));
        close_planner_window();
    });
}

#[test]
fn several_values_at_once_ask_once_and_a_held_session_leaves_the_lines() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        refresh(&host);
        pump(0);
        let model = host.window.global::<RoughPlanModel>();
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        model.on_step_inputs_changed(move || sink(()));

        model.set_max_designs(4);
        model.set_max_stones(5);
        model.set_model_error("Too thin.".into());
        pump(0);
        assert_eq!(calls.take().len(), 1);
        pump(2000);
        assert_eq!(calls.take().len(), 0);

        let before = shown(&host);
        let held = host.session.borrow_mut();
        refresh(&host);
        drop(held);
        assert_eq!(shown(&host), before);
        close_planner_window();
    });
}

#[test]
fn nothing_is_asked_before_the_step_lines_are_wired() {
    on_ui_thread(|| {
        let ui = RoughPlannerWindow::new().expect("a test planner");
        let model = ui.global::<RoughPlanModel>();
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        model.on_step_inputs_changed(move || sink(()));
        let row = RoughCutRow {
            error: "Not a number.".into(),
            ..RoughCutRow::default()
        };
        model.set_cuts(ModelRc::new(VecModel::from(vec![row])));
        pump(0);
        assert_eq!(calls.take().len(), 0);

        model.on_first_cut_error(|rows| first_cut_error(&tracked_rows(&rows)).into());
        model.on_open_findings(|rows| to_i32(open_findings(&tracked_rows(&rows))));
        model.set_steps_wired(true);
        pump(0);
        assert_eq!(calls.take().len(), 1);
    });
}

#[test]
fn the_two_lists_are_summed_up_by_their_rows() {
    let cut = |error: &str| RoughCutRow {
        error: error.into(),
        ..RoughCutRow::default()
    };
    let finding = |level: i32| RoughFinding {
        level,
        ..RoughFinding::default()
    };
    let cuts = |rows: Vec<RoughCutRow>| first_cut_error(&rows);
    let notes = |rows: Vec<RoughFinding>| open_findings(&rows);

    assert_eq!(cuts(Vec::new()), "");
    assert_eq!(cuts(vec![cut(""), cut("")]), "");
    assert_eq!(cuts(vec![cut(""), cut("First."), cut("Second.")]), "First.");
    assert_eq!(notes(Vec::new()), 0);
    assert_eq!(notes(vec![finding(0), finding(0)]), 0);
    assert_eq!(notes(vec![finding(0), finding(1), finding(3)]), 2);
}
