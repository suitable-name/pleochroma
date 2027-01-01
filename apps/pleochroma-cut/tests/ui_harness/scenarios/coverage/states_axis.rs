//! States of the click-through passes for the Crystal Axis.
//!
//! The Stone tab's section with an axis set for the stone (a sapphire, and a tanzanite with its
//! Second Axis), the picture toolbar's "Crystal Axis" toggle with the axis drawn, and Cutting
//! Mode's first step with the picture of the axis.
//!
//! Proves: in each state every enabled button, tab, pill and slider of the scope is pressed once
//! and every field touched (the engine of `overlays.rs`), after the state's `open` function
//! reached the page the way a user does: the Stone tab's material pick, then a preset.
//!
//! Some controls exist only in some shapes: the section's Tilt, Azimuth and Second Axis controls
//! only while "Set for This Stone" is on, the color-named presets only for a material that has
//! them, the Second Axis only for a biaxial one. The Stone tab is a `ScrollView`, and its
//! scrolled-out controls are not enumerated, so they are reached with
//! `support::driving::scroll_to`.

use super::{
    super::{Piece, existing_install},
    common::{at, design_with_axis, effects_settled},
    overlay_states::{
        Base, NONE, Scope, State, state, edit_tab, open_cutting_mode, parameters_stone_open, slider,
    },
    state_pieces,
};
use crate::support::{HarnessApp, app::pump, driving, reach, waits::WORKER};
use pleochroma_cut::{CrystalAxisModel, CuttingModeModel, SettingsModel};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The pieces of this file: one `overlay:reach-axis:<state>` piece per state.
pub fn pieces() -> Vec<Piece> {
    state_pieces("reach-axis", existing_install, axis_states)
}

/// How a state turns the Crystal Axis.
#[derive(Clone, Copy)]
enum Pick {
    /// A geometry preset (0 Through the Table, 1 In the Table Plane, 2 Along the Width).
    Geometry(i32),
    /// A color-named preset, by its place in the list.
    Color(usize),
}

/// Turns the axis of the open design as `pick` says (the render context and the section follow).
fn orient(a: &HarnessApp, pick: Pick) -> Result<(), String> {
    let axis = a.ui().global::<CrystalAxisModel>();
    match pick {
        Pick::Geometry(index) => axis.invoke_geometry_preset_chosen(index),
        Pick::Color(index) => {
            axis.invoke_refresh();
            reach(
                &format!("the material offers the color preset {index}"),
                WORKER,
                || axis.get_color_preset_names().row_count() > index,
            )?;
            axis.invoke_color_preset_chosen(at(index));
        }
    }
    pump(500);
    Ok(())
}

/// The Design place's design in `material` with the axis turned as `pick` says, its axis edit
/// committed to the design so the controls do not fall back when the edit settles.
fn oriented_design(a: &HarnessApp, material: &str, pick: Pick) -> Result<(), String> {
    edit_tab(a);
    design_with_axis(a.ui(), material)?;
    orient(a, pick)?;
    // The crystal axis edit is in the design.
    effects_settled(a.ui())?;
    let settings = a.ui().global::<SettingsModel>();
    reach(
        &format!("{material} keeps its crystal axis override on"),
        Duration::from_secs(5),
        || settings.get_c_axis_override_enabled(),
    )?;
    pump(400);
    Ok(())
}

/// The side panel on the Stone tab, scrolled until the slider `label` shows.
fn stone_tab(a: &HarnessApp, material: &str, pick: Pick, label: &str) -> Result<(), String> {
    oriented_design(a, material, pick)?;
    // The Crystal Axis card is folded until opened; the folds are read when the tab mounts.
    parameters_stone_open(a)?;
    driving::scroll_to(a, "ParametersPanel", slider(label))
}

