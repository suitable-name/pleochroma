//! Test-only spellings of the renderers for the crate's own tests: each is the `try_` entry
//! point with its error turned into a test failure (`expect`). They do not exist outside test
//! builds, so no production caller can draw a blank frame in place of a refused one.

use super::{
    DiagramConfig, DiagramFrame, DiagramStyle, PanelKind, SolidMesh, try_render_diagram,
    try_render_diagram_end_view, try_render_diagram_end_view_prepared, try_render_diagram_prepared,
    try_render_diagram_single_panel, try_render_diagram_single_panel_prepared,
};
use crate::mesh_cache::CachedMesh;

/// [`try_render_diagram`] that fails the test on a refusal.
pub fn render_diagram(
    mesh: &SolidMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
) -> DiagramFrame {
    try_render_diagram(mesh, config, style).expect("a drawable mesh at an allowed size")
}

/// [`try_render_diagram_single_panel`] that fails the test on a refusal.
pub fn render_diagram_single_panel(
    mesh: &SolidMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
    panel: PanelKind,
) -> DiagramFrame {
    try_render_diagram_single_panel(mesh, config, style, panel)
        .expect("a drawable mesh at an allowed size")
}

/// [`try_render_diagram_end_view`] that fails the test on a refusal.
pub fn render_diagram_end_view(
    mesh: &SolidMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
) -> DiagramFrame {
    try_render_diagram_end_view(mesh, config, style).expect("a drawable mesh at an allowed size")
}

/// [`try_render_diagram_prepared`] that fails the test on a refusal.
pub fn render_diagram_prepared(
    cached: &CachedMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
) -> DiagramFrame {
    try_render_diagram_prepared(cached, config, style).expect("an allowed frame size")
}

/// [`try_render_diagram_single_panel_prepared`] that fails the test on a refusal.
pub fn render_diagram_single_panel_prepared(
    cached: &CachedMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
    panel: PanelKind,
) -> DiagramFrame {
    try_render_diagram_single_panel_prepared(cached, config, style, panel)
        .expect("an allowed frame size")
}

/// [`try_render_diagram_end_view_prepared`] that fails the test on a refusal.
pub fn render_diagram_end_view_prepared(
    cached: &CachedMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
) -> DiagramFrame {
    try_render_diagram_end_view_prepared(cached, config, style).expect("an allowed frame size")
}
