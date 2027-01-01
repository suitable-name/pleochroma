//! [`ensure_environment`]: resolving the HDR map a request names before it is served --
//! from the decoded registry, else the on-disk cache, else by asking the client.
//! [`ensure_held`] is the coordinator's variant: it makes sure the coordinator
//! HOLDS the bytes for the job (to answer its joined workers' `NEED_ASSET`), asking the
//! viewer only when its own cache lacks them, and decodes only for its own lane.
//!
//! ```text
//! <- NEED_ASSET { content_hash }
//! -> ASSET { content_hash, len } + payload     (within ASSET_WAIT; hash verified)
//!    ... decode (PROGRESS heartbeats every 2 s while it runs), cache, serve the request
//! ```
//!
//! While waiting, a `PING` is answered, a `CANCEL` of this request or a pipelined
//! `RenderRequest` ends the wait with `DONE { cancelled: true }` (exactly like a
//! streaming request), and anything else is answered as it would be mid-stream (a request is
//! refused with `REQUEST_IN_FLIGHT`). A client that keeps sending messages does not extend the
//! wait or silence the heartbeat. Pinned by `tests::a_message_during_the_wait_for_a_map_is_answered_not_ignored`,
//! `tests::a_client_that_keeps_sending_messages_cannot_extend_the_wait_for_a_map` and
//! `tests::the_heartbeat_is_written_while_the_client_keeps_sending_messages`.

use super::{AssetCache, HeldAsset, decoded};
use crate::{
    blocks::{
        clock::{Clock, SystemClock},
        deadline_stream::{read_payload_within, write_within},
        thread_start::{SystemThreads, ThreadStarter},
    },
    serve::ConnectionTimeouts,
    stream_emit::{self, RawPoll, TimeoutRead, TimeoutWrite},
};
use pleochroma::renderer::env_map::EnvironmentMap;
use pleochroma_net::{
    framing::FramingError,
    messages::{
        AssetError, AssetHeader, ClientMessage, Done, ErrorMsg, MAX_ASSET_LEN, NetError, Progress,
        RenderRequest, Stats, StreamEvent, error_codes, hash_hex, read_asset_payload,
    },
    scene::HdrEnvironment,
};
use std::{
    io::{self, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// How long the client has to START sending a requested asset.
pub const ASSET_WAIT: Duration = Duration::from_secs(60);

/// The part of an asset payload's deadline that does not depend on its size.
const PAYLOAD_BASE: Duration = Duration::from_secs(60);

/// The slowest upload the payload deadline allows, in bytes per second: the whole payload gets
/// [`PAYLOAD_BASE`] plus its length at this rate, however the bytes trickle in.
pub const PAYLOAD_MIN_RATE: u64 = 128 * 1024;

/// How often the wait loop polls for the client's next message.
const POLL: Duration = Duration::from_millis(100);

/// What resolving a request's HDR map came to.
pub enum Fetched<T = Arc<EnvironmentMap>> {
    /// Resolved. For [`ensure_environment`] the map is decoded and pinned: hold this
    /// `Arc` until the request has been served; for [`ensure_held`] the job's
    /// [`HeldAsset`].
    Ready(T),
    /// The asset could not be obtained: send this error for the request and carry on.
    Failed(ErrorMsg),
    /// The client cancelled the request (or pipelined the next one) while it waited;
    /// `DONE { cancelled: true }` was already sent. Serve the pipelined request next.
    Superseded(Option<Box<RenderRequest>>),
    /// The client closed the connection.
    Closed,
}

impl<T> Fetched<T> {
    /// `Ok` with the ready value, else the same outcome for another ready type.
    fn into_ready<U>(self) -> Result<T, Fetched<U>> {
        match self {
            Self::Ready(value) => Ok(value),
            Self::Failed(error) => Err(Fetched::Failed(error)),
            Self::Superseded(next) => Err(Fetched::Superseded(next)),
            Self::Closed => Err(Fetched::Closed),
        }
    }
}

/// The request `ensure_environment` resolves a map for.
#[derive(Debug, Clone, Copy)]
pub struct Pending<'a> {
    /// The request's id (for `PROGRESS`/`DONE`).
    pub request_id: u32,
    /// The request's `StreamConfig::cadence_ms` (echoed in a cancelled `DONE`).
    pub cadence_ms: u32,
    /// The map the scene names.
    pub hdr: &'a HdrEnvironment,
}

/// Resolves `pending.hdr` -- see the module doc comment. Restores blocking reads and the
/// connection's standing write timeout before returning.
///
/// # Errors
///
/// [`NetError`] for a transport failure, or an asset payload that cannot be read in
/// sync (over `MAX_ASSET_LEN`, truncated): the connection must end.
pub fn ensure_environment<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    cache: &AssetCache,
    pending: Pending<'_>,
    timeouts: &ConnectionTimeouts,
) -> Result<Fetched, NetError> {
    let hash = pending.hdr.content_hash;
    // The decoded registry is process-wide; only a hash this node obtained itself may
    // skip the protocol (see `AssetCache::has_held`). A decoded map is held to the size the
    // scene declares, exactly as a fresh decode is.
    if cache.has_held(&hash) {
        match decoded::resolve(pending.hdr, || None) {
            Ok(decoded::Resolved::Ready(map)) => return Ok(Fetched::Ready(map)),
            Err(reason) => return Ok(Fetched::Failed(map_refused(&reason, pending))),
            Ok(decoded::Resolved::Missing) => {}
        }
    }
    // Bounds every write of the fetch (heartbeats, `NEED_ASSET`, `DONE`) by the request bound.
    timeouts.arm_request_write(stream);
    let result = from_cache_or_client(stream, cache, pending, timeouts);
    let _ = stream.set_read_timeout(None);
    timeouts.arm_standing_write(stream);
    result
}

