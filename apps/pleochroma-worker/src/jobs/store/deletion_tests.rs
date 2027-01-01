//! The deletion of a job (see `cleanup`): a process that ends at any step leaves a job being
//! deleted or no job, the removal holds no lock, and a full disk does not stop it. A process
//! that ended after `k` removals is made by failing the removal of every later file and
//! dropping the store.

use super::{
    disk::{
        Disk,
        faults::{Fault, Point},
    },
    state_file::{
        asset_file_name, checkpoint_file_name, job_file_name, removing_file_name, result_file_name,
        state_file_name,
    },
    *,
};
use crate::{
    blocks::thread_start::spawn_named,
    test_support::{TempDir, scene},
};
use pleochroma_net::messages::WireColorSpace;
use std::sync::mpsc::{Receiver, Sender, channel};

const NOW: i64 = 1_791_302_580;
const DEADLINE: Duration = Duration::from_secs(10);
const PICTURE: &[u8] = b"picture!";
const MAP: &[u8] = b"sixby!";

fn submit(token: u8) -> JobSubmit {
    JobSubmit {
        client_token: [token; 16],
        label: format!("Job {token}"),
        scene: scene(16, 16),
        samples: 8,
        color_space: WireColorSpace::Srgb,
    }
}

/// A waiting job of alice with every file a job can have: job file, 6-byte map, state file,
/// and a picture and a checkpoint written beside them.
fn job_with_every_file(name: &str) -> (JobStore, TempDir, JobId) {
    let dir = TempDir::new(name);
    let store = JobStore::open(dir.path(), Limits::default(), NOW).unwrap();
    let source = dir.join("source");
    fs::write(&source, MAP).unwrap();
    let id = store
        .submit_with_asset("alice", &submit(1), Some(&source), NOW)
        .unwrap()
        .job_id;
    fs::write(dir.join(result_file_name(&id)), PICTURE).unwrap();
    fs::write(dir.join(checkpoint_file_name(&id)), b"acc").unwrap();
    (store, dir, id)
}

/// A store holding alice's finished 8-byte picture.
fn done(name: &str, limits: Limits) -> (Arc<JobStore>, TempDir, JobId) {
    let dir = TempDir::new(name);
    let store = JobStore::open(dir.path(), limits, NOW).unwrap();
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    store
        .claim_next(&AtomicBool::new(false), Duration::ZERO)
        .unwrap();
    store
        .finish_done(&id, PICTURE, String::new(), NOW + 1)
        .unwrap();
    (Arc::new(store), dir, id)
}

/// The files of `id` in the order a removal takes them.
fn removal_order(id: &JobId) -> [String; 6] {
    [
        job_file_name(id),
        result_file_name(id),
        asset_file_name(id),
        checkpoint_file_name(id),
        state_file_name(id),
        removing_file_name(id),
    ]
}

fn open_failing(dir: &TempDir, names: &[String]) -> JobStore {
    let disk = Disk::new(dir.path());
    for name in names {
        disk.faults.fail(Fault::Remove, name);
    }
    JobStore::open_on(disk, Limits::default(), NOW + 10).unwrap()
}

/// Pauses the next removal; the first receiver hears that it is there, the sender lets it go.
fn pause_removal(store: &JobStore) -> (Receiver<()>, Sender<()>) {
    let (reached, ready) = channel();
    let (release, resume) = channel::<()>();
    store.disk.faults.pause(Point::Removing, move || {
        reached.send(()).unwrap();
        resume.recv_timeout(DEADLINE).expect("released");
    });
    (ready, release)
}

