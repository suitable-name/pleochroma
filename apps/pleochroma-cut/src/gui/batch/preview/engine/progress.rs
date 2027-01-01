//! The batch's live status: the totals every lane updates, the throttled push of one coherent
//! snapshot to the UI thread, and the ticker that flushes what the throttle held back.

use super::{
    LaneShared,
    pipeline::{PUSH_INTERVAL, push_due},
};
use crate::{
    BatchModel, MainWindow,
    bridge::{
        preview_render::{PreviewView, SolidPreviewError},
        solve_note::warn_solve_failures,
    },
    gui::{
        batch::remote_dispatch::RemoteStatus,
        progress_eta::{SplitEta, batch_eta_label},
    },
};
use pleochroma::optics::raytracer::FrameSolveReport;
use slint::{ComponentHandle, Weak};
use std::{
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::Instant,
};
use tracing::warn;

/// Running totals both lanes update concurrently -- plain atomics (not a `Mutex`)
/// suffice since `generated`/`failed` are independent counters with no invariant
/// between them that needs atomic coupling.
#[derive(Default)]
pub(in super::super) struct Tally {
    /// Designs with both views stored.
    pub(in super::super) generated: AtomicU32,
    pub(in super::super) failed: AtomicU32,
    /// Designs with only one view stored (they stay in the missing-preview scan).
    pub(in super::super) partial: AtomicU32,
    /// The first refusal of the batch's picture size, for the summary line. Every picture of
    /// a batch has the same size, so one stands for all.
    pub(in super::super) size_refused: OnceLock<SolidPreviewError>,
    /// Pictures, traced here or by a worker, that lost light to a failed crystal boundary
    /// solve.
    pub(in super::super) lost_light: AtomicU32,
}

impl Tally {
    /// The bytes of a traced picture; one that lost light is kept and counted for the summary
    /// line.
    pub(super) fn traced_picture(&self, (bytes, lost): (Vec<u8>, FrameSolveReport)) -> Vec<u8> {
        self.count_losses(&lost);
        bytes
    }

    /// Logs and counts the picture whose report is `lost`; a clean one adds nothing.
    pub(in super::super) fn count_losses(&self, lost: &FrameSolveReport) {
        if !lost.is_clean() {
            warn_solve_failures(lost);
            self.count_lost_picture();
        }
    }

    /// Counts one picture that lost light, of which only that is known.
    pub(in super::super) fn count_lost_picture(&self) {
        self.lost_light.fetch_add(1, Ordering::Relaxed);
    }

    /// The bytes of a solid picture; a failure is logged, and a refused size is kept for the
    /// summary line.
    pub(super) fn solid_picture(
        &self,
        view: PreviewView,
        drawn: Result<Vec<u8>, SolidPreviewError>,
    ) -> Option<Vec<u8>> {
        drawn
            .inspect_err(|&error| {
                warn!("The solid {view:?} preview was not drawn: {error}");
                if matches!(error, SolidPreviewError::Size(_) | SolidPreviewError::Empty) {
                    // Already set: the same batch size was refused before.
                    let _ = self.size_refused.set(error);
                }
            })
            .ok()
    }
}

/// Live status all lanes update as they claim and finish items. [`push_progress`] sends one
/// coherent snapshot of it to the UI thread. Local lanes are a busy count, not one current
/// title, because several run at once.
#[derive(Default, Clone)]
pub(in super::super) struct LiveProgress {
    /// Designs whose BOTH views are fully accounted for so far, by any lane.
    completed: u32,
    /// Of [`Self::completed`], the designs whose last view finished on a local lane.
    completed_local: u32,
    /// Of [`Self::completed`], the designs whose last view finished on a remote dispatcher.
    completed_remote: u32,
    /// How many threads of this computer draw a picture now.
    pub(super) local_active: u32,
    /// The open graphics card stream: its pictures in flight and its busy share. `None`
    /// while no stream is open.
    pub(super) card: Option<LocalLoad>,
    /// Stream: results and declined pictures waiting for the encode pool or a CPU worker.
    pub(super) prepared_waiting: u32,
    /// The remote dispatchers' side: how many run, how many items are on the remote,
    /// and the most recently started item's title. Changed only through
    /// [`update_remote`].
    remote: RemoteStatus,
    /// Fed the local and the remote completion counts on every push, so the remaining time
    /// reflects the summed throughput of both engines.
    eta: SplitEta,
    /// When the dialog last got a snapshot: pushes are at most ten per second.
    last_push: Option<Instant>,
    /// A push was skipped by the throttle and the dialog is behind.
    dirty: bool,
}

