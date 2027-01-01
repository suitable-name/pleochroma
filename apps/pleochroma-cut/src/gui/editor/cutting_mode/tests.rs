use super::{
    gate::Again,
    preparation::{
        prepare, prepare_from_library, prepare_with_default, steps_and_stone, unreadable_materials,
    },
    *,
};
use crate::{
    EditorModel, MessageModel, SolidPreviewModel, TypedDrafts,
    gui::{
        editor::design_moved::announce, optics::crystal_optics::test_libraries::Library,
        window_local::release_all,
    },
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy};
use pleochroma_cut_core::{ConstraintTier, Edit, History, PreformSpec, ScheduleMeta};
use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};
use pleochroma_editor::session::EditorSession;

/// A window with Cutting Mode wired to `design` (or to no design) and an empty library.
fn wired(design: Option<Design>) -> (MainWindow, Rc<RefCell<EditorState>>) {
    let ui = MainWindow::new().expect("the window is built");
    let state = Rc::new(RefCell::new(design.map_or_else(EditorState::fresh, |design| {
        EditorState::fresh_from_session(EditorSession::with_history(design, History::new()))
    })));
    let db = Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("an in-memory database"),
    ));
    setup_cutting_mode(&ui, &state, &db);
    (ui, state)
}

fn tier(
    name: &str,
    angle_deg: f64,
    indices: Vec<f64>,
    constraint: MeetConstraint,
) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices,
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// A design without a tier.
fn without_tiers() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    )
}

/// Adds a tier to the design of `state`, which announces nothing by itself.
fn edit(state: &RefCell<EditorState>) {
    state
        .borrow_mut()
        .apply(Edit::AddTier {
            index: 0,
            tier: tier(
                "T",
                0.0,
                Vec::new(),
                MeetConstraint::ScaleReference(0.32),
            ),
        })
        .expect("a tier can be added");
}

fn announce_now(ui: &MainWindow, state: &RefCell<EditorState>) {
    let design = state.borrow().current_design_id();
    announce(ui, &design, false);
}

/// The ticket and whether a preparation or a retry waits.
fn work() -> (u64, bool, bool) {
    with_session(|session| (session.ticket, session.preparing, session.retry.is_some()))
}

#[test]
fn cutting_mode_leaves_view_mode_slider_and_selection_alone() {
    on_ui_thread(|| {
        release_all();
        let (ui, _state) = test_page::open_page(test_page::round());
        let solid = ui.global::<SolidPreviewModel>();
        let editor = ui.global::<EditorModel>();
        let model = ui.global::<CuttingModeModel>();
        solid.set_view_mode(3);
        pump(0);
        solid.set_tier_cutoff(2);
        editor.set_selected_tier_index(1);
        pump(0);
        let cutoffs = Calls::<()>::default();
        let sink = cutoffs.sink();
        solid.on_tier_cutoff_changed(move || sink(()));
        let view_modes = Calls::<i32>::default();
        let sink = view_modes.sink();
        solid.on_view_mode_changed(sink);
        let view = || {
            (
                solid.get_view_mode(),
                solid.get_tier_cutoff(),
                editor.get_selected_tier_index(),
            )
        };

        go_to(&ui, Some(3));
        pump(0);
        assert_eq!(model.get_step_index(), 3);
        assert_eq!(view(), (3, 2, 1));

        model.invoke_close();
        pump(0);
        assert_eq!(view(), (3, 2, 1));
        assert!(!model.get_open() && !model.get_busy());
        assert_eq!(model.get_heading(), "");
        assert_eq!(model.get_error(), "");
        assert!(cutoffs.take().is_empty() && view_modes.take().is_empty());
        with_session(|session| {
            assert!(session.plan.is_none() && session.stone.is_none());
            assert!(session.retry.is_none());
        });
    });
}

