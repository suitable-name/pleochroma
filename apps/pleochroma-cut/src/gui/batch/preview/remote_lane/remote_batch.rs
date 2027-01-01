//! One remote dispatcher's BATCHED mode: a persistent connection, whole
//! designs per request, and the next request queued while the current one traces.
//!
//! The single-picture mode in the parent module opens a fresh connection per picture and
//! lets a GPU worker go idle between pictures. Here the dispatcher
//!
//! 1. claims up to `LaneShared::remote_batch_size` pictures from the shared queue, taking
//!    BOTH views of a design together (`WorkQueue::claim_shared_batch`),
//! 2. resolves each design once and sends the pictures as one `BatchRenderRequest` on its
//!    one `BatchClient` connection,
//! 3. keeps as many pictures outstanding as the worker's batch credits allow, claiming and
//!    sending the next request the moment enough credits are free, and
//! 4. saves each picture as its PNG arrives (`finish_item_at_revision`, the same path a
//!    local render takes).
//!
//! # Credits
//!
//! A worker's `WELCOME` carries `batch_credits`: the outstanding ITEMS it accepts across the
//! connection's batches. The dispatcher tracks `outstanding` items (`Credits`), sends a
//! request whenever the free credits reach a small request, and tops up on every
//! `BATCH_ITEM_DONE` / `BATCH_ITEM_FAILED` without waiting for `BATCH_DONE`; the
//! unanswered items of a cancelled batch return their credits at its `BATCH_DONE`. One
//! look-ahead request (designs resolved, items built, size-checked) is kept ready so a refill
//! is just a send; it is built only while the shared pool holds more than twice the credits,
//! so the local producers keep the tail. The credits are known only after the first connect,
//! so the opening request is claimed at the batch size and trimmed to the credits. A server
//! that grants no credits takes no batches; a coordinator's grant works the same as a worker's.
//!
//! # Failure policy
//!
//! A picture that comes back failed, a batch that ends with pictures unanswered and a request
//! refused for any reason but being unsupported hand the affected pictures back to the local
//! pile under `Both` and count them failed under `RemoteOnly` (`dispose_unrendered`) unless the
//! batch was cancelled. The pictures of a lost connection or a missed deadline go back to the
//! shared pool once under `RemoteOnly` (`retry_or_dispose`); without a connection a picture was
//! never sent and goes back as it is. A dispatcher that gives the remote up there
//! (`LaneShared::remote_over`) leaves what is unsent not reached. A picture that is not a
//! readable PNG of the batch's size is handled like one the worker failed. A picture the batch request cannot carry (a zoned
//! picture for a worker without the zoning capability, an item alone over one request) is no failure
//! of the remote, and neither is a request that was refused on this computer: under `Both` it goes
//! to the local pile, under `RemoteOnly` to a single-picture remote request (`refuse_for_batch`,
//! served by `serve_singles` once no flight is outstanding). A `Run` hands back whatever it still
//! holds when it is dropped, an unwind included (`release_all`): the pictures in the air are
//! disposed of and the unsent ones go back to the shared pool (`settle_unsent`). The look-ahead is built one
//! design per pass of the run loop (`lookahead_step`), after the poll and the deadline check. The
//! backoff counts one failure for a lost connection, whatever it carried, and one for each batch
//! the server ended or refused; a picture the worker merely failed (an invalid scene, say) is
//! logged and handed back without touching the backoff, because the connection itself is
//! healthy. While the backoff asks for a rest no request is sent; the flights in the air are
//! polled on.
//!
//! # Deadlines and cancel
//!
//! [`BatchWatch`] holds the stall window (no item event, and no heartbeat whose samples or
//! image rows grew, for 60 s) and a wall allowance per batch scaled by its picture count, started when the batch
//! reaches the front of the worker's queue. A missed deadline cancels every outstanding
//! batch, gives the worker `PREVIEW_CANCEL_ACK_WAIT` to answer, then drops the connection.
//! The batch's Cancel does the same, minus the failure: a design whose two pictures came back
//! before it is stored, the pictures in the air have no outcome, and the unsent ones go back to
//! the pool.
//!
//! # Workers that cannot take a batch
//!
//! A server that grants no batch credits (`BatchClient::takes_batches`), or answers
//! `UNSUPPORTED_REQUEST`, takes no batch. Either way the dispatcher returns
//! [`BatchExit::UseSingle`] and the parent module serves the remaining pictures one at a
//! time. The pictures of a batch refused that way are not failures (`retire_refused_batch`):
//! the ones still unanswered go to the local pile under `Both` and to one request each, made by
//! the single-picture loop, under `RemoteOnly`.

