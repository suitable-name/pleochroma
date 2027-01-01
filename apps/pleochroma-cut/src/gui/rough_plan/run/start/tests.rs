//! Tests of the Plan button: what a plan is made of, the checks before and after the replace
//! question and the scan plan time limit.

use super::*;
use crate::{
    MainWindow,
    bridge::library::source::LibrarySource,
    gui::rough_plan::{
        editor_link::tests::memory_db,
        host::{close_planner_window, host_for_test},
        run::{DesignStatus, ShownPlan},
        saved::fixtures::sample_layout,
        test_host,
    },
    plan_limit::BAD_LIMIT_MESSAGE,
    settings::{SettingsPersister, WorkerSettings},
};
use pleochroma_cut_core::rough_plan::{
    PrimitivePose, PrimitiveShape, RoughBase, orientation::StoneChoice, primitive_mesh,
    shape::hull::SourceFrame,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::rough_planner::base::ImpossibleModel;
use std::cell::Cell;

/// The planner over an empty library with Quartz picked and a block of `x` x 30 x 25 mm typed
/// and committed.
fn planner_with_block(x: &str) -> (MainWindow, Rc<Host>) {
    let (main, host) = host_for_test(&memory_db());
    test_host::sapphire(&host);
    test_host::material(&host, "Quartz");
    test_host::block(&host, [x, "30", "25"]);
    (main, host)
}

#[test]
fn a_typed_axis_angle_is_the_one_that_is_planned() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        test_host::sapphire(&host);
        test_host::block(&host, ["40", "30", "25"]);
        test_host::axis(&host, 10.0, 0.0);
        let model = host.window.global::<RoughPlanModel>();
        model.set_axis_tilt("25".into());

        let ready = prepare(&host, None).expect("a plan can start");

        let planned = ready.job.job.model.orientation.expect("an axis");
        assert!((planned.axis.tilt_deg() - 25.0).abs() < 1e-9);
        assert_eq!(model.get_axis_tilt().as_str(), "25");
        assert_eq!(model.get_refused_field().as_str(), "");

        model.invoke_undo_shape();
        let tilt = host
            .session
            .borrow()
            .history
            .model
            .orientation
            .map(|axis| axis.axis.tilt_deg());
        assert!((tilt.expect("an axis") - 10.0).abs() < 1e-9);
        assert_eq!(model.get_axis_tilt().as_str(), "10");
        close_planner_window();
    });
}

/// A list of one layout, not yet saved.
fn unsaved_list() -> ShownPlan {
    ShownPlan {
        layouts: vec![sample_layout()],
        base: vec![sample_layout()],
        ..ShownPlan::default()
    }
}

/// Locks stone 0 of layout 0 with `reason`, as the stone menu does.
fn lock_first_stone(host: &Rc<Host>, reason: &str) {
    let mut session = host.session.borrow_mut();
    session.history.edit_overrides(|rules| {
        rules.set_stone_choice(
            0,
            0,
            StoneChoice {
                locked: true,
                reason: reason.into(),
                ..StoneChoice::default()
            },
        );
    });
    session.after_history();
}

#[test]
fn a_plan_is_made_of_what_is_on_screen_when_the_question_is_answered() {
    on_ui_thread(|| {
        let (_main, host) = planner_with_block("40");
        {
            let mut session = host.session.borrow_mut();
            session.run.shown = unsaved_list();
            session.run.results_unsaved = true;
        }
        let model = host.window.global::<RoughPlanModel>();
        model.set_selected_result(0);

        start_plan(&host);
        assert!(model.get_confirm_replace_open());
        assert!(!model.get_running());
        assert_eq!(model.get_error_text(), "");

        model.set_rough_x("20".into());
        model.invoke_base_field_committed();
        lock_first_stone(&host, "keep it");
        host.session.borrow_mut().history.source_frame = Some(SourceFrame::IDENTITY);
        let ready = ready_now(&host, None).expect("a plan can start");

        let gravity = host
            .session
            .borrow()
            .choices
            .iter()
            .find(|choice| choice.name == "Quartz")
            .expect("built in")
            .specific_gravity;
        assert_eq!(
            ready.job.job.model.base,
            RoughBase::Block {
                x_mm: 20.0,
                y_mm: 30.0,
                z_mm: 25.0,
            }
        );
        assert_eq!(ready.job.job.locked.len(), 1);
        assert_eq!(ready.job.job.locked[0].entry_id, 1);
        assert_eq!(ready.job.job.locked[0].carat, carat_weight(10.0, gravity));
        assert_eq!(ready.kept_reasons, ["keep it"]);
        assert_eq!(ready.job.source_frame, Some(SourceFrame::IDENTITY));
        assert!(matches!(ready.job.ids, IdSource::Library));
        assert!(ready.job.job.overrides.stones.is_empty());
        close_planner_window();
    });
}

