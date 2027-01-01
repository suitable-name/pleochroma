//! The cold part of an editor hand-off runs on its own thread, from one snapshot of the design.

use super::{
    tests::{done, memory_db, session_of_two_results, target_with, turned_pose},
    *,
};
use crate::{
    MessageModel,
    gui::{
        rough_colour::{
            preview::{PlanColorRead, PreviewInputs, StoredColor},
            store::PoseChoices,
            test_store::{LibraryFile, save_colour, save_rows},
        },
        rough_plan::{
            host::{close_planner_window, host_for_test},
            run::ResultsSource,
            zoning_hooks::stage_job,
        },
        window_front::raised_windows,
    },
};
use pleochroma_cut_core::rough_plan::{
    DesignPlacement,
    zoned_plan::{RoughColour, ZONING_FORMAT_VERSION},
};
use slint::Model;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_vault::model::entry::FacetingDiagramEntry;
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

/// The bound that turns a hang into a failure; a passing run never waits for it.
const HANG: Duration = Duration::from_secs(60);

/// The half widths along x of the design at library revisions 2 and 3; the other half
/// extents are 1.5 and 3.0, so the shorter horizontal side (the caliper width) is twice it.
const fn half_width(revision: usize) -> f64 {
    if revision == 2 { 2.0 } else { 2.5 }
}

/// The box of library revision `revision`, lifted by the revision along y so its placement
/// names the revision too.
fn box_of(revision: usize) -> Vec<(DVec3, f64)> {
    let lift = if revision == 2 { 2.0 } else { 3.0 };
    vec![
        (DVec3::X, half_width(revision)),
        (DVec3::NEG_X, half_width(revision)),
        (DVec3::Y, 1.5 + lift),
        (DVec3::NEG_Y, 1.5 - lift),
        (DVec3::Z, 3.0),
        (DVec3::NEG_Z, 3.0),
    ]
}

fn job_of(designs: DesignSource, db: &Arc<Mutex<Database>>) -> HandoffJob {
    HandoffJob {
        designs,
        picked: pick_stone(&session_of_two_results(), 0, 0).expect("design 9"),
        rough: None,
        known: None,
        material_name: "Sapphire".to_string(),
        db: Arc::clone(db),
        stage: None,
        use_color: false,
    }
}

/// Holds the vault on a thread of its own until the sender is used.
fn hold_vault(db: &Arc<Mutex<Database>>) -> (mpsc::Sender<()>, std::thread::JoinHandle<()>) {
    let (held_tx, held_rx) = mpsc::channel();
    let (free_tx, free_rx) = mpsc::channel::<()>();
    let db = Arc::clone(db);
    let holder = std::thread::spawn(move || {
        let guard = db.lock().expect("the vault");
        held_tx.send(()).expect("the test listens");
        let _ = free_rx.recv_timeout(HANG);
        drop(guard);
    });
    held_rx.recv_timeout(HANG).expect("the vault is held");
    (free_tx, holder)
}