impl LiveProgress {
    /// The lanes start: gives both estimators their first point.
    pub(super) fn begin(&mut self, now: Instant, design_total: u32) {
        self.eta.observe(now, 0, 0, design_total);
    }

    /// Designs whose both views are accounted for, by any lane.
    pub(in super::super) const fn completed(&self) -> u32 {
        self.completed
    }
}

/// What the local side is doing now: pictures at work, and the graphics card's busy share.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct LocalLoad {
    pub(super) active: u32,
    pub(super) busy_percent: u32,
}

/// A thread of this computer that is at work on a picture: counted in the dialog while it
/// lives.
pub(super) struct BusyLane<'a, 's> {
    shared: &'a LaneShared<'s>,
    ui_weak: &'a Weak<MainWindow>,
}

impl<'a, 's> BusyLane<'a, 's> {
    #[must_use = "the lane is counted out when the value drops"]
    pub(super) fn enter(shared: &'a LaneShared<'s>, ui_weak: &'a Weak<MainWindow>) -> Self {
        adjust_local_active(shared.progress, 1);
        push_progress(
            ui_weak,
            shared.design_total,
            shared.local_lane_total,
            shared.progress,
        );
        Self { shared, ui_weak }
    }
}

impl Drop for BusyLane<'_, '_> {
    fn drop(&mut self) {
        adjust_local_active(self.shared.progress, -1);
        push_progress(
            self.ui_weak,
            self.shared.design_total,
            self.shared.local_lane_total,
            self.shared.progress,
        );
    }
}

/// Whether the dialog shows the card, and the figures of the local row.
pub(super) fn dialog_figures(progress: &LiveProgress, local_lane_total: u32) -> (bool, LocalLoad) {
    match progress.card {
        Some(card) if local_lane_total > 0 => (true, card),
        _ => (
            false,
            LocalLoad {
                // The processor workers can draw beside the producers.
                active: progress.local_active.min(local_lane_total),
                busy_percent: 0,
            },
        ),
    }
}

/// Pushes a snapshot of `progress` to the UI thread after any lane's status change, at most ten
/// times a second: a push inside the interval only marks the progress dirty, and the flush
/// ticker of `run_batch_lanes` sends it.
///
/// `local_lane_total` (from `batch_queue::local_lane_count`) is fixed for the batch, so it is
/// a parameter here rather than a [`LiveProgress`] field, like `design_total`.
pub(in super::super) fn push_progress(
    ui_weak: &Weak<MainWindow>,
    design_total: u32,
    local_lane_total: u32,
    progress: &Mutex<LiveProgress>,
) {
    push_progress_at(ui_weak, design_total, local_lane_total, progress, false);
}

/// [`push_progress`] without the throttle.
pub(super) fn push_progress_now(
    ui_weak: &Weak<MainWindow>,
    design_total: u32,
    local_lane_total: u32,
    progress: &Mutex<LiveProgress>,
) {
    push_progress_at(ui_weak, design_total, local_lane_total, progress, true);
}

fn push_progress_at(
    ui_weak: &Weak<MainWindow>,
    design_total: u32,
    local_lane_total: u32,
    progress: &Mutex<LiveProgress>,
    force: bool,
) {
    let (snapshot, eta_text) = {
        let mut p = progress.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        if !force && !push_due(p.last_push, now) {
            p.dirty = true;
            return;
        }
        p.last_push = Some(now);
        p.dirty = false;
        let (local_done, remote_done) = (p.completed_local, p.completed_remote);
        if design_total > 0 {
            p.eta.observe(now, local_done, remote_done, design_total);
        }
        let eta = p
            .eta
            .eta(now, local_done, remote_done, p.completed, design_total);
        let eta_text = batch_eta_label(p.completed, design_total, eta);
        (p.clone(), eta_text)
    };
    tracing::trace!(
        target: "pleochroma_cut::render_bench",
        prepared_waiting = snapshot.prepared_waiting,
        "preview progress pushed"
    );
    // A batch with no local side has a lane total of 0, which hides the row.
    let (stream_mode, local) = dialog_figures(&snapshot, local_lane_total);
    let ui_weak = ui_weak.clone();
    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
        ui.global::<BatchModel>().set_preview_eta(eta_text.into());
        ui.global::<BatchModel>()
            .set_preview_design_index(slint_count(snapshot.completed));
        ui.global::<BatchModel>()
            .set_preview_design_total(slint_count(design_total));
        ui.global::<BatchModel>()
            .set_preview_local_active(slint_count(local.active));
        ui.global::<BatchModel>()
            .set_preview_local_lane_total(slint_count(local_lane_total));
        ui.global::<BatchModel>()
            .set_preview_stream_mode(stream_mode);
        ui.global::<BatchModel>()
            .set_preview_gpu_busy_percent(slint_count(local.busy_percent));
        ui.global::<BatchModel>()
            .set_preview_remote_title(snapshot.remote.title().into());
        ui.global::<BatchModel>()
            .set_preview_remote_active(snapshot.remote.is_active());
        ui.global::<BatchModel>()
            .set_preview_remote_in_flight(slint_count(snapshot.remote.in_flight()));
    });
}

