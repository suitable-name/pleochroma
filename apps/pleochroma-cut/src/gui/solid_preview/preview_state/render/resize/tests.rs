use super::super::{RenderLinks, RenderWorker};
use super::super::super::{
    SolidPreviewState,
    controller::PreviewWork,
    health::PictureFailure,
    picture::{PictureSubject, PictureToken},
    request::{RedrawRequest, StampedRequest},
    sink::{PresentationReceipt, PreviewFrame, PreviewSink},
    tests::{CAMERA, box_planes, replan::planned_request},
};
use pleochroma_solid::preview::{
    CameraPose, FacetOverlay, StoneGeometryBuf, ViewMode, ViewSerial, ViewSlot, test_pins::pin_design,
};
use std::sync::{Arc, Mutex, atomic::Ordering, mpsc};

const SIZE: (u32, u32) = (24, 20);
const GENERATION: u64 = 7;

#[derive(Default)]
struct WindowSink {
    frames: Mutex<Vec<PreviewFrame>>,
    failures: Mutex<Vec<PictureFailure>>,
}

impl PreviewSink for WindowSink {
    fn apply(&self, frame: PreviewFrame) {
        self.frames.lock().expect("frame list").push(frame);
    }

    fn confirms_presentation(&self) -> bool {
        true
    }

    fn failed(&self, failure: PictureFailure) {
        self.failures.lock().expect("failure list").push(failure);
    }
}

impl WindowSink {
    fn count(&self) -> usize {
        self.frames.lock().expect("frame list").len()
    }

    fn receipt(&self, index: usize) -> Arc<PresentationReceipt> {
        self.frames.lock().expect("frame list")[index]
            .presentation.as_ref().expect("the frame can cover a resize").clone()
    }

    fn last_size(&self) -> Option<(u32, u32)> {
        self.frames.lock().expect("frame list").last()?.geometry.as_ref().map(|geometry| geometry.size)
    }
}

fn stamp(token: PictureToken, request: RedrawRequest) -> StampedRequest {
    StampedRequest { token, request, resize_only: false, sequence: 0, filed: None }
}

fn view(size: (u32, u32)) -> ViewSlot {
    ViewSlot { camera: CAMERA, size, view_mode: ViewMode::Solid, serial: ViewSerial::next() }
}

fn resize(token: PictureToken, view: ViewSlot) -> StampedRequest {
    StampedRequest {
        resize_only: true,
        ..stamp(token, RedrawRequest::Reproject {
            geometry: Arc::new(StoneGeometryBuf::from_halfspaces(&box_planes(0.6))),
            stone_generation: GENERATION,
            camera: view.camera,
            size: view.size,
            view_mode: view.view_mode,
            gear: None,
            view_serial: view.serial,
            overlay: None,
            echo: true,
        })
    }
}

/// Draws a committed frame, with its receipt left pending until the test presents or rejects it.
fn window(
    work: PreviewWork,
) -> (Arc<SolidPreviewState>, Arc<WindowSink>, RenderWorker, PictureToken) {
    let sink = Arc::new(WindowSink::default());
    let state = SolidPreviewState::with_work(sink.clone(), work);
    let design = state.take_picture(PictureSubject::Design);
    let mut worker = RenderWorker::new(RenderLinks::of(&state));
    worker.handle(stamp(design, planned_request(pin_design(), 0, SIZE, GENERATION)));
    assert_eq!(sink.count(), 1);
    assert_eq!(sink.last_size(), Some(SIZE));
    (state, sink, worker, design)
}

#[test]
fn an_equal_resize_keeps_one_frame_but_still_orders_older_views() {
    let (_state, sink, mut worker, design) = window(PreviewWork::default());
    let older = view((31, 20));
    worker.handle(resize(design, view(SIZE)));
    assert_eq!(sink.count(), 1, "the pending delivery supplies the equal resize");
    sink.receipt(0).finish(true);
    worker.handle(resize(design, view(SIZE)));
    assert_eq!(sink.count(), 1, "the presented frame still supplies the equal resize");

    // An ordinary request still draws, but cannot undo the skipped resize's newer view stamp.
    let mut late = resize(design, older);
    late.resize_only = false;
    worker.handle(late);
    assert_eq!(sink.count(), 2);
    assert_eq!(sink.last_size(), Some(SIZE));

    let wider = (40, 20);
    worker.handle(resize(design, view(wider)));
    assert_eq!(sink.count(), 3);
    assert_eq!(sink.last_size(), Some(wider));
}

