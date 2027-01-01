//! What the verdict's glue answers about the open design: its key and library row for the RI
//! range, whether a solve is on its way to the range worker, which questions it repeats and what
//! is left of it after its window.

use super::super::{
    Question, finish, material_moved, material_of, next_fix_request, next_serial, on_solved,
    reset, services, setup_verdict,
    work::{self, Job, saved_row},
};
use super::*;
use crate::{
    MainWindow, VerdictModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{native_io::CatalogueSource, ri_range::DesignKey, state::EditorState},
        solid_preview::preview_state::{
            PreviewFrame, PreviewSink, SolidLastSolved, SolidPreviewState,
        },
        window_local,
    },
    harness_support::{refuse_next_thread, view_workers::ViewWorkers},
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::History;
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::{
    EditorSession,
    material_lookup::{MaterialSource, design_stone_material},
    retarget::metrics::{MetricColumn, measure_column_with_finishes},
    solve_policy::design_to_gpu_planes_from_solved,
};
use pleochroma_vault::{db::sqlite::Database, model::entry::FacetingDiagramEntry};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};

/// An editor that holds the brilliant as an opened file does.
fn editor() -> EditorState {
    EditorState::fresh_from_session(EditorSession::with_history(brilliant(), History::new()))
}

#[test]
fn a_verdict_after_a_range_choice_repeats_the_one_before() {
    crate::gui::editor::auto_solve::carry_over(5, 6);
    let mut baseline = Some(vanished_snapshot(2));
    let mut counted_at = 5;
    let carried = notice_change(
        &mut baseline,
        &mut counted_at,
        vanished_snapshot(2),
        6,
        false,
    );
    assert!(matches!(carried, NoticeChange::Keep));
    assert_eq!(counted_at, 5);

    let moved = notice_change(
        &mut baseline,
        &mut counted_at,
        vanished_snapshot(2),
        7,
        false,
    );
    assert!(matches!(moved, NoticeChange::Hide));
    assert_eq!(counted_at, 7);
}

#[test]
fn the_verdict_measures_the_solved_stone() {
    let mut wide = Design::concave_fixture();
    for tier in &mut wide.concave_tiers {
        tier.diameter_ratio = 100.0;
    }
    for (mut design, rated) in [
        (Design::concave_fixture(), true),
        (brilliant(), true),
        (wide, false),
    ] {
        design.material.name = Some("Sapphire".to_owned());
        let solved = design.solve().expect("the design solves");
        let planes = design.planes_from_solved(&solved);
        let gpu_planes = design_to_gpu_planes_from_solved(&design, &solved);
        let gem = design_stone_material(&design, &[])
            .expect("Sapphire is built in")
            .rated(&design, &gpu_planes);
        // Tools that cannot be placed leave no finished stone to measure.
        let by_hand = design
            .concave_tools_from_planes(&planes)
            .ok()
            .and_then(|(tools, _)| {
                measure_column_with_finishes(
                    &planes,
                    &tools,
                    &design.facet_finishes_from_solved(&solved, &gpu_planes),
                    &gem,
                )
            });
        assert_eq!(by_hand.is_some(), rated);

        let inputs = compute(&design, Some(&solved), 1.768, Some(&[]));
        let bits = |column: Option<MetricColumn>| {
            column.map(|column| {
                (
                    column.windowing_pct.to_bits(),
                    column.brilliance_pct.to_bits(),
                    column.extinction_pct.to_bits(),
                    column.extinct_by_head_pct.map(f32::to_bits),
                )
            })
        };
        assert_eq!(bits(inputs.optics), bits(by_hand));
        // The crystal-axis note stands also without a finished stone.
        assert!(inputs.axis.is_some());
    }
}

