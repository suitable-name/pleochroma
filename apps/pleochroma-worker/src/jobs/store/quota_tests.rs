//! Quotas per owner, the map a job owns and the stop of the executor:
//! the decisions of `quota`, the byte budget when a result lands, and the lost
//! wake-up between a stop request and a waiting claim.

use super::*;
use crate::{
    blocks::thread_start::spawn_named,
    test_support::{TempDir, scene},
};
use pleochroma_net::messages::WireColorSpace;

const NOW: i64 = 1_791_302_580;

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

/// Claims the next job and ends it as failed, returning its id.
fn run_next(store: &JobStore, now: i64) -> JobId {
    let stop = AtomicBool::new(false);
    let claim = store
        .claim_next(&stop, Duration::from_millis(10))
        .expect("a job is waiting");
    store.finish_failed(&claim.id, "done for the test", now);
    claim.id
}

#[test]
fn cancelling_and_resubmitting_never_fills_the_store_for_other_owners() {
    let limits = Limits {
        max_active_per_owner: 2,
        max_jobs_per_owner: 4,
        max_jobs: 6,
        ..Limits::default()
    };
    let (store, _dir) = open("quota-no-lockout", limits);
    for token in 0..40_u8 {
        let info = store
            .submit("mallory", &submit(token), NOW + i64::from(token))
            .expect("a cancelled job makes room for the next one");
        store.cancel("mallory", &info.job_id, NOW).unwrap();
    }
    assert!(
        store.list("mallory").len() <= 4,
        "the owner's own cap holds"
    );
    store
        .submit("alice", &submit(1), NOW)
        .expect("another owner still has room");
}

#[test]
fn a_submission_makes_room_with_the_owners_own_oldest_finished_job() {
    let limits = Limits {
        max_jobs_per_owner: 2,
        ..Limits::default()
    };
    let (store, _dir) = open("quota-evict-own", limits);
    let first = store.submit("alice", &submit(1), NOW).unwrap();
    let second = store.submit("alice", &submit(2), NOW + 1).unwrap();
    store.cancel("alice", &first.job_id, NOW + 2).unwrap();
    store.cancel("alice", &second.job_id, NOW + 3).unwrap();
    let third = store.submit("alice", &submit(3), NOW + 4).unwrap();
    assert_eq!(
        store.status("alice", &first.job_id),
        Err(JobError::Unknown),
        "the oldest finished job went"
    );
    assert!(store.status("alice", &second.job_id).is_ok());
    assert!(store.status("alice", &third.job_id).is_ok());
}

#[test]
fn a_submission_never_removes_another_owners_job() {
    let limits = Limits {
        max_jobs_per_owner: 1,
        max_jobs: 2,
        ..Limits::default()
    };
    let (store, _dir) = open("quota-keep-others", limits);
    let bobs = store.submit("bob", &submit(1), NOW).unwrap();
    store.cancel("bob", &bobs.job_id, NOW + 1).unwrap();
    let alices = store.submit("alice", &submit(2), NOW + 2).unwrap();
    // Alice is at her own cap with an unfinished job, and the store is full: she is refused;
    // Bob's finished job is not hers to give up.
    assert!(matches!(
        store.submit("alice", &submit(3), NOW + 3),
        Err(JobError::Limit(_))
    ));
    assert!(store.status("bob", &bobs.job_id).is_ok());
    assert!(store.status("alice", &alices.job_id).is_ok());
}

#[test]
fn the_executor_serves_the_owners_in_turn() {
    let (store, _dir) = open("quota-round-robin", Limits::default());
    let a1 = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let a2 = store.submit("alice", &submit(2), NOW + 1).unwrap().job_id;
    let a3 = store.submit("alice", &submit(3), NOW + 2).unwrap().job_id;
    let b1 = store.submit("bob", &submit(4), NOW + 3).unwrap().job_id;
    let order = [
        run_next(&store, NOW + 10),
        run_next(&store, NOW + 11),
        run_next(&store, NOW + 12),
        run_next(&store, NOW + 13),
    ];
    assert_eq!(
        order,
        [a1, b1, a2, a3],
        "Bob's one job does not wait behind all of Alice's"
    );
}

