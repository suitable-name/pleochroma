//! Where the toolbar rows over the picture end. Free points of the picture come from
//! `harness_routes::clear_area`.
use crate::{support::WindowView, targets::Spot};
use pleochroma_cut::harness_routes::clear_area::covers_picture;

/// The bottom edge of the toolbar's top rows (the mode pills, the tools, the SHOW row), taken
/// from the controls in them and never from the toolbar element itself, which spans the whole
/// viewport. `None` when no control sits in the top quarter of the viewport.
pub(super) fn toolbar_bottom(view: &WindowView, viewport: &Spot) -> Option<f32> {
    let toolbar = view
        .root
        .query_descendants()
        .match_inherits("SolidViewportToolbar")
        .find_first()?;
    let top_zone = viewport.h.mul_add(0.25, viewport.y);
    toolbar
        .query_descendants()
        .find_all()
        .iter()
        .filter(|element| element.accessible_role().is_some_and(covers_picture))
        .map(Spot::of)
        .filter(|spot| {
            spot.usable(view.size) && spot.h < viewport.h * 0.5 && spot.y + spot.h / 2.0 < top_zone
        })
        .map(|spot| spot.y + spot.h)
        .reduce(f32::max)
}