/// What is wrong with a planner that cannot plan, and the message that says so.
type Fault = (fn(&Rc<Host>), &'static str);

#[test]
fn a_plan_that_cannot_start_says_why_before_and_after_the_question() {
    const LOCKED_GONE: &str =
        "A locked design is missing or changed. Unlock that stone before re-planning.";
    on_ui_thread(|| {
        let rows: [Fault; 4] = [
            (
                |host| {
                    host.session.borrow_mut().mesh_jobs.begin().expect("free");
                },
                BUSY_MESSAGE,
            ),
            (
                |host| {
                    *host.source.lock().expect("lock") =
                        LibrarySource::Remote(WorkerSettings::default());
                },
                REMOTE_MESSAGE,
            ),
            (
                |host| {
                    host.window
                        .global::<RoughPlanModel>()
                        .set_kerf_mm("x".into());
                },
                "Kerf",
            ),
            (
                |host| {
                    host.session.borrow_mut().run.shown = ShownPlan {
                        statuses: BTreeMap::from([(1, DesignStatus::Deleted)]),
                        ..unsaved_list()
                    };
                    lock_first_stone(host, "");
                    host.window
                        .global::<RoughPlanModel>()
                        .set_selected_result(0);
                },
                LOCKED_GONE,
            ),
        ];
        for (fault, expected) in rows {
            let (_main, host) = planner_with_block("40");
            let model = host.window.global::<RoughPlanModel>();
            fault(&host);

            let message = prepare(&host, None).err().expect(expected);
            assert!(message.contains(expected), "{message}");
            assert!(ready_now(&host, None).is_none(), "{expected}");
            assert_eq!(model.get_error_text(), message.as_str());
            start_plan(&host);
            assert!(!model.get_confirm_replace_open(), "{expected}");
            assert!(!model.get_running(), "{expected}");
            close_planner_window();
        }

        let (_main, host) = planner_with_block("40");
        let model = host.window.global::<RoughPlanModel>();
        model.set_running(true);
        assert!(ready_now(&host, None).is_none());
        assert_eq!(model.get_error_text(), "");
        start_plan(&host);
        assert!(!model.get_confirm_replace_open());
        assert!(model.get_running());
        close_planner_window();
    });
}

/// A plan waits while exclusion marks are being saved.
#[test]
fn a_plan_is_refused_while_exclusion_marks_are_saving() {
    assert_eq!(
        plan_blocked_by_saving(true),
        Some(crate::gui::rough_plan::exclusions::SAVING_MESSAGE)
    );
    assert_eq!(plan_blocked_by_saving(false), None);
}

#[test]
fn asking_for_more_time_changes_no_limit_before_the_plan_starts() {
    on_ui_thread(|| {
        let (_main, host) = planner_with_block("40");
        let sphere = primitive_mesh(
            PrimitiveShape::Sphere { radius_mm: 1.0 },
            PrimitivePose::at([20.0, 15.0, 12.0]),
        )
        .expect("a sphere builds");
        let with_sphere = host
            .session
            .borrow()
            .history
            .model
            .with_inclusions_added(&[sphere], 0.0)
            .expect("inside");
        host.session.borrow_mut().history.model = with_sphere;
        {
            let mut session = host.session.borrow_mut();
            session.run.shown = ShownPlan {
                stopped_at_limit: Some(120),
                ..unsaved_list()
            };
            session.run.results_unsaved = true;
        }
        let model = host.window.global::<RoughPlanModel>();
        model.set_time_limit_secs("500".into());

        plan_more_time(&host);
        assert!(model.get_confirm_replace_open());
        assert_eq!(model.get_time_limit_secs(), "500");
        assert_eq!(stored_limit_secs(), 120);
        answer_replace(&host, false);
        assert!(!model.get_confirm_replace_open());
        assert_eq!(model.get_time_limit_secs(), "500");

        let limit_of = |more_time| prepare(&host, more_time).map(|ready| ready.job.time_limit_secs);
        assert_eq!(limit_of(Some(240)), Ok(240));
        model.set_time_limit_secs("abc".into());
        assert_eq!(limit_of(Some(240)), Ok(240), "the field is not read");
        assert_eq!(
            prepare(&host, None).err().as_deref(),
            Some(BAD_LIMIT_MESSAGE)
        );

        model.set_error_text("".into());
        for stopped_at in [Some(86_400), None] {
            host.session.borrow_mut().run.shown.stopped_at_limit = stopped_at;
            plan_more_time(&host);
            assert!(!model.get_confirm_replace_open(), "{stopped_at:?}");
            assert_eq!(model.get_error_text(), "", "{stopped_at:?}");
        }

        model.set_running(true);
        host.session.borrow_mut().run.shown.stopped_at_limit = Some(120);
        plan_more_time(&host);
        assert!(!model.get_confirm_replace_open());
        close_planner_window();
    });
}

#[test]
fn the_limit_of_a_started_plan_is_kept() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (persister, _) =
            SettingsPersister::load(folder.path().join("settings.toml")).expect("loads");
        // The thread keeps a weak handle only, so the persister has to live to the end.
        let persister = Arc::new(persister);
        SettingsPersister::install_for_this_thread(&persister);
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        let look = || {
            (
                model.get_time_limit_secs().to_string(),
                stored_limit_secs(),
            )
        };

        model.set_time_limit_secs("120".into());
        keep_limit(&host, 240, false);
        assert_eq!(look(), ("120".to_string(), 120));
        keep_limit(&host, 240, true);
        assert_eq!(look(), ("240".to_string(), 240));
        model.set_time_limit_secs(" 240 ".into());
        keep_limit(&host, 240, true);
        assert_eq!(look(), (" 240 ".to_string(), 240));
        close_planner_window();
    });
}

