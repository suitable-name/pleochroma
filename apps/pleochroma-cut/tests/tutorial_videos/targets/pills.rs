//! The tab, panel and view-mode pills of the main window.

use super::{Query, Spot, role_label, run};
use crate::support::WindowView;
use uiprobe::AccessibleRole;

/// The Design place's pill in the tab bar.
#[must_use]
pub fn design_pill(view: &WindowView) -> Option<Spot> {
    run(view, &Query::Tab("Design")).or_else(|| run(view, &Query::Label("Design")))
}

/// The button that collapses the library panel.
#[must_use]
pub fn hide_library_button(view: &WindowView) -> Option<Spot> {
    run(view, &Query::Label("Hide the Library List"))
}

/// The rail button that expands the library panel.
#[must_use]
pub fn show_library_button(view: &WindowView) -> Option<Spot> {
    run(view, &Query::Label("Show the Library List"))
}

/// The inspector tab pill for tab index `tab`: 0 Tier, 1 Preform, 2 Optimize, 4 History.
///
/// Index 3 is not used: the cutting order is in the Cutting Instructions place.
#[must_use]
pub fn inspector_tab_pill(view: &WindowView, tab: i32) -> Option<Spot> {
    let name = match tab {
        0 => "Tier",
        1 => "Preform",
        2 => "Optimize",
        4 => "History",
        _ => return None,
    };
    run(view, &Query::Tab(name)).or_else(|| run(view, &Query::Label(name)))
}

/// The side panel's tab control (`"tiers"`, `"stone"`, `"lighting"`, `"render_output"`).
///
/// A folded panel shows the rail, whose buttons carry the "Show the ..." hint as their label; an
/// open one shows the tab cells of its segment bar (radio buttons inside `DesignPanel`). The role
/// and scope keep a cell apart from controls elsewhere that are labelled alike.
#[must_use]
pub fn dock_tab_button(view: &WindowView, tab: &str) -> Option<Spot> {
    let (rail, pill) = match tab {
        "tiers" => ("Show the tiers", "Tiers"),
        "stone" => ("Show the stone properties", "Stone"),
        "lighting" => ("Show the lighting and environment", "Lighting"),
        "render_output" => ("Show the render and output settings", "Render"),
        _ => return None,
    };
    role_label(view, rail, AccessibleRole::Button, None)
        .or_else(|| role_label(view, pill, AccessibleRole::RadioButton, Some("DesignPanel")))
}

/// A viewport mode toggle; combined views require two toggles in `film_view_mode`.
#[must_use]
pub fn solid_view_mode_pill(view: &WindowView, mode: i32) -> Option<Spot> {
    let name = match mode {
        0 => "Solid",
        1 => "Path-Traced",
        3 => "Diagram",
        4 => "Ray-Traced",
        _ => return None,
    };
    run(view, &Query::Label(name))
}
