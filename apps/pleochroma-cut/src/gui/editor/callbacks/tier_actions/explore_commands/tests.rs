//! Tests of the manual Design Paths commands: the pure helpers and the rules of the Add press.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};

use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle as _;

use super::{
    evaluate::{split_done_text, split_texts},
    open::{builder_row, design_unchanged},
    probe::{ProbeAnswer, land_probe},
    facts::{
        angle_floor, ceil_tenth, floor_sentence, floor_text, make_unique, merge_reach_text,
        read_angle, same_teeth, tooth_text,
    },
    setup::setup_explore_command_callbacks,
    types::{
        ANGLE_NOT_A_NUMBER, CONCAVE_TIER_TEXT, Command, Inputs, NO_TIER_TEXT, Outcome, Refusal,
        Verdict, start_inputs,
    },
    update::{Press, PressOutcome, add_still_applies, apply_now, press_add},
    window::{
        BaseKey, PROBE_SERIAL, SESSION, Session, clear_window, design_is, material_of,
        read_inputs, release_window_state, services,
    },
    types::{Choices, Ready, STALE_TEXT, UpdateJob},
    worker::UpdateWorker,
};
use pleochroma_cut_core::explore::BaseAnalysis;
use std::{sync::mpsc, time::Duration};
use crate::{
    MainWindow, PathBuilderModel, TypedDrafts,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            callbacks::test_window::{TestWindow, round_brilliant},
            loading::parse_new_design_form,
            state::EditorState,
        },
        solid_preview::preview_state::{NullSink, SolidLastSolved, SolidPreviewState},
    },
};
use pleochroma_cut_core::{
    explore::moves::{merge::MERGE_MAX_ANGLE_GAP_DEG, split::split_index_sets},
    optics_hints::SAFE_MARGIN_DEG,
};

mod builder_window;
mod press;
mod split_angle;

#[test]
fn the_merge_limit_is_written_from_the_constant() {
    assert_eq!(merge_reach_text(), "2.5\u{b0}");
    assert_eq!(
        merge_reach_text(),
        format!("{MERGE_MAX_ANGLE_GAP_DEG}\u{b0}")
    );
}

#[test]
fn the_window_keeps_the_merge_limit_when_a_command_ends() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window builds");
        setup_explore_command_callbacks(
            &ui,
            &Rc::new(RefCell::new(EditorState::fresh())),
            &Arc::new(Mutex::new(RenderContext::default())),
            &SolidPreviewState::new(Arc::new(NullSink)),
            &SolidLastSolved::default(),
        );
        let model = ui.global::<PathBuilderModel>();
        assert_eq!(model.get_builder_merge_reach(), "2.5\u{b0}");
        model.set_builder_title("x".into());
        clear_window(&model);
        assert_eq!(model.get_builder_merge_reach(), "2.5\u{b0}");
        assert_eq!(model.get_builder_title(), "");
        super::window::release_window_state();
        crate::gui::window_local::release_all();
    });
}

#[test]
fn an_open_answer_checks_whether_it_is_still_wanted() {
    use super::{open::{OpenAnswer, open_answer}, types::OpenResult};
    use crate::gui::background::Lost;

    assert!(matches!(open_answer(5, 4, Ok(OpenResult::Unreadable)), OpenAnswer::Stale));
    assert!(matches!(open_answer(5, 4, Err(Lost::Panicked)), OpenAnswer::Stale));
    let OpenAnswer::Lost(why) = open_answer(5, 5, Err(Lost::Panicked)) else {
        panic!("the current loss must be reported");
    };
    assert_eq!(why, "The command could not start: the work stopped because of an internal error.");
    assert!(matches!(
        open_answer(5, 5, Ok(OpenResult::Unreadable)),
        OpenAnswer::Ready(OpenResult::Unreadable)
    ));
}

#[test]
fn commands_round_trip_through_their_codes() {
    for command in [
        Command::Culet,
        Command::Break,
        Command::Split,
        Command::Merge,
    ] {
        assert_eq!(Command::from_code(command.code()), Some(command));
    }
    assert_eq!(Command::from_code(0), None);
    assert_eq!(Command::from_code(5), None);
}

