//! The Crystal Axis of the Stone tab beyond its two sliders: the presets, "As Material", the
//! Second Axis of a biaxial stone, the material's own default orientation, and the orientation
//! the stone renders with (what Cutting Mode tells the cutter).
//!
//! The design's own setting beats the material's default, which beats the material's built-in
//! axis. What an edit sets and why it is refused are `pleochroma_editor::crystal_axis`, shared
//! with the desktop and the browser; this module maps the phone's buttons onto it. Every edit
//! here is one undoable `Edit::SetRenderEffects`, like the sliders.

use pleochroma::optics::materials::OpticalCharacter;
use pleochroma_cut_core::{
    AxisPreset, CrystalOrientation, crystal_axis::orientation_sentence_for_character,
    optic_axis_angle_deg, stone_orientation,
};
use pleochroma_editor::{
    crystal_axis::{self, AxisEditError, has_crystal_axis},
    stone_orientation::width_azimuth_deg_of_planes,
};

use super::{materials::resolved_gem, stone::update_effects};
use crate::app_state::AppState;

/// One button of the Crystal Axis presets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AxisPresetRow {
    /// The button label (Title Case): `Through the Table`, `Best Blue Face-Up`, ...
    pub label: String,
    /// One plain sentence about what the preset does.
    pub hint: String,
}

/// The number of geometry presets; color-named presets follow them.
const GEOMETRY_PRESETS: usize = AxisPreset::ALL.len();

/// The default orientation the design's material brings: a custom material's stored tilt and
/// azimuth (and its Second Axis, when it has one).
///
/// `None` for a built-in material, for a custom one that stores none, and when no material is set.
#[must_use]
pub fn material_default_orientation(state: &AppState) -> Option<CrystalOrientation> {
    let name = state.session.design.material.name.as_deref()?;
    let (tilt, azimuth, second) = state.props.snapshot_for(name)?.default_orientation();
    Some(CrystalOrientation::from_angles(
        f64::from(tilt?),
        f64::from(azimuth?),
        second.map(f64::from),
    ))
}

/// Whether the design's material is biaxial (then the Second Axis is part of its orientation).
/// `false` for an unknown material.
#[must_use]
pub fn axis_is_biaxial(state: &AppState) -> bool {
    resolved_gem(state).is_some_and(|gem| gem.biaxial_delta_beta_alpha.is_some())
}

/// The half angle between the optic axes of the design's biaxial material, in degrees (at the
/// sodium D line). `None` for a uniaxial, isotropic or unknown material.
#[must_use]
pub fn axis_optic_angle_deg(state: &AppState) -> Option<f64> {
    resolved_gem(state)
        .filter(|gem| gem.biaxial_delta_beta_alpha.is_some())
        .and_then(|gem| optic_axis_angle_deg(&gem))
}

/// The orientation the stone renders with: the design's own setting when its override is on, else
/// the material's default.
///
/// `None` when the stone keeps the material's built-in axis, and for an isotropic material (it has
/// no axis to describe).
#[must_use]
pub fn effective_orientation(state: &AppState) -> Option<CrystalOrientation> {
    if resolved_gem(state).is_some_and(|gem| !has_crystal_axis(&gem)) {
        return None;
    }
    stone_orientation(
        &state.session.design.render_effects,
        material_default_orientation(state),
    )
}

/// The sentence Cutting Mode shows on its first step: how the crystal axis must run in the
/// rough. `None` when the stone keeps its material's built-in axis or the material is
/// isotropic.
#[must_use]
pub fn orientation_line(state: &AppState) -> Option<String> {
    effective_orientation(state).map(|orientation| orientation_words(state, &orientation))
}

/// `orientation` as a sentence, naming the axis the way the design's material has it: the c axis
/// of a uniaxial stone, the gamma direction of a biaxial one. A material that cannot be resolved
/// (a custom material that stores a default orientation) reads as uniaxial.
pub(super) fn orientation_words(state: &AppState, orientation: &CrystalOrientation) -> String {
    let character = resolved_gem(state).map_or(OpticalCharacter::UniaxialPositive, |gem| {
        gem.optical_character
    });
    orientation_sentence_for_character(orientation, None, character)
}