/// The color staging is a cold step of its own (the material of the plan is
/// already known, so nothing else reads the vault); fails when it runs on the caller's thread.
#[test]
fn the_color_is_staged_on_the_hand_offs_own_thread() {
    let db = memory_db();
    let designs = DesignSource::from_planes(memory_db(), |_id| Ok((box_of(2), 2)));
    let pale = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![
        AbsorptionBand::new(480.0, 40.0, 0.02),
    ])));
    let inputs = PreviewInputs {
        plan_id: 1,
        rough_zoned: pale,
    };
    let inputs = Arc::new(inputs);
    let stage = |inputs: &Arc<PreviewInputs>| {
        StageJob::for_test(
            Arc::clone(inputs),
            "Pebble".to_string(),
            "Unobtainium".to_string(),
        )
    };
    let mut job = job_of(designs, &db);
    job.known = Some(GemMaterial::diamond());
    job.stage = Some(stage(&inputs));

    let (free_tx, holder) = hold_vault(&db);
    let (done_tx, done_rx) = mpsc::channel();
    let handoff = std::thread::spawn(move || {
        let _ = done_tx.send(prepare_handoff(job));
    });
    assert!(
        db.try_lock().is_err(),
        "the caller got control back while the vault was still held"
    );
    assert!(
        done_rx.try_recv().is_err(),
        "the staging waits for the vault"
    );
    free_tx.send(()).expect("the holder waits");
    holder.join().expect("the holder ends");

    let done = done_rx.recv_timeout(HANG).expect("the hand-off ends");
    handoff.join().expect("the hand-off worker exits");
    let staged = done.staged.expect("the color was asked for");
    let refusal = staged.expect_err("the material is not there");
    assert_eq!(
        refusal,
        "The plan's material 'Unobtainium' is not in the library, so the color of this stone \
         cannot be made into a material."
    );

    // A library that cannot be read says so instead.
    let library = LibraryFile::new();
    let db = Arc::new(library.window());
    rusqlite::Connection::open(&library.path)
        .expect("a second handle")
        .execute_batch("DROP TABLE custom_gem_materials")
        .expect("dropped");
    let designs = DesignSource::from_planes(memory_db(), |_id| Ok((box_of(2), 2)));
    let mut job = job_of(designs, &db);
    job.known = Some(GemMaterial::diamond());
    job.stage = Some(stage(&inputs));
    let staged = prepare_handoff(job).staged.expect("the color was asked for");
    let refusal = staged.expect_err("the library cannot be read");
    assert!(
        refusal.starts_with("The material 'Unobtainium' could not be read from the library"),
        "{refusal}"
    );
}

/// Results without a color, and results that are no saved plan, have no color to stage.
#[test]
fn no_color_is_staged_without_a_color_or_a_saved_plan() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (main, host) = host_for_test(&memory_db());
        *host.session.borrow_mut() = session_of_two_results();
        let planned = pick_stone(&host.session.borrow(), 0, 0).expect("design 9");
        assert_eq!(planned.plan_name, None);
        let mut saved = planned;
        saved.plan_name = Some("Pebble".to_owned());
        let loaded = ResultsSource::Loaded {
            plan_id: 1,
            name: "Pebble".to_owned(),
            created_at: 1,
        };
        host.session.borrow_mut().run.shown.source = loaded.clone();

        assert!(
            stage_job(&host.session.borrow(), &saved).is_none(),
            "no color"
        );
        host.session
            .borrow_mut()
            .run
            .shown
            .color
            .take(PlanColorRead {
                poses: PoseChoices::new(),
                option: crate::gui::rough_colour::preview::PoseOption::Keep,
                color: StoredColor::Ready(Arc::new(PreviewInputs {
                    plan_id: 1,
                    rough_zoned: ZonedAbsorption::new(ZoneAbsorption::per_mm(
                        AbsorptionTensor::isotropic(Vec::new()),
                    )),
                })),
            });
        host.session.borrow_mut().run.shown.source = ResultsSource::Planned;
        assert!(
            stage_job(&host.session.borrow(), &saved).is_none(),
            "not a saved plan"
        );
        host.session.borrow_mut().run.shown.source = loaded;
        assert!(stage_job(&host.session.borrow(), &saved).is_some());

        drop(main);
        close_planner_window();
    });
}

