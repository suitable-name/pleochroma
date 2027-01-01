//! A job stored with a tray option its lighting does not take loses it on its first
//! write or run, and the controller says so once, after that write. The assertions read what
//! the controller told the person.

mod close;
mod folders;
mod restart;
mod said;

use super::{
    ELSEWHERE_NOTE, JobController, Running,
    claim_handoff::ClaimHandoff,
    commands::apply_command,
    desk::read_listing,
    install,
    ownership::RunOwner,
    ownership_tests::{external_edit, insert, job, outcome, queue, row, start, vaults},
    start::{AskedBy, Claimed, NextStart, Started, claim_next, claim_start, unstored_text},
};
use crate::{
    RenderJobsModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::Lost,
        messages::MessageKind,
        render_jobs::{tray_notice::job_named, view::tests_window::shown_view},
        window_local::release_all,
    },
    settings::SettingsPersister,
};
use pleochroma::optics::raytracer::LightingPreset;
use pleochroma_cut_test_support::markdown::Page;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_render_jobs::{
    JobOutcome, codec,
    codec::ReadNotes,
    edit::EditRefusal,
    state::JobCommand,
};
use pleochroma_vault::db::sqlite::{Database, ExpectedRow, RenderJobState, UpdatedJob};
use slint::{ComponentHandle as _, Model as _};
use std::{collections::HashMap, path::Path, rc::Rc, sync::Arc};

/// The row text of a still under `preset` with a lit backdrop and the given options, in the
/// lowest format that carries them: 3 for the shadow alone, 4 with a reflection. It is
/// serialized directly, because the writer refuses such a job under the Grading tray.
fn stored_text(label: &str, preset: LightingPreset, shadow: bool, reflection: f32) -> String {
    let mut job = job(label);
    job.scene.lighting_preset = preset;
    job.scene.backdrop = 0.9;
    job.scene.stone_shadow = shadow;
    job.scene.tray_reflection = reflection;
    job.format = match (shadow, reflection > 0.0) {
        (_, true) => 4,
        (true, false) => 3,
        (false, false) => job.format,
    };
    serde_json::to_string(&job).expect("the job is JSON")
}

fn stored_under_the_tray(db: &Database, label: &str, shadow: bool, reflection: f32) -> i64 {
    let text = stored_text(label, LightingPreset::IsoHemisphere, shadow, reflection);
    insert(db, label, &text)
}

fn said(controller: &JobController) -> Vec<(String, MessageKind)> {
    controller.said.borrow().clone()
}

fn warning(sentence: &str) -> (String, MessageKind) {
    (sentence.to_string(), MessageKind::Warning)
}

fn assert_stored_without_options(db: &Database, id: i64) {
    let row = row(db, id);
    let (stored, notes) = codec::from_text_with_notes(&row.snapshot).expect("the row decodes");
    assert_eq!(notes, ReadNotes::default(), "nothing is left to switch off");
    assert!(!stored.scene.stone_shadow);
    assert_eq!(stored.scene.tray_reflection.to_bits(), 0.0_f32.to_bits());
    assert_eq!(row.snapshot_version, stored.format);
}

/// Claims job `id`, which must start.
fn claimed(controller: &JobController, id: i64) -> Box<Started> {
    let db = controller.db.lock().expect("library");
    let Claimed::Started(started) = claim_start(&db, &controller.db, id).expect("start") else {
        panic!("job {id} did not start");
    };
    drop(db);
    started
}

fn next_of(controller: &JobController) -> NextStart {
    let db = controller.db.lock().expect("library");
    let handoff = ClaimHandoff::default();
    let mut next = claim_next(&db, &controller.db, &handoff);
    next.started = handoff.take_start();
    next
}

fn current_of(controller: &JobController) -> Arc<RunOwner> {
    let state = controller.state.borrow();
    Arc::clone(&state.current.as_ref().expect("a current run").owner)
}

