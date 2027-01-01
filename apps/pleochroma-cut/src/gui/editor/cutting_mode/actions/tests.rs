use super::*;
use crate::{
    CmChip, MessageModel,
    gui::{
        editor::{
            cutting_mode::{Watch, io::Actions, test_page},
            state::EditorState,
        },
        window_local::release_all,
    },
};
use pleochroma_cut_core::{ConstraintTier, Edit};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::cutting_mode::build_plan;
use slint::Model;
use std::{cell::RefCell, rc::Rc};

/// A press of `mark` on the step with key `t1`.
fn on_t1(mark: Mark) -> Press {
    Press::Mark {
        step: "t1".to_owned(),
        mark,
    }
}

/// A tick of index `n` of step `t1`.
fn tick(n: usize) -> Press {
    on_t1(Mark::Index(format!("t1#{n}")))
}

/// The steps of the standard round brilliant.
fn plan() -> CuttingPlan {
    let design = test_page::round();
    let solved = design.solve().expect("every tier is pinned");
    build_plan(&design, &solved, &[]).expect("a plan")
}

/// A session with steps, a design and position 0, without a window.
fn session() -> Session {
    Session {
        plan: Some(plan()),
        watch: Some(Watch {
            uuid: "design".to_owned(),
            generation: 0,
            epoch: 0,
        }),
        ..Session::default()
    }
}

/// The press `intent` makes on step `position` of `session`.
fn bound_in(session: &Session, intent: Intent, position: usize) -> Press {
    let plan = session.plan.as_ref().expect("the session has steps");
    bind(intent, plan, position).expect("the press binds")
}

/// What the window does with the answer of a stored write.
fn answer(session: &mut Session, pending: &Pending) {
    assert!(session.actions.complete(pending.token));
    apply(session, pending);
}

#[test]
fn a_lost_action_names_what_failed_and_frees_the_page() {
    on_ui_thread(|| {
        release_all();
        let (ui, _state) = test_page::open_page(test_page::round());
        crate::gui::messages::install(&ui);
        let model = ui.global::<CuttingModeModel>();
        let messages = ui.global::<MessageModel>();
        let page = || {
            (
                model.get_done_count(),
                model.get_chips().iter().collect::<Vec<_>>(),
            )
        };
        let before = page();
        let begin = || with_session(|session| session.actions.begin());
        let queue = || with_session(|session| session.actions.queue(on_t1(Mark::ToggleDone)));
        let queued = || with_session(|session| session.actions.take_queued());

        for (what, lost, sentence) in [
            (
                "Your mark could not be saved",
                Lost::NotStarted("no threads left".into()),
                "Your mark could not be saved: the worker thread could not be created (no threads left).",
            ),
            (
                "Your cutting progress could not be reset",
                Lost::Panicked,
                "Your cutting progress could not be reset: the work stopped because of an internal error.",
            ),
        ] {
            let token = begin().expect("nothing is in flight");
            queue();
            lost_action(&ui, token, what, &lost);
            assert_eq!(messages.get_text(), sentence);
            assert_eq!(messages.get_kind(), "error");
            assert_eq!(queued(), None);
            assert!(begin().is_some(), "the page is free again");
            with_session(|session| session.actions.invalidate());
            assert_eq!(page(), before);
        }

        let token = begin().expect("nothing is in flight");
        queue();
        lost_action(&ui, token + 1, "Old", &Lost::Panicked);
        assert_eq!(
            messages.get_text(),
            "Old: the work stopped because of an internal error."
        );
        assert!(with_session(|session| session.actions.complete(token)));
        assert_eq!(queued(), Some(on_t1(Mark::ToggleDone)));

        release_all();
        submit(&ui, Job::Clear { uuid: "x".into() }, |_, _| {
            panic!("nobody asked")
        });
        assert!(with_session(|session| session.worker.is_none()));
        release_all();
    });
}

