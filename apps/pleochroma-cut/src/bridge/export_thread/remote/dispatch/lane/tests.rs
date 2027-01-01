//! The remote lane: what a failed chunk costs at each delivery count, the merge of a finished
//! chunk, what the lane does after each request, and the flags it leaves behind on every way
//! out.

use super::*;
use crate::{
    bridge::{
        export_thread::{
            batch::{LocalRate, MAX_LOCAL_CHUNK},
            scene_snapshot::SceneSnapshot,
            stop_step::{StopStep, stop_step},
        },
        render_thread::RenderContext,
    },
    settings::WorkerSettings,
};
use glam::Vec3;
use pleochroma_net::{
    messages::{FrameHeader, StreamEvent},
    radiance,
};
use std::sync::atomic::AtomicBool;

mod ends;

/// Everything the local lane can still claim, in claims of the export's size.
fn drain(cursor: &SampleCursor) -> Vec<SampleRange> {
    std::iter::from_fn(|| cursor.claim_local_bounded(MAX_LOCAL_CHUNK)).collect()
}

#[test]
fn cancellation_and_recovery_follow_export_placement_at_each_delivery_boundary() {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let state = super::super::scene_state::scene_state_from_snapshot(&scene, 1, 1, 0.0, 0.0);
    for coordinator in [false, true] {
        for fallback in [false, true] {
            for client_cancelled in [false, true] {
                for delivered in [0, 4, 8] {
                    let capability = RemoteCapability {
                        worker: WorkerSettings::default(),
                        max_pixels: 1,
                        hdr: false,
                        coordinator,
                        zoning: false,
                    };
                    let plan = RemoteLaneJob {
                        capability: &capability,
                        scene_state: &state,
                        progress: &RemoteProgress::new(1),
                        width: 1,
                        height: 1,
                        initial_rate: 100.0,
                        fallback_to_local: fallback,
                    };
                    let assigned = SampleRange::new(33, 8).unwrap();
                    let cursor = SampleCursor::new(33, 41);
                    let cancel = AtomicBool::new(false);
                    let abandoned = AtomicBool::new(false);
                    let done = AtomicBool::new(false);
                    let local_rate = LocalRate::default();
                    let lanes = SharedLanes {
                        cursor: &cursor,
                        stop: LaneStop {
                            cancel: &cancel,
                            abandoned: &abandoned,
                        },
                        remote_lane_done: &done,
                        local_rate: &local_rate,
                    };
                    let (end, accepted) = super::super::run_batch::accepted_result(
                        BatchEnd::RemoteAborted,
                        client_cancelled,
                        coordinator,
                        8,
                        delivered,
                        Some(delivered),
                    );
                    let mut script = Some(RemoteBatchOutcome {
                        accepted,
                        end,
                        rate: None,
                    });
                    let mut asked = Vec::new();
                    let result = run_remote_lane_claim_loop(
                        lanes,
                        &plan,
                        |range, _, _| {
                            asked.push(range);
                            if client_cancelled {
                                cancel.store(true, Ordering::Relaxed);
                            }
                            script.take().unwrap_or_else(|| RemoteBatchOutcome {
                                accepted: range.samples(),
                                end: BatchEnd::Complete,
                                rate: None,
                            })
                        },
                        |_| true,
                    );
                    assert_eq!(result.fatal, None);
                    let may_recover = !client_cancelled && fallback;
                    let expected = if client_cancelled || fallback {
                        vec![assigned]
                    } else {
                        vec![assigned, assigned.after_prefix(accepted)]
                    };
                    assert_eq!(asked, expected);
                    let left = drain(&cursor);
                    let unfinished = may_recover.then(|| assigned.after_prefix(accepted));
                    assert_eq!(left, Vec::from_iter(unfinished));
                    if may_recover {
                        let returned: u32 = left.iter().copied().map(SampleRange::samples).sum();
                        let covered = accepted + returned;
                        assert_eq!(covered, assigned.samples());
                        assert!(plan.progress.take_note().is_some());
                        assert!(plan.progress.take_note().is_none());
                    }
                }
            }
        }
    }
}