#[test]
fn the_turn_table_forgets_owners_that_hold_no_job() {
    let (store, _dir) = open("quota-served-bounded", Limits::default());
    let gone = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    run_next(&store, NOW + 1);
    store.delete("alice", &gone).unwrap();
    store.submit("bob", &submit(2), NOW + 2).unwrap();
    run_next(&store, NOW + 3);
    let owners: Vec<String> = store.lock().served.keys().cloned().collect();
    assert_eq!(owners, ["bob"], "Alice holds nothing, so she is forgotten");
}

#[test]
fn a_result_over_the_owners_byte_budget_fails_the_job_and_writes_nothing() {
    let limits = Limits {
        max_stored_bytes_per_owner: 10,
        ..Limits::default()
    };
    let (store, dir) = open("quota-result-owner", limits);
    let info = store.submit("alice", &submit(1), NOW).unwrap();
    let stop = AtomicBool::new(false);
    let claim = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
    let error = store
        .finish_done(&claim.id, &[0_u8; 11], String::new(), NOW + 1)
        .expect_err("11 bytes do not fit a budget of 10");
    assert!(matches!(error, JobError::Limit(_)), "{error:?}");
    assert!(!dir.join(result_file_name(&info.job_id)).exists());
    // The executor then fails the job with the sentence of the error.
    store.finish_failed(&claim.id, &error.to_string(), NOW + 2);
    let failed = store.status("alice", &info.job_id).unwrap();
    assert_eq!(failed.phase, JobPhase::Failed);
    assert!(failed.note.contains("storage is full"), "{}", failed.note);
}

#[test]
fn a_result_over_the_stores_byte_budget_fails_even_for_a_small_owner() {
    let limits = Limits {
        max_stored_bytes: 10,
        ..Limits::default()
    };
    let (store, _dir) = open("quota-result-total", limits);
    let first = store.submit("bob", &submit(1), NOW).unwrap();
    let stop = AtomicBool::new(false);
    let claim = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
    store
        .finish_done(&claim.id, &[0_u8; 8], String::new(), NOW + 1)
        .unwrap();
    assert_eq!(
        store.status("bob", &first.job_id).unwrap().phase,
        JobPhase::Done
    );
    store.submit("alice", &submit(2), NOW + 2).unwrap();
    let claim = store.claim_next(&stop, Duration::from_millis(10)).unwrap();
    assert!(matches!(
        store.finish_done(&claim.id, &[0_u8; 5], String::new(), NOW + 3),
        Err(JobError::Limit(_))
    ));
}

#[test]
fn a_job_keeps_its_hdr_map_when_the_cache_file_is_gone() {
    let (store, dir) = open("quota-map-owned", Limits::default());
    let cache = TempDir::new("quota-map-owned-cache");
    let source = cache.join("map.hdr");
    fs::write(&source, vec![9_u8; 64]).unwrap();
    let info = store
        .submit_with_asset("alice", &submit(1), Some(&source), NOW)
        .unwrap();
    // The cache evicts its copy while the job waits.
    fs::remove_file(&source).unwrap();
    assert_eq!(store.load_asset(&info.job_id), Some(vec![9_u8; 64]));

    // The map ends with the job: cancelling frees it.
    store.cancel("alice", &info.job_id, NOW + 1).unwrap();
    assert_eq!(store.load_asset(&info.job_id), None);
    assert!(!dir.join(asset_file_name(&info.job_id)).exists());
}

