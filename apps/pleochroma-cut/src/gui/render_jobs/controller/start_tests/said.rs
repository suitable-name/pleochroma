//! What the queue says about jobs it leaves as they are: a bulk change that skips them, a
//! start that finds them held and a choice that needs a coordinator.

use super::{
    super::{
        ELSEWHERE_NOTE, apply_bulk_compute,
        ownership_tests::{external_edit, insert, queue, row, vaults},
        start::{AskedBy, NextStart},
    },
    current_of, next_of, said,
};
use crate::{
    gui::{
        messages::MessageKind,
        render_jobs::rows::{FactsMap, queue_view},
    },
    settings::model::SET_UP_COORDINATOR,
};
use pleochroma_render_jobs::{
    ComputeChoice, JobOutcome, rows::mark_held_elsewhere, state::JobCommand,
};
use pleochroma_vault::db::sqlite::RenderJobState;

#[test]
fn a_job_that_is_not_changed_is_counted_by_its_reason() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let held = queue(&b, "held");
    let started = queue(&b, "started");
    let changed = queue(&b, "changed");
    insert(&b, "damaged", "not a job");
    let free = queue(&b, "free");
    let metas = b.list_render_jobs().expect("list");

    let _held = b.claim_render_job(held).expect("claim").expect("owner");
    let _started = b.claim_render_job(started).expect("claim").expect("owner");
    b.set_render_job_state(started, RenderJobState::Running, None, 2)
        .expect("state");
    external_edit(&b, changed, None, false);

    let outcome = {
        let db = a.db.lock().expect("library");
        apply_bulk_compute(&db, &metas, ComputeChoice::Local, None)
    };

    assert_eq!(outcome.held, 1);
    assert_eq!(outcome.had_started, 1);
    assert_eq!(outcome.conflicts, 1);
    assert_eq!(outcome.refused, 1);
    assert_eq!(outcome.written, [free]);
    let refusal = outcome.first_refusal.expect("the damaged job is named");
    assert!(refusal.starts_with("Job \"damaged\": "), "{refusal}");
    assert!(refusal.ends_with('.'), "{refusal}");
}

#[test]
fn a_held_job_is_named_once_per_queue() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let first = queue(&b, "a");
    let second = queue(&b, "b");
    let hold_first = b.claim_render_job(first).expect("claim").expect("owner");
    let _hold_second = b.claim_render_job(second).expect("claim").expect("owner");
    let found = |held: &[(i64, &str)]| {
        Ok(NextStart {
            held: held
                .iter()
                .map(|(id, label)| (*id, (*label).to_owned()))
                .collect(),
            ..NextStart::default()
        })
    };
    let passed_by = |label: &str| {
        (
            format!(
                "Job \"{label}\" is held by another Pleochroma window. The queue passes it by."
            ),
            MessageKind::Info,
        )
    };
    a.refresh();

    for _ in 0..2 {
        a.land_next(found(&[(first, "a"), (second, "b")]), AskedBy::Queue);
    }
    assert_eq!(said(&a), [passed_by("a"), passed_by("b")]);
    let metas = b.list_render_jobs().expect("list");
    let mut view = queue_view(&metas, false, None, &FactsMap::new());
    mark_held_elsewhere(&mut view.rows, &a.elsewhere.borrow(), None, ELSEWHERE_NOTE);
    assert_eq!(view.rows.len(), 2);
    assert!(
        view.rows
            .iter()
            .all(|row| row.progress_text == ELSEWHERE_NOTE)
    );

    // The first job is free again: it starts, finishes and is queued once more.
    drop(hold_first);
    a.said.borrow_mut().clear();
    a.state.borrow_mut().queue_running = true;
    a.land_next(Ok(next_of(&a)), AskedBy::Queue);
    let run = current_of(&a);
    assert_eq!(run.id, first);
    assert!(
        run.finish(&JobOutcome::Done {
            result: "gem.png".into(),
            note: None,
        })
        .expect("stored")
    );
    {
        let mut state = a.state.borrow_mut();
        state.current = None;
        state.queue_running = false;
    }
    drop(run);
    a.refresh();
    a.command(first, JobCommand::Restart);
    assert_eq!(row(&b, first).meta.state, RenderJobState::Queued);

    let _hold_again = b.claim_render_job(first).expect("claim").expect("owner");
    a.said.borrow_mut().clear();
    a.land_next(found(&[(first, "a")]), AskedBy::Queue);
    assert_eq!(said(&a), [passed_by("a")]);
}

#[test]
fn the_queue_names_no_settings_window() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let id = queue(&b, "gem");
    let before = row(&b, id).snapshot;
    a.refresh();

    a.set_waiting_compute(1);
    a.set_waiting_compute(7);

    assert_eq!(
        said(&a),
        [(SET_UP_COORDINATOR.to_owned(), MessageKind::Info)]
    );
    assert_eq!(row(&b, id).snapshot, before);
}
