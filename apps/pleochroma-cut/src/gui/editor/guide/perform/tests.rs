use super::*;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_cut_core::design::{ConcaveTier, ConcaveTool, ToolMotion};

fn world(serial: u64, step: i32, epoch: u64) -> RunScope {
    RunScope {
        serial,
        guide_id: "g".to_owned(),
        step,
        epoch: Some(epoch),
    }
}

/// A run acts only on the step, the document and the press it began
/// with; Back, another design, a newer press and a cancel each end it.
#[test]
fn a_lesson_names_the_reason_when_the_offset_is_refused() {
    on_ui_thread(|| {
        const REASON: &str = "The index offset must be a number of teeth.";
        let ui = MainWindow::new().expect("the window is built");
        crate::gui::messages::install(&ui);
        let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let log = std::rc::Rc::clone(&asked);
        ui.global::<EditorModel>()
            .on_commit_index_offset(move |text| {
                log.borrow_mut().push(text.to_string());
                slint::SharedString::default()
            });

        apply_gear_index_offset(&ui, "3");
        assert_eq!(asked.borrow().as_slice(), ["3"]);
        assert_eq!(ui.global::<crate::MessageModel>().get_text(), "");

        ui.global::<EditorModel>()
            .on_commit_index_offset(|_| REASON.into());
        apply_gear_index_offset(&ui, "x");
        let message = ui.global::<crate::MessageModel>();
        assert_eq!(message.get_text(), REASON);
        assert_eq!(message.get_kind(), "error");
    });
}

#[test]
fn a_run_ends_with_its_step_its_document_its_press_and_a_cancel() {
    let started = begin_run("g", 2, Some(7));
    let serial = started.serial;
    assert!(live(serial, Some(&world(serial, 2, 7))));
    assert!(!live(serial, Some(&world(serial, 1, 7))), "Back");
    assert!(!live(serial, Some(&world(serial, 2, 8))), "another design");
    assert!(!live(serial, None), "the guide was closed");

    let newer = begin_run("g", 2, Some(7));
    assert!(
        !live(serial, Some(&world(serial, 2, 7))),
        "a newer press supersedes the older run"
    );
    assert!(live(newer.serial, Some(&world(newer.serial, 2, 7))));

    cancel_run();
    assert!(
        !live(newer.serial, Some(&world(newer.serial, 2, 7))),
        "a cancelled run never acts again"
    );
}

/// An epoch that cannot be read does not stop a run, and a recipe
/// that makes the design does not follow the epoch it moves itself.
#[test]
fn only_a_recipe_that_makes_a_design_is_exempt_from_the_document_epoch() {
    let started = begin_run("g", 0, None);
    assert!(started.holds(Some(&world(started.serial, 0, 99))));
    assert!(replaces_document(&Perform::NewDesign {
        template_index: 0,
        spec: Box::new(pleochroma_editor::guide::lesson_start_spec(0)),
    }));
    assert!(!replaces_document(&Perform::solve()));
    cancel_run();
}

/// The pick recipe starts the mode once, clicks a ring when there is
/// one and stops when the learner left the mode it started (Escape must not re-arm it).
#[test]
fn the_pick_recipe_does_not_restart_a_mode_the_learner_left() {
    assert_eq!(pick_look(1, false, false, false), PickLook::Wait);
    assert_eq!(
        pick_look(PICK_SETTLE_POLLS, false, false, false),
        PickLook::Start
    );
    assert_eq!(pick_look(9, false, true, false), PickLook::Stop);
    assert_eq!(pick_look(9, true, true, false), PickLook::Wait);
    assert_eq!(pick_look(9, true, true, true), PickLook::Click);
    assert_eq!(
        pick_look(PICK_SETTLE_POLLS - 1, false, false, true),
        PickLook::Wait
    );
}

#[test]
fn solve_and_new_design_wait_for_results_while_immediate_edits_do_not() {
    assert!(waits_for_result(&Perform::NewDesign {
        template_index: 0,
        spec: Box::new(pleochroma_editor::guide::lesson_start_spec(0)),
    }));
    assert!(waits_for_result(&Perform::solve()));
    assert!(waits_for_result(
        &Perform::select("Table").then(Perform::solve())
    ));
    assert!(!waits_for_result(&Perform::undo()));
    assert!(!waits_for_result(&Perform::ViewMode(1)));
    assert!(!waits_for_result(&Perform::add_tier(
        "90", 2, "1", "G1", "0:12:96"
    )));
}