#[test]
fn the_open_designs_material_comes_with_its_source() {
    let ctx = Mutex::new(RenderContext::default());
    let editor = RefCell::new(EditorState::fresh());
    let source = || material_of(&editor, &ctx).map(|stone| stone.source().clone());
    let choose = |name: Option<&str>, typed: Option<f64>| {
        let mut state = editor.borrow_mut();
        state.design.material.name = name.map(str::to_owned);
        state.design.material.refractive_index_override = typed;
    };

    choose(Some("Sapphire"), None);
    assert_eq!(source(), Some(MaterialSource::Named("Sapphire".to_owned())));
    choose(None, Some(1.9));
    assert_eq!(source(), Some(MaterialSource::Typed(1.9)));
    choose(None, None);
    editor.borrow_mut().design.meta.refractive_index = 1.544;
    assert!(matches!(
        source(),
        Some(MaterialSource::Guessed { index, .. }) if (index - 1.544).abs() < 1e-12
    ));
    choose(Some("My Lost Stone"), None);
    assert_eq!(source(), None);
    choose(Some("Sapphire"), None);
    let held = editor.borrow_mut();
    assert_eq!(source(), None);
    drop(held);
}

#[test]
fn the_open_design_is_named_without_the_editor() {
    assert!(open_design_key().is_none(), "no window was set up");

    let mut st = editor();
    let watch = st.design_watch();
    let generation = Arc::clone(&st.generation);
    assert_eq!(key_of(&watch, &generation), DesignKey::of(&st));
    st.nudge_angles(&[2], 0.5).expect("the nudge applies");
    assert_eq!(key_of(&watch, &generation), DesignKey::of(&st));
    st.replace_wholesale(editor());
    assert_eq!(key_of(&watch, &generation), DesignKey::of(&st));
}

/// A picture sink that drops every frame.
struct NullSink;

impl PreviewSink for NullSink {
    fn apply(&self, _frame: PreviewFrame) {}
}

/// Wires the verdict of `ui` to an editor of its own and returns its render context.
fn wired(ui: &MainWindow) -> Arc<Mutex<RenderContext>> {
    let state = Rc::new(RefCell::new(editor()));
    let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
    setup_verdict(
        ui,
        &state,
        &render_ctx,
        &SolidPreviewState::new(Arc::new(NullSink)),
        &SolidLastSolved::default(),
    );
    render_ctx
}

/// The question of epoch `epoch` and generation `generation`.
fn question(
    epoch: u64,
    generation: u64,
    n_d: f64,
    masts: Option<&[SolvedTier]>,
    custom: &Arc<Vec<GemMaterial>>,
) -> Question {
    Question {
        epoch,
        generation,
        n_d: n_d.to_bits(),
        masts: masts.map(Arc::from),
        custom: Arc::clone(custom),
        custom_sg: Arc::default(),
    }
}

#[test]
fn the_same_question_is_not_asked_twice() {
    let list = Arc::new(vec![GemMaterial::sapphire()]);
    let masts = brilliant().solve().expect("every tier is pinned");
    let asked = question(1, 7, 1.76, Some(&masts), &list);
    let same = question(1, 7, 1.76, Some(&masts), &list);
    assert!(asked.repeats(&same), "equal masts in another list");

    let mut moved = masts.clone();
    moved[0].mast += 1e-6;
    let equal_list = Arc::new(vec![GemMaterial::sapphire()]);
    for (what, other) in [
        ("epoch", question(2, 7, 1.76, Some(&masts), &list)),
        ("generation", question(1, 8, 1.76, Some(&masts), &list)),
        ("index", question(1, 7, 1.77, Some(&masts), &list)),
        ("mast", question(1, 7, 1.76, Some(&moved), &list)),
        ("no masts", question(1, 7, 1.76, None, &list)),
        ("list", question(1, 7, 1.76, Some(&masts), &equal_list)),
    ] {
        assert!(!asked.repeats(&other), "{what}");
    }
    assert!(question(1, 7, 1.76, None, &list).repeats(&question(1, 7, 1.76, None, &list)));

    crate::gui::editor::auto_solve::carry_over(7, 8);
    assert!(
        asked.repeats(&question(1, 8, 1.76, Some(&masts), &list)),
        "a choice that left the stone as it is"
    );

    let mut slot = Slot::default();
    assert!(!slot.asks_again(&same));
    slot.asked = Some(asked);
    assert!(slot.asks_again(&same));
}