use super::{
    LaneHealth, MetServer, RemoteSide, dispose_unrendered, is_over, note_failure, note_success,
    render_item_remote, show_rest, wait_out_failures,
};
use crate::{
    MainWindow,
    bridge::{
        preview_render::{self, PreviewView},
        preview_wait::RemoteShortfall,
        remote::remote_render::{BatchEvent, BatchWatch, RemoteError},
    },
    gui::batch::{
        preview::engine::{
            BatchContext, LaneShared, PreviewItem, RecordRevision, ResolvedDesign,
            finish_item_at_revision, push_progress, update_remote,
        },
        remote_backoff::{REMOTE_WAIT_SLICE, wait_unless},
    },
    settings::WorkerSettings,
};
use pleochroma::optics::raytracer::FrameSolveReport;
use pleochroma_net::messages::{BATCH_ITEMS_BUDGET, BatchItem, error_codes};
use slint::Weak;
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use tracing::{info, warn};

mod build;
mod connection;
mod endings;
mod handback;
mod link;
mod queue_ops;
#[cfg(test)]
mod refusal_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod script;

use connection::Connection;
use link::{BatchLink, connect_client};

/// How long one poll for the next reply waits.
const POLL: Duration = Duration::from_millis(100);

/// How a dispatcher's batched mode ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BatchExit {
    /// The shared queue is drained (or the batch cancelled); nothing is left to do.
    Finished,
    /// The server takes no batches (no credits, or `UNSUPPORTED_REQUEST`); serve the rest one
    /// picture at a time.
    UseSingle,
}

/// One picture ready to send: the queue item, its wire item, the design revision it was
/// resolved at, the design's title and the wire item's serialized length, measured once when
/// it is built.
type Sendable = (PreviewItem, BatchItem, RecordRevision, String, usize);

/// One picture of a batch in flight.
struct FlightItem {
    item: PreviewItem,
    item_id: u32,
    revision: RecordRevision,
    /// Answered (saved, failed or handed back) -- never settled twice.
    answered: bool,
}

/// One `BatchRenderRequest` awaiting its replies.
struct Flight {
    batch_id: u32,
    items: Vec<FlightItem>,
}

/// What launching a claim came to.
enum Launch {
    /// Sent; the flight is outstanding.
    Sent(Flight),
    /// Nothing was left to send (every picture was handed back already).
    NothingSent,
    /// The server takes no batches (no credits); the claim went back to the queue.
    UseSingle,
    /// The connection failed; the claim was handed back and the failure noted.
    Failed,
}

/// How a batched run makes its connection to the worker.
type Connect<'a> =
    dyn Fn(&WorkerSettings, &AtomicBool) -> Result<Box<dyn BatchLink>, RemoteError> + 'a;

/// Waits this long, or until the closure says stop.
type Pause<'a> = dyn Fn(Duration, &dyn Fn() -> bool) + 'a;

/// How one picture is rendered on a connection of its own.
pub(super) type RenderSingle<'a> = dyn Fn(
        &BatchContext<'_>,
        &WorkerSettings,
        &ResolvedDesign,
        PreviewView,
        &AtomicBool,
    ) -> Result<(Vec<u8>, FrameSolveReport), RemoteShortfall>
    + 'a;

/// What a remote dispatcher reaches its server and its clock through: [`REAL_IO`], or a test's
/// script.
#[derive(Clone, Copy)]
pub(super) struct RemoteIo<'a> {
    /// Makes the batch connection.
    connect: &'a Connect<'a>,
    /// Renders one picture on its own connection.
    render: &'a RenderSingle<'a>,
    /// The run's clock, read by every deadline and by the back-off.
    clock: &'a dyn Fn() -> Instant,
    /// Waits out a rest.
    pause: &'a Pause<'a>,
    /// The bytes the items of one request may take together.
    request_budget: usize,
}

impl<'a> RemoteIo<'a> {
    /// The single-picture renderer.
    pub(super) const fn render(&self) -> &'a RenderSingle<'a> {
        self.render
    }

    /// The clock's time.
    pub(super) fn now(&self) -> Instant {
        (self.clock)()
    }

