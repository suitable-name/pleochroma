//! The preview batch's REMOTE dispatchers and their failure policy. Apart from `engine.rs`,
//! which keeps the per-item local render and the shared bookkeeping.
//!
//! Every remote failure is logged and counted. Consecutive failures back off (1, 2, 4, 8 s),
//! and the fifth in a row parks the lane for two minutes with one toast (see
//! [`crate::gui::batch::remote_backoff`]). The wait happens BEFORE an item is claimed, so a
//! failing remote never holds work hostage. Without the backoff, a remote that fails fast
//! would drain the shared pool into local retries within seconds.
//!
//! Without a local lane (`RemoteOnly`) a lost connection is tried again: each picture that was on
//! it goes back to the shared pool once. The dispatchers give the remote up, and the batch ends
//! with the reason, after two dials in a row that fail or where `Both` would sit the remote out.
//! A refusal that speaks of the picture only is final for it and counts toward neither.
//!
//! `AppSettings::remote_batch_lanes` dispatchers run this loop at once over the one shared
//! queue (`gui::batch::remote_dispatch`). Each dispatcher runs BATCHED (`remote_batch`: one
//! persistent connection, up to `AppSettings::remote_preview_batch_size` pictures per
//! request, up to the worker's `batch_credits` outstanding items: `credits`) and falls back to
//! one picture per connection only for a server that takes no batches. Unless the cutter chose a
//! lane count, the batch starts with one dispatcher; its first connection tells whether one keeps
//! the server busy, and if not, it starts the others. Each has its own
//! [`LaneHealth`], so the schedule above counts one dispatcher's consecutive failures; the
//! toast is shared and shows once per batch.

use super::engine::{
    BatchContext, LaneShared, PreviewItem, RecordRevision, ResolvedDesign,
    finish_item, finish_item_at_revision, push_progress, resolve_design,
    update_remote,
};
use crate::{
    MainWindow,
    bridge::{
        preview_render::{self, PreviewView},
        preview_wait::RemoteShortfall,
    },
    gui::background::panic_text,
    gui::batch::{
        batch_queue::MayReturn,
        lanes::start_up_to,
        remote_backoff::RemoteBackoff,
        remote_dispatch::RemoteStatus,
        remote_peer::{Back, Notice},
    },
    gui::messages::MessageKind,
    settings::{WorkerSettings, model::effective_remote_batch_lanes},
};
use pleochroma::optics::raytracer::FrameSolveReport;
use slint::Weak;
use std::{
    cell::RefCell,
    io,
    panic::{self, AssertUnwindSafe},
    sync::atomic::{AtomicBool, Ordering},
    thread::ScopedJoinHandle,
    time::{Duration, Instant},
};
use tracing::{debug, info, warn};

mod credits;
mod remote_batch;

use remote_batch::{REAL_IO, RemoteIo, RenderSingle};

/// What one remote attempt on one claimed item came to.
enum Attempt {
    /// The remote produced the PNG.
    Rendered(Vec<u8>),
    /// The remote was tried and fell short; counts against [`LaneHealth`].
    Failed(RemoteShortfall),
    /// The design did not resolve, or the picture may not be drawn by a remote, so nothing was
    /// sent. Says nothing about the remote's health, so it never backs off.
    NotAttempted,
}

/// Called once by the first dispatcher when it has met the server; `true` when one connection
/// keeps the server busy.
pub(super) type MetServer<'a> = dyn Fn(bool) + 'a;

/// The remote side of a batch, the same for every dispatcher.
#[derive(Clone, Copy)]
pub(super) struct RemoteSide<'a> {
    /// The server the pictures are sent to.
    pub(super) worker: &'a WorkerSettings,
    /// Whether a picture the remote did not render goes to the local lane (`Both`).
    pub(super) fallback_to_local: bool,
}

/// How many dispatchers join the first one once it has met the server: none for a server that one
/// connection keeps busy, else the rest of `total`.
#[must_use]
pub(super) fn more_dispatchers(total: u32, streams: bool) -> u32 {
    effective_remote_batch_lanes(total, false, streams)
        .min(total)
        .saturating_sub(1)
}

