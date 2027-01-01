//! Frames of a stone no design was planned for: a library row shown view-only, or a design just
//! opened that has not been edited. They are drawn with the style the memory starts with.

use super::*;
use crate::raster::SolidStyle;
use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

/// The edge of the square picture of the caption test: taller than the 300 px from which the
/// caption moves to the bottom.
const EDGE: u32 = 400;

/// Whether any pixel of the picture's `rows` is drawn (the background is transparent).
fn draws_in(worker: &Worker, rows: Range<usize>) -> bool {
    let row_bytes = EDGE as usize * 4;
    let (pixels, _) =
        worker.rasterizer.color()[rows.start * row_bytes..rows.end * row_bytes].as_chunks::<4>();
    pixels.iter().any(|&[.., alpha]| alpha != 0)
}

/// The CROWN/PAVILION caption of a stone without a plan is at the bottom, like a planned one's:
/// the toolbar covers the top edge of the picture.
///
/// The stone (a box 1.2 high, 5 away) and its marker line stay between the two strips looked at,
/// so ink in a strip is the caption's.
///
/// Fails when the memory starts with the style of a thumbnail, whose caption is at the top left.
#[test]
fn a_stone_without_a_plan_keeps_its_caption_clear_of_the_toolbar() {
    let mut worker = Worker::new();
    worker
        .render(reproject_request(
            &box_planes(0.6),
            FLAT_CAMERA,
            (EDGE, EDGE),
            ViewMode::Solid,
        ))
        .expect("a stone is drawn without a plan");
    assert!(!draws_in(&worker, 0..60), "nothing under the toolbar");
    assert!(draws_in(&worker, 330..400), "the caption is at the bottom");
}

/// The theme of [`a_stone_without_a_plan_follows_the_theme`], its only reader and writer.
static HIGH_CONTRAST: AtomicBool = AtomicBool::new(false);

/// [`HIGH_CONTRAST`] as the memory asks for it.
fn theme() -> bool {
    HIGH_CONTRAST.load(Ordering::Relaxed)
}

/// A stone without a plan is drawn in the palette of the app's theme, and a switch shows in the
/// next frame, both ways.
///
/// Fails when only the planner knows the theme: a library row then keeps the palette of the last
/// plan, or the default one.
#[test]
fn a_stone_without_a_plan_follows_the_theme() {
    let mut worker = Worker::with_memory(WorkerMemory::default().with_theme(theme));
    let mut draw = |high_contrast: bool| {
        HIGH_CONTRAST.store(high_contrast, Ordering::Relaxed);
        worker
            .render(reproject_request(
                &box_planes(0.6),
                FLAT_CAMERA,
                (64, 48),
                ViewMode::Solid,
            ))
            .expect("a stone is drawn without a plan");
        (
            worker.memory.style().edge_color,
            worker.rasterizer.color().to_vec(),
        )
    };
    let normal = draw(false);
    assert_eq!(normal.0, SolidStyle::viewport().edge_color);
    let high = draw(true);
    assert_eq!(high.0, SolidStyle::high_contrast().edge_color);
    assert_ne!(high.1, normal.1, "the picture changes with the theme");
    assert_eq!(draw(false), normal, "the switch back is complete");
}
