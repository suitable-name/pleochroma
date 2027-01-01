//! The orientation job through the functions the planner calls, with a second connection to
//! the same library file as the other session.

use super::{PoseCommit, PoseJobs, PoseTicket, ScoredPoses, commit_poses, score_poses};
use crate::gui::rough_colour::{
    preview::PoseOption,
    store::{PoseChoices, load_pose_choices},
    test_store::{LibraryFile, layout_of, save_colour, stone_at, watermelon},
};
use pleochroma_cut_core::rough_plan::{
    RoughLayout,
    zoned_plan::{RoughColour, ZONING_FORMAT_VERSION, choose_poses},
};
use pleochroma_vault::{db::sqlite::Database, model::zoning::PoseRevision};
use std::sync::{Mutex, mpsc};

fn layout(stones: usize, exact_fit: bool) -> RoughLayout {
    layout_of(vec![stone_at([0.0; 3]); stones], exact_fit)
}

/// Two stones, an exact fit that never turns, and one more stone.
fn layouts() -> Vec<RoughLayout> {
    vec![layout(2, false), layout(1, true), layout(1, false)]
}

/// The poses "Best color" stores for [`layouts`]: every stone that may turn takes pose 1.
fn turned() -> PoseChoices {
    [((0, 0), 1), ((0, 1), 1), ((2, 0), 1)]
        .into_iter()
        .collect()
}

/// The library file with the shared color, and the connection of the window under test.
struct Library {
    file: LibraryFile,
    plan: i64,
    db: Mutex<Database>,
}

impl Library {
    fn new() -> Self {
        let file = LibraryFile::new();
        let db = file.window();
        save_colour(
            &file.open(),
            file.plan,
            &RoughColour {
                zoned: watermelon(),
                fit_json: "{}".to_owned(),
                version: ZONING_FORMAT_VERSION,
                created: 1,
            },
            &[],
        );
        Self {
            plan: file.plan,
            file,
            db,
        }
    }

    fn other(&self) -> Database {
        self.file.open()
    }

    fn choices(&self) -> PoseChoices {
        load_pose_choices(&self.other(), self.plan).expect("readable")
    }

    fn revision(&self) -> PoseRevision {
        self.db
            .lock()
            .expect("vault")
            .pose_revision(self.plan)
            .expect("readable")
    }

    fn score(&self, option: PoseOption) -> ScoredPoses {
        score_poses(
            self.revision(),
            self.plan,
            &layouts(),
            option,
            choose_poses,
        )
        .expect("scored")
    }

    /// Another session's job that stores `poses` for the stones of result `layout_index` and
    /// nothing for the other results.
    fn store_elsewhere(&self, layout_index: usize, poses: &[u8]) {
        let other = self.other();
        let layouts = vec![layout(poses.len(), false); layout_index + 1];
        let calls = std::cell::Cell::new(0);
        let scored = score_poses(
            other.pose_revision(self.plan).expect("readable"),
            self.plan,
            &layouts,
            PoseOption::BestColour,
            |_, _, _| {
                let index = calls.replace(calls.get() + 1);
                if index == layout_index {
                    poses.to_vec()
                } else {
                    Vec::new()
                }
            },
        )
        .expect("scored");
        let outcome = commit_poses(&other, self.plan, &scored, &|| true);
        assert_eq!(outcome.expect("committed"), PoseCommit::Stored);
    }

    /// Stores `scored` for the job `ticket` and ends it, as the worker and the landing do.
    fn commit(
        &self,
        jobs: &mut PoseJobs,
        ticket: &PoseTicket,
        scored: &ScoredPoses,
    ) -> anyhow::Result<PoseCommit> {
        let db = self.db.lock().expect("vault");
        let outcome = commit_poses(&db, self.plan, scored, &|| ticket.asked.still_wanted());
        drop(db);
        jobs.finish(ticket);
        outcome
    }
}

/// Control: an uncontested job commits every layout together, survives a reload, and "Keep
/// planner pose" clears them again.
#[test]
fn an_uncontested_job_commits_every_layout() {
    let library = Library::new();
    let mut jobs = PoseJobs::default();
    for (option, expected) in [
        (PoseOption::BestColour, turned()),
        (PoseOption::Keep, PoseChoices::new()),
    ] {
        let ticket = jobs.begin(1, library.plan).expect("free");
        let scored = library.score(option);
        let outcome = library.commit(&mut jobs, &ticket, &scored).expect("stored");
        assert_eq!(outcome, PoseCommit::Stored);
        assert_eq!(library.choices(), expected);
        assert!(!jobs.is_busy());
    }
}

/// Another session saves other poses, or another plan text, while the job scores; the job
/// writes nothing.
#[test]
fn a_score_of_data_that_changed_writes_nothing() {
    let newer_poses = |library: &Library| library.store_elsewhere(2, &[3]);
    let newer_plan = |library: &Library| {
        library
            .other()
            .rename_saved_rough_plan(library.plan, "Plan", Some("{\"newer\":true}"), 2)
            .expect("other metrics");
    };
    let changes: [&dyn Fn(&Library); 2] = [&newer_poses, &newer_plan];
    for change in changes {
        let library = Library::new();
        let mut jobs = PoseJobs::default();
        let ticket = jobs.begin(1, library.plan).expect("free");
        let scored = library.score(PoseOption::BestColour);
        change(&library);
        let newer = library.choices();
        let outcome = library.commit(&mut jobs, &ticket, &scored).expect("answers");
        assert_eq!(outcome, PoseCommit::DataChanged);
        assert_eq!(library.choices(), newer);
    }
}