/// Runs `first`, the first dispatcher. When it has met the server, the dispatchers that are then
/// useful are started with `start`; they are joined after `first` has ended.
pub(super) fn run_first_dispatcher<'scope>(
    total: u32,
    start: impl FnMut() -> io::Result<ScopedJoinHandle<'scope, ()>>,
    first: impl FnOnce(&MetServer<'_>),
) {
    let start = RefCell::new(start);
    let started = RefCell::new(Vec::new());
    first(&|streams: bool| {
        let lanes = start_up_to(
            more_dispatchers(total, streams),
            "the preview dispatchers",
            &mut *start.borrow_mut(),
        );
        started.borrow_mut().extend(lanes);
    });
    for lane in started.into_inner() {
        // Each dispatcher runs in `run_lane`, which has caught a panic already.
        let _ = lane.join();
    }
}

/// How the remote has been doing for ONE dispatcher this batch. The sit-out toast is not
/// part of it: it is once per batch, not once per sit-out or per dispatcher, so a
/// permanently dead remote does not re-toast every two minutes -- see
/// [`LaneShared::sit_out_toasted`].
#[derive(Default)]
struct LaneHealth {
    backoff: RemoteBackoff,
    /// Dials in a row that failed.
    failed_dials: u32,
}

/// So many dials in a row that fail mean the remote cannot be reached.
const DIALS_BEFORE_GIVING_UP: u32 = 2;

/// Whether no more work goes to the remote: the Cancel is raised, or the remote was given up.
fn is_over(shared: &LaneShared<'_>) -> bool {
    shared.cancel.load(Ordering::Relaxed) || shared.remote_over.get().is_some()
}

/// Runs `f` (one remote view's render) under `catch_unwind`, so a panic cannot take the rest
/// of the batch down (see `gui::batch::preview`'s module doc). A panic becomes a
/// [`RemoteShortfall::Failed`]
/// so it goes through the same failure policy as any other remote failure.
fn catch_render_checked(
    f: impl FnOnce() -> Result<(Vec<u8>, FrameSolveReport), RemoteShortfall>,
) -> Result<(Vec<u8>, FrameSolveReport), RemoteShortfall> {
    panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|payload| {
        Err(RemoteShortfall::Failed(format!(
            "render panicked: {}",
            panic_text(&*payload)
        )))
    })
}

/// Renders `resolved`'s `view` against `worker` through
/// `bridge::preview_render::render_view_remote_checked`, which bounds the wait with
/// progress and wall-clock deadlines and names the reason for any shortfall.
fn render_item_remote(
    ctx: &BatchContext<'_>,
    worker: &WorkerSettings,
    resolved: &ResolvedDesign,
    view: PreviewView,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, FrameSolveReport), RemoteShortfall> {
    let job = resolved.job(ctx);
    catch_render_checked(|| preview_render::render_view_remote_checked(&job, view, worker, cancel))
}

/// If the remote is in a backoff or sit-out window, shows that in the remote status line
/// and waits it out -- before the caller claims anything. Returns early once the remote is
/// done with ([`is_over`]), and as soon as the shared pool is empty (the local lanes took the
/// rest) unless the dispatcher itself still holds pictures (`holds_work`), so a sit-out can
/// never hold a finished batch open.
fn wait_out_failures(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    backoff: &RemoteBackoff,
    io: &RemoteIo<'_>,
    holds_work: bool,
) {
    let Some(delay) = backoff.wait_needed(io.now()) else {
        return;
    };
    show_rest(shared, ui_weak, backoff.consecutive_failures(), delay);
    io.pause(delay, &|| {
        is_over(shared) || (!holds_work && shared.queue.shared_is_empty())
    });
}

/// Says in the remote status line that the remote is left alone for `delay`.
fn show_rest(shared: &LaneShared<'_>, ui_weak: &Weak<MainWindow>, failures: u32, delay: Duration) {
    let title = format!(
        "Paused after {failures} failure{}, next try in {delay:.0?}",
        if failures == 1 { "" } else { "s" }
    );
    update_remote(shared.progress, |remote| remote.note(&title));
    push_progress(
        ui_weak,
        shared.design_total,
        shared.local_lane_total,
        shared.progress,
    );
}