/// A direct start names the job and exactly the options it lost, and the running row holds the
/// job without them. Fails when the start keeps the stored text, says nothing, names another
/// option, or speaks about a job whose lighting takes both.
#[test]
fn the_log_line_names_the_job_and_both_options() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let cases = [
        (
            "both",
            true,
            0.04,
            "Stone Shadow and Tray Reflection were switched off in job \"both\": the Grading tray does not take them.",
        ),
        (
            "shadow",
            true,
            0.0,
            "Stone Shadow was switched off in job \"shadow\": the Grading tray does not take it.",
        ),
        (
            "reflection",
            false,
            0.04,
            "Tray Reflection was switched off in job \"reflection\": the Grading tray does not take it.",
        ),
    ];
    for (label, shadow, reflection, sentence) in cases {
        let id = stored_under_the_tray(&b, label, shadow, reflection);
        let started = claimed(&a, id);
        assert!(!started.job.scene.stone_shadow);
        assert_eq!(
            started
                .dropped
                .map(|dropped| dropped.sentence(&job_named(label))),
            Some(sentence.to_owned())
        );
        assert_eq!(row(&b, id).meta.state, RenderJobState::Running);
        assert_stored_without_options(&b, id);
    }

    let text = stored_text("tent", LightingPreset::LightTent, true, 0.04);
    let id = insert(&b, "tent", &text);
    let started = claimed(&a, id);
    assert!(started.job.scene.stone_shadow);
    assert!(started.dropped.is_none());
    assert_eq!(row(&b, id).snapshot, text, "a supported job keeps its text");
}

/// A start that another window refuses says nothing about the options; the retry says it once,
/// and a later start of the same job says it no more.
#[test]
fn a_refused_claim_keeps_the_notice_for_the_retry_which_says_it_once() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let id = stored_under_the_tray(&b, "held", true, 0.0);
    let held = b.claim_render_job(id).expect("claim").expect("other owner");
    a.land_next(Ok(next_of(&a)), AskedBy::StartButton);
    assert_eq!(
        said(&a),
        [(
            "Job \"held\" is held by another Pleochroma window. The queue passes it by."
                .to_string(),
            MessageKind::Info
        )]
    );
    drop(held);

    a.said.borrow_mut().clear();
    a.state.borrow_mut().queue_running = true;
    a.land_next(Ok(next_of(&a)), AskedBy::StartButton);
    let run = current_of(&a);
    assert_eq!(
        said(&a),
        [warning(
            "Stone Shadow was switched off in job \"held\": the Grading tray does not take it."
        )]
    );
    assert!(
        run.finish(&JobOutcome::Done {
            result: "gem.png".into(),
            note: None,
        })
        .expect("stored")
    );
    a.state.borrow_mut().current = None;
    drop(run);

    a.said.borrow_mut().clear();
    a.refresh();
    a.command(id, JobCommand::Restart);
    assert_eq!(row(&b, id).meta.state, RenderJobState::Queued);
    a.land_next(Ok(next_of(&a)), AskedBy::StartButton);
    assert_eq!(said(&a), [] as [(String, MessageKind); 0]);
    // The words on the row of a held job are the ones chapter 23 quotes.
    assert!(Page::topic("23-render-jobs").contains(ELSEWHERE_NOTE));
}

/// A bulk edit that cannot write its row says nothing about the options; the next one writes,
/// says it once with the count, and the following start is silent.
#[test]
fn a_bulk_edit_says_it_after_the_write_and_the_next_start_is_silent() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let id = stored_under_the_tray(&b, "bulk", true, 0.04);
    a.refresh();
    // Another window renames the row after this one listed it: the write is refused.
    let before = row(&b, id);
    let renamed = UpdatedJob {
        label: before.meta.label.clone(),
        summary: "changed".to_string(),
        output_path: before.meta.output_path.clone(),
        frames_total: before.meta.frames_total,
        snapshot_version: before.snapshot_version,
        snapshot: before.snapshot.clone(),
        new_state: None,
        reset_progress: false,
    };
    let expected = ExpectedRow::from_meta(&before.meta);
    assert!(
        b.update_render_job_at(id, &expected, &renamed, 7)
            .expect("edit row")
    );
    // Local Only needs no remote worker.
    a.set_waiting_compute(0);
    assert_eq!(
        said(&a),
        [(
            "1 job changed meanwhile.".to_string(),
            MessageKind::Warning
        )]
    );
    assert_eq!(row(&b, id).snapshot, before.snapshot);

    a.said.borrow_mut().clear();
    a.set_waiting_compute(0);
    assert_eq!(
        said(&a),
        [warning(
            "1 job set to Local Only. Stone Shadow and Tray Reflection were switched off in job \"bulk\": the Grading tray does not take them."
        )]
    );
    assert_stored_without_options(&b, id);

    a.said.borrow_mut().clear();
    a.set_waiting_compute(0);
    start(&a, id).expect("start").expect("started");
    assert_eq!(
        said(&a),
        [(
            "1 job set to Local Only.".to_string(),
            MessageKind::Success
        )],
        "the job already has the choice and no option to lose"
    );
}

