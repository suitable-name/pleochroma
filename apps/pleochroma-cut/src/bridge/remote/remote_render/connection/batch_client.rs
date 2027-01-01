//! A persistent connection for batched preview renders.
//!
//! [`BatchClient`] keeps one mutual-TLS connection to a worker or coordinator open for a whole
//! preview run and exchanges `BatchRenderRequest`s for finished PNGs on it.
//!
//! The caller can queue the next batch while the current one is still tracing, so the
//! worker never runs out of work. The dispatcher thread owns the client and alternates
//! [`BatchClient::poll`] with its own bookkeeping. Nothing here spawns a thread: TLS state
//! cannot be split across threads (see the parent module's docs).
//!
//! Silence is detected here: a worker heartbeats `PROGRESS` at least every 2 s while a
//! batch is unfinished, so [`BatchClient::poll`] fails with [`RemoteError::WorkerSilent`]
//! once an outstanding batch has been quiet past its deadline. Progress and wall-clock
//! limits are the dispatcher's, via [`BatchWatch`].

use super::{
    super::types::{RemoteError, RemoteStream},
    link::{Link, payload_bound},
};
use pleochroma_net::messages::{
    Backend, BatchItem, BatchRenderRequest, BatchReply, ClientMessage, EventPoll, MAX_BATCH_ITEMS,
    NetError, StreamEvent, Welcome, check_batch_fits, write_control_frame,
};
use std::time::{Duration, Instant};
pub use watch::BatchWatch;

mod watch;

/// What one decoded reply means to the dispatcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchEvent {
    /// An item was traced (its picture is being encoded).
    ItemProgress {
        batch_id: u32,
        item_id: u32,
        samples_done: u32,
    },
    /// An item's finished PNG.
    ItemDone {
        batch_id: u32,
        item_id: u32,
        samples_done: u32,
        png: Vec<u8>,
        /// Whether the picture lost light to failed crystal boundary solves.
        lost_light: bool,
    },
    /// An item that produced no picture; the rest of its batch carries on.
    ItemFailed {
        batch_id: u32,
        item_id: u32,
        reason: String,
    },
    /// A batch ended. Items of it that were never answered were cancelled.
    BatchDone { batch_id: u32, cancelled: bool },
    /// The worker's liveness heartbeat, carrying its running traced-sample and finished-row
    /// totals.
    Heartbeat { samples_done: u32, rows_done: u64 },
    /// The worker's graphics card is building its shader cache (`StreamEvent::Preparing`):
    /// no samples yet, but alive. Counts as liveness for the stall deadline.
    Preparing,
    /// A request or the connection was refused: `UNSUPPORTED_REQUEST`, a validation
    /// failure, a trace panic. `batch_id` names the batch when the error concerns one.
    Refused {
        batch_id: Option<u32>,
        code: u32,
        message: String,
    },
}

/// Turns one decoded stream event into a [`BatchEvent`]; `None` for an event a batch
/// connection has no use for (a `PONG`, a capability change).
fn to_batch_event(event: StreamEvent, payload: Option<Vec<u8>>) -> Option<BatchEvent> {
    match event {
        StreamEvent::BatchItemProgress(p) => Some(BatchEvent::ItemProgress {
            batch_id: p.request_id,
            item_id: p.item_id,
            samples_done: p.samples_done,
        }),
        StreamEvent::BatchItemDone(done) => Some(BatchEvent::ItemDone {
            batch_id: done.request_id,
            item_id: done.item_id,
            samples_done: done.samples_done,
            // An empty picture is refused where the batch's size is known (`checked_preview_png`).
            png: payload.unwrap_or_default(),
            lost_light: !done.lost.is_none(),
        }),
        StreamEvent::BatchItemFailed(failed) => Some(BatchEvent::ItemFailed {
            batch_id: failed.request_id,
            item_id: failed.item_id,
            reason: failed.reason,
        }),
        StreamEvent::BatchDone(done) => Some(BatchEvent::BatchDone {
            batch_id: done.request_id,
            cancelled: done.cancelled,
        }),
        StreamEvent::Progress(progress) => Some(BatchEvent::Heartbeat {
            samples_done: progress.samples_done,
            rows_done: progress.rows_done,
        }),
        StreamEvent::Preparing(_) => Some(BatchEvent::Preparing),
        StreamEvent::Error(error) => Some(BatchEvent::Refused {
            batch_id: error.request_id,
            code: error.code,
            message: error.message,
        }),
        _ => None,
    }
}

