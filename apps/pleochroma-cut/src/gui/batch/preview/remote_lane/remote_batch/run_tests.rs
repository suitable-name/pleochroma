//! The batched run against a scripted connection and a scripted clock (`script`).
//!
//! A stalled send, a heartbeat trickle that never advances, a Cancel in each phase and a panic in
//! the middle of the run each hand every picture back exactly once; a lost connection counts one
//! failure, and the sending rests while the back-off asks for it. No test sleeps: the clock and
//! the pause are the script's.

use super::{
    BatchExit,
    script::{
        CancelAt, Dial, End, OnCancel, Picture, Ran, Reply, Script, Single, batch_answer,
        run_batch, run_lane,
    },
};
use crate::bridge::{preview_render::PreviewView, remote::remote_render::RemoteError};
use pleochroma_net::messages::error_codes;
use std::{io, time::Duration};

const NO_PICTURES: [Picture; 0] = [];
const NO_PAUSES: [Duration; 0] = [];
const ONE_FAILURE: &str = "Paused after 1 failure, next try in 1s";
const TWO_FAILURES: &str = "Paused after 2 failures, next try in 2s";

/// The connection is lost before any answer.
const LOST: Reply = Reply::Batch {
    quiet: 0,
    answered: 0,
    end: End::ConnectionLost,
};

/// The server refuses the batch after `quiet` polls.
const fn refused(quiet: usize) -> Reply {
    Reply::Batch {
        quiet,
        answered: 0,
        end: End::Refused(error_codes::VALIDATION_FAILED),
    }
}

/// Every picture after `quiet` polls, then `BATCH_DONE`.
const fn slow(quiet: usize) -> Reply {
    Reply::Batch {
        quiet,
        answered: usize::MAX,
        end: End::Done,
    }
}

fn both_views(design: usize) -> [Picture; 2] {
    [(design, PreviewView::Front), (design, PreviewView::Top)]
}

/// Two designs and a connection that never answers.
fn silent() -> Script {
    Script {
        replies: vec![Reply::SILENT],
        ..Script::new(2)
    }
}

/// The run tells about its first connection once, whatever the server is; it tells nothing when
/// there is no connection.
#[test]
fn the_first_connection_decides_whether_more_dispatchers_start() {
    let run = |dial: Dial, streams_batches: bool, designs: usize| {
        run_batch(&Script {
            dials: vec![dial],
            streams_batches,
            fallback_to_local: false,
            replies: vec![Reply::SendFails],
            ..Script::new(designs)
        })
    };
    let streaming = run(Dial::Accepted, true, 2);
    assert_eq!(streaming.met, [true]);
    let slow_server = run(Dial::Accepted, false, 2);
    assert_eq!(slow_server.met, [false]);
    let single = run(Dial::TakesNoBatches, false, 2);
    assert_eq!(single.met, [false]);
    assert_eq!(single.exit, Some(BatchExit::UseSingle));
    assert_eq!(single.pool_at_met, [4], "the claim is back before the others start");
    // Eight credits and six designs: two requests, so it connects again.
    let again = run(Dial::Accepted, true, 6);
    assert_eq!(again.met, [true], "told once");
    assert_eq!(again.pool_at_met, [4], "the excess of the opening claim is back");
    assert!(again.dials > 1);
    let unreachable_server = run(Dial::Refused, true, 2);
    assert_eq!(unreachable_server.met, [] as [bool; 0]);
    assert_eq!(unreachable_server.outcome.failed, 0, "nothing was sent");
}

/// A send that stalls hands every picture of the request back, once, to the local pile under
/// `Both`, and counts one failure of the connection.
#[test]
fn a_stalled_send_hands_every_picture_back_once_under_both() {
    let ran = run_batch(&Script {
        replies: vec![Reply::SendFails],
        ..Script::new(2)
    });
    assert_eq!(ran.exit, Some(BatchExit::Finished));
    assert_eq!(ran.requests.len(), 1);
    assert_eq!(ran.pile, ran.all, "each picture back exactly once");
    assert_eq!(ran.failures, 1);
    assert_eq!(ran.outcome.failed, 0, "the local lane still has them");
}

