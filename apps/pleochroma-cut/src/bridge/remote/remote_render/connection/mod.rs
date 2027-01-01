//! The two connection lifecycles, one-shot and persistent.
//!
//! [`one_shot::spawn_remote_render`] and [`persistent::spawn_remote_connection`] share
//! [`handshake::connect_and_handshake`] and the piece-by-piece reply reader in
//! [`link`]. The parent module's docs explain why one thread owns the stream.
//!
//! The timeouts and the socket-free decisions built on them ([`liveness_deadline`],
//! [`check_liveness`], [`route_event`]) live here because both lifecycles share them, and
//! so that [`tests`] can run them without a live connection.

mod asset_upload;
mod batch_client;
mod handshake;
mod link;
mod one_shot;
mod payload_setting;
mod persistent;
mod pool;
mod stream_io;
#[cfg(test)]
mod tests;

pub use batch_client::{BatchClient, BatchEvent, BatchWatch};
pub use handshake::{
    Answer, connect_and_handshake, connect_interruptible, test_connection, verify_announced,
};
pub use one_shot::spawn_remote_render;
pub(in crate::bridge) use one_shot::{
    ExportDispatch, spawn_export_render, spawn_final_image_request,
};
pub use payload_setting::set_payload_choice;
pub use persistent::spawn_remote_connection;
pub use pool::close_idle as close_idle_connections;

use super::types::{Down, FailureCause, RemoteError, RemoteUpdate};
use asset_upload::AssetAsk;
use pleochroma_net::{
    SceneState,
    client::{Accumulator, ApplyOutcome},
    messages::{RenderCapability, StreamEvent, Welcome},
};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use stream_io::{CoordinatorFrame, apply_render_event, to_remote_update};

/// The request whose replies the persistent connection may still apply and report.
struct CurrentRequest {
    request_id: u32,
    accumulator: Arc<Mutex<Accumulator>>,
    on_update: Box<dyn FnMut(RemoteUpdate) + Send>,
    coordinator_frame: Option<CoordinatorFrame>,
    cancel_requested: bool,
    /// The HDR map the coordinator may still ask for.
    asset: AssetAsk,
}

/// Whether the server behind `welcome` can render `scene`: it renders, takes the size, the HDR
/// map and the color zones. Both loops ask before a render request is sent.
fn check_capability<'a>(
    welcome: &'a Welcome,
    scene: &SceneState,
) -> Result<&'a RenderCapability, RemoteError> {
    let capability = welcome
        .render
        .as_ref()
        .ok_or(RemoteError::NoRenderCapacity)?;
    let (width, height) = (scene.width, scene.height);
    if u64::from(width) * u64::from(height) > u64::from(capability.max_pixels) {
        return Err(RemoteError::PictureTooLarge { width, height });
    }
    if scene.hdr().is_some() && !capability.hdr {
        return Err(RemoteError::HdrUnsupported);
    }
    if crate::bridge::remote::zoned_scene_refusal(
        scene.material.zoning.is_some(),
        welcome.zoning,
    )
    .is_err()
    {
        return Err(RemoteError::ZoningUnsupported);
    }
    Ok(capability)
}

/// How long one read waits where no watcher runs (preview batches, a refused thread), before
/// the loop looks at its commands again. A trade-off between responsiveness and CPU use, not
/// a protocol requirement.
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// How often a dial asks whether it is still wanted, while a lookup, a connect or a
/// handshake waits.
const DIAL_CHECK: Duration = Duration::from_millis(100);

/// How long the lookup of a coordinator's name may take.
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);