/// The on-disk cache's copy if it has one, else the client's -- decoded.
fn from_cache_or_client<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    cache: &AssetCache,
    pending: Pending<'_>,
    timeouts: &ConnectionTimeouts,
) -> Result<Fetched, NetError> {
    let bytes = match cache.get(&pending.hdr.content_hash) {
        Some(bytes) => bytes,
        None => match request_from_client(stream, cache, pending, timeouts)?.into_ready() {
            Ok(bytes) => bytes,
            Err(other) => return Ok(other),
        },
    };
    decode_with_heartbeats(stream, pending, Arc::new(bytes), timeouts.request_write)
}

/// The coordinator's resolve: holds the bytes `pending.hdr` names for the job.
///
/// Bytes that a live job already holds are shared (no second copy, no second read); else
/// they are read from `cache` and verified (the cache hashes what it returns), else asked of
/// the viewer exactly as [`ensure_environment`] does. With `decode` (the own lane renders) the
/// decoded map is resolved too. Restores blocking reads and the standing write timeout before
/// returning.
///
/// # Errors
///
/// As [`ensure_environment`].
pub fn ensure_held<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    cache: &Arc<AssetCache>,
    pending: Pending<'_>,
    decode: bool,
    timeouts: &ConnectionTimeouts,
) -> Result<Fetched<Arc<HeldAsset>>, NetError> {
    timeouts.arm_request_write(stream);
    let result = hold(stream, cache, pending, decode, timeouts);
    let _ = stream.set_read_timeout(None);
    timeouts.arm_standing_write(stream);
    result
}

