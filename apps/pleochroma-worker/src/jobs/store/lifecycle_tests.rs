//! The store through the life of a job: a state file that cannot be written, expired jobs
//! freeing their slots, one running job at a time, the render lane gate, the interruption of a
//! running job and the checkpoint it leaves.

use super::{
    state_file::{checkpoint_file_name, state_file_name},
    *,
};
use crate::test_support::{TempDir, hdr_scene, scene, unique_hdr};
use glam::Vec3;
use pleochroma_net::messages::WireColorSpace;

const NOW: i64 = 1_791_302_580;
const CLAIM_TIMEOUT: Duration = Duration::from_millis(5);

/// What a checkpoint of job `id` of `store` must belong to.
fn inputs_of(store: &JobStore, id: &JobId) -> RenderIdentity {
    RenderIdentity::of(&store.load_job(id).unwrap().0).unwrap()
}

fn submit(token: u8) -> JobSubmit {
    JobSubmit {
        client_token: [token; 16],
        label: format!("Job {token}"),
        scene: scene(16, 16),
        samples: 8,
        color_space: WireColorSpace::Srgb,
    }
}

fn open(name: &str, limits: Limits) -> (JobStore, TempDir) {
    let dir = TempDir::new(name);
    let store = JobStore::open(dir.path(), limits, NOW).unwrap();
    (store, dir)
}

/// Makes the state file of `id` unwritable: a folder stands where the file goes, so the
/// rename of a new state file onto it fails.
fn block_state_file(dir: &TempDir, id: &JobId) {
    let path = dir.join(state_file_name(id));
    let _ = fs::remove_file(&path);
    fs::create_dir(&path).unwrap();
}

fn unblock_state_file(dir: &TempDir, id: &JobId) {
    fs::remove_dir(dir.join(state_file_name(id))).unwrap();
}

/// A cancel whose state file cannot be written changes nothing, in memory or on disk,
/// and can be asked again.
#[test]
fn a_cancel_that_cannot_be_saved_leaves_the_job_waiting_and_can_be_asked_again() {
    let (store, dir) = open("cancel-unsaved", Limits::default());
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    block_state_file(&dir, &id);

    assert!(matches!(
        store.cancel("alice", &id, NOW + 1),
        Err(JobError::Io(_))
    ));
    assert_eq!(store.status("alice", &id).unwrap().phase, JobPhase::Queued);
    let stop = AtomicBool::new(false);
    // Still in the queue: an executor would take it.
    unblock_state_file(&dir, &id);
    assert_eq!(
        store.cancel("alice", &id, NOW + 2).unwrap().phase,
        JobPhase::Cancelled
    );
    assert!(store.claim_next(&stop, CLAIM_TIMEOUT).is_none());
    // And it stays cancelled after a restart.
    drop(store);
    let again = JobStore::open(dir.path(), Limits::default(), NOW + 3).unwrap();
    assert_eq!(
        again.status("alice", &id).unwrap().phase,
        JobPhase::Cancelled
    );
}

/// A job that ended while its state file could not be written is not
/// reported as ended, and is retried until the file is written. Fails when the ending is
/// shown before it is saved.
#[test]
fn a_finish_whose_state_file_cannot_be_written_is_retried_until_it_is() {
    let (store, dir) = open("finish-unsaved", Limits::default());
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let stop = AtomicBool::new(false);
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    block_state_file(&dir, &id);
    store.finish_failed(&id, "no luck", NOW + 1);
    assert_eq!(store.status("alice", &id).unwrap().phase, JobPhase::Running);
    // Nothing can be written yet.
    assert_eq!(store.retry_unsaved(), [] as [JobId; 0]);
    unblock_state_file(&dir, &id);
    assert_eq!(store.retry_unsaved(), [id]);
    assert_eq!(store.status("alice", &id).unwrap().phase, JobPhase::Failed);
    assert_eq!(store.retry_unsaved(), [] as [JobId; 0]);
    drop(store);
    let again = JobStore::open(dir.path(), Limits::default(), NOW + 2).unwrap();
    let info = again.status("alice", &id).unwrap();
    assert_eq!(
        (info.phase, info.note.as_str()),
        (JobPhase::Failed, "no luck")
    );
}