fn inputs(angle: &str) -> Inputs {
    Inputs {
        index_set: 0,
        side: 0,
        teeth: 1,
        angle_text: angle.to_owned(),
        meet: 0,
        partner: 0,
    }
}

/// Add pressed on A while A builds, then the window edited to B, commits neither A nor B; the
/// press is spent, and the answer says what became of it.
#[test]
fn add_pressed_on_a_does_not_commit_b() {
    let (a, b) = (inputs("40"), inputs("41"));
    let table = [
        (Some(&a), true, &b, &b, PressOutcome::Dropped),
        (Some(&a), true, &a, &b, PressOutcome::Dropped),
        (Some(&a), false, &a, &a, PressOutcome::Refused),
        (Some(&a), false, &b, &b, PressOutcome::Refused),
        (Some(&a), true, &a, &a, PressOutcome::Commit),
        (None, true, &a, &a, PressOutcome::None),
        (None, false, &a, &a, PressOutcome::None),
    ];
    for (row, (pressed_on, ready, finished, held_now, expected)) in table.into_iter().enumerate() {
        let mut pressed = pressed_on.cloned();
        let outcome = add_still_applies(&mut pressed, ready, finished, held_now);
        assert_eq!(outcome, expected, "row {row}");
        assert!(pressed.is_none(), "row {row}: the press is spent");
    }
}

/// The material of `design` once it names Diamond (the placeholder names none, and a selection
/// that cannot be resolved is refused, not traced as diamond).
fn named_material(
    design: &pleochroma_cut_core::Design,
) -> pleochroma::optics::materials::GemMaterial {
    let mut named = design.clone();
    named.material.name = Some(pleochroma::optics::materials::GemMaterial::diamond().name);
    material_of(&named, &[], None).expect("Diamond is in the catalog")
}

/// An analysis kept for one document is not reused for another
/// document at the same generation number, nor for the same document at another generation.
#[test]
fn a_kept_analysis_is_keyed_by_document_and_generation() {
    let first = EditorState::fresh();
    let second = EditorState::fresh();
    let material = named_material(&first.design);
    let key = |state: &EditorState, generation: u64| BaseKey {
        epoch: Arc::clone(state.document_epoch()),
        generation,
        material: material.clone(),
    };
    assert!(key(&first, 3).matches(&key(&first, 3)));
    assert!(
        !key(&first, 3).matches(&key(&second, 3)),
        "another document"
    );
    assert!(
        !key(&first, 3).matches(&key(&first, 4)),
        "another generation"
    );
}

/// A material edit outside the design (a custom material) changes the
/// resolved material, so the kept analysis of the same document and generation is not reused.
#[test]
fn a_kept_analysis_is_keyed_by_the_resolved_material() {
    let state = EditorState::fresh();
    let material = named_material(&state.design);
    let mut other = material.clone();
    other.dispersion = pleochroma::optics::dispersion::DispersionModel::Cauchy {
        a: 1.9,
        b: 0.0,
        c: 0.0,
    };
    let key = |material: &pleochroma::optics::materials::GemMaterial| BaseKey {
        epoch: Arc::clone(state.document_epoch()),
        generation: 3,
        material: material.clone(),
    };
    assert!(key(&material).matches(&key(&material)));
    assert!(!key(&material).matches(&key(&other)), "another material");
}

/// A material that cannot be
/// resolved is refused with the catalog's sentence, not traced as diamond.
#[test]
fn an_unresolvable_material_is_refused_not_traced_as_diamond() {
    let mut design = EditorState::fresh().design.clone();
    design.material.name = Some("No Such Gem 9000".to_owned());
    let refused = material_of(&design, &[], None).expect_err("the name is not in the library");
    assert!(refused.contains("No Such Gem 9000"), "{refused}");
    assert!(refused.contains("not in the library"), "{refused}");
}