/// A 1 x 1 chunk that holds one frame of 4 samples.
fn chunk_of_four() -> Mutex<Accumulator> {
    let mut accumulator = Accumulator::new(1, 1);
    accumulator.begin_request_contiguous(7, 0, 4);
    let bytes = radiance::as_bytes(&[Vec3::ONE]).to_vec();
    let header = FrameHeader::for_payload_sized(7, 0, 4, (1, 1), &bytes);
    accumulator
        .apply_owned(&StreamEvent::Frame(header), Some(bytes))
        .expect("a valid frame");
    Mutex::new(accumulator)
}

#[test]
fn a_picture_that_does_not_match_its_count_is_a_failed_request() {
    let chunk = chunk_of_four();
    let progress = RemoteProgress::new(1);
    let merge = |accepted, end, rate| {
        merge_chunk(
            &progress,
            &chunk,
            RemoteBatchOutcome {
                accepted,
                end,
                rate,
            },
        )
    };

    let wrong = merge(3, BatchEnd::Complete, Some(5.0));
    assert_eq!(wrong.accepted, 0);
    assert_eq!(
        wrong.end,
        BatchEnd::Failed("the pixels did not match the number of samples".to_owned())
    );
    assert_eq!(wrong.rate, None);
    assert_eq!(progress.committed_samples(), 0);

    let right = merge(4, BatchEnd::Complete, Some(5.0));
    assert_eq!(
        (right.accepted, right.end, right.rate),
        (4, BatchEnd::Complete, Some(5.0))
    );
    assert_eq!(progress.committed_samples(), 4);

    let nothing = merge(0, BatchEnd::Failed("x".to_owned()), None);
    assert_eq!(
        (nothing.accepted, nothing.end, nothing.rate),
        (0, BatchEnd::Failed("x".to_owned()), None)
    );
    assert_eq!(progress.committed_samples(), 4);
}

/// Runs the guard over `claim_loop` on a thread of its own and returns whether the render was
/// abandoned at the moment the lane was seen to be done.
fn abandoned_when_done(claim_loop: impl FnOnce() -> RemoteLaneOutcome + Send) -> bool {
    let cursor = SampleCursor::new(0, 1);
    let cancel = AtomicBool::new(false);
    let abandoned = AtomicBool::new(false);
    let done = AtomicBool::new(false);
    let local_rate = LocalRate::default();
    let lanes = SharedLanes {
        cursor: &cursor,
        stop: LaneStop {
            cancel: &cancel,
            abandoned: &abandoned,
        },
        remote_lane_done: &done,
        local_rate: &local_rate,
    };
    thread::scope(|s| {
        let watcher = s.spawn(|| {
            while !done.load(Ordering::Acquire) {
                thread::yield_now();
            }
            abandoned.load(Ordering::Relaxed)
        });
        let lane = s.spawn(move || run_remote_lane_guarded(lanes, claim_loop));
        // Joined here, so that the scope does not take over the panic of the first case.
        drop(lane.join());
        watcher.join().expect("the watcher ends")
    })
}

#[test]
fn a_lane_that_fails_the_render_raises_the_stop_before_it_is_done() {
    assert!(abandoned_when_done(|| -> RemoteLaneOutcome {
        panic!("claim loop failed");
    }));
    assert!(abandoned_when_done(|| RemoteLaneOutcome {
        fatal: Some("x".into()),
        final_rate: None,
        capability: None,
    }));
    assert!(!abandoned_when_done(|| RemoteLaneOutcome {
        fatal: None,
        final_rate: None,
        capability: None,
    }));
}

#[test]
fn a_panicking_claim_loop_still_ends_the_local_loop_and_is_reported() {
    let cursor = SampleCursor::new(0, 1);
    let cancel = AtomicBool::new(false);
    let abandoned = AtomicBool::new(false);
    let done = AtomicBool::new(false);
    let local_rate = LocalRate::default();
    let lanes = SharedLanes {
        cursor: &cursor,
        stop: LaneStop {
            cancel: &cancel,
            abandoned: &abandoned,
        },
        remote_lane_done: &done,
        local_rate: &local_rate,
    };
    // The remote thread is joined first: without the guard the flag stays unset, and the
    // assertion below fails at once instead of a local loop that would wait for ever.
    let joined = thread::scope(|s| {
        s.spawn(move || {
            run_remote_lane_guarded(lanes, || -> RemoteLaneOutcome {
                panic!("claim loop failed");
            })
        })
        .join()
    });
    assert!(
        done.load(Ordering::Acquire),
        "the panicking lane still stored the flag"
    );
    // The local loop's stop rule: an empty pool is final once the flag was seen.
    assert_eq!(stop_step(&done, || None::<u32>), StopStep::Finished);
    let outcome = outcome_of_join(joined);
    assert_eq!(
        outcome.fatal.as_deref(),
        Some(
            "The part of the export that talks to the coordinator stopped because of an internal \
             error."
        )
    );
}

