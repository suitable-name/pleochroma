//! A frame size a raster refuses reaches the frame's status line: the user sees why nothing
//! is drawn, and nothing panics.

use super::{PreviewPipeline, desktop_job, replan};

/// A size over `MAX_FRAME_PIXELS` (2^28): 20000 x 20000 is 4 * 10^8.
const OVERSIZE: (u32, u32) = (20_000, 20_000);

/// Solid (0), Both (2) and Diagram (3) frames of an oversize request each give a status
/// sentence that names the size, and draw no picture.
///
/// Fails when a refused `resize`, edges layer or diagram size is dropped: the status is then
/// empty, as for a good frame.
#[test]
fn an_oversize_preview_request_gives_a_status_sentence_and_no_panic() {
    for view_mode in [0_u8, 2, 3] {
        let mut pipeline = PreviewPipeline::new();
        let frame = replan(&mut pipeline, desktop_job(view_mode, OVERSIZE, -1));
        assert!(
            frame.status.contains("cannot be drawn") && frame.status.contains("20000"),
            "view {view_mode}: the refused size is not on the status line: {:?}",
            frame.status
        );
        assert!(
            !frame.has_edges,
            "view {view_mode}: an edge layer of a refused size"
        );
    }
}