    /// Waits `total`, or until `stop` says so.
    pub(super) fn pause(&self, total: Duration, stop: &dyn Fn() -> bool) {
        (self.pause)(total, stop);
    }
}

/// The pause of [`REAL_IO`]: a sliced sleep.
fn real_pause(total: Duration, stop: &dyn Fn() -> bool) {
    wait_unless(total, REMOTE_WAIT_SLICE, stop);
}

/// The real connection, renderer, clock and pause.
pub(super) const REAL_IO: RemoteIo<'static> = RemoteIo {
    connect: &connect_client,
    render: &render_item_remote,
    clock: &Instant::now,
    pause: &real_pause,
    request_budget: BATCH_ITEMS_BUDGET,
};

/// The state of one dispatcher's batched run.
struct Run<'r, 's> {
    shared: &'r LaneShared<'s>,
    ui_weak: &'r Weak<MainWindow>,
    worker: &'r WorkerSettings,
    fallback_to_local: bool,
    health: &'r mut LaneHealth,
    /// Whom to tell about the first connection; taken once.
    met: Option<&'r MetServer<'r>>,
    /// How the server is reached, and the clock.
    io: RemoteIo<'r>,
    /// The batch connection and what lives with it; `None` before the first request and after
    /// a loss.
    connection: Option<Connection>,
    /// A worker answered `UNSUPPORTED_REQUEST`: finish what is in flight, then go single.
    unsupported: bool,
    /// The look-ahead: claimed, resolved and size-checked pictures waiting for credits. Empty
    /// until the first connect; handed back whenever the run ends.
    ready: Vec<Sendable>,
    /// Pictures the batch request cannot carry under `RemoteOnly` (no local lane to take them): they
    /// go to the single-picture remote path once no flight is outstanding, never counted failed
    /// unsent.
    singles: VecDeque<PreviewItem>,
    /// The number of failures the status line speaks of while the sending rests.
    rest_shown: Option<u32>,
}

/// Runs the batched mode for one dispatcher until the queue is drained, the batch is
/// cancelled or the worker turns out not to take batches.
pub(super) fn run_batch_loop<'r>(
    shared: &'r LaneShared<'_>,
    ui_weak: &'r Weak<MainWindow>,
    side: RemoteSide<'r>,
    health: &'r mut LaneHealth,
    met: Option<&'r MetServer<'r>>,
    io: RemoteIo<'r>,
) -> BatchExit {
    let mut run = Run {
        shared,
        ui_weak,
        worker: side.worker,
        fallback_to_local: side.fallback_to_local,
        health,
        met,
        io,
        connection: None,
        unsupported: false,
        ready: Vec::new(),
        singles: VecDeque::new(),
        rest_shown: None,
    };
    let exit = run.run();
    run.settle_unsent();
    exit
    // `run` is dropped here -- or by an unwind anywhere above -- and its `Drop` hands back every
    // picture still unsettled, so no exit path leaves a flight, the look-ahead or a refused picture
    // unaccounted for.
}

impl Run<'_, '_> {
    fn push(&self) {
        push_progress(
            self.ui_weak,
            self.shared.design_total,
            self.shared.local_lane_total,
            self.shared.progress,
        );
    }

    /// The run's clock.
    fn now(&self) -> Instant {
        self.io.now()
    }

    fn cancelled(&self) -> bool {
        self.shared.cancel.load(Ordering::Relaxed)
    }

    fn nothing_in_the_air(&self) -> bool {
        self.connection
            .as_ref()
            .is_none_or(|connection| connection.flights.is_empty())
    }

    /// How long the back-off still asks to leave the remote alone; `None` when a request may go
    /// out.
    fn rest(&self) -> Option<Duration> {
        self.health.backoff.wait_needed(self.now())
    }

    /// Without a local lane, whether the run still holds pictures nobody else will draw.
    fn holds_work(&self) -> bool {
        !(self.fallback_to_local || self.singles.is_empty() && self.ready.is_empty())
    }

    fn run(&mut self) -> BatchExit {
        loop {
            if self.nothing_in_the_air() {
                if self.unsupported {
                    return BatchExit::UseSingle;
                }
                wait_out_failures(
                    self.shared,
                    self.ui_weak,
                    &self.health.backoff,
                    &self.io,
                    self.holds_work(),
                );
                if is_over(self.shared) {
                    return BatchExit::Finished;
                }
                self.serve_singles();
            }
            if let Some(exit) = self.top_up() {
                return exit;
            }
            if self.nothing_in_the_air() {
                if is_over(self.shared)
                    || (self.shared.queue.shared_is_empty() && !self.holds_work())
                {
                    return BatchExit::Finished;
                }
                continue;
            }
            self.pass_on_cancel();
            self.poll_once();
            self.check_deadlines();
            // After the poll and the deadlines: the look-ahead grows one design per pass, so
            // replies and deadlines are never held up by a whole request's worth of resolving.
            self.lookahead_step();
        }
    }