#[test]
fn a_design_with_an_unsolved_tier_is_not_called_empty() {
    let tiny = MeetConstraint::ScaleReference(f64::from_bits(1));
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 4,
            ..ScheduleMeta::default()
        },
        vec![
            tier("Girdle", 90.0, vec![0.0, 1.0, 2.0, 3.0], tiny.clone()),
            tier("Table", 0.0, Vec::new(), tiny.clone()),
            tier("Culet", -0.0, Vec::new(), tiny),
            tier("Break", 60.0, vec![0.5], MeetConstraint::MeetExisting),
        ],
    );
    let solved = design.solve().expect("the solve answers");
    assert!(matches!(solved[3].strategy, SolveStrategy::Failed));
    assert_eq!(
        prepare(&design, &[]),
        Err(
            "Tier Break is not solved yet. Fix the problem shown in the status bar first."
                .to_owned()
        )
    );

    let crowded = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 401,
            ..ScheduleMeta::default()
        },
        vec![tier(
            "G",
            90.0,
            (0..401).map(f64::from).collect(),
            MeetConstraint::ScaleReference(1.0),
        )],
    );
    let sentence = prepare(&crowded, &[]).expect_err("over the plane limit");
    assert!(sentence.starts_with("This design has "), "{sentence}");
    assert!(
        sentence.ends_with("-- reduce symmetry or split the design."),
        "{sentence}"
    );
}

#[test]
fn a_newer_preparation_and_a_closed_screen_stop_the_solve() {
    let raised = |flag: &AtomicBool| flag.load(Ordering::Relaxed);
    let mut session = Session::default();
    let (first, a) = begin_preparation(&mut session);
    assert!(!raised(&a) && session.preparing && session.loading.is_none());
    let (second, b) = begin_preparation(&mut session);
    assert_eq!(second, first + 1);
    assert!(raised(&a) && !raised(&b));
    end_work(&mut session);
    assert!(raised(&b) && !session.preparing && session.solving.is_none());
    assert_ne!(session.ticket, second);
    end_work(&mut session);
    let (_, c) = begin_preparation(&mut session);
    drop(session);
    assert!(raised(&c));
}

#[test]
fn a_raised_flag_ends_the_preparation_without_steps() {
    let design = test_page::round();
    let flag = AtomicBool::new(true);
    let Err(failure) = prepare_with_default(&design, &[], None, &flag) else {
        panic!("a raised flag ends the solve");
    };
    assert_eq!(failure.again, Again::Later);
    let prepared = prepare_with_default(&design, &[], None, &AtomicBool::new(false))
        .expect("the design solves");
    assert_eq!(prepared.plan.steps.len(), 8);

    let masts = design.solve().expect("the design solves");
    let Err(failure) = steps_and_stone(&design, masts, &[], None, &flag) else {
        panic!("a raised flag ends what follows the solve");
    };
    assert_eq!(failure.sentence, "The preparation was stopped.");
    assert_eq!(failure.again, Again::Later);

    let failure = unreadable_materials("locked");
    assert_eq!(failure.sentence, "locked.");
    assert_eq!(failure.again, Again::Later);
}

#[test]
fn the_screen_opens_with_a_reason_and_no_running_timer() {
    on_ui_thread(|| {
        release_all();
        let (ui, _state) = wired(None);
        let model = ui.global::<CuttingModeModel>();
        model.invoke_open_cutting_mode();
        assert!(model.get_open() && !model.get_busy());
        assert_eq!(model.get_error(), "Open or create a design first.");
        assert!(!work().2);
        model.invoke_close();
        assert!(!model.get_open());
        assert_eq!(model.get_error(), "");

        release_all();
        let (ui, state) = wired(Some(test_page::round()));
        state.borrow_mut().file_extras.metadata.id.clear();
        let model = ui.global::<CuttingModeModel>();
        model.invoke_open_cutting_mode();
        assert_eq!(
            model.get_error(),
            "This design has no library identity yet, so its progress could not be kept. Save it once and try again."
        );
        assert!(!work().2);

        release_all();
        let (ui, state) = wired(Some(test_page::round()));
        let model = ui.global::<CuttingModeModel>();
        model.set_open(true);
        let held = state.borrow_mut();
        prepare_steps(&ui);
        assert_eq!(
            model.get_error(),
            "The editor is busy right now. The steps follow in a moment."
        );
        assert!(work().2);
        check_for_change(&ui);
        assert!(work().2, "a held editor is looked at again");
        drop(held);
        pump(450);
        assert!(model.get_busy());
        let (_, preparing, retry) = work();
        assert!(preparing && !retry);
        model.invoke_close();
        assert!(!work().2);

        with_session(|session| *session = Session::default());
        open(&ui);
        assert_eq!(
            model.get_error(),
            "Cutting mode is not ready yet. Try again in a moment."
        );
        release_all();
    });
}