#[test]
fn a_normal_claim_loop_stores_the_flag_after_it_ran() {
    let cursor = SampleCursor::new(0, 1);
    let cancel = AtomicBool::new(false);
    let abandoned = AtomicBool::new(false);
    let done = AtomicBool::new(false);
    let local_rate = LocalRate::default();
    let lanes = SharedLanes {
        cursor: &cursor,
        stop: LaneStop {
            cancel: &cancel,
            abandoned: &abandoned,
        },
        remote_lane_done: &done,
        local_rate: &local_rate,
    };
    let outcome = run_remote_lane_guarded(lanes, || {
        assert!(!done.load(Ordering::Acquire));
        RemoteLaneOutcome {
            fatal: None,
            final_rate: Some(3.0),
            capability: None,
        }
    });
    assert!(done.load(Ordering::Acquire));
    assert_eq!(outcome.final_rate, Some(3.0));
}

/// What the scripted coordinator answers one request with.
#[derive(Clone, Copy)]
enum Reply {
    /// The whole range.
    Done,
    /// A lost connection after this many samples.
    Failed(u32),
    /// A refusal that cannot change, after this many samples.
    Refused(u32),
    /// A greeting of the given kind (coordinator or not) and pixel limit.
    Changed(bool, u32),
    /// A render that was stopped without being asked.
    Aborted,
    /// This end after this many samples (at most the whole range), without a confirmation,
    /// judged as the dispatch judges a plain worker's request.
    Judged(fn() -> BatchEnd, u32),
}

/// The lane's job and pool, for a 1 x 1 picture.
#[derive(Clone, Copy)]
struct Case {
    budget: u32,
    fallback: bool,
    /// The speed the lane starts with.
    rate: f64,
    /// The kind of the peer the lane starts with.
    coordinator: bool,
}

/// What one scripted lane did.
struct Ran {
    asked: Vec<(u32, u32)>,
    kinds: Vec<bool>,
    pauses: Vec<u64>,
    outcome: RemoteLaneOutcome,
    left: Vec<(u32, u32)>,
    notes: Vec<String>,
}

fn plain_capability() -> RemoteCapability {
    RemoteCapability {
        worker: WorkerSettings::default(),
        max_pixels: 1 << 20,
        hdr: false,
        coordinator: false,
        zoning: false,
    }
}

/// Runs the claim loop with request number `n` answered by `reply(n)`; `wait` says whether a
/// pause runs to its end.
fn scripted(case: Case, reply: impl FnMut(usize) -> Reply, wait: bool) -> Ran {
    let local_rate = LocalRate::default();
    scripted_beside(case, (&local_rate, &AtomicBool::new(false)), reply, wait)
}

