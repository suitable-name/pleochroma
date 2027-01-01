//! Worker-thread coalescing/lifecycle tests for [`super::SolidPreviewState`],
//! plus the replan/plan-worker tests in [`replan`].
//!
//! What the render side remembers between requests, and what a job plans, is tested in
//! `pleochroma_solid::preview` (`tests::worker_state`, `tests::plan_frames`); the tests here
//! need this app's own gate, controller, worker threads or sink.

use super::*;
use glam::Vec3;
use pleochroma_solid::preview::{ViewMode, ViewSerial};
use std::{
    sync::{Arc, Condvar, Mutex, PoisonError},
    time::Duration,
};

mod pins;
mod pointer;
mod preview_plan;
pub(super) mod replan;
mod worker_failures;
mod worker_findings;
mod worker_loop;

/// Draws a test stone of bare planes as the design.
fn request_bare_redraw(
    state: &SolidPreviewState,
    planes: &[(Vec3, f32)],
    camera: CameraPose,
    size: (u32, u32),
    view_mode: u8,
) {
    state.request_redraw(StoneRedraw {
        subject: PictureSubject::Design,
        geometry: pleochroma_solid::preview::StoneGeometryBuf::from_halfspaces(planes),
        generation: 0,
        camera,
        size,
        view_mode,
        wheel: None,
        echo: false,
    });
}

#[derive(Default)]
struct Arrivals {
    frames: Vec<(bool, String)>,
    filed: Vec<(u64, PictureSubject)>,
}

pub(super) struct FakeSink {
    calls: Mutex<Arrivals>,
    /// The number of planes of each received frame, parallel to `calls`.
    plane_counts: Mutex<Vec<usize>>,
    /// Whether each received frame carries a Diagram image, parallel to `calls`.
    diagrams: Mutex<Vec<bool>>,
    /// The camera pose each received frame was drawn at, parallel to `calls`.
    cameras: Mutex<Vec<Option<CameraPose>>>,
    /// The design generation each received frame carries, parallel to `calls`.
    generations: Mutex<Vec<u64>>,
    /// The length of each received frame's hover table, parallel to `calls`.
    hover_lens: Mutex<Vec<usize>>,
    /// The `(planned, generation, token)` of each received frame, parallel to `calls`.
    stamps: Mutex<Vec<(bool, u64, PictureToken)>>,
    /// Each received frame's diagram, parallel to `calls`, kept as the real sink keeps the one
    /// on screen (a test takes it out to hand it back).
    diagram_frames: Mutex<Vec<Option<pleochroma_solid::diagram2d::DiagramFrame>>>,
    /// Each received frame's Solid pick buffer, parallel to `calls`, kept like `diagram_frames`.
    pick_frames: Mutex<Vec<Option<pleochroma_solid::preview::PickBuffer>>>,
    /// Every failure reported, in order.
    failures: Mutex<Vec<PictureFailure>>,
    /// Whether each received frame is outdated, parallel to `calls`.
    outdated: Mutex<Vec<bool>>,
    /// Whether each received frame is held over, parallel to `calls`.
    held_over: Mutex<Vec<bool>>,
    /// The bytes of each received frame's Solid picture, parallel to `calls`.
    images: Mutex<Vec<Option<Vec<u8>>>>,
    /// For each received frame, whether it has a panel, and then whether that holds findings.
    panels: Mutex<Vec<Option<bool>>>,
    /// The number of findings updates delivered.
    findings: Mutex<usize>,
    /// Signalled for every drawn frame, filed plan or failure so tests can wait for any.
    arrived: Condvar,
    /// While `true`, [`PreviewSink::apply`] blocks after it recorded its frame: the worker is
    /// held inside the sink, so a test queues requests behind a frame it controls.
    hold: Mutex<bool>,
    /// Signalled when `hold` is lowered.
    released: Condvar,
}

struct HeldFrames<'a>(&'a FakeSink);

impl Drop for HeldFrames<'_> {
    fn drop(&mut self) {
        self.0.set_hold(false);
    }
}

