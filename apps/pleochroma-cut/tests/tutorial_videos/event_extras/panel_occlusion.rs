//! Moves the visible floating guide when it covers an extra-route pointer target.

use super::{Film, targets::Spot};
use pleochroma_cut::GuideModel;
use slint::ComponentHandle;
use std::time::Duration;

/// The floating (draggable) mount of the guide panel, if the guide is floating.
fn floating_guide_panel(
    view: &crate::support::WindowView,
) -> Option<crate::support::ElementHandle> {
    view.root
        .query_descendants()
        .match_inherits("GuideOverlayLayer")
        .find_first()
        .and_then(|layer| {
            layer
                .query_descendants()
                .match_inherits("GuidePanel")
                .find_first()
        })
}

/// The first fully visible place for a panel of the size of `panel_spot` that clears `target`
/// and the `parameters` panel, bottom rows first: a top-row spot parks the guide over the menu
/// bar, title and header.
fn clear_destination(
    window: (f32, f32),
    panel_spot: &Spot,
    target: &Spot,
    parameters: Option<&Spot>,
) -> Result<Spot, String> {
    let margin = 12.0;
    let right = window.0 - panel_spot.w - margin;
    let bottom = window.1 - panel_spot.h - margin;
    let xs = [margin, (window.0 - panel_spot.w) / 2.0, right];
    let ys = [bottom, (window.1 - panel_spot.h) / 2.0, margin];
    ys.into_iter()
        .flat_map(|y| xs.into_iter().map(move |x| (x, y)))
        .map(|(x, y)| Spot {
            x,
            y,
            w: panel_spot.w,
            h: panel_spot.h,
            handle: None,
        })
        .find(|candidate| {
            candidate.x >= margin
                && candidate.y >= margin
                && candidate.x + candidate.w <= window.0 - margin
                && candidate.y + candidate.h <= window.1 - margin
                && !intersects(candidate, target)
                && !parameters.is_some_and(|bounds| intersects(candidate, bounds))
        })
        .ok_or_else(|| {
            format!(
                "no fully visible GuidePanel position clears the target and ParametersPanel (window={window:?}, panel={}x{})",
                panel_spot.w, panel_spot.h
            )
        })
}

/// Moves the floating guide panel off `target` by dragging its header, when it covers it.
pub(super) fn ensure_guide_clear_of(film: &mut Film<'_>, target: &Spot) -> Result<(), String> {
    let guide = film.ui.global::<GuideModel>();
    if !guide.get_open() {
        return Ok(());
    }
    let guide_id = guide.get_guide_id().to_string();
    let step_index = guide.get_step_index();
    let view = film.view();
    let floating = floating_guide_panel(&view);
    let panel = view
        .root
        .query_descendants()
        .match_inherits("GuidePanel")
        .find_first()
        .ok_or("open guide has no visible GuidePanel")?;
    let panel_spot = Spot::of(&panel);
    if !intersects(&panel_spot, target) {
        return Ok(());
    }
    let floating = floating.ok_or_else(|| {
        format!(
            "GuidePanel blocks the target but is docked and cannot be moved (guide={guide_id:?}, step={step_index})"
        )
    })?;
    // This id is the GuidePanel header's TouchArea; finding it under GuideOverlayLayer proves
    // this is the draggable floating mount rather than the docked editor column.
    let handle = floating
        .query_descendants()
        .match_id("header_drag")
        .find_first()
        .or_else(|| {
            floating
                .query_descendants()
                .match_id("GuidePanel::header_drag")
                .find_first()
        })
        .ok_or("floating GuidePanel has no header_drag handle")?;
    let header = Spot::of(&handle);
    if !header.usable(view.size) || header.w < 8.0 || header.h < 8.0 {
        return Err(format!(
            "floating GuidePanel drag handle is unusable: {}x{} at ({}, {})",
            header.w, header.h, header.x, header.y
        ));
    }
    let parameters = view
        .root
        .query_descendants()
        .match_inherits("ParametersPanel")
        .find_first()
        .map(|element| Spot::of(&element));
    let destination = clear_destination(view.size, &panel_spot, target, parameters.as_ref())?;
    let start = header.center();
    let end = (
        start.0 + destination.x - panel_spot.x,
        start.1 + destination.y - panel_spot.y,
    );
    film.gesture(start, end, None)?;
    film.hold(Duration::from_millis(180))?;

    let guide = film.ui.global::<GuideModel>();
    if !guide.get_open()
        || guide.get_guide_id().as_str() != guide_id
        || guide.get_step_index() != step_index
    {
        return Err(format!(
            "GuidePanel relocation changed the active step: guide={:?}, step={}, open={}",
            guide.get_guide_id(),
            guide.get_step_index(),
            guide.get_open()
        ));
    }
    let moved = floating_guide_panel(&film.view())
        .map(|element| Spot::of(&element))
        .ok_or("floating GuidePanel disappeared after relocation")?;
    if intersects(&moved, target) || moved.x == panel_spot.x && moved.y == panel_spot.y {
        return Err(format!(
            "GuidePanel did not relocate clear of target: before=({}, {}), after=({}, {}), target=({}, {}, {}, {})",
            panel_spot.x, panel_spot.y, moved.x, moved.y, target.x, target.y, target.w, target.h
        ));
    }
    Ok(())
}

fn intersects(a: &Spot, b: &Spot) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}
