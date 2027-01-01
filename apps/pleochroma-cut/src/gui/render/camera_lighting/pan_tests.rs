//! Panning in the viewport and in a letterboxed render.

use super::pan_picture_size;
use pleochroma_solid::preview::camera::{RESET_POSE, pan_pose};

#[test]
fn the_solid_raster_pans_across_the_whole_viewport() {
    assert_eq!(
        pan_picture_size(false, (900.0, 700.0), (1920, 1080)),
        (900.0, 700.0)
    );
}

#[test]
fn a_traced_picture_pans_across_its_letterboxed_rectangle() {
    // A 16:9 render fills a 900x700 viewport's width; a 4:3 one fills a 900x500
    // viewport's height, as `image-fit: contain` draws them.
    assert_eq!(
        pan_picture_size(true, (900.0, 700.0), (1920, 1080)),
        (900.0, 506.25)
    );
    let (width, height) = pan_picture_size(true, (900.0, 500.0), (640, 480));
    assert!((width - 2000.0 / 3.0).abs() < 1e-3, "{width}");
    assert!((height - 500.0).abs() < 1e-3, "{height}");
}

#[test]
fn an_unknown_render_size_pans_across_the_viewport() {
    assert_eq!(
        pan_picture_size(true, (900.0, 700.0), (0, 1080)),
        (900.0, 700.0)
    );
    assert_eq!(
        pan_picture_size(true, (900.0, 700.0), (1920, 0)),
        (900.0, 700.0)
    );
}

#[test]
fn the_stone_reaches_the_edges_of_the_traced_picture_and_no_further() {
    let (width, height) = pan_picture_size(true, (900.0, 700.0), (1920, 1080));
    let far = pan_pose(RESET_POSE, 10_000.0, -10_000.0, width, height);
    assert!((far.pan[0] - 1920.0 / 1080.0).abs() < 1e-5, "{:?}", far.pan);
    assert_eq!(far.pan[1], 1.0);
}
