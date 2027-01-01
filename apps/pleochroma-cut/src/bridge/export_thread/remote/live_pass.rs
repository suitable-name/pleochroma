//! Client of the remote live passes, built around [`LivePassClient`].
//!
//! [`LivePassClient`] sends one chunk of an adaptive pass (a sample range for a set of live
//! tiles) to a remote worker and returns the pass total and the odd-sample total of every
//! live pixel.
//!
//! # One connection, one request at a time
//!
//! The client owns one mutual-TLS connection (opened by [`LivePassClient::connect`]) for a
//! whole render. A pass is a request and one reply: `PROGRESS` heartbeats while the worker
//! traces, then `LIVE_PASS` with a raw payload frame, `ERROR`, or `DONE { cancelled: true }`
//! after a `CANCEL`. [`LivePassClient::trace`] reads the socket itself, in short slices, so a
//! raised `cancel` goes out at once. A silent worker is given up on after the deadlines
//! (30 s for the first sign of life, 8 s after, 10 s for a cancel to be confirmed).
//!
//! # Limits
//!
//! A request names at most `MAX_LIVE_PASS_PIXELS` live pixels. A bigger share is split into
//! several requests on the same connection, in tile order, and the replies are joined.
//!
//! # A failed pass is not a failed render
//!
//! [`LivePassFailure`] says only that the remote could not trace these tiles. The caller
//! traces them on its own lane and stops offering the remote any (see `worker::core::adaptive`).

use super::{
    capability::RemoteCapability,
    reply_watch::{Overdue, ReplyWatch},
};
use crate::bridge::remote::remote_render::{RemoteStream, connect_and_handshake};
use glam::Vec3;
use pleochroma::{optics::raytracer::FrameSolveReport, renderer::adaptive::LiveTiles};
use pleochroma_net::{
    SceneState,
    framing::FramingError,
    messages::{
        Cancel, ClientMessage, EventPoll, LIVE_PIXEL_BYTES, LivePassHeader, LivePassRequest,
        LiveTileSet, MAX_LIVE_PASS_PIXELS, NetError, ReadLimits, StreamEvent, StreamEventReader,
        ZoningPayload, decode_live_sums, request_id_with_path_cache, write_message,
        write_zoning_payload,
    },
};
use std::{
    fmt,
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// How often the reply loop looks at `cancel` between read attempts.
pub(super) const POLL: Duration = Duration::from_millis(100);

/// The longest silence inside a reply (the bound the one-shot connection uses): a reply already
/// in flight that stops is a broken connection.
const FRAME_REMAINDER_TIMEOUT: Duration = Duration::from_secs(5);

/// A connection the live-pass client can poll: `Read + Write` plus a read timeout.
pub trait LiveStream: Read + Write {
    /// Sets the read timeout (`None` blocks).
    ///
    /// # Errors
    ///
    /// Whatever the transport's own call returns.
    fn set_read_poll(&mut self, timeout: Option<Duration>) -> std::io::Result<()>;
}

impl LiveStream for RemoteStream {
    fn set_read_poll(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.sock.set_read_timeout(timeout)
    }
}

/// Why a live pass produced nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LivePassFailure {
    /// The worker refused or failed the request (`ERROR`); the connection is still in sync.
    Refused {
        /// The worker's `ErrorMsg::code`.
        code: u32,
        /// The worker's message.
        message: String,
    },
    /// The connection can no longer be used: it closed, went silent, sent an undecodable or
    /// inconsistent reply, or a write failed.
    Broken(String),
    /// The caller cancelled the pass before a result could be accepted.
    Cancelled,
}

impl fmt::Display for LivePassFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused { code, message } => {
                write!(
                    f,
                    "the coordinator refused the live pass (code {code}): {message}"
                )
            }
            Self::Broken(why) => write!(f, "{why}"),
            Self::Cancelled => write!(f, "the live pass was cancelled"),
        }
    }
}