/// Expired jobs give up their slots when a submission arrives, whatever the executor
/// is doing, so a store full of expired jobs does not refuse.
#[test]
fn a_submission_frees_the_slots_of_expired_jobs_before_the_limit_is_checked() {
    let limits = Limits {
        max_jobs: 1,
        retention_secs: 100,
        ..Limits::default()
    };
    let (store, _dir) = open("purge-on-submit", limits);
    let old = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let stop = AtomicBool::new(false);
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    store.finish_failed(&old, "done", NOW + 1);
    // Another owner: it cannot take the room by evicting alice's job, only by expiry.
    assert!(matches!(
        store.submit("bob", &submit(2), NOW + 50),
        Err(JobError::Limit(_))
    ));
    assert!(store.submit("bob", &submit(2), NOW + 500).is_ok());
    assert_eq!(store.status("alice", &old), Err(JobError::Unknown));
}

/// A job that ends frees the slots of other expired jobs, not only an idle pass.
#[test]
fn an_ending_job_purges_the_expired_jobs() {
    let limits = Limits {
        retention_secs: 100,
        ..Limits::default()
    };
    let (store, _dir) = open("purge-on-finish", limits);
    let old = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let later = store.submit("bob", &submit(2), NOW).unwrap().job_id;
    let stop = AtomicBool::new(false);
    let first = store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    assert_eq!(first.id, old);
    store.finish_failed(&old, "done", NOW + 1);
    let second = store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    assert_eq!(second.id, later);
    store.finish_failed(&later, "done", NOW + 500);
    assert_eq!(store.status("alice", &old), Err(JobError::Unknown));
    assert_eq!(store.status("bob", &later).unwrap().phase, JobPhase::Failed);
}

/// The limits can be asked on their own, before anything is uploaded.
#[test]
fn the_room_check_refuses_a_full_store_and_counts_expired_jobs_as_room() {
    let limits = Limits {
        max_jobs: 1,
        retention_secs: 100,
        ..Limits::default()
    };
    let (store, _dir) = open("room", limits);
    assert!(store.check_room("alice", NOW).is_ok());
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    assert!(matches!(
        store.check_room("bob", NOW + 1),
        Err(JobError::Limit(_))
    ));
    let stop = AtomicBool::new(false);
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    store.finish_failed(&id, "done", NOW + 2);
    assert!(matches!(
        store.check_room("bob", NOW + 3),
        Err(JobError::Limit(_))
    ));
    assert!(store.check_room("bob", NOW + 500).is_ok());
}

/// The store has one running slot, so a second claim while a job runs is refused
/// instead of dropping the first job's cancel flag.
#[test]
fn a_second_claim_is_refused_while_a_job_runs() {
    let (store, _dir) = open("one-at-a-time", Limits::default());
    let first = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let second = store.submit("alice", &submit(2), NOW + 1).unwrap().job_id;
    let stop = AtomicBool::new(false);
    let claim = store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    assert_eq!(claim.id, first);
    assert!(store.claim_next(&stop, CLAIM_TIMEOUT).is_none());
    // The first job's cancel flag still reaches it.
    store.cancel("alice", &first, NOW + 2).unwrap();
    assert!(claim.cancel.load(Ordering::Acquire));
    store.finish_cancelled(&first, NOW + 3);
    assert_eq!(store.claim_next(&stop, CLAIM_TIMEOUT).unwrap().id, second);
}

