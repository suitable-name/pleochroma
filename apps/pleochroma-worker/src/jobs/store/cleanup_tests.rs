//! Removals that fail: the file stays counted, its token stays taken, and it is refunded
//! once, when it is really gone. Bytes are measured on disk, not read from the store.

use super::{
    disk::{
        Disk,
        faults::{Fault, Point},
    },
    state_file::{asset_file_name, job_file_name, result_file_name, state_file_name},
    *,
};
use crate::test_support::{TempDir, scene};
use pleochroma_net::messages::WireColorSpace;

const NOW: i64 = 1_791_302_580;
const PICTURE: &[u8] = b"picture!";

fn submit(token: u8, label: &str) -> JobSubmit {
    JobSubmit {
        client_token: [token; 16],
        label: label.to_owned(),
        scene: scene(16, 16),
        samples: 8,
        color_space: WireColorSpace::Srgb,
    }
}

/// The bytes of every picture and map in the folder (the test's sources have no extension).
fn on_disk(dir: &TempDir) -> u64 {
    fs::read_dir(dir.path())
        .unwrap()
        .map(Result::unwrap)
        .filter(|file| {
            file.path()
                .extension()
                .is_some_and(|extension| extension == "hdr" || extension == "png")
        })
        .map(|file| file.metadata().unwrap().len())
        .sum()
}

fn source(dir: &TempDir, bytes: usize) -> PathBuf {
    let path = dir.join(format!("source{bytes}"));
    fs::write(&path, vec![5_u8; bytes]).unwrap();
    path
}

fn ten_bytes_in_total() -> Limits {
    Limits {
        max_stored_bytes: 10,
        ..Limits::default()
    }
}

fn ten_bytes_per_owner() -> Limits {
    Limits {
        max_stored_bytes_per_owner: 10,
        ..Limits::default()
    }
}

/// A store whose budget is `limits`, holding alice's finished 8-byte picture.
fn done(name: &str, limits: Limits) -> (JobStore, TempDir, JobId) {
    let dir = TempDir::new(name);
    let store = JobStore::open(dir.path(), limits, NOW).unwrap();
    let id = store
        .submit("alice", &submit(1, "first"), NOW)
        .unwrap()
        .job_id;
    store
        .claim_next(&AtomicBool::new(false), Duration::ZERO)
        .unwrap();
    store
        .finish_done(&id, PICTURE, String::new(), NOW + 1)
        .unwrap();
    (store, dir, id)
}

/// Reopens the folder while removing `name` still fails.
fn reopen_stuck(dir: &TempDir, limits: Limits, name: &str) -> JobStore {
    let disk = Disk::new(dir.path());
    disk.faults.fail(Fault::Remove, name);
    JobStore::open_on(disk, limits, NOW + 10).unwrap()
}

/// A delete that cannot remove the picture says so, keeps the charge for
/// the owner and in total, keeps the token, survives a restart and refunds once. Fails when
/// the record is dropped or its bytes are forgotten.
#[test]
fn a_failed_delete_keeps_the_charge_and_the_token_until_the_file_is_gone() {
    for (limits, other) in [
        (ten_bytes_in_total(), "bob"),
        (ten_bytes_per_owner(), "alice"),
    ] {
        let (store, dir, id) = done("cleanup-delete", limits);
        let picture = result_file_name(&id);
        store.disk.faults.fail(Fault::Remove, &picture);
        assert!(matches!(store.delete("alice", &id), Err(JobError::Io(_))));
        assert!(!dir.join(job_file_name(&id)).exists(), "the rest went");
        assert_eq!(store.status("alice", &id).unwrap().note, REMOVING_NOTE);
        assert_eq!((on_disk(&dir), store.stored_bytes()), (8, 8));
        drop(store);

        let again = reopen_stuck(&dir, limits, &picture);
        assert_eq!((on_disk(&dir), again.stored_bytes()), (8, 8));
        let map = source(&dir, 3);
        assert!(matches!(
            again.submit_with_asset(other, &submit(2, "next"), Some(&map), NOW + 11),
            Err(JobError::Limit(_))
        ));
        assert!(matches!(
            again.submit("alice", &submit(1, "reused"), NOW + 12),
            Err(JobError::Io(_))
        ));
        assert_eq!(again.retry_cleanup(), 0);
        assert_eq!(fs::read(dir.join(&picture)).unwrap(), PICTURE);

        again.disk.faults.clear();
        assert_eq!(again.retry_cleanup(), 1);
        assert_eq!((on_disk(&dir), again.stored_bytes()), (0, 0));
        assert!(!dir.join(state_file_name(&id)).exists());
        let reused = again
            .submit("alice", &submit(1, "reused"), NOW + 13)
            .unwrap();
        assert_eq!((reused.job_id, reused.label.as_str()), (id, "reused"));
        assert_eq!(again.retry_cleanup(), 0);
        assert!(again.load_job(&id).is_ok(), "the retry spares the new job");
    }
}