/// # Timeouts and liveness
///
/// Every blocking step has a deadline.
///
/// Without one, a worker that stopped responding after accepting a request (crashed, NAT
/// entry expired, laptop asleep) would leave the connection polling a dead socket forever,
/// with the request still shown as running.
///
/// - [`LOOKUP_TIMEOUT`] bounds the lookup of the coordinator's name.
/// - [`CONNECT_TIMEOUT`] bounds the TCP connect in `handshake::open_tcp`.
/// - [`HANDSHAKE_TIMEOUT`] is one limit for the whole of the TLS handshake and the
///   `HELLO`/`WELCOME` exchange in [`handshake::connect_and_handshake`].
/// - [`WRITE_TIMEOUT`] bounds every write for the connection's life, so a write cannot
///   block forever on a peer that stopped reading.
/// - [`LIVENESS_TIMEOUT`] bounds the silence after a request's first event. It is applied
///   in [`one_shot::run`] and, via [`check_liveness`], in [`persistent::run_connection`].
/// - [`FIRST_EVENT_TIMEOUT`] is the longer wait before a dispatched request's first event,
///   which covers a worker's warm-up at high resolution. See [`liveness_deadline`].
/// - [`FRAME_REMAINDER_TIMEOUT`] is the longest silence inside a reply, so a worker that dies
///   in the middle of one is noticed. The whole reply must also arrive within
///   [`pleochroma_net::framing::payload_time_budget`] of its picture's size.
///
/// [`KEEPALIVE_TIME`]/[`KEEPALIVE_INTERVAL`] add an OS-level check that notices a dead peer
/// even while nothing is being read.
///
/// Both loops read the socket as soon as data has arrived and do little else in between, so
/// the deadlines measure the worker's silence, not local work.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the TLS handshake and the following `HELLO`/`WELCOME` exchange may take. Generous
/// for a slow WAN link, while still bounding a worker that accepts TCP but never completes the
/// handshake.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a single write may block before failing. Set once on the socket by
/// [`handshake::connect_and_handshake`], so it applies to every later write.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// TCP keepalive: idle time before the OS sends the first probe. Paired with
/// [`KEEPALIVE_INTERVAL`] in `handshake::open_tcp`.
const KEEPALIVE_TIME: Duration = Duration::from_secs(30);
/// TCP keepalive: interval between probes after the first, until the peer answers or
/// the OS reports the socket dead.
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);

/// How long a request that has already produced an event may go without another before
/// this side gives up on it. The worker's `Progress` heartbeat is time-based and sent at
/// least every `stream_emit::HEARTBEAT_INTERVAL` (2 seconds) in `pleochroma-worker`, so
/// longer silence means the worker or the network path has stopped. The 8 seconds is four
/// heartbeat intervals: room for two lost heartbeats plus jitter.
///
/// This does not bound the worker's cadence-based `FRAME`/`PREVIEW` messages, which can
/// come several heartbeats apart at a coarse cadence.
///
/// Passed through [`one_shot::run`] and [`persistent::run_connection`] as a parameter, so
/// the tests of [`check_liveness`] can use a shorter value.
const LIVENESS_TIMEOUT: Duration = Duration::from_secs(8);

/// How long the wait for the first event of a dispatched request may go, longer than
/// [`LIVENESS_TIMEOUT`]. The worker's calibration and warm-up happen inside this wait, at high
/// resolution and with a coarse cadence, and can legitimately take longer than a steady-state
/// heartbeat gap. A dead worker is still reported within 30 seconds.
const FIRST_EVENT_TIMEOUT: Duration = Duration::from_secs(30);

/// The longest time without a byte inside a reply (header or picture) before the connection
/// is given up. Same bound as the worker's `FRAME_REMAINDER_TIMEOUT`
/// (`apps/pleochroma-worker/src/stream_emit/mod.rs`). [`link::Link`] hands it to the reader.
const FRAME_REMAINDER_TIMEOUT: Duration = Duration::from_secs(5);

/// Which deadline currently applies to an idle wait for the next event: the generous
/// [`FIRST_EVENT_TIMEOUT`] before `seen_first_event`, or the tighter, heartbeat-derived
/// `liveness_timeout` once at least one event has arrived.
///
/// `liveness_timeout` is threaded in as a parameter so this pure decision is
/// unit-testable with a short value; production callers always pass
/// [`LIVENESS_TIMEOUT`] itself.
const fn liveness_deadline(seen_first_event: bool, liveness_timeout: Duration) -> Duration {
    if seen_first_event {
        liveness_timeout
    } else {
        FIRST_EVENT_TIMEOUT
    }
}

/// How long a one-shot connection waits, after writing `CANCEL`, for the worker to end
/// the request (`DONE`/`ERROR`) or close the stream before giving up on it. Unlike
/// [`LIVENESS_TIMEOUT`] this is a wall-clock bound from the moment the cancel was sent:
/// a coordinator whose tracer is wedged keeps heartbeating `PROGRESS`, which resets the
/// silence clock forever, so only a deadline that heartbeats cannot move ends the wait.
const CANCEL_ACK_TIMEOUT: Duration = Duration::from_secs(10);