/// Fails when the vault or the design is read on the caller's thread (the
/// spawn then returns only after the vault is released or the loader has given up), or when
/// width and placement do not come from one read of the revision current at the read.
#[test]
fn a_cold_design_is_loaded_on_the_hand_offs_own_thread_from_one_read() {
    let db = memory_db();
    let revision = Arc::new(AtomicUsize::new(1));
    let reads = Arc::new(AtomicUsize::new(0));
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Mutex::new(release_rx);
    let designs = {
        let (revision, reads) = (Arc::clone(&revision), Arc::clone(&reads));
        DesignSource::from_planes(memory_db(), move |_id| {
            reads.fetch_add(1, Ordering::SeqCst);
            entered_tx.send(()).map_err(drop)?;
            release_rx
                .lock()
                .expect("one reader at a time")
                .recv_timeout(HANG)
                .map_err(drop)?;
            let now = revision.load(Ordering::SeqCst);
            let stamp = i64::try_from(now).map_err(drop)?;
            Ok((box_of(now), stamp))
        })
    };

    // Another thread holds the vault while the hand-off is started.
    let (free_tx, holder) = hold_vault(&db);
    let (done_tx, done_rx) = mpsc::channel();
    let job = job_of(designs, &db);
    let handoff = std::thread::spawn(move || {
        let _ = done_tx.send(prepare_handoff(job));
    });
    assert!(
        db.try_lock().is_err(),
        "the caller got control back while the vault was still held"
    );
    free_tx.send(()).expect("the holder waits");
    holder.join().expect("the holder ends");

    entered_rx.recv_timeout(HANG).expect("the design is read");
    // The caller keeps running while the design is being read, and may change the library.
    assert!(done_rx.try_recv().is_err(), "nothing is delivered yet");
    revision.store(2, Ordering::SeqCst);
    release_tx.send(()).expect("the loader waits");
    let done = done_rx.recv_timeout(HANG).expect("the hand-off ends");
    handoff.join().expect("the hand-off worker exits");

    let target = done.target.expect("the design was read");
    assert_eq!(reads.load(Ordering::SeqCst), 1, "one read for everything");
    assert_eq!(done.design_revision, Some(2), "the revision of that read");
    assert!((target.info.width_units - 4.0).abs() < 1e-6, "revision 2");
    assert!(
        (target.info.placement.centre_units[1] - 2.0).abs() < 1e-6,
        "the placement of the same revision: {:?}",
        target.info.placement
    );
    // The stone's pose has one millimetre per unit.
    assert!((target.girdle_mm() - 4.0).abs() < 1e-6);
}

/// The control. A design cached at an older library revision is read again
/// by the next hand-off; fails when the cached mesh is handed over unchecked.
#[test]
fn a_design_whose_library_revision_changed_is_read_again() {
    let revision = Arc::new(AtomicUsize::new(2));
    let reads = Arc::new(AtomicUsize::new(0));
    let designs = {
        let (revision, reads) = (Arc::clone(&revision), Arc::clone(&reads));
        DesignSource::from_planes(memory_db(), move |_id| {
            reads.fetch_add(1, Ordering::SeqCst);
            let now = revision.load(Ordering::SeqCst);
            Ok((box_of(now), i64::try_from(now).map_err(drop)?))
        })
    };
    let (first, read_at) = designs.info(9).expect("revision 2");
    assert!((first.width_units - 4.0).abs() < 1e-6);
    assert_eq!(read_at, Some(2));
    revision.store(3, Ordering::SeqCst);
    let (second, _) = designs.info(9).expect("revision 3");
    assert!((second.width_units - 5.0).abs() < 1e-6);
    assert!((second.placement.centre_units[1] - 3.0).abs() < 1e-6);
    assert_eq!(reads.load(Ordering::SeqCst), 2);
}

/// The control with a real library row. An unchanged design is read once, a
/// saved-again one twice; fails when every hand-off reads the design again, or none does.
#[test]
fn an_unchanged_design_is_not_read_again_and_a_renamed_one_is() {
    let db = memory_db();
    let id = db
        .lock()
        .expect("the vault")
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Hand-off".to_string(),
                url: "local://hand-off.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry is saved");
    let reads = Arc::new(AtomicUsize::new(0));
    let designs = {
        let (stamps, reads) = (Arc::clone(&db), Arc::clone(&reads));
        DesignSource::from_planes(Arc::clone(&db), move |id| {
            reads.fetch_add(1, Ordering::SeqCst);
            let stamp = stamps.lock().map_err(drop)?.entry_updated_at(id);
            Ok((box_of(2), stamp.map_err(drop)?.ok_or(())?))
        })
    };
    let (_, first) = designs.info(id).expect("read");
    let (_, again) = designs.info(id).expect("cached");
    assert_eq!(first, again);
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "the unchanged design stays"
    );

    db.lock()
        .expect("the vault")
        .rename_diagram_entry(id, "Hand-off 2")
        .expect("renamed");
    let (_, renamed) = designs.info(id).expect("read again");
    assert_ne!(renamed, first);
    assert_eq!(reads.load(Ordering::SeqCst), 2);
}

