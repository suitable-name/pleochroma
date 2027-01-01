use super::*;
use crate::gui::background::{OrderedWorker, Posted, Reply};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
use pleochroma_editor::cutting_mode::{CuttingStep, progress::StepState};
use pleochroma_vault::model::cut_progress::CutProgressMark;
use std::{cell::RefCell, rc::Rc, sync::Arc};

const DESIGN: &str = "0b9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10";

fn database() -> Arc<Mutex<Database>> {
    Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("an in-memory database"),
    ))
}

fn mark(key: &str) -> MarkChange {
    MarkChange::Mark {
        key: key.to_owned(),
        signature: "abc".to_owned(),
    }
}

/// The jobs run in the order they were asked, on the worker thread, so a
/// load queued after a save answers with what the save stored (a load racing the save would show
/// the old marks).
#[test]
fn a_load_queued_after_a_save_sees_the_saved_marks() {
    let plan = round_plan(96);
    let db = database();
    let worker = OrderedWorker::new("cutting-mode-progress");
    let posted = Posted::default();
    let answers = Rc::new(RefCell::new(Vec::new()));
    let save = Job::Save {
        uuid: DESIGN.to_owned(),
        changes: vec![mark("t1")],
    };
    for job in [save, load_job(&plan)] {
        let answers = Rc::clone(&answers);
        let reply = Reply::expect_with(posted.poster(), move |answer| {
            answers.borrow_mut().push(answer);
        });
        let db = Arc::clone(&db);
        worker.submit(reply, move || run(&db, &job, 1));
    }
    posted.wait_for(2);
    assert_eq!(posted.land(), 2);
    let mut answers = answers.borrow_mut().drain(..).collect::<Vec<_>>().into_iter();
    assert!(matches!(answers.next(), Some(Ok(Done::Saved))));
    let Some(Ok(Done::Loaded(Ok(progress)))) = answers.next() else {
        panic!("the load answers with the stored marks");
    };
    assert_eq!(
        progress,
        Progress::from_marks([("t1".to_owned(), "abc".to_owned())])
    );
}

/// A refused write answers with what the library holds now, not with the marks the screen
/// assumed, so the page can be redrawn from the stored state without another library call on the
/// UI thread.
#[test]
fn a_refused_write_answers_with_the_marks_stored_now() {
    let db = database();
    let stored = run(
        &db,
        &Job::Save {
            uuid: DESIGN.to_owned(),
            changes: vec![mark("t1")],
        },
        1,
    );
    assert!(matches!(stored, Done::Saved));
    // The second group fails in the middle (an empty fingerprint), so none of it stays.
    let refused = run(
        &db,
        &Job::Save {
            uuid: DESIGN.to_owned(),
            changes: vec![
                mark("t2"),
                MarkChange::Mark {
                    key: "t3".to_owned(),
                    signature: String::new(),
                },
            ],
        },
        2,
    );
    let Done::Failed {
        error,
        stored: Ok(progress),
    } = refused
    else {
        panic!("the write is refused and the stored marks are read back");
    };
    assert_ne!(error.len(), 0);
    assert_eq!(
        progress,
        Progress::from_marks([("t1".to_owned(), "abc".to_owned())])
    );
    assert!(matches!(
        run(
            &db,
            &Job::Clear {
                uuid: DESIGN.to_owned()
            },
            3
        ),
        Done::Cleared
    ));
}

/// One write is in flight at a time, and its answer is current only for its own token; a
/// design or step change in between makes it stale.
#[test]
fn an_answer_is_current_only_for_the_action_in_flight() {
    let mut actions = Actions::default();
    let first = actions.begin().expect("nothing is in flight");
    assert!(
        actions.begin().is_none(),
        "a second write waits for the first"
    );
    assert!(
        !actions.complete(first + 1),
        "another token is not the one waited for"
    );
    assert!(actions.complete(first));
    assert!(!actions.complete(first), "an answer counts once");

    let second = actions.begin().expect("the slot is free again");
    assert!(second > first, "tokens are never reused");
    actions.invalidate();
    assert!(
        !actions.complete(second),
        "a change in between makes the answer stale"
    );
    let third = actions
        .begin()
        .expect("an invalidated action no longer blocks");
    assert!(third > second);
}

// Unsized round brilliant. Frozen FNV-1a fingerprints from the v1 cutting-sheet tokens
// and v2 gear-96 tokens, independent of the plan's computed fingerprints.
const TABLE_V1: &str = "2442f7903c115d02";
const TABLE_V2: &str = "2:a354eb12e4eb9915:0.320000:-";
const CROWN_V1: &str = "fbcd088ee4edff64";
const CROWN_V2: &str = "2:9b747d7b8a3adbd8:0.590000:-";
const OTHER: &str = "7c3d2f19-8a64-4e0b-b1d5-9f2a6c4e8d73";

fn round_plan(gear: i32) -> Arc<CuttingPlan> {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.meta.gear_teeth = gear;
    Arc::new(super::super::preparation::prepare(&design, &[]).expect("the pinned tiers solve"))
}

fn step<'a>(plan: &'a CuttingPlan, name: &str) -> &'a CuttingStep {
    plan.steps
        .iter()
        .find(|step| step.name == name)
        .expect("fixture tier")
}

fn load_job(plan: &Arc<CuttingPlan>) -> Job {
    Job::Load {
        uuid: DESIGN.to_owned(),
        plan: Arc::downgrade(plan),
    }
}