/// A job an administrator cancels says so, queued or running, and the next claim
/// does not inherit the note.
#[test]
fn an_administrator_cancel_leaves_its_own_note() {
    let (store, _dir) = open("admin-cancel", Limits::default());
    let first = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let second = store.submit("alice", &submit(2), NOW + 1).unwrap().job_id;
    let third = store.submit("alice", &submit(3), NOW + 2).unwrap().job_id;
    let stop = AtomicBool::new(false);
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    store
        .cancel_by("alice", &first, CancelledBy::Administrator, NOW + 3)
        .unwrap();
    store.finish_cancelled(&first, NOW + 4);
    assert_eq!(
        store.status("alice", &first).unwrap().note,
        ADMIN_CANCELLED_NOTE
    );
    // A queued job, cancelled by an administrator.
    let info = store
        .cancel_by("alice", &second, CancelledBy::Administrator, NOW + 5)
        .unwrap();
    assert_eq!(info.note, ADMIN_CANCELLED_NOTE);
    // The owner's cancel of a later running job keeps the owner's note.
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    store.cancel("alice", &third, NOW + 6).unwrap();
    store.finish_cancelled(&third, NOW + 7);
    assert_eq!(store.status("alice", &third).unwrap().note, CANCELLED_NOTE);
}

/// No job is claimed after the render lane was switched off, however long the job
/// waited; switching it on again lets the waiting job go.
#[test]
fn no_job_is_claimed_while_the_lane_is_off() {
    let (store, _dir) = open("lane-gate", Limits::default());
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let stop = AtomicBool::new(false);
    let lane = AtomicBool::new(true);
    let on = || lane.load(Ordering::Acquire);

    lane.store(false, Ordering::Release);
    assert!(store.claim_next_while(&stop, CLAIM_TIMEOUT, &on).is_none());
    assert_eq!(store.status("alice", &id).unwrap().phase, JobPhase::Queued);

    lane.store(true, Ordering::Release);
    assert_eq!(
        store
            .claim_next_while(&stop, CLAIM_TIMEOUT, &on)
            .unwrap()
            .id,
        id
    );
}

/// An interrupted job goes back to the front of the queue with the samples it had.
#[test]
fn an_interrupted_job_is_queued_again_first_with_its_samples() {
    let (store, _dir) = open("interrupt", Limits::default());
    let first = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let second = store.submit("alice", &submit(2), NOW + 1).unwrap().job_id;
    let stop = AtomicBool::new(false);
    assert_eq!(store.claim_next(&stop, CLAIM_TIMEOUT).unwrap().id, first);
    store.finish_interrupted(&first, Interruption::Saved { saved: 3 });
    let info = store.status("alice", &first).unwrap();
    assert_eq!((info.phase, info.samples_done), (JobPhase::Queued, 3));
    assert_eq!(store.claim_next(&stop, CLAIM_TIMEOUT).unwrap().id, first);
    // A render that never started keeps what the job had.
    store.finish_interrupted(&first, Interruption::NotStarted);
    let info = store.status("alice", &first).unwrap();
    assert_eq!((info.phase, info.samples_done), (JobPhase::Queued, 3));
    assert_eq!(store.claim_next(&stop, CLAIM_TIMEOUT).unwrap().id, first);
    // Live progress beyond the last save is not claimed for the waiting job.
    store.set_progress(&first, 7);
    store.finish_interrupted(&first, Interruption::SaveFailed { saved: 3 });
    let info = store.status("alice", &first).unwrap();
    assert_eq!(
        (info.samples_done, info.note.as_str()),
        (3, SAVE_FAILED_NOTE)
    );
    assert_eq!(store.claim_next(&stop, CLAIM_TIMEOUT).unwrap().id, first);
    store.finish_failed(&first, "done", NOW + 2);
    assert_eq!(store.claim_next(&stop, CLAIM_TIMEOUT).unwrap().id, second);
}