#[test]
fn a_finished_job_releases_its_hdr_map() {
    let (store, dir) = open("quota-map-released", Limits::default());
    let cache = TempDir::new("quota-map-released-cache");
    let source = cache.join("map.hdr");
    fs::write(&source, vec![1_u8; 32]).unwrap();
    let info = store
        .submit_with_asset("alice", &submit(1), Some(&source), NOW)
        .unwrap();
    assert!(dir.join(asset_file_name(&info.job_id)).is_file());
    run_next(&store, NOW + 1);
    assert!(!dir.join(asset_file_name(&info.job_id)).exists());
    assert!(source.is_file(), "the cache's own file is not touched");
}

#[test]
fn the_map_a_job_keeps_counts_against_the_byte_budget_of_the_store() {
    let limits = Limits {
        max_stored_bytes_per_owner: 150,
        ..Limits::default()
    };
    let (store, _dir) = open("quota-map-budget", limits);
    let cache = TempDir::new("quota-map-budget-cache");
    let source = cache.join("map.hdr");
    fs::write(&source, vec![2_u8; 100]).unwrap();
    store
        .submit_with_asset("alice", &submit(1), Some(&source), NOW)
        .unwrap();
    assert!(
        matches!(
            store.submit_with_asset("alice", &submit(2), Some(&source), NOW),
            Err(JobError::Limit(_))
        ),
        "two 100-byte maps do not fit a budget of 150"
    );
    store
        .submit_with_asset("bob", &submit(3), Some(&source), NOW)
        .expect("the budget is per owner");
}

#[test]
fn a_stop_requested_before_the_wait_is_seen_by_the_claim() {
    let (store, _dir) = open("quota-stop-flag", Limits::default());
    store.lock().stopped = true;
    // The caller's own flag is still down: the stop lives in the store.
    let own_flag = AtomicBool::new(false);
    assert!(matches!(store.lock().poll(&own_flag, &|| true), Poll::Stop));
    assert!(
        store
            .claim_next(&own_flag, Duration::from_secs(3600))
            .is_none()
    );
}

#[test]
fn a_stop_request_wakes_a_waiting_claim() {
    let (store, _dir) = open("quota-stop-wakes", Limits::default());
    let store = Arc::new(store);
    let waiting = Arc::clone(&store);
    let handle = spawn_named("quota-test-claim", move || {
        let flag = AtomicBool::new(false);
        waiting
            .claim_next(&flag, Duration::from_secs(600))
            .is_none()
    })
    .expect("the test thread starts");
    store.request_stop();
    assert!(handle.join().expect("the claim thread ends"));
}

// The hook is local to the thread making a real submission or finishing a real job.
// Each side of the interleaving has a deadline, including the competing operation.
struct Gate {
    reached: std::sync::mpsc::Sender<()>,
    resume: std::sync::mpsc::Receiver<()>,
}

impl Gate {
    fn pause(self) {
        self.reached.send(()).unwrap();
        self.resume.recv_timeout(DEADLINE).expect("release writer");
    }
}

thread_local! {
    static GATE: std::cell::Cell<Option<Gate>> = const { std::cell::Cell::new(None) };
    static VALIDATION_GATE: std::cell::Cell<Option<Gate>> = const { std::cell::Cell::new(None) };
    static TOKEN_WAITER: std::cell::Cell<Option<std::sync::mpsc::Sender<()>>> =
        const { std::cell::Cell::new(None) };
}

const DEADLINE: Duration = Duration::from_secs(10);

pub(super) fn after_reservation() {
    if let Some(gate) = GATE.take() {
        gate.pause();
    }
}

pub(super) fn before_validation() {
    if let Some(gate) = VALIDATION_GATE.take() {
        gate.pause();
    }
}

pub(super) fn waiting_for_token() {
    if let Some(waiting) = TOKEN_WAITER.take() {
        waiting.send(()).unwrap();
    }
}

