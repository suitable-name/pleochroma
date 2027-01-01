//! Adaptive live passes: [`serve_live_pass`] answers one `ClientMessage::LivePassRequest` on
//! this machine's own lane.
//!
//! # What a request is
//!
//! One chunk of an adaptive pass: `samples` absolute samples from `first_sample` for the pixels of
//! a set of live tiles (`pleochroma_net::messages::live_pass`). The reply is one
//! `StreamEvent::LivePass` carrying the pass total and the odd-sample total of every live pixel,
//! or an `ERROR`, or -- after a `CANCEL` -- `DONE { cancelled: true }`. Nothing is streamed: the
//! convergence check needs the whole pass, so a partial reply would be of no use.
//!
//! # Threads
//!
//! TLS state cannot be shared, so the connection thread owns the stream. The pass runs on a
//! helper thread ([`render_core::live::trace_live_pass`], the GPU when it takes the scene and the
//! threaded CPU tracer otherwise) while this thread heartbeats `PROGRESS` every
//! [`crate::stream_emit::HEARTBEAT_INTERVAL`] -- the viewer's silence deadline holds however long
//! the pass takes -- and watches the socket for a `CANCEL` ([`serve_while_watching`]). A peer that
//! closes the connection meanwhile gets nothing written: the pass is cancelled and the connection
//! ends cleanly.
//!
//! # What is refused
//!
//! The Ray-Traced engine and an HDR environment (`UNSUPPORTED_REQUEST`; the pass is studio-lit
//! and the viewer then keeps those tiles on its own lane), and anything that breaks a limit
//! (`VALIDATION_FAILED`, see `validate::validate_live_pass`). A zoned scene needs the
//! `ZoningPayload` the viewer sends just ahead of the request.

use super::{
    requests::{RequestContext, TRACE_PANIC_CODE, VALIDATION_FAILED_CODE},
    watch::{Watched, serve_while_watching},
};
use crate::{
    assets, render_core,
    stream_emit::{TimeoutRead, TimeoutWrite},
    validate,
};
use glam::Vec3;
use pleochroma::optics::raytracer::FrameSolveReport;
use pleochroma_net::messages::{
    LivePassHeader, LivePassRequest, LostLight, NetError, StreamEvent, encode_live_sums,
};
use std::{
    io::{Read, Write},
    sync::atomic::AtomicBool,
    time::Instant,
};