fn load_plan(db: &Mutex<Database>, plan: &Arc<CuttingPlan>) -> Progress {
    let Done::Loaded(Ok(progress)) = run(db, &load_job(plan), 99) else {
        panic!("the library should load and upgrade the progress");
    };
    progress
}

fn rows(db: &Mutex<Database>, uuid: &str) -> Vec<CutProgressMark> {
    db.lock()
        .expect("lock library")
        .cut_progress(uuid)
        .expect("read rows")
}

fn seed(db: &Mutex<Database>, plan: &CuttingPlan) {
    let table = step(plan, "Table");
    let crown = step(plan, "Crown Main");
    let library = db.lock().expect("lock library");
    for (key, signature, time) in [
        (table.key.as_str(), TABLE_V1, 1),
        (crown.indices[0].key.as_str(), CROWN_V1, 2),
        (crown.key.as_str(), TABLE_V1, 3), // wrong hash for this step
        (crown.indices[1].key.as_str(), "malformed", 4),
        (crown.indices[2].key.as_str(), CROWN_V2, 5),
        ("unrelated", TABLE_V1, 6),
    ] {
        library
            .mark_step_done(DESIGN, key, signature, time)
            .expect("seed progress");
    }
    library
        .mark_step_done(OTHER, &table.key, TABLE_V1, 7)
        .expect("seed other design");
}

#[test]
fn legacy_marks_and_ticks_upgrade_once_and_reopen_with_the_signed_gear() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let file = dir.path().join("progress.sqlite");
    let path = file.to_str().expect("UTF-8 path");
    let db = Mutex::new(Database::new(Some(path)).expect("create library"));
    let plan = round_plan(96);
    seed(&db, &plan);
    let mut expected = rows(&db, DESIGN);
    TABLE_V2.clone_into(&mut expected[0].step_signature);
    CROWN_V2.clone_into(&mut expected[1].step_signature);
    let other = rows(&db, OTHER);

    let progress = load_plan(&db, &plan);
    let crown = step(&plan, "Crown Main");
    assert_eq!(progress.state(step(&plan, "Table")), StepState::Done);
    assert_eq!(progress.state(crown), StepState::Changed);
    assert!(progress.chip_ticked(crown, 0));
    assert!(!progress.chip_ticked(crown, 1));
    assert!(progress.chip_ticked(crown, 2));
    assert_eq!(progress.done_count(&plan.steps), 1);
    assert_eq!(rows(&db, DESIGN), expected, "only two signatures change");
    assert_eq!(rows(&db, OTHER), other);
    drop(db);

    // Every attempted rewrite would fail on this connection, even with identical values.
    let reopened = Mutex::new(Database::open_read_only(path).expect("reopen library"));
    assert_eq!(rows(&reopened, DESIGN), expected);
    assert_eq!(load_plan(&reopened, &plan), progress);
    assert_eq!(load_plan(&reopened, &plan), progress);
    let reversed = round_plan(-96);
    let changed = load_plan(&reopened, &reversed);
    assert_eq!(changed.state(step(&reversed, "Table")), StepState::Changed);
    assert!(!changed.chip_ticked(step(&reversed, "Crown Main"), 0));
    assert_eq!(rows(&reopened, DESIGN), expected);
    assert_eq!(rows(&reopened, OTHER), other);
}

#[test]
fn a_refused_upgrade_rolls_back_the_group_and_returns_the_original_marks() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let file = dir.path().join("progress.sqlite");
    let path = file.to_str().expect("UTF-8 path");
    let db = Mutex::new(Database::new(Some(path)).expect("create library"));
    let plan = round_plan(96);
    seed(&db, &plan);
    let before = rows(&db, DESIGN);
    let original = store::load(&db, DESIGN).expect("read original progress");
    let connection = rusqlite::Connection::open(path).expect("open fixture");
    connection
        .execute_batch(
            "CREATE TRIGGER refuse_second BEFORE INSERT ON design_cut_progress
             WHEN EXISTS (SELECT 1 FROM design_cut_progress
                          WHERE done_at IN (1, 2) AND step_signature LIKE '2:%')
             BEGIN SELECT RAISE(ABORT, 'second upgrade refused'); END;",
        )
        .expect("install failure after the first upgrade");
    let Done::Failed {
        error,
        stored: Ok(stored),
    } = run(&db, &load_job(&plan), 99)
    else {
        panic!("the error and original progress must reach the window");
    };
    assert!(error.contains("second upgrade refused"), "{error}");
    assert_eq!(stored, original);
    assert_eq!(rows(&db, DESIGN), before);
    connection
        .execute_batch("DROP TRIGGER refuse_second")
        .expect("permit retries");
    let retried = load_plan(&db, &plan);
    let table = step(&plan, "Table");
    let crown = step(&plan, "Crown Main");
    assert_eq!(retried.state(table), StepState::Done);
    assert!(retried.chip_ticked(crown, 0));
    let steps = [table.clone(), crown.clone()];
    assert_eq!(stored.resume_position(&steps), 0);
    assert_eq!(retried.resume_position(&steps), 1);
}

#[test]
fn a_superseded_load_cannot_upgrade_stored_marks() {
    let db = database();
    let plan = round_plan(96);
    seed(&db, &plan);
    let before = rows(&db, DESIGN);
    let pending = load_job(&plan);
    drop(plan);
    assert!(matches!(run(&db, &pending, 99), Done::Loaded(Ok(_))));
    assert_eq!(rows(&db, DESIGN), before);
}
