//! Tests of the model editing callbacks that need the window or its resources.
//!
//! The pure helpers and the history rules are tested in the editor crate.

use super::*;
use crate::{MainWindow, MessageModel, RoughPlanResult};
use crate::gui::{
    background::{Asked, Question},
    rough_plan::{
        editor_link::tests::memory_db,
        host::{close_planner_window, host_for_test},
        saved::fixtures::sample_layout,
        shape_worker::Measured,
    },
};
use pleochroma_cut_core::rough_plan::{BoxFace, RoughModel};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use slint::Model;
use std::sync::Arc;

const BLOCK: RoughBase = RoughBase::Block {
    x_mm: 10.0,
    y_mm: 8.0,
    z_mm: 6.0,
};

fn refused(asked: Asked) -> Submitted {
    Submitted::Refused {
        asked,
        error: "limit".to_string(),
    }
}

/// The history revision and the number an open under way compares.
fn marks(host: &Rc<Host>) -> (u64, u64) {
    let session = host.session.borrow();
    (session.history.revision, session.saved.open_seq)
}

const LARGE_BLOCK: RoughBase = RoughBase::Block {
    x_mm: 40.0,
    y_mm: 30.0,
    z_mm: 25.0,
};

const fn face_cut(depth_mm: f64) -> RoughCut {
    RoughCut::Face {
        normal: [0.0, 1.0, 0.0],
        depth_mm,
    }
}

const fn edge_cut(setbacks_mm: [f64; 2]) -> RoughCut {
    RoughCut::Edge {
        faces: [BoxFace::Top, BoxFace::Front],
        setbacks_mm,
    }
}

/// A planner over the large block with `cuts`, shown as one undo step.
fn planner_with(cuts: Vec<RoughCut>) -> (MainWindow, Rc<Host>) {
    let (main, host) = host_for_test(&memory_db());
    host.session
        .borrow_mut()
        .history
        .replace_model(RoughModel::new(LARGE_BLOCK, cuts));
    resync(&host, true);
    (main, host)
}

/// A face cut of depth 1 in row 0 and an edge cut in row 1.
fn planner_with_two_cuts() -> (MainWindow, Rc<Host>) {
    planner_with(vec![face_cut(1.0), edge_cut([3.0, 4.0])])
}

fn cuts_of(host: &Rc<Host>) -> Vec<RoughCut> {
    host.session.borrow().history.model.cuts.clone()
}

fn row_of(host: &Rc<Host>, index: usize) -> RoughCutRow {
    host.window
        .global::<RoughPlanModel>()
        .get_cuts()
        .row_data(index)
        .expect("the cut row")
}

fn bad_fields_of(host: &Rc<Host>) -> Vec<(usize, i32)> {
    host.session.borrow().bad_fields.keys().copied().collect()
}

fn assert_no_trailing_blank(row: &RoughCutRow) {
    for text in [
        &row.a,
        &row.b,
        &row.c,
        &row.azimuth,
        &row.elevation,
        &row.depth,
    ] {
        assert!(!text.ends_with(' '), "'{text}' ends with a blank");
    }
}

#[test]
fn a_text_that_is_no_number_leaves_the_cut_row_at_once() {
    on_ui_thread(|| {
        let (_main, host) = planner_with(vec![edge_cut([3.0, 4.0])]);

        cut_field_edited(&host, 0, 0, "abc");
        assert_eq!(
            row_of(&host, 0).error.as_str(),
            "Setback A must be a number in mm."
        );
        assert_eq!(bad_fields_of(&host), [(0, 0)]);

        cut_field_committed(&host, 0);
        let row = row_of(&host, 0);
        assert_eq!(row.a.as_str(), "3");
        assert_eq!(row.error.as_str(), "");
        assert_eq!(row.revision, 1);
        assert_no_trailing_blank(&row);
        assert_eq!(bad_fields_of(&host), []);
        pump(100);
        assert_eq!(row_of(&host, 0), row);

        cut_field_edited(&host, 0, 0, "abc");
        cut_field_committed(&host, 0);
        assert_eq!(row_of(&host, 0).revision, 2);

        cut_field_edited(&host, 0, 1, "5");
        cut_field_edited(&host, 0, 0, "abc");
        cut_field_committed(&host, 0);
        let row = row_of(&host, 0);
        assert_eq!((row.a.as_str(), row.b.as_str()), ("3", "5"));
        assert_eq!(row.revision, 3);
        assert_no_trailing_blank(&row);
        assert!(host.session.borrow_mut().history.undo_step());
        assert_eq!(cuts_of(&host), [edge_cut([3.0, 4.0])]);
        assert!(host.session.borrow_mut().history.redo_step());

        cut_field_edited(&host, 0, 0, "2.5");
        cut_field_committed(&host, 0);
        assert_eq!(row_of(&host, 0).revision, 3);
        assert_eq!(cuts_of(&host), [edge_cut([2.5, 5.0])]);
        assert!(host.session.borrow_mut().history.undo_step());
        assert_eq!(cuts_of(&host), [edge_cut([3.0, 5.0])]);
        assert!(host.session.borrow_mut().history.redo_step());

        let row = row_of(&host, 0);
        cut_field_committed(&host, 9);
        cut_field_committed(&host, -1);
        show_model_row(&host, 9);
        assert_eq!(row_of(&host, 0), row);
        assert_eq!(cuts_of(&host), [edge_cut([2.5, 5.0])]);
        close_planner_window();
    });
}

