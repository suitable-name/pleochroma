//! The workers that draw the wizard's costly pictures: the Compare pictures of one view and the
//! outlines of the zones over every view. Only the newest request of each matters.

use super::{
    compare::CameraSpace,
    fitwork::FitOutput,
    host::{Host, on_host, set_error},
    state::{ComparePictures, OutlineJob, ViewOutlines, compare_pictures},
    view_model::{push_canvas, push_compare},
    work::PreparedView,
};
use crate::{RoughColourWindow, gui::latest_worker::LatestWorker};
use pleochroma_cut_core::rough_plan::colour_fit::zones::{OverlayOptions, project_overlay};
use slint::ComponentHandle as _;
#[cfg(test)]
use std::cell::RefCell;
use std::{io, rc::Rc, sync::Arc};

/// What the Compare worker draws.
#[derive(Clone)]
pub struct CompareJob {
    /// The count of the pictures the request belongs to.
    pub epoch: u64,
    /// The rig view.
    pub view: usize,
    /// The view to compare.
    pub prepared: Arc<PreparedView>,
    /// The fit with its renders.
    pub fit: Arc<FitOutput>,
    /// The color space of the calibrated camera.
    pub calibrated: Option<CameraSpace>,
}

/// Where requests go: to a worker, or in unit tests into a list or to a refusal.
enum Desk<R: Send + 'static> {
    Worker(LatestWorker<R>),
    #[cfg(test)]
    Recorded {
        asked: RefCell<Vec<R>>,
        busy: bool,
    },
    #[cfg(test)]
    Refused,
}

impl<R: Send + 'static> Desk<R> {
    /// Hands `request` on. `Ok(Some(key))` is the key of a request that this one pushed out.
    fn submit<K>(&self, request: R, key: impl Fn(&R) -> K) -> io::Result<Option<K>> {
        match self {
            Self::Worker(worker) => worker
                .submit(request)
                .map(|old| old.map(|old| key(&old)))
                .map_err(|refused| refused.error),
            #[cfg(test)]
            Self::Recorded { asked, busy } => {
                let mut asked = asked.borrow_mut();
                let pushed_out = busy.then(|| asked.last().map(&key)).flatten();
                asked.push(request);
                Ok(pushed_out)
            }
            #[cfg(test)]
            Self::Refused => {
                drop(request);
                Err(io::Error::other("refused by the test"))
            }
        }
    }

    #[cfg(test)]
    fn asked<K>(&self, key: impl Fn(&R) -> K) -> Vec<K> {
        match self {
            Self::Recorded { asked, .. } => asked.borrow().iter().map(key).collect(),
            _ => Vec::new(),
        }
    }
}

/// The wizard's picture workers. They start with the first request and stop with the window.
pub struct PictureJobs {
    compare: Desk<CompareJob>,
    outlines: Desk<OutlineJob>,
}

/// Sends the answer of the Compare worker to the window thread.
fn land_compare(
    window: &slint::Weak<RoughColourWindow>,
    epoch: u64,
    view: usize,
    pictures: Option<ComparePictures>,
) {
    let _ = window.upgrade_in_event_loop(move |_| {
        on_host(|host| compare_done(host, epoch, view, pictures));
    });
}

/// Sends the answer of the outline worker to the window thread.
fn land_outlines(
    window: &slint::Weak<RoughColourWindow>,
    epoch: u64,
    views: Option<Vec<ViewOutlines>>,
) {
    let _ = window.upgrade_in_event_loop(move |_| {
        on_host(|host| outlines_done(host, epoch, views));
    });
}