/// A `u32` count as the `int` a Slint property holds, saturating instead of wrapping negative.
fn slint_count(count: u32) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

/// Applies `change` to the shared remote status -- every remote dispatcher goes through
/// here, so no two of them can interleave a half-finished update.
pub(in super::super) fn update_remote(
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

/// Which engine finished a design's last view: it feeds the matching ETA estimator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    Local,
    Remote,
}

pub(super) fn increment_completed(progress: &Mutex<LiveProgress>, origin: Origin) {
    let mut p = progress.lock().unwrap_or_else(PoisonError::into_inner);
    p.completed += 1;
    match origin {
        Origin::Local => p.completed_local += 1,
        Origin::Remote => p.completed_remote += 1,
    }
}

/// Counts one thread of this computer in (`+1`) or out (`-1`) of the busy ones. A signed
/// step, not separate increment and decrement functions (as in the tilt batch).
fn adjust_local_active(progress: &Mutex<LiveProgress>, delta: i32) {
    let mut p = progress.lock().unwrap_or_else(PoisonError::into_inner);
    p.local_active = p.local_active.saturating_add_signed(delta);
}

/// Sends the progress the throttle held back, every [`PUSH_INTERVAL`], until `stop` is raised.
pub(super) fn flush_ticker(shared: &LaneShared<'_>, ui_weak: &Weak<MainWindow>, stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        thread::sleep(PUSH_INTERVAL);
        let dirty = shared
            .progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .dirty;
        if dirty {
            push_progress_now(
                ui_weak,
                shared.design_total,
                shared.local_lane_total,
                shared.progress,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LiveProgress, LocalLoad, dialog_figures};
    use std::time::{Duration, Instant};

    #[test]
    fn the_status_follows_the_open_stream() {
        let load = |active, busy_percent| LocalLoad {
            active,
            busy_percent,
        };
        for (card, local_active, total, expected) in [
            (None, 2, 3, (false, load(2, 0))),
            (Some(load(7, 93)), 2, 3, (true, load(7, 93))),
            (Some(load(7, 93)), 0, 0, (false, load(0, 0))),
            (None, 5, 3, (false, load(3, 0))),
        ] {
            let progress = LiveProgress {
                local_active,
                card,
                ..LiveProgress::default()
            };
            assert_eq!(
                dialog_figures(&progress, total),
                expected,
                "{card:?} {local_active} {total}"
            );
        }
    }

    #[test]
    fn both_engines_are_measured_from_the_start_of_the_batch() {
        let t0 = Instant::now();
        let later = t0 + Duration::from_secs(60);
        let estimate = |progress: &mut LiveProgress| {
            progress.eta.observe(later, 1, 0, 10);
            progress.eta.eta(later, 1, 0, 1, 10)
        };

        let mut begun = LiveProgress::default();
        begun.begin(t0, 10);
        assert_eq!(begun.card, None);
        let left = estimate(&mut begun).expect("measured from the start");
        assert!((left.as_secs_f64() - 540.0).abs() < 1e-6, "{left:?}");

        assert_eq!(estimate(&mut LiveProgress::default()), None);

        let mut empty = LiveProgress::default();
        empty.begin(t0, 0);
        assert_eq!(empty.eta.eta(later, 0, 0, 0, 0), None);
    }
}