/// An edit of the list under the question does not make the answer void.
#[test]
fn one_answer_is_enough_after_a_stone_was_changed() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        {
            let mut session = host.session.borrow_mut();
            session.run.shown.layouts = vec![sample_layout()];
            session.run.publish_revision(false, 1);
        }
        let ran = Rc::new(Cell::new(0));
        let counted = Rc::clone(&ran);
        guard_unsaved_results(&host, move |_| counted.set(counted.get() + 1));

        let revision = host.session.borrow().run.revision;
        lock_first_stone(&host, "");
        let model = host.window.global::<RoughPlanModel>();
        assert_ne!(host.session.borrow().run.revision, revision);
        assert!(model.get_confirm_replace_open());

        answer_replace(&host, true);
        assert_eq!(ran.get(), 1);
        assert!(!model.get_confirm_replace_open());
        assert!(host.session.borrow().run.pending.is_none());
        close_planner_window();
    });
}

fn settings(kerf_mm: f64, allowance_mm: f64) -> PlanSettings {
    PlanSettings {
        kerf_mm,
        allowance_mm,
        ..PlanSettings::default()
    }
}

#[test]
fn a_rough_thinner_than_one_kerf_and_both_allowances_is_refused_with_the_figures() {
    // Every figure is a sum of powers of two, so the arithmetic is exact:
    // 0.25 + 2 x 0.375 = 1.0 mm is needed.
    let ok = check_kerf_and_allowance(&settings(0.25, 0.375), [10.0, 1.0, 8.0]);
    assert_eq!(ok, Ok(()), "exactly as thick as needed is enough");

    let message = check_kerf_and_allowance(&settings(0.25, 0.375), [10.0, 0.5, 8.0])
        .expect_err("0.5 mm is too thin");
    assert!(message.contains("(0.25 mm)"), "kerf: {message}");
    assert!(message.contains("(0.75 mm)"), "both allowances: {message}");
    assert!(message.contains("1.00 mm"), "needed: {message}");
    assert!(message.contains("(0.50 mm)"), "smallest side: {message}");
}