use JobCommand::{Cancel, Delete, MoveDown, MoveUp, Pause, Restart, Resume, RunNext};
use RenderJobState::{Cancelled, Done, Paused, Queued, Running as Rendering};

/// Three queued jobs, with job `job` (1 to 3) brought into `state`.
fn three_jobs(
    dir: &Path,
    job: usize,
    state: RenderJobState,
) -> (JobController, Database, [i64; 3]) {
    let (a, b) = vaults(dir);
    let ids = [queue(&b, "one"), queue(&b, "two"), queue(&b, "three")];
    let id = ids[job - 1];
    if state == Done {
        let (run, _) = start(&a, id).expect("start").expect("owner");
        assert!(run.finish(&outcome()).expect("finish"));
    } else if state != Queued {
        b.set_render_job_state(id, state, None, 2).expect("state");
    }
    (a, b, ids)
}

fn order(db: &Database) -> Vec<i64> {
    let listed = db.list_render_jobs().expect("list");
    listed.iter().map(|meta| meta.job_id).collect()
}

fn apply(controller: &JobController, db: &Database, id: i64, command: JobCommand) -> Option<String> {
    let meta = row(db, id).meta;
    let library = controller.db.lock().expect("library");
    apply_command(&library, &meta, command, 9)
        .err()
        .map(|error| error.to_string())
}

fn lock_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .expect("folder")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".job-"))
        .count()
}

/// One row command: the job, how it stands before, and what becomes of it.
struct RowCase {
    job: usize,
    before: RenderJobState,
    command: JobCommand,
    after: Option<RenderJobState>,
    order: &'static [usize],
}

const fn case(
    job: usize,
    before: RenderJobState,
    command: JobCommand,
    after: Option<RenderJobState>,
    order: &'static [usize],
) -> RowCase {
    RowCase {
        job,
        before,
        command,
        after,
        order,
    }
}

#[test]
fn a_row_command_is_worked_out_on_the_stored_row() {
    let cases = [
        case(1, Queued, Pause, Some(Paused), &[1, 2, 3]),
        case(1, Paused, Resume, Some(Queued), &[1, 2, 3]),
        case(1, Done, Restart, Some(Queued), &[1, 2, 3]),
        case(1, Queued, Cancel, Some(Cancelled), &[1, 2, 3]),
        case(1, Done, Delete, None, &[2, 3]),
        case(3, Paused, RunNext, Some(Queued), &[3, 1, 2]),
        case(3, Queued, RunNext, Some(Queued), &[3, 1, 2]),
        case(1, Rendering, Pause, Some(Paused), &[1, 2, 3]),
        case(1, Rendering, Cancel, Some(Cancelled), &[1, 2, 3]),
    ];
    for case in cases {
        let dir = tempfile::tempdir().expect("temp dir");
        let (a, b, ids) = three_jobs(dir.path(), case.job, case.before);
        let id = ids[case.job - 1];
        let name = format!("{:?} {:?}", case.before, case.command);
        assert_eq!(apply(&a, &b, id, case.command), None, "{name}");
        let stored = b.get_render_job(id).expect("read");
        assert_eq!(stored.as_ref().map(|row| row.meta.state), case.after, "{name}");
        let expected: Vec<i64> = case.order.iter().map(|&n| ids[n - 1]).collect();
        assert_eq!(order(&b), expected, "{name}");
        if case.command == Restart {
            let meta = row(&b, id).meta;
            assert_eq!((meta.frames_done, meta.result_path), (0, None), "{name}");
        }
        assert_eq!(lock_files(dir.path()), 0, "{name}");
    }

    // Two clicks with one list on screen are two places.
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b, ids) = three_jobs(dir.path(), 1, Queued);
    let meta = row(&b, ids[0]).meta;
    {
        let library = a.db.lock().expect("library");
        for _ in 0..2 {
            apply_command(&library, &meta, MoveDown, 9).expect("move");
        }
    }
    assert_eq!(order(&b), [ids[1], ids[2], ids[0]]);
}