/// The payload carrying the zones of `items`, `None` when no item is zoned.
///
/// # Errors
///
/// [`RemoteError::ZoningUnsupported`] when an item is zoned but the server did not advertise
/// the capability (`takes_zoning == false`): nothing may be written then, the picture would
/// render as its base zone.
fn zoning_payload_for(
    takes_zoning: bool,
    batch_id: u32,
    items: &[BatchItem],
) -> Result<Option<pleochroma_net::messages::ZoningPayload>, RemoteError> {
    let payload = pleochroma_net::messages::ZoningPayload::for_batch(batch_id, items);
    if payload.is_some() && !takes_zoning {
        return Err(RemoteError::ZoningUnsupported);
    }
    Ok(payload)
}

/// The bytes of the message that carries `request`: what is measured and what is sent.
fn encode_batch(request: BatchRenderRequest) -> Result<Vec<u8>, RemoteError> {
    postcard::to_allocvec(&ClientMessage::BatchRenderRequest(Box::new(request)))
        .map_err(|error| NetError::from(error).into())
}

/// Whether a server that granted `credits` takes preview batches.
const fn takes_batches_for(credits: u16) -> bool {
    credits > 0
}

/// Whether one connection keeps a `backend` that granted `credits` busy.
const fn streams_batches_for(backend: &Backend, credits: u16) -> bool {
    takes_batches_for(credits)
        && matches!(backend, Backend::Gpu { .. } | Backend::Coordinator { .. })
}

/// One persistent batch connection; see the module docs.
pub struct BatchClient {
    link: Link,
    /// The largest picture bound of the items sent on this connection so far.
    allowed: u32,
    backend: Backend,
    next_batch_id: u32,
    /// Batches sent and not yet ended by a `BATCH_DONE` or a refusal.
    outstanding: usize,
    last_event: Instant,
    /// Whether any event arrived since the connection last went from idle to busy: the
    /// first wait gets the longer grace for a cold GPU's pipeline compile.
    seen_event: bool,
    /// Whether the server's `WELCOME` advertised the zoning capability.
    zoning: bool,
    /// The server's `WELCOME` `batch_credits`: outstanding items it accepts across this
    /// connection's batches; `0` means it takes no batches.
    credits: u16,
}

impl BatchClient {
    /// A client over `stream`, a connection whose handshake answered `welcome`.
    ///
    /// # Errors
    ///
    /// [`RemoteError::NoRenderCapacity`] for a library-only server.
    pub fn over(stream: RemoteStream, welcome: Welcome) -> Result<Self, RemoteError> {
        let zoning = welcome.zoning;
        let credits = welcome.batch_credits;
        let capability = welcome.render.ok_or(RemoteError::NoRenderCapacity)?;
        Ok(Self {
            link: Link::new(stream),
            allowed: 0,
            backend: capability.backend,
            next_batch_id: 1,
            outstanding: 0,
            last_event: Instant::now(),
            seen_event: false,
            zoning,
            credits,
        })
    }

    /// The outstanding items the server accepts across this connection's batches, from its
    /// `WELCOME` (a worker's or a coordinator's grant). `0` means it takes no batches.
    #[must_use]
    pub const fn batch_credits(&self) -> u16 {
        self.credits
    }

    /// Whether the server accepts zoned materials. A batch item whose
    /// scene has zones must not be sent to a client for which this is `false` (it would render
    /// as its base zone); [`Self::send`] refuses such a batch, and the dispatcher hands those
    /// items to the local lane first.
    #[must_use]
    pub const fn takes_zoning(&self) -> bool {
        self.zoning
    }

