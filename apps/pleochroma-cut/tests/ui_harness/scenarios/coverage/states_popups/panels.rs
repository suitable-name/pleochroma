//! The states of the Stone, Lighting and Render tabs.

use super::super::{
    common,
    overlay_states::{
        Base, NONE, Scope, State, state, field, parameters, parameters_stone_open, press_until,
        seen, shows, simple_interface, to_mark, wait_solved,
    },
};
use crate::support::{HarnessApp, app::pump, driving};
use uiprobe::AccessibleRole;
use pleochroma_cut::{ParametersModel, SettingsModel, harness_routes::control::Control};
use slint::ComponentHandle;

// ---------------------------------------------------------------------------------------------
// Stone tab
// ---------------------------------------------------------------------------------------------

pub fn stone_states() -> Vec<State> {
    vec![
        state(
            // The identity card's "..." menu: RI Override (Advanced), New/Edit Material...
            "Parameters: Stone, Material Menu",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                let item = Control::named("RI Override");
                to_mark(a, item, |a| {
                    wait_solved(a)?;
                    parameters_stone_open(a)?;
                    press_until(
                        a,
                        Control::named("Material Menu"),
                        "the Material Menu is open",
                        || shows(a, item),
                    )
                })
            },
        ),
        state(
            // The RI chip opens the override field (Advanced only).
            "Parameters: Stone, RI override",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                let typed = field("Refractive Index Override");
                to_mark(a, typed, |a| {
                    wait_solved(a)?;
                    parameters_stone_open(a)?;
                    press_until(
                        a,
                        Control::starting("Effective Refractive Index "),
                        "the override field is open",
                        || shows(a, typed),
                    )
                })
            },
        ),
        state(
            // "Preview As..." is Advanced only: the Simple Stone tab has the card without it.
            "Parameters: Stone, Simple interface",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                wait_solved(a)?;
                simple_interface(a)?;
                parameters_stone_open(a)?;
                seen(a, Control::named("Material Menu"))?;
                common::require(
                    !shows(a, Control::named("Preview as Another Material")),
                    "the Simple interface offers a preview material",
                )
            },
        ),
    ]
}

/// Presses the fold header `card` when what it holds, `mark`, is not on screen yet.
fn open_card(a: &HarnessApp, card: &str, mark: Control<'_>) -> Result<(), String> {
    let header = Control::named(card).inside_component("RenderOutputTab");
    driving::scroll_to(a, "ParametersPanel", header)?;
    let expanded = || header.find_all(&a.main_view()).iter()
        .any(|element| element.accessible_expanded() == Some(true));
    if !expanded() {
        press_until(a, header, "the Render and Output card is expanded", expanded)?;
    }
    driving::scroll_to(a, "ParametersPanel", mark)
}

// ---------------------------------------------------------------------------------------------
// Lighting and Render tabs
// ---------------------------------------------------------------------------------------------

pub fn panel_states() -> Vec<State> {
    vec![
        state(
            // "Change" on the rig card opens the gallery popup over the tab (its accessible name is
            // "Lighting Rig"): the rigs by group, the picture of each.
            "Parameters: Lighting, rig gallery",
            Base::Design,
            Scope::Popup("RigGallery"),
            NONE,
            |a| {
                let close = Control::named("Close Lighting Rigs");
                to_mark(a, close, |a| {
                    wait_solved(a)?;
                    parameters(a, 1);
                    press_until(
                        a,
                        Control::named("Lighting Rig"),
                        "the rig gallery is open",
                        || shows(a, close),
                    )
                })
            },
        ),
        state(
            // The Simple Lighting tab has neither the Viewer block (Surface Glare, Head Shadow)
            // nor the Tilt, Turn and Spin rows; Face the Camera and Product Shot stay.
            "Parameters: Lighting, Simple interface",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                wait_solved(a)?;
                simple_interface(a)?;
                parameters(a, 1);
                seen(a, Control::named("Face the Camera"))?;
                common::require(
                    !shows(a, Control::named("Viewer")),
                    "the Simple interface shows the Viewer card",
                )
            },
        ),
        state(
            // The Render tab's cards, opened (Live View Details is open from the start).
            "Parameters: Render and Output, cards open",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                wait_solved(a)?;
                parameters(a, 2);
                open_card(a, "Compute", Control::named("Open Remote Settings...").inside_component("RenderOutputTab"))?;
                open_card(a, "Ray-Traced View", Control::named("Fire").inside_component("RenderOutputTab"))?;
                open_card(a, "Library Preview Images", Control::named("Preview Image Size")
                    .role(AccessibleRole::Slider).inside_component("RenderOutputTab"))?;
                let settings = a.ui().global::<SettingsModel>();
                if settings.get_thumbnail_renderer_index() == 0 {
                    driving::scroll_to(a, "ParametersPanel", Control::named("Preview Samples")
                        .role(AccessibleRole::Slider).inside_component("RenderOutputTab"))?;
                }
                Ok(())
            },
        ),
        state(
            // The quality presets are tiles; Custom is what an edit of a detail marks.
            "Parameters: Render and Output, Custom preset",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                wait_solved(a)?;
                parameters(a, 2);
                let settings = a.ui().global::<SettingsModel>();
                press_until(
                    a,
                    Control::named("Custom").inside_component("RenderOutputTab"),
                    "the Custom preset is chosen",
                    || settings.get_quality_preset_index() == 3,
                )
            },
        ),
        state(
            // The folding cards are persisted: a mounted tab shows them as saved.
            "Parameters: Stone, every card folded",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                wait_solved(a)?;
                a.ui().global::<ParametersModel>().set_stone_folds(0);
                parameters(a, 2);
                parameters(a, 0);
                pump(250);
                seen(a, Control::named("Girdle & Edges"))?;
                common::require(
                    !shows(a, Control::named("Edge Rounding")),
                    "a folded card shows its contents",
                )
            },
        ),
    ]
}