/// [`ensure_held`] with the stream's timeouts armed.
///
/// The bytes are pinned in memory for the job (see [`HeldAsset`]) rather than re-read from
/// the on-disk cache later: an LRU eviction must not make a joined worker's `NEED_ASSET`
/// fail and drop an otherwise healthy connection.
fn hold<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    cache: &Arc<AssetCache>,
    pending: Pending<'_>,
    decode: bool,
    timeouts: &ConnectionTimeouts,
) -> Result<Fetched<Arc<HeldAsset>>, NetError> {
    let hash = pending.hdr.content_hash;
    let received: Arc<Vec<u8>> = if let Some(bytes) = cache.pinned_bytes(&hash) {
        bytes
    } else {
        let bytes = match cache.get(&hash) {
            Some(bytes) => bytes,
            None => match request_from_client(stream, cache, pending, timeouts)?.into_ready() {
                Ok(bytes) => bytes,
                Err(other) => return Ok(other),
            },
        };
        let bytes = Arc::new(bytes);
        cache.pin_bytes(&hash, &bytes);
        bytes
    };
    let map = if decode {
        match decode_held(stream, pending, &received, timeouts.request_write)?.into_ready() {
            Ok(map) => Some(map),
            Err(other) => return Ok(other),
        }
    } else {
        None
    };
    Ok(Fetched::Ready(Arc::new(HeldAsset::new(
        *pending.hdr,
        received,
        map,
    ))))
}

/// The decoded map for a coordinator's own lane: already decoded in this process (and of the
/// declared size), else decoded from `received`.
fn decode_held<S: Write + TimeoutWrite>(
    stream: &mut S,
    pending: Pending<'_>,
    received: &Arc<Vec<u8>>,
    write: Duration,
) -> Result<Fetched, NetError> {
    match decoded::resolve(pending.hdr, || None) {
        Ok(decoded::Resolved::Ready(map)) => return Ok(Fetched::Ready(map)),
        Err(reason) => return Ok(Fetched::Failed(map_refused(&reason, pending))),
        Ok(decoded::Resolved::Missing) => {}
    }
    decode_with_heartbeats(stream, pending, Arc::clone(received), write)
}

/// The error of a decoded map that is not what the scene declared.
fn map_refused(reason: &str, pending: Pending<'_>) -> ErrorMsg {
    asset_failed(
        format!("HDR map {}: {reason}", hash_hex(&pending.hdr.content_hash)),
        pending.request_id,
    )
}

/// Sends `NEED_ASSET` and waits for the bytes (see the module doc comment); verified
/// bytes are also stored in `cache`.
fn request_from_client<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    cache: &AssetCache,
    pending: Pending<'_>,
    timeouts: &ConnectionTimeouts,
) -> Result<Fetched<Vec<u8>>, NetError> {
    let waits = Waits {
        asset: cache.asset_wait(),
        heartbeat: stream_emit::HEARTBEAT_INTERVAL,
        idle: timeouts.idle_read,
        write: timeouts.request_write,
        replies: timeouts.replies(timeouts.request_write),
    };
    request_within(stream, cache, pending, &waits, SystemClock)
}

/// How long the wait for a requested asset lasts and how often it is told to be alive.
pub(super) struct Waits {
    /// The client has this long to start sending the asset.
    pub(super) asset: Duration,
    /// A heartbeat is written when this long has passed since the last one.
    pub(super) heartbeat: Duration,
    /// The read timeout the connection gets back after the payload is read: its idle bound.
    pub(super) idle: Duration,
    /// The time one event written during the wait (`NEED_ASSET`, a heartbeat, a cancelled
    /// `DONE`) gets in all: the connection's request write bound.
    pub(super) write: Duration,
    /// How a message that arrives meanwhile is answered (a `PONG`): under the request write
    /// bound, which is put back afterwards.
    pub(super) replies: crate::serve::ReplyWrites,
}