#[test]
fn a_block_is_judged_by_its_smallest_side_whichever_axis_that_is() {
    let settings = settings(1.0, 1.0);
    for extents in [[2.9, 9.0, 9.0], [9.0, 2.9, 9.0], [9.0, 9.0, 2.9]] {
        assert!(check_kerf_and_allowance(&settings, extents).is_err());
    }
    assert_eq!(check_kerf_and_allowance(&settings, [3.0; 3]), Ok(()));
}

#[test]
fn the_limit_is_read_from_the_field_only_when_it_applies() {
    let bad = || Err(BAD_LIMIT_MESSAGE.to_string());
    let rows = [
        (true, "600", 120, Ok(600)),
        (true, "0", 120, Ok(0)),
        (true, " 45 ", 120, Ok(45)),
        (true, "abc", 120, bad()),
        (true, "", 120, bad()),
        (true, "86401", 120, parse_limit("86401")),
        (false, "abc", 120, Ok(120)),
        (false, "600", 45, Ok(45)),
    ];
    for (applies, field, stored, expected) in rows {
        assert_eq!(
            limit_from(applies, field, stored),
            expected,
            "{applies} {field:?} {stored}"
        );
    }
    assert!(parse_limit("86401").is_err());
}

#[test]
fn the_form_and_the_plan_agree_on_the_time_limit() {
    use crate::gui::rough_plan::obj_import::mesh_base_of;
    use pleochroma_cut_core::rough_plan::mesh_io::fixtures::C_SHAPE_OBJ;

    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        let block = RoughModel::new(
            RoughBase::Block {
                x_mm: 20.0,
                y_mm: 15.0,
                z_mm: 10.0,
            },
            Vec::new(),
        );
        let sphere = primitive_mesh(
            PrimitiveShape::Sphere { radius_mm: 1.0 },
            PrimitivePose::at([10.0, 7.5, 5.0]),
        )
        .expect("a sphere builds");
        let set_rough = |rough: RoughModel| host.session.borrow_mut().history.model = rough;
        let look = || (model.get_time_limit_applies(), read_time_limit(&host));

        set_rough(block.clone());
        push_limit_field(&host);
        model.set_time_limit_secs("abc".into());
        assert_eq!(look(), (false, Ok(120)), "a block");

        set_rough(
            block
                .with_inclusions_added(&[sphere], 0.0)
                .expect("the sphere is inside the block"),
        );
        crate::gui::rough_plan::axis::sync(&host);
        assert_eq!(
            look(),
            (true, Err(BAD_LIMIT_MESSAGE.to_string())),
            "a block with an inclusion"
        );

        model.set_time_limit_secs("600".into());
        assert_eq!(look(), (true, Ok(600)));
        model.set_time_limit_secs("0".into());
        assert_eq!(look(), (true, Ok(0)));

        set_rough(RoughModel::new(mesh_base_of(C_SHAPE_OBJ), Vec::new()));
        push_limit_field(&host);
        assert_eq!(look(), (true, Ok(0)), "a scan with a notch");

        set_rough(block);
        host.session.borrow_mut().run.shown.layouts = vec![sample_layout()];
        host.session.borrow_mut().history.overrides.set_stone_choice(
            0,
            0,
            StoneChoice {
                locked: true,
                ..StoneChoice::default()
            },
        );
        model.set_selected_result(0);
        push_limit_field(&host);
        assert_eq!(look(), (true, Ok(0)), "a block with a locked stone");

        model.set_selected_result(-1);
        push_limit_field(&host);
        assert_eq!(look(), (false, Ok(120)), "nothing selected");
        close_planner_window();
    });
}