/// The azimuth in `[0, 180)` of the width direction of the solved stone (the rotating-caliper
/// minimum width of its outline), `None` before the design is solved or when it does not
/// close.
fn design_width_azimuth_deg(state: &AppState) -> Option<f64> {
    let planes = state
        .solve
        .current_planes(state.session.current_generation())?;
    width_azimuth_deg_of_planes(planes)
}

/// The preset buttons of the design's material: the three geometry presets, then the color-named
/// presets of a trichroic material (Tanzanite, Alexandrite, Andalusite).
///
/// Empty for an isotropic material. The color presets are worked out from the material's
/// absorption and kept by the document until the material changes.
#[must_use]
pub fn axis_preset_rows(state: &AppState) -> Vec<AxisPresetRow> {
    let Some(gem) = resolved_gem(state).filter(has_crystal_axis) else {
        return Vec::new();
    };
    let geometry = AxisPreset::ALL.into_iter().map(|preset| AxisPresetRow {
        label: preset.label().to_owned(),
        hint: preset.hint().to_owned(),
    });
    let presets = state.document.color_presets.presets(&gem);
    let colors = presets.iter().map(|preset| AxisPresetRow {
        label: preset.id.label().to_owned(),
        hint: format!(
            "Sets the crystal axis and the second axis for {}.",
            preset.id.label()
        ),
    });
    geometry.chain(colors).collect()
}

/// Applies the preset at `index` of [`axis_preset_rows`]: the Crystal Axis override is switched
/// on and its angles set (a color-named preset sets the Second Axis too).
///
/// # Errors
///
/// A sentence when there is no such preset, the material has no crystal axis, or the design
/// has to be solved before the width direction is known.
pub fn apply_axis_preset(state: &mut AppState, index: usize) -> Result<bool, String> {
    let refused = |error: AxisEditError| error.message().to_owned();
    let gem = resolved_gem(state)
        .filter(has_crystal_axis)
        .ok_or_else(|| refused(AxisEditError::NoAxis))?;
    let effects = state.session.design.render_effects;
    let next = if let Some(&preset) = AxisPreset::ALL.get(index) {
        let width = design_width_azimuth_deg(state);
        crystal_axis::with_geometry_preset(&effects, &gem, preset, width)
    } else {
        let presets = state.document.color_presets.presets(&gem);
        let color = index.saturating_sub(GEOMETRY_PRESETS);
        crystal_axis::with_color_preset_from(&effects, &gem, &presets, color)
    }
    .map_err(refused)?;
    update_effects(state, |effects| *effects = next)
}

/// "As Material": switches the design's own Crystal Axis off, so the stone keeps its material's
/// axis again (the material's default, else the built-in one).
///
/// # Errors
///
/// The editor's refusal as a sentence.
pub fn use_material_axis(state: &mut AppState) -> Result<bool, String> {
    update_effects(state, |effects| {
        *effects = crystal_axis::as_material(effects);
    })
}

/// Sets or clears the Second Axis of a biaxial stone: `turn_deg` (clamped to a half turn)
/// when `on`, else none.
///
/// # Errors
///
/// The editor's refusal as a sentence: no material with a Second Axis, or the editor's own.
pub fn set_second_axis(state: &mut AppState, on: bool, turn_deg: f32) -> Result<bool, String> {
    let refused = |error: AxisEditError| error.message().to_owned();
    let gem = resolved_gem(state).ok_or_else(|| refused(AxisEditError::NoAxis))?;
    let next = crystal_axis::with_second_axis(
        &state.session.design.render_effects,
        &gem,
        on.then(|| f64::from(turn_deg)),
    )
    .map_err(refused)?;
    update_effects(state, |effects| *effects = next)
}