#[test]
fn a_question_whose_answer_will_not_come_is_forgotten() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let list = Arc::new(Vec::new());
        let fill = || {
            SLOT.with_mut(|slot| {
                slot.asked = Some(question(1, 7, 1.76, None, &list));
                slot.serial = 5;
            });
        };
        let remembered = || SLOT.with(|slot| slot.asked.is_some());

        fill();
        mark_stale(&ui);
        assert!(!remembered(), "an edit");

        fill();
        reset(&ui);
        assert!(!remembered(), "a design without tiers");

        fill();
        assert!(!finish(&ui, 5, true, None));
        assert!(!remembered(), "the worker stopped");

        fill();
        assert!(!finish(&ui, 4, true, None));
        assert!(remembered(), "an older answer");

        let job = |serial| Job {
            design: brilliant(),
            solved: None,
            n_d: 1.76,
            custom: Arc::new(Vec::new()),
            render_ctx: Arc::new(Mutex::new(RenderContext::default())),
            view_closed: Arc::default(),
            serial,
            ui_weak: ui.as_weak(),
        };
        let workers = ViewWorkers::begin();
        fill();
        let fault = refuse_next_thread("design-checks");
        work::spawn(job(5));
        assert!(fault.reached());
        assert!(!remembered(), "the refused start of this request");

        fill();
        let fault = refuse_next_thread("design-checks");
        work::spawn(job(4));
        assert!(fault.reached());
        assert!(remembered(), "the refused start of an older request");
        assert_eq!(workers.started(), [] as [&str; 0]);
        assert_eq!(workers.remaining(), [] as [&str; 0]);
        workers.end();
        window_local::release_all();
    });
}

#[test]
fn a_repeated_solve_changes_nothing_on_the_badge() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = wired(&ui);
        let design = brilliant();
        let masts = design.solve().expect("every tier is pinned");
        let model = ui.global::<VerdictModel>();
        let serial = || SLOT.with(|slot| slot.serial);
        // Asks and tells whether the badge was dimmed and a new request numbered.
        let ask = |n_d: f64| {
            model.set_stale(false);
            let before = serial();
            on_solved(&ui, &design, Some(&masts), n_d);
            (model.get_stale(), serial() != before)
        };
        let replace_list = || {
            let mut context = render_ctx.lock().expect("the context is not poisoned");
            context.custom_materials = Arc::new(Vec::clone(&context.custom_materials));
        };

        assert_eq!(ask(1.76), (true, true), "the first question");
        assert_eq!(ask(1.76), (false, false), "the same question");
        assert_eq!(ask(1.77), (true, true), "another index");
        replace_list();
        assert_eq!(ask(1.76), (true, true), "an equal list that replaced it");
        replace_list();
        assert_eq!(ask(1.76), (true, true), "only the list is another");

        SLOT.with_mut(|slot| slot.vanish_baseline = Some(vanished_snapshot(2)));
        let wired_services = services().expect("the verdict is wired");
        wired_services.design_epoch.fetch_add(1, Ordering::Relaxed);
        assert_eq!(ask(1.76), (true, true), "another document");
        assert!(
            SLOT.with(|slot| slot.vanish_baseline.is_none()),
            "its baseline starts again"
        );
        window_local::release_all();
    });
}