#[test]
fn a_row_command_leaves_a_held_changed_or_gone_row_alone() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b, [held, changed, gone]) = three_jobs(dir.path(), 1, Queued);

    let claim = b.claim_render_job(held).expect("claim").expect("owner");
    assert_eq!(
        apply(&a, &b, held, Pause).as_deref(),
        Some("Another Pleochroma window holds the render job")
    );
    assert_eq!(row(&b, held).meta.state, Queued);
    drop(claim);

    let meta = row(&b, changed).meta;
    external_edit(&b, changed, None, false);
    let answer = apply_command(&a.db.lock().expect("library"), &meta, Pause, 9);
    assert_eq!(
        answer.expect_err("changed").to_string(),
        "The render job changed"
    );

    let meta = row(&b, gone).meta;
    b.delete_render_job(gone).expect("delete");
    apply_command(&a.db.lock().expect("library"), &meta, Pause, 9).expect("gone");
    apply_command(&a.db.lock().expect("library"), &meta, MoveUp, 9).expect("gone");

    let meta = row(&b, changed).meta;
    b.set_render_job_state(changed, Rendering, None, 3)
        .expect("state");
    let answer = apply_command(&a.db.lock().expect("library"), &meta, MoveUp, 9);
    assert_eq!(
        answer.expect_err("running").to_string(),
        "A running job cannot be moved. Pause it first."
    );
    assert_eq!(lock_files(dir.path()), 0);
}

#[test]
fn a_second_command_waits_for_the_first() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let gem = queue(&b, "gem");
    let ring = queue(&b, "ring");
    a.refresh();
    a.under_way.borrow_mut().ask(gem, Pause, "", false);
    a.command(gem, Cancel);
    a.command(gem, MoveDown);
    assert_eq!(row(&b, gem).meta.state, Queued, "kept");
    assert_eq!(order(&b), [ring, gem], "a move needs no claim");
    a.under_way.borrow_mut().done(gem);
    a.go_on();
    assert_eq!(row(&b, gem).meta.state, Cancelled);
    assert_eq!(said(&a), [] as [(String, MessageKind); 0]);

    // A refused command says why and frees its row: the second press is told again.
    a.command(gem, Pause);
    a.command(gem, Pause);
    let refused = ("This job is not waiting.".to_owned(), MessageKind::Info);
    assert_eq!(said(&a), [refused.clone(), refused]);
    a.said.borrow_mut().clear();

    // A row that waits for the start of the next job.
    a.state.borrow_mut().starting = true;
    a.command(ring, Cancel);
    assert_eq!(row(&b, ring).meta.state, Queued, "held");
    a.state.borrow_mut().queue_running = true;
    let next = next_of(&a);
    a.refresh();
    a.land_next(Ok(next), AskedBy::StartButton);
    assert!(current_of(&a).stop_request().cancels());
}

#[test]
fn a_kept_command_for_a_row_that_is_gone_does_nothing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let ring = queue(&b, "ring");
    a.refresh();
    a.state.borrow_mut().starting = true;
    a.command(ring, Cancel);
    a.state.borrow_mut().queue_running = true;
    let next = next_of(&a);
    b.delete_render_job(ring).expect("delete");
    a.refresh();
    a.land_next(Ok(next), AskedBy::StartButton);
    assert_eq!(said(&a), [] as [(String, MessageKind); 0]);
    assert_eq!(order(&b), [] as [i64; 0]);
}

