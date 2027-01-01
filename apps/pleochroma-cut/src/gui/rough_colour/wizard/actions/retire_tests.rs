//! The real prepare, restore and save work of the wizard,
//! held at its own boundary while a view is removed, the plan is switched or Cancel is pressed.

use super::{
    super::{
        flow::BandChange,
        host::{Delivery, delivery, progress_allowed},
        state::{LoadedColour, State},
        test_fixtures::{context, cube, image, one_view_rig, ready_state},
        typed::TypedInputs,
        work::{SceneData, ViewFiles},
    },
    load_stored, masks_with_band,
    photos::prepare_jobs,
    trace_cache::CacheBound,
    zones::job_setup,
};
use crate::gui::{
    rough_colour::{
        accept_guard::{AcceptError, FitWrite, write_fit},
        test_store::save_colour,
    },
    vault_desk::Vault,
};
use pleochroma_cut_core::rough_plan::{
    locate::Rigid,
    photometry::{WorkingGrid, flag, stone_region},
    zoned_plan::{RoughColour, ZONING_FORMAT_VERSION},
};
use pleochroma_vault::{db::sqlite::Database, model::zoning::ColourRevision};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

const TICKET: u64 = 5;

fn colour(created: i64) -> RoughColour {
    RoughColour {
        zoned: State::new().geometry_or_empty(),
        fit_json: "{}".to_owned(),
        version: ZONING_FORMAT_VERSION,
        created,
    }
}

/// A vault with a plan that has a color and two cached views.
fn vault() -> (Arc<Mutex<Database>>, i64) {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    let plan = db.save_rough_plan("Plan", 1, "{}", "s", 1).expect("a plan");
    save_colour(&db, plan, &colour(1), &[(0, &image(4, 3)), (1, &image(4, 3))]);
    (Arc::new(Mutex::new(db)), plan)
}

fn stored(db: &Mutex<Database>, plan: i64) -> ColourRevision {
    db.lock()
        .expect("vault")
        .colour_revision(plan)
        .expect("a revision")
}

fn unsaved(revision: ColourRevision) -> LoadedColour {
    LoadedColour {
        revision,
        plan_saved: false,
    }
}

/// A cancelled mask job says so, and the report of the next fit names the band the masks have.
#[test]
fn a_cancelled_band_leaves_no_trace() {
    let mut state = ready_state();
    let BandChange::Recompute { data, views } = state.change_band(8) else {
        panic!("two original views need new masks");
    };
    let cancelled = masks_with_band(&views, &data, 8, &AtomicBool::new(true), &|_, _| {});
    assert_eq!(cancelled.err(), Some("Cancelled.".to_owned()));
    state.inputs = TypedInputs {
        panel_setback_mm: 10.0,
        panel_size_mm: 100.0,
        planned_mm: 8.0,
        ..TypedInputs::default()
    };
    let job = job_setup(
        &mut state,
        None,
        CacheBound::for_dir(std::env::temp_dir().join("pleochroma-unused-trace-cache")),
    )
    .expect("a setup");
    let lines = crate::gui::rough_colour::wizard::flow::setup_lines(
        &state
            .capture_fit_settings(&job.setup)
            .expect("a planner context"),
    );
    assert!(
        lines.iter().any(|line| line == "Edge band: 3 px"),
        "{lines:?}"
    );
}

#[test]
fn a_mask_that_cannot_be_made_is_an_error() {
    let data = SceneData::new(cube(), one_view_rig(), Rigid::IDENTITY);
    let scene = data.scene().expect("a usable rig");
    let region = stone_region(&scene, 0, 0.05).expect("the cube is in the picture");
    let grid = WorkingGrid::fit(region, 40).expect("a grid");
    let go = AtomicBool::new(false);
    let said = std::cell::RefCell::new(Vec::new());
    let sink = |line: String, _: f32| said.borrow_mut().push(line);
    let front = [(0, "front".to_owned(), grid)];

    let masks = masks_with_band(&front, &data, 8, &go, &sink).expect("a good view");
    assert_eq!(masks.len(), 1);
    assert_eq!(masks[0].0, 0);
    assert!(masks[0].1.count(flag::EDGE_BAND) > 0);
    assert_eq!(*said.borrow(), ["Masks of front..."]);

    let missing = [(3, "B".to_owned(), grid)];
    let refused = masks_with_band(&missing, &data, 8, &go, &sink);
    assert_eq!(refused.err(), Some("B: the rig has no such view".to_owned()));

    let mut unaligned = data.clone();
    unaligned.alignment.translation = [f64::NAN; 3];
    let refused = masks_with_band(&front, &unaligned, 8, &go, &sink);
    assert!(refused.is_err_and(|message| message.starts_with("front: ")));

    let none = masks_with_band(&[], &data, 8, &go, &sink);
    assert_eq!(none.map(|masks| masks.len()), Ok(0));
}