/// [`scripted`] with the local lane's speed and the cancel flag in the test's hands.
fn scripted_beside(
    case: Case,
    (local_rate, cancel): (&LocalRate, &AtomicBool),
    mut reply: impl FnMut(usize) -> Reply,
    wait: bool,
) -> Ran {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let state = super::super::scene_state::scene_state_from_snapshot(&scene, 1, 1, 0.0, 0.0);
    let capability = RemoteCapability {
        coordinator: case.coordinator,
        ..plain_capability()
    };
    let progress = RemoteProgress::new(1);
    let job = RemoteLaneJob {
        capability: &capability,
        scene_state: &state,
        progress: &progress,
        width: 1,
        height: 1,
        initial_rate: case.rate,
        fallback_to_local: case.fallback,
    };
    let cursor = SampleCursor::new(0, case.budget);
    let abandoned = AtomicBool::new(false);
    let done = AtomicBool::new(false);
    let lanes = SharedLanes {
        cursor: &cursor,
        stop: LaneStop {
            cancel,
            abandoned: &abandoned,
        },
        remote_lane_done: &done,
        local_rate,
    };
    let (mut asked, mut kinds, mut pauses) = (Vec::new(), Vec::new(), Vec::new());
    let outcome = run_remote_lane_claim_loop(
        lanes,
        &job,
        |range, _, capability| {
            let number = asked.len();
            assert!(number < 100, "the lane does not end");
            asked.push((range.first_sample(), range.samples()));
            kinds.push(capability.coordinator);
            let (accepted, end) = match reply(number) {
                Reply::Done => (range.samples(), BatchEnd::Complete),
                Reply::Failed(kept) => (kept, BatchEnd::Failed("cut off".to_owned())),
                Reply::Refused(kept) => (kept, BatchEnd::Refused("too old".to_owned())),
                Reply::Changed(coordinator, max_pixels) => {
                    let found = RemoteCapability {
                        max_pixels,
                        coordinator,
                        ..plain_capability()
                    };
                    (0, BatchEnd::BackendChanged(Box::new(found)))
                }
                Reply::Aborted => (0, BatchEnd::RemoteAborted),
                Reply::Judged(end, delivered) => {
                    let (end, accepted) = super::super::run_batch::accepted_result(
                        end(),
                        false,
                        false,
                        range.samples(),
                        delivered.min(range.samples()),
                        None,
                    );
                    (accepted, end)
                }
            };
            RemoteBatchOutcome {
                accepted,
                end,
                rate: None,
            }
        },
        |pause| {
            pauses.push(pause.as_secs());
            wait
        },
    );
    let left = drain(&cursor)
        .into_iter()
        .map(|range| (range.first_sample(), range.samples()))
        .collect();
    let notes = std::iter::from_fn(|| progress.take_note()).collect();
    Ran {
        asked,
        kinds,
        pauses,
        outcome,
        left,
        notes,
    }
}

const fn remote_only(budget: u32) -> Case {
    Case {
        budget,
        fallback: false,
        rate: 1.0,
        coordinator: false,
    }
}

#[test]
fn remote_only_sends_a_failed_range_again_and_keeps_what_was_finished() {
    let ran = scripted(
        remote_only(96),
        |number| match number {
            1 => Reply::Failed(4),
            2 => Reply::Failed(0),
            _ => Reply::Done,
        },
        true,
    );
    assert_eq!(ran.asked, [(0, 32), (32, 32), (36, 28), (36, 28), (64, 32)]);
    assert_eq!(ran.pauses, [15]);
    assert_eq!(ran.outcome.fatal, None);
    assert_eq!(ran.left, [] as [(u32, u32); 0]);
    assert_eq!(
        ran.notes,
        [
            "The coordinator failed (cut off). The samples are sent again.",
            "The coordinator failed 2 times in a row (cut off). Trying again in 15 seconds.",
        ]
    );
}

#[test]
fn remote_only_gives_up_after_five_failures_in_a_row() {
    let always = scripted(remote_only(32), |_| Reply::Failed(0), true);
    assert_eq!(always.asked.len(), 5);
    assert_eq!(always.pauses, [15, 30, 60]);
    assert_eq!(
        always.outcome.fatal.as_deref(),
        Some(
            "The coordinator failed 5 times in a row (cut off). Choose Local + Remote to let \
             this computer finish such a render."
        )
    );

    let recovering = scripted(
        remote_only(64),
        |number| {
            if number == 4 || number == 9 {
                Reply::Done
            } else {
                Reply::Failed(0)
            }
        },
        true,
    );
    assert_eq!(recovering.asked.len(), 10);
    assert_eq!(recovering.pauses, [15, 30, 60, 15, 30, 60]);
    assert_eq!(recovering.outcome.fatal, None);

    // A pause that answers `false` ends the lane without a failure of its own.
    let stopped = scripted(remote_only(32), |_| Reply::Failed(0), false);
    assert_eq!(stopped.asked.len(), 2);
    assert_eq!(stopped.outcome.fatal, None);
}

