//! Recovery checks a finished picture against its record before it reports the job.

use super::{
    disk::{Disk, faults::Fault},
    recovery::QUARANTINE_DIR,
    state_file::{result_file_name, state_file_name},
    types::SET_ASIDE_NOTE,
    *,
};
use crate::test_support::{TempDir, scene};
use pleochroma_net::messages::WireColorSpace;

const NOW: i64 = 1_791_302_580;
const PICTURE: &[u8] = b"picture!";
const NEIGHBOUR: &[u8] = b"next";

/// Two finished jobs; the store is closed again.
fn two_done(dir: &TempDir) -> [JobId; 2] {
    let store = JobStore::open(dir.path(), Limits::default(), NOW).unwrap();
    [(1_u8, PICTURE), (2, NEIGHBOUR)].map(|(token, picture)| {
        let request = JobSubmit {
            client_token: [token; 16],
            label: format!("Job {token}"),
            scene: scene(16, 16),
            samples: 8,
            color_space: WireColorSpace::Srgb,
        };
        let id = store.submit("alice", &request, NOW).unwrap().job_id;
        store
            .claim_next(&AtomicBool::new(false), Duration::ZERO)
            .unwrap();
        store
            .finish_done(&id, picture, String::new(), NOW + 1)
            .unwrap();
        id
    })
}

/// A picture that is shorter, longer or has no recorded length is never
/// reported as done; its bytes are kept aside and not counted, and the next start says the
/// same. Fails when recovery only asks whether the file exists.
#[test]
fn a_picture_that_does_not_match_its_record_is_set_aside() {
    for (name, bytes, recorded) in [
        ("sizes-short", &PICTURE[..3], true),
        ("sizes-long", &b"picture! and more"[..], true),
        ("sizes-unmeasured", PICTURE, false),
    ] {
        let dir = TempDir::new(name);
        let [bad, good] = two_done(&dir);
        fs::write(dir.join(result_file_name(&bad)), bytes).unwrap();
        if !recorded {
            let path = dir.join(state_file_name(&bad));
            let mut state: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
            assert!(
                state
                    .as_object_mut()
                    .unwrap()
                    .remove("result_len")
                    .is_some()
            );
            fs::write(&path, state.to_string()).unwrap();
        }
        for start in [NOW + 10, NOW + 20] {
            let store = JobStore::open(dir.path(), Limits::default(), start).unwrap();
            let info = store.status("alice", &bad).unwrap();
            assert_eq!(
                (info.phase, info.note.as_str(), info.result_len),
                (JobPhase::Failed, SET_ASIDE_NOTE, None),
                "{name}"
            );
            assert!(matches!(
                store.result("alice", &bad),
                Err(JobError::State(_))
            ));
            let aside = dir.join(QUARANTINE_DIR).join(result_file_name(&bad));
            assert_eq!(fs::read(aside).unwrap(), bytes, "{name}");
            assert!(!dir.join(result_file_name(&bad)).exists());
            assert_eq!(store.stored_bytes(), NEIGHBOUR.len() as u64, "{name}");
            assert_eq!(store.result("alice", &good).unwrap().1, NEIGHBOUR);
        }
    }
}

/// A picture whose size cannot be read stops the start without touching
/// anything, and the next start finds it done. Fails when the error counts as a missing or
/// wrong picture.
#[test]
fn a_size_that_cannot_be_read_changes_nothing() {
    let dir = TempDir::new("sizes-unreadable");
    let [first, _] = two_done(&dir);
    let picture = dir.join(result_file_name(&first));
    let state = dir.join(state_file_name(&first));
    let before = fs::read(&state).unwrap();

    let disk = Disk::new(dir.path());
    disk.faults.fail(Fault::Metadata, &result_file_name(&first));
    let Err(error) = JobStore::open_on(disk, Limits::default(), NOW + 10) else {
        panic!("the size of a picture could not be read");
    };
    assert!(
        error.to_string().contains(&result_file_name(&first)),
        "{error}"
    );
    assert_eq!(fs::read(&picture).unwrap(), PICTURE);
    assert_eq!(fs::read(&state).unwrap(), before);
    assert!(!dir.join(QUARANTINE_DIR).exists());

    let store = JobStore::open(dir.path(), Limits::default(), NOW + 20).unwrap();
    assert_eq!(store.result("alice", &first).unwrap().1, PICTURE);
    assert_eq!(
        store.stored_bytes(),
        (PICTURE.len() + NEIGHBOUR.len()) as u64
    );
}

/// A missing picture fails the job; there is nothing to set aside.
#[test]
fn a_missing_picture_fails_the_job() {
    let dir = TempDir::new("sizes-absent");
    let [first, _] = two_done(&dir);
    fs::remove_file(dir.join(result_file_name(&first))).unwrap();
    let store = JobStore::open(dir.path(), Limits::default(), NOW + 10).unwrap();
    assert_eq!(
        store.status("alice", &first).unwrap().phase,
        JobPhase::Failed
    );
    assert_eq!(store.stored_bytes(), NEIGHBOUR.len() as u64);
    assert!(!dir.join(QUARANTINE_DIR).exists());
}