fn during_reservation<T: Send + 'static, U: Send + 'static>(
    write: impl FnOnce() -> T + Send + 'static,
    compete: impl FnOnce() -> U + Send + 'static,
) -> (T, U) {
    use std::sync::mpsc::channel;

    let (reached, ready) = channel();
    let (release, resume) = channel();
    let (finished, result) = channel();
    let writer = spawn_named("quota-writer", move || {
        GATE.set(Some(Gate { reached, resume }));
        finished.send(write()).unwrap();
    })
    .unwrap();
    ready.recv_timeout(DEADLINE).expect("writer reserved");
    let (send, receive) = channel();
    let contender = spawn_named("quota-contender", move || {
        send.send(compete()).unwrap();
    })
    .unwrap();
    let other = receive
        .recv_timeout(DEADLINE)
        .expect("store remains usable");
    release.send(()).unwrap();
    let written = result.recv_timeout(DEADLINE).expect("writer completes");
    writer.join().unwrap();
    contender.join().unwrap();
    (written, other)
}

fn running(name: &str, limits: Limits) -> (Arc<JobStore>, TempDir, JobId) {
    let (store, dir) = open(name, limits);
    let id = store.submit("alice", &submit(1), NOW).unwrap().job_id;
    let claim = store
        .claim_next(&AtomicBool::new(false), Duration::ZERO)
        .unwrap();
    assert_eq!(claim.id, id);
    (Arc::new(store), dir, id)
}

/// Independent of the store's records, reservations and quota arithmetic. The cache source
/// in these tests has no extension, so every retained picture and job map counts exactly once.
fn retained_bytes(dir: &TempDir) -> u64 {
    fs::read_dir(dir.path())
        .unwrap()
        .map(Result::unwrap)
        .filter(|file| {
            file.path()
                .extension()
                .is_some_and(|ext| ext == "hdr" || ext == "png")
        })
        .map(|file| file.metadata().unwrap().len())
        .sum()
}

fn race_map(
    name: &str,
    limits: Limits,
    owner: &'static str,
    bytes: &[u8],
) -> (Arc<JobStore>, TempDir, Result<JobInfo, JobError>) {
    let (store, dir, id) = running(name, limits);
    let source = dir.join("source");
    fs::write(&source, bytes).unwrap();
    let executor = Arc::clone(&store);
    let submitter = Arc::clone(&store);
    let (picture, map) = during_reservation(
        move || executor.finish_done(&id, b"12345678", String::new(), NOW + 1),
        move || {
            let running = submitter.status("alice", &id).unwrap();
            assert_eq!(
                (running.phase, running.result_len),
                (JobPhase::Running, None)
            );
            submitter.submit_with_asset(owner, &submit(2), Some(&source), NOW + 1)
        },
    );
    picture.expect("the first writer already had room for all eight bytes");
    assert_eq!(store.result("alice", &id).unwrap().1, b"12345678");
    (store, dir, map)
}

fn assert_map_refused(name: &str, owner: &'static str, limits: Limits) {
    let (store, dir, map) = race_map(name, limits, owner, b"abcde");
    let retained = retained_bytes(&dir);
    assert!(
        retained <= 10,
        "retained {retained} bytes with a 10-byte budget"
    );
    assert_eq!(retained, 8);
    assert!(matches!(map, Err(JobError::Limit(ref note)) if note.contains("storage is full")));
    let refused = derive_job_id(owner, &submit(2).client_token);
    assert_eq!(store.status(owner, &refused), Err(JobError::Unknown));
    assert!(!dir.join(job_file_name(&refused)).exists());
    assert!(!dir.join(state_file::state_file_name(&refused)).exists());
    assert_eq!(store.list_all().len(), 1);
    assert_eq!(store.stored_bytes(), retained);
}

#[test]
fn pending_result_blocks_a_map_over_the_same_owners_byte_limit() {
    let limits = Limits {
        max_stored_bytes_per_owner: 10,
        ..Limits::default()
    };
    assert_map_refused("pending-owner", "alice", limits);
}

