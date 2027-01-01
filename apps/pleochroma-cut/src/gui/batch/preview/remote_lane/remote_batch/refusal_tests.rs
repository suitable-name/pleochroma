//! A batch the server refuses as unsupported is not a set of failed pictures, and each exit of
//! the batched mode leads to the right loop.
//!
//! The whole dispatcher runs (`run_remote_lane_with`) against the scripted batch connection and
//! single-picture renderer of `script`.

use super::{
    super::{Attempt, LaneHealth, attempt_remote},
    Connection, Flight, FlightItem, REAL_IO, Run,
    script::{
        CancelAt, Dial, End, Picture, Pictures, Reply, Script, Single, StoredPictures,
        batch_answer, idle_link, library, quartz, run_lane,
    },
};
use crate::{
    MainWindow,
    bridge::{preview_render::PreviewView, preview_wait::RemoteShortfall},
    gui::batch::preview::engine::{
        BatchContext, LaneShared, PreviewItem, RecordRevision, ResolvedDesign, resolve_design,
        test_lane::LaneParts,
    },
    settings::WorkerSettings,
};
use pleochroma::optics::raytracer::FrameSolveReport;
use pleochroma_net::messages::error_codes;
use slint::Weak;
use std::{
    collections::{BTreeSet, VecDeque},
    sync::{Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};

const NO_PICTURES: [Picture; 0] = [];
const NO_SINGLES: [String; 0] = [];

/// `answered` pictures, then the batch is refused as unsupported.
const fn unsupported_after(answered: usize) -> Reply {
    Reply::Batch {
        quiet: 0,
        answered,
        end: End::Refused(error_codes::UNSUPPORTED_REQUEST),
    }
}

/// `RemoteOnly`, one picture answered, then the refusal; singles render.
fn refused() -> Script {
    Script {
        fallback_to_local: false,
        replies: vec![unsupported_after(1)],
        ..Script::new(2)
    }
}

/// Two stored designs, "Design 0" and "Design 1", and the lane state of a batch over them.
fn with_batch(test: impl FnOnce(&LaneShared<'_>, &LaneParts, &[i64])) {
    let (db, ids) = library(2);
    let candidates = quartz();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        material_candidates: &candidates,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let parts = LaneParts::new(&ids);
    test(&parts.shared(&ctx), &parts, &ids);
}

/// What a design with both pictures stored holds.
fn both(front: &[u8], top: &[u8]) -> StoredPictures {
    (Some(front.to_vec()), Some(top.to_vec()))
}

#[test]
fn each_exit_of_the_batched_mode_leads_to_the_right_loop() {
    let single = run_lane(&Script {
        dials: vec![Dial::TakesNoBatches],
        fallback_to_local: false,
        ..Script::new(2)
    });
    assert_eq!(
        single.singles,
        [
            "Design 0:Front",
            "Design 0:Top",
            "Design 1:Front",
            "Design 1:Top"
        ]
    );
    assert_eq!(single.requests, [] as [usize; 0]);

    let batched = run_lane(&Script {
        fallback_to_local: false,
        ..Script::new(2)
    });
    assert_eq!(batched.singles, NO_SINGLES);
    assert_eq!(batched.requests, [4]);

    for ran in [single, batched] {
        assert_eq!(ran.outcome.generated, 2);
        assert_eq!(ran.pool, NO_PICTURES);
        assert_eq!(ran.pile, NO_PICTURES);
        assert_eq!(ran.in_flight, 0);
    }
}

/// Under `RemoteOnly` every picture of a refused batch that was not answered is asked for once
/// on its own, the answered one never, and every picture is stored. Fails when a refused batch
/// counts its pictures failed: no single request is made and both designs end without the
/// pictures.
#[test]
fn a_refused_batch_sends_each_unanswered_picture_once_on_its_own() {
    let ran = run_lane(&refused());
    assert_eq!(
        ran.singles,
        ["Design 0:Top", "Design 1:Front", "Design 1:Top"]
    );
    assert_eq!(
        ran.stored,
        [
            both(&batch_answer(), b"Design 0:Top"),
            both(b"Design 1:Front", b"Design 1:Top"),
        ]
    );
    assert_eq!(
        (
            ran.outcome.generated,
            ran.outcome.partial,
            ran.outcome.failed
        ),
        (2, 0, 0)
    );
    assert_eq!(ran.pile, NO_PICTURES, "no local work");
    assert_eq!(ran.in_flight, 0);
    assert_eq!(ran.pool, NO_PICTURES);
    assert_eq!(ran.requests.len(), 1, "no second batch after the refusal");
}

/// A batch refused before any answer sends all four pictures singly.
#[test]
fn a_batch_refused_outright_sends_every_picture_on_its_own() {
    let ran = run_lane(&Script {
        replies: vec![unsupported_after(0)],
        ..refused()
    });
    assert_eq!(
        ran.singles,
        [
            "Design 0:Front",
            "Design 0:Top",
            "Design 1:Front",
            "Design 1:Top"
        ]
    );
    assert_eq!((ran.outcome.generated, ran.outcome.failed), (2, 0));
}

/// A single request that is refused too is final: one try each, the design that has one
/// picture stays partial and the other failed.
#[test]
fn a_refused_single_picture_is_tried_once_and_counted_failed() {
    let ran = run_lane(&Script {
        single: Single::Unsupported,
        ..refused()
    });
    assert_eq!(
        ran.singles,
        ["Design 0:Top", "Design 1:Front", "Design 1:Top"]
    );
    assert_eq!(
        (
            ran.outcome.generated,
            ran.outcome.partial,
            ran.outcome.failed
        ),
        (0, 1, 1)
    );
    assert_eq!(ran.in_flight, 0);
}

/// The single-picture loop follows the three bounds too: a second try after the rest, and the
/// end after five failures in a row.
#[test]
fn a_single_request_gets_its_second_try_after_the_rest() {
    let ran = run_lane(&Script {
        fallback_to_local: false,
        dials: vec![Dial::TakesNoBatches],
        single: Single::Fails,
        ..Script::new(2)
    });
    assert_eq!(
        ran.singles,
        [
            "Design 0:Front",
            "Design 0:Front",
            "Design 0:Top",
            "Design 0:Top",
            "Design 1:Front"
        ]
    );
    assert_eq!(ran.pauses, [1, 2, 4, 8].map(Duration::from_secs));
    assert_eq!(ran.outcome.failed, 1);
    assert_eq!(
        ran.pool,
        [(1, PreviewView::Front), (1, PreviewView::Top)]
    );
    assert_eq!(
        ran.outcome.remote_over.as_deref(),
        Some("the single request failed")
    );
}

/// A refusal that speaks of the picture is no failure of the remote under `RemoteOnly`; with a
/// local lane it still slows the remote lane down.
#[test]
fn pictures_the_remote_cannot_draw_do_not_end_the_batch() {
    let run = |fallback_to_local: bool| {
        run_lane(&Script {
            fallback_to_local,
            dials: vec![Dial::TakesNoBatches],
            single: Single::Unsupported,
            ..Script::new(3)
        })
    };
    let alone = run(false);
    assert_eq!(alone.singles.len(), 6, "each once");
    assert_eq!(alone.outcome.failed, 3);
    assert_eq!(alone.pauses, [] as [Duration; 0]);
    assert_eq!(alone.outcome.remote_over, None);

    let both = run(true);
    assert_eq!(both.pauses, [1, 2, 4, 8, 120].map(Duration::from_secs));
    assert_eq!(both.pile, both.all);
    assert_eq!(both.outcome.failed, 0);
}

/// A picture that may not be sent says nothing about the remote: no pause, the local lane
/// gets it, and without one it is counted failed. A failing request is the control.
#[test]
fn a_refused_stone_does_not_pause_the_remote() {
    let run = |fallback_to_local: bool, single: Single| {
        run_lane(&Script {
            fallback_to_local,
            dials: vec![Dial::TakesNoBatches],
            single,
            ..Script::new(3)
        })
    };
    let local = run(true, Single::Refused);
    assert_eq!(local.singles.len(), 6, "each once");
    assert_eq!(local.pauses, [] as [Duration; 0]);
    assert_eq!(local.pile, local.all);
    assert_eq!((local.outcome.generated, local.outcome.failed), (0, 0));

    let alone = run(false, Single::Refused);
    assert_eq!(alone.pile, NO_PICTURES);
    assert_eq!(alone.outcome.failed, 3);
    assert_eq!(alone.pauses, [] as [Duration; 0]);

    let control = run(true, Single::Fails);
    assert_eq!(control.pauses.first(), Some(&Duration::from_secs(1)));
}

/// A Cancel raised with the refusal asks for nothing on its own, and one raised by the first
/// single request stops the others.
#[test]
fn a_cancel_stops_the_single_requests() {
    for (at, singles) in [
        (CancelAt::Poll(2), &[][..]),
        (CancelAt::Single(1), &["Design 0:Top"][..]),
    ] {
        let ran = run_lane(&Script {
            cancel_at: Some(at),
            ..refused()
        });
        assert_eq!(ran.singles, singles);
        assert_eq!(
            (
                ran.outcome.generated,
                ran.outcome.partial,
                ran.outcome.failed
            ),
            (0, 0, 0)
        );
        assert_eq!(ran.stored[0], (None, None));
        assert_eq!(ran.in_flight, 0);
    }
}

/// A design with one view answered before the Cancel keeps both pictures it had.
#[test]
fn a_cancel_keeps_the_stored_pair_of_a_half_answered_design() {
    let ran = run_lane(&Script {
        cancel_at: Some(CancelAt::Poll(2)),
        prior_pair: true,
        ..refused()
    });
    assert_eq!(
        ran.stored,
        [both(b"old front", b"old top"), (None, None)]
    );
}

/// A picture that cannot be read is one the remote did not make: it is handed back and never
/// stored or counted as lossy, and the rest of the batch is untouched.
#[test]
fn a_picture_that_cannot_be_read_is_handed_back_and_not_stored() {
    for fallback_to_local in [true, false] {
        let ran = run_lane(&Script {
            fallback_to_local,
            replies: vec![Reply::ALL],
            pictures: Pictures::FirstEmpty,
            ..refused()
        });
        let outcome = ran.outcome;
        let counts = (outcome.generated, outcome.partial, outcome.failed);
        if fallback_to_local {
            assert_eq!(ran.pile, [(0, PreviewView::Front)]);
            assert_eq!(ran.stored[0], (None, None));
            assert_eq!(counts, (1, 0, 0));
        } else {
            assert_eq!(ran.pile, NO_PICTURES);
            assert_eq!(ran.stored[0], (None, Some(batch_answer())));
            assert_eq!(counts, (1, 1, 0));
        }
        assert_eq!(ran.stored[1], both(&batch_answer(), &batch_answer()));
        assert_eq!(outcome.lost_light, 3);
        assert_eq!(ran.in_flight, 0);
        assert_eq!(ran.singles, NO_SINGLES);
    }
}

/// The control under `Both`: the unanswered pictures go to the local lane once each, nothing
/// is asked for singly and nothing counts as failed.
#[test]
fn under_both_a_refused_batch_leaves_its_pictures_to_the_local_lane() {
    let ran = run_lane(&Script {
        fallback_to_local: true,
        ..refused()
    });
    assert_eq!(ran.singles, NO_SINGLES);
    assert_eq!(
        ran.pile,
        [
            (0, PreviewView::Top),
            (1, PreviewView::Front),
            (1, PreviewView::Top)
        ]
    );
    assert_eq!((ran.outcome.generated, ran.outcome.failed), (0, 0));
    assert_eq!(ran.in_flight, 0);
}

/// Fails when a picture a worker says lost light, answered in a batch or on its own, is not
/// counted for the summary line.
#[test]
fn a_workers_lossy_pictures_are_counted_batched_and_single() {
    let clean = run_lane(&refused());
    assert_eq!(clean.outcome.lost_light, 0);
    // One picture answered by the batch, the other three asked for singly.
    let lossy = run_lane(&Script {
        pictures: Pictures::LostLight,
        ..refused()
    });
    assert_eq!(lossy.singles.len(), 3);
    assert_eq!(lossy.outcome.lost_light, 4);
    assert_eq!(lossy.outcome.generated, 2);
}

/// The control of a batch that succeeds: no single request at all.
#[test]
fn an_answered_batch_makes_no_single_request() {
    let ran = run_lane(&Script {
        replies: vec![Reply::ALL],
        ..refused()
    });
    assert_eq!(ran.singles, NO_SINGLES);
    assert_eq!(ran.outcome.generated, 2);
    assert_eq!(ran.in_flight, 0);
}

/// A design that did not resolve sends nothing and calls no renderer; a resolved one answers
/// what its render came to.
#[test]
fn a_design_that_did_not_resolve_is_not_an_attempt() {
    with_batch(|shared, _, ids| {
        let worker = WorkerSettings::default();
        let never = |_: &BatchContext<'_>,
                     _: &WorkerSettings,
                     _: &ResolvedDesign,
                     _: PreviewView,
                     _: &AtomicBool|
         -> Result<(Vec<u8>, FrameSolveReport), RemoteShortfall> {
            panic!("nothing to render")
        };
        let item = PreviewItem {
            entry_id: ids[0],
            view: PreviewView::Front,
            second_try: false,
        };
        let attempt = attempt_remote(shared, &worker, None, item, &never);
        assert!(matches!(attempt, Attempt::NotAttempted));

        let resolved = resolve_design(shared.ctx, ids[0], shared.cancel).expect("it resolves");
        let cancelled = |_: &BatchContext<'_>,
                         _: &WorkerSettings,
                         _: &ResolvedDesign,
                         _: PreviewView,
                         _: &AtomicBool|
         -> Result<(Vec<u8>, FrameSolveReport), RemoteShortfall> {
            Err(RemoteShortfall::Cancelled)
        };
        let attempt = attempt_remote(
            shared,
            &worker,
            Some(&resolved),
            item,
            &cancelled,
        );
        assert!(matches!(
            attempt,
            Attempt::Failed(RemoteShortfall::Cancelled)
        ));
    });
}

/// The refused flight leaves the books once: its unanswered items return their credits and
/// those of the other flight stay outstanding. A second refusal of the same batch changes
/// nothing. Fails when the credits are returned twice.
#[test]
fn a_refused_flight_returns_its_credits_once() {
    with_batch(|shared, parts, ids| {
        let flight = |batch_id: u32, entry_id: i64| Flight {
            batch_id,
            items: [PreviewView::Front, PreviewView::Top]
                .into_iter()
                .zip(0..)
                .map(|(view, item_id)| FlightItem {
                    item: PreviewItem {
                        entry_id,
                        view,
                        second_try: false,
                    },
                    item_id,
                    revision: RecordRevision::Unknown,
                    answered: false,
                })
                .collect(),
        };
        let ui_weak = Weak::<MainWindow>::default();
        let worker = WorkerSettings::default();
        let mut health = LaneHealth::default();
        let mut connection = Connection::new(idle_link(parts));
        connection.push(flight(1, ids[0]), Instant::now());
        connection.push(flight(2, ids[1]), Instant::now());
        let mut run = Run {
            shared,
            ui_weak: &ui_weak,
            worker: &worker,
            fallback_to_local: false,
            health: &mut health,
            met: None,
            io: REAL_IO,
            connection: Some(connection),
            unsupported: false,
            ready: Vec::new(),
            singles: VecDeque::new(),
            rest_shown: None,
        };
        let outstanding = |run: &Run<'_, '_>| {
            run.connection
                .as_ref()
                .map(|connection| connection.credits.outstanding())
        };
        assert_eq!(outstanding(&run), Some(4));
        for _ in 0..2 {
            run.retire_refused_batch(1, "refused");
            assert_eq!(outstanding(&run), Some(2));
            assert_eq!(run.singles.len(), 2, "each unanswered picture once");
        }
        drop(run);
        assert_eq!(health.backoff.consecutive_failures(), 0, "no failure");
    });
}