impl PictureJobs {
    /// The workers that answer to `window`. No thread starts yet.
    #[must_use]
    pub fn new(window: &RoughColourWindow) -> Self {
        let (weak, failed_weak) = (window.as_weak(), window.as_weak());
        let compare = LatestWorker::new(
            "rough-color-compare",
            |job: &CompareJob| (job.epoch, job.view),
            move |job: CompareJob, _turn| {
                let pictures =
                    compare_pictures(&job.prepared, &job.fit, job.calibrated.as_ref());
                land_compare(&weak, job.epoch, job.view, pictures);
            },
            move |(epoch, view), _| land_compare(&failed_weak, epoch, view, None),
        );
        let (weak, failed_weak) = (window.as_weak(), window.as_weak());
        let outlines = LatestWorker::new(
            "rough-color-outlines",
            |job: &OutlineJob| job.epoch,
            move |job: OutlineJob, turn| {
                let views = trace_outlines(&job);
                if !turn.superseded() {
                    land_outlines(&weak, job.epoch, Some(views));
                }
            },
            move |epoch, _| land_outlines(&failed_weak, epoch, None),
        );
        Self {
            compare: Desk::Worker(compare),
            outlines: Desk::Worker(outlines),
        }
    }

    /// Asks for the pictures of one view. `Ok(Some(key))` is the `(epoch, view)` of a waiting
    /// request that this one pushed out.
    ///
    /// # Errors
    ///
    /// The worker thread could not be created; the request is dropped.
    pub fn compare(&self, job: CompareJob) -> io::Result<Option<(u64, usize)>> {
        self.compare.submit(job, |job| (job.epoch, job.view))
    }

    /// Asks for the outlines of the zones. A request that was pushed out needs no word: its
    /// number is old.
    ///
    /// # Errors
    ///
    /// The worker thread could not be created; the request is dropped.
    pub fn outlines(&self, job: OutlineJob) -> io::Result<()> {
        self.outlines.submit(job, |job| job.epoch).map(|_| ())
    }
}

#[cfg(test)]
impl PictureJobs {
    /// Keeps each request and starts no thread.
    pub(super) fn recorded() -> Self {
        Self::recording(false)
    }

    /// As a worker that still draws something else: each request pushes out the one before.
    pub(super) fn busy() -> Self {
        Self::recording(true)
    }

    fn recording(busy: bool) -> Self {
        Self {
            compare: Desk::Recorded {
                asked: RefCell::default(),
                busy,
            },
            outlines: Desk::Recorded {
                asked: RefCell::default(),
                busy,
            },
        }
    }

    /// Answers every request with an error.
    pub(super) const fn refused() -> Self {
        Self {
            compare: Desk::Refused,
            outlines: Desk::Refused,
        }
    }

    /// The `(epoch, view)` of every Compare request.
    pub(super) fn asked_compare(&self) -> Vec<(u64, usize)> {
        self.compare.asked(|job| (job.epoch, job.view))
    }

    /// The number of every outline request.
    pub(super) fn asked_outlines(&self) -> Vec<u64> {
        self.outlines.asked(|job| job.epoch)
    }
}

/// Takes the pictures of a view, or `None` when they could not be made.
pub(super) fn compare_done(
    host: &Rc<Host>,
    epoch: u64,
    view: usize,
    pictures: Option<ComparePictures>,
) {
    let taken = host.state.borrow_mut().take_compare(epoch, view, pictures);
    if taken {
        push_compare(host);
    }
}

/// Takes the traced outlines, or `None` when they could not be traced.
pub(super) fn outlines_done(host: &Rc<Host>, epoch: u64, views: Option<Vec<ViewOutlines>>) {
    if let Some(views) = views {
        let taken = host.state.borrow_mut().take_outlines(epoch, views);
        if taken {
            push_canvas(host);
        }
    } else {
        let current = host.state.borrow().outlines_current(epoch);
        if current {
            set_error(host, "The outlines of the zones could not be drawn.");
        }
    }
}

/// The outlines of the zones in every view of the rig, in photo pixels. The lists stay empty
/// when the scene is unusable.
#[must_use]
pub fn trace_outlines(job: &OutlineJob) -> Vec<ViewOutlines> {
    let mut out: Vec<ViewOutlines> = vec![Vec::new(); job.scene.rig.views.len()];
    if let Ok(scene) = job.scene.scene() {
        for overlay in project_overlay(&job.geometry, &scene, &OverlayOptions::default()) {
            if let Some(slot) = out.get_mut(overlay.view) {
                slot.extend(
                    overlay
                        .polylines
                        .into_iter()
                        .map(|line| (line.zone, line.pixels)),
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