#[test]
fn a_moved_design_reaches_the_open_screen() {
    on_ui_thread(|| {
        // A page with steps: rebuilt once.
        release_all();
        let (ui, state) = test_page::open_page(test_page::round());
        let model = ui.global::<CuttingModeModel>();
        let ticket = work().0;
        edit(&state);
        announce_now(&ui, &state);
        assert!(model.get_busy());
        assert_eq!(work(), (ticket + 1, true, false));
        announce_now(&ui, &state);
        assert_eq!(work(), (ticket + 1, true, false));

        // An error page: nothing until the design is another one.
        release_all();
        let (ui, state) = wired(Some(without_tiers()));
        ui.global::<CuttingModeModel>().set_open(true);
        let Snapshot::Ready(_, watch) = snapshot(&state) else {
            panic!("the design is readable");
        };
        let ticket = work().0;
        deliver::prepared(
            &ui,
            ticket,
            watch,
            Ok(Err(preparation::PrepareFailure {
                sentence: "x".to_owned(),
                again: Again::WhenTheDesignChanges,
            })),
        );
        announce_now(&ui, &state);
        assert_eq!(work(), (ticket, false, false));
        edit(&state);
        announce_now(&ui, &state);
        assert_eq!(work(), (ticket + 1, true, false));

        // A closed screen: nothing.
        release_all();
        let (ui, state) = test_page::open_page(test_page::round());
        ui.global::<CuttingModeModel>().set_open(false);
        let ticket = work().0;
        edit(&state);
        announce_now(&ui, &state);
        assert_eq!(work(), (ticket, false, false));

        // Steps out of date: the action is refused and they are rebuilt.
        release_all();
        let (ui, _state) = test_page::open_page(test_page::round());
        crate::gui::messages::install(&ui);
        with_session(|session| {
            session.watch.as_mut().expect("a page").generation += 1;
        });
        assert!(!action_allowed(&ui));
        assert!(
            ui.global::<MessageModel>()
                .get_text()
                .starts_with("The design changed, so these steps are being rebuilt.")
        );
        assert!(work().1);
        release_all();
    });
}

#[test]
fn a_draft_that_cannot_be_applied_keeps_cutting_mode_closed() {
    const REFUSAL: &str = "Girdle width must be a positive, finite number.";
    on_ui_thread(|| {
        release_all();
        let (ui, _state) = wired(Some(test_page::round()));
        crate::gui::editor::callbacks::setup_typed_drafts(&ui);
        ui.global::<EditorModel>()
            .on_commit_stone_width(|_| REFUSAL.into());
        let drafts = ui.global::<TypedDrafts>();
        drafts.invoke_stage("stone-width".into(), "abc".into(), "".into());
        let model = ui.global::<CuttingModeModel>();
        model.invoke_open_cutting_mode();
        assert!(!model.get_open() && !model.get_busy());
        let (_, preparing, retry) = work();
        assert!(!preparing && !retry);
        assert_eq!(drafts.invoke_problem("stone-width".into(), 0), REFUSAL);
        release_all();
    });
}

#[test]
fn what_stands_on_the_screen_is_what_it_was_built_from() {
    on_ui_thread(|| {
        release_all();
        let (_ui, state) = test_page::open_page(test_page::round());
        let built = test_page::loading(&state);
        let watch = built.watch.clone();
        let plan = Arc::unwrap_or_clone(Arc::clone(&built.plan));
        let key = plan.steps[2].key.clone();

        let solving = Session {
            preparing: true,
            ..Session::default()
        };
        assert_eq!(standing(&solving), None);
        let marks = Session {
            preparing: true,
            loading: Some(built),
            resume_key: Some("t3".to_owned()),
            ..Session::default()
        };
        assert_eq!(
            standing(&marks),
            Some((Some(watch.clone()), Some("t3".to_owned())))
        );
        let mut page = Session {
            plan: Some(plan),
            watch: Some(watch.clone()),
            position: 2,
            ..Session::default()
        };
        assert_eq!(standing(&page), Some((Some(watch.clone()), Some(key))));
        page.position = 99;
        assert_eq!(standing(&page), Some((Some(watch), None)));
        assert_eq!(standing(&Session::default()), Some((None, None)));
        release_all();
    });
}

