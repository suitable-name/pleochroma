//! The library side of cutting mode: a design's done marks and index ticks.
//!
//! They live in the local library (`pleochroma_vault`'s `design_cut_progress` table), keyed by
//! the design's UUID, and are never written into the design file. So a file sent to someone
//! else, or opened on another computer, starts without marks. On this computer every file that
//! carries the same design id shares them: a copy made with Save As is the same design.
//!
//! Storage functions take the already-normalised design UUID and return error text for the
//! caller to show. None of them touches the window.

use pleochroma_editor::cutting_mode::{
    CuttingPlan,
    progress::{MarkChange, Progress},
};
use pleochroma_vault::db::sqlite::Database;
use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError, Weak},
    time::{SystemTime, UNIX_EPOCH},
};

/// The marks stored for design `uuid`.
pub(super) fn load(db: &Mutex<Database>, uuid: &str) -> Result<Progress, String> {
    let marks = db
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .cut_progress(uuid)
        .map_err(|err| format!("{err:#}"))?;
    Ok(Progress::from_marks(
        marks
            .into_iter()
            .map(|mark| (mark.step_key, mark.step_signature)),
    ))
}

/// A failed load, with the original marks if the read succeeded but the upgrade failed.
pub(super) struct LoadError {
    pub error: String,
    pub original: Option<Progress>,
}

/// Read and upgrade one snapshot. The savepoint covers the read too, so another writer cannot
/// replace a mark between verification and storage. The window owns the plan while it waits.
pub(super) fn load_for_plan(
    db: &Mutex<Database>,
    uuid: &str,
    plan: &Weak<CuttingPlan>,
) -> Result<Progress, LoadError> {
    let database = db.lock().unwrap_or_else(PoisonError::into_inner);
    let mut original = None;
    let result = database.cut_progress_atomically(|database| {
        let marks = database.cut_progress(uuid)?;
        let progress = Progress::from_marks(
            marks
                .iter()
                .map(|mark| (mark.step_key.clone(), mark.step_signature.clone())),
        );
        let Some(current) = plan.upgrade() else {
            // Closed or superseded while the job was queued.
            return Ok((progress, Vec::new()));
        };
        let changes = progress.upgrade(&current.steps);
        drop(current);
        if !changes.is_empty() {
            original = Some(progress.clone());
            // A signature upgrade keeps the time the cutter actually marked the step.
            let times: BTreeMap<_, _> = marks
                .into_iter()
                .map(|mark| (mark.step_key, mark.done_at))
                .collect();
            for change in &changes {
                let MarkChange::Mark { key, signature } = change else {
                    anyhow::bail!("A progress upgrade cannot remove a mark.");
                };
                let Some(&time) = times.get(key) else {
                    anyhow::bail!("A progress upgrade cannot add a mark.");
                };
                database.mark_step_done(uuid, key, signature, time)?;
            }
            if plan.strong_count() == 0 {
                anyhow::bail!("The cutting steps were closed or replaced.");
            }
        }
        Ok((progress, changes))
    });
    drop(database);
    let (mut progress, changes) = result.map_err(|err| LoadError {
        error: format!("{err:#}"),
        original,
    })?;
    progress.apply(&changes);
    Ok(progress)
}

/// Stores `changes` for design `uuid`, in order, as one unit: when one change fails none
/// of them stays stored, so the library never disagrees with a screen that kept its old marks.
/// `now` is Unix seconds.
pub(super) fn save(
    db: &Mutex<Database>,
    uuid: &str,
    changes: &[MarkChange],
    now: i64,
) -> Result<(), String> {
    let database = db.lock().unwrap_or_else(PoisonError::into_inner);
    database
        .cut_progress_atomically(|database| {
            changes
                .iter()
                .try_for_each(|change| save_one(database, uuid, change, now).map_err(anyhow_text))
        })
        .map_err(|err| format!("{err:#}"))
}

/// A plain error text as an `anyhow` error, for the group's closure.
fn anyhow_text(text: String) -> anyhow::Error {
    anyhow::anyhow!(text)
}

fn save_one(database: &Database, uuid: &str, change: &MarkChange, now: i64) -> Result<(), String> {
    match change {
        MarkChange::Mark { key, signature } => database
            .mark_step_done(uuid, key, signature, now)
            .map_err(|err| format!("{err:#}")),
        MarkChange::Unmark { key } => database
            .unmark_step(uuid, key)
            .map(|_| ())
            .map_err(|err| format!("{err:#}")),
    }
}

/// Removes every mark of design `uuid`.
pub(super) fn clear(db: &Mutex<Database>, uuid: &str) -> Result<(), String> {
    db.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear_cut_progress(uuid)
        .map(|_| ())
        .map_err(|err| format!("{err:#}"))
}