/// Reads once from the reply that is arriving, waiting at most `poll` for bytes.
pub(super) fn read_event<S: LiveStream>(
    stream: &mut S,
    reader: &mut StreamEventReader,
    poll: Duration,
    now: Instant,
) -> Result<EventPoll, String> {
    stream
        .set_read_poll(Some(poll))
        .map_err(|e| format!("reading the coordinator's reply failed: {e}"))?;
    reader.poll(stream, now).map_err(|e| match &e {
        // The end of the stream between two replies: the coordinator hung up. An end inside a reply
        // is a truncated frame and reads as a failed read.
        NetError::Framing(FramingError::Io(io))
            if io.kind() == std::io::ErrorKind::UnexpectedEof =>
        {
            "the coordinator closed the connection".to_owned()
        }
        NetError::Postcard(_) | NetError::TrailingBytes { .. } => {
            format!("the coordinator sent an undecodable reply: {e}")
        }
        _ => format!("reading the coordinator's reply failed: {e}"),
    })
}

/// Splits `live` into runs of consecutive tiles of at most `max_pixels` pixels each. A tile is
/// never split, so a tile over the limit forms a run of its own.
pub(super) fn split_by_pixels(live: &LiveTiles, max_pixels: u64) -> Vec<LiveTiles> {
    let mut chunks = Vec::new();
    let mut current: Vec<u32> = Vec::new();
    let mut pixels = 0_u64;
    let flush = |tiles: &mut Vec<u32>, chunks: &mut Vec<LiveTiles>| {
        if !tiles.is_empty() {
            chunks.push(LiveTiles::from_indices(
                live.width(),
                live.height(),
                live.tile(),
                std::mem::take(tiles),
            ));
        }
    };
    for &tile in live.indices() {
        let (x0, y0, x1, y1) = live.tile_rect(tile);
        let size = u64::from(x1 - x0) * u64::from(y1 - y0);
        if !current.is_empty() && pixels + size > max_pixels {
            flush(&mut current, &mut chunks);
            pixels = 0;
        }
        current.push(tile);
        pixels += size;
    }
    flush(&mut current, &mut chunks);
    chunks
}

/// One connection to a remote worker for the live passes of a render. See the module doc.
pub struct LivePassClient<S: LiveStream = RemoteStream> {
    stream: S,
    /// Whether the worker's `WELCOME` advertised the zoning capability.
    takes_zoning: bool,
    /// The id of the next request; unique on this connection.
    next_request_id: u32,
    /// Ask the worker to shade the stone from a path cache of its own (the flag bit of every
    /// request id, `pleochroma_net::messages::PATH_CACHE_FLAG`).
    path_cache: bool,
    /// What the replies not yet taken lost to failed crystal boundary solves.
    lost: FrameSolveReport,
    /// The reply that is arriving.
    reader: StreamEventReader,
}

impl LivePassClient {
    /// Connects to the worker `capability` describes and checks it can render.
    ///
    /// # Errors
    ///
    /// Why the connection or handshake failed, or that the server renders nothing.
    pub fn connect(capability: &RemoteCapability) -> Result<Self, String> {
        let (stream, welcome) =
            connect_and_handshake(&capability.worker).map_err(|e| e.to_string())?;
        if welcome.render.is_none() {
            return Err(
                "the coordinator serves the design library only: it has no render capacity"
                    .to_owned(),
            );
        }
        Ok(Self::with_stream(stream, welcome.zoning))
    }
}

impl<S: LiveStream> LivePassClient<S> {
    /// A client over an already handshaken `stream`. `takes_zoning` is the `WELCOME` zoning bit.
    #[must_use]
    pub fn with_stream(stream: S, takes_zoning: bool) -> Self {
        Self {
            stream,
            takes_zoning,
            next_request_id: 1,
            path_cache: false,
            lost: FrameSolveReport::default(),
            reader: StreamEventReader::new(ReadLimits {
                max_payload: 0,
                gap: FRAME_REMAINDER_TIMEOUT,
            }),
        }
    }

