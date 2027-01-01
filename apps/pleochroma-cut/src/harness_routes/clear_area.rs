//! What lies over the Design picture, read off the window, and where a drag on it is free.

use crate::{
    MainWindow,
    harness_effects::{
        clear_area::{Free, clear_drag, overlays},
        screen::Rect,
    },
};
use uiprobe::{AccessibleRole, ElementHandle, view::WindowView};

/// The toolbar and the hint bar are full-size layers: they cover the picture through their
/// controls and texts only.
const LAYERS: [&str; 2] = ["SolidViewportToolbar", "ManipulateHintBar"];
/// Components that lie over the picture and have their own bounds.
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
/// The marks over the stone that take a press.
const MARKS: [&str; 3] = ["HandleMarker", "AxisMarker", "PickRing"];
/// Room kept around every overlay, in logical pixels.
const PAD: f32 = 6.0;
/// Room kept around every mark, in logical pixels.
const MARK_PAD: f32 = 12.0;

/// Whether the marks over the stone that take a press (handles, axis handles, Pick rings) count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Markers {
    /// A press must not land on one.
    Count,
    /// They are part of the picture.
    Leave,
}

/// Whether `role` is a control or a text that really covers the picture.
#[must_use]
pub const fn covers_picture(role: AccessibleRole) -> bool {
    matches!(
        role,
        AccessibleRole::Button
            | AccessibleRole::Checkbox
            | AccessibleRole::Combobox
            | AccessibleRole::RadioButton
            | AccessibleRole::Slider
            | AccessibleRole::Spinbox
            | AccessibleRole::TextInput
            | AccessibleRole::Text
    )
}

/// The rectangle of `element`.
fn rect_of(element: &ElementHandle) -> Rect {
    let position = element.absolute_position();
    let size = element.size();
    Rect {
        x: position.x,
        y: position.y,
        w: size.width,
        h: size.height,
    }
}

/// Whether `rect` is big enough to be seen and its middle is inside a window of `window`.
fn usable(rect: &Rect, window: (f32, f32)) -> bool {
    let (cx, cy) = rect.center();
    rect.w >= 2.0 && rect.h >= 2.0 && cx >= 0.0 && cy >= 0.0 && cx <= window.0 && cy <= window.1
}

/// The pointer surface in `view`.
fn picture_in(view: &WindowView) -> Result<Rect, String> {
    view.root
        .query_descendants()
        .match_id("SolidViewportView::drag_area")
        .find_all()
        .iter()
        .map(rect_of)
        .find(|rect| usable(rect, view.size))
        .ok_or_else(|| "the picture's mouse surface is missing".to_owned())
}

/// The pointer surface of the picture.
///
/// # Errors
///
/// It is not on screen.
pub fn picture(ui: &MainWindow) -> Result<Rect, String> {
    picture_in(&WindowView::of("MainWindow", ui))
}

/// Adds every element of the component `name` to `found`, each with the room `pad`.
fn add_all(view: &WindowView, name: &str, pad: f32, found: &mut Vec<(Rect, f32)>) {
    let elements = view.root.query_descendants().match_inherits(name).find_all();
    found.extend(elements.iter().map(|element| (rect_of(element), pad)));
}

/// Everything that lies over the picture, each with the room to keep around it.
///
/// A disabled control covers the picture as well, so the elements are read as they are.
///
/// # Errors
///
/// The picture is not on screen.
pub fn picture_covers(ui: &MainWindow, markers: Markers) -> Result<Vec<Rect>, String> {
    let view = WindowView::of("MainWindow", ui);
    let area = picture_in(&view)?;
    let mut found = Vec::new();
    for name in LAYERS {
        let Some(layer) = view
            .root
            .query_descendants()
            .match_inherits(name)
            .find_first()
        else {
            continue;
        };
        found.extend(
            layer
                .query_descendants()
                .find_all()
                .iter()
                .filter(|element| element.accessible_role().is_some_and(covers_picture))
                .map(|element| (rect_of(element), PAD)),
        );
    }
    for name in OVERLAY_COMPONENTS {
        add_all(&view, name, PAD, &mut found);
    }
    if markers == Markers::Count {
        for name in MARKS {
            add_all(&view, name, MARK_PAD, &mut found);
        }
    }
    found.retain(|(rect, _)| usable(rect, view.size));
    Ok(overlays(area, &found))
}

/// A start for a drag of `by` whose whole path lies on free picture.
///
/// # Errors
///
/// The picture is not on screen, or no place on it is free.
pub fn drag_start(ui: &MainWindow, by: (f32, f32)) -> Result<(f32, f32), String> {
    let area = picture(ui)?;
    let blocked = picture_covers(ui, Markers::Count)?;
    clear_drag(area, &blocked, by, Free::Path).ok_or_else(|| {
        format!(
            "no free path for a drag of {:.0} x {:.0} px on the picture of {:.0} x {:.0} px: {} overlays lie on it",
            by.0,
            by.1,
            area.w,
            area.h,
            blocked.len()
        )
    })
}

/// The visible scroll bars inside `scroll`.
#[must_use]
pub fn scroll_bars(scroll: &ElementHandle) -> Vec<Rect> {
    scroll
        .query_descendants()
        .match_inherits("ScrollBar")
        .find_all()
        .iter()
        .map(rect_of)
        .collect()
}
