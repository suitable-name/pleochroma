//! The viewer side of the router: one viewer connection's batch session.
//!
//! [`serve_batches`] registers a router session and runs the worker's own batch session
//! (admission, heartbeat, write timeout, linger, cancels, per-batch log) over a
//! [`RouterPipeline`] instead of a local pipeline.

use super::manager::Router;
use crate::{
    control::renders::ActiveRenderStart,
    serve::{BatchPipeline, Outgoing, QueuedBatch, serve_batch_session},
    stream_emit::{TimeoutRead, TimeoutWrite},
};
use pleochroma_net::messages::{BatchRenderRequest, ClientMessage, NetError};
use std::{
    io::{Read, Write},
    sync::{
        Arc,
        mpsc::{self, RecvTimeoutError},
    },
    time::Duration,
};

/// What a viewer connection's batch session drives: the router, seen as a pipeline.
struct RouterPipeline {
    /// The shared router.
    router: Arc<Router>,
    /// This connection's id in the router.
    conn: u64,
    /// The events for this connection's wire.
    rx: mpsc::Receiver<Outgoing>,
}

impl BatchPipeline for RouterPipeline {
    fn submit(&mut self, batch: QueuedBatch) {
        self.router.submit(self.conn, batch);
    }

    fn cancel(&mut self, request_id: u32) {
        self.router.cancel(self.conn, request_id);
    }

    fn recv_timeout(&self, wait: Duration) -> Result<Outgoing, RecvTimeoutError> {
        self.rx.recv_timeout(wait)
    }

    fn try_recv(&self) -> Option<Outgoing> {
        self.rx.try_recv().ok()
    }

    fn heartbeat_total(&self) -> u32 {
        self.router.traced_total()
    }

    fn heartbeat_rows(&self) -> u64 {
        self.router.traced_rows()
    }

    fn status_total(&self) -> u32 {
        self.router.session_samples(self.conn)
    }

    fn shutdown(self: Box<Self>, _join: bool) {
        self.router.close_session(self.conn);
    }
}

/// Serves a viewer connection's batches through the router.
///
/// `credits` is what the connection's WELCOME granted. The shared batch session does admission,
/// the heartbeat, cancels and the per-batch log; the router traces the pictures. `listing` is the
/// connection's entry in the render registry: the session lists it from the admission of a batch
/// until the last `BATCH_DONE`, not through the idle linger (the router's own linger setting).
/// `timeouts` are the connection's: the session bounds its writes by `request_write` and puts
/// `standing_write` back.
///
/// # Errors
///
/// [`NetError`] for a transport-level failure of the viewer connection.
pub fn serve_batches<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    first: BatchRenderRequest,
    router: &Arc<Router>,
    credits: u16,
    listing: Option<ActiveRenderStart>,
    timeouts: &crate::serve::ConnectionTimeouts,
) -> Result<Option<ClientMessage>, NetError> {
    let (conn, rx) = router.open_session();
    let pipeline = RouterPipeline {
        router: Arc::clone(router),
        conn,
        rx,
    };
    serve_batch_session(
        stream,
        first,
        credits,
        Box::new(pipeline),
        listing,
        router.linger(),
        timeouts,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        super::lane::{LaneEvent, LaneKind, LaneSink, LaneSpec, PendingLane},
        *,
    };
    use crate::{
        blocks::thread_start::SystemThreads,
        coordinator::{LaneKey, LaneTimeouts, job::LoadBook},
    };
    use pleochroma_net::messages::{Progress, StreamEvent};

    /// A router with one lane whose thread lasts until the router stops it.
    fn router_with_a_lane() -> (Arc<Router>, LaneKey) {
        let timeouts = LaneTimeouts {
            first_event: Duration::from_secs(30),
            liveness: Duration::from_secs(8),
            cancel_wait: Duration::from_secs(10),
        };
        let router = Router::build(
            None,
            None,
            Arc::new(LoadBook::default()),
            timeouts,
            Arc::new(SystemThreads),
        );
        let key = LaneKey::Own;
        let (cmd, commands) = mpsc::channel();
        assert!(router.launch(PendingLane {
            key: key.clone(),
            spec: LaneSpec {
                kind: LaneKind::Own,
                window: 8,
                max_pixels: 1_000_000,
                cmd: cmd.into(),
            },
            body: Box::new(move || {
                let _ = commands.recv();
            }),
        }));
        (router, key)
    }

    #[test]
    fn the_routers_rows_are_what_a_viewers_heartbeat_carries() {
        let (router, key) = router_with_a_lane();
        for rows_done in [100, 140] {
            let progress = StreamEvent::Progress(Progress {
                request_id: 0,
                samples_done: 0,
                rows_done,
            });
            router.on_lane_event(&key, LaneEvent::Item(progress, None));
        }
        let (_events, rx) = mpsc::channel();
        let pipeline = RouterPipeline {
            router: Arc::clone(&router),
            conn: 1,
            rx,
        };
        assert_eq!(pipeline.heartbeat_rows(), 40);
        router.stop();
        assert_eq!(pipeline.heartbeat_rows(), 40, "what was counted stays");
    }
}
