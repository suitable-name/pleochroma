//! The commit point of an ending: a restart, a cancel or a request that falls between the
//! publication of a result and the replacement of its state file.

use super::{
    disk::faults::{Fault, Point},
    state_file::{checkpoint_file_name, result_file_name, state_file_name},
    *,
};
use crate::{
    blocks::thread_start::spawn_named,
    test_support::{TempDir, scene},
};
use glam::Vec3;
use pleochroma_net::messages::WireColorSpace;
use std::sync::mpsc::channel;

const NOW: i64 = 1_791_302_580;
const DEADLINE: Duration = Duration::from_secs(10);
const PICTURE: &[u8] = b"picture!";
const MAP: &[u8] = b"map bytes";

fn submit(token: u8) -> JobSubmit {
    JobSubmit {
        client_token: [token; 16],
        label: format!("Job {token}"),
        scene: scene(16, 16),
        samples: 8,
        color_space: WireColorSpace::Srgb,
    }
}

fn claim(store: &JobStore) -> Option<JobId> {
    store
        .claim_next(&AtomicBool::new(false), Duration::ZERO)
        .map(|claim| claim.id)
}

/// A running job with its own map and a checkpoint of 3 samples; the budget holds exactly
/// its map and its picture.
fn running(name: &str) -> (JobStore, TempDir, JobId) {
    let dir = TempDir::new(name);
    let limits = Limits {
        max_stored_bytes: (MAP.len() + PICTURE.len()) as u64,
        ..Limits::default()
    };
    let store = JobStore::open(dir.path(), limits, NOW).unwrap();
    let source = dir.join("source");
    fs::write(&source, MAP).unwrap();
    let id = store
        .submit_with_asset("alice", &submit(1), Some(&source), NOW)
        .unwrap()
        .job_id;
    assert_eq!(claim(&store), Some(id));
    let inputs = RenderIdentity::of(&store.load_job(&id).unwrap().0).unwrap();
    store
        .save_checkpoint(&id, &inputs, (16, 16), 3, &vec![Vec3::ONE; 256])
        .unwrap();
    (store, dir, id)
}

fn block_ending(store: &JobStore, id: &JobId) {
    store.disk.faults.fail(Fault::Write, &state_file_name(id));
}

fn reopen(dir: &TempDir) -> JobStore {
    JobStore::open(dir.path(), Limits::default(), NOW + 10).unwrap()
}

/// A process that ends before the ending is saved keeps the job and its
/// inputs, and never said it was done. Fails when the picture's publication releases the map
/// or the checkpoint, or reports `Done` first.
#[test]
fn an_ending_that_was_never_saved_comes_back_as_a_job_to_run_with_its_inputs() {
    let (store, dir, id) = running("commit-lost");
    block_ending(&store, &id);
    assert_eq!(
        store.finish_done(&id, PICTURE, String::new(), NOW + 1),
        Ok(Ending::Pending)
    );

    let info = store.status("alice", &id).unwrap();
    assert_eq!(
        (info.phase, info.note.as_str(), info.result_len),
        (JobPhase::Running, SAVE_PENDING_NOTE, None)
    );
    assert!(matches!(
        store.result("alice", &id),
        Err(JobError::State(_))
    ));
    assert_eq!(store.load_asset(&id), Some(MAP.to_vec()));
    assert!(dir.join(checkpoint_file_name(&id)).is_file());
    // The picture still holds its reservation: not one more byte fits.
    let source = dir.join("one");
    fs::write(&source, b"x").unwrap();
    assert!(matches!(
        store.submit_with_asset("bob", &submit(2), Some(&source), NOW + 2),
        Err(JobError::Limit(_))
    ));
    drop(store);

    let again = reopen(&dir);
    let info = again.status("alice", &id).unwrap();
    assert_eq!(
        (info.phase, info.samples_done, info.note.as_str()),
        (JobPhase::Queued, 3, RESUME_NOTE)
    );
    assert_eq!(again.load_asset(&id), Some(MAP.to_vec()));
    assert!(!dir.join(result_file_name(&id)).exists());
    assert_eq!(again.stored_bytes(), MAP.len() as u64);
    assert_eq!(claim(&again), Some(id));
}