/// Tries `resolved` on the remote, if the design resolved.
fn attempt_remote(
    shared: &LaneShared<'_>,
    worker: &WorkerSettings,
    resolved: Option<&ResolvedDesign>,
    item: PreviewItem,
    render: &RenderSingle<'_>,
) -> Attempt {
    let Some(resolved) = resolved else {
        return Attempt::NotAttempted;
    };
    match render(shared.ctx, worker, resolved, item.view, shared.cancel) {
        Ok((bytes, lost)) => {
            shared.tally.count_losses(&lost);
            Attempt::Rendered(bytes)
        }
        // Decided on this computer before anything was sent: it says nothing about the remote.
        Err(RemoteShortfall::Refused(why)) => {
            info!(
                entry_id = item.entry_id,
                view = ?item.view,
                reason = why.reason(),
                "preview not sent to the coordinator"
            );
            Attempt::NotAttempted
        }
        Err(shortfall) => Attempt::Failed(shortfall),
    }
}

/// Logs a remote success, noting a recovery if failures preceded it, and resets the
/// backoff.
fn note_success(health: &mut LaneHealth) {
    let failures = health.backoff.consecutive_failures();
    if failures > 0 {
        info!(recovered_after = failures, "preview remote lane recovered");
    }
    health.backoff.record_success();
}

/// Logs a remote failure and advances the backoff; shows the sit-out toast the first
/// time any dispatcher of the batch starts sitting the remote out. A failure after the
/// cutter's Cancel is not a failure of the remote and is ignored. `RemoteOnly` (`fallback_to_local == false`)
/// has no local lane to hand work to, so it does not toast: where the remote cannot be reached,
/// or would be sat out, it is given up (`LaneShared::remote_over`). There a refusal that speaks
/// of the picture does not count.
fn note_failure(
    shared: &LaneShared<'_>,
    health: &mut LaneHealth,
    ui_weak: &Weak<MainWindow>,
    lost: &[PreviewItem],
    shortfall: &RemoteShortfall,
    fallback_to_local: bool,
    now: Instant,
) {
    if matches!(shortfall, RemoteShortfall::Cancelled) || shared.cancel.load(Ordering::Relaxed) {
        debug!(
            first_entry = ?lost.first().map(|item| item.entry_id),
            view = ?lost.first().map(|item| item.view),
            "preview remote lane: cancelled"
        );
        return;
    }
    if !fallback_to_local
        && matches!(
            shortfall,
            RemoteShortfall::Unsupported(_) | RemoteShortfall::ShortSamples { .. }
        )
    {
        warn!(%shortfall, "preview remote lane: the remote cannot draw a picture; counted failed");
        return;
    }
    let retry_in = health.backoff.record_failure(now);
    let place = if fallback_to_local {
        Back::LocalLanes
    } else {
        Back::Failed
    }
    .place();
    warn!(
        pictures = lost.len(),
        first_entry = ?lost.first().map(|item| item.entry_id),
        %shortfall,
        consecutive = health.backoff.consecutive_failures(),
        ?retry_in,
        "preview remote lane: the remote failed; {place}"
    );
    if fallback_to_local
        && health.backoff.sitting_out()
        && !shared.sit_out_toasted.swap(true, Ordering::Relaxed)
    {
        let sentence = Notice::SittingOut(shortfall.to_string()).sentence("renders the previews");
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            crate::gui::show_toast(&ui, &sentence, MessageKind::Warning);
        });
    }
    if !fallback_to_local
        && (health.failed_dials >= DIALS_BEFORE_GIVING_UP || health.backoff.sitting_out())
    {
        let reason = match shortfall {
            RemoteShortfall::Failed(message) => message.clone(),
            other => other.to_string(),
        };
        // Already set: the first reason stays.
        let _ = shared.remote_over.set(reason);
    }
}