    /// Whether the server takes preview batches, i.e. its `WELCOME` granted credits.
    ///
    /// A plain worker and a coordinator both do; a server that grants 0 does not.
    #[must_use]
    pub const fn takes_batches(&self) -> bool {
        takes_batches_for(self.credits)
    }

    /// Whether one connection keeps the server busy: it takes batches and is a GPU worker or a
    /// coordinator (its router feeds every machine from one stream).
    #[must_use]
    pub const fn streams_batches(&self) -> bool {
        streams_batches_for(&self.backend, self.credits)
    }

    /// Sends `items` as one batch and returns its id.
    ///
    /// # Errors
    ///
    /// [`RemoteError::RequestRefused`] when `items` is empty, has more than
    /// `MAX_BATCH_ITEMS`, or encodes to more than
    /// [`MAX_BATCH_REQUEST_BYTES`](pleochroma_net::messages::MAX_BATCH_REQUEST_BYTES), and
    /// [`RemoteError::ZoningUnsupported`] for a zoned item on a server without the
    /// capability. Nothing is written then and the connection can be used further.
    /// [`RemoteError::Client`] when encoding or writing fails.
    pub fn send(&mut self, items: Vec<BatchItem>) -> Result<u32, RemoteError> {
        let batch_id = self.next_batch_id;
        let request = BatchRenderRequest {
            request_id: batch_id,
            reply: BatchReply::FinalPng,
            items,
        };
        if request.items.is_empty() || request.items.len() > MAX_BATCH_ITEMS {
            return Err(RemoteError::RequestRefused(format!(
                "a batch needs 1 to {MAX_BATCH_ITEMS} items (got {})",
                request.items.len()
            )));
        }
        // The zones of the zoned items go first (they are `serde(skip)` in
        // the scene); a server without the capability gets no zoned item at all.
        let zones = zoning_payload_for(self.zoning, batch_id, &request.items)?;
        let count = request.items.len();
        let largest = request
            .items
            .iter()
            .map(|item| payload_bound(item.width, item.height))
            .fold(self.allowed, u32::max);
        // A request over the limit would cost the connection: the server refuses the frame.
        // The builder keeps out an item that alone is too large and trims the rest, so this is
        // the last line: the check on the bytes that are sent, before anything is written.
        let bytes = encode_batch(request)?;
        check_batch_fits(bytes.len(), count).map_err(RemoteError::RequestRefused)?;
        self.allowed = largest;
        self.link.allow(self.allowed);
        if let Some(payload) = zones {
            pleochroma_net::messages::write_zoning_payload(self.link.stream(), &payload)?;
        }
        write_control_frame(self.link.stream(), &bytes)?;
        self.next_batch_id = self.next_batch_id.wrapping_add(1).max(1);
        if self.outstanding == 0 {
            // Idle to busy: the silence clock starts at the send.
            self.last_event = Instant::now();
            self.seen_event = false;
        }
        self.outstanding += 1;
        Ok(batch_id)
    }

    /// Asks the worker to stop `batch_id` (best effort; the batch still ends with a
    /// `BATCH_DONE`).
    ///
    /// # Errors
    ///
    /// [`RemoteError::Client`] when writing fails.
    pub fn cancel(&mut self, batch_id: u32) -> Result<(), RemoteError> {
        pleochroma_net::client::send_cancel(self.link.stream(), batch_id)?;
        Ok(())
    }

    /// Batches sent and not yet ended.
    #[must_use]
    pub const fn outstanding(&self) -> usize {
        self.outstanding
    }