#[test]
fn a_solvable_design_is_prepared_into_its_steps() {
    let design = Design::concave_fixture();
    let plan = prepare(&design, &[]).expect("the fixture solves");
    assert_eq!(plan.steps.len(), design.preview_step_count());
    assert!(plan.steps.iter().all(|step| !step.key.is_empty()));
}

/// A design whose one tier has nothing to meet.
fn unsolvable() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        vec![tier("C1", 30.0, vec![0.0], MeetConstraint::MeetExisting)],
    )
}

#[test]
fn the_cutting_steps_are_refused_when_the_library_cannot_be_read() {
    let mut design = Design::concave_fixture();
    design.material.name = Some("Blue Fan".to_owned());
    let prepare_from = |library: &Library, design: &Design| {
        prepare_from_library(&library.db, design, &AtomicBool::new(false))
    };
    let failure_of = |library: &Library, design: &Design| {
        let Err(failure) = prepare_from(library, design) else {
            panic!("the steps are refused");
        };
        failure
    };

    let good = Library::with_two_materials();
    let Ok(prepared) = prepare_from(&good, &design) else {
        panic!("the good library prepares the steps");
    };
    assert!(prepared.plan.orientation.is_some());

    let failure = failure_of(&Library::unreadable(), &design);
    assert!(
        failure
            .sentence
            .starts_with("the library's custom materials could not be read")
            && failure.sentence.ends_with('.'),
        "{}",
        failure.sentence
    );
    assert_eq!(failure.again, Again::Later);

    // The list of all materials skips a row it cannot decode; the read of the one row does not.
    let damaged = Library::with_two_materials();
    damaged.damage(
        "UPDATE custom_gem_materials SET refractive_index = 'abc' WHERE name = 'Blue Fan'",
    );
    let failure = failure_of(&damaged, &design);
    assert!(
        failure
            .sentence
            .starts_with("The stored crystal orientation of 'Blue Fan' could not be read")
            && failure.sentence.ends_with('.'),
        "{}",
        failure.sentence
    );
    assert_eq!(failure.again, Again::Later);

    let failure = failure_of(&good, &unsolvable());
    assert!(
        failure
            .sentence
            .starts_with("This design does not solve yet"),
        "{}",
        failure.sentence
    );
    assert_eq!(failure.again, Again::WhenTheDesignChanges);
}

#[test]
fn a_design_that_does_not_solve_is_refused_with_a_reason() {
    let message = prepare(&unsolvable(), &[]).expect_err("nothing to meet");
    assert!(
        message.starts_with("This design does not solve yet"),
        "{message}"
    );
    assert!(message.ends_with("status bar first."), "{message}");
}

#[test]
fn a_design_without_tiers_is_refused_with_a_reason() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    );
    assert_eq!(
        prepare(&design, &[]),
        Err("This design has no tiers to cut yet.".to_owned())
    );
}

#[test]
fn what_names_a_design_compares_part_by_part() {
    let built_from = Watch {
        uuid: "0b9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10".to_owned(),
        generation: 4,
        epoch: 1,
    };
    assert_eq!(built_from, built_from.clone());
    for changed in [
        Watch {
            generation: 5,
            ..built_from.clone()
        },
        Watch {
            epoch: 2,
            ..built_from.clone()
        },
        Watch {
            uuid: "7c3d2f19-8a64-4e0b-b1d5-9f2a6c4e8d73".to_owned(),
            ..built_from.clone()
        },
    ] {
        assert_ne!(built_from, changed);
    }
}

/// The screen tells "no design" (its UUID is absent) from "editor in
/// use": a fresh editor without a design is `Absent`, so the steps of a design that went away
/// are dropped instead of staying on screen.
#[test]
fn an_editor_without_a_design_is_absent_not_busy() {
    let state = RefCell::new(EditorState::fresh());
    assert_eq!(observe(&state), Observed::Absent);
    let held = state.borrow_mut();
    assert_eq!(observe(&state), Observed::Busy, "a borrowed editor is busy");
    drop(held);
}
