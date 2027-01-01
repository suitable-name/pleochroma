use crate::compare_view::overlay::{
    ADDED_TINT, AFTER_OUTLINE, BEFORE_OUTLINE, FACET_EDGE, REMOVED_TINT, difference_overlay,
    pair_overlay,
};

/// A `size` pick buffer with `id` inside the inclusive pixel box `x0..=x1, y0..=y1`.
fn filled_box(
    size: (u32, u32),
    (x0, x1): (usize, usize),
    (y0, y1): (usize, usize),
    id: u32,
) -> Vec<u32> {
    let width = size.0 as usize;
    let mut pick = vec![0u32; width * size.1 as usize];
    for y in y0..=y1 {
        for x in x0..=x1 {
            pick[y * width + x] = id;
        }
    }
    pick
}

/// The RGBA of pixel `(x, y)` in an overlay of width `width`.
fn overlay_px(overlay: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
    let o = (y * width + x) * 4;
    [overlay[o], overlay[o + 1], overlay[o + 2], overlay[o + 3]]
}

const CLEAR: [u8; 4] = [0, 0, 0, 0];
const GRID: (u32, u32) = (12, 12);

#[test]
fn overlay_classifies_removed_added_shared_and_neither() {
    // Before covers x 2..=7, after covers x 5..=10, both y 2..=9.
    let before = filled_box(GRID, (2, 7), (2, 9), 1);
    let after = filled_box(GRID, (5, 10), (2, 9), 1);
    let overlay = difference_overlay(&before, &after, None, GRID);
    let px = |x, y| overlay_px(&overlay, 12, x, y);
    assert_eq!(px(3, 5), REMOVED_TINT, "before only -> removed");
    assert_eq!(px(9, 5), ADDED_TINT, "after only -> added");
    assert_eq!(px(6, 5), CLEAR, "covered by both -> transparent");
    assert_eq!(px(0, 0), CLEAR, "covered by neither -> transparent");
    assert_eq!(px(11, 11), CLEAR, "covered by neither -> transparent");
}

#[test]
fn overlay_draws_the_after_outline_two_pixels_wide_and_the_before_outline_one() {
    let before = filled_box(GRID, (2, 7), (2, 9), 1);
    let after = filled_box(GRID, (5, 10), (2, 9), 1);
    let overlay = difference_overlay(&before, &after, None, GRID);
    let px = |x, y| overlay_px(&overlay, 12, x, y);
    // After's top boundary: the covered row and the uncovered row above it.
    assert_eq!(px(8, 2), AFTER_OUTLINE);
    assert_eq!(px(8, 1), AFTER_OUTLINE);
    assert_eq!(px(8, 3), ADDED_TINT, "a third row in is back to the tint");
    assert_eq!(px(8, 0), CLEAR, "a second row out is clear");
    // After's left boundary runs through before's area.
    assert_eq!(px(5, 5), AFTER_OUTLINE);
    assert_eq!(px(4, 5), AFTER_OUTLINE);
    // Before's outline is one pixel wide, on its inside.
    assert_eq!(px(2, 5), BEFORE_OUTLINE);
    assert_eq!(px(3, 5), REMOVED_TINT, "one pixel in, the tint again");
    assert_eq!(px(1, 5), CLEAR, "no outline outside before's silhouette");
    // Before's right boundary lies inside after's area: still drawn there.
    assert_eq!(px(7, 5), BEFORE_OUTLINE);
    // Where both silhouettes run through the same pixel, after's line wins.
    assert_eq!(px(6, 9), AFTER_OUTLINE);
}