#[test]
fn pending_result_blocks_another_owners_map_over_the_global_byte_limit() {
    let limits = Limits {
        max_stored_bytes: 10,
        ..Limits::default()
    };
    assert_map_refused("pending-total", "bob", limits);
}

#[test]
fn pending_result_leaves_the_last_two_bytes_for_another_owner() {
    let limits = Limits {
        max_stored_bytes_per_owner: 8,
        max_stored_bytes: 10,
        ..Limits::default()
    };
    let (store, dir, map) = race_map("pending-exact", limits, "bob", b"ab");
    assert_eq!(store.load_asset(&map.unwrap().job_id).unwrap(), b"ab");
    assert_eq!(retained_bytes(&dir), 10);
    assert_eq!(store.stored_bytes(), 10);
}

#[test]
fn failed_picture_write_returns_the_full_reservation() {
    let limits = Limits {
        max_stored_bytes_per_owner: 10,
        max_stored_bytes: 10,
        ..Limits::default()
    };
    let (store, dir, id) = running("pending-write-error", limits);
    let path = dir.join(result_file_name(&id));
    fs::create_dir(&path).unwrap();
    let failed = store.finish_done(&id, b"12345678", String::new(), NOW + 1);
    assert!(matches!(failed, Err(JobError::Io(_))));
    fs::remove_dir(&path).unwrap();
    assert_eq!(retained_bytes(&dir), 0);
    assert_eq!(store.status("alice", &id).unwrap().phase, JobPhase::Running);
    let source = dir.join("source");
    fs::write(&source, [9; 10]).unwrap();
    store
        .submit_with_asset("alice", &submit(2), Some(&source), NOW + 2)
        .unwrap();
    assert_eq!(retained_bytes(&dir), 10);
}

#[test]
fn cancellation_during_publication_discards_the_png_and_returns_the_credit() {
    let limits = Limits {
        max_stored_bytes_per_owner: 10,
        max_stored_bytes: 10,
        ..Limits::default()
    };
    let (store, dir, id) = running("pending-cancel", limits);
    let executor = Arc::clone(&store);
    let admin = Arc::clone(&store);
    let (picture, cancel) = during_reservation(
        move || executor.finish_done(&id, b"12345678", String::new(), NOW + 1),
        move || {
            let path = admin.dir().join(result_file_name(&id));
            assert_eq!(fs::read(path).unwrap(), b"12345678");
            assert!(matches!(
                admin.result("alice", &id),
                Err(JobError::State(_))
            ));
            admin.cancel_by("alice", &id, CancelledBy::Administrator, NOW + 1)
        },
    );
    cancel.unwrap();
    picture.unwrap();
    let info = store.status("alice", &id).unwrap();
    assert_eq!((info.phase, info.result_len), (JobPhase::Cancelled, None));
    assert_eq!(info.note, ADMIN_CANCELLED_NOTE);
    assert!(!dir.join(result_file_name(&id)).exists());
    assert_eq!(retained_bytes(&dir), 0);
    let source = dir.join("source");
    fs::write(&source, [1; 10]).unwrap();
    store
        .submit_with_asset("alice", &submit(2), Some(&source), NOW + 2)
        .unwrap();
    assert_eq!(retained_bytes(&dir), 10);
}