    /// Takes what the replies since the last call lost to failed crystal boundary solves.
    pub fn take_lost(&mut self) -> FrameSolveReport {
        std::mem::take(&mut self.lost)
    }

    /// Sets whether the worker shades from its own path cache: every later request carries
    /// the flag. Only the flag is sent; the worker builds and keeps the cache.
    #[must_use]
    pub const fn with_path_cache(mut self, path_cache: bool) -> Self {
        self.path_cache = path_cache;
        self
    }

    /// Traces the samples `first_sample..first_sample + samples` of `scene` for the pixels of
    /// `live` and returns `(pass total, odd-sample total)` per live pixel. The order is that of
    /// `pleochroma_net::messages::gather_live`: tiles ascending, row-major inside a tile.
    ///
    /// # Errors
    ///
    /// A [`LivePassFailure`]; nothing is returned for a pass that failed part way.
    pub fn trace(
        &mut self,
        scene: &SceneState,
        (first_sample, samples): (u32, u32),
        live: &LiveTiles,
        cancel: &AtomicBool,
    ) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure> {
        let mut pixels = Vec::with_capacity(usize::try_from(live.pixel_count()).unwrap_or(0));
        for chunk in split_by_pixels(live, MAX_LIVE_PASS_PIXELS) {
            pixels.extend(self.request(scene, (first_sample, samples), &chunk, cancel)?);
        }
        Ok(pixels)
    }

    /// One request and its reply.
    fn request(
        &mut self,
        scene: &SceneState,
        (first_sample, samples): (u32, u32),
        live: &LiveTiles,
        cancel: &AtomicBool,
    ) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure> {
        let request_id = request_id_with_path_cache(self.next_request_id, self.path_cache);
        self.next_request_id = self.next_request_id.wrapping_add(1).max(1);
        let zones = ZoningPayload::for_scene(request_id, scene);
        if zones.is_some() && !self.takes_zoning {
            return Err(LivePassFailure::Refused {
                code: pleochroma_net::messages::error_codes::UNSUPPORTED_REQUEST,
                message: "the coordinator does not take color zones, so a zoned stone is not \
                          sent to it"
                .to_owned(),
            });
        }
        let broken = |e: pleochroma_net::messages::NetError| {
            LivePassFailure::Broken(format!("sending the live pass failed: {e}"))
        };
        // The reply may carry the sums of exactly these pixels.
        let sums = live
            .pixel_count()
            .saturating_mul(u64::try_from(LIVE_PIXEL_BYTES).unwrap_or(u64::MAX));
        self.reader
            .set_max_payload(u32::try_from(sums).unwrap_or(u32::MAX));
        // The zones go first (they are `serde(skip)` in the scene), then the request.
        if let Some(zones) = &zones {
            write_zoning_payload(&mut self.stream, zones).map_err(broken)?;
        }
        write_message(
            &mut self.stream,
            &ClientMessage::LivePassRequest(Box::new(LivePassRequest {
                request_id,
                scene: scene.clone(),
                first_sample,
                samples,
                live: LiveTileSet::from_live(live),
            })),
        )
        .map_err(broken)?;

        let (header, payload) = self.await_reply(request_id, cancel)?;
        let expected_pixels = live.pixel_count();
        if header.first_sample != first_sample
            || header.samples != samples
            || u64::from(header.live_pixels) != expected_pixels
        {
            return Err(LivePassFailure::Broken(format!(
                "the coordinator answered another pass: samples {}+{} for {} pixels, asked {first_sample}+{samples} for {expected_pixels}",
                header.first_sample, header.samples, header.live_pixels
            )));
        }
        if !header.lost.fits(expected_pixels) {
            return Err(LivePassFailure::Broken(format!(
                "the coordinator names {} failed solves in {} pixels of a pass of {expected_pixels}",
                header.lost.solves, header.lost.pixels
            )));
        }
        let pixels = decode_live_sums(&payload, header.live_pixels as usize)
            .map_err(|e| LivePassFailure::Broken(format!("the coordinator's payload is bad: {e}")))?;
        header.lost.add_to(&mut self.lost);
        Ok(pixels)
    }