/// Under `RemoteOnly` there is no local lane: the same stalled send is tried once more and then
/// counts each design failed (both of its views), and nothing lands on the local pile.
#[test]
fn a_stalled_send_counts_the_designs_failed_under_remote_only() {
    let ran = run_batch(&Script {
        replies: vec![Reply::SendFails],
        fallback_to_local: false,
        ..Script::new(2)
    });
    assert_eq!(ran.exit, Some(BatchExit::Finished));
    assert_eq!(ran.pile, NO_PICTURES);
    assert_eq!(ran.outcome.failed, 2, "one per design, none lost");
}

/// A worker that only trickles heartbeats with a total that never grows is given up on once the
/// stall window has passed on the run's clock: its batch is cancelled and every picture handed
/// back.
#[test]
fn a_heartbeat_trickle_that_never_advances_is_cancelled_and_handed_back() {
    let ran = run_batch(&Script {
        step: Duration::from_secs(10),
        on_cancel: OnCancel::Silent,
        ..silent()
    });
    assert_eq!(ran.exit, Some(BatchExit::Finished));
    assert_eq!(ran.cancels, [1], "the batch was cancelled");
    assert_eq!(ran.pile, ran.all, "each picture back exactly once");
    assert_eq!(ran.failures, 1, "the stall is a failure of the worker");
}

/// A Cancel raised before the run connects ends it at once: no connection, nothing claimed.
#[test]
fn a_cancel_before_the_connection_claims_and_connects_nothing() {
    let ran = run_batch(&Script {
        cancel_at: Some(CancelAt::Start),
        ..silent()
    });
    assert_eq!(ran.exit, Some(BatchExit::Finished));
    assert_eq!(ran.dials, 0);
    assert_eq!(ran.pool, ran.all);
}

/// A Cancel raised while the request is being sent, and one raised while it is in flight, are
/// both passed on and answered: the pictures come back once, and a cancel is no failure of the
/// worker.
#[test]
fn a_cancel_during_the_send_and_in_flight_is_passed_on_and_blames_no_one() {
    for at in [CancelAt::Send(1), CancelAt::Poll(1)] {
        let ran = run_batch(&Script {
            cancel_at: Some(at),
            ..silent()
        });
        assert_eq!(ran.exit, Some(BatchExit::Finished));
        assert_eq!(ran.cancels, [1]);
        assert_eq!(ran.pile, ran.all);
        assert_eq!(ran.failures, 0);
    }
}

/// A worker that never acknowledges the Cancel is dropped once the acknowledgement window has
/// passed on the run's clock, and the pictures still come back once.
#[test]
fn a_cancel_the_worker_never_acknowledges_ends_at_the_acknowledgement_window() {
    let ran = run_batch(&Script {
        cancel_at: Some(CancelAt::Poll(1)),
        on_cancel: OnCancel::Silent,
        step: Duration::from_secs(5),
        ..silent()
    });
    assert_eq!(ran.exit, Some(BatchExit::Finished));
    assert_eq!(ran.cancels, [1]);
    assert_eq!(ran.pile, ran.all, "each picture back exactly once");
    assert_eq!(ran.failures, 0);
}