    /// Claims and sends requests while the worker has credits for them. `Some(exit)` ends the
    /// run.
    ///
    /// Without a connection the next request is claimed at the batch size (and trimmed to the
    /// credits once the handshake grants them); with one the worker is topped up by items.
    fn top_up(&mut self) -> Option<BatchExit> {
        if self.connection.is_none()
            && let Some(exit) = self.open()
        {
            return Some(exit);
        }
        if self.connection.is_some() {
            self.top_up_credits()
        } else {
            None
        }
    }

    /// The opening request of the run: claims one request of the batch size and sends it,
    /// which connects and learns the worker's credits.
    fn open(&mut self) -> Option<BatchExit> {
        if is_over(self.shared)
            || self.unsupported
            || self.rest().is_some()
            || !self.nothing_in_the_air()
        {
            return None;
        }
        let claimed = self.claim_request(self.shared.remote_batch_size.max(1));
        if claimed.is_empty() {
            return None;
        }
        match self.launch(claimed) {
            Launch::Sent(flight) => self.record(flight),
            Launch::NothingSent | Launch::Failed => {}
            Launch::UseSingle => return Some(BatchExit::UseSingle),
        }
        None
    }

    /// The credit rule: sends a request whenever the free credits reach one, then rebuilds
    /// the look-ahead so the next refill is just a send.
    fn top_up_credits(&mut self) -> Option<BatchExit> {
        while !is_over(self.shared) && !self.unsupported {
            if let Some(delay) = self.rest() {
                let failures = self.health.backoff.consecutive_failures();
                if self.rest_shown != Some(failures) {
                    show_rest(self.shared, self.ui_weak, failures, delay);
                    self.rest_shown = Some(failures);
                }
                break;
            }
            self.rest_shown = None;
            let batch_size = self.shared.remote_batch_size;
            let Some(want) = self
                .connection
                .as_ref()
                .and_then(|connection| connection.credits.want(batch_size))
            else {
                break;
            };
            let Some(sendable) = self.take_request(want) else {
                break;
            };
            match self.launch_sendable(sendable) {
                Launch::Sent(flight) => self.record(flight),
                Launch::NothingSent => {}
                Launch::UseSingle => return Some(BatchExit::UseSingle),
                Launch::Failed => break,
            }
        }
        None
    }

    /// Records a sent flight on the connection that carried it.
    fn record(&mut self, flight: Flight) {
        let now = self.now();
        if let Some(connection) = self.connection.as_mut() {
            connection.push(flight, now);
        }
    }

    /// Claims up to `max` pictures from the shared pool, both views of a design together.
    fn claim_request(&self, max: usize) -> Vec<PreviewItem> {
        self.shared
            .queue
            .claim_shared_batch(max, |a: &PreviewItem, b: &PreviewItem| {
                a.entry_id == b.entry_id
            })
    }

    /// Resolves the claim's designs, builds and sends the request.
    fn launch(&mut self, claimed: Vec<PreviewItem>) -> Launch {
        let mut sendable = self.build_sendable(claimed);
        if sendable.is_empty() {
            return Launch::NothingSent;
        }
        self.trim_to_request_cap(&mut sendable);
        self.launch_sendable(sendable)
    }

