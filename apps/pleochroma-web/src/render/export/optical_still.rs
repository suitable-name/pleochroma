//! The Optical Diagnostics choice of the export dialog: what a still adds, and why it cannot.

use pleochroma::renderer::optical_overlay::OpticalPresentation;
use pleochroma_editor::optical_view::export::{ExportScene, refusal};
use slint::ComponentHandle;

use crate::{AppWindow, OpticalModel, app::Ctx, render::optical};

/// The layers to add to a still when the dialog ticks "Include Optical Diagnostics"; `None`
/// for a clean picture.
pub(super) fn chosen_style(ui: &AppWindow) -> Option<OpticalPresentation> {
    ui.global::<OpticalModel>()
        .get_include_still()
        .then(|| optical::presentation(ui))
}

/// Why a still cannot carry optical diagnostics (`optical_view::export::refusal`): ASET
/// without a map, a stone without facets, or no layer chosen.
pub(super) fn optical_export_refusal(
    ctx: &Ctx,
    style: OpticalPresentation,
) -> Option<&'static str> {
    let app = ctx.state.borrow();
    let scene = ExportScene {
        optical_diagnostics: Some(style),
        lighting_preset: app.settings.lighting_preset(),
        has_hdr: app.hdr.is_some() && app.settings.light.use_hdr,
        has_planes: optical::has_solved_planes(&app),
        stone_posed: false,
    };
    refusal(&scene)
}