/// Hands back an item the remote did not render: to the local lane's retry pile when
/// there is a fallback, otherwise counted `failed` for good. After a Cancel without a fallback
/// the picture has no outcome: it is neither stored nor counted, as `cut_off` does on the
/// local lanes, and its design counts as not reached.
fn dispose_unrendered(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    item: PreviewItem,
    fallback_to_local: bool,
) {
    if fallback_to_local {
        // Not accounted for yet -- the local lane will attempt this exact item next,
        // and IT is the one that finally tallies/completes its design. See
        // `gui::batch::batch_queue`'s module doc comment for why this never goes back
        // to the shared pool.
        shared.queue.return_to_local(item);
    } else if !shared.cancel.load(Ordering::Relaxed) {
        // `RemoteOnly`: no local fallback exists, so this failure is final.
        finish_item(shared, ui_weak, item.entry_id, item.view, None);
    }
}

/// Hands back pictures that were on a lost connection. Without a local lane each goes back to the
/// shared pool once; the second loss is final.
fn retry_or_dispose(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    items: Vec<PreviewItem>,
    fallback_to_local: bool,
) {
    if fallback_to_local || shared.cancel.load(Ordering::Relaxed) {
        for item in items {
            dispose_unrendered(shared, ui_weak, item, fallback_to_local);
        }
        return;
    }
    let (lost_twice, again): (Vec<_>, Vec<_>) =
        items.into_iter().partition(|item| item.second_try);
    for item in lost_twice {
        dispose_unrendered(shared, ui_weak, item, fallback_to_local);
    }
    shared.queue.return_to_shared_front(
        again
            .into_iter()
            .map(|item| PreviewItem {
                second_try: true,
                ..item
            })
            .collect(),
    );
}

/// Sends one claimed item to the remote and settles it: a rendered picture is stored. Anything
/// else goes to the local lane's retry pile (`fallback_to_local`); without one, a picture whose
/// connection failed is tried once more (`retry_or_dispose`) and any other is counted failed
/// (`dispose_unrendered`). The item counts as in flight on the remote for exactly the wait.
fn serve_item(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    worker: &WorkerSettings,
    fallback_to_local: bool,
    health: &mut LaneHealth,
    item: PreviewItem,
    io: RemoteIo<'_>,
) {
    let resolved = resolve_design(shared.ctx, item.entry_id, shared.cancel);
    let title = resolved
        .as_ref()
        .map_or_else(|| format!("Design #{}", item.entry_id), |r| r.title.clone());
    update_remote(shared.progress, |remote| remote.item_started(&title));
    push_progress(
        ui_weak,
        shared.design_total,
        shared.local_lane_total,
        shared.progress,
    );

    let attempt = attempt_remote(shared, worker, resolved.as_ref(), item, io.render());
    update_remote(shared.progress, RemoteStatus::item_ended);
    push_progress(
        ui_weak,
        shared.design_total,
        shared.local_lane_total,
        shared.progress,
    );

    match attempt {
        Attempt::Rendered(bytes) => {
            note_success(health);
            let revision = resolved
                .as_ref()
                .map_or(RecordRevision::Unknown, |r| r.revision);
            finish_item_at_revision(
                shared,
                ui_weak,
                item.entry_id,
                item.view,
                Some(bytes),
                revision,
            );
        }
        Attempt::Failed(shortfall) => {
            note_failure(
                shared,
                health,
                ui_weak,
                &[item],
                &shortfall,
                fallback_to_local,
                io.now(),
            );
            match shortfall {
                RemoteShortfall::Failed(_)
                | RemoteShortfall::Disconnected
                | RemoteShortfall::Stalled { .. }
                | RemoteShortfall::WallClock { .. }
                | RemoteShortfall::PreparingStuck { .. } => {
                    retry_or_dispose(shared, ui_weak, vec![item], fallback_to_local);
                }
                RemoteShortfall::Unsupported(_)
                | RemoteShortfall::ShortSamples { .. }
                | RemoteShortfall::Refused(_)
                | RemoteShortfall::Cancelled => {
                    dispose_unrendered(shared, ui_weak, item, fallback_to_local);
                }
            }
        }
        Attempt::NotAttempted => dispose_unrendered(shared, ui_weak, item, fallback_to_local),
    }
}

