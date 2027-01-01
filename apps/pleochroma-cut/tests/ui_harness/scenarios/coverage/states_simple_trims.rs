//! The Simple interface's trims, as a click-through piece of the Design place.
//!
//! Proves: the controls Simple parks (the Viewer block of the Lighting tab, "Preview As..." on
//! the Stone tab) show in the Advanced interface and not in the Simple one, and the controls it
//! keeps show in both.

use super::{
    super::editor::solved_template,
    overlay_states::{design_tab, parameters, slider},
};
use crate::support::{Ctx, HarnessApp, app::pump, driving, effects::Credit};
use pleochroma_cut::{
    PreferencesModel, SolidPreviewModel, harness_routes::control::Control,
};
use slint::ComponentHandle;

/// Whether each of `controls` can be scrolled to on the Lighting tab showing now.
fn lighting_tab_shows(app: &HarnessApp, controls: &[Control<'_>]) -> Vec<bool> {
    controls
        .iter()
        .map(|&control| driving::scroll_to(app, "ParametersPanel", control).is_ok())
        .collect()
}

/// Unfolds the Lighting tab's Viewer card by pressing its header. `None` when there is no header
/// to press (the Simple interface has no such card).
///
/// The card starts folded while its two settings are at their defaults, and the sliders of a
/// folded card are not on screen.
fn unfold_viewer_card(app: &HarnessApp) -> Option<Credit> {
    let header = Control::named("Viewer");
    driving::scroll_to(app, "ParametersPanel", header).ok()?;
    let credit = driving::press(app, header).ok()?;
    pump(250);
    Some(credit)
}

/// The controls Simple parks and the ones it keeps. The Viewer block of the Lighting tab (Surface
/// Glare, Head Shadow) and "Preview As..." on the Stone tab show in the Advanced interface and not
/// in the Simple one; the Lighting tab's "Face the Camera" and "Product Shot", the Diagnostics
/// toggle and the Ray view show in both. The interface is switched Advanced, Simple, Advanced, so
/// the controls are seen to leave and to come back.
///
/// Built from the labels of the controls; a renamed one is a finding that names it.
pub fn simple_trims(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    // The picture in a traced mode, so the toolbar offers Diagnostics.
    design_tab(ctx.app);
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    pump(400);
    let prefs = ui.global::<PreferencesModel>();
    for simple in [false, true, false] {
        prefs.set_simple_mode(simple);
        prefs.invoke_simple_mode_changed(simple);
        pump(300);
        let name = if simple { "Simple" } else { "Advanced" };
        // Parked in Simple: shown in Advanced only.
        parameters(ctx.app, 1);
        let viewer_labels = ["Surface Glare", "Head Shadow"];
        let sliders = viewer_labels.map(slider);
        let mut viewer = lighting_tab_shows(ctx.app, &sliders);
        // Not seen: the Viewer card may be folded (it is, at the default settings). Its header is
        // pressed only then, since a press on an open card would fold it.
        if viewer.contains(&false)
            && let Some(credit) = unfold_viewer_card(ctx.app)
        {
            viewer = lighting_tab_shows(ctx.app, &sliders);
            credit.judge(!viewer.contains(&false));
        }
        for (label, shown) in viewer_labels.into_iter().zip(viewer) {
            ctx.expect(
                shown != simple,
                "simple-trims",
                format!(
                    "the Lighting tab of the {name} interface {} {label:?}",
                    if shown { "shows" } else { "lacks" }
                ),
            );
        }
        parameters(ctx.app, 0);
        let preview = ctx.app.main_view().has("Preview as Another Material");
        ctx.expect(
            preview != simple,
            "simple-trims",
            format!(
                "the Stone tab of the {name} interface {} \"Preview As...\"",
                if preview { "shows" } else { "lacks" }
            ),
        );
        // Kept in both: the Lighting tab's pose buttons, Diagnostics and the Ray-Traced view.
        parameters(ctx.app, 1);
        let pose_labels = ["Face the Camera", "Product Shot"];
        let pose = lighting_tab_shows(ctx.app, &pose_labels.map(Control::named));
        for (label, shown) in pose_labels.into_iter().zip(pose) {
            ctx.expect(
                shown,
                "simple-trims",
                format!("the {name} interface lacks {label:?}"),
            );
        }
        for label in ["Optical Diagnostics", "Ray-Traced"] {
            let shown = ctx.app.main_view().has(label);
            ctx.expect(
                shown,
                "simple-trims",
                format!("the {name} interface lacks {label:?}"),
            );
        }
        ctx.check_health(&format!("Simple trims, {name} interface"));
    }
}
