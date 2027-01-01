//! [`run_remote_batch`]: dispatching one `RenderRequest` to the coordinator, with the
//! export-side liveness and cancellation timeouts.
//!
//! # Timeouts and liveness
//!
//! The lane does nothing but wait, so a message is handled as soon as it arrives. The deadlines
//! are those of [`ReplyWatch`]. Bytes of a picture or an upload that move are a sign of life
//! (`ExportDispatch::last_transfer`), so a slow line is not silence.

use super::super::{
    capability::RemoteCapability,
    rate::remote_request_rate,
    reply_watch::{Overdue, ReplyWatch, is_sign_of_life},
};
use crate::{
    bridge::{
        export_thread::batch::LaneStop,
        remote::remote_render::{self, ExportDispatch, RemoteRenderRequest, RemoteUpdate},
    },
    settings::WorkerSettings,
};
use pleochroma_net::{SceneState, client::Accumulator, messages::RenderCapability};
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

/// The next request id. Consecutive chunks reuse one parked socket, so ids must differ to tell
/// a late reply to the previous chunk from the current one.
static NEXT_REQUEST_ID: AtomicU32 = AtomicU32::new(1);

/// The first and latest progress reports of one dispatch, which bound a plain worker's rate
/// (see [`remote_request_rate`]).
#[derive(Debug, Default)]
pub(super) struct ProgressSpan {
    /// When the first report with `samples_done > 0` arrived, and what it said.
    first: Option<(Instant, u32)>,
    /// When the latest report that ADVANCED `samples_done` arrived, and what it said.
    last: Option<(Instant, u32)>,
}

impl ProgressSpan {
    /// Records a `Frame`/`Progress` report of `samples_done` that arrived at `at`. A
    /// report that does not raise `samples_done` above the latest one recorded (a repeat,
    /// or a heartbeat with nothing new) changes nothing.
    pub(super) fn note(&mut self, at: Instant, samples_done: u32) {
        let latest = self.last.map_or(0, |(_, samples)| samples);
        if samples_done <= latest {
            return;
        }
        if self.first.is_none() {
            self.first = Some((at, samples_done));
        }
        self.last = Some((at, samples_done));
    }

    /// The samples gained and the time elapsed between the first and the latest
    /// recorded report; `None` until two reports with different `samples_done` have
    /// been seen.
    pub(super) fn advance(&self) -> Option<(u32, Duration)> {
        let (first_at, first_samples) = self.first?;
        let (last_at, last_samples) = self.last?;
        if last_samples <= first_samples {
            return None;
        }
        Some((
            last_samples - first_samples,
            last_at.saturating_duration_since(first_at),
        ))
    }
}

/// An export request can end independently of either side's delivered sample count.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::bridge::export_thread) enum BatchEnd {
    Complete,
    /// This side stopped the request: the user cancelled, or the other lane failed the render.
    UserCancelled,
    RemoteAborted,
    Failed(String),
    /// The coordinator cannot do this request, now or later.
    Refused(String),
    /// The coordinator is of another kind than the caller believed; nothing was sent.
    BackendChanged(Box<RemoteCapability>),
}

pub(in crate::bridge::export_thread) struct RemoteBatchOutcome {
    /// A verified prefix for a plain worker, or the whole acknowledged coordinator chunk.
    pub(in crate::bridge::export_thread) accepted: u32,
    pub(in crate::bridge::export_thread) end: BatchEnd,
    pub(in crate::bridge::export_thread) rate: Option<f64>,
}

const UPDATE_POLL: Duration = Duration::from_millis(100);

