//! Translating a decoded `StreamEvent` and its `ApplyOutcome` into the `RemoteUpdate` the GUI
//! consumes, and the acceptance rule of a coordinator's one full-range frame.

use super::super::types::{Down, FailureCause, RemoteError, RemoteUpdate};
use pleochroma_net::{
    client::{Accumulator, ApplyOutcome},
    messages::{
        Backend, ErrorMsg, FrameHeader, StreamConfig, StreamEvent, TransferMode, error_codes,
    },
};

/// A coordinator's aggregate delta has no per-sample intervals on the wire. Request
/// the existing `FinalOnly` transfer so one full-range frame proves delivery without
/// inferring intervals or trying to detect duplicates from pixel values.
pub(super) struct CoordinatorFrame {
    first_sample: u32,
    samples: u32,
    pending: Option<(FrameHeader, Vec<u8>)>,
}

impl CoordinatorFrame {
    pub(super) fn for_render(
        backend: &Backend,
        config: &mut StreamConfig,
        first_sample: u32,
        samples: u32,
    ) -> Option<Self> {
        if !matches!(backend, Backend::Coordinator { .. })
            || config.transfer_mode == TransferMode::DisplayOnly
        {
            return None;
        }
        config.transfer_mode = TransferMode::FinalOnly;
        config.preview = None;
        Some(Self {
            first_sample,
            samples,
            pending: None,
        })
    }

    fn accept(
        &mut self,
        accumulator: &mut Accumulator,
        event: &StreamEvent,
        payload: Option<Vec<u8>>,
    ) -> Result<ApplyOutcome, RemoteError> {
        if event
            .request_id()
            .is_some_and(|id| Some(id) != accumulator.current_request_id())
        {
            return Ok(ApplyOutcome::StaleDropped);
        }
        match event {
            StreamEvent::Frame(header) => {
                if self.pending.is_some()
                    || header.first_sample != self.first_sample
                    || header.samples != self.samples
                {
                    return Err(RemoteError::UnverifiedCoverage(
                        "Coordinator sent an ambiguous or incomplete sample frame.",
                    ));
                }
                self.pending = Some((*header, payload.unwrap_or_default()));
                return Ok(ApplyOutcome::StaleDropped);
            }
            StreamEvent::Done(done) if !done.cancelled => {
                let Some((header, bytes)) = self
                    .pending
                    .take()
                    .filter(|_| done.stats.samples_done == self.samples)
                else {
                    return Err(RemoteError::UnverifiedCoverage(
                        "Coordinator did not acknowledge a complete sample frame.",
                    ));
                };
                apply_render_event(
                    accumulator,
                    &mut None,
                    &StreamEvent::Frame(header),
                    Some(bytes),
                )?;
            }
            StreamEvent::Done(_) | StreamEvent::Error(_) => self.pending = None,
            StreamEvent::Preview(_) | StreamEvent::DisplayFrame(_) | StreamEvent::FinalImage(_) => {
                return Ok(ApplyOutcome::StaleDropped);
            }
            _ => {}
        }
        apply_render_event(accumulator, &mut None, event, payload)
    }
}

pub(super) fn apply_render_event(
    accumulator: &mut Accumulator,
    coordinator: &mut Option<CoordinatorFrame>,
    event: &StreamEvent,
    payload: Option<Vec<u8>>,
) -> Result<ApplyOutcome, RemoteError> {
    if let Some(frame) = coordinator {
        return frame.accept(accumulator, event, payload);
    }
    accumulator
        .apply_owned(event, payload)
        .map_err(|error| RemoteError::Client(error.into()))
}

