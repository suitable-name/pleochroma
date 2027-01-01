//! The Solid view's pick buffer is handed back and reused.

use super::*;
use crate::preview::{
    PickBuffer, PickBufferError,
    render::frame_pick,
    text_status::{pick_mismatch_sentence, with_text_sentence},
};

/// A pick buffer the sink hands back is the allocation the next Solid frame fills, and
/// the second picture and pick buffer equal a fresh render.
///
/// Fails while `render_request` leaves the rasterizer with an empty pick Vec after
/// `take_pick` and nothing refills it: the second frame's buffer is then a new allocation.
#[test]
fn a_pick_buffer_handed_back_is_the_allocation_of_the_next_solid_frame() {
    let (mut pipeline, first) = small_planned_pipeline();
    let first_pointer = first.pick.pick().as_ptr();
    pipeline.recycle_pick(first.pick);
    let second = pipeline
        .reproject(PIN_CAMERA, SMALL, ViewMode::Solid, None)
        .expect("reprojected");
    assert_eq!(
        second.pick.pick().as_ptr(),
        first_pointer,
        "the handed-back buffer was cleared and filled again"
    );
    let (fresh_pipeline, fresh) = small_planned_pipeline();
    assert_eq!(second.pick.pick(), fresh.pick.pick(), "same pick buffer");
    assert_eq!(
        fnv(pipeline.solid_rgba()),
        fnv(fresh_pipeline.solid_rgba()),
        "same picture"
    );
    assert!(second.pick.pick().iter().any(|&id| id != 0), "a real pick");
}

/// The empty pick buffer a Diagram frame hands back does not replace the real spare the
/// Solid view handed back before it: the next Solid frame still fills the real allocation.
///
/// Fails while `recycle_pick` overwrites the spare with whatever was handed back last.
#[test]
fn an_empty_pick_handed_back_after_a_real_one_keeps_the_real_spare() {
    let (mut pipeline, first) = small_planned_pipeline();
    let first_pointer = first.pick.pick().as_ptr();
    pipeline.recycle_pick(first.pick);
    pipeline.recycle_pick(PickBuffer::default());
    let second = pipeline
        .reproject(PIN_CAMERA, SMALL, ViewMode::Solid, None)
        .expect("reprojected");
    assert_eq!(second.pick.pick().as_ptr(), first_pointer);
}

/// A buffer that is not handed back is not reused (the frame before keeps its own),
/// so the recycling is the consumer's choice and no frame shares a live buffer.
///
/// Fails when the rasterizer's buffer is shared between two frames the sink still reads.
#[test]
fn a_pick_buffer_that_is_kept_is_not_shared_with_the_next_frame() {
    let (mut pipeline, first) = small_planned_pipeline();
    let second = pipeline
        .reproject(PIN_CAMERA, SMALL, ViewMode::Solid, None)
        .expect("reprojected");
    assert_ne!(first.pick.pick().as_ptr(), second.pick.pick().as_ptr());
    assert_eq!(first.pick.pick(), second.pick.pick());
}

/// A pick buffer that does not match its raster size is reported, not replaced by
/// a silent empty one: the typed error comes back with the size and the length, and the
/// sentence for the status line names them.
///
/// Fails while the mismatch is turned into `PickBuffer::default()` with no error.
#[test]
fn a_pick_buffer_that_does_not_match_its_size_is_reported() {
    let mut rasterizer = SolidRasterizer::new(4, 3);
    let _taken = rasterizer.take_pick();
    let (pick, error) = frame_pick(&mut rasterizer);
    assert_eq!(
        error,
        Some(PickBufferError {
            width: 4,
            height: 3,
            len: 0
        })
    );
    assert_eq!(pick.pick(), [] as [u32; 0]);
    let sentence = pick_mismatch_sentence(error.expect("an error"));
    let status = with_text_sentence(String::new(), Some(sentence));
    assert!(
        status.contains("4 x 3") && status.contains("got 0"),
        "{status}"
    );
    let (whole, none) = frame_pick(&mut SolidRasterizer::new(4, 3));
    assert!(none.is_none() && whole.pick().len() == 12);
}