/// Runs one export chunk and seals its accumulator before the lane can merge or retry it.
pub(in crate::bridge::export_thread) fn run_remote_batch(
    capability: &RemoteCapability,
    scene: SceneState,
    (first_sample, samples): (u32, u32),
    (width, height): (u32, u32),
    accumulator: &Arc<Mutex<Accumulator>>,
    stop: LaneStop<'_>,
    on_running: &dyn Fn(u32),
) -> RemoteBatchOutcome {
    let dispatch = Arc::new(ExportDispatch::new(capability.coordinator));
    let (tx, rx) = mpsc::channel::<RemoteUpdate>();
    let started = Instant::now();
    let request_id = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
    // A request that fails before it is sent must not find the picture of the one before.
    accumulator
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .begin_request(request_id);
    let handle = remote_render::spawn_export_render(
        RemoteRenderRequest {
            worker: capability.worker.clone(),
            request_id,
            scene: Arc::new(scene),
            first_sample,
            samples,
            width,
            height,
            intent: pleochroma_net::messages::RequestIntent::Batch,
            display_only: false,
        },
        Arc::clone(accumulator),
        Arc::clone(&dispatch),
        move |update| {
            let _ = tx.send(update);
        },
    );

    let mut watch = BatchWatch::new(started);
    let end = loop {
        if stop.raised() && watch.reply.cancel_once(Instant::now()) {
            handle.cancel();
        }
        let update = match rx.recv_timeout(UPDATE_POLL) {
            Ok(update) => {
                if let Some(running) = running_samples(&update, samples) {
                    on_running(running);
                }
                Some(update)
            }
            Err(RecvTimeoutError::Disconnected) => {
                break BatchEnd::Failed(
                    "the connection to the coordinator ended unexpectedly".to_string(),
                );
            }
            Err(RecvTimeoutError::Timeout) => None,
        };
        let (sent, moved) = (dispatch.dispatched_at(), dispatch.last_transfer());
        if let Some(end) = watch.step(update, sent, moved, Instant::now()) {
            break end;
        }
    };
    let found = dispatch.take_found();
    let end = judged(end, dispatch.refused(), found, &capability.worker);
    let outcome = dispatch.seal(accumulator, |acc| {
        let cancelled = stop.raised() || watch.reply.cancelled();
        let delivered = acc.samples_done();
        let acknowledged = acc.done_stats().map(|stats| stats.samples_done);
        let (end, accepted) = accepted_result(
            end,
            cancelled,
            capability.coordinator,
            samples,
            delivered,
            acknowledged,
        );
        let rate = (end == BatchEnd::Complete)
            .then(|| {
                remote_request_rate(
                    capability.coordinator,
                    accepted,
                    started.elapsed(),
                    watch.span.advance(),
                )
            })
            .flatten();
        RemoteBatchOutcome {
            accepted,
            end,
            rate,
        }
    });
    drop(handle);
    outcome
}

/// What a failed request means: a greeting of another kind is a changed backend, and a failure
/// the connection knows to be final is a refusal.
fn judged(
    end: BatchEnd,
    refused: bool,
    found: Option<(RenderCapability, bool)>,
    worker: &WorkerSettings,
) -> BatchEnd {
    let BatchEnd::Failed(message) = end else {
        return end;
    };
    if let Some((render, zoning)) = found {
        let capability = RemoteCapability::from_render(worker.clone(), &render, zoning);
        return BatchEnd::BackendChanged(Box::new(capability));
    }
    if refused {
        BatchEnd::Refused(message)
    } else {
        BatchEnd::Failed(message)
    }
}

/// What a heartbeat says about a chunk of `samples`: never more than the chunk has.
fn running_samples(update: &RemoteUpdate, samples: u32) -> Option<u32> {
    match update {
        RemoteUpdate::Progress { samples_done, .. } => Some((*samples_done).min(samples)),
        _ => None,
    }
}

struct BatchWatch {
    reply: ReplyWatch,
    span: ProgressSpan,
}

impl BatchWatch {
    fn new(started: Instant) -> Self {
        Self {
            reply: ReplyWatch::new(started),
            span: ProgressSpan::default(),
        }
    }

    /// One pass of the wait: the message first, then the deadlines. A message that arrives in
    /// the slice in which a deadline ends still counts.
    fn step(
        &mut self,
        update: Option<RemoteUpdate>,
        dispatched_at: Option<Instant>,
        last_transfer: Option<Instant>,
        now: Instant,
    ) -> Option<BatchEnd> {
        if let Some(end) = update.and_then(|update| self.observe(update, now)) {
            return Some(end);
        }
        self.expired(dispatched_at, last_transfer, now)
    }

    fn expired(
        &self,
        dispatched_at: Option<Instant>,
        last_transfer: Option<Instant>,
        now: Instant,
    ) -> Option<BatchEnd> {
        self.reply
            .overdue(dispatched_at, last_transfer, now)
            .map(|overdue| match overdue {
                Overdue::CancelUnanswered => BatchEnd::UserCancelled,
                Overdue::NotSent(waited) => BatchEnd::Failed(format!(
                    "the request could not be sent within {waited:.0?}"
                )),
                Overdue::Silent(silent) => {
                    BatchEnd::Failed(format!("no answer for {silent:.0?}"))
                }
            })
    }

