//! The desktop takes the handle placement, size, hit radius and selection hints from the
//! editor crate. Their behaviour is tested there (`manipulate::selection_hint`) and through
//! the real window in the UI harness (`handle_sizing`). The desktop's own part, the radius in
//! the pixels of the frame on screen, is tested here.

use super::handles::grab_radius_in_frame;
use pleochroma_editor::manipulate::HANDLE_HIT_RADIUS_PX;

/// Fails when the grab radius ignores the scale of the frame on screen or the handle size.
#[test]
fn the_grab_radius_follows_the_frames_scale_and_the_handle_size() {
    for (handle_scale, frame_scale, factor) in [
        (1.0_f32, 1.0_f32, 1.0_f32),
        (1.0, 2.0, 2.0),
        (1.6, 1.0, 1.6),
        (1.6, 1.5, 2.4),
    ] {
        let radius = grab_radius_in_frame(handle_scale, frame_scale);
        let error = HANDLE_HIT_RADIUS_PX.mul_add(-factor, radius);
        assert!(error.abs() < 1e-4, "{handle_scale} {frame_scale}: {radius}");
    }
}

/// The code of a source file up to its test-only items: the sample layout and the inline test
/// module. (A `cfg(test)` import near the top must not end the scan.)
fn code_of(source: &str) -> &str {
    let code = source
        .split("pub(super) fn sample_layout")
        .next()
        .unwrap_or(source);
    code.split("mod tests {").next().unwrap_or(code)
}

/// The handle placement is the editor crate's (shared with the web app): the desktop's
/// `handles.rs` defines no copy of its target, facet pick, mast check, hit test, hit radius,
/// handle length, selection hint or camera field of view, and no file of this folder gives a
/// facet without an index the frame of tooth 0 (`index_on_gear(..).unwrap_or(0.0)`). The
/// folder's tests define no copy of the facet pick either.
///
/// Fails when one of these is defined here again, or a default index comes back
/// (the radius and hint rules).
#[test]
fn the_desktop_defines_none_of_the_editors_handle_functions_and_defaults_no_index() {
    let handles = code_of(include_str!("handles.rs"));
    assert!(
        handles.contains("fn refresh_handles"),
        "the scan ends before the handle code"
    );
    for copy in [
        "fn pick_facet(",
        "fn masts_aligned(",
        "fn hit_kind(",
        "const CAMERA_FOV_DEG",
        "const HANDLE_LENGTH_FRACTION",
        "FacetFrame::from_tier",
        "handle_layout(",
        "fn hit_radius_px",
        "HANDLE_HIT_RADIUS_PX",
        "fn selection_hint_text",
        "fn selection_hint_due",
        "fn driven_hint_due",
        "type SelectionKey",
    ] {
        assert!(
            !handles.contains(copy),
            "handles.rs defines or rebuilds `{copy}`; the editor crate's is the one"
        );
    }
    assert!(
        !include_str!("tests.rs").contains("fn pick_facet("),
        "tests.rs defines a copy of the facet pick; the editor crate's is the one"
    );
    for (file, source) in [
        ("handles.rs", include_str!("handles.rs")),
        ("diagram.rs", include_str!("diagram.rs")),
    ] {
        let code = code_of(source);
        assert!(
            !code.contains("index_on_gear(facet_id as usize).unwrap_or(0.0)")
                && !code.contains("index_on_gear(candidate as usize).unwrap_or(0.0)")
                && !code.contains("with_drawn_normal"),
            "{file} defaults a missing index or swaps the normal alone"
        );
    }
}