/// The single-picture loop: one fresh connection per picture, one picture in flight.
/// What a dispatcher runs against a server that does not take batches.
fn run_single_loop(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    side: RemoteSide<'_>,
    health: &mut LaneHealth,
    io: RemoteIo<'_>,
) {
    loop {
        wait_out_failures(shared, ui_weak, &health.backoff, &io, false);
        if is_over(shared) {
            break;
        }
        let Some(item) = shared.queue.claim_shared() else {
            break;
        };
        serve_item(
            shared,
            ui_weak,
            side.worker,
            side.fallback_to_local,
            health,
            item,
            io,
        );
    }
}

/// Runs ONE remote dispatcher: claims fresh items via `WorkQueue::claim_shared` only
/// (never a local-retried one -- that pile is reserved for the local lane, see
/// `gui::batch::batch_queue`'s doc comment) until the shared pool is empty. The batch
/// runs up to `shared.remote_lane_total` of these at once; when the LAST one ends, the drop of
/// its `dispatcher` guard tells the local lanes that no further requeues are coming.
///
/// `side.fallback_to_local` is `true` only for `LiveComputeTarget::Both` -- for `RemoteOnly`
/// nothing is ever re-rendered locally. `met` is called once, when this dispatcher first
/// reaches the server.
///
/// Consecutive remote failures back off before the NEXT claim. Without a local lane the
/// dispatcher gives the remote up where it would sit it out.
pub(super) fn run_remote_lane(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    side: RemoteSide<'_>,
    met: Option<&MetServer<'_>>,
    dispatcher: MayReturn<'_, PreviewItem>,
) {
    run_remote_lane_with(shared, ui_weak, side, met, dispatcher, REAL_IO);
}

/// [`run_remote_lane`] over the given connection, renderer and clock.
fn run_remote_lane_with<'r>(
    shared: &'r LaneShared<'_>,
    ui_weak: &'r Weak<MainWindow>,
    side: RemoteSide<'r>,
    met: Option<&'r MetServer<'r>>,
    dispatcher: MayReturn<'_, PreviewItem>,
    io: RemoteIo<'r>,
) {
    // Declared first, so it drops LAST: after every `return_to_local` call below (all
    // inside the loop) and after the final progress push -- see
    // `gui::batch::batch_queue`'s doc comment for why the local lane's own stop
    // condition depends on that ordering.
    let _counted_out_on_drop = dispatcher;
    update_remote(shared.progress, RemoteStatus::dispatcher_started);
    push_progress(
        ui_weak,
        shared.design_total,
        shared.local_lane_total,
        shared.progress,
    );

    let mut health = LaneHealth::default();
    // Batched mode first: a persistent connection and whole designs per
    // request. It hands over to the single-picture loop below only for a server that does
    // not take batches (it grants no credits).
    let exit = remote_batch::run_batch_loop(shared, ui_weak, side, &mut health, met, io);
    if exit == remote_batch::BatchExit::UseSingle {
        run_single_loop(shared, ui_weak, side, &mut health, io);
    }

    update_remote(shared.progress, RemoteStatus::dispatcher_ended);
    push_progress(
        ui_weak,
        shared.design_total,
        shared.local_lane_total,
        shared.progress,
    );
}

#[cfg(test)]
mod tests {
    use super::{super::engine::test_lane::LaneParts, *};
    use crate::{
        gui::{batch::batch_queue::WorkQueue, thread_start::start_scoped},
        harness_support::refuse_next_thread,
    };
    use std::{
        sync::{Mutex, atomic::AtomicU32, mpsc},
        thread,
    };

    /// The later dispatchers count before the first one leaves, a refusal stops the starts,
    /// and the call returns after the last one.
    #[test]
    fn later_dispatchers_are_joined_and_counted() {
        let queue = WorkQueue::<u32>::new([]);
        let (go, wait) = mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let ran = AtomicU32::new(0);
        let mut calls = 0;
        let mut fault = None;
        thread::scope(|scope| {
            let own = queue.may_return();
            let (queue, wait, ran) = (&queue, &wait, &ran);
            run_first_dispatcher(
                4,
                || {
                    calls += 1;
                    if calls == 2 {
                        fault = Some(refuse_next_thread("preview-dispatcher"));
                    }
                    let guard = queue.may_return();
                    start_scoped("preview-dispatcher", scope, move || {
                        let _guard = guard;
                        wait.lock()
                            .expect("one waiter")
                            .recv()
                            .expect("told to go");
                        ran.fetch_add(1, Ordering::Relaxed);
                    })
                },
                |met| {
                    met(false);
                    drop(own);
                    assert_eq!(queue.returns_open(), 1, "a later one still runs");
                    go.send(()).expect("the later one waits");
                },
            );
            assert_eq!(queue.returns_open(), 0, "joined before the call returns");
        });
        assert_eq!(calls, 2, "the refusal stops the starts");
        assert_eq!(ran.load(Ordering::Relaxed), 1);
        assert!(fault.is_some_and(|fault| fault.reached()));
    }