/// Translates one applied [`StreamEvent`]/[`ApplyOutcome`] pair into the
/// [`RemoteUpdate`] the GUI actually consumes -- shared by `super::one_shot::run`'s
/// inner loop and `super::persistent`'s `route_event`, so a one-shot and a persistent
/// connection report identically. `None` for [`ApplyOutcome::StaleDropped`]: a stale
/// reply is silently dropped, never surfaced as an update of any kind.
pub(super) fn to_remote_update(
    request_id: u32,
    event: &StreamEvent,
    outcome: ApplyOutcome,
) -> Option<RemoteUpdate> {
    match outcome {
        ApplyOutcome::FrameSummed { samples_done } => Some(RemoteUpdate::Frame {
            request_id,
            samples_done,
        }),
        ApplyOutcome::PreviewReplaced => Some(RemoteUpdate::Preview { request_id }),
        ApplyOutcome::Progress { samples_done } => {
            let StreamEvent::Progress(p) = event else {
                unreachable!("Progress only comes from applying a Progress event")
            };
            Some(RemoteUpdate::Progress {
                request_id,
                samples_done,
                rows_done: p.rows_done,
            })
        }
        ApplyOutcome::Preparing { done, total } => Some(RemoteUpdate::Preparing {
            request_id,
            done,
            total,
        }),
        ApplyOutcome::Done { cancelled } => Some(RemoteUpdate::Done {
            request_id,
            cancelled,
        }),
        ApplyOutcome::WorkerError => {
            let StreamEvent::Error(e) = event else {
                unreachable!("WorkerError only ever comes from applying an Error event")
            };
            Some(worker_error_update(request_id, e))
        }
        ApplyOutcome::DisplayFrameReplaced => {
            let StreamEvent::DisplayFrame(h) = event else {
                unreachable!("DisplayFrameReplaced only comes from a DisplayFrame event")
            };
            Some(RemoteUpdate::DisplayFrame {
                request_id,
                samples_done: h.samples_done,
            })
        }
        ApplyOutcome::FinalImageReceived => Some(RemoteUpdate::FinalImage { request_id }),
        ApplyOutcome::CapabilityChanged => {
            let StreamEvent::CapabilityChanged { render } = event else {
                unreachable!("CapabilityChanged only comes from a CapabilityChanged event")
            };
            Some(RemoteUpdate::CapabilityChanged {
                request_id,
                render: render.clone(),
            })
        }
        // No `PING` is ever sent, so a `PONG` is unsolicited; a stale event is dropped.
        // `NEED_ASSET` is answered by the connection loop itself before it gets here
        // (`super::asset_upload`), never surfaced as an update.
        ApplyOutcome::StaleDropped | ApplyOutcome::Pong { .. } | ApplyOutcome::NeedAsset { .. } => {
            None
        }
    }
}

/// The user-facing note for a coordinator's `ALL_WORKERS_LOST` stream error.
const ALL_WORKERS_LOST_NOTE: &str = "All remote workers were lost";

/// Translates a server `ERROR` into the terminal update the GUI acts on:
/// `UNSUPPORTED_REQUEST` (a plain worker asked for a coordinator feature) becomes
/// [`RemoteUpdate::Unsupported`] so callers fall back instead of failing;
/// `ALL_WORKERS_LOST` becomes a [`RemoteUpdate::Failed`] with a clear note (the
/// ordinary remote-failure/fallback paths then apply); anything else is `Failed` with
/// the server's own message.
pub(super) fn worker_error_update(request_id: u32, error: &ErrorMsg) -> RemoteUpdate {
    match error.code {
        error_codes::UNSUPPORTED_REQUEST => RemoteUpdate::Unsupported {
            request_id,
            message: error.message.clone(),
        },
        error_codes::ALL_WORKERS_LOST => RemoteUpdate::Failed {
            request_id,
            cause: FailureCause::Down(Down::NoCapacity),
            message: if error.message.is_empty() {
                ALL_WORKERS_LOST_NOTE.to_string()
            } else {
                format!("{ALL_WORKERS_LOST_NOTE} ({})", error.message)
            },
        },
        _ => RemoteUpdate::Failed {
            request_id,
            cause: FailureCause::Down(Down::Request),
            message: error.message.clone(),
        },
    }
}
