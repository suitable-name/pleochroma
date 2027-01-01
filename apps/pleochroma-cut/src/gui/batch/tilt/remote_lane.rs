//! The tilt batch's remote dispatchers. Each runs the shared loop of
//! `gui::batch::remote_dispatch`: one design, one request with all four axes, one reply. What is
//! known about the coordinator belongs to the batch (`RemotePeer`), not to a dispatcher.

use super::engine::{
    LaneShared, LiveProgress, RemoteFetch, process_remote_entry, push_progress, update_remote,
};
use crate::{
    MainWindow,
    gui::{
        batch::{
            batch_queue::MayReturn,
            remote_dispatch::{Dispatch, RemoteStatus, RemoteStep, run_dispatcher},
            remote_peer::Notice,
        },
        messages::MessageKind,
        show_toast,
    },
};
use slint::Weak;
use std::sync::Mutex;

/// Takes one design out of the count "on the remote" when dropped, a panic included.
struct OnRemote<'a>(&'a Mutex<LiveProgress>);

impl Drop for OnRemote<'_> {
    fn drop(&mut self) {
        update_remote(self.0, RemoteStatus::item_ended);
    }
}

/// Dispatches one claimed design to the remote.
///
/// The design counts as in flight on the remote from the moment its title is known (it resolved
/// and is about to be sent) until the attempt ends. A design that never resolved was never sent,
/// so it never counts.
fn dispatch_design(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    fetch: &RemoteFetch<'_>,
    entry_id: i64,
) -> RemoteStep {
    let mut on_remote = None;
    let step = process_remote_entry(shared.ctx, fetch, entry_id, shared.cancel, |title| {
        update_remote(shared.progress, |remote| remote.item_started(title));
        on_remote = Some(OnRemote(shared.progress));
        push_progress(ui_weak, shared);
    });
    drop(on_remote);
    step
}

/// Shows what the batch learned about its coordinator.
fn tell(ui_weak: &Weak<MainWindow>, notice: Notice) {
    let _ = ui_weak.upgrade_in_event_loop(move |ui| show_notice(&ui, &notice));
}

/// Says once per batch that the coordinator is left alone, and why.
fn show_notice(ui: &MainWindow, notice: &Notice) {
    show_toast(
        ui,
        &notice.sentence("computes the tilt curves"),
        MessageKind::Warning,
    );
}

/// Runs ONE remote dispatcher.
///
/// It claims fresh designs via `WorkQueue::claim_shared` only, never a requeued one (that pile is
/// reserved for the local lanes, see `gui::batch::batch_queue`), until the shared pool is empty,
/// the coordinator is given up or the batch is cancelled. The batch runs
/// `shared.remote_lane_total` of these at once. When the LAST one ends, the drop of its
/// `dispatcher` guard tells the local lanes that no further requeues are coming.
pub(super) fn run_remote_lane(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    fetch: &RemoteFetch<'_>,
    dispatcher: MayReturn<'_, i64>,
) {
    // Declared first, so it drops LAST: after every `return_to_local` call of the loop and after
    // the final progress push -- see `gui::batch::batch_queue`'s doc comment for why the local
    // lanes' own stop condition depends on that ordering.
    let _counted_out_on_drop = dispatcher;
    update_remote(shared.progress, RemoteStatus::dispatcher_started);
    push_progress(ui_weak, shared);

    let dispatch = Dispatch {
        queue: shared.queue,
        peer: shared.peer,
        tally: shared.tally,
        cancel: shared.cancel,
        clock: shared.clock,
        failures: &shared.ctx.failures,
    };
    run_dispatcher(
        &dispatch,
        &|entry_id| dispatch_design(shared, ui_weak, fetch, entry_id),
        &|notice| tell(ui_weak, notice),
        &|| push_progress(ui_weak, shared),
    );

    update_remote(shared.progress, RemoteStatus::dispatcher_ended);
    push_progress(ui_weak, shared);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::batch::{
        remote_dispatch::LaneClock,
        remote_peer::Shortfall,
        tilt::engine::{
            BatchContext, FetchEnd, ResolvedDesign,
            lane_tests::{Parts, lanes, library},
        },
    };
    use pleochroma_vault::model::tilt_curves::TiltPerformanceCurves;
    use std::{
        panic::{self, AssertUnwindSafe},
        sync::atomic::{AtomicBool, AtomicU32, Ordering},
    };

    /// The designs counted as on the remote just now.
    fn in_flight(progress: &Mutex<LiveProgress>) -> u32 {
        let mut seen = u32::MAX;
        update_remote(progress, |remote| seen = remote.in_flight());
        seen
    }

    #[test]
    fn a_design_leaves_the_remote_however_its_attempt_ends() {
        let (db, ids) = library(1);
        let parts = Parts::of(&ids, true);
        let ctx = BatchContext::for_tests(&db, &parts.angle);
        let sweep = |_: &ResolvedDesign, _: &AtomicBool| -> Option<TiltPerformanceCurves> {
            panic!("never called")
        };
        let shared = lanes(&ctx, &parts, 1, &sweep, None, LaneClock::real());
        let seen = AtomicU32::new(u32::MAX);

        let lost = |_: &ResolvedDesign,
                    _: &AtomicBool|
         -> Result<TiltPerformanceCurves, FetchEnd> {
            seen.store(in_flight(&parts.progress), Ordering::SeqCst);
            Err(FetchEnd::Short(Shortfall::Lost("cut off".into())))
        };
        dispatch_design(&shared, &Weak::default(), &lost, ids[0]);
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        assert_eq!(in_flight(&parts.progress), 0);

        let unsent = |_: &ResolvedDesign,
                      _: &AtomicBool|
         -> Result<TiltPerformanceCurves, FetchEnd> {
            panic!("a design that is gone is never sent")
        };
        dispatch_design(&shared, &Weak::default(), &unsent, 999_999);
        assert_eq!(in_flight(&parts.progress), 0);

        seen.store(u32::MAX, Ordering::SeqCst);
        let boom = |_: &ResolvedDesign,
                    _: &AtomicBool|
         -> Result<TiltPerformanceCurves, FetchEnd> {
            seen.store(in_flight(&parts.progress), Ordering::SeqCst);
            panic!("boom")
        };
        let attempt = panic::catch_unwind(AssertUnwindSafe(|| {
            dispatch_design(&shared, &Weak::default(), &boom, ids[0])
        }));
        assert!(attempt.is_err());
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        assert_eq!(in_flight(&parts.progress), 0);
    }

    #[test]
    fn the_pause_of_the_tilt_batch_is_told_with_its_reason() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            show_notice(&ui, &Notice::SittingOut("could not connect".into()));
            assert!(ui.get_toast_visible());
            assert_eq!(
                ui.get_toast_message().as_str(),
                "The remote coordinator failed 5 times in a row (could not connect). This \
                 computer computes the tilt curves alone for 2 minutes, then the coordinator is \
                 tried again."
            );
        });
    }
}