    /// Connects when needed, drops the pictures this worker cannot take and sends the rest.
    fn launch_sendable(&mut self, sendable: Vec<Sendable>) -> Launch {
        if sendable.is_empty() {
            return Launch::NothingSent;
        }

        if self.connection.is_none() {
            let client = match (self.io.connect)(self.worker, self.shared.cancel) {
                Ok(client) => client,
                Err(e) => {
                    self.health.failed_dials = self.health.failed_dials.saturating_add(1);
                    return self.fail_launch(sendable, &RemoteShortfall::Failed(e.to_string()));
                }
            };
            self.health.failed_dials = 0;
            if !client.takes_batches() {
                info!("preview batch: the remote takes no batches; sending pictures singly");
                let items: Vec<PreviewItem> = sendable.into_iter().map(|(i, ..)| i).collect();
                self.shared.queue.return_to_shared_front(items);
                // Told after the claim is back, so the dispatchers this starts find it.
                if let Some(met) = self.met.take() {
                    met(client.streams_batches());
                }
                return Launch::UseSingle;
            }
            self.connection = Some(Connection::new(client));
        }

        // A zoned picture goes only to a worker that advertised the zoning capability.
        let mut sendable = self.without_unsupported_zoned(sendable);
        // The request never exceeds the free credits (the opening request was claimed before
        // they were known).
        self.trim_to_credits(&mut sendable);
        // Told once, after the excess of the opening claim is back in the pool, so the
        // dispatchers this starts find it.
        if let Some(connection) = &self.connection
            && let Some(met) = self.met.take()
        {
            met(connection.link.streams_batches());
        }
        if sendable.is_empty() {
            return Launch::NothingSent;
        }

        self.send_request(sendable)
    }

    /// Builds the request from the pictures that remain, sends it and records the flight.
    fn send_request(&mut self, sendable: Vec<Sendable>) -> Launch {
        let titles: Vec<String> = sendable
            .iter()
            .map(|(_, _, _, title, _)| title.clone())
            .collect();
        let mut flight_items = Vec::with_capacity(sendable.len());
        let mut batch_items = Vec::with_capacity(sendable.len());
        let mut handed_back = Vec::new();
        for (index, (item, mut batch_item, revision, ..)) in sendable.into_iter().enumerate() {
            let item_id =
                u32::try_from(index).expect("a batch holds far fewer than u32::MAX items");
            batch_item.item_id = item_id;
            batch_items.push(batch_item);
            handed_back.push(item);
            flight_items.push(FlightItem {
                item,
                item_id,
                revision,
                answered: false,
            });
        }
        let sent = self.connection.as_mut().map_or_else(
            || Err(RemoteError::Io(std::io::ErrorKind::NotConnected.into())),
            |connection| connection.link.send(batch_items),
        );
        match sent {
            Ok(batch_id) => {
                info!(
                    batch_id,
                    pictures = flight_items.len(),
                    "preview batch: sent"
                );
                for title in &titles {
                    update_remote(self.shared.progress, |remote| remote.item_started(title));
                }
                self.push();
                Launch::Sent(Flight {
                    batch_id,
                    items: flight_items,
                })
            }
            Err(error) if error.connection_is_intact() => {
                warn!(%error, pictures = handed_back.len(), "preview batch: the request was not sent");
                for item in handed_back {
                    self.refuse_for_batch(item);
                }
                Launch::NothingSent
            }
            Err(error) => {
                self.end_connection(handed_back, &RemoteShortfall::Failed(error.to_string()));
                Launch::Failed
            }
        }
    }

    /// A connection that could not be made: notes it once and hands the claim back, without a
    /// local lane to the shared pool as it was (nothing was sent).
    fn fail_launch(&mut self, sendable: Vec<Sendable>, shortfall: &RemoteShortfall) -> Launch {
        let items: Vec<PreviewItem> = sendable.into_iter().map(|(item, ..)| item).collect();
        if !items.is_empty() {
            let now = self.now();
            note_failure(
                self.shared,
                self.health,
                self.ui_weak,
                &items,
                shortfall,
                self.fallback_to_local,
                now,
            );
        }
        if self.fallback_to_local {
            for item in items {
                dispose_unrendered(self.shared, self.ui_weak, item, self.fallback_to_local);
            }
        } else {
            self.shared.queue.return_to_shared_front(items);
        }
        Launch::Failed
    }

    /// Forwards the user's Cancel to the worker once.
    fn pass_on_cancel(&mut self) {
        if !self.cancelled() {
            return;
        }
        let now = self.now();
        if let Some(connection) = self.connection.as_mut() {
            connection.pass_on_cancel(now);
        }
    }

    /// Reads at most one reply and applies it.
    fn poll_once(&mut self) {
        let polled = self
            .connection
            .as_mut()
            .map_or(Ok(None), |connection| connection.link.poll(POLL));
        match polled {
            Ok(Some(event)) => self.apply(event),
            Ok(None) => {}
            Err(e) => {
                self.end_connection(Vec::new(), &RemoteShortfall::Failed(e.to_string()));
            }
        }
    }