#[test]
fn a_second_publication_cannot_overwrite_or_refund_the_first() {
    let limits = Limits {
        max_stored_bytes: 10,
        ..Limits::default()
    };
    let (store, dir, id) = running("pending-duplicate", limits);
    let source = dir.join("source");
    fs::write(&source, b"abcde").unwrap();
    let executor = Arc::clone(&store);
    let duplicate = Arc::clone(&store);
    let (picture, map) = during_reservation(
        move || executor.finish_done(&id, b"12345678", String::new(), NOW + 1),
        move || {
            let error = duplicate
                .finish_done(&id, b"x", String::new(), NOW + 1)
                .unwrap_err();
            assert!(matches!(error, JobError::State(_)));
            duplicate.finish_failed(&id, &error.to_string(), NOW + 1);
            duplicate.submit_with_asset("bob", &submit(2), Some(&source), NOW + 1)
        },
    );
    picture.unwrap();
    assert!(matches!(map, Err(JobError::Limit(_))));
    assert!(matches!(
        store.finish_done(&id, b"x", String::new(), NOW + 2),
        Err(JobError::State(_))
    ));
    assert_eq!(store.result("alice", &id).unwrap().1, b"12345678");
    assert_eq!(retained_bytes(&dir), 8);
}

#[test]
fn a_pending_map_also_reserves_space_against_a_result() {
    let limits = Limits {
        max_stored_bytes: 10,
        ..Limits::default()
    };
    let (store, dir, id) = running("pending-map", limits);
    let source = dir.join("source");
    fs::write(&source, b"abcde").unwrap();
    let executor = Arc::clone(&store);
    let submitter = Arc::clone(&store);
    let (map, picture) = during_reservation(
        move || submitter.submit_with_asset("bob", &submit(2), Some(&source), NOW + 1),
        move || executor.finish_done(&id, b"12345678", String::new(), NOW + 1),
    );
    assert!(matches!(picture, Err(JobError::Limit(_))));
    assert_eq!(store.load_asset(&map.unwrap().job_id).unwrap(), b"abcde");
    assert_eq!(retained_bytes(&dir), 5);
    store
        .finish_done(&id, b"12345", String::new(), NOW + 2)
        .unwrap();
    assert_eq!(retained_bytes(&dir), 10);
}

#[test]
fn a_larger_retained_map_must_fit_before_its_job_is_published() {
    let limits = Limits {
        max_stored_bytes: 10,
        ..Limits::default()
    };
    let (store, dir) = open("pending-resize", limits);
    let store = Arc::new(store);
    let source = dir.join("source");
    fs::write(&source, b"abcde").unwrap();
    let submitter = Arc::clone(&store);
    let input = source.clone();
    let replacement = source.clone();
    let (map, ()) = during_reservation(
        move || submitter.submit_with_asset("alice", &submit(1), Some(&input), NOW),
        move || fs::write(replacement, [1; 11]).unwrap(),
    );
    assert!(matches!(map, Err(JobError::Limit(_))));
    assert_eq!(store.list_all(), [] as [(String, JobInfo); 0]);
    assert_eq!(retained_bytes(&dir), 0);
    let id = derive_job_id("alice", &submit(1).client_token);
    assert!(!dir.join(job_file_name(&id)).exists());
    assert!(!dir.join(state_file::state_file_name(&id)).exists());
    fs::write(&source, [1; 10]).unwrap();
    store
        .submit_with_asset("alice", &submit(1), Some(&source), NOW + 1)
        .unwrap();
    assert_eq!(retained_bytes(&dir), 10);
}

#[test]
fn failed_submission_preserves_the_eviction_candidate_and_releases_the_token() {
    let limits = Limits {
        max_jobs: 1,
        max_stored_bytes_per_owner: 10,
        ..Limits::default()
    };
    let (store, dir, first) = running("pending-submission-error", limits);
    store
        .finish_done(&first, b"12345678", String::new(), NOW + 1)
        .unwrap();
    let source = dir.join("source");
    fs::write(&source, [2; 10]).unwrap();
    let id = derive_job_id("alice", &submit(2).client_token);
    let blocked = dir.join(state_file::state_file_name(&id));
    fs::create_dir(&blocked).unwrap();
    let failed = store.submit_with_asset("alice", &submit(2), Some(&source), NOW + 2);
    assert!(matches!(failed, Err(JobError::Io(_))));
    assert_eq!(store.result("alice", &first).unwrap().1, b"12345678");
    assert!(!dir.join(job_file_name(&id)).exists());
    assert_eq!(retained_bytes(&dir), 8);
    fs::remove_dir(&blocked).unwrap();
    store
        .submit_with_asset("alice", &submit(2), Some(&source), NOW + 3)
        .unwrap();
    assert_eq!(store.status("alice", &first), Err(JobError::Unknown));
    assert_eq!(retained_bytes(&dir), 10);
}