/// A restart finishes a removal that was recorded, before the token can be
/// used. Without the fault the delete is immediate (the control). Fails when the recorded
/// removal is not resumed.
#[test]
fn a_restart_finishes_a_recorded_removal() {
    for stuck in [false, true] {
        let (store, dir, id) = done("cleanup-restart", Limits::default());
        if stuck {
            store
                .disk
                .faults
                .fail(Fault::Remove, &result_file_name(&id));
        }
        assert_eq!(store.delete("alice", &id).is_err(), stuck);
        drop(store);
        let again = JobStore::open(dir.path(), Limits::default(), NOW + 10).unwrap();
        assert_eq!(again.status("alice", &id), Err(JobError::Unknown));
        assert_eq!((on_disk(&dir), again.stored_bytes()), (0, 0));
        assert!(!dir.join(state_file_name(&id)).exists());
    }
}

/// An expired job whose picture will not go stays counted until a retry
/// removes it. Fails when expiry drops the record regardless.
#[test]
fn a_failed_expiry_keeps_the_charge_until_the_retry() {
    let limits = Limits {
        retention_secs: 100,
        ..ten_bytes_in_total()
    };
    let (store, dir, id) = done("cleanup-expiry", limits);
    store
        .disk
        .faults
        .fail(Fault::Remove, &result_file_name(&id));
    assert_eq!(store.purge_expired(NOW + 500), 0);
    assert_eq!((on_disk(&dir), store.stored_bytes()), (8, 8));
    assert!(store.status("alice", &id).is_ok());
    store.disk.faults.clear();
    assert_eq!(store.retry_cleanup(), 1);
    assert_eq!(store.retry_cleanup(), 0);
    assert_eq!((on_disk(&dir), store.stored_bytes()), (0, 0));
    assert_eq!(store.status("alice", &id), Err(JobError::Unknown));
}

/// Bytes of an eviction that failed are not given to the replacement, which
/// is not stored. Fails when the victim's record is dropped with its file still there.
#[test]
fn a_failed_eviction_refuses_the_replacement() {
    let (store, dir, first) = done("cleanup-eviction", ten_bytes_in_total());
    store
        .disk
        .faults
        .fail(Fault::Remove, &result_file_name(&first));
    let map = source(&dir, 5);
    let refused = store.submit_with_asset("alice", &submit(2, "next"), Some(&map), NOW + 2);
    assert!(matches!(refused, Err(JobError::Io(_))), "{refused:?}");
    let second = derive_job_id("alice", &[2; 16]);
    assert_eq!(store.status("alice", &second), Err(JobError::Unknown));
    assert!(!dir.join(state_file_name(&second)).exists());
    assert_eq!((on_disk(&dir), store.stored_bytes()), (8, 8));

    store.disk.faults.clear();
    assert_eq!(store.retry_cleanup(), 1);
    store
        .submit_with_asset("alice", &submit(2, "next"), Some(&map), NOW + 3)
        .unwrap();
    assert_eq!((on_disk(&dir), store.stored_bytes()), (5, 5));
}