/// A retried ending is saved once and then survives a restart with the
/// exact picture, without another render. The first store is the control without a fault.
/// Fails when the retry is lost or the recovered job is queued again.
#[test]
fn a_saved_ending_recovers_the_exact_picture_and_is_not_rendered_again() {
    for fails_first in [false, true] {
        let (store, dir, id) = running("commit-retried");
        if fails_first {
            block_ending(&store, &id);
        }
        let ending = store
            .finish_done(&id, PICTURE, String::new(), NOW + 1)
            .unwrap();
        assert_eq!(ending == Ending::Pending, fails_first);
        store.disk.faults.clear();
        let retried = store.retry_unsaved();
        assert_eq!(retried.len(), usize::from(fails_first));
        assert_eq!(store.retry_unsaved(), [] as [JobId; 0]);
        assert_eq!(store.load_asset(&id), None);
        assert!(!dir.join(checkpoint_file_name(&id)).exists());
        drop(store);

        let again = reopen(&dir);
        let (info, bytes) = again.result("alice", &id).unwrap();
        assert_eq!((info.phase, bytes.as_slice()), (JobPhase::Done, PICTURE));
        assert_eq!(again.stored_bytes(), PICTURE.len() as u64);
        assert_eq!(claim(&again), None);
    }
}

/// Failed and cancelled endings have the same commit point. Fails when
/// either is shown before it is saved or is forgotten by the retry.
#[test]
fn a_failed_or_cancelled_ending_stays_pending_until_it_is_saved() {
    for cancelled in [false, true] {
        let (store, dir, id) = running("commit-other-endings");
        block_ending(&store, &id);
        if cancelled {
            store.cancel("alice", &id, NOW + 1).unwrap();
            store.finish_cancelled(&id, NOW + 1);
        } else {
            store.finish_failed(&id, "no luck", NOW + 1);
        }
        assert_eq!(store.status("alice", &id).unwrap().phase, JobPhase::Running);
        assert_eq!(store.load_asset(&id), Some(MAP.to_vec()));
        store.disk.faults.clear();
        assert_eq!(store.retry_unsaved(), [id]);
        drop(store);

        let info = reopen(&dir).status("alice", &id).unwrap();
        let expected = if cancelled {
            (JobPhase::Cancelled, CANCELLED_NOTE)
        } else {
            (JobPhase::Failed, "no luck")
        };
        assert_eq!((info.phase, info.note.as_str()), expected);
    }
}

/// A picture beside a state that says `Running` proves nothing. Fails when
/// recovery takes the file for a finished job or keeps it uncounted.
#[test]
fn a_stray_picture_does_not_complete_a_running_job() {
    let (store, dir, id) = running("commit-stray");
    drop(store);
    fs::write(dir.join(result_file_name(&id)), b"stray").unwrap();

    let again = reopen(&dir);
    assert_eq!(again.status("alice", &id).unwrap().phase, JobPhase::Queued);
    assert!(!dir.join(result_file_name(&id)).exists());
}