/// [`request_from_client`] with the waits passed in. The deadline and the heartbeat are looked
/// at on every turn of the loop, so a client that keeps sending messages (a `PING` every few
/// milliseconds) can neither extend the wait nor starve the heartbeat.
pub(super) fn request_within<S, C>(
    stream: &mut S,
    cache: &AssetCache,
    pending: Pending<'_>,
    waits: &Waits,
    clock: C,
) -> Result<Fetched<Vec<u8>>, NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: Clock,
{
    let hash = pending.hdr.content_hash;
    tracing::info!(
        "request {}: asking the client for HDR map {}",
        pending.request_id,
        hash_hex(&hash)
    );
    write_event(
        stream,
        waits.write,
        &clock,
        &StreamEvent::NeedAsset { content_hash: hash },
    )?;
    let started = Instant::now();
    let mut last_heartbeat = Instant::now();
    let mut timeouts = stream_emit::TimeoutCache::new();
    loop {
        if started.elapsed() >= waits.asset {
            return Ok(Fetched::Failed(asset_failed(
                format!(
                    "the client did not send HDR map {} within {} s",
                    hash_hex(&hash),
                    waits.asset.as_secs()
                ),
                pending.request_id,
            )));
        }
        if last_heartbeat.elapsed() >= waits.heartbeat {
            write_heartbeat(stream, pending.request_id, waits.write, &clock)?;
            last_heartbeat = Instant::now();
        }
        let message = match stream_emit::poll_raw_client_message(
            stream,
            &waits.replies.on_clock(&clock),
            POLL,
            &mut timeouts,
        )? {
            RawPoll::Closed => return Ok(Fetched::Closed),
            RawPoll::Pending => continue,
            RawPoll::Message(message) => message,
        };
        match message {
            ClientMessage::Asset(header) if header.content_hash == hash => {
                let bytes = match read_verified_asset(stream, &header, waits.idle)? {
                    Ok(bytes) => bytes,
                    Err(sentence) => {
                        return Ok(Fetched::Failed(asset_failed(
                            format!("HDR map {}: {sentence}", hash_hex(&hash)),
                            pending.request_id,
                        )));
                    }
                };
                if let Err(e) = cache.put(&hash, &bytes) {
                    tracing::warn!("asset cache: not storing {}: {e}", hash_hex(&hash));
                }
                return Ok(Fetched::Ready(bytes));
            }
            ClientMessage::Asset(other) => {
                // Not the asset this request is waiting for: consume it to stay in sync.
                discard_asset(stream, &other, &clock)?;
            }
            ClientMessage::Cancel(cancel) if cancel.request_id == pending.request_id => {
                write_cancelled_done(stream, pending, waits.write, &clock)?;
                return Ok(Fetched::Superseded(None));
            }
            ClientMessage::RenderRequest(next) => {
                write_cancelled_done(stream, pending, waits.write, &clock)?;
                return Ok(Fetched::Superseded(Some(next)));
            }
            // Everything else is answered, never dropped: a `PING` gets its `PONG`, a request is
            // refused with `REQUEST_IN_FLIGHT` in its own reply family, a payload frame nobody
            // asked for is consumed, the zones of a pipelined request are kept.
            other => {
                crate::serve::answer_in_flight(
                    stream,
                    other,
                    crate::serve::LibraryMode::Refuse,
                    &waits.replies.on_clock(&clock),
                )?;
            }
        }
    }
}

/// Consumes and drops the payload of an `ASSET` nobody asked for (keeping the stream in
/// sync), streaming it to a sink without buffering or hashing it; a mismatching length is
/// harmless here.
///
/// # Errors
///
/// [`NetError`] when the payload cannot be read in sync.
pub fn discard_asset<S: Read + TimeoutRead, C: Clock>(
    stream: &mut S,
    header: &pleochroma_net::messages::AssetHeader,
    clock: &C,
) -> Result<(), NetError> {
    tracing::debug!(
        "discarding an unrequested asset {} ({} bytes)",
        hash_hex(&header.content_hash),
        header.len
    );
    let budget = payload_budget(u64::from(header.len));
    let result = read_payload_within(stream, budget, clock, "discarded asset", |mut input| {
        pleochroma_net::messages::discard_asset_payload(&mut input, header)
    });
    match result {
        Ok(()) | Err(AssetError::HashMismatch | AssetError::LengthMismatch { .. }) => Ok(()),
        Err(AssetError::TooLarge { len }) => Err(NetError::Framing(FramingError::FrameTooLarge {
            len: u64::from(len),
            max: MAX_ASSET_LEN,
        })),
        Err(AssetError::Framing(e)) => Err(NetError::Framing(e)),
        // A failure this build does not know: the payload may not have been read in step, so
        // the connection ends with the error's own words.
        Err(e) => Err(NetError::Framing(FramingError::Io(io::Error::other(
            e.to_string(),
        )))),
    }
}
/// The time a payload of `len` bytes gets: [`PAYLOAD_BASE`] plus `len` at [`PAYLOAD_MIN_RATE`].
#[must_use]
pub fn payload_budget(len: u64) -> Duration {
    PAYLOAD_BASE + Duration::from_secs(len / PAYLOAD_MIN_RATE)
}

