//! What sits over the Design picture in the one-view layout, and where the picture is clear.
//!
//! The figures card, the toolbar rows, the hint bar, the chips, the banners, the Cut To strip and
//! the guide panel all lie over the picture. A route that presses, drags or hovers on the stone
//! picks its points with these helpers instead of fixed fractions of the viewport.
use crate::{
    support::WindowView,
    targets::{self, Spot},
};

/// Components that lie over the picture and have their own bounds (not full-size layers: the
/// toolbar and the hint bar are covered through their controls by `targets::viewport_obstructions`).
const OVERLAY_COMPONENTS: [&str; 17] = [
    "LiveFigures",
    "EditFigures",
    "StatusPill",
    "TraceNoteChip",
    "PreviewBadge",
    "ProblemBanner",
    "EditProblemBanner",
    "DesignBanners",
    "VanishNotice",
    "ViewportChips",
    "GesturesButton",
    "GemViewportToolbarActions",
    "CutSlider",
    "OpticalStrip",
    "OpticalPanel",
    "LiveCutBadge",
    "GuidePanel",
];

/// Room kept around every overlay found by name, in logical pixels.
const PAD: f32 = 6.0;

/// Whether `role` is a control or a text that really covers the picture.
const fn covers_picture(role: uiprobe::AccessibleRole) -> bool {
    use uiprobe::AccessibleRole as Role;
    matches!(
        role,
        Role::Button
            | Role::Checkbox
            | Role::Combobox
            | Role::RadioButton
            | Role::Slider
            | Role::Spinbox
            | Role::TextInput
            | Role::Text
    )
}

/// Every rectangle over `viewport` that a press or a hover on the picture must stay clear of,
/// each padded by 6 px. An element as big as half the viewport or more is a full-size layer, not
/// an overlay: it says nothing about what is covered and is left out.
pub(super) fn overlay_spots(view: &WindowView, viewport: &Spot) -> Vec<Spot> {
    let mut spots = targets::viewport_obstructions(view);
    for name in OVERLAY_COMPONENTS {
        for element in view
            .root
            .query_descendants()
            .match_inherits(name)
            .find_all()
        {
            let spot = Spot::of(&element);
            if spot.usable(view.size) {
                spots.push(Spot {
                    x: spot.x - PAD,
                    y: spot.y - PAD,
                    w: PAD.mul_add(2.0, spot.w),
                    h: PAD.mul_add(2.0, spot.h),
                    handle: None,
                });
            }
        }
    }
    spots.retain(|spot| spot.w * spot.h < viewport.w * viewport.h * 0.5);
    spots
}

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

/// The longest stretch of `wanted` (left and right edge) that none of `blockers` covers at the
/// height `y`.
fn clear_stretch(blockers: &[Spot], y: f32, wanted: (f32, f32)) -> (f32, f32) {
    let mut spans: Vec<(f32, f32)> = blockers
        .iter()
        .filter(|spot| y >= spot.y && y <= spot.y + spot.h)
        .map(|spot| (spot.x, spot.x + spot.w))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best = (wanted.0, wanted.0);
    let mut from = wanted.0;
    for (left, right) in spans {
        if left > from && (left.min(wanted.1) - from) > best.1 - best.0 {
            best = (from, left.min(wanted.1));
        }
        from = from.max(right);
    }
    if wanted.1 > from && wanted.1 - from > best.1 - best.0 {
        best = (from, wanted.1);
    }
    best
}

/// A horizontal line across the picture that no overlay covers: the first of `rows` (fractions of
/// the viewport's height, in the order of preference) at which all of `wanted` (left and right
/// edge) is clear. When no row is clear along all of it, the longest clear stretch of any row
/// that keeps at least 60 percent of `wanted`. Returns the press point and the release point.
pub(super) fn clear_horizontal_line(
    overlays: &[Spot],
    viewport: &Spot,
    wanted: (f32, f32),
    rows: &[f32],
) -> Option<((f32, f32), (f32, f32))> {
    let full = wanted.1 - wanted.0;
    // The longest partial stretch so far: its length, its left and right edge and its height.
    let mut best: Option<(f32, f32, f32, f32)> = None;
    for fraction in rows {
        let y = viewport.h.mul_add(*fraction, viewport.y);
        let (left, right) = clear_stretch(overlays, y, wanted);
        let length = right - left;
        if length >= full - 1.0 {
            return Some(((wanted.0, y), (wanted.1, y)));
        }
        if length >= full * 0.6 && best.is_none_or(|(kept, ..)| length > kept) {
            best = Some((length, left, right, y));
        }
    }
    best.map(|(_, left, right, y)| ((left + 4.0, y), (right, y)))
}