#[test]
fn the_same_extent_still_draws_when_the_camera_mode_scale_inset_or_owner_changes() {
    let (state, sink, mut worker, design) = window(PreviewWork::default());
    sink.receipt(0).finish(true);
    state.set_caption_inset(5);
    worker.handle(resize(design, view(SIZE)));
    assert_eq!(sink.count(), 2, "caption inset");

    state.set_display_scale(1.25);
    worker.handle(resize(design, view(SIZE)));
    assert_eq!(sink.count(), 3, "display scale");

    let tilted = CameraPose { yaw: CAMERA.yaw + 0.1, ..CAMERA };
    worker.handle(resize(design, ViewSlot { camera: tilted, ..view(SIZE) }));
    assert_eq!(sink.count(), 4, "camera");
    worker.handle(resize(design, ViewSlot {
        camera: tilted, view_mode: ViewMode::Diagram, ..view(SIZE)
    }));
    assert_eq!(sink.count(), 5, "mode");

    let library = state.take_picture(PictureSubject::Library { entry_id: 9 });
    worker.handle(resize(design, view(SIZE)));
    assert_eq!(sink.count(), 5, "stale design request after an owner change");
    worker.handle(resize(library, view(SIZE)));
    assert_eq!(sink.count(), 6, "the new owner still draws");
}

#[test]
fn a_rejected_predecessor_requeues_only_the_resize_that_is_still_current() {
    let (state, sink, mut worker, design) = window(PreviewWork::default());
    let (wake, requests) = mpsc::channel();
    *state.wake.lock().expect("render wake") = Some(wake);
    let layout = view(SIZE);
    *state.newest_view.lock().expect("latest view") = Some(layout);
    state.render_sequence.store(1, Ordering::Relaxed);
    worker.handle(StampedRequest { sequence: 1, ..resize(design, layout) });
    assert!(matches!(requests.try_recv(), Err(mpsc::TryRecvError::Empty)));
    sink.receipt(0).finish(false);
    requests.try_recv().expect("the rejected frame wakes a retry");
    let retry = state.gate.take().expect("the latest equal resize is retried");
    assert!(!retry.resize_only);
    worker.handle(retry);
    assert_eq!(sink.count(), 2);

    let latest = view(SIZE);
    *state.newest_view.lock().expect("latest view") = Some(latest);
    state.render_sequence.store(3, Ordering::Relaxed);
    worker.handle(StampedRequest { sequence: 3, ..resize(design, latest) });
    state.submit(RedrawRequest::UpdateFacetOverlay(FacetOverlay::default()), design);
    sink.receipt(1).finish(false);
    requests.try_recv().expect("the newer ordinary request wakes the worker");
    assert!(matches!(requests.try_recv(), Err(mpsc::TryRecvError::Empty)));
    let ordinary = state.gate.take().expect("the newer work remains queued");
    assert!(matches!(ordinary.request, RedrawRequest::UpdateFacetOverlay(_)));
}

#[test]
fn a_failed_raster_and_coalesced_overlay_are_never_hidden_by_resize_reuse() {
    let work = PreviewWork {
        draw: Arc::new(|draw, request| {
            assert!(
                !matches!(request, RedrawRequest::Reproject { size: (31, 20), .. }),
                "the raster fails after the earlier presented frame"
            );
            draw.draw(request)
        }),
        ..PreviewWork::default()
    };
    let (_state, sink, mut worker, design) = window(work);
    sink.receipt(0).finish(true);
    let overlaid = StampedRequest::coalesce(
        resize(design, view(SIZE)),
        stamp(design, RedrawRequest::UpdateFacetOverlay(FacetOverlay::default())),
    );
    worker.handle(overlaid);
    assert_eq!(sink.count(), 2, "coalesced overlay work draws");

    sink.receipt(1).finish(true);
    worker.handle(resize(design, view((31, 20))));
    let failures = sink.failures.lock().expect("failure list");
    assert_eq!(failures.as_slice(), [PictureFailure { token: design, generation: GENERATION }]);
    drop(failures);
    worker.handle(resize(design, view(SIZE)));
    assert_eq!(sink.count(), 3, "the old raster cannot cover recovery after a panic");
    assert_eq!(sink.last_size(), Some(SIZE));
}
