//! The size of the frame on screen, which the Solid view maps the pointer through.

use super::*;

/// A frame of `size` with nothing in it but the size, which is all the pointer reads.
fn frame_of(size: (u32, u32)) -> FrameGeometry {
    FrameGeometry {
        corner_points: Arc::new(Vec::new()),
        corner_facets: Arc::new(Vec::new()),
        facet_centroids: Arc::new(Vec::new()),
        bounding_radius: 1.0,
        camera: CAMERA,
        size,
        diagram: None,
        visible_tiers: None,
    }
}

/// The controller reads the size of the frame the sink last stored: the shared geometry the
/// window attaches, replaced by every frame that lands, and gone with it.
///
/// Fails when the controller keeps the size of the first frame (the removed thread-local's
/// behaviour after a geometry-less frame) or reads no frame at all.
#[test]
fn the_controller_reads_the_size_of_the_stored_frame() {
    let state = SolidPreviewState::new(FakeSink::new());
    let shared = Arc::new(Mutex::new(None));
    assert_eq!(state.drawn_frame_size(), None, "nothing attached");
    state.attach_frame_geometry(Arc::clone(&shared));
    assert_eq!(state.drawn_frame_size(), None, "attached, no frame yet");

    *shared.lock().expect("locks") = Some(frame_of((200, 100)));
    assert_eq!(state.drawn_frame_size(), Some((200, 100)));

    *shared.lock().expect("locks") = Some(frame_of((400, 200)));
    assert_eq!(
        state.drawn_frame_size(),
        Some((400, 200)),
        "the next frame is drawn at the new size"
    );

    *shared.lock().expect("locks") = None;
    assert_eq!(
        state.drawn_frame_size(),
        None,
        "a frame with no geometry leaves no size"
    );
}