/// The process ends after 0 to 5 of a deletion's removals. The job
/// comes back only as a job being deleted, with what is left counted to alice, and a clean
/// start finishes it. Fails when the deletion is recorded only after a removal failed (the job
/// comes back as a failed or waiting job) or when the state file goes before the others.
#[test]
fn a_process_ending_at_any_step_of_a_deletion_leaves_a_job_being_deleted() {
    for ended_after in 0..6 {
        let (store, dir, id) = job_with_every_file("deletion-steps");
        let order = removal_order(&id);
        let later = &order[ended_after..];
        for name in later {
            store.disk.faults.fail(Fault::Remove, name);
        }
        assert!(matches!(store.delete("alice", &id), Err(JobError::Io(_))));
        assert!(!dir.join(state_file_name(&id)).exists(), "committed");
        drop(store);

        let picture = if ended_after <= 1 { PICTURE.len() } else { 0 };
        let map = if ended_after <= 2 { MAP.len() } else { 0 };
        let left = (picture + map) as u64;
        let again = open_failing(&dir, later);
        let info = again.status("alice", &id).unwrap();
        assert_eq!(
            (info.phase, info.note.as_str()),
            (JobPhase::Cancelled, REMOVING_NOTE),
            "after {ended_after} removals"
        );
        let held = quota::bytes_held(&again.lock().records, "alice");
        assert_eq!(held, (left, left), "after {ended_after} removals");
        assert!(matches!(
            again.submit("alice", &submit(1), NOW + 11),
            Err(JobError::Io(_))
        ));
        assert!(
            again
                .claim_next(&AtomicBool::new(false), Duration::ZERO)
                .is_none()
        );
        drop(again);

        let clean = JobStore::open(dir.path(), Limits::default(), NOW + 20).unwrap();
        assert_eq!(clean.status("alice", &id), Err(JobError::Unknown));
        assert_eq!(clean.stored_bytes(), 0);
        for name in &order {
            assert!(!dir.join(name).exists(), "{name} after {ended_after}");
        }
    }
}

/// A delete whose commit fails was not accepted: the job stays as it was, in
/// its place in the queue, with all its files, also after a restart.
#[test]
fn a_delete_that_cannot_be_committed_changes_nothing() {
    let (store, dir, id) = job_with_every_file("deletion-uncommitted");
    let later = store.submit("alice", &submit(2), NOW + 1).unwrap().job_id;
    store.disk.faults.fail(Fault::Rename, &state_file_name(&id));
    assert!(matches!(store.delete("alice", &id), Err(JobError::Io(_))));
    assert_eq!(store.status("alice", &id).unwrap().phase, JobPhase::Queued);
    for name in &removal_order(&id)[..5] {
        assert!(dir.join(name).exists(), "{name} stays");
    }
    let stop = AtomicBool::new(false);
    let first = store.claim_next(&stop, Duration::ZERO).unwrap();
    assert_eq!(first.id, id, "still ahead of {later:?}");
    drop(store);

    let again = JobStore::open(dir.path(), Limits::default(), NOW + 10).unwrap();
    assert_eq!(again.status("alice", &id).unwrap().phase, JobPhase::Queued);
}

/// While a removal is under way the store answers: the job is a job being
/// deleted, a second delete and its token are refused, its picture is not handed out, an
/// expiry pass leaves it alone and another submission goes through. Fails when the removal
/// holds the store lock (the calls time out).
#[test]
fn a_paused_removal_does_not_block_the_store() {
    let (store, _dir, id) = done("deletion-paused", Limits::default());
    let (ready, release) = pause_removal(&store);
    let deleter = Arc::clone(&store);
    let deleting = spawn_named("deleter", move || deleter.delete("alice", &id)).unwrap();
    ready
        .recv_timeout(DEADLINE)
        .expect("the removal is reached");

    let (answer, answers) = channel();
    let other = Arc::clone(&store);
    let asking = spawn_named("asker", move || {
        let status = other.status("alice", &id);
        let again = other.delete("alice", &id);
        let reused = other.submit("alice", &submit(1), NOW + 2);
        let fetched = other.result("alice", &id);
        let cancelled = other.cancel("alice", &id, NOW + 2);
        let purged = other.purge_expired(NOW + 100_000_000);
        let unrelated = other.submit("bob", &submit(2), NOW + 2);
        answer
            .send((status, again, reused, fetched, cancelled, purged, unrelated))
            .unwrap();
    })
    .unwrap();
    let (status, again, reused, fetched, cancelled, purged, unrelated) = answers
        .recv_timeout(DEADLINE)
        .expect("the store stays usable");
    assert_eq!(status.unwrap().note, REMOVING_NOTE);
    assert_eq!(again, Err(JobError::Io(STILL_DELETING.to_owned())));
    assert_eq!(reused, Err(JobError::Io(STILL_DELETING.to_owned())));
    assert!(matches!(fetched, Err(JobError::State(_))), "{fetched:?}");
    assert!(matches!(cancelled, Err(JobError::State(_))));
    assert_eq!(purged, 0);
    assert!(unrelated.is_ok(), "{unrelated:?}");

    release.send(()).unwrap();
    assert_eq!(deleting.join().unwrap(), Ok(()));
    asking.join().unwrap();
    assert_eq!(store.status("alice", &id), Err(JobError::Unknown));
    assert!(store.submit("alice", &submit(1), NOW + 3).is_ok());
}

