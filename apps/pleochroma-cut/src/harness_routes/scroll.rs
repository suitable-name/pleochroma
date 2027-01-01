//! Reaching a control that is scrolled out of view, with the wheel, as a person does.
//!
//! Every route that has to scroll goes through [`reveal`] and names the [`Area`]:
//!
//! | Place of the control | Area |
//! |---|---|
//! | the inspector's form, also inside one of its lists | [`Area::Inspector`] |
//! | the inspector's tab pills | [`Area::InspectorHead`] |
//! | a component such as the library list | [`Area::Component`] |
//! | the editor tier table's visible rows | [`Area::TierRows`] |
//! | the body of a dialog | [`Area::Dialog`] |
//! | one named scroll area of a window with several | [`Area::Element`] |
//! | the side panel's look tabs or the rig gallery | [`Area::FirstIn`] |
//! | the section under the Render Jobs list | [`Area::LastIn`] |
//!
//! Open drop-downs are scoped to their mounted popup by [`super::lists`].
//!
//! When a control counts as in view and which way the wheel turns is decided in
//! `harness_effects::scroll_search`.

use super::{
    control::Control,
    operator::{Found, Operator, Rect},
};
use crate::{
    EditorModel, GuideModel, LibraryModel, MainWindow, ParametersModel, ViewportModel,
    harness_effects::{
        clear_area::{BarRoom, clear_of_bars},
        scroll_search::{Search, in_view},
    },
    harness_support::SecondaryWindow,
};
use pleochroma_editor::guide::InspectorTab;
use slint::ComponentHandle;

/// The editor dock's scroll area.
const DOCK: &str = "EditorView::dock_scroll";
/// The logical thickness of each Fluent dock scrollbar.
pub(super) const DOCK_SCROLLBAR: f32 = 14.0;

pub(super) fn turn_dock_to_trailing_top(op: &mut dyn Operator, dock: Rect) -> Result<(), String> {
    // Separate the axes. A vertical delta over the bar can consume the whole turn.
    let (x, y) = dock.center();
    op.wheel_at(None, (x, dock.y + dock.h - DOCK_SCROLLBAR / 2.0), -dock.w, 0.0)?;
    op.wheel_at(None, (x, y), 0.0, dock.h)
}
/// The scroll area of the inspector's form, inside the dock's.
const FORM: &str = "EditorInspector::inspector_scroll";

