//! The RI range batch's remote dispatchers; `engine.rs` keeps the resolve, the store and the
//! local lanes.
//!
//! `AppSettings::remote_batch_lanes` dispatchers run [`run_remote_lane`] at once over the batch's
//! one shared queue (`gui::batch::remote_dispatch`), each keeping one design's trace in flight on
//! the remote. A design is one request and one reply, never split between dispatchers. The loop
//! is [`run_dispatcher`] and the rules for a remote that is busy, refuses or fails are those of
//! `gui::batch::remote_peer`, one record for the whole batch.

use super::engine::{
    LaneShared, Progress, RangeFetch, process_remote_entry, push_progress, update_remote,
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
struct OnRemote<'a>(&'a Mutex<Progress>);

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
    fetch: &RangeFetch<'_>,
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

/// Shows what the batch learned about its remote.
fn tell(ui_weak: &Weak<MainWindow>, notice: &Notice) {
    let sentence = notice.sentence("traces the RI ranges");
    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
        show_toast(&ui, &sentence, MessageKind::Warning);
    });
}

/// Runs ONE remote dispatcher.
///
/// It claims fresh designs via `WorkQueue::claim_shared` only, never a requeued one (that pile is
/// reserved for the local lanes, see `gui::batch::batch_queue`), until the shared pool is empty,
/// the remote is given up or the batch is cancelled. The batch runs `shared.remote_lane_total` of
/// these at once. When the LAST one ends, the drop of its `dispatcher` guard tells the local
/// lanes that no further requeues are coming.
pub(super) fn run_remote_lane(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    fetch: &RangeFetch<'_>,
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
        &|notice| tell(ui_weak, &notice),
        &|| push_progress(ui_weak, shared),
    );

    update_remote(shared.progress, RemoteStatus::dispatcher_ended);
    push_progress(ui_weak, shared);
}