/// Undoes twice after a change that followed a typed depth of 3: first the change, then the
/// depth.
fn assert_two_steps(host: &Rc<Host>) {
    undo_shape(host);
    assert_eq!(cuts_of(host), [face_cut(3.0), edge_cut([3.0, 4.0])]);
    undo_shape(host);
    assert_eq!(cuts_of(host), [face_cut(1.0), edge_cut([3.0, 4.0])]);
}

/// Two cuts with the depth of the face cut typed as 3 and not committed.
fn planner_with_typed_depth() -> (MainWindow, Rc<Host>) {
    let (main, host) = planner_with_two_cuts();
    cut_field_edited(&host, 0, 5, "3");
    (main, host)
}

#[test]
fn a_typed_depth_and_a_change_of_the_list_are_two_undo_steps() {
    on_ui_thread(|| {
        let (_main, host) = planner_with_typed_depth();
        let base = host.session.borrow().history.model.base;
        add_committed_cut(&host, new_cut(&base, 2).expect("a face"));
        assert_eq!(cuts_of(&host).len(), 3);
        assert!(host.window.global::<RoughPlanModel>().get_can_undo());
        assert_two_steps(&host);
        close_planner_window();
    });
    on_ui_thread(|| {
        let (_main, host) = planner_with_typed_depth();
        let model = host.window.global::<RoughPlanModel>();
        model.set_selected_cut(1);
        remove_cut(&host, 1);
        assert_eq!(cuts_of(&host), [face_cut(3.0)]);
        assert_eq!(model.get_selected_cut(), selection_after_removal(1, 1));
        assert!(model.get_can_undo());
        assert_two_steps(&host);
        close_planner_window();
    });
    on_ui_thread(|| {
        let (_main, host) = planner_with_typed_depth();
        cut_faces_changed(&host, 1, 4);
        assert!(matches!(
            cuts_of(&host)[1],
            RoughCut::Edge {
                faces: [BoxFace::Bottom, BoxFace::Front],
                ..
            }
        ));
        assert_two_steps(&host);
        close_planner_window();
    });
    on_ui_thread(|| {
        let (_main, host) = planner_with_typed_depth();
        cut_faces_changed(&host, 0, 4);
        assert_eq!(cuts_of(&host), [face_cut(3.0), edge_cut([3.0, 4.0])]);
        undo_shape(&host);
        assert_eq!(cuts_of(&host), [face_cut(1.0), edge_cut([3.0, 4.0])]);
        close_planner_window();
    });
    on_ui_thread(|| {
        let (_main, host) = planner_with_typed_depth();
        remove_cut(&host, 9);
        remove_cut(&host, -1);
        assert_eq!(cuts_of(&host), [face_cut(3.0), edge_cut([3.0, 4.0])]);
        assert!(
            host.session
                .borrow()
                .history
                .model_differs_from_committed(),
            "the depth is still a live edit"
        );
        close_planner_window();
    });
}

#[test]
fn a_missing_cut_cannot_poison_later_edits_and_each_live_error_keeps_its_reason() {
    on_ui_thread(|| {
        let (_main, host) = planner_with(vec![]);
        cut_field_edited(&host, 0, 5, "not a depth");
        assert_eq!(bad_fields_of(&host), []);
        assert!(add_committed_cut(&host, face_cut(1.0)));

        cut_field_edited(&host, 0, 5, "not a depth");
        assert_eq!(settle_cut_fields(&host, None), Err("Cut 1: Depth must be a number in mm.".to_owned()));
        assert_eq!(row_of(&host, 0).error, "Depth must be a number in mm.");
        cut_field_edited(&host, 0, 3, "not an azimuth");
        assert_eq!(row_of(&host, 0).error, "Azimuth must be a number in degrees.");
        cut_field_edited(&host, 0, 3, "0");
        pump(100);
        assert_eq!(bad_fields_of(&host), [(0, 5)]);
        assert_eq!(row_of(&host, 0).error, "Depth must be a number in mm.");
        assert_eq!(settle_cut_fields(&host, None), Err("Cut 1: Depth must be a number in mm.".to_owned()));

        cut_field_edited(&host, 0, 5, "2");
        assert_eq!(row_of(&host, 0).error, "");
        assert_eq!(settle_cut_fields(&host, None), Ok(()));
        assert_eq!(cuts_of(&host), [face_cut(2.0)]);

        cut_field_edited(&host, 0, 5, "not a depth");
        remove_cut(&host, 0);
        assert_eq!(cuts_of(&host), [] as [RoughCut; 0]);
        assert_eq!(settle_cut_fields(&host, None), Ok(()));
        assert!(add_committed_cut(&host, face_cut(3.0)));
        close_planner_window();
    });
}