/// Under `RemoteOnly` the pictures a Cancel cut off are counted nowhere, however the worker
/// reacts to it.
#[test]
fn a_cancel_under_remote_only_leaves_no_outcome() {
    for (at, on_cancel, step) in [
        (CancelAt::Send(1), OnCancel::Acks, 100),
        (CancelAt::Poll(1), OnCancel::Acks, 100),
        (CancelAt::Poll(1), OnCancel::Silent, 5000),
    ] {
        let ran = run_batch(&Script {
            cancel_at: Some(at),
            on_cancel,
            step: Duration::from_millis(step),
            fallback_to_local: false,
            ..silent()
        });
        assert_eq!(ran.exit, Some(BatchExit::Finished));
        assert_eq!((ran.outcome.failed, ran.outcome.partial), (0, 0));
        assert_eq!(ran.pile, NO_PICTURES);
        assert_eq!(ran.pool, NO_PICTURES);
        assert_eq!(ran.failures, 0);
        assert_eq!(ran.cancels, [1]);
    }
}

/// Only the cutter's Cancel is a Cancel: a batch the worker ends as cancelled by itself is a
/// failure of the remote.
#[test]
fn a_batch_the_worker_ends_by_itself_is_a_failure() {
    let run = |fallback_to_local: bool| {
        run_batch(&Script {
            replies: vec![Reply::Batch {
                quiet: 0,
                answered: 0,
                end: End::WorkerCancelled,
            }],
            fallback_to_local,
            ..Script::new(2)
        })
    };
    let both = run(true);
    assert_eq!(both.pile, both.all);
    assert_eq!((both.failures, both.outcome.failed), (1, 0));
    let remote_only = run(false);
    assert_eq!(remote_only.pile, NO_PICTURES);
    assert_eq!((remote_only.failures, remote_only.outcome.failed), (1, 2));
}

/// A panic in the middle of the run (here the connection's poll) unwinds through the run's
/// cleanup guard: the batch is cancelled and every picture of the flight is handed back exactly
/// once, so the batch's accounting does not wait for a picture nobody owns.
#[test]
fn a_panic_in_the_run_is_settled_by_the_guard_and_hands_every_picture_back_once() {
    let ran = run_batch(&Script {
        replies: vec![Reply::Batch {
            quiet: 0,
            answered: 0,
            end: End::Panic,
        }],
        ..Script::new(2)
    });
    assert_eq!(ran.exit, None, "the panic unwound the run");
    assert_eq!(ran.cancels, [1], "the flight was cancelled");
    assert_eq!(ran.pile, ran.all, "each picture back exactly once");
}

#[test]
fn the_next_request_goes_out_while_the_first_is_in_the_air() {
    let ran = run_batch(&Script {
        credits: 4,
        batch_size: 2,
        replies: vec![slow(3), Reply::ALL],
        ..Script::new(3)
    });
    assert_eq!(ran.requests, [2, 2, 2]);
    assert_eq!(ran.sent_at, [0, 0, 2]);
    assert_eq!(ran.dials, 1);
    assert_eq!(ran.outcome.generated, 3);
    assert_eq!(ran.failures, 0);
    assert_eq!(ran.accounted(), ran.all);
}

#[test]
fn a_request_is_cut_to_the_credits_and_the_rest_is_sent_later() {
    let ran = run_batch(&Script {
        credits: 2,
        ..Script::new(2)
    });
    assert_eq!(ran.requests, [2, 2]);
    assert_eq!(ran.sent_at, [0, 2]);
    assert_eq!(ran.outcome.generated, 2);
    assert_eq!(ran.pool, NO_PICTURES);
    assert_eq!(ran.pile, NO_PICTURES);
}

#[test]
fn the_look_ahead_grows_a_design_per_pass_and_goes_back_when_the_run_ends() {
    let ran = run_batch(&Script {
        credits: 4,
        batch_size: 4,
        replies: vec![Reply::SILENT],
        cancel_at: Some(CancelAt::Poll(4)),
        ..Script::new(8)
    });
    assert_eq!(ran.requests, [4]);
    assert_eq!(ran.pool_at_poll[..4], [12, 10, 8, 8]);
    assert_eq!(ran.exit, Some(BatchExit::Finished));
    assert_eq!(ran.cancels, [1]);
    assert_eq!(ran.failures, 0);
    assert_eq!(ran.accounted(), ran.all, "16 pictures, none twice");
}