#[test]
fn overlay_draws_facet_edges_only_inside_the_shared_area() {
    let mut after = filled_box(GRID, (2, 9), (2, 9), 1);
    for y in 2..=9 {
        for x in 6..=9 {
            after[y * 12 + x] = 2;
        }
    }
    let before = filled_box(GRID, (2, 9), (2, 9), 1);
    let derived = difference_overlay(&before, &after, None, GRID);
    assert_eq!(overlay_px(&derived, 12, 5, 5), FACET_EDGE, "facet 1 | 2");
    assert_eq!(overlay_px(&derived, 12, 4, 5), CLEAR, "not on the seam");
    assert_eq!(
        overlay_px(&derived, 12, 6, 5),
        CLEAR,
        "the seam is one pixel"
    );
    // An explicit edge mask replaces the derived edges.
    let mut mask = vec![0u8; 144];
    mask[5 * 12 + 3] = 255;
    let explicit = difference_overlay(&before, &after, Some(&mask), GRID);
    assert_eq!(overlay_px(&explicit, 12, 3, 5), FACET_EDGE);
    assert_eq!(overlay_px(&explicit, 12, 5, 5), CLEAR);
    // Outside after's coverage a mask bit draws nothing.
    mask[0] = 255;
    let outside = difference_overlay(&before, &after, Some(&mask), GRID);
    assert_eq!(overlay_px(&outside, 12, 0, 0), CLEAR);
}

#[test]
fn overlay_has_the_frame_size_and_only_the_defined_alphas() {
    let before = filled_box(GRID, (1, 6), (3, 8), 1);
    let after = filled_box(GRID, (4, 10), (1, 9), 3);
    for edges in [None, Some(vec![255u8; 144])] {
        let overlay = difference_overlay(&before, &after, edges.as_deref(), GRID);
        assert_eq!(overlay.len(), 12 * 12 * 4);
        for pixel in overlay.as_chunks::<4>().0.iter().map(<[u8; 4]>::as_slice) {
            match pixel[3] {
                0 => assert_eq!(pixel, CLEAR, "a transparent pixel carries no color"),
                a => assert!(
                    [
                        REMOVED_TINT,
                        ADDED_TINT,
                        AFTER_OUTLINE,
                        BEFORE_OUTLINE,
                        FACET_EDGE
                    ]
                    .iter()
                    .any(|c| c[3] == a && c[..3] == pixel[..3]),
                    "unexpected pixel {pixel:?}"
                ),
            }
        }
    }
}

#[test]
fn identical_masks_leave_no_tint_and_empty_masks_stay_transparent() {
    let mask = filled_box(GRID, (2, 9), (2, 9), 1);
    let overlay = difference_overlay(&mask, &mask, None, GRID);
    assert!(
        overlay
            .as_chunks::<4>()
            .0
            .iter()
            .map(<[u8; 4]>::as_slice)
            .all(|p| p != REMOVED_TINT && p != ADDED_TINT),
        "no removed or added pixel when nothing changed"
    );
    let empty = vec![0u32; 144];
    let overlay = difference_overlay(&empty, &empty, None, GRID);
    assert_eq!(overlay, vec![0u8; 144 * 4]);
}

#[test]
fn a_mismatched_buffer_gives_a_transparent_layer_not_a_panic() {
    let overlay = difference_overlay(&[1, 1], &[1; 144], None, GRID);
    assert_eq!(overlay, vec![0u8; 144 * 4]);
    let overlay = difference_overlay(&[1; 144], &[1; 144], Some(&[1, 2]), GRID);
    assert_eq!(overlay, vec![0u8; 144 * 4]);
    assert_eq!(difference_overlay(&[], &[], None, (0, 0)), Vec::<u8>::new());
}

#[test]
fn a_pair_with_one_side_missing_is_transparent_and_a_full_pair_is_not() {
    let pick = filled_box(GRID, (2, 9), (2, 9), 1);
    for (before, after) in [(None, Some(&pick)), (Some(&pick), None), (None, None)] {
        let layer = pair_overlay(before.map(Vec::as_slice), after.map(Vec::as_slice), GRID);
        assert_eq!(layer, vec![0u8; 144 * 4]);
    }
    let layer = pair_overlay(Some(&pick), Some(&pick), GRID);
    assert_eq!(overlay_px(&layer, 12, 2, 5), AFTER_OUTLINE);
}

#[test]
fn a_stone_clipped_by_the_frame_still_gets_a_closed_outline() {
    let full = filled_box(GRID, (0, 11), (0, 11), 1);
    let overlay = difference_overlay(&full, &full, None, GRID);
    assert_eq!(overlay_px(&overlay, 12, 0, 6), AFTER_OUTLINE);
    assert_eq!(overlay_px(&overlay, 12, 6, 11), AFTER_OUTLINE);
}