/// A job waiting after a failed save keeps the HDR map it renders with.
/// Fails when that interruption releases the job's files as an ending does.
#[test]
fn a_job_waiting_after_a_failed_save_keeps_its_hdr_map() {
    let (store, dir) = open("interrupt-map", Limits::default());
    let map = unique_hdr(8, 4);
    let source = dir.create_dir("source").join("map.hdr");
    fs::write(&source, &map).unwrap();
    let request = JobSubmit {
        scene: hdr_scene(&map, (8, 4), (16, 16)),
        ..submit(1)
    };
    let id = store
        .submit_with_asset("alice", &request, Some(&source), NOW)
        .unwrap()
        .job_id;
    let stop = AtomicBool::new(false);
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    store.finish_interrupted(&id, Interruption::SaveFailed { saved: 0 });
    assert_eq!(store.load_asset(&id), Some(map));
}

/// A cancel whose state write fails leaves the job in the queue, so the next
/// claim takes it. Fails when the queue entry is removed before the write.
#[test]
fn a_cancel_that_cannot_be_saved_keeps_the_job_in_the_queue() {
    let (store, _dir) = open("cancel-unsaved-queue", Limits::default());
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    store
        .disk
        .faults
        .fail(super::disk::faults::Fault::Write, &state_file_name(&id));
    assert!(matches!(
        store.cancel("alice", &id, NOW + 1),
        Err(JobError::Io(_))
    ));
    store.disk.faults.clear();
    let stop = AtomicBool::new(false);
    let claimed = store.claim_next(&stop, CLAIM_TIMEOUT).map(|claim| claim.id);
    assert_eq!(claimed, Some(id));
}

/// Deleting a waiting job removes the map it owns. Fails when the delete
/// leaves the map file behind or keeps counting it.
#[test]
fn deleting_a_waiting_job_removes_its_own_map() {
    let (store, dir) = open("delete-map", Limits::default());
    let map = unique_hdr(8, 4);
    let source = dir.create_dir("source").join("map.hdr");
    fs::write(&source, &map).unwrap();
    let id = store
        .submit_with_asset("alice", &submit(1), Some(&source), NOW)
        .unwrap()
        .job_id;
    assert_eq!(store.load_asset(&id), Some(map));
    store.delete("alice", &id).unwrap();
    assert_eq!(store.load_asset(&id), None);
    assert_eq!(store.stored_bytes(), 0);
}

/// A restart goes on from the checkpoint of the job that was rendering.
#[test]
fn a_restart_resumes_a_job_from_its_checkpoint() {
    let (store, dir) = open("resume", Limits::default());
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let stop = AtomicBool::new(false);
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    let sum = vec![Vec3::ONE; 16 * 16];
    let inputs = inputs_of(&store, &id);
    store
        .save_checkpoint(&id, &inputs, (16, 16), 3, &sum)
        .unwrap();
    drop(store);

    let again = JobStore::open(dir.path(), Limits::default(), NOW + 10).unwrap();
    let info = again.status("alice", &id).unwrap();
    assert_eq!((info.phase, info.samples_done), (JobPhase::Queued, 3));
    assert_eq!(info.note, RESUME_NOTE);
    let checkpoint = again
        .load_checkpoint(&id, &inputs, (16, 16), 8)
        .unwrap()
        .unwrap();
    assert_eq!((checkpoint.done, checkpoint.sum), (3, sum));
}

/// A cancel that arrives before the executor reports the interruption ends
/// the job. Fails when the interruption requeues a cancelled job.
#[test]
fn an_interruption_does_not_drop_a_cancel_that_arrived_first() {
    let (store, _dir) = open("interrupt-cancelled", Limits::default());
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let stop = AtomicBool::new(false);
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    store.cancel("alice", &id, NOW + 1).unwrap();
    store.finish_interrupted(&id, Interruption::Saved { saved: 3 });
    assert_eq!(
        store.status("alice", &id).unwrap().phase,
        JobPhase::Cancelled
    );
}