/// A window on `plan` with job [`TICKET`] running.
fn working(plan: i64) -> (State, Arc<AtomicBool>) {
    let mut state = State::new();
    state.context = Some(context(1, Some(plan)));
    let cancel = Arc::new(AtomicBool::new(false));
    assert!(state.begin_job(TICKET, Arc::clone(&cancel)));
    assert!(progress_allowed(&state, TICKET));
    (state, cancel)
}

/// Picks a rig of one view, which removes seven of the eight default views.
fn remove_views(state: &mut State) {
    state.rigs = vec![one_view_rig()];
    state.rig_index = Some(0);
    state.sync_views();
}

fn switch_plan(state: &mut State) {
    state.adopt_plan_id(&context(1, Some(99)));
}

fn press_cancel(state: &mut State) {
    if let Some(job) = &state.job {
        job.cancel.store(true, Ordering::Relaxed);
    }
}

/// One way the running job's inputs go away, with what the delivery must then be.
type Change = (fn(&mut State), Delivery);

fn pick_file(state: &mut State) {
    assert!(state.change_files(0, |files| files.stone = Some("other.png".into())));
}

/// The four ways the running job's inputs go away.
fn changes() -> [Change; 4] {
    [
        (remove_views, Delivery::Retired),
        (switch_plan, Delivery::Retired),
        (press_cancel, Delivery::Cancelled),
        (pick_file, Delivery::Retired),
    ]
}

/// A restore held before it reads the library stops without a result after
/// each change, and neither progress nor its result is accepted. It failed when a removed view
/// or a switched plan did not stop the job, and when a Cancel let progress through.
#[test]
fn a_held_restore_is_retired_and_reads_nothing_back() {
    let (db, plan) = vault();
    // Made before a test holds the shared lock: opening it takes that lock once.
    let library = Vault::for_test(Arc::clone(&db), None);
    for (change, expected) in changes() {
        let (mut state, cancel) = working(plan);
        let guard = db.lock().expect("vault");
        let worker = std::thread::spawn({
            let (library, cancel) = (library.clone(), Arc::clone(&cancel));
            move || load_stored(&library, plan, &cancel)
        });
        change(&mut state);
        drop(guard);
        let result = worker.join().expect("the worker did not panic");
        assert_eq!(result.err(), Some("Cancelled.".to_owned()));
        assert!(!progress_allowed(&state, TICKET));
        assert_eq!(delivery(&state, TICKET, false), expected);
    }
    // Control: an undisturbed restore delivers both views.
    let (state, cancel) = working(plan);
    let restored = load_stored(&library, plan, &cancel)
        .expect("readable")
        .expect("a color");
    assert_eq!(restored.views.len(), 2);
    assert_eq!(delivery(&state, TICKET, false), Delivery::Apply);
}