#[test]
fn a_refusal_is_not_repeated() {
    let alone = scripted(remote_only(64), |_| Reply::Refused(0), true);
    assert_eq!(alone.asked.len(), 1);
    assert_eq!(alone.pauses, [] as [u64; 0]);
    assert_eq!(
        alone.outcome.fatal.as_deref(),
        Some("The coordinator cannot render this (too old).")
    );

    let case = Case {
        fallback: true,
        ..remote_only(64)
    };
    let both = scripted(case, |_| Reply::Refused(0), true);
    assert_eq!(both.asked.len(), 1);
    assert_eq!(both.pauses, [] as [u64; 0]);
    assert_eq!(both.outcome.fatal, None);
    assert_eq!(both.left, [(0, 32), (32, 32)]);
    assert_eq!(
        both.notes,
        ["The coordinator cannot render this (too old). This computer renders the rest."]
    );
}

#[test]
fn a_held_range_is_cut_from_the_front_and_joined_again() {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let state = super::super::scene_state::scene_state_from_snapshot(&scene, 1, 1, 0.0, 0.0);
    let capability = plain_capability();
    let progress = RemoteProgress::new(1);
    let mut memory = LaneMemory::new(&RemoteLaneJob {
        capability: &capability,
        scene_state: &state,
        progress: &progress,
        width: 1,
        height: 1,
        initial_rate: 1.0,
        fallback_to_local: false,
    });
    let cursor = SampleCursor::new(100, 110);
    let range = |first, samples| SampleRange::new(first, samples).unwrap();

    memory.hold(range(4, 28));
    assert_eq!(memory.next_range(&cursor, 10), Some(range(4, 10)));
    assert_eq!(memory.held, Some(range(14, 18)));
    memory.hold(range(9, 5));
    assert_eq!(memory.held, Some(range(9, 23)));
    memory.hold(range(14, 0));
    assert_eq!(memory.held, Some(range(9, 23)));
    assert_eq!(memory.next_range(&cursor, 100), Some(range(9, 23)));
    assert_eq!(memory.held, None);
    assert_eq!(memory.next_range(&cursor, 100), Some(range(100, 10)));
    assert_eq!(memory.next_range(&cursor, 100), None);
}

#[test]
fn a_lane_that_ends_with_samples_in_hand_gives_them_back() {
    for (fallback, left) in [
        (true, vec![(4, 28), (32, 32)]),
        (false, vec![(32, 32)]),
    ] {
        let case = Case {
            fallback,
            ..remote_only(64)
        };
        let ran = scripted(case, |_| Reply::Refused(4), true);
        assert_eq!(ran.left, left, "fallback {fallback}");
    }
}

#[test]
fn a_changed_backend_is_adopted_and_the_same_samples_are_sent_again() {
    for fallback in [false, true] {
        let case = Case {
            fallback,
            ..remote_only(96)
        };
        let ran = scripted(
            case,
            |number| {
                if number == 1 {
                    Reply::Changed(true, 1 << 20)
                } else {
                    Reply::Done
                }
            },
            true,
        );
        assert_eq!(ran.asked, [(0, 32), (32, 32), (32, 32), (64, 32)]);
        assert_eq!(ran.kinds, [false, false, true, true]);
        assert!(ran.notes.is_empty() && ran.pauses.is_empty() && ran.left.is_empty());
        assert_eq!(ran.outcome.fatal, None);
        assert!(ran.outcome.capability.is_some_and(|now| now.coordinator));
        assert_eq!(ran.outcome.final_rate, None);
    }
}

#[test]
fn a_backend_that_keeps_changing_ends_the_lane() {
    let flapping = |number: usize| Reply::Changed(number.is_multiple_of(2), 1 << 20);
    let alone = scripted(remote_only(32), flapping, true);
    assert_eq!(alone.asked.len(), 7);
    assert_eq!(alone.pauses, [15, 30, 60]);
    assert_eq!(
        alone.outcome.fatal.as_deref(),
        Some(
            "The coordinator failed 5 times in a row (its workers keep changing). Choose \
             Local + Remote to let this computer finish such a render."
        )
    );

    let case = Case {
        fallback: true,
        ..remote_only(32)
    };
    let both = scripted(case, flapping, true);
    assert_eq!(both.asked.len(), 3);
    assert_eq!(both.outcome.fatal, None);
    assert_eq!(both.left, [(0, 32)]);
    assert_eq!(both.notes.len(), 1);
}