/// The time to store with a mark: Unix seconds now.
pub(super) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::editor::state::DesignFileExtras;
    use pleochroma_cut_core::{
        ConstraintTier, Design, PreformSpec, ScheduleMeta,
        native::{DesignExtras, design_from_str, design_to_string},
    };
    use pleochroma_editor::cutting_mode::{build_plan, progress::StepState};
    use pleochroma_vault::model::design_key::normalize_design_uuid;

    const DESIGN_A: &str = "0b9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10";
    const DESIGN_B: &str = "7c3d2f19-8a64-4e0b-b1d5-9f2a6c4e8d73";

    fn database() -> Mutex<Database> {
        Mutex::new(Database::new(Some(":memory:")).expect("an in-memory database"))
    }

    fn plan() -> pleochroma_editor::cutting_mode::CuttingPlan {
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let solved = design.solve().expect("every tier is pinned");
        build_plan(&design, &solved, &[]).expect("a plan")
    }

    #[test]
    fn nothing_is_stored_for_a_design_that_was_never_marked() {
        let db = database();
        assert_eq!(load(&db, DESIGN_A), Ok(Progress::default()));
    }

    #[test]
    fn marks_and_ticks_survive_a_reload_and_stay_with_their_design() {
        let db = database();
        let plan = plan();
        let mut progress = Progress::default();

        let done = progress.toggle_done(&plan.steps[0]);
        progress.apply(&done);
        let tick = progress.toggle_chip(&plan.steps[2], 1);
        progress.apply(&tick);
        let changes: Vec<MarkChange> = done.into_iter().chain(tick).collect();
        save(&db, DESIGN_A, &changes, 1_000).expect("saved");

        let again = load(&db, DESIGN_A).expect("loaded");
        assert_eq!(again, progress);
        assert_eq!(again.state(&plan.steps[0]), StepState::Done);
        assert!(again.chip_ticked(&plan.steps[2], 1));
        assert_eq!(again.resume_position(&plan.steps), 1);
        assert_eq!(load(&db, DESIGN_B), Ok(Progress::default()));
    }

    #[test]
    fn a_copy_of_a_design_shares_its_marks_and_another_design_does_not() {
        let first = DesignFileExtras::default().with_design_uuid_assigned(None);
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let text = design_to_string(
            &design,
            None,
            &DesignExtras {
                metadata: Some(&first.metadata),
                ..DesignExtras::default()
            },
        )
        .expect("the design saves");
        let copy = design_from_str(&text).expect("the copy opens").metadata.id;
        let id = normalize_design_uuid(&first.metadata.id).expect("an assigned id");
        assert_eq!(normalize_design_uuid(&copy), Some(id.clone()));

        let db = database();
        let plan = plan();
        let mark = Progress::default().toggle_done(&plan.steps[0]);
        save(&db, &id, &mark, 1).expect("saved");

        let shared = load(&db, &copy).expect("loaded");
        assert_eq!(shared.state(&plan.steps[0]), StepState::Done);
        let second = DesignFileExtras::default().with_design_uuid_assigned(None);
        assert_eq!(load(&db, &second.metadata.id), Ok(Progress::default()));
        assert_eq!(load(&database(), &id), Ok(Progress::default()));
    }

    #[test]
    fn taking_a_mark_back_removes_it() {
        let db = database();
        let plan = plan();
        let mut progress = Progress::default();
        let mark = progress.toggle_done(&plan.steps[3]);
        progress.apply(&mark);
        save(&db, DESIGN_A, &mark, 5).expect("saved");

        let unmark = progress.toggle_done(&plan.steps[3]);
        save(&db, DESIGN_A, &unmark, 6).expect("saved");
        assert_eq!(load(&db, DESIGN_A), Ok(Progress::default()));
    }

    #[test]
    fn marking_again_replaces_the_stored_fingerprint() {
        let db = database();
        let plan = plan();
        let stale = vec![MarkChange::Mark {
            key: plan.steps[1].key.clone(),
            signature: "0000000000000000".to_owned(),
        }];
        save(&db, DESIGN_A, &stale, 1).expect("saved");
        let progress = load(&db, DESIGN_A).expect("loaded");
        assert_eq!(progress.state(&plan.steps[1]), StepState::Changed);

        let fresh = progress.mark_done(&plan.steps[1]);
        save(&db, DESIGN_A, &fresh, 2).expect("saved");
        let progress = load(&db, DESIGN_A).expect("loaded");
        assert_eq!(progress.state(&plan.steps[1]), StepState::Done);
    }

    #[test]
    fn reset_clears_one_design_only() {
        let db = database();
        let plan = plan();
        let mark = Progress::default().toggle_done(&plan.steps[0]);
        save(&db, DESIGN_A, &mark, 1).expect("saved");
        save(&db, DESIGN_B, &mark, 1).expect("saved");

        clear(&db, DESIGN_A).expect("cleared");
        assert_eq!(load(&db, DESIGN_A), Ok(Progress::default()));
        assert_ne!(load(&db, DESIGN_B), Ok(Progress::default()));
    }

    /// A group of marks whose middle change fails stores none of it.
    #[test]
    fn a_failing_middle_change_rolls_the_whole_group_back() {
        let db = database();
        let plan = plan();
        let first = Progress::default().mark_done(&plan.steps[0]);
        let blank = MarkChange::Mark {
            key: plan.steps[1].key.clone(),
            signature: String::new(),
        };
        let last = Progress::default().mark_done(&plan.steps[2]);
        let changes: Vec<MarkChange> = first.into_iter().chain([blank]).chain(last).collect();
        assert!(save(&db, DESIGN_A, &changes, 1).is_err());
        assert_eq!(
            load(&db, DESIGN_A),
            Ok(Progress::default()),
            "the change before the failure is not kept"
        );
        // The connection is usable afterwards: the savepoint was closed.
        let good = Progress::default().mark_done(&plan.steps[0]);
        save(&db, DESIGN_A, &good, 2).expect("a later group is stored");
        assert_ne!(load(&db, DESIGN_A), Ok(Progress::default()));
    }

    #[test]
    fn a_name_that_is_not_a_uuid_is_an_error_not_a_panic() {
        let db = database();
        assert!(load(&db, "not-a-uuid").is_err());
        let mark = MarkChange::Unmark {
            key: "t1".to_owned(),
        };
        assert!(save(&db, "not-a-uuid", &[mark], 1).is_err());
        assert!(clear(&db, "not-a-uuid").is_err());
    }
}