#[test]
fn a_bad_cut_text_stops_every_change_but_its_own_removal() {
    const REFUSAL: &str = "Cut 1: Depth must be a number in mm.";
    on_ui_thread(|| {
        let (_main, host) = planner_with_two_cuts();
        ComponentHandle::show(&host.window).expect("the planner shows");
        cut_field_edited(&host, 0, 5, "abc");
        assert_eq!(settle_cut_fields(&host, None), Err(REFUSAL.to_string()));

        let base = host.session.borrow().history.model.base;
        assert!(!add_committed_cut(&host, new_cut(&base, 2).expect("a face")));
        assert_eq!(cuts_of(&host).len(), 2);
        let messages = host.window.global::<MessageModel>();
        assert_eq!(messages.get_text().as_str(), REFUSAL);
        assert_eq!(messages.get_kind().as_str(), "error");
        assert!(!row_of(&host, 0).error.is_empty());
        assert_eq!(bad_fields_of(&host), [(0, 5)]);

        remove_cut(&host, 1);
        assert_eq!(cuts_of(&host).len(), 2);
        assert_eq!(messages.get_text().as_str(), REFUSAL);
        cut_faces_changed(&host, 1, 4);
        assert_eq!(cuts_of(&host), [face_cut(1.0), edge_cut([3.0, 4.0])]);

        remove_cut(&host, 0);
        assert_eq!(cuts_of(&host), [edge_cut([3.0, 4.0])]);
        assert_eq!(messages.get_text().as_str(), REFUSAL);
        close_planner_window();
    });
    on_ui_thread(|| {
        let (_main, host) = planner_with_two_cuts();
        cut_field_edited(&host, 0, 5, "abc");
        cut_field_edited(&host, 1, 0, "abc");
        let refusal = settle_cut_fields(&host, Some(0)).expect_err("row 2 holds a bad text");
        assert!(refusal.starts_with("Cut 2: "), "{refusal}");
        close_planner_window();
    });
    on_ui_thread(|| {
        let (_main, host) = planner_with_two_cuts();
        let model = host.window.global::<RoughPlanModel>();
        assert_eq!(settle_cut_fields(&host, None), Ok(()));
        // The model that was shown is the only step.
        assert!(host.session.borrow_mut().history.undo_step());
        assert_eq!(cuts_of(&host), [] as [pleochroma_cut_core::rough_plan::RoughCut; 0]);
        assert!(host.session.borrow_mut().history.redo_step());

        cut_field_edited(&host, 0, 5, "3");
        model.set_can_undo(false);
        assert_eq!(settle_cut_fields(&host, None), Ok(()));
        assert!(model.get_can_undo());
        assert!(host.session.borrow_mut().history.undo_step());
        assert_eq!(cuts_of(&host), [face_cut(1.0), edge_cut([3.0, 4.0])]);
        close_planner_window();
    });
}

#[test]
fn the_answers_of_a_submit_change_the_planner() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        install_base(&host, BLOCK);
        let model = host.window.global::<RoughPlanModel>();
        let question = Question::default();
        let measure = RoughModel::new(BLOCK, Vec::new())
            .measure()
            .expect("measures");
        {
            let mut session = host.session.borrow_mut();
            session.model_measure = Some(Measured {
                measure,
                asked: question.ask(),
            });
            session.model_mesh = Some(Arc::default());
            session.fit_pending = true;
        }
        model.set_model_text("x".into());

        // The model is the committed one: no open is retired.
        let (revision, open) = marks(&host);
        note_submitted(&host, Submitted::Sent);
        assert_eq!(marks(&host), (revision + 1, open));

        host.session.borrow_mut().history.model.base = RoughBase::Block {
            x_mm: 11.0,
            y_mm: 8.0,
            z_mm: 6.0,
        };
        let (revision, open) = marks(&host);
        note_submitted(&host, Submitted::Sent);
        assert_eq!(marks(&host), (revision + 1, open + 1));

        let (revision, open) = marks(&host);
        note_submitted(&host, Submitted::Repeat);
        assert_eq!(marks(&host), (revision, open));
        assert_eq!(model.get_model_text().as_str(), "x");

        let withdrawn = question.ask();
        let newest = question.ask();
        let (revision, _) = marks(&host);
        note_submitted(&host, refused(withdrawn));
        assert_eq!(marks(&host).0, revision + 1);
        assert_eq!(model.get_model_text().as_str(), "x");
        assert_eq!(model.get_model_error().as_str(), "");
        assert!(host.session.borrow().model_measure.is_some());

        a_wanted_refusal_clears_the_figures(&host, newest);

        host.session.borrow_mut().history.model = blank_model();
        after_change(&host);
        assert_eq!(model.get_model_error().as_str(), "");
        assert_eq!(model.get_model_text().as_str(), "");
        close_planner_window();
    });
}