#[test]
fn a_changed_backend_that_takes_smaller_pictures_is_a_refusal() {
    for fallback in [false, true] {
        let case = Case {
            fallback,
            ..remote_only(64)
        };
        let ran = scripted(case, |_| Reply::Changed(true, 0), true);
        assert_eq!(ran.asked.len(), 1);
        let fatal = (!fallback).then_some(
            "The coordinator cannot render this (it now renders at most 0 pixels).",
        );
        assert_eq!(ran.outcome.fatal.as_deref(), fatal);
        if fallback {
            assert_eq!(ran.left, [(0, 32), (32, 32)]);
        }
        assert_eq!(ran.outcome.capability, None);
    }
}

#[test]
fn both_lanes_get_work_when_one_request_would_hold_everything() {
    for (fallback, expected) in [
        (true, &[(0_u32, 500_u32), (500, 50)][..]),
        (false, &[(0, 1000)]),
    ] {
        let case = Case {
            budget: 1000,
            fallback,
            rate: 50.0,
            coordinator: true,
        };
        let local_rate = LocalRate::default();
        let cancel = AtomicBool::new(false);
        let ran = scripted_beside(
            case,
            (&local_rate, &cancel),
            |number| {
                if number == 0 {
                    local_rate.set(450.0);
                } else {
                    cancel.store(true, Ordering::Relaxed);
                }
                Reply::Done
            },
            true,
        );
        assert!(
            ran.asked.starts_with(expected),
            "fallback {fallback}: {:?}",
            ran.asked
        );
    }
}

#[test]
fn every_note_of_the_remote_lane_uses_the_names_of_the_dialog() {
    let mut texts = Vec::new();
    let mut keep = |ran: Ran| {
        texts.extend(ran.notes);
        texts.extend(ran.outcome.fatal);
    };
    for fallback in [false, true] {
        let case = Case {
            fallback,
            ..remote_only(96)
        };
        keep(scripted(case, |_| Reply::Failed(0), true));
        keep(scripted(case, |_| Reply::Refused(0), true));
        let flapping = |number: usize| Reply::Changed(number.is_multiple_of(2), 1 << 20);
        keep(scripted(case, flapping, true));
        keep(scripted(case, |_| Reply::Aborted, true));
    }

    let failing = Case {
        fallback: true,
        ..remote_only(96)
    };
    let notes = scripted(failing, |_| Reply::Failed(0), true).notes;
    for expected in [
        "The coordinator failed (cut off). This computer renders the remaining 32 samples.",
        "The coordinator failed 2 times in a row. It gets work again in 15 seconds; this \
         computer goes on meanwhile.",
    ] {
        assert!(notes.iter().any(|note| note == expected), "{notes:?}");
    }

    let panicked = outcome_of_join(Err(Box::new("x"))).fatal;
    assert_eq!(
        panicked.as_deref(),
        Some(
            "The part of the export that talks to the coordinator stopped because of an internal \
             error."
        )
    );
    texts.extend(panicked);

    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let state = super::super::scene_state::scene_state_from_snapshot(&scene, 1, 1, 0.0, 0.0);
    let capability = plain_capability();
    for fallback in [false, true] {
        let progress = RemoteProgress::new(1);
        let job = RemoteLaneJob {
            capability: &capability,
            scene_state: &state,
            progress: &progress,
            width: 9,
            height: 9,
            initial_rate: 1.0,
            fallback_to_local: fallback,
        };
        let message = "a 9x9 picture cannot be rendered remotely: too large";
        let fatal = unsendable_frame_outcome(&job, message).fatal;
        let note = progress.take_note();
        if fallback {
            assert_eq!(
                note.as_deref(),
                Some(
                    "The coordinator cannot render this: a 9x9 picture cannot be rendered \
                     remotely: too large. This computer renders the picture alone."
                )
            );
        }
        texts.extend(fatal);
        texts.extend(note);
    }

    for text in texts {
        for retired in [
            concat!("emote ", "worker"),
            concat!("Compute", ":"),
            "the remote ",
            "chunk",
        ] {
            assert!(!text.contains(retired), "{retired}: {text}");
        }
        assert!(text.ends_with('.'), "{text}");
    }
}