/// A job whose ending cannot be saved gives the running slot back: the next
/// job is claimed, renders and publishes its picture while the first still reads as running
/// and keeps its map. Fails when the unsaved ending holds the slot or the picture
/// reservation.
#[test]
fn an_unsaved_ending_does_not_stop_the_queue() {
    let (store, _dir, first) = running("commit-queue");
    let second = store.submit("bob", &submit(2), NOW + 1).unwrap().job_id;
    block_ending(&store, &first);
    assert_eq!(store.rendering(), Some(first));
    // The first ends as failed: the byte budget has room for one picture only.
    store.finish_failed(&first, "no luck", NOW + 1);
    assert_eq!(store.rendering(), None);

    assert_eq!(claim(&store), Some(second));
    assert_eq!(store.rendering(), Some(second));
    assert_eq!(
        store.finish_done(&second, PICTURE, String::new(), NOW + 2),
        Ok(Ending::Saved)
    );
    assert_eq!(
        store.status("alice", &first).unwrap().phase,
        JobPhase::Running
    );
    assert_eq!(store.load_asset(&first), Some(MAP.to_vec()));
    store.disk.faults.clear();
    assert_eq!(store.retry_unsaved(), [first]);
}

/// A job whose start cannot be saved stays queued, without holding up the
/// jobs behind it, and is claimed once its state file can be written. Fails when the claim
/// ignores the failed write.
#[test]
fn a_job_that_cannot_save_its_start_stays_queued() {
    let dir = TempDir::new("commit-start");
    let store = JobStore::open(dir.path(), Limits::default(), NOW).unwrap();
    let first = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let second = store.submit("alice", &submit(2), NOW + 1).unwrap().job_id;
    block_ending(&store, &first);

    assert_eq!(claim(&store), Some(second));
    store.finish_failed(&second, "done", NOW + 2);
    // Alone in the queue it is tried once per claim, which then ends with nothing.
    assert_eq!(claim(&store), None);
    assert_eq!(
        store.status("alice", &first).unwrap().phase,
        JobPhase::Queued
    );

    store.disk.faults.clear();
    assert_eq!(claim(&store), Some(first));
}

/// While the state file is being written the store serves other requests,
/// and nothing can change the job whose ending is being written. Fails when the write holds
/// the store lock (the requests time out) or a cancel, delete or second picture gets in.
#[test]
fn a_pending_ending_blocks_only_its_own_job() {
    let (store, dir, id) = running("commit-gated");
    let store = Arc::new(store);
    let (reached, ready) = channel();
    let (release, resume) = channel::<()>();
    store.disk.faults.pause(Point::Commit, move || {
        reached.send(()).unwrap();
        resume.recv_timeout(DEADLINE).expect("released");
    });
    let writer = Arc::clone(&store);
    let writing = spawn_named("commit-writer", move || {
        writer.finish_done(&id, PICTURE, String::new(), NOW + 1)
    })
    .unwrap();
    ready.recv_timeout(DEADLINE).expect("the write is reached");

    let (answer, answers) = channel();
    let other = Arc::clone(&store);
    let asking = spawn_named("commit-asker", move || {
        let cancel = other.cancel("alice", &id, NOW + 2);
        let delete = other.delete("alice", &id);
        let fetch = other.result("alice", &id);
        let second = other.finish_done(&id, b"other", String::new(), NOW + 2);
        other.finish_failed(&id, "too late", NOW + 2);
        // No map: the budget is taken up by this job's map and reserved picture.
        let unrelated = other.submit("bob", &submit(2), NOW + 2);
        answer
            .send((cancel, delete, fetch, second, unrelated))
            .unwrap();
    })
    .unwrap();
    let (cancel, delete, fetch, second, unrelated) = answers
        .recv_timeout(DEADLINE)
        .expect("the store stays usable");
    assert!(matches!(cancel, Err(JobError::State(_))));
    assert!(matches!(delete, Err(JobError::State(_))));
    assert!(matches!(fetch, Err(JobError::State(_))));
    assert!(matches!(second, Err(JobError::State(_))));
    assert!(unrelated.is_ok(), "{unrelated:?}");

    release.send(()).unwrap();
    assert_eq!(writing.join().unwrap(), Ok(Ending::Saved));
    asking.join().unwrap();
    assert_eq!(store.result("alice", &id).unwrap().1, PICTURE);
    drop(store);
    assert_eq!(reopen(&dir).result("alice", &id).unwrap().1, PICTURE);
}
