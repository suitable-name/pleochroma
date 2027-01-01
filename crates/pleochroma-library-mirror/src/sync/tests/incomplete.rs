//! A remote record that leaves damaged rows out must never be written into the local library.

use crate::{
    Failure, LibraryTransport,
    options::{MirrorCounts, MirrorOptions, MirrorOutcome},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_net::library::{LibraryRequest, LibraryResponse};
use std::sync::atomic::AtomicBool;

const URL: &str = "https://example.test/1";

/// Answers `FetchDesign` as a worker does whose stored design has a damaged attachment row.
struct DamagedRows(FakeTransport);

impl LibraryTransport for DamagedRows {
    type Error = String;

    fn failure(_error: &String) -> Failure {
        Failure::Request
    }

    fn request(&self, req: &LibraryRequest) -> Result<LibraryResponse, String> {
        match self.0.request(req).map_err(|e| e.to_string())? {
            LibraryResponse::Design(record) => Ok(LibraryResponse::IncompleteDesign {
                record,
                left_out: vec!["design 1, attachment 9".to_string()],
            }),
            other => Ok(other),
        }
    }
}

fn one_design() -> FakeTransport {
    FakeTransport::new(
        vec![design_summary(1, "First", URL, "v1")],
        vec![design_record(1, "First", URL, "v1")],
    )
}

fn sync<T: LibraryTransport>(transport: &T) -> (MirrorCounts, bool) {
    let (db, path) = temp_db();
    let outcome = run_mirror_sync(
        &db,
        transport,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = outcome else {
        panic!("expected Completed, got {outcome:?}");
    };
    let saved = db
        .lock()
        .unwrap()
        .diagram_entry_id_for_url(URL)
        .unwrap()
        .is_some();
    drop(db);
    std::fs::remove_file(&path).ok();
    (counts, saved)
}

/// an `IncompleteDesign` reply fails the design and writes nothing; the
/// same record sent complete is saved. Fails when the mirror saves the partial record.
#[test]
fn an_incomplete_record_is_never_written() {
    let (counts, saved) = sync(&one_design());
    assert_eq!((counts.new_count, counts.failed, saved), (1, 0, true));
    let (counts, saved) = sync(&DamagedRows(one_design()));
    assert_eq!((counts.new_count, counts.failed, saved), (0, 1, false));
}