/// The key and the analysis cross threads (`upgrade_in_event_loop`
/// closures), so the document epoch must be `Send + Sync`.
#[test]
fn the_document_epoch_and_the_key_cross_threads() {
    fn crosses<T: Send + Sync>() {}
    crosses::<crate::gui::editor::native_io::recovery::DocumentEpoch>();
    crosses::<BaseKey>();
}

/// "Block A, click Add, type B, release A" commits neither. The press is
/// remembered for A (the stone of A is not ready), typing B leaves it bound to A, A finishing while
/// the window holds B commits nothing and spends the press, and B finishing commits nothing
/// either.
#[test]
fn block_a_add_type_b_release_a_commits_nothing() {
    let (a, b) = (inputs("40"), inputs("41"));
    let mut wants_apply = None;
    assert_eq!(press_add(None, &a, &mut wants_apply), Press::Wait);
    assert_eq!(wants_apply.as_ref(), Some(&a), "the press is bound to A");
    assert_eq!(
        add_still_applies(&mut wants_apply, true, &a, &b),
        PressOutcome::Dropped,
        "A done, B typed"
    );
    assert!(wants_apply.is_none());
    assert_eq!(
        add_still_applies(&mut wants_apply, true, &b, &b),
        PressOutcome::None,
        "B done, no press left"
    );
    assert_eq!(
        press_add(Some(&b), &b, &mut wants_apply),
        Press::Commit,
        "a fresh press on B"
    );
}

const WAIT: Duration = Duration::from_secs(10);

/// A job of Add Culet Facets whose angle field reads `angle`.
fn update_job(base: &Arc<BaseAnalysis>, angle: &str) -> UpdateJob {
    UpdateJob {
        base: Arc::clone(base),
        choices: Arc::new(Choices::none()),
        command: Command::Culet,
        tier: 0,
        wanted: inputs(angle),
        previous: inputs(angle),
    }
}

fn base_analysis() -> Arc<BaseAnalysis> {
    let design = template_design();
    let analysis = BaseAnalysis::build(&design, &named_material(&design), None);
    Arc::new(analysis.expect("the stone reads"))
}