/// A superseded request is not installed; fails when a hand-off's ticket
/// stays current after a newer one (or after the results changed).
#[test]
fn only_the_newest_hand_off_of_the_shown_results_stays_current() {
    let mut session = session_of_two_results();
    let first = next_ticket(&mut session);
    let current = |ticket, session: &Session| {
        matches!(overtaken(ticket, current_ticket(session)), Overtaken::No)
    };
    assert!(current(first, &session));
    let second = next_ticket(&mut session);
    assert!(!current(first, &session));
    assert!(current(second, &session));
    session.run.generation += 1;
    assert!(!current(second, &session));
}

/// A color every stone can take.
fn pale_colour() -> RoughColour {
    RoughColour {
        zoned: ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![
            AbsorptionBand::new(480.0, 40.0, 0.02),
        ]))),
        fit_json: "{}".to_owned(),
        version: ZONING_FORMAT_VERSION,
        created: 0,
    }
}

/// Two results of the saved plan `plan_id`, "Aqua", whose color is being read.
fn reading_session(plan_id: i64) -> Session {
    let mut session = session_of_two_results();
    session.run.shown.source = ResultsSource::Loaded {
        plan_id,
        name: "Aqua".to_owned(),
        created_at: 1,
    };
    session.run.shown.material_name = "Quartz".to_owned();
    session.run.shown.color.begin_read();
    session
}

/// What the worker of a hand-off from `session` stages out of `db`.
fn staged_from(
    session: &Session,
    db: &Arc<Mutex<Database>>,
) -> Option<Result<StagedAdoption, String>> {
    let picked = pick_stone(session, 0, 0).expect("design 9");
    let designs = DesignSource::from_planes(memory_db(), |_id| Ok((box_of(2), 2)));
    let mut job = job_of(designs, db);
    job.stage = stage_job(session, &picked);
    assert!(job.stage.is_some());
    job.picked = picked;
    prepare_handoff(job).staged
}

/// A library in memory with one saved plan, and that plan's id.
fn library_with_a_plan() -> (Arc<Mutex<Database>>, i64) {
    let db = memory_db();
    let plan_id = db
        .lock()
        .expect("the vault")
        .save_rough_plan("Aqua", 1, "{}", "s", 1)
        .expect("a plan");
    (db, plan_id)
}

/// While the window still reads the color, the worker of the hand-off reads it itself.
#[test]
fn a_hand_off_during_the_color_read_brings_the_color() {
    let (db, plan_id) = library_with_a_plan();
    save_colour(&db.lock().expect("the vault"), plan_id, &pale_colour(), &[]);
    let staged = staged_from(&reading_session(plan_id), &db)
        .expect("the color was asked for")
        .expect("staged");
    assert_eq!(staged.material_name(), "Aqua - Design #9 color");
}

#[test]
fn a_plan_without_a_color_stages_nothing_and_an_unusable_one_says_why() {
    const START: &str = "The plan's rough color cannot be used: ";
    let refused = |staged: Option<Result<StagedAdoption, String>>| match staged {
        Some(Err(text)) => text,
        Some(Ok(_)) => panic!("the color was staged"),
        None => panic!("no color was asked for"),
    };

    let (db, plan_id) = library_with_a_plan();
    assert!(staged_from(&reading_session(plan_id), &db).is_none());

    let library = db.lock().expect("the vault");
    save_colour(&library, plan_id, &pale_colour(), &[]);
    let mut row = library
        .load_rough_colour(plan_id)
        .expect("read")
        .expect("stored");
    row.zoned_json = "{".to_owned();
    save_rows(&library, &row, &[]);
    drop(library);
    let text = refused(staged_from(&reading_session(plan_id), &db));
    assert!(text.starts_with(START), "{text}");

    let library = LibraryFile::new();
    let file_db = Arc::new(library.window());
    rusqlite::Connection::open(&library.path)
        .expect("a second handle")
        .execute_batch(
            "DROP TABLE stone_pose_choice; CREATE TABLE stone_pose_choice (plan_id INTEGER);",
        )
        .expect("replaced");
    let text = refused(staged_from(&reading_session(library.plan), &file_db));
    assert!(text.starts_with(START), "{text}");

    let mut session = reading_session(plan_id);
    session.run.shown.color.take(PlanColorRead {
        poses: PoseChoices::new(),
        option: crate::gui::rough_colour::preview::PoseOption::Keep,
        color: StoredColor::Unusable("U.".to_owned()),
    });
    assert_eq!(refused(staged_from(&session, &db)), "U.");
}