/// The question stands for the list it names: an opening that is still being read is
/// dropped; without unsaved layouts nothing is asked and nothing dropped.
#[test]
fn asking_about_the_list_drops_a_plan_being_opened() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        let ran = Rc::new(Cell::new(0));
        let ask = || {
            let ran = Rc::clone(&ran);
            guard_unsaved_results(&host, move |_| ran.set(ran.get() + 1));
        };
        let open_seq = || host.session.borrow().saved.open_seq;

        let opening = open_seq();
        ask();
        assert_eq!((ran.get(), open_seq()), (1, opening), "nothing unsaved");
        assert!(!model.get_confirm_replace_open());

        {
            let mut session = host.session.borrow_mut();
            session.run.shown.layouts = vec![sample_layout(); 2];
            session.run.results_unsaved = true;
        }
        ask();
        assert_eq!((ran.get(), open_seq()), (1, opening + 1), "unsaved");
        assert!(model.get_confirm_replace_open());
        assert_eq!(model.get_confirm_replace_count(), 2);

        answer_replace(&host, false);
        assert_eq!(ran.get(), 1);
        assert!(!model.get_confirm_replace_open());
        assert!(host.session.borrow().run.pending.is_none());

        ask();
        answer_replace(&host, true);
        assert_eq!(ran.get(), 2);
        assert!(!model.get_confirm_replace_open());
        close_planner_window();
    });
}

/// The refusal of the worker thread ends the run like any other failure: nothing runs, the list
/// is back and the reason is on screen.
#[test]
fn a_plan_whose_thread_is_refused_gives_the_list_back() {
    use crate::{RoughPlanResult, harness_support::refuse_next_thread};

    on_ui_thread(|| {
        let (_main, host) = planner_with_block("40");
        {
            let mut session = host.session.borrow_mut();
            session.run.shown = ShownPlan {
                summary: "old".to_owned(),
                ..unsaved_list()
            };
            session.run.keep = vec![true];
            session.run.results_unsaved = false;
        }
        host.result_rows.set_vec(vec![RoughPlanResult {
            rank: 1,
            ..Default::default()
        }]);
        let model = host.window.global::<RoughPlanModel>();
        model.set_selected_result(0);
        model.set_selected_group(1);
        push_list_facts(&host);

        let fault = refuse_next_thread("rough-plan");
        start_plan(&host);
        let reached = fault.reached();

        assert!(reached);
        assert!(!model.get_running());
        assert_eq!(model.get_stage(), "");
        assert!(model.get_progress_fraction().abs() < f32::EPSILON);
        assert!(
            model
                .get_error_text()
                .starts_with("Could not start the planner: "),
            "{}",
            model.get_error_text()
        );
        assert_eq!(model.get_summary(), "old");
        assert_eq!(host.result_rows.row_count(), 1);
        assert_eq!(model.get_selected_group(), 1);
        assert!(host.plan_ticket.borrow().is_none());
        close_planner_window();
    });
}

/// A new plan takes the last layouts out of the list when it starts.
#[test]
fn a_new_run_empties_the_list() {
    on_ui_thread(|| {
        let (_main, host) = planner_with_block("40");
        test_host::layout(&host);

        clear_outputs(&host);

        assert_eq!(host.result_rows.row_count(), 0);
        assert!(host.window.global::<RoughPlanModel>().get_running());
        close_planner_window();
    });
}

/// A refused Plan marks its field and opens the place where it stands.
#[test]
fn the_field_that_stops_a_plan_is_marked_and_in_sight() {
    use crate::gui::rough_plan::{editing, obj_import::mesh_base_of};
    use pleochroma_cut_core::rough_plan::mesh_io::fixtures::C_SHAPE_OBJ;

    type Typed = fn(&RoughPlanModel<'_>);

    on_ui_thread(|| {
        let rows: [(Typed, bool, &str, i32, bool); 6] = [
            (|model| model.set_weighed_ct("-1".into()), false, "carat", 0, false),
            (|model| model.set_kerf_mm("x".into()), false, "kerf", 3, true),
            (|model| model.set_skin_mm("x".into()), false, "skin", 3, true),
            (|model| model.set_material_index(-1), false, "material", 0, false),
            (|model| model.set_time_limit_secs("x".into()), true, "time-limit", 3, false),
            (|model| model.set_time_limit_secs("x".into()), false, "", 2, false),
        ];
        for (typed, scan, field, step, losses) in rows {
            let (_main, host) = planner_with_block("40");
            if scan {
                editing::install_base(&host, mesh_base_of(C_SHAPE_OBJ));
            }
            let model = host.window.global::<RoughPlanModel>();
            model.set_open_step(2);
            model.set_losses_open(false);
            typed(&model);

            let refused = prepare(&host, None).err();

            assert_eq!(refused.is_none(), field.is_empty(), "{field}: {refused:?}");
            assert_eq!(model.get_refused_field().as_str(), field);
            assert_eq!(model.get_open_step(), step, "{field}");
            assert_eq!(model.get_losses_open(), losses, "{field}");
            if let Some(message) = refused {
                assert_eq!(model.get_refused_text().as_str(), message, "{field}");
            }
            close_planner_window();
        }

        let (_main, host) = planner_with_block("40");
        let model = host.window.global::<RoughPlanModel>();
        model.set_open_step(0);
        model.set_losses_open(false);
        model.set_rough_x("abc".into());
        model.invoke_base_field_committed();
        assert_eq!(model.get_refused_field().as_str(), "rough-x");
        assert_eq!(model.get_open_step(), 0);
        assert!(!model.get_losses_open());
        close_planner_window();
    });
}

/// A note under the tabs does not stay over the next run.
#[test]
fn a_new_run_clears_the_note_of_the_last_one() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        show_status(&host, "Planning cancelled.");

        clear_outputs(&host);

        assert_eq!(model.get_status_text(), "");
        assert!(model.get_running());
        assert_eq!(model.get_stage(), "Preparing...");
        close_planner_window();
    });
}