    /// Waits up to `timeout` for the next event. `Ok(None)` is "nothing relevant yet". A zero
    /// `timeout` takes what is there.
    ///
    /// # Errors
    ///
    /// A transport error, or [`RemoteError::WorkerSilent`] once an outstanding batch has
    /// gone quiet past the liveness deadline (30 s before the first event after the
    /// connection became busy, 8 s after).
    pub fn poll(&mut self, timeout: Duration) -> Result<Option<BatchEvent>, RemoteError> {
        match self.link.poll(timeout)? {
            EventPoll::Event(event, payload) => {
                self.last_event = Instant::now();
                self.seen_event = true;
                let mapped = to_batch_event(event, payload);
                if let Some(
                    BatchEvent::BatchDone { .. }
                    | BatchEvent::Refused {
                        batch_id: Some(_), ..
                    },
                ) = &mapped
                {
                    self.outstanding = self.outstanding.saturating_sub(1);
                }
                Ok(mapped)
            }
            EventPoll::Reading => {
                // A picture on its way is a sign of life.
                if self.link.mid_payload() {
                    self.last_event = Instant::now();
                    self.seen_event = true;
                }
                Ok(None)
            }
            EventPoll::Quiet => {
                if self.outstanding > 0 {
                    let deadline =
                        super::liveness_deadline(self.seen_event, super::LIVENESS_TIMEOUT);
                    let silent = self.last_event.elapsed();
                    if silent > deadline {
                        return Err(RemoteError::WorkerSilent(silent));
                    }
                }
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod send_tests;

#[cfg(test)]
mod tests {
    use super::{send_tests::batch_item, watch::batch_wall, *};
    use crate::bridge::preview_wait::{PREVIEW_REMOTE_MAX_WALL, RemoteShortfall};
    use pleochroma_net::messages::{
        BatchDone, BatchItemDoneHeader, BatchItemFailed, BatchItemProgress, ErrorMsg, Progress,
    };

    #[test]
    fn replies_map_to_dispatcher_events() {
        let png = vec![1, 2, 3];
        assert_eq!(
            to_batch_event(
                StreamEvent::BatchItemDone(BatchItemDoneHeader {
                    request_id: 4,
                    item_id: 2,
                    samples_done: 64,
                    payload_len: 3,
                    lost: pleochroma_net::messages::LostLight {
                        solves: 2,
                        pixels: 1,
                    },
                }),
                Some(png.clone())
            ),
            Some(BatchEvent::ItemDone {
                batch_id: 4,
                item_id: 2,
                samples_done: 64,
                png,
                lost_light: true,
            })
        );
        assert_eq!(
            to_batch_event(
                StreamEvent::BatchItemProgress(BatchItemProgress {
                    request_id: 4,
                    item_id: 2,
                    samples_done: 64
                }),
                None
            ),
            Some(BatchEvent::ItemProgress {
                batch_id: 4,
                item_id: 2,
                samples_done: 64
            })
        );
        assert!(matches!(
            to_batch_event(
                StreamEvent::BatchItemFailed(BatchItemFailed {
                    request_id: 4,
                    item_id: 3,
                    reason: "x".into()
                }),
                None
            ),
            Some(BatchEvent::ItemFailed { item_id: 3, .. })
        ));
        assert_eq!(
            to_batch_event(
                StreamEvent::BatchDone(BatchDone {
                    request_id: 4,
                    cancelled: true
                }),
                None
            ),
            Some(BatchEvent::BatchDone {
                batch_id: 4,
                cancelled: true
            })
        );
        assert_eq!(
            to_batch_event(
                StreamEvent::Progress(Progress {
                    request_id: 4,
                    samples_done: 9,
                    rows_done: 4,
                }),
                None
            ),
            Some(BatchEvent::Heartbeat {
                samples_done: 9,
                rows_done: 4
            })
        );
        assert!(matches!(
            to_batch_event(
                StreamEvent::Error(ErrorMsg {
                    code: 2,
                    message: "no".into(),
                    request_id: Some(4)
                }),
                None
            ),
            Some(BatchEvent::Refused {
                batch_id: Some(4),
                code: 2,
                ..
            })
        ));
        assert_eq!(to_batch_event(StreamEvent::Pong { nonce: 1 }, None), None);
    }

    #[test]
    fn a_capability_change_between_batches_is_ignored() {
        // A coordinator may send it on a lingering batch connection; `poll` returns the
        // `None` as "nothing relevant yet", never as an error.
        assert_eq!(
            to_batch_event(StreamEvent::CapabilityChanged { render: None }, None),
            None
        );
    }

    fn coordinator() -> Backend {
        Backend::Coordinator {
            workers: 2,
            threads: 8,
            gpus: 1,
        }
    }

    fn gpu() -> Backend {
        Backend::Gpu {
            adapter: "test".to_owned(),
        }
    }

    #[test]
    fn takes_batches_follows_the_granted_credits() {
        // `BatchClient::takes_batches` and `streams_batches` delegate to these helpers.
        assert!(takes_batches_for(12));
        assert!(streams_batches_for(&coordinator(), 12));
        assert!(!takes_batches_for(0));
        assert!(!streams_batches_for(&gpu(), 0));
    }

    #[test]
    fn streams_batches_for_a_gpu_worker_and_a_coordinator_not_a_cpu_worker() {
        assert!(streams_batches_for(&gpu(), 8));
        assert!(streams_batches_for(&coordinator(), 8));
        assert!(!streams_batches_for(&Backend::Cpu { threads: 16 }, 8));
        assert!(!streams_batches_for(&coordinator(), 0));
    }

    #[test]
    fn the_wall_allowance_scales_with_the_item_count() {
        assert_eq!(batch_wall(1), PREVIEW_REMOTE_MAX_WALL);
        assert_eq!(batch_wall(10), PREVIEW_REMOTE_MAX_WALL * 10);
        assert_eq!(batch_wall(0), PREVIEW_REMOTE_MAX_WALL);
    }

    #[test]
    fn a_repeated_heartbeat_does_not_count_as_progress_but_a_grown_total_does() {
        let t0 = Instant::now();
        let secs = Duration::from_secs;
        let mut watch = BatchWatch::new(t0, 10);
        watch.heartbeat(5, 0, t0 + secs(30));
        watch.heartbeat(5, 0, t0 + secs(80));
        // 80 s in, progress last advanced at 30 s: 50 s stalled, still within 60 s.
        assert_eq!(watch.verdict(t0 + secs(80)), None);
        assert!(matches!(
            watch.verdict(t0 + secs(91)),
            Some(RemoteShortfall::Stalled { .. })
        ));
        watch.item_event(t0 + secs(91));
        assert_eq!(watch.verdict(t0 + secs(100)), None);
    }

    #[test]
    fn a_heartbeat_whose_rows_grew_counts_as_progress_and_a_repeated_one_does_not() {
        let t0 = Instant::now();
        let secs = Duration::from_secs;
        let mut watch = BatchWatch::new(t0, 1);
        for n in 1..=100_u64 {
            watch.heartbeat(5, n, t0 + secs(2 * n));
        }
        assert_eq!(watch.verdict(t0 + secs(200)), None);
        // The same report every 2 s for 61 s more.
        for n in 101..=130_u64 {
            watch.heartbeat(5, 100, t0 + secs(2 * n));
        }
        assert_eq!(watch.verdict(t0 + secs(260)), None);
        assert_eq!(
            watch.verdict(t0 + secs(261)),
            Some(RemoteShortfall::Stalled {
                samples_done: 5,
                stalled_for: secs(61),
            })
        );
    }

    #[test]
    fn the_next_front_batch_gets_a_fresh_wall_clock() {
        let t0 = Instant::now();
        let secs = Duration::from_secs;
        let mut watch = BatchWatch::new(t0, 1);
        watch.item_event(t0 + secs(290));
        assert!(matches!(
            watch.verdict(t0 + secs(301)),
            Some(RemoteShortfall::WallClock { .. })
        ));
        watch.next_front(t0 + secs(290), 1);
        assert_eq!(watch.verdict(t0 + secs(301)), None);
    }

    #[test]
    fn preparing_time_does_not_use_up_a_batchs_wall_allowance() {
        let t0 = Instant::now();
        let secs = Duration::from_secs;
        let mut watch = BatchWatch::new(t0, 1);
        for tick in 1..=200_u64 {
            watch.preparing(t0 + secs(tick * 2));
        }
        watch.item_event(t0 + secs(402));
        // 450 s in, 400 s of it preparing: well within the 300 s allowance.
        assert_eq!(watch.verdict(t0 + secs(450)), None);
        assert!(matches!(
            watch.verdict(t0 + secs(402 + 301)),
            Some(RemoteShortfall::WallClock { .. })
        ));
    }

    #[test]
    fn a_batch_worker_stuck_preparing_still_ends() {
        let t0 = Instant::now();
        let secs = Duration::from_secs;
        let mut watch = BatchWatch::new(t0, 1);
        let mut tick = 0;
        while tick < 1210 {
            tick += 2;
            watch.preparing(t0 + secs(tick));
        }
        assert!(matches!(
            watch.verdict(t0 + secs(tick)),
            Some(RemoteShortfall::PreparingStuck { .. })
        ));
    }

    #[test]
    fn a_batch_ignores_preparing_after_its_first_picture() {
        let t0 = Instant::now();
        let secs = Duration::from_secs;
        for by_heartbeat in [false, true] {
            let mut watch = BatchWatch::new(t0, 1);
            if by_heartbeat {
                watch.heartbeat(5, 0, t0 + secs(10));
            } else {
                watch.item_event(t0 + secs(10));
            }
            let samples_done = if by_heartbeat { 5 } else { 0 };
            let stalled = Some(RemoteShortfall::Stalled {
                samples_done,
                stalled_for: secs(61),
            });
            watch.preparing(t0 + secs(60));
            assert_eq!(watch.verdict(t0 + secs(70)), None);
            assert_eq!(watch.verdict(t0 + secs(71)), stalled);
            // The next batch prepares anew.
            watch.next_front(t0 + secs(80), 1);
            watch.preparing(t0 + secs(130));
            assert_eq!(watch.verdict(t0 + secs(190)), None);
            assert_eq!(watch.verdict(t0 + secs(191)), stalled);
        }
    }

    /// A zoned batch is refused before anything is written when the server
    /// lacks the capability, and passes (with its payload) when it has it.
    #[test]
    fn a_zoned_batch_is_refused_for_a_server_without_the_capability() {
        use pleochroma::optics::{
            absorption::AbsorptionTensor,
            materials::GemMaterial,
            zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
        };
        let item = |zoned: bool| {
            let mut material = GemMaterial::diamond();
            if zoned {
                let mut zones = ZonedAbsorption::new(ZoneAbsorption::per_mm(
                    AbsorptionTensor::isotropic(vec![]),
                ));
                zones.zones.push(Zone {
                    shape: ZoneShape::HalfSpace {
                        normal: glam::DVec3::X,
                        offset: 0.0,
                    },
                    absorption: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![])),
                });
                material = material.with_zoning(zones);
            }
            batch_item(material)
        };
        let zoned = vec![item(true)];
        assert!(matches!(
            zoning_payload_for(false, 1, &zoned),
            Err(RemoteError::ZoningUnsupported)
        ));
        assert!(zoning_payload_for(true, 1, &zoned).unwrap().is_some());
        // An unzoned batch needs no capability and has no payload.
        assert!(
            zoning_payload_for(false, 1, &[item(false)])
                .unwrap()
                .is_none()
        );
    }

    /// A Ray-Traced zoned batch needs the capability like a Path-Traced one.
    #[test]
    fn a_ray_traced_zoned_batch_is_refused_for_a_server_without_the_capability() {
        use pleochroma::{
            optics::materials::{GemMaterial, ametrine_zoning},
            renderer::engine::{EngineSpec, RayOptions, RenderEngine},
        };
        let mut item = batch_item(GemMaterial::diamond().with_zoning(ametrine_zoning()));
        item.scene.engine = EngineSpec {
            engine: RenderEngine::RayTraced,
            ray: RayOptions {
                aa_taps: 4,
                fire: false,
            },
        };
        let items = vec![item];
        assert!(matches!(
            zoning_payload_for(false, 1, &items),
            Err(RemoteError::ZoningUnsupported)
        ));
        assert!(zoning_payload_for(true, 1, &items).unwrap().is_some());
    }
}