    /// Waits for the terminal reply of `request_id`, sending `CANCEL` when `cancel` is raised.
    fn await_reply(
        &mut self,
        request_id: u32,
        cancel: &AtomicBool,
    ) -> Result<(LivePassHeader, Vec<u8>), LivePassFailure> {
        self.await_reply_with_clock(request_id, cancel, Instant::now)
    }

    fn await_reply_with_clock(
        &mut self,
        request_id: u32,
        cancel: &AtomicBool,
        mut now: impl FnMut() -> Instant,
    ) -> Result<(LivePassHeader, Vec<u8>), LivePassFailure> {
        // The request was written just before, so it counts as sent from here.
        let started = now();
        let mut watch = ReplyWatch::new(started);
        loop {
            if cancel.load(Ordering::Relaxed) && !watch.cancelled() {
                watch.cancel_once(now());
                if write_message(
                    &mut self.stream,
                    &ClientMessage::Cancel(Cancel { request_id }),
                )
                .is_err()
                {
                    return Err(LivePassFailure::Cancelled);
                }
            }
            let before = now();
            if watch.overdue(Some(started), None, before) == Some(Overdue::CancelUnanswered) {
                return Err(LivePassFailure::Cancelled);
            }
            let read = read_event(&mut self.stream, &mut self.reader, POLL, before).map_err(
                |error| {
                    if cancel.load(Ordering::Relaxed) {
                        LivePassFailure::Cancelled
                    } else {
                        LivePassFailure::Broken(error)
                    }
                },
            )?;
            let received = now();
            match read {
                EventPoll::Event(event, payload) => {
                    watch.sign_of_life(received);
                    match event {
                        StreamEvent::LivePass(header) if header.request_id == request_id => {
                            if cancel.load(Ordering::Relaxed) {
                                return Err(LivePassFailure::Cancelled);
                            }
                            return Ok((header, payload.unwrap_or_default()));
                        }
                        StreamEvent::Done(done) if done.request_id == request_id => {
                            return Err(classify_unexpected_done(
                                done.cancelled,
                                cancel.load(Ordering::Relaxed),
                            ));
                        }
                        StreamEvent::Error(error)
                            if error.request_id.is_none_or(|id| id == request_id) =>
                        {
                            if cancel.load(Ordering::Relaxed) {
                                return Err(LivePassFailure::Cancelled);
                            }
                            return Err(LivePassFailure::Refused {
                                code: error.code,
                                message: error.message,
                            });
                        }
                        // A heartbeat, or a late event of an earlier request.
                        _ => {}
                    }
                }
                EventPoll::Reading => watch.sign_of_life(received),
                EventPoll::Quiet => {}
            }
            match watch.overdue(Some(started), None, received) {
                Some(Overdue::CancelUnanswered) => return Err(LivePassFailure::Cancelled),
                Some(Overdue::Silent(silent)) => {
                    return Err(LivePassFailure::Broken(format!(
                        "the coordinator was silent for {silent:.0?}"
                    )));
                }
                // The request was sent before the wait began.
                Some(Overdue::NotSent(_)) | None => {}
            }
        }
    }
}

fn classify_unexpected_done(worker_cancelled: bool, user_cancelled: bool) -> LivePassFailure {
    if user_cancelled {
        LivePassFailure::Cancelled
    } else {
        let message = if worker_cancelled {
            "the coordinator cancelled the adaptive pass without a local request"
        } else {
            "the coordinator ended the adaptive pass without a result"
        };
        LivePassFailure::Broken(message.to_string())
    }
}

#[cfg(test)]
mod tests;
