//! Whole-frame tracing for tests and examples: the two convenience entry points that trace a
//! sample range into a fresh buffer and have no way to refuse or cancel a request.
//!
//! The request paths never call them: they resolve the Stone Shadow and the Tray Reflection
//! first (`crate::assets::resolve_tray`), trace into a buffer they own and answer a refusal
//! with a message. These two panic where a request would be refused, which is what a test
//! wants.

#[cfg(test)]
use crate::{
    assets::environment_source,
    test_support::{to_the_eye, with_sky_axis},
};
use crate::{
    assets::{environment_for, resolve_tray, resolved_hdr_map},
    render_core::{
        SampleSpan, TraceStop, scene_camera, trace_into, trace_samples_with_gpu_cancellable,
        whitted::{self, TraceOutcome},
    },
};
use glam::Vec3;
use pleochroma::{optics::raytracer::FrameSolveReport, renderer::gpu_backend::GpuBackend};
use pleochroma_net::SceneState;
use std::sync::atomic::AtomicBool;

/// Traces samples `[first_sample, first_sample + samples)` across the whole frame on the CPU.
///
/// Parallel across `threads` CPU threads (`0` for all available cores), over
/// `scene.width x scene.height`. Returns the summed (not averaged) per-pixel XYZ radiance, one
/// [`Vec3`] per pixel in row-major order; disjoint sample ranges add up.
///
/// Returns an all-zero buffer (still correctly sized) if `samples`, `width` or `height` is
/// zero.
///
/// # Panics
///
/// - When the scene's angles or distance do not make a camera.
/// - When `scene` names an HDR map that no request resolved first (see
///   `crate::assets::resolved_hdr_map`).
/// - When `scene.stone_shadow` or `scene.tray_reflection` is set and the map or the mirror
///   cannot be built (a stone that is not closed).
/// - When a Ray-Traced scene cannot be traced (a tap range beyond the scene's AA taps, or a
///   scene the engine declines): the message names the reason, and no zero frame is returned.
/// - When a Ray-Traced trace ends as cancelled, although nothing cancels it.
#[must_use]
pub fn trace_samples(
    scene: &SceneState,
    first_sample: u32,
    samples: u32,
    threads: usize,
) -> Vec<Vec3> {
    let mut buffer = vec![Vec3::ZERO; scene.width as usize * scene.height as usize];
    if samples == 0 || scene.width == 0 || scene.height == 0 {
        return buffer;
    }
    let camera = scene_camera(scene).expect("the scene's camera is valid (see `# Panics`)");
    let never_cancel = AtomicBool::new(false);
    let hdr_map = resolved_hdr_map(scene);
    let tray = resolve_tray(scene, None, &never_cancel)
        .expect("the shadow and the mirror of this scene can be built (see `# Panics`)");
    let environment = environment_for(scene, hdr_map.as_deref(), tray.view(), &camera);
    if scene.engine.is_ray() {
        let outcome = whitted::trace(
            scene,
            tray.view(),
            (first_sample, samples),
            threads,
            false,
            &never_cancel,
            &mut buffer,
        );
        require_done(outcome);
        return buffer;
    }
    // The flag is never set, so the pass always runs to the end.
    let _ = trace_into(
        scene,
        SampleSpan::new(first_sample, samples),
        threads,
        &camera,
        environment,
        &mut buffer,
        &never_cancel,
    );
    buffer
}

/// Samples `[first, first + count)` of the Path-Traced `scene` with the zenith of its studio
/// light written to `axis`, from the lighting fixed to the stone.
///
/// It does not go through `environment_for`, so it is the reference for what that turns.
#[cfg(test)]
pub(crate) fn sky_reference(
    scene: &SceneState,
    axis: Vec3,
    (first, count): (u32, u32),
) -> Vec<Vec3> {
    let camera = scene_camera(scene).expect("the test scene's camera is valid");
    let environment = with_sky_axis(environment_source(scene, None), axis);
    let mut buffer = vec![Vec3::ZERO; scene.width as usize * scene.height as usize];
    assert!(trace_into(
        scene,
        SampleSpan::new(first, count),
        1,
        &camera,
        environment,
        &mut buffer,
        &AtomicBool::new(false),
    ));
    buffer
}

/// The sum over all pixels and lanes of how far two pictures are apart.
#[cfg(test)]
pub(crate) fn picture_distance(a: &[Vec3], b: &[Vec3]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(a, b)| (*a - *b).abs().element_sum())
        .sum()
}

/// Asserts that `drawn`, samples `range` of `scene`, is lit with the zenith at the viewer, and
/// that the picture lit over the table is another one.
#[cfg(test)]
pub(crate) fn assert_lit_about_the_viewer(
    drawn: &[Vec3],
    scene: &SceneState,
    range: (u32, u32),
    what: &str,
) {
    let want = sky_reference(scene, to_the_eye(scene.yaw, scene.pitch), range);
    let fixed = sky_reference(scene, Vec3::Y, range);
    let total: f32 = want.iter().copied().map(Vec3::element_sum).sum();
    assert!(total > 0.0, "{what}: premise: a lit picture");
    let off = picture_distance(drawn, &want);
    assert!(off <= 1e-3 * total, "{what}: {off} of {total}");
    let stale = picture_distance(&want, &fixed);
    assert!(stale > 1e-2 * total, "{what}: premise: {stale} of {total}");
}

