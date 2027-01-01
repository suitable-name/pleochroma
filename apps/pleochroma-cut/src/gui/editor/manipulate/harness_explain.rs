//! Harness-only: why the drag handles are hidden right now, as `handles::place` answers it,
//! with the numbers around it, for the tutorial videos' failure messages; the stone's bounds;
//! and the landing of a solid frame of a chosen generation.

use super::{CTX, Shared, handles};
use crate::{
    EditorModel, MainWindow,
    gui::editor::callbacks::{pick_margin, pick_pixels_to_logical, pick_scale, selected_facet_id},
};
use slint::ComponentHandle as _;
use std::sync::PoisonError;

/// Why the placement hides the handles, with the numbers around it, or "placeable" when it
/// does not (the handles then show on the next frame that lands).
pub fn handles_hidden_reason(ui: &MainWindow) -> String {
    let Some(ctx) = CTX.with(Clone::clone) else {
        return "the manipulate callbacks are not set up".into();
    };
    match handles::place(ui, &ctx) {
        Ok(_) => "placeable".into(),
        Err(why) => format!("{why}; {}", facts(ui, &ctx)),
    }
}

/// The numbers that help to read why the handles are hidden.
fn facts(ui: &MainWindow, ctx: &Shared) -> String {
    let tiers = ctx.state.try_borrow().ok().map(|st| st.design.tiers.len());
    let masts = handles::solved_summary(ctx);
    let centroids = ctx
        .geometry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|frame| frame.facet_centroids.len());
    let selected = ui.global::<EditorModel>().get_selected_tier_index();
    let facet = selected_facet_id();
    let held_over = handles::drawn_frame().map(|drawn| drawn.held_over);
    format!(
        "tiers {tiers:?}, cached solved masts (generation, count) {masts:?}, frame centroids \
         {centroids:?}, selected tier {selected}, remembered facet {facet:?}, held over \
         {held_over:?}"
    )
}

/// What the Meet Point rings are worked out from right now (`meet_pick::explain`).
pub fn meet_pick_report(ui: &MainWindow) -> String {
    CTX.with(Clone::clone).map_or_else(
        || "the manipulate callbacks are not set up".into(),
        |ctx| super::meet_pick::explain(ui, &ctx),
    )
}

/// How many flat tiers the cut stone of the frame on screen holds; `None` for a frame of the
/// finished stone, or before any frame.
pub fn shown_cut_tiers() -> Option<usize> {
    let ctx = CTX.with(Clone::clone)?;
    let held = ctx.geometry.lock().unwrap_or_else(PoisonError::into_inner);
    let tiers = held.as_ref().and_then(|frame| frame.visible_tiers.as_ref());
    let count = tiers.map(|tiers| tiers.iter().filter(|&&shown| shown).count());
    drop(held);
    count
}

/// Runs what a landed solid frame stamped `generation` runs for the manipulation tools
/// ([`super::on_frame_landed`]), with the frame on screen: an older generation is a stale
/// frame arriving late.
pub fn land_solid_frame(ui: &MainWindow, generation: u64) {
    super::on_frame_landed(ui, generation, false);
}

/// The stone's projected screen bounds in the viewport's logical coordinates, as
/// `(min_x, min_y, max_x, max_y)` over the corner points of the frame on screen; `None`
/// before a frame is drawn. For the tutorial routes: a Slice line across the stone must
/// cross this rectangle.
#[must_use]
pub fn solid_stone_bounds(ui: &MainWindow) -> Option<(f32, f32, f32, f32)> {
    let ctx = CTX.with(Clone::clone)?;
    let geometry = ctx
        .geometry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()?;
    let camera = pleochroma_editor::manipulate::target::camera_for_pose(geometry.camera)?;
    let size = pleochroma_editor::manipulate::ScreenSize::new(
        geometry.size.0 as f32,
        geometry.size.1 as f32,
    );
    let (scale, margin) = (pick_scale(ui), pick_margin(ui));
    let mut bounds: Option<(f32, f32, f32, f32)> = None;
    for &point in geometry.corner_points.iter() {
        let Some(pixel) = pleochroma_editor::manipulate::project(&camera, point, size) else {
            continue;
        };
        let (x, y) = pick_pixels_to_logical((pixel.x, pixel.y), scale, margin);
        if !(x.is_finite() && y.is_finite()) {
            continue;
        }
        bounds = Some(match bounds {
            None => (x, y, x, y),
            Some((min_x, min_y, max_x, max_y)) => {
                (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
            }
        });
    }
    bounds
}