#[test]
fn only_a_change_of_the_designs_own_material_asks_again() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = wired(&ui);
        // The data of built-in material `from` under the name of a custom material.
        let custom = |from: usize, name: &str| {
            let mut material = GemMaterial::all_materials()[from].clone();
            name.clone_into(&mut material.name);
            material
        };
        let publish = |materials: Vec<GemMaterial>| {
            let mut context = render_ctx.lock().expect("the context is not poisoned");
            context.custom_materials = Arc::new(materials);
        };
        let mut design = brilliant();
        design.material.name = Some("Mine".to_owned());
        let masts = design.solve().expect("every tier is pinned");

        publish(vec![custom(0, "Mine"), custom(0, "Other")]);
        assert!(!material_moved(&design), "nothing was asked yet");
        on_solved(&ui, &design, Some(&masts), 1.76);
        assert!(!material_moved(&design), "the list asked with");

        publish(vec![custom(0, "Mine"), custom(1, "Other")]);
        assert!(!material_moved(&design), "another material was saved");
        publish(vec![custom(0, "Mine"), custom(0, "Mine 2")]);
        assert!(!material_moved(&design), "saved under a new name");

        publish(vec![custom(1, "Mine")]);
        assert!(material_moved(&design), "the material in use was saved");
        on_solved(&ui, &design, Some(&masts), 1.77);
        assert!(!material_moved(&design), "it is asked once");

        let weigh = |name: &str, gravity: f64| {
            let mut context = render_ctx.lock().expect("the context is not poisoned");
            context.custom_material_specific_gravity = Arc::new(vec![(name.to_owned(), gravity)]);
        };
        weigh("Other", 3.2);
        assert!(!material_moved(&design), "the weight of another material");
        weigh("Mine", 3.2);
        assert!(material_moved(&design), "only the specific gravity changed");
        publish(vec![custom(1, "Mine")]);
        on_solved(&ui, &design, Some(&masts), 1.77);
        weigh("Mine", 3.2);
        assert!(!material_moved(&design), "a save that changes nothing");

        publish(Vec::new());
        assert!(material_moved(&design), "the material in use was deleted");
        design.material.name = None;
        assert!(!material_moved(&design), "a design that names no material");

        design.material.name = Some("Mine".to_owned());
        mark_stale(&ui);
        assert!(!material_moved(&design), "an edit waits for its own solve");
        window_local::release_all();
    });
}

#[test]
fn nothing_of_the_verdict_outlives_its_window() {
    let design = brilliant();
    show(
        verdict_of(vec![reason(
            Level::Check,
            Some(1),
            Some(FixAction::SnapToTeeth { tier: 1 }),
            None,
        )]),
        &design,
        true,
    );
    SLOT.with_mut(|slot| {
        slot.busy = true;
        slot.vanish_baseline = Some(vanished_snapshot(4));
    });
    remember_inputs(1, &measured_inputs());
    let before = next_serial();
    let registered = window_local::registered();
    for holder in ["verdict SLOT", "work LAST_INPUTS"] {
        assert!(
            registered.iter().any(|name| name.ends_with(holder)),
            "{holder}: {registered:?}"
        );
    }
    let of_verdict = |names: Vec<&'static str>| {
        names
            .into_iter()
            .filter(|name| name.contains("::verdict"))
            .count()
    };
    assert_eq!(of_verdict(window_local::held()), 0, "nothing keeps a window");

    window_local::release_all();
    assert_eq!(of_verdict(window_local::registered()), 0);
    assert_eq!(of_verdict(window_local::held()), 0);

    assert_eq!(pending_fix(0, &design.tiers), Err(OUT_OF_DATE.to_string()));
    assert!(current_inputs().is_none());
    assert!(SLOT.with(|slot| slot.vanish_baseline.is_none()));
    assert_eq!(next_serial(), before + 1);
    window_local::release_all();
}