fn a_wanted_refusal_clears_the_figures(host: &Rc<Host>, newest: Asked) {
    let model = host.window.global::<RoughPlanModel>();
    let (revision, _) = marks(host);
    note_submitted(host, refused(newest));
    assert_eq!(marks(host).0, revision + 1);
    assert_eq!(
        model.get_model_error().as_str(),
        "The rough could not be measured: the worker thread could not be created (limit). \
         Edit the model to try again."
    );
    assert_eq!(model.get_model_text().as_str(), "");
    {
        let session = host.session.borrow();
        assert!(session.model_measure.is_none());
        assert!(session.model_mesh.is_none());
        assert!(!session.fit_pending);
    }
    assert_eq!(model.get_step_done().row_data(0), Some(false));
}

#[test]
fn the_same_size_entered_again_asks_again() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        install_base(&host, BLOCK);
        note_submitted(&host, refused(Asked::always()));

        let before = host.shape.newest_asked();
        assert_eq!(commit_sizes(&host), Ok(()));
        assert!(!before.still_wanted(), "the model was asked for again");

        host.window
            .global::<RoughPlanModel>()
            .set_model_error("".into());
        let again = host.shape.newest_asked();
        assert_eq!(commit_sizes(&host), Ok(()));
        assert!(again.still_wanted(), "nothing was sent");
        close_planner_window();
    });
}

/// New Rough asks nothing: it is one undo step that leaves the layouts on screen alone, and
/// it is ignored while a plan runs.
#[test]
fn new_rough_asks_nothing_and_undo_brings_the_rough_back() {
    on_ui_thread(|| {
        let (_main, host) = planner_with(Vec::new());
        let model = host.window.global::<RoughPlanModel>();
        model.invoke_add_cut(2);
        assert_eq!(cuts_of(&host).len(), 1);
        {
            let mut session = host.session.borrow_mut();
            session.run.shown.layouts = vec![sample_layout()];
            session.run.results_unsaved = true;
        }
        model.set_results(ModelRc::new(VecModel::from(vec![RoughPlanResult::default()])));
        push_history_flags(&host);

        model.invoke_new_model();
        assert!(!model.get_confirm_replace_open());
        assert_eq!(model.get_results().row_count(), 1);
        assert_eq!(cuts_of(&host), [] as [pleochroma_cut_core::rough_plan::RoughCut; 0]);
        assert_eq!(model.get_rough_x().as_str(), "");

        model.invoke_undo_shape();
        assert_eq!(cuts_of(&host).len(), 1);
        assert_eq!(model.get_rough_x().as_str(), "40");

        model.set_running(true);
        model.invoke_new_model();
        assert_eq!(cuts_of(&host).len(), 1);
        assert_eq!(model.get_rough_x().as_str(), "40");
        close_planner_window();
    });
}

/// The Azimuth field's hint says what the azimuth does for each face the way
/// `cut_row` treats it. A vertical face (elevation 0) is turned by it and only a flat
/// top (elevation 90) ignores it, which is the fact `POLE_HINT` states for the row note.
#[test]
fn azimuth_hint_names_the_vertical_face_and_the_flat_top() {
    let list = include_str!("../../../../ui/components/rough_planner/cut_list.slint");
    let hint = list
        .lines()
        .find(|line| line.contains("The compass direction"))
        .unwrap_or_default();
    assert!(
        hint.contains("turns a vertical face (elevation 0)"),
        "{hint}"
    );
    assert!(hint.contains("flat top (elevation 90)"), "{hint}");
    assert!(!list.contains("a vertical face ignores its azimuth"));
    assert!(pleochroma_editor::rough_planner::cuts::POLE_HINT.contains("\u{b1}90"));
}