/// "Mark done and next" moves on only from the step it was pressed on. A step taken while the
/// write was in flight is not moved a second time, and a last step has no next one.
#[test]
fn mark_done_and_next_moves_on_only_from_the_step_it_started_on() {
    assert_eq!(landing(Then::NextStep, 3, 3, Some(4)), 4);
    assert_eq!(
        landing(Then::NextStep, 3, 5, Some(6)),
        5,
        "the page moved meanwhile"
    );
    assert_eq!(
        landing(Then::NextStep, 7, 7, None),
        7,
        "the last step stays"
    );
    assert_eq!(landing(Then::Stay, 3, 3, Some(4)), 3);
}

/// A press made while a write is in flight is kept. Every one runs in the order it was pressed,
/// a reset replaces the marks waiting before it, and rebuilt steps empty the queue.
#[test]
fn every_press_during_a_write_runs_in_its_order() {
    let mut actions = Actions::default();
    let token = actions.begin().expect("nothing in flight");
    assert!(actions.begin().is_none(), "the press must be queued");
    let presses = [
        on_t1(Mark::ToggleDone),
        tick(1),
        tick(2),
        tick(2),
        on_t1(Mark::DoneAndNext),
    ];
    for press in &presses {
        actions.queue(press.clone());
    }
    assert!(actions.complete(token));
    for press in presses {
        assert_eq!(actions.take_queued(), Some(press));
    }
    assert_eq!(actions.take_queued(), None);

    for press in [on_t1(Mark::ToggleDone), tick(0), Press::Reset, tick(3)] {
        actions.queue(press);
    }
    assert_eq!(actions.take_queued(), Some(Press::Reset), "a reset cancels the marks before it");
    assert_eq!(actions.take_queued(), Some(tick(3)), "a press after it waits behind it");
    assert_eq!(actions.take_queued(), None);

    actions.queue(on_t1(Mark::ToggleDone));
    actions.invalidate();
    assert_eq!(
        actions.take_queued(),
        None,
        "rebuilt steps drop what waited on the old ones"
    );
}

/// Ticks add up in the marks: merging two of them would lose one.
#[test]
fn two_ticks_behind_a_write_are_two_changes() {
    let plan = plan();
    let step = &plan.steps[1];
    for (chips, ticked) in [([0, 1, 2], [true, true, true]), ([0, 1, 1], [true, false, false])] {
        let mut progress = Progress::default();
        for chip in chips {
            let Some(Press::Mark { mark, .. }) = bind(Intent::Chip(chip), &plan, 1) else {
                panic!("chip {chip} binds");
            };
            let (changes, _) = decide(&mark, step, &progress);
            progress.apply(&changes);
        }
        let seen = [0, 1, 2].map(|chip| progress.chip_ticked(step, chip));
        assert_eq!(seen, ticked, "{chips:?}");
        assert_eq!(progress.done_count(&plan.steps), 0);
    }
}