/// A save held before its write writes nothing after a view is removed, the
/// plan is switched or Cancel is pressed. It failed when only the Cancel button raised the flag
/// the write checks.
#[test]
fn a_held_save_writes_nothing_after_its_inputs_change() {
    let (db, plan) = vault();
    let before = stored(&db, plan);
    // Made before a test holds the shared lock: opening it takes that lock once.
    let library = Vault::for_test(Arc::clone(&db), None);
    let save = |library: Vault, cancel: Arc<AtomicBool>, loaded: ColourRevision| {
        std::thread::spawn(move || {
            let fit = FitWrite {
                plan_id: plan,
                colour: colour(2),
                photos: vec![(0, image(4, 3))],
                keep_cached: false,
                loaded: Some(unsaved(loaded)),
            };
            write_fit(&library, fit, &cancel, |_| Ok(()))
        })
    };
    for (change, _) in changes() {
        let (mut state, cancel) = working(plan);
        let guard = db.lock().expect("vault");
        let worker = save(library.clone(), cancel, before.clone());
        change(&mut state);
        drop(guard);
        let result = worker.join().expect("the worker did not panic");
        assert_eq!(
            result.err(),
            Some(AcceptError::Stopped("Cancelled.".to_owned()))
        );
        assert!(!progress_allowed(&state, TICKET));
        assert_eq!(stored(&db, plan), before, "nothing was written");
    }
    // Control: the undisturbed save replaces the color.
    let (state, cancel) = working(plan);
    let written = save(library, cancel, before)
        .join()
        .expect("the worker did not panic")
        .expect("stored");
    assert_eq!(written, stored(&db, plan));
    assert!(written.photos.iter().all(|photo| photo.view == 0));
    assert_eq!(written.colour.map(|row| row.created), Some(2));
    assert_eq!(delivery(&state, TICKET, true), Delivery::Apply);
}

#[test]
fn a_finished_write_reaches_the_state_after_its_inputs_changed() {
    let (db, plan) = vault();
    let library = Vault::for_test(Arc::clone(&db), None);
    let fit = FitWrite {
        plan_id: plan,
        colour: colour(2),
        photos: vec![(0, image(4, 3))],
        keep_cached: false,
        loaded: Some(unsaved(stored(&db, plan))),
    };
    let written = write_fit(&library, fit, &AtomicBool::new(false), |_| Ok(())).expect("stored");
    let write = |state: &mut State| {
        state.colour_conflict = true;
        state.note_stored(plan, written.clone());
    };

    let (mut views_removed, _) = working(plan);
    remove_views(&mut views_removed);
    write(&mut views_removed);
    assert_eq!(delivery(&views_removed, TICKET, true), Delivery::Retired);
    let noted = views_removed.loaded_colour.map(|loaded| loaded.revision);
    assert_eq!(noted, Some(written.clone()));
    assert!(!views_removed.colour_conflict);

    let (mut other_plan, _) = working(plan);
    switch_plan(&mut other_plan);
    write(&mut other_plan);
    let (mut no_context, _) = working(plan);
    no_context.context = None;
    write(&mut no_context);
    for state in [other_plan, no_context] {
        assert!(state.loaded_colour.is_none());
        assert!(state.colour_conflict);
    }
}

/// A prepare held at its progress report while its inputs change never
/// delivers its views. It failed when a result that finished after a Cancel was still applied.
#[test]
fn a_held_prepare_never_delivers_after_its_inputs_change() {
    let data = SceneData::new(cube(), one_view_rig(), Rigid::IDENTITY);
    let missing = ViewFiles {
        stone: Some("no-such-stone.png".into()),
        white: vec!["no-such-white.png".into()],
        ..ViewFiles::default()
    };
    // `held` is the view whose progress report holds the worker: 0 leaves a second view for the
    // Cancel check, 1 lets the work finish although the change arrived.
    for held in [0, 1] {
        for (change, expected) in changes() {
            let (mut state, cancel) = working(1);
            let (reached_tx, reached_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel::<()>();
            let worker = std::thread::spawn({
                let jobs = vec![
                    (0, "A".to_owned(), missing.clone()),
                    (1, "B".to_owned(), missing.clone()),
                ];
                let (data, cancel) = (data.clone(), Arc::clone(&cancel));
                move || {
                    let calls = std::cell::Cell::new(0);
                    prepare_jobs(jobs, &data, 3, &cancel, &|_, _| {
                        if calls.replace(calls.get() + 1) == held {
                            reached_tx.send(()).expect("the test waits");
                            release_rx.recv().expect("the test releases");
                        }
                    })
                }
            });
            reached_rx.recv().expect("the worker reached the boundary");
            change(&mut state);
            release_tx.send(()).expect("the worker waits");
            let result = worker.join().expect("the worker did not panic");
            assert_eq!(result.is_ok(), held == 1);
            assert!(!progress_allowed(&state, TICKET));
            assert_eq!(delivery(&state, TICKET, false), expected);
        }
    }
}