impl FakeSink {
    fn hold_frames(&self) -> HeldFrames<'_> {
        self.set_hold(true);
        HeldFrames(self)
    }

    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            calls: Mutex::new(Arrivals::default()),
            plane_counts: Mutex::new(Vec::new()),
            diagrams: Mutex::new(Vec::new()),
            cameras: Mutex::new(Vec::new()),
            generations: Mutex::new(Vec::new()),
            hover_lens: Mutex::new(Vec::new()),
            stamps: Mutex::new(Vec::new()),
            diagram_frames: Mutex::new(Vec::new()),
            pick_frames: Mutex::new(Vec::new()),
            failures: Mutex::new(Vec::new()),
            outdated: Mutex::new(Vec::new()),
            held_over: Mutex::new(Vec::new()),
            images: Mutex::new(Vec::new()),
            panels: Mutex::new(Vec::new()),
            findings: Mutex::new(0),
            arrived: Condvar::new(),
            hold: Mutex::new(false),
            released: Condvar::new(),
        })
    }

    /// Holds the worker inside [`PreviewSink::apply`] after its next frame (`true`), or lets it
    /// go (`false`).
    fn set_hold(&self, hold: bool) {
        *self.hold.lock().unwrap_or_else(PoisonError::into_inner) = hold;
        self.released.notify_all();
    }

    /// Whether each frame received so far carries a Diagram image, in arrival order.
    fn diagrams(&self) -> Vec<bool> {
        self.diagrams
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The camera pose of every frame received so far, in arrival order.
    fn cameras(&self) -> Vec<Option<CameraPose>> {
        self.cameras
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The design generation of every frame received so far, in arrival order.
    fn generations(&self) -> Vec<u64> {
        self.generations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Takes the diagram of the `index`-th frame received, as the sink takes a frame off
    /// screen.
    fn take_diagram(&self, index: usize) -> Option<pleochroma_solid::diagram2d::DiagramFrame> {
        self.diagram_frames
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(index)?
            .take()
    }

    /// Takes the pick buffer of the `index`-th frame received, as the sink takes a frame off
    /// screen.
    fn take_pick(&self, index: usize) -> Option<pleochroma_solid::preview::PickBuffer> {
        self.pick_frames
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(index)?
            .take()
    }

    /// The `(planned, generation, token)` of every frame received so far, in arrival order.
    fn stamps(&self) -> Vec<(bool, u64, PictureToken)> {
        self.stamps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The hover-table length of every frame received so far, in arrival order.
    fn hover_lens(&self) -> Vec<usize> {
        self.hover_lens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The plane count of every frame received so far, in arrival order.
    fn plane_counts(&self) -> Vec<usize> {
        self.plane_counts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn wait_until_filed(
        &self,
        what: &str,
        timeout: Duration,
        count: usize,
    ) -> Vec<(u64, PictureSubject)> {
        let (held, result) = self.arrived.wait_timeout_while(
            self.calls.lock().unwrap_or_else(PoisonError::into_inner),
            timeout,
            |arrivals| arrivals.filed.len() < count,
        ).unwrap_or_else(PoisonError::into_inner);
        assert!(!result.timed_out(), "timed out waiting for {what}: {:?}", held.filed);
        held.filed.clone()
    }

    /// The failures reported so far, in order.
    fn failures(&self) -> Vec<PictureFailure> {
        self.failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Blocks until `count` failures were reported and returns them.
    fn wait_until_failed(
        &self,
        what: &str,
        timeout: Duration,
        count: usize,
    ) -> Vec<PictureFailure> {
        let (held, result) = self
            .arrived
            .wait_timeout_while(
                self.calls.lock().unwrap_or_else(PoisonError::into_inner),
                timeout,
                |_| self.failures().len() < count,
            )
            .unwrap_or_else(PoisonError::into_inner);
        drop(held);
        assert!(!result.timed_out(), "timed out waiting for {what}");
        self.failures()
    }

    /// Blocks until `ready` holds for the frames received so far and returns them;
    /// panics naming `what` if that does not happen within `timeout`.
    fn wait_until(
        &self,
        what: &str,
        timeout: Duration,
        ready: impl Fn(&[(bool, String)]) -> bool,
    ) -> Vec<(bool, String)> {
        let (guard, result) = self
            .arrived
            .wait_timeout_while(
                self.calls.lock().unwrap_or_else(PoisonError::into_inner),
                timeout,
                |calls| !ready(&calls.frames),
            )
            .unwrap_or_else(PoisonError::into_inner);
        assert!(
            !result.timed_out(),
            "timed out after {timeout:?} waiting for {what}; frames received: {:?}",
            guard.frames
        );
        guard.frames.clone()
    }
}

impl PreviewSink for FakeSink {
    fn failed(&self, failure: PictureFailure) {
        self.failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(failure);
        // Taken after the push, so a waiting test is already asleep or sees it.
        drop(self.calls.lock().unwrap_or_else(PoisonError::into_inner));
        self.arrived.notify_all();
    }

    fn apply_findings(&self, _findings: LateFindings) {
        *self.findings.lock().unwrap_or_else(PoisonError::into_inner) += 1;
    }

    fn file_plan(&self, plan: FiledPlan) {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
            .filed.push((plan.generation, plan.token.subject));
        self.arrived.notify_all();
    }

    fn apply(&self, frame: PreviewFrame) {
        // Before `calls`, which the waiting test wakes on: the count is there by then.
        self.plane_counts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(frame.planes.len());
        self.diagrams
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(frame.diagram.is_some());
        self.outdated
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(frame.freshness.outdated);
        self.held_over
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(frame.freshness.held_over);
        self.images
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(frame.image.as_ref().map(|image| image.as_bytes().to_vec()));
        self.panels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(frame.panel.as_ref().map(|panel| panel.findings.is_some()));
        self.cameras
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(frame.geometry.as_ref().map(|geometry| geometry.camera));
        self.generations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(frame.generation);
        self.hover_lens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(frame.hover_text.len());
        self.stamps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((frame.planned, frame.generation, frame.token));
        self.diagram_frames
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(frame.diagram);
        self.pick_frames
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Some(frame.pick));
        let mut hold = self.hold.lock().unwrap_or_else(PoisonError::into_inner);
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        calls.frames.push((frame.has_solid, frame.status));
        drop(calls);
        self.arrived.notify_all();
        while *hold {
            hold = self
                .released
                .wait(hold)
                .unwrap_or_else(PoisonError::into_inner);
        }
        drop(hold);
    }
}

/// Upper bound on how long a worker may take to deliver the awaited frame.
const DEADLINE: Duration = Duration::from_secs(5);

pub(super) fn box_planes(y_half: f32) -> Vec<(Vec3, f32)> {
    vec![
        (Vec3::X, 1.0),
        (Vec3::NEG_X, 1.0),
        (Vec3::Y, y_half),
        (Vec3::NEG_Y, y_half),
        (Vec3::Z, 1.0),
        (Vec3::NEG_Z, 1.0),
    ]
}

fn unbounded_planes() -> Vec<(Vec3, f32)> {
    vec![(Vec3::X, 1.0), (Vec3::NEG_X, 1.0)]
}

pub(super) const CAMERA: CameraPose = CameraPose {
    roll: 0.0,
    yaw: 0.0,
    pitch: 0.0,
    distance: 5.0,
    pan: [0.0, 0.0],
};

#[test]
fn a_single_request_eventually_reaches_the_sink() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    request_bare_redraw(&state, &box_planes(0.6), CAMERA, (16, 16), 0);

    let calls = sink.wait_until("the single frame", DEADLINE, |c| !c.is_empty());
    assert_eq!(calls.len(), 1);
    assert!(calls[0].0, "a closed box must report has_solid");
}

/// Coalescing is checked by construction, not by a count that depends on how fast the
/// worker is. The worker is held inside the sink on the first frame; the nine requests queued
/// behind it (eight that never close, then one that does) can only leave the gate as ONE
/// request, so exactly two frames arrive and the second is the last request's.
#[test]
fn coalesces_a_burst_of_requests_to_the_latest() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let held = sink.hold_frames();

    request_bare_redraw(&state, &unbounded_planes(), CAMERA, (16, 16), 0);
    sink.wait_until("the held first frame", DEADLINE, |c| !c.is_empty());
    for _ in 0..8 {
        request_bare_redraw(&state, &unbounded_planes(), CAMERA, (16, 16), 0);
    }
    request_bare_redraw(&state, &box_planes(0.6), CAMERA, (16, 16), 0);
    drop(held);

    let calls = sink.wait_until("the closed frame", DEADLINE, |c| c.len() >= 2);
    assert_eq!(
        calls.len(),
        2,
        "the nine queued requests coalesce into one render: {calls:?}"
    );
    assert!(!calls[0].0, "the first frame is the unbounded request");
    assert!(
        calls[1].0,
        "the frame after the burst reflects the LAST submitted request"
    );
}

#[test]
fn a_non_closed_request_reports_has_solid_false_with_a_reason() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    request_bare_redraw(&state, &unbounded_planes(), CAMERA, (16, 16), 0);

    let calls = sink.wait_until("the unbounded frame", DEADLINE, |c| !c.is_empty());
    let (has_solid, status) = calls.last().unwrap();
    assert!(!has_solid);
    assert!(status.contains("do not close the stone"), "got: {status}");
}

/// Once a real solid has closed, a temporary unbounded state must keep
/// showing the last solid, dimmed, not blank the viewport.
#[test]
fn an_unbounded_request_after_a_closed_one_keeps_showing_the_last_solid() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    request_bare_redraw(&state, &box_planes(0.6), CAMERA, (16, 16), 0);
    let first = sink.wait_until("the first frame", DEADLINE, |c| !c.is_empty());
    assert!(first.last().unwrap().0, "the first frame must close");

    request_bare_redraw(&state, &unbounded_planes(), CAMERA, (16, 16), 0);
    let calls = sink.wait_until("the second frame", DEADLINE, |c| c.len() >= 2);
    let (has_solid, status) = calls.last().unwrap().clone();
    assert!(
        has_solid,
        "a held-over closed solid must still be shown, not blanked"
    );
    assert!(status.contains("do not close the stone"), "got: {status}");
}