/// A press is tied to its step when it is made, and decided against that step only.
#[test]
fn a_kept_press_marks_the_step_it_was_pressed_on() {
    let plan = plan();
    let step = &plan.steps[0];
    let on_step = |mark| {
        Some(Press::Mark {
            step: step.key.clone(),
            mark,
        })
    };
    let index = |n: usize| Mark::Index(step.indices[n].key.clone());
    for (intent, position, expected) in [
        (Intent::ToggleDone, 0, on_step(Mark::ToggleDone)),
        (Intent::MarkDoneNext, 0, on_step(Mark::DoneAndNext)),
        (Intent::Chip(3), 0, on_step(index(3))),
        (Intent::Chip(15), 0, on_step(index(15))),
        (Intent::Chip(16), 0, None),
        (Intent::Chip(0), 3, None),
        (Intent::ToggleDone, 8, None),
        (Intent::Reset, 8, Some(Press::Reset)),
    ] {
        assert_eq!(bind(intent, &plan, position), expected, "{intent:?} at {position}");
    }

    let mut progress = Progress::default();
    let (changes, then) = decide(&index(3), step, &progress);
    assert!(
        matches!(changes.as_slice(), [MarkChange::Mark { key, .. }] if *key == step.indices[3].key)
    );
    assert_eq!(then, Then::Stay);

    let (changes, then) = decide(&Mark::DoneAndNext, step, &progress);
    assert!(matches!(changes.as_slice(), [MarkChange::Mark { key, .. }] if *key == step.key));
    assert_eq!(then, Then::NextStep);
    progress.apply(&changes);
    let (again, then) = decide(&Mark::DoneAndNext, step, &progress);
    assert_eq!(again.len(), 0, "a step already done has nothing to store");
    assert_eq!(then, Then::NextStep);

    let (undone, then) = decide(&Mark::ToggleDone, step, &progress);
    assert_ne!(undone, [] as [pleochroma_editor::cutting_mode::progress::MarkChange; 0]);
    assert!(undone.iter().all(|change| matches!(change, MarkChange::Unmark { .. })));
    assert_eq!(then, Then::Stay);

    let (unknown, then) = decide(&Mark::Index("t99#1".to_owned()), step, &progress);
    assert_eq!(unknown.len(), 0);
    assert_eq!(then, Then::Stay);
}

/// A tick that waited lands on its own step after the page went on.
#[test]
fn stepping_during_a_write_does_not_move_a_mark() {
    let mut s = session();
    let chip = |s: &Session, n| bound_in(s, Intent::Chip(n), 0);
    let press = chip(&s, 0);
    let Started::Store(first) = start(&mut s, press) else {
        panic!("the first tick is stored");
    };
    let press = chip(&s, 1);
    assert!(matches!(start(&mut s, press), Started::Kept));
    s.position = 1;
    answer(&mut s, &first);
    let next = s.actions.take_queued().expect("the second tick waited");
    let Started::Store(second) = start(&mut s, next) else {
        panic!("the second tick is stored");
    };
    assert_eq!(second.started_at, 0);
    answer(&mut s, &second);

    let plan = s.plan.as_ref().expect("steps");
    assert!(s.progress.chip_ticked(&plan.steps[0], 0));
    assert!(s.progress.chip_ticked(&plan.steps[0], 1));
    let other = &plan.steps[1];
    assert!((0..other.indices.len()).all(|chip| !s.progress.chip_ticked(other, chip)));
    assert_eq!(s.position, 1);
    assert_eq!(s.actions.take_queued(), None);
}

/// Repeated presses of the done button on one page are one mark and one step forward.
#[test]
fn pressing_done_again_while_waiting_marks_one_step() {
    let mut s = session();
    let done = bound_in(&s, Intent::MarkDoneNext, 0);
    let Started::Store(first) = start(&mut s, done.clone()) else {
        panic!("the first press is stored");
    };
    assert!(matches!(start(&mut s, done.clone()), Started::Kept));
    assert!(matches!(start(&mut s, done), Started::Kept));
    answer(&mut s, &first);
    assert_eq!(s.position, 1);

    let mut moves = 0;
    while let Some(next) = s.actions.take_queued() {
        let Started::Move(pending) = start(&mut s, next) else {
            panic!("a done step has nothing to store");
        };
        answer(&mut s, &pending);
        moves += 1;
    }
    assert_eq!(moves, 2);
    let plan = s.plan.as_ref().expect("steps");
    assert_eq!(s.progress.done_count(&plan.steps), 1);
    assert_eq!(s.position, 1);
}