/// Ownership is a mark that any thread can read, asked at the last moment: a cancelled and a
/// superseded job write nothing, also when they are withdrawn during the write, and the newer
/// job stays busy and then commits.
#[test]
fn a_job_withdrawn_while_it_stores_writes_nothing_and_leaves_the_newer_one_busy() {
    let library = Library::new();
    let mut jobs = PoseJobs::default();

    let cancelled = jobs.begin(1, library.plan).expect("free");
    let scored = library.score(PoseOption::BestColour);
    jobs.cancel();
    let outcome = library.commit(&mut jobs, &cancelled, &scored);
    assert_eq!(outcome.expect("answers"), PoseCommit::Superseded);
    assert_eq!(library.choices(), PoseChoices::new());

    let older = jobs.begin(1, library.plan).expect("free");
    assert!(jobs.begin(1, library.plan).is_none(), "one job per results");
    let newer = jobs.begin(2, library.plan).expect("new results supersede");
    let outcome = library.commit(&mut jobs, &older, &scored);
    assert_eq!(outcome.expect("answers"), PoseCommit::Superseded);
    assert!(!jobs.finish(&older));
    assert!(jobs.is_busy(), "the newer job keeps the planner");
    assert_eq!(library.choices(), PoseChoices::new());
    let outcome = library.commit(&mut jobs, &newer, &scored);
    assert_eq!(outcome.expect("answers"), PoseCommit::Stored);
    assert!(!jobs.is_busy());
    assert_eq!(library.choices(), turned());

    let during = Library::new();
    let mut jobs = PoseJobs::default();
    let ticket = jobs.begin(1, during.plan).expect("free");
    let scored = during.score(PoseOption::BestColour);
    let jobs = std::cell::RefCell::new(jobs);
    let db = during.db.lock().expect("vault");
    let outcome = commit_poses(&db, during.plan, &scored, &|| {
        jobs.borrow_mut().cancel();
        ticket.asked.still_wanted()
    });
    drop(db);
    assert_eq!(outcome.expect("answers"), PoseCommit::Superseded);
    assert_eq!(during.choices(), PoseChoices::new());
}

/// A job ends when other results or another plan are shown, and lives while they stay.
#[test]
fn a_job_lives_as_long_as_its_results_are_shown() {
    let mut jobs = PoseJobs::default();
    let ticket = jobs.begin(2, 7).expect("free");
    jobs.retire_unless(2, Some(7));
    assert!(jobs.is_busy() && ticket.asked.still_wanted());
    jobs.retire_unless(3, Some(7));
    assert!(!jobs.is_busy() && !ticket.asked.still_wanted());

    let ticket = jobs.begin(2, 7).expect("free");
    jobs.retire_unless(2, None);
    assert!(!jobs.is_busy() && !ticket.asked.still_wanted());
}

/// A write refused in the middle rolls every layout back.
#[test]
fn a_failed_middle_write_leaves_every_earlier_choice() {
    let library = Library::new();
    library.store_elsewhere(0, &[2, 2]);
    let before = library.choices();
    rusqlite::Connection::open(&library.file.path)
        .expect("a second handle")
        .execute_batch(
            "CREATE TRIGGER refuse_third BEFORE INSERT ON stone_pose_choice
             WHEN NEW.layout_index = 2
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .expect("the trigger");
    let mut jobs = PoseJobs::default();
    let ticket = jobs.begin(1, library.plan).expect("free");
    let scored = library.score(PoseOption::BestColour);
    assert!(library.commit(&mut jobs, &ticket, &scored).is_err());
    assert_eq!(library.choices(), before);
    assert!(!jobs.is_busy());
}

/// While the evaluator is held the library is free for other reads and nothing has been
/// written; data changed meanwhile then refuses the commit.
#[test]
fn the_library_is_free_and_unwritten_while_poses_are_scored() {
    let library = Library::new();
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Mutex::new(release_rx);
    let revision = library.revision();
    let scored = std::thread::scope(|scope| {
        let plan = library.plan;
        let worker = scope.spawn(move || {
            let first = std::cell::Cell::new(true);
            score_poses(
                revision,
                plan,
                &layouts(),
                PoseOption::BestColour,
                |zoned, layout, goal| {
                    if first.replace(false) {
                        reached_tx.send(()).expect("the test waits");
                        let release = release_rx.lock().expect("one worker");
                        release.recv().expect("the test releases");
                    }
                    choose_poses(zoned, layout, goal)
                },
            )
        });
        reached_rx.recv().expect("the evaluator was reached");
        {
            let db = library
                .db
                .try_lock()
                .expect("the library is free while scoring");
            let stored = db.get_saved_rough_plan(library.plan).expect("read");
            drop(db);
            assert!(stored.is_some());
        }
        assert_eq!(library.choices(), PoseChoices::new(), "nothing written yet");
        library.store_elsewhere(2, &[3]);
        release_tx.send(()).expect("the worker waits");
        worker.join().expect("the worker did not panic")
    })
    .expect("scored");
    let chosen: PoseChoices = scored
        .choices()
        .iter()
        .filter(|choice| choice.pose != 0)
        .map(|choice| ((choice.layout_index, choice.stone_index), choice.pose))
        .collect();
    assert_eq!(chosen, turned(), "the same scores for the same input");
    let mut jobs = PoseJobs::default();
    let ticket = jobs.begin(1, library.plan).expect("free");
    let outcome = library.commit(&mut jobs, &ticket, &scored).expect("answers");
    assert_eq!(outcome, PoseCommit::DataChanged);
    assert_eq!(library.choices(), std::iter::once(((2, 0), 3)).collect());
}