/// A submission that planned to evict a job which its owner is deleting
/// meanwhile waits for that removal and then has the room. Fails when the eviction does not
/// wait: the victim's bytes are still counted and the submission is refused.
#[test]
fn an_eviction_waits_for_a_delete_of_its_victim() {
    let limits = Limits {
        max_stored_bytes: 10,
        ..Limits::default()
    };
    let (store, dir, victim) = done("deletion-evict", limits);
    let source = dir.join("source");
    fs::write(&source, MAP).unwrap();
    let (ready, release) = pause_removal(&store);
    let (started, deleting) = channel();
    let deleter = Arc::clone(&store);
    store.disk.faults.pause(Point::Reserved, move || {
        let handle = spawn_named("deleter", move || deleter.delete("alice", &victim)).unwrap();
        ready
            .recv_timeout(DEADLINE)
            .expect("the removal is reached");
        started.send(handle).unwrap();
    });
    // Only the waiting eviction lets the delete go on.
    store.disk.faults.pause(Point::Waiting, move || {
        release.send(()).unwrap();
    });
    let stored = store.submit_with_asset("alice", &submit(2), Some(&source), NOW + 2);
    let handle = deleting.try_recv().expect("the delete ran");
    assert_eq!(handle.join().unwrap(), Ok(()));
    assert!(stored.is_ok(), "{stored:?}");
    assert_eq!(store.stored_bytes(), MAP.len() as u64);
}

/// With no state file writable (a full disk) a delete still goes through
/// and stays through a restart; what will not go is still counted to its owner there.
#[test]
fn a_delete_on_a_full_disk_is_committed() {
    for stuck in [false, true] {
        let (store, dir, id) = done("deletion-full-disk", Limits::default());
        store.disk.faults.fail(Fault::Write, &state_file_name(&id));
        let picture = result_file_name(&id);
        if stuck {
            store.disk.faults.fail(Fault::Remove, &picture);
        }
        assert_eq!(store.delete("alice", &id).is_err(), stuck);
        drop(store);

        let names = if stuck { vec![picture] } else { Vec::new() };
        let again = open_failing(&dir, &names);
        if stuck {
            assert_eq!(again.status("alice", &id).unwrap().note, REMOVING_NOTE);
            assert_eq!(quota::bytes_held(&again.lock().records, "alice"), (8, 8));
        } else {
            assert_eq!(again.status("alice", &id), Err(JobError::Unknown));
            assert_eq!(again.stored_bytes(), 0);
        }
    }
}

/// A retry that removes only some of the files counts what is still there.
/// Fails when the sizes of the first attempt stay on the record.
#[test]
fn a_retry_that_removes_a_part_counts_only_the_rest() {
    let (store, dir, id) = job_with_every_file("deletion-partial-retry");
    let picture = result_file_name(&id);
    let map = asset_file_name(&id);
    for name in [&picture, &map] {
        store.disk.faults.fail(Fault::Remove, name);
    }
    assert!(matches!(store.delete("alice", &id), Err(JobError::Io(_))));
    assert_eq!(store.stored_bytes(), (PICTURE.len() + MAP.len()) as u64);

    store.disk.faults.clear();
    store.disk.faults.fail(Fault::Remove, &picture);
    assert_eq!(store.retry_cleanup(), 0);
    assert!(!dir.join(&map).exists(), "the map went");
    assert_eq!(store.stored_bytes(), PICTURE.len() as u64);
    assert_eq!(store.status("alice", &id).unwrap().note, REMOVING_NOTE);

    store.disk.faults.clear();
    assert_eq!(store.retry_cleanup(), 1);
    assert_eq!(store.stored_bytes(), 0);
    assert_eq!(store.status("alice", &id), Err(JobError::Unknown));
}

/// A renamed state file beside a state file is a stale one (the token was used again by a
/// build that does not know the name): the job stays and the stale file goes. Fails when the
/// renamed file deletes the job.
#[test]
fn a_state_file_wins_over_a_stale_renamed_one() {
    let (store, dir, id) = done("deletion-stale", Limits::default());
    drop(store);
    fs::copy(
        dir.join(state_file_name(&id)),
        dir.join(removing_file_name(&id)),
    )
    .unwrap();

    let again = JobStore::open(dir.path(), Limits::default(), NOW + 10).unwrap();
    assert_eq!(again.result("alice", &id).unwrap().1, PICTURE);
    assert!(!dir.join(removing_file_name(&id)).exists());
}