/// The other answers of `start` leave the queue free.
#[test]
fn a_press_without_its_step_starts_nothing() {
    let toggle = |s: &Session| bound_in(s, Intent::ToggleDone, 0);
    let gone = Press::Mark {
        step: "t99".to_owned(),
        mark: Mark::ToggleDone,
    };
    let mut s = session();
    assert!(matches!(start(&mut s, gone), Started::Nothing));
    assert!(s.actions.begin().is_some());

    let mut s = session();
    let press = toggle(&s);
    s.plan = None;
    assert!(matches!(start(&mut s, press), Started::Nothing));
    assert!(s.actions.begin().is_some());

    let mut s = session();
    let press = toggle(&s);
    s.watch = None;
    assert!(matches!(start(&mut s, press), Started::Nothing));
    assert!(s.actions.begin().is_some());

    let mut s = session();
    let Started::Clear { uuid, .. } = start(&mut s, Press::Reset) else {
        panic!("a reset of an open design clears it");
    };
    assert_eq!(uuid, "design");
    assert!(s.actions.begin().is_none());

    let mut s = session();
    s.watch = None;
    assert!(matches!(start(&mut s, Press::Reset), Started::Nothing));
    assert!(s.actions.begin().is_some());

    let mut s = session();
    let first = toggle(&s);
    let second = bound_in(&s, Intent::Chip(0), 0);
    let token = s.actions.begin().expect("nothing is in flight");
    s.actions.queue(first.clone());
    s.actions.queue(second.clone());
    assert_eq!(s.actions.take_queued(), None, "a write is in flight");
    assert!(s.actions.complete(token));
    assert_eq!(s.actions.take_queued(), Some(first));
    assert_eq!(s.actions.take_queued(), Some(second));
}

/// The press `intent` makes on step `position` of the open page.
fn bound(intent: Intent, position: usize) -> Press {
    with_session(|session| bound_in(session, intent, position))
}

/// Starts `press` on the open page: the write it asks for.
fn begun(press: Press) -> Pending {
    match with_session(|session| start(session, press)) {
        Started::Store(pending) => pending,
        _ => panic!("the press stores something"),
    }
}

/// The step, the state of the first schedule row and the number of done steps on the page.
fn shown(ui: &MainWindow) -> (i32, i32, i32) {
    let model = ui.global::<CuttingModeModel>();
    let first = model.get_schedule().row_data(0).map_or(-1, |row| row.state);
    (model.get_step_index(), first, model.get_done_count())
}

/// The chips of the page.
fn chips_shown(ui: &MainWindow) -> Vec<CmChip> {
    ui.global::<CuttingModeModel>().get_chips().iter().collect()
}

/// The message on screen, with its kind.
fn said(ui: &MainWindow) -> (String, String) {
    let messages = ui.global::<MessageModel>();
    (messages.get_text().to_string(), messages.get_kind().to_string())
}

fn expect_said(ui: &MainWindow, text: &str, kind: &str) {
    assert_eq!(said(ui), (text.to_owned(), kind.to_owned()));
}

/// Stored marks, a refused mark and a late answer.
fn marks_reach_the_page(ui: &MainWindow) {
    let pending = begun(bound(Intent::MarkDoneNext, 0));
    marked(ui, &pending, Ok(Done::Saved));
    assert_eq!(shown(ui), (1, 1, 1));

    let chips = chips_shown(ui);
    let pending = begun(bound(Intent::Chip(0), 0));
    marked(ui, &pending, Ok(Done::Saved));
    assert_eq!(shown(ui), (1, 0, 0), "one tick taken back opens the step");
    assert_eq!(chips_shown(ui), chips);

    let pending = begun(bound(Intent::ToggleDone, 1));
    marked(
        ui,
        &pending,
        Ok(Done::Failed {
            error: "disk full".to_owned(),
            stored: Ok(Progress::default()),
        }),
    );
    expect_said(ui, "Could not save your cutting progress: disk full", "error");
    assert_eq!(shown(ui).2, 0);

    let pending = begun(bound(Intent::ToggleDone, 1));
    with_session(|session| session.actions.invalidate());
    let before = (shown(ui), chips_shown(ui));
    marked(ui, &pending, Ok(Done::Saved));
    assert_eq!((shown(ui), chips_shown(ui)), before, "a late answer changes nothing");
}