/// Reads and verifies the payload frame `header` announces: the one place an uploaded asset is
/// read, for a viewer's answer to `NEED_ASSET` and for a durable job's `PutAsset` alike.
///
/// The whole payload gets one deadline ([`payload_budget`]), however the bytes trickle in; a
/// peer that sends a byte every few seconds does not keep the connection. The connection's
/// read timeout is put back to `idle` afterwards (the connection's idle bound).
///
/// The outer error ends the connection (the payload could not be read in sync: too large,
/// truncated, the deadline); the inner one is a sentence for an asset the peer sent wrongly
/// (its bytes are not the hash it named, or not the length it announced) after the stream was
/// read to the end of the frame.
///
/// # Errors
///
/// [`NetError`] as above.
pub fn read_verified_asset<S: Read + TimeoutRead>(
    stream: &mut S,
    header: &AssetHeader,
    idle: Duration,
) -> Result<Result<Vec<u8>, String>, NetError> {
    read_within(stream, header, payload_budget(u64::from(header.len)), idle)
}

/// [`read_verified_asset`] with the time allowed passed in.
pub(super) fn read_within<S: Read + TimeoutRead>(
    stream: &mut S,
    header: &AssetHeader,
    budget: Duration,
    idle: Duration,
) -> Result<Result<Vec<u8>, String>, NetError> {
    let read = read_payload_within(stream, budget, SystemClock, "asset payload", |mut input| {
        read_asset_payload(&mut input, header)
    });
    let _ = stream.set_read_timeout(Some(idle));
    match read {
        Ok(bytes) => Ok(Ok(bytes)),
        Err(error @ (AssetError::HashMismatch | AssetError::LengthMismatch { .. })) => {
            Ok(Err(error.to_string()))
        }
        Err(AssetError::TooLarge { len }) => Err(NetError::Framing(FramingError::FrameTooLarge {
            len: u64::from(len),
            max: MAX_ASSET_LEN,
        })),
        Err(AssetError::Framing(error)) => Err(NetError::Framing(error)),
        // A failure this build does not know: the payload may not have been read in step, so
        // the connection ends with the error's own words.
        Err(error) => Err(NetError::Framing(FramingError::Io(io::Error::other(
            error.to_string(),
        )))),
    }
}

/// Decodes `bytes` on a helper thread (see `decoded::decode_and_register`), writing a
/// `PROGRESS` heartbeat every `HEARTBEAT_INTERVAL` meanwhile so the client's liveness
/// watchdog sees a large decode as progress, not silence.
fn decode_with_heartbeats<S: Write + TimeoutWrite>(
    stream: &mut S,
    pending: Pending<'_>,
    bytes: Arc<Vec<u8>>,
    write: Duration,
) -> Result<Fetched, NetError> {
    decode_with_heartbeats_using(&SystemThreads, stream, pending, bytes, write)
}