#[test]
fn a_lost_connection_is_dialled_again_and_every_picture_is_accounted_for() {
    let ran = run_batch(&Script {
        credits: 2,
        batch_size: 2,
        replies: vec![LOST, LOST, Reply::ALL],
        ..Script::new(3)
    });
    assert_eq!(ran.dials, 3);
    assert_eq!(ran.pauses, [Duration::from_secs(1), Duration::from_secs(2)]);
    assert_eq!(ran.requests, [2, 2, 2]);
    assert_eq!(ran.pile, [both_views(0), both_views(1)].concat());
    assert_eq!(ran.outcome.generated, 1);
    assert_eq!(ran.failures, 0, "the success resets them");
    assert_eq!(ran.accounted(), ran.all);
}

#[test]
fn a_picture_that_arrives_during_the_drain_is_handed_back_once() {
    let ran = run_batch(&Script {
        step: Duration::from_secs(10),
        on_cancel: OnCancel::PictureThenAck,
        ..silent()
    });
    assert_eq!(ran.cancels, [1]);
    assert_eq!(ran.pile, ran.all);
    assert_eq!(ran.stored, [(None, None), (None, None)]);
    assert_eq!(ran.failures, 1);
    assert_eq!(ran.outcome.generated, 0);
    assert_eq!(ran.in_flight, 0);
}

#[test]
fn a_cancel_ends_the_rest_after_a_failure() {
    let ran = run_batch(&Script {
        credits: 2,
        batch_size: 2,
        replies: vec![LOST],
        cancel_at: Some(CancelAt::Pause(1)),
        ..Script::new(2)
    });
    assert_eq!(ran.dials, 1);
    assert_eq!(ran.pauses, [Duration::from_secs(1)]);
    assert_eq!(ran.exit, Some(BatchExit::Finished));
    assert_eq!(ran.pile, both_views(0));
    assert_eq!(ran.pool, both_views(1));
}

/// One event is one failure, for a broken connection and for a refusal that names no batch.
#[test]
fn a_lost_connection_is_one_failure_however_many_flights_it_carried() {
    for end in [End::ConnectionLost, End::ConnectionRefused] {
        let first = Reply::Batch {
            quiet: 0,
            answered: 0,
            end,
        };
        let run = |designs: usize| {
            run_batch(&Script {
                batch_size: 2,
                replies: vec![
                    first,
                    Reply::SILENT,
                    Reply::SILENT,
                    Reply::SILENT,
                    Reply::ALL,
                ],
                ..Script::new(designs)
            })
        };
        let five = run(5);
        assert_eq!(five.requests, [2, 2, 2, 2, 2]);
        assert_eq!(five.pauses, [Duration::from_secs(1)]);
        assert_eq!(five.dials, 2);
        assert_eq!(five.outcome.generated, 1);
        let lost: Vec<Picture> = (0..4).flat_map(both_views).collect();
        assert_eq!(five.pile, lost);
        assert_eq!(five.accounted(), five.all);
        assert_eq!(five.in_flight, 0);

        let four = run(4);
        assert_eq!(four.failures, 1);
        assert_eq!(four.pauses, NO_PAUSES, "the pool is empty");
        assert_eq!(four.dials, 1);
        assert_eq!(four.pile, four.all);
        assert_eq!(four.accounted(), four.all);
        assert_eq!(four.in_flight, 0);
    }
}

#[test]
fn a_failed_send_ends_the_connection_for_the_older_flights_too() {
    let ran = run_batch(&Script {
        credits: 6,
        batch_size: 2,
        replies: vec![Reply::SILENT, Reply::SILENT, Reply::SendFails, Reply::ALL],
        ..Script::new(4)
    });
    assert_eq!(ran.requests, [2, 2, 2, 2]);
    assert_eq!(ran.sent_at, [0, 0, 0, 0], "nothing is polled on the dead connection");
    assert_eq!(ran.pauses, [Duration::from_secs(1)]);
    assert_eq!(ran.dials, 2);
    let lost: Vec<Picture> = (0..3).flat_map(both_views).collect();
    assert_eq!(ran.pile, lost);
    assert_eq!(ran.outcome.generated, 1);
    assert_eq!(ran.in_flight, 0);
}