/// A reset that the library did, and one it refused.
fn resets_reach_the_page(ui: &MainWindow) {
    let clear = || match with_session(|session| start(session, Press::Reset)) {
        Started::Clear { token, uuid } => (token, uuid),
        _ => panic!("a reset clears"),
    };
    let (token, uuid) = clear();
    cleared(ui, token, &uuid, Ok(Done::Cleared));
    assert_eq!(shown(ui), (0, 0, 0));
    expect_said(ui, "Every mark for this design was removed.", "info");

    let (token, uuid) = clear();
    let before = (shown(ui), chips_shown(ui));
    cleared(
        ui,
        token,
        &uuid,
        Ok(Done::Failed {
            error: "disk full".to_owned(),
            stored: Err("x".to_owned()),
        }),
    );
    expect_said(ui, "Could not reset your cutting progress: disk full", "error");
    assert_eq!((shown(ui), chips_shown(ui)), before);
}

/// A press on steps the design has left.
fn a_changed_design_is_told(ui: &MainWindow, state: &Rc<RefCell<EditorState>>) {
    const CHANGED: &str = "The design changed, so these steps are being rebuilt. Nothing was changed; try again in a moment.";
    let nothing_started = || {
        let token = with_session(|session| session.actions.begin()).expect("nothing in flight");
        with_session(|session| session.actions.complete(token));
        assert_eq!(ui.global::<CuttingModeModel>().get_done_count(), 0);
    };
    state
        .borrow_mut()
        .apply(Edit::AddTier {
            index: 0,
            tier: ConstraintTier {
                angle_deg: -40.0,
                name: "P1".to_owned(),
                indices: vec![0.0, 12.0],
                constraint: pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(0.5),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            },
        })
        .expect("the tier is added");
    press(ui, Intent::ToggleDone);
    expect_said(ui, CHANGED, "info");
    nothing_started();

    crate::gui::show_toast(ui, "between", MessageKind::Info);
    with_session(|session| {
        session.plan = None;
        session.watch = None;
    });
    press(ui, Intent::ToggleDone);
    expect_said(ui, CHANGED, "info");
    nothing_started();
}

/// The answers of the library reach the page: stored, refused, late, reset.
#[test]
fn a_stored_mark_shows_on_its_step_and_the_page_goes_on() {
    on_ui_thread(|| {
        release_all();
        let (ui, state) = test_page::open_page(test_page::round());
        crate::gui::messages::install(&ui);

        press(&ui, Intent::Chip(99));
        assert!(with_session(|session| session.actions.is_idle()));
        assert_eq!(with_session(|session| session.actions.take_queued()), None);

        marks_reach_the_page(&ui);
        resets_reach_the_page(&ui);
        a_changed_design_is_told(&ui, &state);
        release_all();
    });
}

/// `saving` follows the write in flight.
#[test]
fn a_slow_write_is_shown_on_the_done_button() {
    on_ui_thread(|| {
        release_all();
        let (ui, _state) = test_page::open_page(test_page::round());
        let model = ui.global::<CuttingModeModel>();
        let uuid = with_session(|session| session.watch.as_ref().map(|w| w.uuid.clone()))
            .expect("an open design");
        let slow = || {
            let token = with_session(|session| session.actions.begin()).expect("nothing in flight");
            tell_when_slow(&ui, token);
            token
        };
        let answered = |token| {
            let pending = Pending {
                token,
                uuid: uuid.clone(),
                changes: Vec::new(),
                then: Then::Stay,
                started_at: 0,
                before: 0,
            };
            marked(&ui, &pending, Ok(Done::Saved));
        };

        let token = slow();
        pump(299);
        assert!(!model.get_saving());
        pump(1);
        assert!(model.get_saving());
        answered(token);
        assert!(!model.get_saving());

        answered(slow());
        pump(300);
        assert!(!model.get_saving(), "the answer came first");

        slow();
        pump(300);
        assert!(model.get_saving());
        model.invoke_close();
        assert!(!model.get_saving());
        release_all();
    });
}