#[test]
fn compare_waits_for_the_baseline_table_in_a_sequence_too() {
    assert!(waits_for_result(&Perform::command(CMD_COMPARE)));
    assert!(waits_for_result(
        &Perform::select("Table").then(Perform::command(CMD_COMPARE))
    ));
    assert!(!starts_solve(&Perform::command(CMD_COMPARE)));
    assert!(!replaces_document(&Perform::command(CMD_COMPARE)));
}

#[test]
fn a_compare_at_the_wait_limit_completes_before_the_recipe_can_give_up() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let guide = ui.global::<GuideModel>();
        start_compare_wait(&guide);

        for _ in 1..SETTLE_TICKS {
            tick(&ui);
            assert!(guide.get_perform_busy());
            assert!(!guide.get_perform_failed());
            assert!(!guide.get_step_done());
        }

        // The goal evaluator reports the current step's own key when the result reaches it.
        guide.invoke_notify(guide.get_current().completion);
        assert!(guide.get_step_done());
        tick(&ui);
        assert!(!guide.get_perform_busy());
        assert!(!guide.get_perform_failed());
        assert!(RUNNING.peek(Option::is_none));
    });
}

#[test]
fn compare_without_a_result_gives_up_and_a_departed_step_stops_waiting() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let guide = ui.global::<GuideModel>();
        start_compare_wait(&guide);
        for _ in 0..SETTLE_TICKS {
            tick(&ui);
        }
        assert!(!guide.get_perform_busy());
        assert!(guide.get_perform_failed());
        assert!(!guide.get_step_done());

        start_compare_wait(&guide);
        guide.set_step_index(1);
        tick(&ui);
        assert!(!guide.get_perform_busy());
        assert!(!guide.get_perform_failed());
        assert!(RUNNING.peek(Option::is_none));
    });
}

pub(in crate::gui::editor) fn guide_compare_press<T>(ui: &MainWindow, press: impl FnOnce() -> T) -> T {
    start_compare_wait(&ui.global::<GuideModel>());
    compare_command::dispatch(ui, press)
}

pub(in crate::gui::editor) fn advance_compare_wait(ui: &MainWindow) {
    for _ in 0..=SETTLE_TICKS {
        tick(ui);
    }
}

pub(in crate::gui::editor) fn guide_compare_cancel(ui: &MainWindow) {
    cancel(ui);
}

fn start_compare_wait(guide: &GuideModel<'_>) {
    use pleochroma_editor::guide::{Goal, GuideStep, solving_events::COMPARE_OPENED};
    use slint::{ModelRc, VecModel};

    let step = GuideStep::new("Compare with the original", "")
        .goal(Goal::Event(COMPARE_OPENED.to_owned()), "the comparison opened")
        .perform(Perform::command(CMD_COMPARE));
    guide.set_steps(ModelRc::new(VecModel::from(vec![launch::step_data(0, &step)])));
    guide.set_guide_id("compare-wait-test".into());
    guide.invoke_begin();
    guide.set_perform_busy(true);
    begin_recipe("compare-wait-test", 0, None, &Perform::command(CMD_COMPARE));
}

#[test]
fn a_pick_waits_for_the_corner_rings_of_the_next_frame() {
    assert!(waits_for_result(&Perform::PickMeetCorner(
        "Table".to_owned()
    )));
    assert!(!starts_solve(&Perform::PickMeetCorner("Table".to_owned())));
}

#[test]
fn only_a_recipe_that_presses_solve_waits_for_a_running_solve() {
    assert!(starts_solve(&Perform::solve()));
    assert!(starts_solve(
        &Perform::select("Table").then(Perform::solve())
    ));
    assert!(!starts_solve(&Perform::undo()));
    assert!(!starts_solve(&Perform::ViewMode(1)));
}

#[test]
fn next_accepts_a_fresh_or_clean_concave_form_but_keeps_an_unsaved_draft() {
    assert_eq!(concave_draft_ready("", "blank"), Ok(()));
    assert_eq!(concave_draft_ready("Wheel", "Wheel"), Ok(()));
    for (loaded, draft) in [("blank", "new disc"), ("Wheel", "edited note")] {
        assert_eq!(
            concave_draft_ready(loaded, draft),
            Err("Save or discard the concave tier you are editing first.".into())
        );
    }
}