/// The worker read the color itself and found none: the press is answered and nothing opens.
#[test]
fn a_use_color_whose_plan_has_no_color_after_all_is_answered() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        slint::ComponentHandle::show(&host.window).expect("the planner shows");
        let planner = host.window.global::<MessageModel>();
        let finish = |use_color| {
            planner.invoke_dismiss_newest();
            let ticket = next_ticket(&mut host.session.borrow_mut());
            let before = raised_windows().len();
            let target = target_with(turned_pose(), DesignPlacement::IDENTITY);
            let prepared = HandoffDone {
                use_color,
                ..done(Some(target))
            };
            finish_handoff(&host, ticket, Ok(prepared));
            raised_windows().split_off(before)
        };

        assert_eq!(finish(true), Vec::<&str>::new());
        assert_eq!(
            planner.get_text().as_str(),
            "These layouts have no rough color."
        );
        assert_eq!(planner.get_kind().as_str(), "info");

        assert_eq!(finish(false), ["MainWindow"]);
        assert_eq!(planner.get_text().as_str(), "");
        close_planner_window();
    });
}

/// The messages of the main window, newest first.
fn main_texts(main: &MainWindow) -> Vec<String> {
    main.global::<MessageModel>()
        .get_rows()
        .iter()
        .map(|row| row.text.to_string())
        .collect()
}

/// The planner answers what opens nothing, the main window what happens to a design that opens.
#[test]
fn the_end_of_a_hand_off_is_told_where_it_belongs() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (main, host) = host_for_test(&memory_db());
        slint::ComponentHandle::show(&host.window).expect("the planner shows");
        let planner = host.window.global::<MessageModel>();
        let finish = |prepared| {
            planner.invoke_dismiss_newest();
            let ticket = next_ticket(&mut host.session.borrow_mut());
            let before = raised_windows().len();
            finish_handoff(&host, ticket, prepared);
            raised_windows().split_off(before)
        };
        let target = || Some(target_with(turned_pose(), DesignPlacement::IDENTITY));
        let none: Vec<&str> = Vec::new();
        let failed = || Some(Err("No color fits.".to_string()));

        assert_eq!(finish(Err(Lost::NotStarted("refused".into()))), none);
        let text = planner.get_text();
        assert!(text.starts_with("Could not open the stone in the editor"), "{text}");
        assert!(text.contains("refused"), "{text}");
        assert_eq!(planner.get_kind().as_str(), "error");

        assert_eq!(finish(Ok(done(None))), none);
        assert_eq!(planner.get_text().as_str(), DESIGN_UNREADABLE);
        assert_eq!(planner.get_kind().as_str(), "error");

        let with_color = HandoffDone {
            use_color: true,
            staged: failed(),
            ..done(target())
        };
        assert_eq!(finish(Ok(with_color)), none);
        assert_eq!(planner.get_text().as_str(), "No color fits.");
        assert_eq!(planner.get_kind().as_str(), "error");

        let without_color = HandoffDone {
            staged: failed(),
            ..done(target())
        };
        assert_eq!(finish(Ok(without_color)), ["MainWindow"]);
        assert!(main_texts(&main).iter().any(|text| text == "No color fits."));

        let piece = HandoffDone {
            wants_preform: true,
            ..done(target())
        };
        assert_eq!(finish(Ok(piece)), ["MainWindow"]);
        assert!(main_texts(&main).iter().any(|text| text == PIECE_NOT_CLOSED));

        assert_eq!(finish(Ok(done(target()))), ["MainWindow"]);
        assert_eq!(planner.get_text().as_str(), "");

        // A shown window keeps itself alive, so it is closed before its handle goes.
        slint::ComponentHandle::hide(&main).expect("the main window hides");
        drop(main);
        assert_eq!(finish(Ok(done(None))), none);
        assert_eq!(planner.get_text().as_str(), "");
        close_planner_window();
    });
}