/// The rough the worker found no solid of is refused before anything else happens, and the red
/// line that says so goes with the next input.
#[test]
fn an_impossible_rough_is_refused_before_the_question() {
    use crate::gui::rough_plan::editing;

    const WHY: &str = "Nothing is left.";
    const OTHER: &str = "Could not start the planner: x";

    on_ui_thread(|| {
        let (_main, host) = planner_with_block("40");
        let model = host.window.global::<RoughPlanModel>();
        let judged = ImpossibleModel::new(host.session.borrow().history.model.clone(), WHY.into());
        host.session.borrow_mut().impossible = Some(judged.clone());
        let refused = |host: &Rc<Host>| read_request(host, None).err();

        assert_eq!(refused(&host).as_deref(), Some(WHY));

        for (line, left) in [(WHY, ""), (OTHER, OTHER)] {
            model.set_error_text(line.into());
            editing::after_change(&host);
            assert_eq!(model.get_error_text(), left, "{line}");
        }

        host.session.borrow_mut().impossible = None;
        model.set_error_text(WHY.into());
        editing::after_change(&host);
        assert_eq!(model.get_error_text(), WHY, "no memory, no message about it");

        host.session.borrow_mut().impossible = Some(judged);
        model.set_rough_x("42".into());
        model.invoke_base_field_committed();
        assert_ne!(refused(&host).as_deref(), Some(WHY));
        close_planner_window();
    });
}

/// Ctrl+Enter asks Rust for a plan whatever the window shows.
#[test]
fn ctrl_enter_always_asks_for_a_plan() {
    use crate::RoughPlannerWindow;
    use pleochroma_cut_ui_units::{Calls, keys};
    use slint::{ModelRc, SharedString, VecModel};

    on_ui_thread(|| {
        let window = RoughPlannerWindow::new().expect("the planner window builds");
        let model = window.global::<RoughPlanModel>();
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        model.on_plan(move || sink(()));
        let materials: Vec<SharedString> = vec!["Quartz (SG 2.65)".into()];
        let with_one = ModelRc::new(VecModel::from(materials));
        model.set_materials(with_one);

        let press = |state: &str| {
            keys(&window, "Ctrl+Return");
            assert_eq!(calls.take().len(), 1, "{state}");
        };
        press("fresh");
        model.set_model_error("Rough X must be a number in mm.".into());
        press("with a model error");
        model.set_mesh_busy(true);
        press("while a mesh is read");
        model.set_running(true);
        press("while a plan runs");
        model.set_materials(ModelRc::new(VecModel::<SharedString>::default()));
        press("without a material");
    });
}

#[test]
fn the_first_non_blank_message_wins_and_nothing_gives_an_empty_one() {
    assert_eq!(
        first_message(["Bad weight", "model", "check"]),
        "Bad weight"
    );
    assert_eq!(first_message(["", "  ", "check"]), "check");
    assert_eq!(first_message(["", "\t", " "]), "");
}