#[test]
fn a_planned_eviction_cannot_delete_a_reuse_of_the_same_token() {
    let limits = Limits {
        max_stored_bytes: 10,
        ..Limits::default()
    };
    let (store, dir, first) = running("pending-reuse", limits);
    store
        .finish_done(&first, b"12345678", String::new(), NOW + 1)
        .unwrap();
    let source = dir.join("source");
    fs::write(&source, b"abcde").unwrap();
    let submitter = Arc::clone(&store);
    let owner = Arc::clone(&store);
    let (map, reused) = during_reservation(
        move || submitter.submit_with_asset("alice", &submit(2), Some(&source), NOW + 2),
        move || {
            owner.delete("alice", &first).unwrap();
            owner.submit("alice", &submit(1), NOW + 3).unwrap()
        },
    );
    map.unwrap();
    assert_eq!(store.status("alice", &first).unwrap(), reused);
    assert!(store.load_job(&first).is_ok());
    assert_eq!(retained_bytes(&dir), 5);
}

fn retry_during_submission(name: &str, validating: bool) {
    use crate::jobs::{JobChange, JobService, tests as wire};
    use pleochroma_net::scene::SceneEnvironment;
    use std::sync::mpsc::channel;

    let limits = Limits {
        max_jobs: 1,
        ..Limits::default()
    };
    let (store, _dir) = open(name, limits);
    let service = Arc::new(JobService::new(store, None));
    let (notifier, events) = channel();
    service.set_observer(move |_, _, change| notifier.send(change).unwrap());

    let (reached, ready) = channel();
    let (release, resume) = channel();
    let (send, first) = channel();
    let writer = Arc::clone(&service);
    let original = spawn_named("first-submit", move || {
        let gate = Some(Gate { reached, resume });
        if validating {
            VALIDATION_GATE.set(gate);
        } else {
            GATE.set(gate);
        }
        let request = wire::submit(1, SceneEnvironment::Studio);
        send.send(wire::respond(&writer, "alice", request)).unwrap();
    })
    .unwrap();
    ready
        .recv_timeout(DEADLINE)
        .expect("the first submission paused");

    let (waiting, started) = channel();
    let (send, second) = channel();
    let retrying = Arc::clone(&service);
    let retry = spawn_named("retry-submit", move || {
        TOKEN_WAITER.set(Some(waiting));
        // A retry can no longer supply its old asset. The existing job must answer before
        // validation, the last-slot check or any lookup in the cache.
        let environment = if validating {
            wire::float_map(64.5).1
        } else {
            SceneEnvironment::Studio
        };
        let request = wire::submit(1, environment);
        send.send(wire::respond(&retrying, "alice", request))
            .unwrap();
    })
    .unwrap();
    started
        .recv_timeout(DEADLINE)
        .expect("same token waits for its writer");
    release.send(()).unwrap();
    let accepted = wire::accepted(first.recv_timeout(DEADLINE).unwrap());
    let repeated = wire::accepted(second.recv_timeout(DEADLINE).unwrap());
    original.join().unwrap();
    retry.join().unwrap();
    assert_eq!(accepted, repeated);
    assert_eq!(service.store().list("alice"), [accepted]);
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        [JobChange::Submitted]
    );
}

#[test]
fn retry_of_the_last_job_slot_waits_for_the_original_submission() {
    retry_during_submission("pending-last-slot", false);
}

#[test]
fn retry_during_validation_finds_the_original_job_before_checking_assets() {
    retry_during_submission("pending-validation", true);
}