#[test]
fn a_late_answer_of_the_old_window_is_not_taken() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        assert!(services().is_none(), "before the setup");
        wired(&ui);
        assert!(services().is_some(), "after the setup");
        let old = next_serial();
        SLOT.with_mut(|slot| slot.serial = old);
        let fix = next_fix_request();
        window_local::release_all();
        assert!(services().is_none(), "released");

        let outcome = || Some((measured_inputs(), vanished_snapshot(0)));
        assert!(!finish(&ui, old, true, outcome()), "before any request");
        let new = next_serial();
        SLOT.with_mut(|slot| slot.serial = new);
        assert!(!finish(&ui, old, true, outcome()), "after a new request");
        assert_eq!(ui.global::<VerdictModel>().get_level(), -1, "no verdict");
        assert!(next_fix_request() > fix);
        window_local::release_all();
    });
}

#[test]
fn a_running_design_check_drains_with_its_own_window() {
    on_ui_thread(|| {
        let owner = ViewWorkers::begin();
        let ui = MainWindow::new().expect("the old window is built");
        let retired = ui.as_weak();
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let held = render_ctx.lock().expect("the test holds the render context");
        let serial = next_serial();
        SLOT.with_mut(|slot| slot.serial = serial);
        work::spawn(Job {
            design: brilliant(),
            solved: None,
            n_d: 1.76,
            custom: Arc::new(Vec::new()),
            render_ctx: Arc::clone(&render_ctx),
            view_closed: Arc::clone(&held.view_closed),
            serial,
            ui_weak: ui.as_weak(),
        });

        drop(ui);
        window_local::release_all();
        owner.end();
        assert!(retired.upgrade().is_none());
        assert_eq!(owner.pending(), ["design-checks"]);

        let next = ViewWorkers::begin();
        let ui = MainWindow::new().expect("the replacement window is built");
        let next_serial = next_serial();
        SLOT.with_mut(|slot| slot.serial = next_serial);
        assert_eq!(next.remaining(), [] as [&str; 0]);

        drop(held);
        assert!(owner.drained_within(Duration::from_secs(10)));
        assert_eq!(owner.take_panicked(), [] as [&str; 0]);
        assert_eq!(Arc::strong_count(&render_ctx), 1);
        assert_eq!(next.started(), [] as [&str; 0]);
        assert_eq!(ui.global::<VerdictModel>().get_level(), -1);
        assert!(current_inputs().is_none());
        next.end();
        window_local::release_all();
    });
}

#[test]
fn closing_the_window_cancels_design_checks_and_ignores_a_finished_answer() {
    use std::sync::mpsc::channel;

    on_ui_thread(|| {
        let wait = Duration::from_secs(10);
        let ui = MainWindow::new().expect("a window");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let view_closed = Arc::clone(&RenderContext::lock(&ctx).view_closed);
        let owner = ViewWorkers::begin();
        let serial = next_serial();
        SLOT.with_mut(|slot| slot.serial = serial);
        let job = || Job {
            design: brilliant(),
            solved: None,
            n_d: 1.76,
            custom: Arc::default(),
            render_ctx: Arc::clone(&ctx),
            view_closed: Arc::clone(&view_closed),
            serial,
            ui_weak: ui.as_weak(),
        };
        let (entered, measuring) = channel();
        let (release, gate) = channel();
        let (result, observed) = channel();
        work::spawn_with(job(), move |_, _, cancelled| {
            assert!(!cancelled());
            entered.send(()).expect("the check starts");
            gate.recv_timeout(wait).expect("the window closes");
            result.send(cancelled()).expect("the check observes close");
            Some((measured_inputs(), vanished_snapshot(0)))
        });
        assert_eq!(measuring.recv_timeout(wait), Ok(()));
        assert_eq!(owner.started(), ["design-checks"]);
        RenderContext::stop(&ctx);
        let forbidden = refuse_next_thread("design-checks");
        work::spawn(job());
        assert!(!forbidden.reached(), "closing refuses a queued check before spawning");
        drop(forbidden);
        release.send(()).expect("the in-flight check can continue");
        assert_eq!(observed.recv_timeout(wait), Ok(true));
        owner.end();
        assert!(owner.drained_within(wait));
        pump(1);
        assert!(current_inputs().is_none());
        assert_eq!(ui.global::<VerdictModel>().get_level(), -1);
        window_local::release_all();
    });
}