#[test]
fn a_request_that_was_not_sent_costs_neither_the_connection_nor_the_flights() {
    for fallback_to_local in [true, false] {
        let ran = run_batch(&Script {
            credits: 4,
            batch_size: 2,
            fallback_to_local,
            replies: vec![slow(2), Reply::NotSent],
            ..Script::new(2)
        });
        assert_eq!(ran.dials, 1);
        assert_eq!(ran.failures, 0);
        assert_eq!(ran.pauses, NO_PAUSES);
        assert_eq!(ran.cancels, [] as [u32; 0]);
        assert_eq!(
            ran.stored[0],
            (Some(batch_answer()), Some(batch_answer())),
            "stored from the batch"
        );
        if fallback_to_local {
            assert_eq!(ran.pile, both_views(1));
            assert_eq!(ran.singles, [] as [String; 0]);
        } else {
            assert_eq!(ran.singles, ["Design 1:Front", "Design 1:Top"]);
            assert_eq!((ran.outcome.generated, ran.outcome.failed), (2, 0));
        }
    }
}

#[test]
fn a_missed_deadline_is_one_failure_for_all_flights() {
    let ran = run_batch(&Script {
        credits: 4,
        batch_size: 2,
        step: Duration::from_secs(10),
        on_cancel: OnCancel::Silent,
        ..silent()
    });
    assert_eq!(ran.cancels, [1, 2]);
    assert_eq!(ran.failures, 1);
    assert_eq!(ran.pile, ran.all);
    assert_eq!(ran.dials, 1);
}

/// A slow flight, a second one that is refused at once, then answers; `designs` designs.
fn one_refusal(designs: usize) -> Ran {
    run_batch(&Script {
        credits: 4,
        batch_size: 2,
        replies: vec![slow(20), refused(0), Reply::ALL],
        ..Script::new(designs)
    })
}

#[test]
fn a_refused_batch_stops_the_sending_although_a_flight_is_in_the_air() {
    let ran = one_refusal(6);
    assert_eq!(ran.sent_at[..3], [0, 0, 11]);
    assert_eq!(ran.pool_at_poll[..11], [8; 11], "nothing leaves the pool during the rest");
    assert_eq!(ran.pauses, NO_PAUSES);
    assert_eq!(ran.dials, 1);
    assert_eq!(ran.outcome.generated, 5);
    assert_eq!(ran.pile, both_views(1));
    assert_eq!(ran.accounted(), ran.all);
}

#[test]
fn the_rest_is_shown_while_a_flight_is_in_the_air() {
    let ran = one_refusal(6);
    assert_eq!(ran.titles[0], "Design 1");
    for title in &ran.titles[1..=10] {
        assert_eq!(title, ONE_FAILURE);
    }
    assert_eq!(ran.titles[11], "Design 2");
}

#[test]
fn a_second_failure_during_the_rest_is_shown_and_lengthens_it() {
    let ran = run_batch(&Script {
        credits: 6,
        batch_size: 2,
        replies: vec![slow(40), refused(0), refused(5), Reply::ALL],
        ..Script::new(5)
    });
    assert_eq!(ran.sent_at[..4], [0, 0, 0, 26]);
    assert_eq!(ran.titles[5], ONE_FAILURE);
    for title in &ran.titles[6..=25] {
        assert_eq!(title, TWO_FAILURES);
    }
}