#[test]
fn the_next_start_passes_held_and_broken_jobs() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let held = queue(&b, "held");
    let broken = insert(&b, "broken", "not a job");
    let paused = queue(&b, "paused");
    b.set_render_job_state(paused, Paused, None, 2)
        .expect("state");
    let free = queue(&b, "free");
    let later = queue(&b, "later");
    let _claim = b.claim_render_job(held).expect("claim").expect("owner");

    let next = next_of(&a);
    assert_eq!(next.started.as_ref().map(|s| s.owner.id), Some(free));
    assert_eq!(row(&b, free).meta.state, Rendering);
    assert!(b.claim_render_job(free).expect("claim").is_none());
    assert_eq!(next.held, [(held, "held".to_owned())]);
    assert_eq!(next.failed.len(), 1);
    assert_eq!(next.failed[0].0, "broken");
    let failed = row(&b, broken).meta;
    assert_eq!(failed.state, RenderJobState::Failed);
    assert!(failed.error_text.is_some());
    assert_eq!(row(&b, later).meta.state, Queued);

    for id in [paused, 99_999] {
        let library = a.db.lock().expect("library");
        assert!(matches!(
            claim_start(&library, &a.db, id),
            Ok(Claimed::NotWaiting)
        ));
    }

    let other = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(other.path());
    let next = next_of(&a);
    assert!(next.started.is_none() && next.held.is_empty() && next.failed.is_empty());
    let held = queue(&b, "held");
    let _claim = b.claim_render_job(held).expect("claim").expect("owner");
    let next = next_of(&a);
    assert!(next.started.is_none());
    assert_eq!(next.held.len(), 1);
}

#[test]
fn the_end_of_a_start_says_what_happened() {
    type Case = (
        fn() -> Result<NextStart, Lost>,
        AskedBy,
        Option<RenderJobState>,
        Option<(&'static str, MessageKind)>,
    );
    let empty = || -> Result<NextStart, Lost> { Ok(NextStart::default()) };
    let broken = || -> Result<NextStart, Lost> {
        Ok(NextStart {
            failed: vec![("gem".to_owned(), "no zones".to_owned())],
            ..NextStart::default()
        })
    };
    let lost = || -> Result<NextStart, Lost> { Err(Lost::Panicked) };
    let cases: [Case; 6] = [
        (
            empty,
            AskedBy::StartButton,
            None,
            Some(("There are no waiting jobs.", MessageKind::Info)),
        ),
        (
            empty,
            AskedBy::Queue,
            Some(Done),
            Some(("All render jobs are done.", MessageKind::Success)),
        ),
        (empty, AskedBy::Queue, Some(Paused), None),
        (empty, AskedBy::Queue, None, None),
        (
            broken,
            AskedBy::StartButton,
            None,
            Some((
                "Render job \"gem\" could not be started: no zones",
                MessageKind::Error,
            )),
        ),
        (
            lost,
            AskedBy::Queue,
            None,
            Some((
                "The next render job could not be started: the work stopped because of an internal error.",
                MessageKind::Error,
            )),
        ),
    ];
    for (next, by, listed, expected) in cases {
        let dir = tempfile::tempdir().expect("temp dir");
        let (a, b) = vaults(dir.path());
        if let Some(state) = listed {
            let id = queue(&b, "gem");
            b.set_render_job_state(id, state, None, 2).expect("state");
        }
        a.refresh();
        {
            let mut state = a.state.borrow_mut();
            state.queue_running = true;
            state.starting = true;
        }
        a.land_next(next(), by);
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(text, kind)| (text.to_owned(), kind))
            .collect();
        assert_eq!(said(&a), expected);
        let state = a.state.borrow();
        assert!(!state.starting && !state.queue_running);
    }
}

#[test]
fn pause_queue_before_the_start_lands_gives_the_job_back() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let id = queue(&b, "gem");
    b.set_render_job_progress(id, Queued, 1, 2).expect("frames");
    {
        let mut state = a.state.borrow_mut();
        state.queue_running = true;
        state.starting = true;
    }
    let next = {
        let db = a.db.lock().expect("vault");
        claim_next(&db, &a.db, &a.pending_claim)
    };
    assert!(a.is_running());
    a.start_next(AskedBy::Queue);
    assert!(a.state.borrow().starting, "the second start did nothing");

    a.pause_queue();
    a.land_claim(&a.pending_claim, Ok(next), AskedBy::StartButton);
    assert!(a.state.borrow().current.is_none());
    assert!(!a.pending_claim.has_waiting());
    let meta = row(&b, id).meta;
    assert_eq!((meta.state, meta.frames_done), (Paused, 1));
    assert!(b.claim_render_job(id).expect("claim").is_some());
    assert_eq!(said(&a), [] as [(String, MessageKind); 0]);
}