    /// The watch of the oldest flight, while there is one.
    fn watch_mut(&mut self) -> Option<&mut BatchWatch> {
        self.connection.as_mut()?.watch.as_mut()
    }

    fn apply(&mut self, event: BatchEvent) {
        let now = self.now();
        match event {
            BatchEvent::ItemProgress { .. } => {
                if let Some(watch) = self.watch_mut() {
                    watch.item_event(now);
                }
            }
            // The worker is building its shader cache: alive, so the stall clock restarts and
            // the time does not count toward the batch's wall allowance.
            BatchEvent::Preparing => {
                if let Some(watch) = self.watch_mut() {
                    watch.preparing(now);
                }
            }
            BatchEvent::Heartbeat {
                samples_done,
                rows_done,
            } => {
                if let Some(watch) = self.watch_mut() {
                    watch.heartbeat(samples_done, rows_done, now);
                }
            }
            BatchEvent::ItemDone {
                batch_id,
                item_id,
                png,
                lost_light,
                ..
            } => {
                if let Some(watch) = self.watch_mut() {
                    watch.item_event(now);
                }
                self.settle_picture(batch_id, item_id, Ok((png, lost_light)));
            }
            BatchEvent::ItemFailed {
                batch_id,
                item_id,
                reason,
            } => {
                if let Some(watch) = self.watch_mut() {
                    watch.item_event(now);
                }
                self.settle_picture(batch_id, item_id, Err(reason));
            }
            BatchEvent::BatchDone {
                batch_id,
                cancelled,
            } => {
                let shortfall = if self.cancelled() {
                    RemoteShortfall::Cancelled
                } else if cancelled {
                    RemoteShortfall::Failed("the remote ended the batch by itself".to_owned())
                } else {
                    RemoteShortfall::Failed("the batch ended with pictures unanswered".to_owned())
                };
                self.finish_flight(batch_id, &shortfall);
            }
            BatchEvent::Refused {
                batch_id: Some(batch_id),
                code: error_codes::UNSUPPORTED_REQUEST,
                message,
            } => self.retire_refused_batch(batch_id, &message),
            BatchEvent::Refused {
                batch_id: Some(batch_id),
                message,
                ..
            } => self.finish_flight(batch_id, &RemoteShortfall::Failed(message)),
            BatchEvent::Refused {
                batch_id: None,
                message,
                ..
            } => self.end_connection(Vec::new(), &RemoteShortfall::Failed(message)),
        }
    }

    /// Settles one picture: saves its PNG, or hands a failed one back.
    fn settle_picture(
        &mut self,
        batch_id: u32,
        item_id: u32,
        outcome: Result<(Vec<u8>, bool), String>,
    ) {
        let Some(connection) = self.connection.as_mut() else {
            return;
        };
        let Some(picture) = connection.unanswered(batch_id, item_id) else {
            return;
        };
        picture.answered = true;
        let (item, revision) = (picture.item, picture.revision);
        // The answered item's credit is free again; the run loop tops up on its next pass,
        // before it polls for anything else.
        connection.credits.returned(1);
        update_remote(
            self.shared.progress,
            crate::gui::batch::remote_dispatch::RemoteStatus::item_ended,
        );
        let outcome = outcome.and_then(|(png, lost_light)| {
            preview_render::checked_preview_png(png, self.shared.ctx.preview_size)
                .map(|png| (png, lost_light))
                .map_err(|why| format!("the remote sent a picture that cannot be used: {why}"))
        });
        match outcome {
            Ok((png, lost_light)) => {
                note_success(self.health);
                if lost_light {
                    self.shared.tally.count_lost_picture();
                }
                finish_item_at_revision(
                    self.shared,
                    self.ui_weak,
                    item.entry_id,
                    item.view,
                    Some(png),
                    revision,
                );
            }
            Err(reason) => {
                warn!(
                    entry_id = item.entry_id,
                    view = ?item.view,
                    %reason,
                    "preview batch: the remote could not render a picture; handed back"
                );
                dispose_unrendered(self.shared, self.ui_weak, item, self.fallback_to_local);
            }
        }
        self.push();
    }

}

/// The cleanup guard of a run: however the run ends -- an exit, or an unwind from a panic in a
/// resolve, a save or a send -- the pictures it still holds are handed back, so the batch's
/// accounting never waits for a picture nobody owns any more.
impl Drop for Run<'_, '_> {
    fn drop(&mut self) {
        self.release_all();
    }
}