#[test]
fn the_look_ahead_waits_with_the_sending() {
    let ran = one_refusal(8);
    assert_eq!(ran.pool_at_poll[..11], [12; 11]);
    assert_eq!(ran.pool_at_poll[11], 10);
    assert_eq!(ran.accounted(), ran.all);
}

#[test]
fn a_recovery_makes_the_next_rest_visible_again() {
    let first = Reply::Batch {
        quiet: 3,
        answered: 1,
        end: End::Refused(error_codes::VALIDATION_FAILED),
    };
    let ran = run_batch(&Script {
        credits: 4,
        batch_size: 2,
        replies: vec![first, refused(0), Reply::ALL],
        ..Script::new(4)
    });
    assert_eq!(ran.titles[1], ONE_FAILURE);
    assert_eq!(ran.titles[4], "Design 2");
    assert_eq!(ran.titles[5], ONE_FAILURE);
    assert_eq!(ran.dials, 1);
}

/// A request is cut at the budget, and a picture that never fits one is drawn here or sent
/// alone.
#[test]
fn pictures_over_the_budget_go_out_in_the_next_request() {
    let run = |room_for: usize, fallback_to_local: bool| {
        run_batch(&Script {
            room_for: Some(room_for),
            fallback_to_local,
            ..Script::new(3)
        })
    };
    let two = run(2, true);
    assert_eq!(two.requests, [2, 2, 2]);
    assert_eq!(two.dials, 1);
    assert_eq!((two.outcome.generated, two.failures), (3, 0));

    let both = run(0, true);
    assert_eq!(both.requests, [] as [usize; 0]);
    assert_eq!(both.dials, 0);
    assert_eq!(both.pile, both.all);
    assert_eq!(both.failures, 0);

    let remote_only = run(0, false);
    assert_eq!(remote_only.requests, [] as [usize; 0]);
    assert_eq!(remote_only.singles.len(), 6);
    assert_eq!(
        (remote_only.outcome.generated, remote_only.outcome.failed),
        (3, 0)
    );
}

/// Two dials, then the end; nothing that was never sent counts as failed.
#[test]
fn under_remote_only_an_unreachable_coordinator_ends_the_batch_with_the_reason() {
    let ran = run_batch(&Script {
        fallback_to_local: false,
        dials: vec![Dial::Refused],
        ..Script::new(10)
    });
    assert_eq!(ran.dials, 2);
    assert_eq!(ran.pauses, [Duration::from_secs(1)]);
    assert_eq!(ran.requests, [] as [usize; 0]);
    assert_eq!(ran.pool, ran.all);
    let outcome = &ran.outcome;
    assert_eq!(
        (outcome.generated, outcome.partial, outcome.failed),
        (0, 0, 0)
    );
    assert_eq!(outcome.not_reached, 10);
    let dial_error = RemoteError::Io(io::Error::new(
        io::ErrorKind::ConnectionRefused,
        "nobody listens",
    ));
    assert_eq!(outcome.remote_over, Some(dial_error.to_string()));
    assert_eq!(ran.exit, Some(BatchExit::Finished));
}

/// The pictures on a lost connection are sent once more, in their order.
#[test]
fn under_remote_only_a_hiccup_costs_nothing() {
    let ran = run_batch(&Script {
        fallback_to_local: false,
        credits: 4,
        batch_size: 2,
        replies: vec![LOST, Reply::SILENT, Reply::ALL],
        ..Script::new(3)
    });
    assert_eq!(ran.dials, 2);
    assert_eq!(ran.pauses, [Duration::from_secs(1)]);
    assert_eq!((ran.outcome.generated, ran.outcome.failed), (3, 0));
    assert_eq!(ran.pool, NO_PICTURES);
    assert_eq!(ran.pile, NO_PICTURES);
    assert_eq!(ran.outcome.remote_over, None);
}