/// An HDR map that stays when its job ends is still counted, also after a
/// restart, and is refunded once. Fails when the ending forgets the map's bytes.
#[test]
fn a_map_that_stays_at_completion_is_counted_until_it_is_gone() {
    let dir = TempDir::new("cleanup-map");
    let limits = Limits {
        max_stored_bytes: 14,
        ..Limits::default()
    };
    let store = JobStore::open(dir.path(), limits, NOW).unwrap();
    let id = store
        .submit_with_asset("alice", &submit(1, "lit"), Some(&source(&dir, 6)), NOW)
        .unwrap()
        .job_id;
    store
        .claim_next(&AtomicBool::new(false), Duration::ZERO)
        .unwrap();
    let map = asset_file_name(&id);
    store.disk.faults.fail(Fault::Remove, &map);
    store
        .finish_done(&id, PICTURE, String::new(), NOW + 1)
        .unwrap();
    assert_eq!(store.status("alice", &id).unwrap().note, LEFTOVER_NOTE);
    assert_eq!((on_disk(&dir), store.stored_bytes()), (14, 14));
    drop(store);

    let again = reopen_stuck(&dir, limits, &map);
    assert_eq!((on_disk(&dir), again.stored_bytes()), (14, 14));
    let one = source(&dir, 1);
    assert!(matches!(
        again.submit_with_asset("bob", &submit(2, "next"), Some(&one), NOW + 11),
        Err(JobError::Limit(_))
    ));
    again.disk.faults.clear();
    assert_eq!(again.retry_cleanup(), 1);
    assert_eq!(again.retry_cleanup(), 0);
    assert_eq!((on_disk(&dir), again.stored_bytes()), (8, 8));
    assert_eq!(again.result("alice", &id).unwrap().1, PICTURE);
}

/// A picture discarded by a cancel after it was written stays counted when
/// it cannot be removed. Fails when the cancel refunds it at once.
#[test]
fn a_cancelled_picture_that_stays_is_counted_until_it_is_gone() {
    let dir = TempDir::new("cleanup-cancelled-picture");
    let store = Arc::new(JobStore::open(dir.path(), ten_bytes_in_total(), NOW).unwrap());
    let id = store
        .submit("alice", &submit(1, "first"), NOW)
        .unwrap()
        .job_id;
    store
        .claim_next(&AtomicBool::new(false), Duration::ZERO)
        .unwrap();
    store
        .disk
        .faults
        .fail(Fault::Remove, &result_file_name(&id));
    let canceller = Arc::clone(&store);
    store.disk.faults.pause(Point::Written, move || {
        canceller.cancel("alice", &id, NOW + 1).unwrap();
    });
    store
        .finish_done(&id, PICTURE, String::new(), NOW + 1)
        .unwrap();
    assert_eq!(
        store.status("alice", &id).unwrap().phase,
        JobPhase::Cancelled
    );
    assert_eq!((on_disk(&dir), store.stored_bytes()), (8, 8));
    store.disk.faults.clear();
    assert_eq!(store.retry_cleanup(), 1);
    assert_eq!((on_disk(&dir), store.stored_bytes()), (0, 0));
}

/// A submission that cannot be published and cannot take its map back keeps
/// the map counted, also after a restart that finds no state file. Fails when the rollback
/// ignores the removal error.
#[test]
fn a_rolled_back_submission_keeps_its_stuck_map_counted() {
    let dir = TempDir::new("cleanup-rollback");
    let limits = ten_bytes_in_total();
    let store = JobStore::open(dir.path(), limits, NOW).unwrap();
    let id = derive_job_id("alice", &[1; 16]);
    let map = asset_file_name(&id);
    store.disk.faults.fail(Fault::Write, &state_file_name(&id));
    store.disk.faults.fail(Fault::Remove, &map);
    let failed = store.submit_with_asset("alice", &submit(1, "lit"), Some(&source(&dir, 6)), NOW);
    assert!(matches!(failed, Err(JobError::Io(_))), "{failed:?}");
    assert_eq!((on_disk(&dir), store.stored_bytes()), (6, 6));
    assert!(matches!(
        store.submit("alice", &submit(1, "again"), NOW + 1),
        Err(JobError::Io(_))
    ));
    drop(store);

    let again = reopen_stuck(&dir, limits, &map);
    assert_eq!((on_disk(&dir), again.stored_bytes()), (6, 6));
    again.disk.faults.clear();
    assert_eq!(again.retry_cleanup(), 1);
    assert_eq!((on_disk(&dir), again.stored_bytes()), (0, 0));
    again
        .submit("alice", &submit(1, "again"), NOW + 11)
        .unwrap();
}
