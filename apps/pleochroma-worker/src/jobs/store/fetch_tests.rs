//! A fetch gives the label and the bytes of one submission, whatever happens to its token
//! while the bytes are read.

use super::{disk::faults::Point, *};
use crate::test_support::{TempDir, scene};
use pleochroma_net::messages::WireColorSpace;

const NOW: i64 = 1_791_302_580;

/// Submits, renders and finishes a job of alice with `token`.
fn finished(store: &JobStore, token: u8, label: &str, picture: &[u8]) -> JobId {
    let request = JobSubmit {
        client_token: [token; 16],
        label: label.to_owned(),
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
}

/// A token deleted and used again between the choice of a result and its
/// read does not mix the two. The other token is the control. Fails when the picture is
/// opened by name after the record was read: the first label would carry the second bytes,
/// which have the same length.
#[test]
fn a_fetch_keeps_to_its_submission_while_the_token_is_used_again() {
    for reused in [1_u8, 2] {
        let dir = TempDir::new("fetch-reuse");
        let store = Arc::new(JobStore::open(dir.path(), Limits::default(), NOW).unwrap());
        let first = finished(&store, 1, "old", b"AAAA");
        let other = Arc::clone(&store);
        store.disk.faults.pause(Point::Read, move || {
            if reused == 1 {
                other.delete("alice", &first).unwrap();
            }
            let new = finished(&other, reused, "new", b"BBBB");
            assert_eq!(new == first, reused == 1);
        });

        let (info, bytes) = store.result("alice", &first).unwrap();
        assert_eq!(
            (info.label.as_str(), bytes.as_slice()),
            ("old", &b"AAAA"[..])
        );
        // With another token the second job took the token 2; the first one is untouched.
        let second = derive_job_id("alice", &[reused; 16]);
        let (info, bytes) = store.result("alice", &second).unwrap();
        assert_eq!(
            (info.label.as_str(), bytes.as_slice()),
            ("new", &b"BBBB"[..])
        );
    }
}