#[test]
fn a_waiting_outcome_gives_the_picture_back_once() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let id = queue(&b, "gem");
    let other = queue(&b, "stranger");
    let (owner, _) = start(&a, id).expect("start").expect("owner");
    let (stranger, _) = start(&a, other).expect("start").expect("owner");
    RenderContext::lock(&a.render_ctx).export_active_count = 1;
    let paused_views = || RenderContext::lock(&a.render_ctx).export_active_count;
    {
        let mut state = a.state.borrow_mut();
        state.current = Some(Running {
            owner: Arc::clone(&owner),
            activity_id: None,
            pausing: true,
            result_waits: false,
        });
        state.queue_running = true;
    }

    a.on_outcome_waiting(&owner);
    a.on_outcome_waiting(&owner);
    assert_eq!(paused_views(), 0);
    assert_eq!(
        said(&a),
        [warning(
            "Job \"gem\" is rendered. The library is busy, so the job stays listed as running until its result can be stored."
        )]
    );
    assert!(a.state.borrow().queue_running);

    assert!(owner.finish(&outcome()).expect("finish"));
    a.on_finished(&owner, &outcome(), Ok(true));
    assert_eq!(paused_views(), 0);

    a.said.borrow_mut().clear();
    a.on_outcome_waiting(&stranger);
    assert_eq!(said(&a), [] as [(String, MessageKind); 0]);
    assert_eq!(paused_views(), 0);
}

#[test]
fn a_result_that_cannot_be_stored_names_its_file() {
    let done = "Job \"gem\" was saved as gem.png, but the job list could not be updated: disk";
    assert_eq!(
        unstored_text("gem", &outcome(), &anyhow::anyhow!("disk")),
        done
    );
    assert_eq!(
        unstored_text(
            "gem",
            &JobOutcome::Stopped { frames_done: None },
            &anyhow::anyhow!("disk")
        ),
        "Job \"gem\" ended, but the job list could not be updated: disk"
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let id = queue(&b, "gem");
    let (owner, _) = start(&a, id).expect("start").expect("owner");
    {
        let mut state = a.state.borrow_mut();
        state.current = Some(Running {
            owner: Arc::clone(&owner),
            activity_id: None,
            pausing: false,
            result_waits: false,
        });
        state.queue_running = true;
    }
    a.on_finished(&owner, &outcome(), Err(anyhow::anyhow!("disk")));
    assert_eq!(said(&a), [(done.to_owned(), MessageKind::Error)]);
    assert!(!a.state.borrow().queue_running);
}

/// A list may end the view while the controller takes it, and a start or stop switches the
/// update off and on without a timer.
#[test]
fn a_list_may_end_the_view_and_a_start_switches_the_update_off() {
    on_ui_thread(|| {
        let shown = shown_view(&job("gem"));
        let store =
            SettingsPersister::installed_for_this_thread().expect("the fixture installs it");
        let controller = Rc::new(JobController::new(
            shown.ui.as_weak(),
            Arc::clone(&shown.db),
            Arc::clone(&shown.ctx),
            store,
        ));
        install(Rc::clone(&controller));
        let list = || {
            read_listing(&shown.db.lock().expect("library"), &HashMap::new()).expect("listing")
        };
        let jobs = shown.ui.global::<RenderJobsModel>();

        controller.take_listing(list());
        controller.show();
        assert!(jobs.get_job_view_can_update());

        let (owner, _) = start(&controller, 7).expect("start").expect("owner");
        controller.state.borrow_mut().current = Some(Running {
            owner,
            activity_id: None,
            pausing: false,
            result_waits: false,
        });
        controller.show();
        assert!(!jobs.get_job_view_can_update());
        assert_eq!(
            jobs.get_job_view_update_reason().as_str(),
            EditRefusal::RUNNING_SENTENCE
        );

        controller.state.borrow_mut().current = None;
        controller.show();
        assert!(jobs.get_job_view_can_update());

        shown
            .db
            .lock()
            .expect("library")
            .delete_render_job(7)
            .expect("delete");
        controller.take_listing(list());
        controller.take_listing(list());
        assert_eq!(jobs.get_job_view_id(), -1);
        controller.show();
        assert!(jobs.get_rows().iter().all(|row| row.id != 7));
        release_all();
    });
}