/// The window's worker keeps the newest request only, and closing the
/// window drops the waiting one, keeps the running one from being delivered and ends the
/// worker.
#[test]
fn the_worker_takes_the_latest_request_and_closing_cancels_it() {
    let base = base_analysis();
    let (started_tx, started) = mpsc::channel();
    let (open, gate) = mpsc::channel::<()>();
    let (delivered_tx, delivered) = mpsc::channel();
    let worker = UpdateWorker::with_build(
        move |job| {
            let _ = started_tx.send(job.wanted.angle_text.clone());
            if job.wanted.angle_text == "40" {
                let _ = gate.recv_timeout(WAIT);
            }
            Outcome::blank(&job.wanted)
        },
        move |serial, _| {
            let _ = delivered_tx.send(serial);
        },
    );
    assert!(worker.post(1, update_job(&base, "40")));
    assert_eq!(started.recv_timeout(WAIT).as_deref(), Ok("40"));
    assert!(worker.post(2, update_job(&base, "41")));
    assert!(worker.post(3, update_job(&base, "42")));
    open.send(()).expect("the first build waits");
    assert_eq!(
        started.recv_timeout(WAIT).as_deref(),
        Ok("42"),
        "the waiting one was replaced"
    );
    assert_eq!(delivered.recv_timeout(WAIT), Ok(3), "the overtaken one is not delivered");

    assert!(worker.post(4, update_job(&base, "40")));
    assert_eq!(started.recv_timeout(WAIT).as_deref(), Ok("40"));
    assert!(worker.post(5, update_job(&base, "43")));
    drop(worker);
    open.send(()).expect("the build of the closed window waits");
    assert_eq!(
        delivered.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    assert!(started.try_recv().is_err(), "the waiting request was dropped");
}

/// A build that panics is answered as a refusal with its own serial and
/// the worker goes on with the next request.
#[test]
fn a_panicking_build_is_reported_and_the_worker_serves_the_next_request() {
    let base = base_analysis();
    let (delivered_tx, delivered) = mpsc::channel();
    let worker = UpdateWorker::with_build(
        |job| {
            assert!(job.wanted.angle_text != "1", "the build panics");
            Outcome::blank(&job.wanted)
        },
        move |serial, outcome| {
            let _ = delivered_tx.send((serial, outcome));
        },
    );
    assert!(worker.post(1, update_job(&base, "1")));
    let (serial, outcome) = delivered.recv_timeout(WAIT).expect("the failure is delivered");
    assert_eq!(serial, 1);
    assert_eq!(outcome.inputs, inputs("1"));
    let Verdict::Refused(refusal) = outcome.verdict else {
        panic!("a failed build is a refusal");
    };
    assert_eq!(
        refusal.text,
        "The stone could not be built. Change a value and try again."
    );
    assert!(worker.post(2, update_job(&base, "2")));
    let (serial, outcome) = delivered.recv_timeout(WAIT).expect("the next build");
    assert_eq!((serial, outcome.inputs), (2, inputs("2")));
}

#[test]
fn a_refused_thread_is_asked_for_again_by_the_next_request() {
    let base = base_analysis();
    let (delivered_tx, delivered) = mpsc::channel();
    let worker = UpdateWorker::with_build(
        |job| Outcome::blank(&job.wanted),
        move |serial, _| {
            let _ = delivered_tx.send(serial);
        },
    );
    let fault = crate::harness_support::refuse_next_thread("manual-paths-update");
    assert!(!worker.post(1, update_job(&base, "40")));
    assert!(fault.reached());
    assert!(worker.post(2, update_job(&base, "40")));
    assert_eq!(delivered.recv_timeout(WAIT), Ok(2));
}

/// A design with tiers of its own: the worked example's form (96 teeth, 8-fold, mirror) seeded
/// from the first template. The startup placeholder (`EditorState::fresh`) has no tier at all.
fn template_design() -> pleochroma_cut_core::Design {
    let preform = pleochroma_cut_core::PreformSpec::cylinder(96, 1.5, 1.0, 1.5);
    let spec = parse_new_design_form(96, preform, "8", true, 0).expect("the form parses");
    let design = EditorState::fresh_from_template(spec, 1)
        .expect("the spec is usable")
        .design
        .clone();
    assert!(!design.tiers.is_empty(), "the template seeds tiers");
    design
}

/// Puts the session of an open "Split Tier" window into the thread's slot.
fn session_with(wants_apply: Option<Inputs>) {
    SESSION.set(Some(Session {
        command: Command::Split,
        tier: 0,
        design_id: EditorState::fresh().current_design_id(),
        base: base_analysis(),
        choices: Arc::new(Choices::none()),
        shown: inputs("40"),
        ready: None,
        wants_apply,
        worker: None,
    }));
}

/// A wired window whose session holds a ready stone for the inputs the window holds: the round
/// brilliant with the pavilion mains at -41.5 degrees.
fn window_with_ready_stone() -> TestWindow {
    let w = TestWindow::on(round_brilliant());
    setup_explore_command_callbacks(
        &w.ui,
        &w.state,
        &w.render_ctx,
        &w.preview_state,
        &w.solid_last_solved,
    );
    let mut design = w.state.borrow().design.clone();
    design.tiers[5].angle_deg = -41.5;
    session_with(None);
    let held = read_inputs(&w.ui.global::<PathBuilderModel>());
    let design_id = w.state.borrow().current_design_id();
    let ready = Ready {
        design,
        history_label: "Split P1".to_owned(),
        done_text: "Done.".to_owned(),
    };
    SESSION.with_mut(|slot| {
        if let Some(session) = slot.as_mut() {
            session.design_id = design_id;
            session.ready = Some((held, ready));
        }
    });
    w
}

#[test]
fn add_closes_a_window_whose_design_was_settled_away() {
    on_ui_thread(|| {
        let w = window_with_ready_stone();
        let open = || SESSION.with(Option::is_some);
        let pavilion = |w: &TestWindow| w.state.borrow().design.tiers[5].angle_deg;

        // A refused typed text: the window stays and nothing is cut.
        w.answer_settle(2);
        apply_now(&w.ui);
        assert!(open());
        assert_eq!(w.state.borrow().history_position(), 0);
        assert!((pavilion(&w) + 41.0).abs() < 1e-9);

        // A waiting edit moves the design: the window closes and only that edit is in it.
        let state = Rc::clone(&w.state);
        let done = std::cell::Cell::new(false);
        w.ui.global::<TypedDrafts>().on_settle(move || {
            if !done.replace(true) {
                state
                    .borrow_mut()
                    .apply(pleochroma_cut_core::Edit::SetTierNote {
                        index: 0,
                        note: Some("n".into()),
                    })
                    .expect("the note applies");
            }
            0
        });
        apply_now(&w.ui);
        assert_eq!(w.message().0, STALE_TEXT);
        assert!(!open());
        assert_eq!(w.state.borrow().history_position(), 1);
        assert!((pavilion(&w) + 41.0).abs() < 1e-9);

        // Nothing waiting: the stone is cut as one step.
        let w = window_with_ready_stone();
        apply_now(&w.ui);
        assert_eq!(w.message().1, "success");
        assert_eq!(w.state.borrow().history_position(), 1);
        assert!((pavilion(&w) + 41.5).abs() < 1e-9);
        assert!(!open());

        super::window::release_window_state();
        crate::gui::window_local::release_all();
    });
}

#[test]
fn an_edit_and_its_undo_leave_the_window_usable() {
    on_ui_thread(|| {
        let w = window_with_ready_stone();
        let services = services().expect("the callbacks are wired");
        let pavilion = || w.state.borrow().design.tiers[5].angle_deg;
        let id = w.state.borrow().current_design_id();
        w.state
            .borrow_mut()
            .apply(note_edit())
            .expect("the note applies");
        assert!(w.state.borrow_mut().undo().expect("the note undoes").is_some());

        assert!(design_unchanged(&w.ui, &services, &id));
        apply_now(&w.ui);
        assert!((pavilion() + 41.5).abs() < 1e-9);
        assert_eq!(w.message(), ("Done.".to_owned(), "success".to_owned()));
        assert!(!SESSION.with(Option::is_some));
        assert!(w.state.borrow_mut().undo().expect("the split undoes").is_some());
        assert!((pavilion() + 41.0).abs() < 1e-9);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn another_design_still_closes_the_window() {
    on_ui_thread(|| {
        for change_angle in [false, true] {
            let w = window_with_ready_stone();
            let services = services().expect("the callbacks are wired");
            let id = w.state.borrow().current_design_id();
            let edit = if change_angle {
                let mut tier = w.state.borrow().design.tiers[2].clone();
                tier.angle_deg = 36.0;
                pleochroma_cut_core::Edit::ModifyTier { index: 2, tier }
            } else {
                note_edit()
            };
            w.state.borrow_mut().apply(edit).expect("the edit applies");

            apply_now(&w.ui);
            assert_eq!(w.message(), (STALE_TEXT.to_owned(), "info".to_owned()));
            assert!(!SESSION.with(Option::is_some));
            let state = w.state.borrow();
            assert!((state.design.tiers[5].angle_deg + 41.0).abs() < 1e-9);
            assert_eq!(state.design.tier_note(0).is_some(), !change_angle);
            drop(state);
            let _held = w.state.borrow_mut();
            assert!(!design_is(&services, &id), "the state is in use");
        }
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_probe_answer_counts_for_the_design_it_was_asked_for() {
    on_ui_thread(|| {
        let w = window_with_ready_stone();
        let model = w.ui.global::<PathBuilderModel>();
        let id = || w.state.borrow().current_design_id();
        let land = |design_id, older: u64| {
            model.set_builder_probe_tier(-1);
            let serial = PROBE_SERIAL.load(Ordering::SeqCst) - older;
            let answer = ProbeAnswer {
                serial,
                tier: 5,
                partners: 2,
                design_id,
                key: None,
                base: None,
            };
            land_probe(&w.ui, &answer);
            (
                model.get_builder_probe_tier(),
                model.get_builder_probe_partners(),
            )
        };
        release_window_state();

        let asked = id();
        w.state
            .borrow_mut()
            .apply(note_edit())
            .expect("the note applies");
        assert!(w.state.borrow_mut().undo().expect("the note undoes").is_some());
        assert_eq!(land(asked, 0), (5, 2));

        let asked = id();
        w.state
            .borrow_mut()
            .apply(note_edit())
            .expect("the note applies");
        assert_eq!(land(asked, 0), (-1, 2), "another design");
        assert_eq!(land(id(), 1), (-1, 2), "an older question");

        crate::gui::window_local::release_all();
        assert_eq!(land(id(), 0), (-1, 2), "no services");
    });
}

fn note_edit() -> pleochroma_cut_core::Edit {
    pleochroma_cut_core::Edit::SetTierNote {
        index: 0,
        note: Some("n".into()),
    }
}

/// The note under a split and its toast agree on how many tiers survive,
/// for every offset of every tier of a design.
#[test]
fn a_split_note_and_its_toast_name_the_same_tiers() {
    let design = template_design();
    let mut checked = 0;
    for tier in 0..design.tiers.len() {
        for teeth in 1..=3 {
            let Some((_, second)) = split_index_sets(&design, tier, teeth) else {
                continue;
            };
            let (note, (_, done)) = split_texts(&design, tier, teeth, "P1");
            let two = second.is_some();
            assert_eq!(note.contains("becomes two tiers"), two, "{note}");
            assert_eq!(done.contains("into two tiers"), two, "{done}");
            assert_eq!(done.contains("stays one tier"), !two, "{done}");
            assert_eq!(
                crate::harness_effects::judges::paths::split_adds(&note),
                Ok(usize::from(two)),
                "{note}"
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "the design has a tier to split");
}

/// A split whose second set did not survive says one tier.
#[test]
fn a_split_that_leaves_one_tier_does_not_report_two() {
    assert!(split_done_text("P1", 2).contains("into two tiers"));
    let one = split_done_text("P1", 1);
    assert!(one.contains("stays one tier") && !one.contains("two tiers"));
}

#[test]
fn only_split_and_merge_need_a_tier() {
    assert!(!Command::Culet.needs_tier());
    assert!(!Command::Break.needs_tier());
    assert!(Command::Split.needs_tier());
    assert!(Command::Merge.needs_tier());
}

#[test]
fn titles_name_the_tier_once_it_is_known() {
    assert_eq!(Command::Split.title(Some("P1")), "Split P1");
    assert_eq!(Command::Split.title(None), "Split Tier");
    assert_eq!(Command::Merge.title(Some("P1")), "Merge P1 with");
    assert_eq!(Command::Culet.title(Some("P1")), "Add Culet Facets");
}

#[test]
fn angles_are_numbers_or_sums_between_zero_and_ninety() {
    assert_eq!(read_angle(" 38.5 "), Some(38.5));
    for (text, value) in [
        (" 38.5 ", 38.5),
        ("41,5", 41.5),
        ("41.5+0.3", 41.8),
        ("41,5 + 0,25", 41.75),
        ("0.001", 0.001),
        ("89.999", 89.999),
    ] {
        let read = read_angle(text).expect(text);
        assert!((read - value).abs() < 1e-9, "{text}: {read}");
    }
    for text in [
        "0", "-40", "90", "90,0", "89.9+0.1", "1,234.5", "=P1-2", "", "  ", "abc", "nan", "inf",
    ] {
        assert_eq!(read_angle(text), None, "{text:?}");
    }
    assert_eq!(
        ANGLE_NOT_A_NUMBER,
        "Type the angle in degrees, above 0\u{b0} and below 90\u{b0}."
    );
}

#[test]
fn a_printed_minimum_is_rounded_up() {
    assert!((ceil_tenth(36.21) - 36.3).abs() < 1e-9);
    assert!((ceil_tenth(36.3) - 36.3).abs() < 1e-9);
}

#[test]
fn the_floor_sentence_names_the_margin_it_was_worked_out_with() {
    let two = "A pavilion facet must be at least 36.3\u{b0}, 2\u{b0} above the critical angle.";
    assert_eq!(floor_sentence(36.21, 2.0), two);
    assert_eq!(floor_sentence(36.3, 2.0), two);
    assert_eq!(
        floor_sentence(36.71, 2.5),
        "A pavilion facet must be at least 36.8\u{b0}, 2.5\u{b0} above the critical angle."
    );

    let design = split_angle::brilliant_with_main_at(-41.0);
    let base = BaseAnalysis::build(&design, &named_material(&design), None).expect("solves");
    assert_eq!(
        floor_text(&base),
        floor_sentence(angle_floor(&base), SAFE_MARGIN_DEG)
    );
}

#[test]
fn teeth_print_without_noise() {
    assert_eq!(tooth_text(16.0), "16");
    assert_eq!(tooth_text(16.000_000_1), "16");
    assert_eq!(tooth_text(3.5), "3.50");
}

#[test]
fn repeated_labels_get_their_numbers() {
    let labels = vec![
        "P1 corner".to_owned(),
        "P2 corner".to_owned(),
        "P1 corner".to_owned(),
    ];
    assert_eq!(
        make_unique(labels),
        vec!["P1 corner (1)", "P2 corner", "P1 corner (2)"]
    );
}

#[test]
fn index_sets_compare_by_their_teeth() {
    assert!(same_teeth(&[0.0, 16.0, 32.0], &[32.0, 0.0, 16.0]));
    assert!(!same_teeth(&[0.0, 16.0], &[0.0, 17.0]));
    assert!(!same_teeth(&[0.0], &[0.0, 16.0]));
}

#[test]
fn a_new_corner_keeps_the_choice_but_not_the_inputs() {
    let one = start_inputs("38.00".to_owned(), 1);
    let mut other = one.clone();
    other.meet = 2;
    assert!(one.same_choice(&other));
    other.angle_text = "39.00".to_owned();
    assert!(!one.same_choice(&other));
}

#[test]
fn a_refusal_of_the_angle_is_marked_as_one() {
    assert!(Refusal::angle(ANGLE_NOT_A_NUMBER).on_angle);
    assert!(!Refusal::general(NO_TIER_TEXT).on_angle);
    assert!(!Refusal::general(NO_TIER_TEXT).not_applicable);
}

#[test]
fn a_concave_row_is_named_as_the_reason() {
    let design = pleochroma_cut_core::Design::concave_fixture();
    let flat = design.tiers.len();
    let all = flat + design.concave_tiers.len();
    let row = |at: usize| builder_row(&design, i32::try_from(at).expect("a small row"));
    assert_eq!(row(0), Ok(0));
    assert_eq!(row(flat - 1), Ok(flat - 1));
    assert_eq!(row(flat), Err(CONCAVE_TIER_TEXT));
    assert_eq!(row(all - 1), Err(CONCAVE_TIER_TEXT));
    assert_eq!(row(all), Err(NO_TIER_TEXT));
    assert_eq!(builder_row(&design, -1), Err(NO_TIER_TEXT));
}

#[test]
fn the_first_angle_of_a_blank_window_is_empty() {
    let inputs = start_inputs(String::new(), 1);
    let outcome = Outcome::blank(&inputs);
    assert_eq!(outcome.index_labels, [] as [String; 0]);
    assert!(!outcome.meets_enabled);
    assert!(matches!(outcome.verdict, Verdict::Refused(_)));
}

#[test]
fn request_numbers_move_on_and_never_start_again() {
    use super::window::{PROBE_SERIAL, SERIAL, release_window_state};
    use std::sync::atomic::Ordering;

    let serial = SERIAL.load(Ordering::SeqCst);
    let probe_serial = PROBE_SERIAL.load(Ordering::SeqCst);
    release_window_state();
    crate::gui::window_local::release_all();
    assert!(SERIAL.load(Ordering::SeqCst) > serial);
    assert!(PROBE_SERIAL.load(Ordering::SeqCst) > probe_serial);
}
