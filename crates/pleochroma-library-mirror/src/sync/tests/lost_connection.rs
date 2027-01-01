//! A sync whose connection goes away, and a cancel that ends a request.

use crate::{
    Failure, LibraryTransport,
    options::{MirrorCounts, MirrorOptions, MirrorOutcome, MirrorProgress},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_net::library::{AttachedFileMeta, LibraryRequest, LibraryResponse};
use pleochroma_vault::db::sqlite::Database;
use std::{
    cell::RefCell,
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

/// The error of a scripted request: only what it says about the next ones.
struct Lost(Failure);

impl fmt::Display for Lost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the computer does not answer")
    }
}

/// A computer whose requests fail by id: `0` is the listing, a design id its record and an
/// attachment id its file.
struct Broken {
    fake: FakeTransport,
    fails: Vec<(i64, Failure)>,
    /// Raised when the request for this id is made.
    cancel: Option<(i64, Arc<AtomicBool>)>,
    /// The designs whose records were asked for.
    asked: RefCell<Vec<i64>>,
}

impl LibraryTransport for Broken {
    type Error = Lost;

    fn request(&self, req: &LibraryRequest) -> Result<LibraryResponse, Lost> {
        let id = match req {
            LibraryRequest::FetchDesign { entry_id } => {
                self.asked.borrow_mut().push(*entry_id);
                *entry_id
            }
            LibraryRequest::FetchAttachment { attachment_id } => *attachment_id,
            _ => 0,
        };
        if let Some((at, flag)) = &self.cancel
            && *at == id
        {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some((_, failure)) = self.fails.iter().find(|(failing, _)| *failing == id) {
            return Err(Lost(*failure));
        }
        self.fake.request(req).map_err(|_| Lost(Failure::Request))
    }

    fn failure(error: &Lost) -> Failure {
        error.0
    }
}

fn url(id: i64) -> String {
    format!("https://example.test/{id}")
}

/// A computer that lists the designs `ids`; design 3 has an attachment when `attached`.
fn listing(ids: &[i64], fails: &[(i64, Failure)], attached: bool) -> Broken {
    let summaries = ids
        .iter()
        .map(|&id| design_summary(id, "Design", &url(id), "v1"))
        .collect();
    let records = ids
        .iter()
        .map(|&id| {
            let mut record = design_record(id, "Design", &url(id), "v1");
            if attached && id == 3 {
                record.attachments = vec![AttachedFileMeta {
                    id: 300,
                    name: "schedule.pdf".to_owned(),
                    url: String::new(),
                    size: 5,
                }];
            }
            record
        })
        .collect();
    Broken {
        fake: FakeTransport::new(summaries, records),
        fails: fails.to_vec(),
        cancel: None,
        asked: RefCell::new(Vec::new()),
    }
}

/// A computer that lists the designs 1 to 5.
fn five(fails: &[(i64, Failure)]) -> Broken {
    listing(&[1, 2, 3, 4, 5], fails, false)
}

fn run(
    db: &Arc<Mutex<Database>>,
    transport: &Broken,
    cancel: &AtomicBool,
) -> (MirrorOutcome, Vec<MirrorProgress>) {
    let mut reports = Vec::new();
    let outcome = run_mirror_sync(
        db,
        transport,
        "remote-library:w",
        MirrorOptions::default(),
        cancel,
        |progress| reports.push(progress),
    );
    (outcome, reports)
}

#[test]
fn a_sync_ends_when_no_connection_can_be_made() {
    let down = Failure::Unreachable;
    let records = five(&[(3, down), (4, down), (5, down)]);
    let attachment = listing(&[1, 2, 3, 4, 5], &[(300, down)], true);
    for transport in [records, attachment] {
        let (db, path) = temp_db();

        let (outcome, reports) = run(&db, &transport, &AtomicBool::new(false));

        let MirrorOutcome::Interrupted {
            counts,
            not_reached,
            reason,
        } = outcome
        else {
            panic!("expected Interrupted, got {outcome:?}");
        };
        assert_eq!(not_reached, 3);
        assert_eq!(
            (counts.total_found, counts.new_count, counts.failed),
            (5, 2, 0)
        );
        assert_eq!(counts.attachments_fetched, 0);
        assert_eq!(reason, "the computer does not answer");
        assert_eq!(*transport.asked.borrow(), [1, 2, 3]);
        assert_eq!(reports.len(), 2);
        let guard = db.lock().unwrap();
        for id in [1, 2] {
            assert!(guard.diagram_entry_id_for_url(&url(id)).unwrap().is_some());
        }
        assert_eq!(guard.diagram_entry_id_for_url(&url(3)).unwrap(), None);
        assert_eq!(guard.get_mirror_state(&url(3)).unwrap(), None);
        drop(guard);
        std::fs::remove_file(&path).ok();
    }
}

/// One row: the designs a first sync mirrored, the failures of the second, and what it ends
/// with: interrupted with so many designs not reached, then `failed` and `new`.
type Row<'a> = (&'a [i64], &'a [(i64, Failure)], Option<usize>, usize, usize);

#[test]
fn one_dropped_design_is_counted_and_two_in_a_row_end_the_sync() {
    let drop_ = Failure::Dropped;
    let request = Failure::Request;
    let rows: [Row<'_>; 6] = [
        (&[], &[(2, drop_)], None, 1, 4),
        (&[], &[(2, drop_), (3, drop_)], Some(3), 1, 1),
        (&[], &[(2, drop_), (4, drop_)], None, 2, 3),
        (&[], &[(2, drop_), (3, request), (4, drop_)], None, 3, 2),
        (&[1, 2, 3, 4], &[(5, drop_)], None, 1, 0),
        (&[2], &[(1, drop_), (3, drop_)], Some(3), 1, 0),
    ];
    for (row, (before, fails, stopped, failed, new)) in rows.into_iter().enumerate() {
        let (db, path) = temp_db();
        if !before.is_empty() {
            let first = listing(before, &[], false);
            let (outcome, _) = run(&db, &first, &AtomicBool::new(false));
            assert!(matches!(outcome, MirrorOutcome::Completed(_)), "{outcome:?}");
        }

        let (outcome, _) = run(&db, &five(fails), &AtomicBool::new(false));

        let (counts, not_reached): (MirrorCounts, Option<usize>) = match outcome {
            MirrorOutcome::Completed(counts) => (counts, None),
            MirrorOutcome::Interrupted {
                counts,
                not_reached,
                ..
            } => (counts, Some(not_reached)),
            other => panic!("row {}: {other:?}", row + 1),
        };
        assert_eq!(
            (not_reached, counts.failed, counts.new_count),
            (stopped, failed, new),
            "row {}",
            row + 1
        );
        std::fs::remove_file(&path).ok();
    }
}

#[test]
fn a_cancel_during_a_request_is_a_cancel() {
    let down = Failure::Unreachable;
    let (db, path) = temp_db();
    let flag = Arc::new(AtomicBool::new(false));
    let mut transport = five(&[(3, down)]);
    transport.cancel = Some((3, Arc::clone(&flag)));
    let (outcome, _) = run(&db, &transport, &flag);
    let MirrorOutcome::Cancelled(counts) = outcome else {
        panic!("expected Cancelled, got {outcome:?}");
    };
    assert_eq!(
        (counts.new_count, counts.failed, counts.total_found),
        (2, 0, 5)
    );

    let flag = Arc::new(AtomicBool::new(false));
    let mut transport = five(&[(0, down)]);
    transport.cancel = Some((0, Arc::clone(&flag)));
    let (outcome, _) = run(&db, &transport, &flag);
    assert!(
        matches!(outcome, MirrorOutcome::Cancelled(counts) if counts == MirrorCounts::default()),
        "{outcome:?}"
    );

    let (outcome, _) = run(&db, &five(&[(0, down)]), &AtomicBool::new(false));
    assert!(
        matches!(
            &outcome,
            MirrorOutcome::Failed(text)
                if text == "could not list the remote library: the computer does not answer"
        ),
        "{outcome:?}"
    );
    std::fs::remove_file(&path).ok();
}
