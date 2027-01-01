//! The live status of a tilt batch and the push of it to the dialog.

use super::LaneShared;
use crate::{
    BatchModel,
    gui::{
        batch::remote_dispatch::RemoteStatus,
        progress_eta::{EtaEstimator, batch_eta_label},
    },
};
use slint::{ComponentHandle, Weak};
use std::sync::{Mutex, PoisonError};

/// Live status all lanes update as they claim and finish designs.
///
/// [`push_progress`] sends a snapshot of it to the UI thread. Local lanes are a busy count rather
/// than a single title; the finished designs are read from the tally.
#[derive(Default, Clone)]
pub(in crate::gui::batch::tilt) struct LiveProgress {
    /// How many local lanes have a design claimed, out of `LaneShared::local_lane_total`.
    local_active: u32,
    /// The remote dispatchers' side: how many run, how many designs are on the remote,
    /// and the most recently started design's title. Changed only through
    /// [`update_remote`].
    remote: RemoteStatus,
    /// Fed `completed / design_total` on every [`push_progress`], so the remaining
    /// time reflects the mixed local + remote throughput of the whole batch.
    eta: EtaEstimator,
}

/// Pushes a snapshot of the progress to the UI thread, after any lane's status change.
pub(in crate::gui::batch::tilt) fn push_progress(
    ui_weak: &Weak<crate::MainWindow>,
    shared: &LaneShared<'_>,
) {
    let completed = shared.tally.counts().completed();
    let design_total = shared.design_total;
    let local_lane_total = shared.local_lane_total;
    let (snapshot, eta_text) = {
        let mut p = shared
            .progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let now = std::time::Instant::now();
        if design_total > 0 {
            let fraction = f64::from(completed) / f64::from(design_total);
            p.eta.observe(now, fraction);
        }
        let eta_text = batch_eta_label(completed, design_total, p.eta.eta(now));
        (p.clone(), eta_text)
    };
    let ui_weak = ui_weak.clone();
    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
        ui.global::<BatchModel>().set_tilt_eta(eta_text.into());
        ui.global::<BatchModel>()
            .set_tilt_design_index(completed.cast_signed());
        ui.global::<BatchModel>()
            .set_tilt_design_total(design_total.cast_signed());
        ui.global::<BatchModel>()
            .set_tilt_local_active(snapshot.local_active.cast_signed());
        ui.global::<BatchModel>()
            .set_tilt_local_lane_total(local_lane_total.cast_signed());
        ui.global::<BatchModel>()
            .set_tilt_remote_title(snapshot.remote.title().into());
        ui.global::<BatchModel>()
            .set_tilt_remote_active(snapshot.remote.is_active());
        ui.global::<BatchModel>()
            .set_tilt_remote_in_flight(snapshot.remote.in_flight().cast_signed());
    });
}

/// Applies `change` to the shared remote status -- every remote dispatcher goes through
/// here, so no two of them can interleave a half-finished update.
pub(in crate::gui::batch::tilt) fn update_remote(
    progress: &Mutex<LiveProgress>,
    change: impl FnOnce(&mut RemoteStatus),
) {
    change(
        &mut progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remote,
    );
}

/// Marks a local lane busy (`delta` `1`, after a claim) or idle again (`delta` `-1`, after
/// a design finishes).
pub(super) fn adjust_local_active(progress: &Mutex<LiveProgress>, delta: i32) {
    let mut p = progress.lock().unwrap_or_else(PoisonError::into_inner);
    p.local_active = p.local_active.saturating_add_signed(delta);
}