/// Panics unless a Ray-Traced trace ran to its end, so no partial buffer is handed to a test.
fn require_done(outcome: TraceOutcome) {
    match outcome {
        TraceOutcome::Done => {}
        TraceOutcome::Cancelled => {
            panic!("the trace was cancelled although `never_cancel` is never set")
        }
        TraceOutcome::Refused(reason) => {
            panic!("the Ray-Traced request cannot be traced: {reason}")
        }
    }
}

/// [`trace_samples`], preferring `gpu`: the CPU tracer takes over whenever `gpu` declines.
///
/// Same contract as [`trace_samples`]: summed, never averaged, and disjoint sample ranges add
/// up, so a GPU worker's ranges merge with a CPU viewer's.
///
/// # Panics
///
/// - When `scene.stone_shadow` or `scene.tray_reflection` is set and the map or the mirror
///   cannot be built (a stone that is not closed).
/// - When the request is refused: a Ray-Traced scene the engine declines or a scene whose camera
///   is not valid (the message names the reason).
/// - When `scene` names an HDR map that no request resolved first (see
///   `crate::assets::resolved_hdr_map`).
///
/// It never panics for a cancellation: the flag it passes is never set.
#[must_use]
pub fn trace_samples_with_gpu(
    gpu: &GpuBackend,
    scene: &SceneState,
    first_sample: u32,
    samples: u32,
    threads: usize,
) -> Vec<Vec3> {
    let never_cancel = AtomicBool::new(false);
    let tray = resolve_tray(scene, None, &never_cancel)
        .expect("the shadow and the mirror of this scene can be built (see `# Panics`)");
    // The test entries hand out sums only; the solve report has its own tests.
    match trace_samples_with_gpu_cancellable(
        gpu,
        scene,
        (first_sample, samples),
        threads,
        &never_cancel,
        (tray.view(), &mut FrameSolveReport::default()),
    ) {
        Ok(sum) => sum,
        Err(TraceStop::Refused(reason)) => panic!("the request cannot be traced: {reason}"),
        Err(TraceStop::Cancelled) => {
            panic!("the dispatch was cancelled although `never_cancel` is never set")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The passing control of the completion check.
    #[test]
    fn a_finished_trace_passes() {
        require_done(TraceOutcome::Done);
    }

    /// Fails when a cancelled trace's buffer is accepted as a result.
    #[test]
    #[should_panic(expected = "the trace was cancelled")]
    fn a_cancelled_trace_is_not_a_result() {
        require_done(TraceOutcome::Cancelled);
    }

    /// Fails when a refusal is accepted or loses its reason.
    #[test]
    #[should_panic(expected = "cannot be traced: no such taps")]
    fn a_refused_trace_names_its_reason() {
        require_done(TraceOutcome::Refused("no such taps".to_owned()));
    }
}

/// Observations scoped to one real joined worker and its producer threads. Other
/// connections in the same process have no observer, even in concurrent tests.
#[cfg(test)]
pub(crate) mod observed {
    use crate::render_core::hybrid::observe::RequestProbe;
    use std::{
        cell::RefCell,
        sync::{Arc, atomic::AtomicBool, mpsc},
    };

    pub enum Event {
        Request(u32, u32),
        Pass(u32, u32),
        Batch {
            cancel: Arc<AtomicBool>,
            resume: mpsc::Sender<()>,
        },
    }

    /// What one connection thread's requests are watched by.
    struct Watch {
        events: Option<mpsc::Sender<Event>>,
        probe: Option<Arc<RequestProbe>>,
    }

    thread_local! {
        static WATCH: RefCell<Watch> = const {
            RefCell::new(Watch {
                events: None,
                probe: None,
            })
        };
    }

    pub fn install(observer: Option<mpsc::Sender<Event>>) {
        WATCH.with_borrow_mut(|watch| watch.events = observer);
    }

    pub fn current() -> Option<mpsc::Sender<Event>> {
        WATCH.with_borrow(|watch| watch.events.clone())
    }

    /// Hands the requests this connection thread streams the probe that watches them.
    pub fn install_probe(probe: Arc<RequestProbe>) {
        WATCH.with_borrow_mut(|watch| watch.probe = Some(probe));
    }

    pub fn probe() -> Option<Arc<RequestProbe>> {
        WATCH.with_borrow(|watch| watch.probe.clone())
    }

    pub fn note(event: Event) {
        if let Some(tx) = current() {
            let _ = tx.send(event);
        }
    }

    /// The batch thread has received a real CPU item. Hold it before tracing
    /// so the test can watch the worker's own cancellation flag before release.
    pub fn hold_item(cancel: &Arc<AtomicBool>) {
        let Some(tx) = current() else {
            return;
        };
        let (resume, release) = mpsc::channel();
        if tx
            .send(Event::Batch {
                cancel: Arc::clone(cancel),
                resume,
            })
            .is_ok()
        {
            release
                .recv_timeout(crate::test_support::WAIT)
                .expect("release the held item");
        }
    }
}