#[test]
fn a_concave_tier_fills_the_inspectors_draft_with_the_forms_own_text() {
    let tier = ConcaveTier {
        name: "Groove".to_owned(),
        angle_deg: -42.0,
        indices: vec![0.0, 24.0, 48.0, 72.0],
        instructions: String::new(),
        tool: ConcaveTool::Cylinder,
        tool_azimuth_deg: 0.0,
        displacement: [0.0; 3],
        diameter_ratio: 0.25,
        tool_angle_deg: None,
        motion: ToolMotion::Reciprocating,
    };
    let data = concave_form_data(concave_tier_form_fields(&tier));
    assert_eq!(data.name.as_str(), "Groove");
    assert_eq!(data.tool.as_str(), "CYL");
    assert!(data.reciprocating);
    // Saved as the form saves it, the draft makes the same tier back.
    let fields = ConcaveTierFormFields {
        name: data.name.to_string(),
        angle_deg: data.angle_deg.to_string(),
        indices: data.indices.to_string(),
        instructions: data.instructions.to_string(),
        tool: data.tool.to_string(),
        tool_azimuth_deg: data.tool_azimuth_deg.to_string(),
        x: data.x.to_string(),
        y: data.y.to_string(),
        z: data.z.to_string(),
        diameter_ratio: data.diameter_ratio.to_string(),
        tool_angle_deg: data.tool_angle_deg.to_string(),
        reciprocating: data.reciprocating,
    };
    let parsed =
        pleochroma_editor::loading::parse_concave_tier_form(&fields, 96).expect("the draft parses");
    assert_eq!(parsed, tier);
}

#[test]
fn request_numbers_move_on_and_never_start_again() {
    let scope = begin_run("g", 0, None);
    release();
    crate::gui::window_local::release_all();
    assert!(SERIAL.get() > scope.serial);
    assert!(RUNNING.peek(Option::is_none));
}

/// A refused width stops the lesson step with its sentence.
#[test]
fn a_lesson_step_stops_when_the_width_is_refused() {
    use std::{cell::RefCell, rc::Rc};

    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;

    use crate::{EditorModel, MainWindow};

    const REFUSAL: &str = "Girdle width must be a positive, finite number.";
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let answer = Rc::new(RefCell::new(String::new()));
        let asked = Rc::new(RefCell::new(Vec::new()));
        let (said, seen) = (Rc::clone(&answer), Rc::clone(&asked));
        ui.global::<EditorModel>().on_commit_stone_width(move |text| {
            seen.borrow_mut().push(text.to_string());
            said.borrow().as_str().into()
        });
        assert_eq!(apply_yield(&ui, 6.5), Ok(()));
        REFUSAL.clone_into(&mut answer.borrow_mut());
        assert_eq!(apply_yield(&ui, 6.5), Err(REFUSAL.to_owned()));
        assert_eq!(*asked.borrow(), ["6.5", "6.5"]);
    });
}

#[test]
fn a_recipe_reports_the_refusal_of_its_annotation() {
    use std::{cell::Cell, rc::Rc};

    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

    use crate::{EditorModel, MainWindow};

    const GONE: &str = "The tier is not in the design any more.";
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<EditorModel>();
        let identities = vec![SharedString::from("A"), SharedString::from("B")];
        model.set_tier_form_identities(ModelRc::new(VecModel::from(identities)));
        let answer = Rc::new(Cell::new(""));
        let notes = Calls::<(String, String)>::default();
        let offsets = Calls::<(String, String)>::default();
        let (sink, said) = (notes.sink(), Rc::clone(&answer));
        model.on_commit_tier_note(move |id, text| {
            sink((id.to_string(), text.to_string()));
            said.get().into()
        });
        let (sink, said) = (offsets.sink(), Rc::clone(&answer));
        model.on_commit_tier_cheater(move |id, text| {
            sink((id.to_string(), text.to_string()));
            said.get().into()
        });
        let call = |id: &str, text: &str| (id.to_owned(), text.to_owned());

        assert_eq!(commit_tier_text(&ui, 1, "x", false), Ok(()));
        assert_eq!(notes.take(), [call("B", "x")]);
        answer.set("No.");
        assert_eq!(commit_tier_text(&ui, 1, "x", false), Err("No.".to_owned()));
        answer.set("");
        drop(notes.take());
        assert_eq!(commit_tier_text(&ui, 1, "0.5", true), Ok(()));
        assert_eq!(offsets.take(), [call("B", "0.5")]);
        for row in [9, -1] {
            assert_eq!(commit_tier_text(&ui, row, "x", false), Err(GONE.to_owned()));
        }
        assert!(notes.take().is_empty() && offsets.take().is_empty());
    });
}

#[test]
fn release_restores_the_default_tick_limit() {
    assert_eq!(TickLimit::default().0, QUICK_TICKS);
    TICK_LIMIT.set(TickLimit(50));
    crate::gui::window_local::release_all();
    assert_eq!(TICK_LIMIT.peek(|limit| limit.0), QUICK_TICKS);
}