/// How the helper thread's pass ended.
enum Traced {
    /// Every live pixel's pair, in payload order, and what the pass lost to failed field
    /// solves.
    Done(Vec<(Vec3, Vec3)>, FrameSolveReport),
    /// `cancel` was raised first.
    Cancelled,
    /// The tracer panicked on a scene that passed validation.
    Panicked,
    /// The scene's Stone Shadow cannot be built; the request is refused with this sentence.
    Refused(&'static str),
    /// The peer closed the connection; nothing is written to it.
    PeerClosed,
    /// The system refused the helper's thread; nothing was traced.
    NotStarted(String),
}

/// What the pass itself returns: the pixels, `None` for a cancel, or the refusal sentence.
type PassResult = Result<Option<(Vec<(Vec3, Vec3)>, FrameSolveReport)>, &'static str>;

/// The pass proper: validates the camera, resolves the tray and traces on the GPU or the CPU.
fn render_pass(
    (gpu, frames, threads): (
        &pleochroma::renderer::gpu_backend::GpuBackend,
        &render_core::live::ConnectionFrames,
        usize,
    ),
    request: &LivePassRequest,
    live: &pleochroma::renderer::adaptive::LiveTiles,
    cancel: &AtomicBool,
) -> PassResult {
    // A scene whose camera is not valid is refused here, so a `None` from the pass below
    // always means a cancel.
    if render_core::scene_camera(&request.scene).is_err() {
        return Err("the scene's camera is not valid");
    }
    // The Stone Shadow and the Tray Reflection, resolved once for the pass. A live pass is a
    // finished picture, so it takes the Final map (no intent). It is built on this helper
    // thread so the heartbeats cover the build.
    let tray = match assets::resolve_tray(&request.scene, None, cancel) {
        Ok(tray) => tray,
        Err(assets::TrayStop::Cancelled) => return Ok(None),
        Err(assets::TrayStop::Refused(message)) => return Err(message),
    };
    // A request that asks for a path cache (the flag bit of its id) gets this worker's own
    // cache of the tiles it is given; without the flag the pass is the plain one.
    let trace = if request.path_cache() {
        render_core::live_cache::trace_live_pass_cached_on
    } else {
        render_core::live::trace_live_pass_on
    };
    let mut lost = FrameSolveReport::default();
    let pixels = trace(
        // The GPU buffers of a pass belong to this connection (`RequestContext::frames`).
        (gpu, frames),
        &request.scene,
        live,
        (request.first_sample, request.samples),
        threads,
        cancel,
        (tray.view(), &mut lost),
    );
    Ok(pixels.map(|pixels| (pixels, lost)))
}

/// Runs `pass` on a helper thread and keeps the connection alive meanwhile.
///
/// Production passes [`render_pass`]; a test passes a closure of its own (one that panics, for
/// instance).
///
/// Returns how the pass ended, or the transport error that ended the wait (the helper is then
/// cancelled and joined first).
fn trace_while_watching<S, P>(
    stream: &mut S,
    request: &LivePassRequest,
    cancel: &AtomicBool,
    pass: P,
    replies: &crate::serve::ReplyWrites,
) -> Result<Traced, NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    P: FnOnce() -> PassResult + Send,
{
    let watched = serve_while_watching(stream, request.request_id, cancel, pass, replies)?;
    Ok(match watched {
        Watched::Done(Ok(Some((pixels, lost)))) => Traced::Done(pixels, lost),
        Watched::Done(Ok(None)) => Traced::Cancelled,
        Watched::Done(Err(message)) => Traced::Refused(message),
        Watched::Panicked => Traced::Panicked,
        Watched::PeerClosed => Traced::PeerClosed,
        Watched::NotStarted(error) => Traced::NotStarted(error),
    })
}

/// Writes the reply to how the pass ended; a peer that closed gets nothing and the connection
/// ends cleanly.
fn write_traced<S: Write + TimeoutWrite, C: crate::blocks::clock::Clock>(
    stream: &mut S,
    replies: &crate::serve::ReplyWrites<C>,
    request: &LivePassRequest,
    traced: Traced,
) -> Result<(), NetError> {
    let request_id = request.request_id;
    match traced {
        // The peer is gone: there is nobody to answer.
        Traced::PeerClosed => Ok(()),
        Traced::Done(pixels, lost) => {
            let payload = encode_live_sums(&pixels);
            let live_pixels = u32::try_from(pixels.len()).unwrap_or(u32::MAX);
            let header = LivePassHeader {
                request_id,
                first_sample: request.first_sample,
                samples: request.samples,
                live_pixels,
                payload_len: u32::try_from(payload.len()).unwrap_or(u32::MAX),
                lost: LostLight::of_report(&lost, u64::from(live_pixels)),
            };
            replies.event(stream, &StreamEvent::LivePass(header), Some(&payload))
        }
        Traced::Cancelled => replies.write_cancelled(stream, request_id),
        Traced::NotStarted(error) => {
            tracing::warn!(request_id, %error, "no thread for a live pass");
            let (code, message) = crate::serve::no_thread::refusal("live pass", &error);
            replies.write_error(stream, code, message, request_id)
        }
        Traced::Refused(message) => {
            tracing::info!(request_id, reason = message, "refusing a live pass");
            replies.write_error(
                stream,
                VALIDATION_FAILED_CODE,
                message.to_owned(),
                request_id,
            )
        }
        Traced::Panicked => {
            tracing::warn!(
                request_id,
                first_sample = request.first_sample,
                samples = request.samples,
                "tracing a live pass panicked for a request that passed validation"
            );
            replies.write_error(
                stream,
                TRACE_PANIC_CODE,
                "internal error while tracing this live pass".to_owned(),
                request_id,
            )
        }
    }
}

/// Serves one `LivePassRequest` on this machine's own lane (see the module doc comment).
///
/// # Errors
///
/// [`NetError`] for a transport-level failure. A refused request or a caught tracer panic is
/// answered with a `StreamEvent::Error` and is not an error return.
pub(super) fn serve_live_pass<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    mut request: LivePassRequest,
    ctx: &RequestContext<'_>,
) -> Result<(), NetError> {
    let request_id = request.request_id;
    // Re-attach the zones the viewer sent ahead of this request (they are `serde(skip)` in the
    // scene). A payload that does not fit refuses the request.
    if let Err(message) = crate::serve::zoning::attach_to_render(request_id, &mut request.scene) {
        return ctx.timeouts.standing_replies().write_error(
            stream,
            VALIDATION_FAILED_CODE,
            message,
            request_id,
        );
    }
    let live = match validate::validate_live_pass_with(&request, |r| ctx.frames.live_tiles(r)) {
        Ok(live) => live,
        Err(refusal) => {
            tracing::info!(
                request_id,
                reason = refusal.message(),
                "refusing a live pass"
            );
            return ctx.timeouts.standing_replies().write_error(
                stream,
                refusal.code(),
                refusal.message().to_owned(),
                request_id,
            );
        }
    };

    // Validated: the scene is traced as its posed scene.
    crate::render_core::pose::apply_pose(&mut request.scene);

    let started = Instant::now();
    let cancel = AtomicBool::new(false);
    ctx.timeouts.arm_request_write(stream);
    let gpu: &pleochroma::renderer::gpu_backend::GpuBackend = ctx.gpu;
    let (frames, threads) = (&ctx.frames, ctx.threads);
    let pass = || render_pass((gpu, frames, threads), &request, &live, &cancel);
    let replies = ctx.timeouts.replies(ctx.timeouts.request_write);
    let result = match trace_while_watching(stream, &request, &cancel, pass, &replies) {
        Err(e) => Err(e),
        Ok(traced) => write_traced(stream, &replies, &request, traced),
    };
    ctx.timeouts.arm_standing_write(stream);
    tracing::info!(
        request_id,
        size = %format_args!("{}x{}", request.scene.width, request.scene.height),
        live_tiles = live.indices().len(),
        samples = request.samples,
        elapsed = ?started.elapsed(),
        "worker: served a live pass"
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::renderer::adaptive::LiveTiles;
    use pleochroma_net::messages::LiveTileSet;

    fn request() -> LivePassRequest {
        let scene = crate::test_support::scene(16, 8);
        let live = LiveTiles::from_indices(scene.width, scene.height, 8, vec![0]);
        LivePassRequest {
            request_id: 4,
            scene,
            first_sample: 0,
            samples: 2,
            live: LiveTileSet::from_live(&live),
        }
    }

    /// A pass that ended because the peer closed the connection writes nothing, `DONE` included
    /// (the writer does write for every other ending: a finished pass is a `LIVE_PASS` event).
    #[test]
    fn a_pass_that_ended_by_the_peer_closing_writes_nothing() {
        let mut closed = Vec::new();
        write_traced(
            &mut closed,
            &crate::serve::ConnectionTimeouts::default().standing_replies(),
            &request(),
            Traced::PeerClosed,
        )
        .expect("nothing to fail");
        assert!(closed.is_empty(), "{} bytes were written", closed.len());

        let mut finished = Vec::new();
        write_traced(
            &mut finished,
            &crate::serve::ConnectionTimeouts::default().standing_replies(),
            &request(),
            Traced::Done(Vec::new(), FrameSolveReport::default()),
        )
        .expect("a vector");
        let (event, _) = pleochroma_net::messages::read_stream_event(&mut finished.as_slice())
            .expect("a finished pass is answered");
        assert!(matches!(event, StreamEvent::LivePass(_)), "{event:?}");
    }

    /// Fails when a pass's reply drops what the pass lost, or names a loss for a clean one.
    #[test]
    fn a_live_pass_reply_tells_what_the_pass_lost() {
        for (solves, pixels) in [(0, 0), (9, 3)] {
            let mut lost = FrameSolveReport::default();
            lost.add_counts(solves, pixels);
            let mut out = Vec::new();
            write_traced(
                &mut out,
                &crate::serve::ConnectionTimeouts::default().standing_replies(),
                &request(),
                Traced::Done(vec![(Vec3::ONE, Vec3::ONE); 64], lost),
            )
            .expect("a vector");
            let (event, _) = pleochroma_net::messages::read_stream_event(&mut out.as_slice())
                .expect("a finished pass is answered");
            let StreamEvent::LivePass(header) = event else {
                panic!("expected LIVE_PASS, got {event:?}");
            };
            assert_eq!(
                (header.lost.solves, u64::from(header.lost.pixels)),
                (solves, pixels)
            );
        }
    }

    #[test]
    fn the_live_pass_header_and_pixel_payload_share_one_deadline() {
        let request = request();
        let pixels = vec![(Vec3::new(1.0, 2.0, 3.0), Vec3::splat(4.0)); 64];
        let payload = encode_live_sums(&pixels);
        let event = StreamEvent::LivePass(LivePassHeader {
            request_id: request.request_id,
            first_sample: request.first_sample,
            samples: request.samples,
            live_pixels: 64,
            payload_len: u32::try_from(payload.len()).unwrap(),
            lost: LostLight::NONE,
        });
        super::super::watch::assert_payload_deadline(&event, &payload, |peer, replies| {
            let lost = FrameSolveReport::default();
            write_traced(peer, replies, &request, Traced::Done(pixels, lost))
        });
    }

    #[test]
    fn the_live_pass_answer_stops_at_the_request_write_deadline() {
        use crate::{
            blocks::clock::Clock,
            test_support::{clock::ManualClock, trickle::TricklePeer},
        };
        use std::time::Duration;
        let clock = ManualClock::new();
        let start = clock.now();
        let bound = Duration::from_secs(5);
        let replies = crate::serve::ConnectionTimeouts::default()
            .replies(bound)
            .on_clock(&clock);
        let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());
        let traced = Traced::Done(Vec::new(), FrameSolveReport::default());
        let error = write_traced(&mut peer, &replies, &request(), traced)
            .expect_err("the whole reply must time out");
        assert!(error.to_string().contains("deadline exceeded"), "{error}");
        assert_eq!(clock.now() - start, bound);
        assert_eq!(peer.taken, 5);
        assert_eq!(peer.write_timeout, Some(bound));
    }

    /// A peer whose input is one `PING` and nothing else: reads see "nothing yet" afterwards.
    struct PingPeer {
        input: std::io::Cursor<Vec<u8>>,
        out: Vec<u8>,
        /// Told once, on the first write: the answer to the ping is out.
        written: std::sync::mpsc::Sender<()>,
    }

    impl Read for PingPeer {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.input.read(buf)? {
                0 if !buf.is_empty() => Err(std::io::ErrorKind::WouldBlock.into()),
                n => Ok(n),
            }
        }
    }

    impl Write for PingPeer {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let _ = self.written.send(());
            self.out.write(buf)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutRead for PingPeer {
        fn set_read_timeout(
            &mut self,
            _duration: Option<std::time::Duration>,
        ) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutWrite for PingPeer {
        fn set_write_timeout(
            &mut self,
            _duration: Option<std::time::Duration>,
        ) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A peer that has closed: every read is the end of the stream; what is written is kept.
    struct ClosedPeer {
        out: Vec<u8>,
        reads: u32,
    }

    impl Read for ClosedPeer {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            self.reads += 1;
            Ok(0)
        }
    }

    impl Write for ClosedPeer {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.out.write(buf)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutRead for ClosedPeer {
        fn set_read_timeout(
            &mut self,
            _duration: Option<std::time::Duration>,
        ) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutWrite for ClosedPeer {
        fn set_write_timeout(
            &mut self,
            _duration: Option<std::time::Duration>,
        ) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A peer that closes mid-pass is mapped from
    /// `Watched::PeerClosed` to `Traced::PeerClosed` by `trace_while_watching`, the pass
    /// helper is cancelled (it ends only by that flag here), and nothing is written to the
    /// closed connection. Fails when the mapping line yields `Traced::Cancelled`, which would
    /// write a `DONE { cancelled }` to a closed peer.
    #[test]
    fn a_peer_closing_mid_pass_is_traced_as_peer_closed_and_nothing_is_written() {
        let mut peer = ClosedPeer {
            out: Vec::new(),
            reads: 0,
        };
        let request = request();
        let cancel = AtomicBool::new(false);
        let pass = || -> PassResult {
            while !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::yield_now();
            }
            Ok(None)
        };
        let timeouts = crate::serve::ConnectionTimeouts::default();
        let replies = timeouts.replies(timeouts.request_write);

        let traced = trace_while_watching(&mut peer, &request, &cancel, pass, &replies)
            .expect("a closed peer is not a transport error");
        assert!(matches!(traced, Traced::PeerClosed));
        write_traced(&mut peer, &replies, &request, traced).expect("nothing to fail");
        assert!(peer.out.is_empty(), "{} bytes were written", peer.out.len());
    }

    #[test]
    fn a_live_pass_without_a_thread_is_refused_and_the_connection_stays() {
        let mut peer = ClosedPeer {
            out: Vec::new(),
            reads: 0,
        };
        let cancel = AtomicBool::new(false);
        let timeouts = crate::serve::ConnectionTimeouts::default();
        let watched = super::super::watch::serve_while_watching_with(
            &crate::blocks::thread_start::RefusingThreads::always(),
            &mut peer,
            4,
            &cancel,
            || 7_u32,
            &timeouts.replies(timeouts.request_write),
        )
        .expect("no transport error");
        assert!(matches!(watched, Watched::NotStarted(_)), "{watched:?}");
        assert_eq!(peer.reads, 0);

        let mut out = Vec::new();
        write_traced(
            &mut out,
            &timeouts.standing_replies(),
            &request(),
            Traced::NotStarted("no threads".to_owned()),
        )
        .expect("a vector takes it");
        let mut rest = out.as_slice();
        let (event, _) = pleochroma_net::messages::read_stream_event(&mut rest)
            .expect("the refusal is an event");
        let StreamEvent::Error(error) = event else {
            panic!("expected an error, got {event:?}");
        };
        assert_eq!(
            (error.code, error.request_id),
            (
                pleochroma_net::messages::error_codes::NO_RENDER_CAPACITY,
                Some(4)
            )
        );
        assert!(error.message.contains("live pass"), "{}", error.message);
        assert_eq!(rest, [] as [u8; 0]);
    }

    /// A tracer that panics ends the request with exactly one `TRACE_PANIC` error naming the
    /// request, and the connection stays usable: the `PING` that arrived meanwhile has its `PONG`
    /// ahead of the error. Fails when `trace_while_watching` lets the panic escape, drops it
    /// silently, or writes the error twice or under another id.
    #[test]
    fn a_panicking_tracer_gives_one_trace_panic_error_and_the_ping_its_pong() {
        let mut input = Vec::new();
        pleochroma_net::messages::write_message(
            &mut input,
            &pleochroma_net::messages::ClientMessage::Ping { nonce: 9 },
        )
        .expect("a vector takes it");
        let (written, answered) = std::sync::mpsc::channel::<()>();
        let mut peer = PingPeer {
            input: std::io::Cursor::new(input),
            out: Vec::new(),
            written,
        };
        let request = request();
        let cancel = AtomicBool::new(false);
        let pass = move || -> PassResult {
            // Fail only once the connection thread has answered the ping.
            let _ = answered.recv();
            panic!("the tracer failed")
        };

        let timeouts = crate::serve::ConnectionTimeouts::default();
        let replies = timeouts.replies(timeouts.request_write);
        let traced = trace_while_watching(&mut peer, &request, &cancel, pass, &replies)
            .expect("no transport error");
        assert!(matches!(traced, Traced::Panicked));
        write_traced(&mut peer, &replies, &request, traced).expect("a vector takes it");

        let mut remaining = peer.out.as_slice();
        let mut errors = 0;
        let mut pongs = 0;
        while !remaining.is_empty() {
            let (event, _) = pleochroma_net::messages::read_stream_event(&mut remaining)
                .expect("every written event decodes");
            match event {
                StreamEvent::Pong { nonce } => {
                    assert_eq!(nonce, 9);
                    pongs += 1;
                }
                StreamEvent::Error(error) => {
                    assert_eq!(error.code, TRACE_PANIC_CODE);
                    assert_eq!(error.request_id, Some(request.request_id));
                    errors += 1;
                }
                StreamEvent::Progress(_) => {}
                other => panic!("unexpected event {other:?}"),
            }
        }
        assert_eq!((errors, pongs), (1, 1));
    }
}