/// How late the confirmation of an earlier cancel may be before a newer live request is
/// sent on a new connection instead.
const LATE_CANCEL: Duration = Duration::from_secs(2);

/// The earliest moment one of the three clocks of a request can run out.
fn next_look(
    last_event: Instant,
    silence: Duration,
    cancel_sent_at: Option<Instant>,
    reading: Option<Instant>,
) -> Instant {
    let cancel = cancel_sent_at.map(|sent| sent + CANCEL_ACK_TIMEOUT);
    [cancel, reading]
        .into_iter()
        .flatten()
        .fold(last_event + silence, Instant::min)
}

/// Whether a `CANCEL` written at `cancel_sent_at` has gone unanswered for longer than
/// `timeout` as of `now`. `None` (no cancel sent) is never overdue. Pure, with both
/// instants and the timeout passed in, so it is unit-testable without a socket or sleeping.
fn cancel_ack_overdue(cancel_sent_at: Option<Instant>, now: Instant, timeout: Duration) -> bool {
    cancel_sent_at.is_some_and(|sent| now.saturating_duration_since(sent) > timeout)
}

/// Checks whether `current` (if any) has gone longer than `timeout` since `last_event`.
/// If so, delivers [`RemoteUpdate::Failed`] to it and returns `true`, so the caller drops
/// the connection and the next dispatch reconnects. A no-op (`false`) when nothing is
/// current or the deadline has not passed.
///
/// Kept apart from the socket so it can be tested without one: [`super::types::RemoteStream`]
/// cannot be replaced by a fake. `now` is passed in, so the tests need no waiting.
fn check_liveness(
    current: &mut Option<CurrentRequest>,
    last_event: Instant,
    now: Instant,
    timeout: Duration,
) -> bool {
    let silent = now.saturating_duration_since(last_event);
    let Some(mut cur) = current.take_if(|_| silent > timeout) else {
        return false;
    };
    (cur.on_update)(RemoteUpdate::failed(
        cur.request_id,
        &RemoteError::WorkerSilent(silent),
    ));
    true
}

/// Applies one [`StreamEvent`] to the request in flight on a persistent connection. Like
/// [`one_shot::run`]'s loop body: apply to the accumulator, translate with
/// [`stream_io::to_remote_update`], and clear `current` on a terminal outcome. An event
/// arriving while `current` is `None` (a reply to a request already given up) is dropped.
///
/// The request id is not compared here. `Accumulator::apply` checks the epoch, so a reply
/// to a superseded request never reaches the new accumulator, even when its best-effort
/// `CANCEL` arrived too late to stop it.
///
/// The payload is the one the reader just read, taken by value so a picture event keeps it
/// without a copy ([`pleochroma_net::client::Accumulator::apply_owned`]).
fn route_event(
    current: &mut Option<CurrentRequest>,
    event: &StreamEvent,
    payload: Option<Vec<u8>>,
) {
    let Some(cur) = current.as_mut() else {
        return;
    };

    let outcome = {
        let mut acc = cur
            .accumulator
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        apply_render_event(&mut acc, &mut cur.coordinator_frame, event, payload)
    };
    let request_id = cur.request_id;
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(e) => {
            (cur.on_update)(RemoteUpdate::Failed {
                request_id,
                cause: FailureCause::Down(Down::Request),
                message: e.to_string(),
            });
            *current = None;
            return;
        }
    };

    let is_terminal = matches!(
        outcome,
        ApplyOutcome::Done { .. } | ApplyOutcome::WorkerError
    );
    if matches!(outcome, ApplyOutcome::Done { cancelled: true }) && !cur.cancel_requested {
        (cur.on_update)(RemoteUpdate::Failed {
            request_id,
            cause: FailureCause::Down(Down::Request),
            message: "The coordinator cancelled the render without being asked.".to_string(),
        });
    } else {
        if cur.coordinator_frame.is_some()
            && matches!(outcome, ApplyOutcome::Done { cancelled: false })
        {
            let samples_done = cur
                .accumulator
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .samples_done();
            (cur.on_update)(RemoteUpdate::Frame {
                request_id,
                samples_done,
            });
        }
        if let Some(update) = to_remote_update(request_id, event, outcome) {
            (cur.on_update)(update);
        }
    }
    if is_terminal {
        *current = None;
    }
}