/// The second loss is final, and the batch goes on.
#[test]
fn a_picture_that_brings_the_worker_down_fails_alone() {
    let ran = run_batch(&Script {
        fallback_to_local: false,
        credits: 2,
        batch_size: 2,
        replies: vec![LOST, LOST, Reply::ALL],
        ..Script::new(3)
    });
    assert_eq!(ran.dials, 3);
    assert_eq!(ran.pauses, [1, 2].map(Duration::from_secs));
    assert_eq!((ran.outcome.generated, ran.outcome.failed), (2, 1));
    assert_eq!(ran.stored[0], (None, None));
    assert_eq!(ran.outcome.remote_over, None);
    assert_eq!(ran.pool, NO_PICTURES);
}

/// One dispatcher's verdict holds for the batch, in both loops.
#[test]
fn a_second_dispatcher_stops_when_the_first_gave_up() {
    let script = Script {
        fallback_to_local: false,
        over_before: Some("gone"),
        ..Script::new(2)
    };
    let batched = run_batch(&script);
    let single = run_lane(&Script {
        dials: vec![Dial::TakesNoBatches],
        ..script
    });
    for ran in [batched, single] {
        assert_eq!(ran.dials, 0);
        assert!(ran.requests.is_empty() && ran.singles.is_empty());
        assert_eq!(ran.pool, ran.all);
        assert_eq!(ran.outcome.failed, 0);
        assert_eq!(ran.outcome.remote_over.as_deref(), Some("gone"));
    }
}

/// A server that can be dialled but loses every request is given up where `Both` would sit it
/// out.
#[test]
fn five_failures_in_a_row_end_a_remote_only_batch() {
    let ran = run_batch(&Script {
        fallback_to_local: false,
        credits: 2,
        batch_size: 2,
        replies: vec![LOST],
        ..Script::new(4)
    });
    assert_eq!(ran.dials, 5);
    assert_eq!(ran.pauses, [1, 2, 4, 8].map(Duration::from_secs));
    assert_eq!(ran.outcome.failed, 2);
    assert_eq!(ran.pool, [both_views(2), both_views(3)].concat());
    assert_eq!(ran.outcome.not_reached, 2);
    assert!(ran.outcome.remote_over.is_some());
}

/// A run that still holds pictures waits although the pool is empty, and does not end with
/// them.
#[test]
fn the_last_pictures_of_a_run_wait_out_the_rest() {
    let ran = run_batch(&Script {
        fallback_to_local: false,
        replies: vec![Reply::NotSent],
        single: Single::Fails,
        ..Script::new(1)
    });
    assert_eq!(ran.requests, [2, 2]);
    assert_eq!(
        ran.singles,
        [
            "Design 0:Front",
            "Design 0:Top",
            "Design 0:Top",
            "Design 0:Front"
        ]
    );
    assert_eq!(ran.pauses, [1, 2, 4].map(Duration::from_secs));
    assert_eq!(ran.outcome.failed, 1);
    assert_eq!(ran.outcome.not_reached, 0);
    assert_eq!(ran.failures, 4);
    assert_eq!(ran.pool, NO_PICTURES);
}

/// An error that follows the Cancel blames nobody, whatever its text says.
#[test]
fn a_dial_the_cutter_stopped_is_no_failure() {
    for (at, reply) in [
        (CancelAt::Dial(1), Reply::ALL),
        (CancelAt::Send(1), Reply::SendFails),
        (CancelAt::Poll(1), LOST),
    ] {
        for fallback_to_local in [true, false] {
            let ran = run_batch(&Script {
                cancel_at: Some(at),
                replies: vec![reply],
                fallback_to_local,
                ..Script::new(2)
            });
            assert_eq!(ran.failures, 0);
            assert_eq!(ran.pauses, NO_PAUSES);
            assert_eq!(ran.dials, 1);
            assert_eq!((ran.outcome.partial, ran.outcome.failed), (0, 0));
            if fallback_to_local {
                assert_eq!(ran.accounted(), ran.all);
            }
        }
    }
}