#[test]
fn closing_the_window_refuses_a_design_check_already_posted_to_the_ui() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let view_closed = Arc::clone(&RenderContext::lock(&ctx).view_closed);
        let owner = ViewWorkers::begin();
        let serial = next_serial();
        SLOT.with_mut(|slot| slot.serial = serial);
        work::spawn_with(
            Job {
                design: brilliant(),
                solved: Some(Arc::default()),
                n_d: 1.76,
                custom: Arc::default(),
                render_ctx: Arc::clone(&ctx),
                view_closed,
                serial,
                ui_weak: ui.as_weak(),
            },
            |_, _, _| Some((measured_inputs(), vanished_snapshot(0))),
        );
        assert_eq!(owner.started(), ["design-checks"]);
        owner.end();
        assert!(owner.drained_within(Duration::from_secs(10)));
        assert_eq!(owner.take_panicked(), [] as [&str; 0]);
        // The worker has posted the reply, but the window has yet to pump it.
        RenderContext::stop(&ctx);
        pump(1);
        assert!(current_inputs().is_none());
        assert_eq!(ui.global::<VerdictModel>().get_level(), -1);
        window_local::release_all();
    });
}

/// An editor that holds the brilliant as the saved design of a library row does.
fn state_with_row() -> (tempfile::TempDir, RefCell<EditorState>, CatalogueSource) {
    let directory = tempfile::tempdir().expect("a scratch folder");
    let path = directory.path().join("vault.sqlite");
    let db = Database::new(path.to_str()).expect("the library opens");
    let entry = FacetingDiagramEntry {
        title: "Stored".into(),
        url: "local://stored.asc".into(),
        design_id: String::new(),
    };
    let id = db
        .save_diagram_entry(&entry, "local-import")
        .expect("the entry saves");
    let source = CatalogueSource::capture(&db, id)
        .expect("the row reads")
        .expect("the row exists");
    let mut state = editor();
    state
        .document_epoch()
        .seed_catalogue_source(source.clone(), Some(state.content_revision()));
    state.source_entry_id = Some(id);
    (directory, RefCell::new(state), source)
}

#[test]
fn a_held_editor_costs_the_row_and_not_the_document() {
    let (_directory, state, source) = state_with_row();
    let watch = state.borrow().design_watch();
    let generation = Arc::clone(&state.borrow().generation);
    let expected = DesignKey::of(&state.borrow());

    assert_eq!(saved_row(&state), Some(source));
    assert_eq!(key_of(&watch, &generation), expected);

    let held = state.borrow_mut();
    assert_eq!(saved_row(&state), None);
    assert_eq!(key_of(&watch, &generation), expected);
    drop(held);
}

#[test]
fn an_edited_design_hands_over_no_row() {
    let (_directory, state, _source) = state_with_row();
    state
        .borrow_mut()
        .session
        .try_apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(5.0),
        })
        .expect("applies");
    assert_eq!(saved_row(&state), None, "unsaved edits");
    assert_eq!(
        saved_row(&RefCell::new(EditorState::fresh())),
        None,
        "no row"
    );
}

#[test]
fn the_hand_over_of_a_solve_is_seen_while_its_job_waits() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        assert!(!solve_is_landing(), "no solve yet");
        DEBOUNCE.with(|timer| timer.start(TimerMode::SingleShot, REQUEST_DEBOUNCE, || {}));
        assert!(solve_is_landing(), "a solve reached the panel");
        mark_stale(&ui);
        assert!(!solve_is_landing(), "an edit stopped it");
        DEBOUNCE.with(|timer| timer.start(TimerMode::SingleShot, REQUEST_DEBOUNCE, || {}));
        pump(200);
        assert!(!solve_is_landing(), "the job started");
    });
}