    /// How often a first dispatcher of four lanes starts another one, told `met` by its
    /// connection, or never told.
    fn starts_after(met: Option<bool>) -> u32 {
        let mut calls = 0;
        thread::scope(|scope| {
            run_first_dispatcher(
                4,
                || {
                    calls += 1;
                    start_scoped("preview-dispatcher", scope, || {})
                },
                |tell| {
                    if let Some(streams) = met {
                        tell(streams);
                    }
                },
            );
        });
        calls
    }

    #[test]
    fn a_first_dispatcher_that_needs_no_help_starts_none() {
        assert_eq!(starts_after(Some(true)), 0);
        assert_eq!(starts_after(None), 0);
        assert_eq!(starts_after(Some(false)), 3);
    }

    /// Every kind of item `retry_or_dispose` can be given.
    #[test]
    fn a_lost_picture_goes_back_once_and_in_order() {
        let db = Mutex::new(
            pleochroma_vault::db::sqlite::Database::new(Some(":memory:"))
                .expect("in-memory database opens"),
        );
        let angle_table_entries = Mutex::new(std::collections::BTreeSet::new());
        let ctx = BatchContext::for_tests(&db, &angle_table_entries);
        let ui_weak = Weak::<MainWindow>::default();
        let claim = |parts: &LaneParts| -> Vec<PreviewItem> {
            std::iter::from_fn(|| parts.queue.claim_shared()).collect()
        };
        let pool = |parts: &LaneParts| -> Vec<(i64, PreviewView, bool)> {
            claim(parts)
                .into_iter()
                .map(|item| (item.entry_id, item.view, item.second_try))
                .collect()
        };
        let state = |parts: &LaneParts| -> Vec<i64> {
            parts
                .design_state
                .lock()
                .expect("no lane panicked")
                .keys()
                .copied()
                .collect()
        };
        let run = |fallback_to_local: bool, cancel: bool| {
            let parts = LaneParts::new(&[1, 2]);
            let mut items = claim(&parts);
            items[2].second_try = true;
            parts.cancel.store(cancel, Ordering::Relaxed);
            retry_or_dispose(&parts.shared(&ctx), &ui_weak, items, fallback_to_local);
            parts
        };

        let parts = run(false, false);
        assert_eq!(
            pool(&parts),
            [
                (1, PreviewView::Front, true),
                (1, PreviewView::Top, true),
                (2, PreviewView::Top, true)
            ]
        );
        assert_eq!(state(&parts), [2], "the second loss is final");

        let parts = run(true, false);
        assert_eq!(pool(&parts), [] as [(i64, PreviewView, bool); 0]);
        let local = std::iter::from_fn(|| parts.queue.claim_local()).count();
        assert_eq!(local, 4);

        let parts = run(false, true);
        assert_eq!(pool(&parts), [] as [(i64, PreviewView, bool); 0]);
        assert!(parts.queue.claim_local().is_none());
        assert_eq!(state(&parts), [] as [i64; 0]);

        let parts = LaneParts::new(&[1]);
        retry_or_dispose(&parts.shared(&ctx), &ui_weak, Vec::new(), false);
        assert_eq!(pool(&parts).len(), 2);
        assert_eq!(state(&parts), [] as [i64; 0]);
    }

    #[test]
    fn a_server_that_one_connection_keeps_busy_gets_no_second_dispatcher() {
        for (total, streams, more) in [
            (4, true, 0),
            (4, false, 3),
            (1, false, 0),
            (32, false, 31),
            (0, false, 0),
        ] {
            assert_eq!(more_dispatchers(total, streams), more, "{total} {streams}");
        }
    }
}