/// [`decode_with_heartbeats`] with the step that starts the decode thread given. When the system
/// refuses the thread the answer is an `ASSET_FAILED` for this request at once: nothing is
/// decoded, registered or written, and no wait loop begins.
pub(super) fn decode_with_heartbeats_using<S: Write + TimeoutWrite>(
    starter: &impl ThreadStarter,
    stream: &mut S,
    pending: Pending<'_>,
    bytes: Arc<Vec<u8>>,
    write: Duration,
) -> Result<Fetched, NetError> {
    let hdr = *pending.hdr;
    let (tx, rx) = mpsc::channel();
    // Raised when this request ends, however it ends: a decode that has not started by then
    // (it waits for the process-wide decode lock) never does.
    let ended = EndsRequest(Arc::new(AtomicBool::new(false)));
    let abandoned = Arc::clone(&ended.0);
    let spawn_result = starter.start("hdr-decode", move || {
        let _ = tx.send(decoded::decode_and_register_unless(
            &hdr, &bytes, &abandoned,
        ));
    });
    if let Err(error) = spawn_result {
        return Ok(Fetched::Failed(asset_failed(
            format!(
                "HDR map {}: the server could not start a thread to decode it ({error})",
                hash_hex(&hdr.content_hash)
            ),
            pending.request_id,
        )));
    }
    loop {
        match rx.recv_timeout(stream_emit::HEARTBEAT_INTERVAL) {
            Ok(Ok(map)) => return Ok(Fetched::Ready(map)),
            Ok(Err(reason)) => {
                return Ok(Fetched::Failed(asset_failed(
                    format!(
                        "HDR map {} does not decode: {reason}",
                        hash_hex(&hdr.content_hash)
                    ),
                    pending.request_id,
                )));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                write_heartbeat(stream, pending.request_id, write, SystemClock)?;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Ok(Fetched::Failed(asset_failed(
                    "decoding the HDR map panicked".to_string(),
                    pending.request_id,
                )));
            }
        }
    }
}

/// Raises its flag when dropped: the request that waits for a decode has ended.
struct EndsRequest(Arc<AtomicBool>);

impl Drop for EndsRequest {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Writes `event`, one event of the fetch exchange, under one deadline of `write` for the whole
/// event, read against `clock`, and puts `write` back as the stream's write bound. A peer that
/// takes one byte per bound does not keep the event, or the connection thread, alive.
fn write_event<S, C>(
    stream: &mut S,
    write: Duration,
    clock: C,
    event: &StreamEvent,
) -> Result<(), NetError>
where
    S: Write + TimeoutWrite,
    C: Clock,
{
    let now = clock.now();
    let deadline = now.checked_add(write).unwrap_or(now);
    write_within(
        stream,
        deadline,
        clock,
        "asset fetch event",
        write,
        |mut out| pleochroma_net::messages::write_stream_event(&mut out, event, None),
    )
}

/// A bare `PROGRESS { samples_done: 0 }`: proof of life before any sample exists.
fn write_heartbeat<S: Write + TimeoutWrite, C: Clock>(
    stream: &mut S,
    request_id: u32,
    write: Duration,
    clock: C,
) -> Result<(), NetError> {
    write_event(
        stream,
        write,
        clock,
        &StreamEvent::Progress(Progress {
            request_id,
            samples_done: 0,
            rows_done: 0,
        }),
    )
}

/// `DONE { cancelled: true }` for a request cancelled before it traced anything.
fn write_cancelled_done<S: Write + TimeoutWrite, C: Clock>(
    stream: &mut S,
    pending: Pending<'_>,
    write: Duration,
    clock: C,
) -> Result<(), NetError> {
    write_event(
        stream,
        write,
        clock,
        &StreamEvent::Done(Done {
            request_id: pending.request_id,
            cancelled: true,
            stats: Stats {
                samples_done: 0,
                requested_cadence_ms: pending.cadence_ms,
                effective_cadence_ms: 0,
                reclaimed_samples: 0,
            },
        }),
    )
}

/// An `ASSET_FAILED` error carrying `message` (logged), naming the request it concerns so
/// a late failure cannot fail whatever request the client has since moved on to.
fn asset_failed(message: String, request_id: u32) -> ErrorMsg {
    tracing::info!("{message}");
    ErrorMsg {
        code: error_codes::ASSET_FAILED,
        message,
        request_id: Some(request_id),
    }
}
