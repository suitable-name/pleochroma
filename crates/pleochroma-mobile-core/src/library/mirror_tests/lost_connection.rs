//! A sync that stops by itself: the computer goes away, or too many designs in a row fail.

use std::{cell::Cell, sync::atomic::Ordering};

use pleochroma_library_mirror::{
    Failure, LibraryTransport, MirrorOutcome,
    testing::{FakeTransport, design_summary_at},
};
use pleochroma_net::library::{LibraryRequest, LibraryResponse};

use super::{Remote, SOURCE, computer, remote};
use crate::{
    library::{
        MirrorCounts, MirrorHandle, SyncOutcome,
        mirror::settle,
        phone_mirror_options,
        tests::{Fixture, template_files},
    },
    remote::library::RemoteLibraryError,
};

#[test]
fn ten_failures_in_a_row_stop_as_interrupted() {
    let fx = Fixture::new();
    // The computer lists fifteen designs and cannot serve any of them.
    let summaries = (1..=15)
        .map(|n| {
            design_summary_at(
                n,
                &format!("Design {n}"),
                &format!("https://example.test/{n}"),
                "1.0",
                0,
            )
        })
        .collect();
    let transport = FakeTransport::new(summaries, Vec::new());
    let handle = MirrorHandle::new();

    let (outcome, stopped) =
        fx.h()
            .sync_with(&transport, SOURCE, phone_mirror_options(), &handle, |_| {});
    assert!(stopped && handle.is_cancelled());
    assert_eq!(transport.fetch_design_calls.load(Ordering::Relaxed), 10);
    let MirrorOutcome::Cancelled(counts) = &outcome else {
        panic!("the streak ends the run as cancelled: {outcome:?}");
    };
    assert_eq!(counts.failed, 10);

    let settled = settle(
        outcome,
        stopped,
        Some(RemoteLibraryError::Interrupted(
            "The link broke.".to_owned(),
        )),
    );
    let SyncOutcome::Interrupted { error, .. } = &settled else {
        panic!("expected Interrupted, got {settled:?}");
    };
    assert_eq!(
        error,
        &RemoteLibraryError::Interrupted("The link broke.".to_owned())
    );
    assert!(settled.summary("Studio PC").contains("stopped answering"));
}

/// A computer that serves the first record asked for and cannot be reached afterwards.
struct GoesAway {
    computer: FakeTransport,
    served: Cell<bool>,
}

impl LibraryTransport for GoesAway {
    type Error = RemoteLibraryError;

    fn request(&self, req: &LibraryRequest) -> Result<LibraryResponse, RemoteLibraryError> {
        let gone = || RemoteLibraryError::Unreachable("gone".to_owned());
        if matches!(req, LibraryRequest::FetchDesign { .. }) && self.served.replace(true) {
            return Err(gone());
        }
        self.computer.request(req).map_err(|_| gone())
    }

    fn failure(_error: &RemoteLibraryError) -> Failure {
        Failure::Unreachable
    }
}

#[test]
fn a_lost_connection_reads_as_interrupted_on_the_phone() {
    let interrupted = || MirrorOutcome::Interrupted {
        counts: MirrorCounts {
            new_count: 2,
            ..MirrorCounts::default()
        },
        not_reached: 3,
        reason: "x".to_owned(),
    };
    let worded = settle(interrupted(), false, None);
    let SyncOutcome::Interrupted { error, .. } = &worded else {
        panic!("expected Interrupted, got {worded:?}");
    };
    assert_eq!(error, &RemoteLibraryError::Interrupted("x".to_owned()));
    assert!(worded.changed());
    assert_eq!(
        worded.summary("Studio PC"),
        "Studio PC stopped answering. 2 designs were copied; sync again to continue."
    );
    let unreachable = RemoteLibraryError::Unreachable("y".to_owned());
    let named = settle(interrupted(), false, Some(unreachable.clone()));
    assert!(
        matches!(&named, SyncOutcome::Interrupted { error, .. } if *error == unreachable),
        "{named:?}"
    );

    let fx = Fixture::new();
    let (native, _) = template_files(1);
    let designs: Vec<Remote> = (1..=3)
        .map(|n| {
            remote(
                n,
                &format!("Design {n}"),
                &format!("https://example.test/{n}"),
                "design.psdd",
                &native.bytes,
            )
        })
        .collect();
    let transport = GoesAway {
        computer: computer(&designs),
        served: Cell::new(false),
    };
    let handle = MirrorHandle::new();
    let before = fx.h().revision.load(Ordering::Acquire);

    let (outcome, stopped) =
        fx.h()
            .sync_with(&transport, SOURCE, phone_mirror_options(), &handle, |_| {});

    assert!(
        matches!(outcome, MirrorOutcome::Interrupted { .. }),
        "{outcome:?}"
    );
    assert!(!stopped && !handle.is_cancelled());
    assert_eq!(fx.h().revision.load(Ordering::Acquire), before + 1);
}