/// A checkpoint that cannot be read (a folder stands in its place) is left
/// where it is, and no saved samples are claimed for it. Fails when a read error counts as a
/// mismatch (restart note, file removed) or the header alone as proof.
#[test]
fn a_restart_keeps_a_checkpoint_it_cannot_read_and_claims_nothing() {
    let (store, dir) = open("resume-unreadable", Limits::default());
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let stop = AtomicBool::new(false);
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    fs::create_dir(dir.join(checkpoint_file_name(&id))).unwrap();
    drop(store);

    for start in [NOW + 10, NOW + 20] {
        let again = JobStore::open(dir.path(), Limits::default(), start).unwrap();
        let info = again.status("alice", &id).unwrap();
        assert_eq!(
            (info.samples_done, info.note.as_str()),
            (0, UNREADABLE_NOTE)
        );
        assert!(dir.join(checkpoint_file_name(&id)).is_dir());
    }
}

/// A checkpoint that does not belong to the job is not trusted: the job starts over.
#[test]
fn a_restart_ignores_a_checkpoint_of_another_picture() {
    let (store, dir) = open("resume-mismatch", Limits::default());
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let stop = AtomicBool::new(false);
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    let inputs = inputs_of(&store, &id);
    store
        .save_checkpoint(&id, &inputs, (8, 8), 3, &vec![Vec3::ONE; 64])
        .unwrap();
    drop(store);

    let again = JobStore::open(dir.path(), Limits::default(), NOW + 10).unwrap();
    let info = again.status("alice", &id).unwrap();
    assert_eq!((info.samples_done, info.note.as_str()), (0, DISCARDED_NOTE));
    assert!(!dir.join(checkpoint_file_name(&id)).exists());
}

/// The checkpoint goes with the job's end, however it ends.
#[test]
fn the_checkpoint_is_removed_when_the_job_ends() {
    let (store, dir) = open("checkpoint-gone", Limits::default());
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let stop = AtomicBool::new(false);
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    let inputs = inputs_of(&store, &id);
    store
        .save_checkpoint(&id, &inputs, (16, 16), 2, &vec![Vec3::ZERO; 256])
        .unwrap();
    assert!(dir.join(checkpoint_file_name(&id)).is_file());
    store
        .finish_done(&id, b"png", String::new(), NOW + 1)
        .unwrap();
    assert!(!dir.join(checkpoint_file_name(&id)).exists());
}

/// The note a finished job is given is the note the owner reads back.
#[test]
fn a_finished_job_keeps_the_note_it_was_given() {
    let (store, _dir) = open("done-note", Limits::default());
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let stop = AtomicBool::new(false);
    store.claim_next(&stop, CLAIM_TIMEOUT).unwrap();
    let sentence = "Ray-Traced leaves out inclusions. Path-Traced shows them.";
    store
        .finish_done(&id, b"png", sentence.to_owned(), NOW + 1)
        .unwrap();
    let (_, info) = store.describe(&id).unwrap();
    assert_eq!(info.phase, pleochroma_net::messages::JobPhase::Done);
    assert_eq!(info.note, sentence);
}

/// The administrator's list is the store's records under one lock, every owner
/// with its owner key, newest first; no file is read, so it still answers when the state files
/// are gone from the folder.
#[test]
fn list_all_spans_every_owner_newest_first_under_one_lock() {
    let (store, dir) = open("list-all", Limits::default());
    let old = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let middle = store.submit("bob", &submit(2), NOW + 10).unwrap().job_id;
    let new = store.submit("alice", &submit(3), NOW + 20).unwrap().job_id;
    for id in [&old, &middle, &new] {
        fs::remove_file(dir.join(state_file_name(id))).unwrap();
    }
    let listed: Vec<(String, JobId)> = store
        .list_all()
        .into_iter()
        .map(|(owner, info)| (owner, info.job_id))
        .collect();
    assert_eq!(
        listed,
        [
            ("alice".to_owned(), new),
            ("bob".to_owned(), middle),
            ("alice".to_owned(), old),
        ]
    );
}