/// The side panel on the Stone tab, scrolled until the last slider of `labels` shows; every one
/// of them must then be showing and enabled.
fn stone_tab_at(
    a: &HarnessApp,
    material: &str,
    pick: Pick,
    labels: &[&str],
) -> Result<(), String> {
    oriented_design(a, material, pick)?;
    parameters_stone_open(a)?;
    let showing = |a: &HarnessApp| {
        let controls = a.main_view().controls();
        labels.iter().all(|label| {
            controls.iter().any(|control| {
                control.role == AccessibleRole::Slider && control.label == *label && control.enabled
            })
        })
    };
    let last = labels.last().ok_or("the axis state asks for no slider")?;
    driving::scroll_to(a, "ParametersPanel", slider(last))?;
    if showing(a) {
        return Ok(());
    }
    let controls: Vec<String> = a
        .main_view()
        .controls()
        .into_iter()
        .filter(|control| control.role == AccessibleRole::Slider)
        .map(|control| format!("{:?} enabled {}", control.label, control.enabled))
        .collect();
    let settings = a.ui().global::<SettingsModel>();
    Err(format!(
        "axis state {material}: sliders {labels:?} not showing; sliders on screen: {controls:?}; \
         available {} enabled {}",
        settings.get_c_axis_override_available(),
        settings.get_c_axis_override_enabled(),
    ))
}

/// The Design place with the axis drawn over a tanzanite (both handles) and the toolbar toggle on.
fn overlay_drawn(a: &HarnessApp) -> Result<(), String> {
    oriented_design(a, "tanzanite", Pick::Color(0))?;
    a.ui().global::<CrystalAxisModel>().set_show_axis(true);
    pump(500);
    Ok(())
}

/// Cutting Mode on its first step, for a sapphire whose axis lies in the table plane.
fn cutting_first_step(a: &HarnessApp) -> Result<(), String> {
    oriented_design(a, "sapphire", Pick::Geometry(1))?;
    // The axis is committed to the design after the debounce; Cutting Mode reads the design.
    effects_settled(a.ui())?;
    open_cutting_mode(a)?;
    if a.ui().global::<CuttingModeModel>().get_step_count() == 0 {
        return Err("cutting mode lists no step".to_owned());
    }
    Ok(())
}

fn axis_states() -> Vec<State> {
    vec![
        state(
            "Parameters: Stone, crystal axis sliders of a sapphire",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                stone_tab_at(
                    a,
                    "sapphire",
                    Pick::Geometry(1),
                    &[
                        "Crystal Axis Tilt in Degrees",
                        "Crystal Axis Azimuth in Degrees",
                    ],
                )
            },
        ),
        state(
            "Parameters: Stone, crystal axis and second-axis sliders of a tanzanite",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                stone_tab_at(
                    a,
                    "tanzanite",
                    Pick::Color(0),
                    &[
                        "Crystal Axis Tilt in Degrees",
                        "Crystal Axis Azimuth in Degrees",
                        "Second Axis Turn in Degrees",
                    ],
                )
            },
        ),
        state(
            "Parameters: Stone, crystal axis of a sapphire",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                let azimuth = "Crystal Axis Azimuth in Degrees";
                stone_tab(a, "sapphire", Pick::Geometry(1), azimuth)
            },
        ),
        state(
            "Parameters: Stone, second axis of a tanzanite",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                stone_tab(a, "tanzanite", Pick::Color(0), "Second Axis Turn in Degrees")
            },
        ),
        state(
            "Parameters: Stone, second axis of a tanzanite, end",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| stone_tab(a, "tanzanite", Pick::Color(0), "Inclusion Haze"),
        ),
        state(
            "Design place, crystal axis drawn",
            Base::Design,
            Scope::Component("SolidViewportToolbar"),
            NONE,
            overlay_drawn,
        ),
        state(
            "Cutting mode, first step with the crystal axis",
            Base::Design,
            Scope::Component("CuttingModeScreen"),
            NONE,
            cutting_first_step,
        ),
    ]
}