    fn observe(&mut self, update: RemoteUpdate, now: Instant) -> Option<BatchEnd> {
        if is_sign_of_life(&update) {
            self.reply.sign_of_life(now);
        }
        match update {
            RemoteUpdate::Done {
                cancelled: true, ..
            } => Some(BatchEnd::RemoteAborted),
            RemoteUpdate::Done {
                cancelled: false, ..
            } => Some(BatchEnd::Complete),
            RemoteUpdate::Failed { message, .. } => Some(BatchEnd::Failed(message)),
            RemoteUpdate::Unsupported { message, .. } => Some(BatchEnd::Refused(message)),
            RemoteUpdate::Frame { samples_done, .. }
            | RemoteUpdate::Progress { samples_done, .. } => {
                self.span.note(now, samples_done);
                None
            }
            _ => None,
        }
    }
}

pub(super) fn accepted_result(
    end: BatchEnd,
    user_cancelled: bool,
    coordinator: bool,
    samples: u32,
    delivered: u32,
    acknowledged: Option<u32>,
) -> (BatchEnd, u32) {
    if user_cancelled {
        return (BatchEnd::UserCancelled, 0);
    }
    if end == BatchEnd::Complete && delivered == samples && acknowledged == Some(samples) {
        return (BatchEnd::Complete, samples);
    }
    let end = if end == BatchEnd::Complete {
        BatchEnd::Failed(format!(
            "it delivered {delivered} of {samples} samples and did not confirm them"
        ))
    } else {
        end
    };
    // A part of a plain worker's chunk is a verified prefix and is kept. A full chunk without
    // its confirmation is not: the confirmation is what says that it is complete.
    let accepted = if coordinator || delivered >= samples {
        0
    } else {
        delivered
    };
    (end, accepted)
}

#[cfg(test)]
mod tests {
    use super::{
        super::super::{reply_watch::liveness_deadline, test_updates},
        *,
    };
    use pleochroma_dispatch::SampleRange;

    #[test]
    fn cancellation_owner_determines_outcome_at_every_delivery_count() {
        let range = SampleRange::new(33, 8).unwrap();
        for coordinator in [false, true] {
            for delivered in [0, 4, 8] {
                let (end, count) = accepted_result(
                    BatchEnd::RemoteAborted,
                    false,
                    coordinator,
                    8,
                    delivered,
                    Some(delivered),
                );
                assert_eq!(end, BatchEnd::RemoteAborted);
                assert_eq!(
                    count,
                    if coordinator || delivered == 8 {
                        0
                    } else {
                        delivered
                    }
                );
                let missing = range.after_prefix(count);
                assert_eq!(missing.first_sample(), 33 + count);
                assert_eq!(missing.samples(), 8 - count);

                for terminal in [BatchEnd::RemoteAborted, BatchEnd::Complete] {
                    let result =
                        accepted_result(terminal, true, coordinator, 8, delivered, Some(delivered));
                    assert_eq!(result, (BatchEnd::UserCancelled, 0));
                }
            }
        }
    }

    #[test]
    fn a_full_chunk_requires_the_matching_successful_acknowledgement() {
        for coordinator in [false, true] {
            assert_eq!(
                accepted_result(BatchEnd::Complete, false, coordinator, 8, 8, Some(8)),
                (BatchEnd::Complete, 8),
            );
            for (delivered, acknowledged) in [(0, Some(8)), (4, Some(4)), (8, Some(4)), (8, None)] {
                let (end, accepted) = accepted_result(
                    BatchEnd::Complete,
                    false,
                    coordinator,
                    8,
                    delivered,
                    acknowledged,
                );
                assert!(matches!(end, BatchEnd::Failed(_)));
                assert_eq!(
                    accepted,
                    if coordinator || delivered == 8 {
                        0
                    } else {
                        delivered
                    }
                );
            }
        }
    }

    #[test]
    fn a_closing_message_beats_the_deadline_of_the_same_pass() {
        let sent = Instant::now();
        let late = sent + liveness_deadline(false);
        let step = |update: Option<RemoteUpdate>, now: Instant| {
            BatchWatch::new(sent).step(update, Some(sent), None, now)
        };

        let done = RemoteUpdate::Done {
            request_id: 1,
            cancelled: false,
        };
        assert_eq!(step(Some(done), late), Some(BatchEnd::Complete));
        let progress = RemoteUpdate::Progress {
            request_id: 1,
            samples_done: 1,
            rows_done: 0,
        };
        assert_eq!(step(Some(progress), late), None);
        let changed = RemoteUpdate::CapabilityChanged {
            request_id: 1,
            render: None,
        };
        assert!(matches!(
            step(Some(changed), late),
            Some(BatchEnd::Failed(_))
        ));
        assert!(matches!(step(None, late), Some(BatchEnd::Failed(_))));
        let just_before = late.checked_sub(Duration::from_millis(1)).unwrap();
        assert_eq!(step(None, just_before), None);
    }

