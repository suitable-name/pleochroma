//! A held library session that is one reply behind: the mirror must not save the record of
//! another design under the row it asked for.

use crate::{
    Failure, LibraryTransport,
    options::{MirrorOptions, MirrorOutcome},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_net::library::{LibraryRequest, LibraryResponse};
use std::sync::atomic::AtomicBool;

/// Answers every `FetchDesign` with the record of design 2, whatever was asked, as a session
/// does that reads the reply to the request before it.
struct OneReplyBehind(FakeTransport);

impl LibraryTransport for OneReplyBehind {
    type Error = String;

    fn failure(_error: &String) -> Failure {
        Failure::Request
    }

    fn request(&self, req: &LibraryRequest) -> Result<LibraryResponse, String> {
        let req = match req {
            LibraryRequest::FetchDesign { .. } => LibraryRequest::FetchDesign { entry_id: 2 },
            other => other.clone(),
        };
        self.0.request(&req).map_err(|e| e.to_string())
    }
}

/// a `Design` reply whose id is not the requested one is a failed design, not a save.
#[test]
fn a_design_record_of_another_id_is_not_saved_under_the_requested_row() {
    let (db, path) = temp_db();
    let url_one = "https://example.test/1";
    let transport = OneReplyBehind(FakeTransport::new(
        vec![design_summary(1, "First", url_one, "v1")],
        vec![
            design_record(1, "First", url_one, "v1"),
            design_record(2, "Second", "https://example.test/2", "v1"),
        ],
    ));
    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = outcome else {
        panic!("expected Completed, got {outcome:?}");
    };
    assert_eq!((counts.new_count, counts.failed), (0, 1));
    let guard = db.lock().unwrap();
    assert_eq!(guard.diagram_entry_id_for_url(url_one).unwrap(), None);
    assert_eq!(
        guard
            .diagram_entry_id_for_url("https://example.test/2")
            .unwrap(),
        None
    );
    drop(guard);
    std::fs::remove_file(&path).ok();
}