/// The visible part of the window a control has to lie in.
#[derive(Clone, Copy, Debug)]
pub enum Area<'a> {
    /// The inspector's form; with a component, also inside that component's list.
    Inspector(Option<&'a str>),
    /// The whole inspector: its tab pills stand above the form.
    InspectorHead,
    /// A component, cut by the editor dock where they meet.
    Component(&'a str),
    /// The tier table's list below its toolbar, clipped by the dock and clear of scroll bars.
    TierRows,
    /// The scrolling body of a dialog component.
    Dialog(&'a str),
    /// The scroll area whose element id ends in this, for a window with several of them.
    Element(&'a str),
    /// The first scroll view inside this component.
    FirstIn(&'a str),
    /// The last one: a section under a list, which scrolls on its own.
    LastIn(&'a str),
}

/// The area a control has to lie in, and where the wheel turns for it.
struct View {
    clip: Rect,
    at: (f32, f32),
}

impl View {
    /// The wheel turns at the area's left edge, clear of its scroll bar.
    const fn left(clip: Rect) -> Self {
        let at = (clip.x + 4.0, clip.center().1);
        Self { clip, at }
    }

    /// The wheel turns over the scroll bar: a slider or a list under the pointer would take
    /// the turns for itself.
    const fn bar(clip: Rect) -> Self {
        let at = (clip.x + clip.w - 5.0, clip.center().1);
        Self { clip, at }
    }
}

pub(super) fn intersect(one: Rect, other: Rect) -> Option<Rect> {
    let x = one.x.max(other.x);
    let y = one.y.max(other.y);
    let w = (one.x + one.w).min(other.x + other.w) - x;
    let h = (one.y + one.h).min(other.y + other.h) - y;
    (w > 0.0 && h > 0.0).then_some(Rect { x, y, w, h })
}

/// The inspector as far as the editor dock shows it: its form, which the wheel moves only over
/// the form itself, or all of it (`head`, and on the History tab).
fn inspector(op: &mut dyn Operator, head: bool) -> Result<Rect, String> {
    let dock = op.rect(Control::element(DOCK));
    // The History tab's lists scroll themselves: the form's scroll area is hidden there.
    let tab = op.ui().global::<EditorModel>().get_inspector_tab();
    let whole = head || tab == InspectorTab::History.index();
    let form = if whole {
        None
    } else {
        op.rect(Control::element(FORM))
    };
    let inspector = form.or_else(|| op.rect(Control::component("EditorInspector")));
    match (inspector, dock) {
        (Some(inspector), Some(dock)) => Ok(intersect(inspector, dock).unwrap_or(dock)),
        (Some(area), None) | (None, Some(area)) => Ok(area),
        (None, None) => Err(format!(
            "neither the inspector nor the editor dock is on screen: {}",
            layout(&op.ui())
        )),
    }
}

/// What decides which parts of the Design place are mounted and where the guide's card lies,
/// for the error of a part that is not on screen.
pub(super) fn layout(ui: &MainWindow) -> String {
    let window = ui.window();
    let size = window.size().to_logical(window.scale_factor());
    let panel = ui.global::<ParametersModel>();
    let guide = ui.global::<GuideModel>();
    format!(
        "window {}x{}, page {}, side panel open {} on tab {}, view owner {}, library folded {}, \
         guide card folded {} placed {} at {}/{}, stage hint {:?}",
        size.width,
        size.height,
        ui.get_active_tab(),
        panel.get_open(),
        panel.get_panel_tab(),
        ui.global::<ViewportModel>().get_view_owner(),
        ui.global::<LibraryModel>().get_panel_collapsed(),
        guide.get_collapsed(),
        guide.get_float_placed(),
        guide.get_float_x(),
        guide.get_float_y(),
        guide.get_stage_hint()
    )
}

/// Whether `inner` lies within `outer`, with a pixel of slack.
const fn within(inner: Rect, outer: Rect) -> bool {
    inner.x >= outer.x - 1.0
        && inner.y >= outer.y - 1.0
        && inner.x + inner.w <= outer.x + outer.w + 1.0
        && inner.y + inner.h <= outer.y + outer.h + 1.0
}

/// The visible scroll areas inside the component `container`, in drawing order.
fn scroll_areas(
    op: &mut dyn Operator,
    container: &str,
    window: Option<SecondaryWindow>,
) -> Result<Vec<Rect>, String> {
    let bounds = op
        .rect(Control::component(container).in_window_of(window))
        .ok_or_else(|| format!("the {container} is not on screen"))?;
    Ok(op
        .find(Control::component("ScrollView").in_window_of(window))
        .into_iter()
        .map(|found| found.rect)
        .filter(|area| within(*area, bounds))
        .collect())
}

/// The first scroll area of `container`, or with `last` the last one.
fn scroll_area_of(
    op: &mut dyn Operator,
    container: &str,
    window: Option<SecondaryWindow>,
    last: bool,
) -> Result<Rect, String> {
    let areas = scroll_areas(op, container, window)?;
    let area = if last { areas.last() } else { areas.first() };
    area.copied()
        .ok_or_else(|| format!("the {container} has no scroll area on screen"))
}

fn tier_rows_view(rows: Rect, dock: Rect, bars: &[Rect]) -> Option<View> {
    let clip = intersect(rows, dock)?;
    clear_of_bars(clip, bars, BarRoom::NONE).map(View::left)
}

fn tier_rows(op: &mut dyn Operator, window: Option<SecondaryWindow>) -> Result<View, String> {
    let rows = scroll_area_of(op, "EditorTierTable", window, false)?;
    let dock = op
        .rect(Control::element(DOCK).in_window_of(window))
        .ok_or("the editor dock is not on screen")?;
    let bars: Vec<_> = op
        .find(Control::component("ScrollBar").in_window_of(window))
        .into_iter()
        .map(|found| found.rect)
        .collect();
    tier_rows_view(rows, dock, &bars).ok_or_else(|| {
        format!("the tier list has no safe viewport inside its editor dock: {rows:?}, {dock:?}")
    })
}

/// The area a control must be in. `window` is the control's window, which every area but the
/// inspector's and a dialog's is in too.
fn view(
    op: &mut dyn Operator,
    area: Area<'_>,
    window: Option<SecondaryWindow>,
) -> Result<View, String> {
    let view = match area {
        Area::Inspector(list) => {
            let whole = inspector(op, false)?;
            let list = list
                .and_then(|component| op.rect(Control::component(component)))
                .and_then(|rect| intersect(rect, whole));
            View::left(list.unwrap_or(whole))
        }
        Area::InspectorHead => View::left(inspector(op, true)?),
        Area::Component(component) => {
            let rect = op
                .rect(Control::component(component).in_window_of(window))
                .ok_or_else(|| format!("{component} is not on screen"))?;
            let rect = op
                .rect(Control::element(DOCK).in_window_of(window))
                .and_then(|dock| intersect(rect, dock))
                .unwrap_or(rect);
            View::left(rect)
        }
        Area::TierRows => tier_rows(op, window)?,
        Area::Element(id) => {
            let rect = op
                .rect(Control::element(id).in_window_of(window))
                .ok_or_else(|| format!("the scroll area {id} is not on screen"))?;
            View::left(rect)
        }
        Area::Dialog(component) => {
            let dialog = op
                .rect(Control::component(component))
                .ok_or_else(|| format!("{component} is not on screen"))?;
            let body = op
                .find(Control::component("ScrollView"))
                .into_iter()
                .filter(|found| dialog.contains(found.rect.center()))
                .max_by(|a, b| (a.rect.w * a.rect.h).total_cmp(&(b.rect.w * b.rect.h)))
                .and_then(|found| intersect(found.rect, dialog))
                .unwrap_or(dialog);
            View::left(body)
        }
        Area::FirstIn(container) => View::bar(scroll_area_of(op, container, window, false)?),
        Area::LastIn(container) => View::bar(scroll_area_of(op, container, window, true)?),
    };
    Ok(view)
}

/// Turns the wheel until the first match of `control` that is `wanted` lies in `area`, and
/// returns it.
///
/// # Errors
///
/// The area is not on screen, or the control did not come into it.
pub(super) fn reveal_match(
    op: &mut dyn Operator,
    control: Control<'_>,
    area: Area<'_>,
    wanted: &dyn Fn(&Found) -> bool,
) -> Result<Found, String> {
    let mut search = Search::default();
    loop {
        let view = view(op, area, control.window())?;
        let found = match op.find(control).into_iter().find(wanted) {
            Some(found) if in_view(view.clip, found.rect) => return Ok(found),
            other => other,
        };
        let Some(delta) = search.turn(view.clip, found.map(|found| found.rect)) else {
            return Err(format!(
                "{:?} did not come into view in {area:?}",
                control.label()
            ));
        };
        op.wheel_at(control.window(), view.at, 0.0, delta)?;
    }
}

/// Turns the wheel until `control` lies in `area`, and returns where it is then.
///
/// Only the first match is looked at, and a press takes the first match too: a label that two
/// components show needs `Control::inside_component`.
///
/// # Errors
///
/// The area is not on screen, or the control did not come into it.
pub fn reveal(
    op: &mut dyn Operator,
    control: Control<'_>,
    area: Area<'_>,
) -> Result<Found, String> {
    reveal_match(op, control, area, &|_| true)
}

/// [`reveal`], then one press.
///
/// # Errors
///
/// The control cannot be revealed or pressed.
pub fn press(op: &mut dyn Operator, control: Control<'_>, area: Area<'_>) -> Result<(), String> {
    reveal(op, control, area)?;
    op.press(control)
}

/// [`reveal`], then type `text` into the field.
///
/// # Errors
///
/// The field cannot be revealed or typed into.
pub fn type_into(
    op: &mut dyn Operator,
    control: Control<'_>,
    area: Area<'_>,
    text: &str,
) -> Result<(), String> {
    reveal(op, control, area)?;
    op.type_into(control, text)
}

#[cfg(test)]
mod tests {
    use super::{Rect, View, tier_rows_view};

    #[test]
    fn tier_row_wheel_uses_the_list_inside_the_dock() {
        let table = Rect {
            x: 1280.0,
            y: 292.0,
            w: 616.0,
            h: 332.0,
        };
        let rows = Rect {
            x: 1288.0,
            y: 418.0,
            w: 600.0,
            h: 198.0,
        };
        let dock = Rect {
            x: 1268.0,
            y: 406.0,
            w: 640.0,
            h: 170.0,
        };
        let bar = Rect {
            x: 1874.0,
            y: rows.y,
            w: 14.0,
            h: rows.h,
        };
        let safe = tier_rows_view(rows, dock, &[bar]).expect("tier list viewport");
        assert!(!rows.contains(View::left(table).at));
        assert!(rows.contains(safe.at) && dock.contains(safe.at));
        assert!(!safe.clip.contains(bar.center()));
        assert!(!safe.clip.contains((safe.at.0, dock.y + dock.h)));
        assert!(tier_rows_view(rows, Rect { y: 800.0, ..dock }, &[]).is_none());
    }
}