    #[test]
    fn a_final_failure_is_a_refusal() {
        let worker = WorkerSettings::default();
        let failed = || BatchEnd::Failed("x".to_owned());
        assert_eq!(
            judged(failed(), true, None, &worker),
            BatchEnd::Refused("x".to_owned())
        );
        assert_eq!(judged(failed(), false, None, &worker), failed());
        assert_eq!(
            judged(BatchEnd::Complete, true, None, &worker),
            BatchEnd::Complete
        );
        assert_eq!(
            judged(BatchEnd::UserCancelled, true, None, &worker),
            BatchEnd::UserCancelled
        );
        let now = Instant::now();
        let unsupported = RemoteUpdate::Unsupported {
            request_id: 1,
            message: "x".to_owned(),
        };
        assert_eq!(
            BatchWatch::new(now).observe(unsupported, now),
            Some(BatchEnd::Refused("x".to_owned()))
        );
    }

    #[test]
    fn a_mismatched_greeting_becomes_a_capability() {
        let worker = WorkerSettings::default();
        let found = || {
            let render = RenderCapability {
                backend: pleochroma_net::messages::Backend::Coordinator {
                    workers: 1,
                    threads: 8,
                    gpus: 0,
                },
                max_pixels: 9,
                min_cadence_ms: 100,
                hdr: true,
            };
            Some((render, true))
        };
        for refused in [false, true] {
            let end = judged(BatchEnd::Failed("x".to_owned()), refused, found(), &worker);
            let BatchEnd::BackendChanged(changed) = end else {
                panic!("a changed backend, got {end:?}");
            };
            assert!(changed.coordinator && changed.hdr && changed.zoning);
            assert_eq!(changed.max_pixels, 9);
        }
        assert_eq!(
            judged(BatchEnd::Complete, false, found(), &worker),
            BatchEnd::Complete
        );
    }

    #[test]
    fn transport_setup_cannot_consume_the_render_response_grace() {
        let start = Instant::now();
        let mut watch = BatchWatch::new(start);
        let connected = start + Duration::from_secs(10);
        let sent = connected + Duration::from_secs(15);
        assert!(watch.expired(None, None, sent).is_none());
        watch.observe(test_updates::connected(1), connected);
        let reply = sent + Duration::from_secs(10);
        assert!(watch.expired(Some(sent), None, reply).is_none());
        watch.observe(
            RemoteUpdate::Progress {
                request_id: 1,
                samples_done: 0,
                rows_done: 0,
            },
            reply,
        );
        assert!(matches!(
            watch.expired(Some(sent), None, reply + liveness_deadline(true)),
            Some(BatchEnd::Failed(_))
        ));
        assert!(watch.reply.cancel_once(reply));
        assert_eq!(
            watch.expired(Some(sent), None, reply + Duration::from_secs(10)),
            Some(BatchEnd::UserCancelled)
        );
    }

    #[test]
    fn a_heartbeat_reaches_the_shown_count() {
        let progress = |samples_done| RemoteUpdate::Progress {
            request_id: 1,
            samples_done,
            rows_done: 0,
        };
        for (update, expected) in [
            (progress(0), Some(0)),
            (progress(4499), Some(4499)),
            (progress(4500), Some(4500)),
            (progress(5000), Some(4500)),
            (
                RemoteUpdate::Frame {
                    request_id: 1,
                    samples_done: 4500,
                },
                None,
            ),
            (
                RemoteUpdate::Preparing {
                    request_id: 1,
                    done: 0,
                    total: 0,
                },
                None,
            ),
        ] {
            assert_eq!(running_samples(&update, 4500), expected, "{update:?}");
        }
    }

    #[test]
    fn the_reasons_of_a_failed_request_are_clauses() {
        let start = Instant::now();
        let failed = |text: &str| Some(BatchEnd::Failed(text.to_owned()));
        let watch = BatchWatch::new(start);
        assert_eq!(
            watch.expired(None, None, start + Duration::from_secs(45)),
            failed("the request could not be sent within 45s")
        );
        assert_eq!(
            watch.expired(Some(start), None, start + Duration::from_secs(30)),
            failed("no answer for 30s")
        );
        let (end, _) = accepted_result(BatchEnd::Complete, false, false, 8, 4, Some(4));
        assert_eq!(
            Some(end),
            failed("it delivered 4 of 8 samples and did not confirm them")
        );
    }
}
