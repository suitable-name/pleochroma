//! The Crystal Axis section of the Stone tab: what it shows and the edits its buttons make, for
//! every front end.
//!
//! Every function here is pure over the design's stone render effects
//! ([`StoneRenderEffects`]) and the resolved [`GemMaterial`]: no window, no clock and no thread,
//! so the desktop, the Android app and the browser share one rule.
//!
//! - [`EffectiveAxes`] and [`effective_axes`] are the axes the stone currently shows;
//! - [`axis_section_with`] is the section's derived state: whether the material is
//!   biaxial, its color-named presets, which preset the axis equals, the note under the
//!   controls and the angle of the axis to the table normal;
//! - [`set_for_this_stone`], [`as_material`], [`with_angles`], [`with_geometry_preset`],
//!   [`with_color_preset_from`] and [`with_second_axis`] are the edits the controls make:
//!   each takes the current effects and returns the new effects, so one call is one
//!   undoable edit.
//!
//! The material's color presets are always the caller's: working them out integrates the
//! spectra, so a front end keeps them for its material and hands the same list to the
//! section and to the edit.
//!
//! The second direction of a biaxial stone counts only while the Crystal Axis is set for this
//! stone ([`second_turn`]); the render reads it from there.

use glam::Vec3;
use pleochroma::{
    cast::f64_to_f32,
    optics::{
        birefringence::alpha_axis_from_turn,
        materials::{GemMaterial, OpticalCharacter},
    },
};
use pleochroma_cut_core::{
    AxisPreset, ColorPreset, CrystalAxis, StoneRenderEffects, biaxial_axes_text,
};

/// Shown under the controls while a biaxial stone with a pleochroic color has no Second Axis.
pub const SECOND_AXIS_NOTE: &str =
    "Second axis not set; the color across the first axis is approximate.";

/// How close, in degrees, an axis must be to a preset's for the preset to light up.
pub const PRESET_TOLERANCE_DEG: f64 = 0.5;

/// The materials whose color across the first axis depends on the Second Axis, by name; a
/// custom material counts too when its absorption is pleochroic.
pub const SECOND_AXIS_NOTE_MATERIALS: [&str; 3] = ["Tanzanite", "Alexandrite", "Andalusite"];

/// The wavelength, in nm, at which the optic axes are shown: the sodium D line, where gem
/// indices are quoted.
pub const OPTIC_AXIS_WAVELENGTH_NM: f32 = 589.3;

/// The axes the stone currently shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectiveAxes {
    /// The Crystal Axis (a line; the unit vector, any sign).
    pub gamma: Vec3,
    /// The Second Axis (alpha) of a biaxial stone: perpendicular to `gamma`.
    pub alpha: Option<Vec3>,
    /// The angle `V` in radians between each optic axis of a biaxial stone and `gamma`, at
    /// [`OPTIC_AXIS_WAVELENGTH_NM`]; `None` for a uniaxial stone.
    pub optic_half_angle: Option<f32>,
}

impl EffectiveAxes {
    /// The middle principal direction of a biaxial stone: `gamma x alpha` as the indicatrix
    /// frame builds it.
    #[must_use]
    pub fn beta(&self) -> Option<Vec3> {
        self.alpha
            .map(|alpha| self.gamma.normalize_or_zero().cross(alpha))
    }

    /// The two optic axes of a biaxial stone: in the plane of `gamma` and `alpha`, at `V` on
    /// either side of `gamma`.
    #[must_use]
    pub fn optic_axes(&self) -> Option<[Vec3; 2]> {
        let alpha = self.alpha?;
        let (sin, cos) = self.optic_half_angle?.sin_cos();
        let gamma = self.gamma.normalize_or_zero();
        Some([gamma * cos + alpha * sin, gamma * cos - alpha * sin])
    }
}

/// An angle in degrees at the `f32` precision the axis sliders use.
fn narrow(degrees: f64) -> f32 {
    f64_to_f32(degrees)
}

/// The angle `V` in radians between each optic axis and the `n_gamma` direction.
///
/// From `cos^2 V = n_alpha^2 (n_gamma^2 - n_beta^2) / (n_beta^2 (n_gamma^2 - n_alpha^2))`: `0` when
/// `n_beta` equals `n_alpha` (both axes along gamma), a right angle when it equals `n_gamma`.
/// `None` when the indices do not spread.
fn optic_axis_angle(n_alpha: f32, n_beta: f32, n_gamma: f32) -> Option<f32> {
    let (a, b, g) = (n_alpha * n_alpha, n_beta * n_beta, n_gamma * n_gamma);
    let denominator = b * (g - a);
    if denominator <= 0.0 || !denominator.is_finite() {
        return None;
    }
    let cos_squared = (a * (g - b) / denominator).clamp(0.0, 1.0);
    Some(cos_squared.sqrt().acos())
}

/// The optic-axis angle of `material`, `None` unless it is biaxial.
fn material_optic_axis_angle(material: &GemMaterial) -> Option<f32> {
    let indicatrix = material.biaxial_indicatrix(OPTIC_AXIS_WAVELENGTH_NM)?;
    optic_axis_angle(indicatrix.n_alpha, indicatrix.n_beta, indicatrix.n_gamma)
}

/// Whether the second direction of `material` matters to its color across the first axis, so
/// the "second axis not set" note applies.
#[must_use]
pub fn needs_second_axis_note(material: &GemMaterial) -> bool {
    if material.biaxial_delta_beta_alpha.is_none() || !material.absorption.pleochroic() {
        return false;
    }
    // A custom material is one whose name is not exactly a built-in's: `by_name` also matches a
    // built-in name inside a longer one ("My Tanzanite"), which would hide the note.
    SECOND_AXIS_NOTE_MATERIALS.contains(&material.name.as_str())
        || !GemMaterial::all_materials()
            .iter()
            .any(|built_in| built_in.name.eq_ignore_ascii_case(&material.name))
}

/// Whether `material` has a crystal axis to orient.
///
/// `false` for an isotropic material (Diamond, Spinel, Cubic Zirconia, and any custom material
/// with no birefringence), whose optic axis is physically meaningless.
#[must_use]
pub fn has_crystal_axis(material: &GemMaterial) -> bool {
    material.optical_character != OpticalCharacter::Isotropic
}

/// The angle, in degrees `0..=90`, between the crystal axis `axis` and the table normal.
///
/// The axis is a line, so `axis` and `-axis` give the same angle; a zero-length input reads as
/// the table normal itself (0 degrees).
#[must_use]
pub fn angle_to_table_normal_deg(axis: Vec3) -> f32 {
    let axis = axis.try_normalize().unwrap_or(Vec3::Y);
    axis.y.abs().clamp(0.0, 1.0).acos().to_degrees()
}

/// The Second Axis turn of `effects`: `c_axis_second_azimuth_deg`, but only while
/// `c_axis_override_enabled`. The Second Axis counts only while the axis is set for this
/// stone; the render reads it from there.
#[must_use]
pub const fn second_turn(effects: &StoneRenderEffects) -> Option<f64> {
    if effects.c_axis_override_enabled {
        effects.c_axis_second_azimuth_deg
    } else {
        None
    }
}

/// The axes the stone shows now, or `None` for an isotropic material: the effects' own setting
/// while the axis is set for this stone, else the material's axis. `alpha` only for a biaxial
/// material.
#[must_use]
pub fn effective_axes(
    effects: &StoneRenderEffects,
    material: &GemMaterial,
) -> Option<EffectiveAxes> {
    if !has_crystal_axis(material) {
        return None;
    }
    let biaxial = material.biaxial_delta_beta_alpha.is_some();
    if effects.c_axis_override_enabled {
        let tilt = effects.c_axis_tilt_deg.clamp(0.0, 90.0);
        let azimuth = effects.c_axis_azimuth_deg.clamp(0.0, 360.0);
        let gamma = CrystalAxis::slider_direction(narrow(tilt), narrow(azimuth));
        // A turn set for this stone, else the material's own completion (turn zero).
        let turn = second_turn(effects).unwrap_or(0.0);
        // About the canonical axis line, as the render and the sheet turn it (alpha is a line,
        // so the sign of the slider vector must not change what a turn means).
        let alpha = biaxial.then(|| {
            alpha_axis_from_turn(
                CrystalAxis::from_angles(tilt, azimuth)
                    .direction()
                    .as_vec3(),
                narrow(turn),
            )
        });
        return Some(EffectiveAxes {
            gamma,
            alpha,
            optic_half_angle: material_optic_axis_angle(material),
        });
    }
    let gamma = material.c_axis;
    let alpha = biaxial.then(|| {
        material
            .alpha_axis
            .unwrap_or_else(|| alpha_axis_from_turn(gamma, 0.0))
    });
    Some(EffectiveAxes {
        gamma,
        alpha,
        optic_half_angle: material_optic_axis_angle(material),
    })
}

/// Which preset the axis currently equals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetChoice {
    /// One of the geometry presets, in [`AxisPreset::ALL`] order.
    Geometry(AxisPreset),
    /// The color-named preset at this index of the material's color presets.
    Color(usize),
}

impl PresetChoice {
    /// The preset's number in the controls' model: 0 to 2 for the geometry presets in
    /// [`AxisPreset::ALL`] order, 3 and up for the color presets in order, -1 for none.
    #[must_use]
    pub fn model_index(self) -> i32 {
        match self {
            Self::Geometry(preset) => AxisPreset::ALL
                .iter()
                .position(|candidate| *candidate == preset)
                .and_then(|index| i32::try_from(index).ok())
                .unwrap_or(-1),
            Self::Color(index) => index
                .checked_add(3)
                .and_then(|number| i32::try_from(number).ok())
                .unwrap_or(-1),
        }
    }
}

/// Whether two axis lines (tilt and azimuth in degrees) are the same line to within
/// [`PRESET_TOLERANCE_DEG`].
fn same_line(a: (f64, f64), b: (f64, f64)) -> bool {
    let a = CrystalAxis::from_angles(a.0, a.1).direction();
    let b = CrystalAxis::from_angles(b.0, b.1).direction();
    a.dot(b).abs() >= PRESET_TOLERANCE_DEG.to_radians().cos()
}

/// Whether two Second Axis turns (a line, so modulo a half turn) agree to within a degree.
fn same_turn(a: f64, b: f64) -> bool {
    let d = (a - b).rem_euclid(180.0);
    d.min(180.0 - d) < 1.0
}

/// The preset the axis equals. Nothing is lit while the axis is As Material, and a color preset
/// wins over a geometry one it coincides with (it is the more specific).
///
/// `colors` is the material's color presets
/// ([`color_presets`](pleochroma_cut_core::color_presets)); `width_azimuth` is the
/// design's width direction for [`AxisPreset::AlongTheWidth`].
#[must_use]
pub fn active_preset(
    effects: &StoneRenderEffects,
    width_azimuth: Option<f64>,
    colors: &[ColorPreset],
) -> Option<PresetChoice> {
    if !effects.c_axis_override_enabled {
        return None;
    }
    let axis = (effects.c_axis_tilt_deg, effects.c_axis_azimuth_deg);
    let second = second_turn(effects);
    for (index, preset) in colors.iter().enumerate() {
        let wanted = (
            preset.orientation.axis.tilt_deg(),
            preset.orientation.axis.azimuth_deg(),
        );
        let turn_agrees = match (second, preset.orientation.second_turn_deg) {
            (Some(have), Some(want)) => same_turn(have, want),
            _ => false,
        };
        if same_line(axis, wanted) && turn_agrees {
            return Some(PresetChoice::Color(index));
        }
    }
    AxisPreset::ALL.into_iter().find_map(|preset| {
        let wanted = preset.angles(width_azimuth)?;
        same_line(axis, wanted).then_some(PresetChoice::Geometry(preset))
    })
}

/// The flags that say what the section offers for the material and the design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AxisOffers {
    /// Whether the material has a crystal axis to show and orient.
    pub available: bool,
    /// Whether the material is biaxial (then the Second Axis is part of its orientation).
    pub biaxial: bool,
    /// Whether the design's width direction is known, so Along the Width is offered.
    pub width_preset_available: bool,
}

/// Everything the Crystal Axis section shows, derived from the design's effects, the resolved
/// material and the design's width direction.
///
/// [`AxisOffers`] carries the section's three flags, read as `section.offers.available`,
/// `section.offers.biaxial` and `section.offers.width_preset_available`.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisSection {
    /// Which controls the section offers.
    pub offers: AxisOffers,
    /// The line for a biaxial material naming its axis controls and the angle between its
    /// optic axes; empty otherwise.
    pub biaxial_text: String,
    /// The material's color-named presets, in button order.
    pub color_presets: Vec<ColorPreset>,
    /// Whether the axis is set for this stone rather than taken from the material.
    pub set_for_stone: bool,
    /// The Crystal Axis tilt from the table normal, degrees.
    pub tilt_deg: f64,
    /// The Crystal Axis azimuth around the table normal, degrees.
    pub azimuth_deg: f64,
    /// The Second Axis turn, degrees, while the axis is set for this stone and a turn is set.
    pub second: Option<f64>,
    /// The preset the axis equals; `None` when none does or the axis is As Material.
    pub active: Option<PresetChoice>,
    /// The note under the controls: [`SECOND_AXIS_NOTE`] while the axis is set for this stone,
    /// no Second Axis is set and [`needs_second_axis_note`] holds for the material; empty
    /// otherwise.
    pub note: &'static str,
    /// The angle, in degrees, between the shown Crystal Axis and the table normal; `None`
    /// without an axis.
    pub axis_angle_deg: Option<f32>,
}

/// The section's state for `effects` and `material`. A missing or isotropic material has no
/// controls to show: `offers.available` is `false` and the lists are empty.
///
/// `presets` is the material's color-named presets
/// ([`color_presets`](pleochroma_cut_core::color_presets)) for the same `material`, which
/// the caller keeps: the browser's Crystal Axis card refreshes on every slider tick and
/// does not integrate the spectra again. `presets` is ignored when `material` is missing or
/// isotropic.
#[must_use]
pub fn axis_section_with(
    effects: &StoneRenderEffects,
    material: Option<&GemMaterial>,
    width_azimuth: Option<f64>,
    presets: &[ColorPreset],
) -> AxisSection {
    let set_for_stone = effects.c_axis_override_enabled;
    let second = second_turn(effects);
    let Some(material) = material.filter(|material| has_crystal_axis(material)) else {
        return AxisSection {
            offers: AxisOffers {
                available: false,
                biaxial: false,
                width_preset_available: false,
            },
            biaxial_text: String::new(),
            color_presets: Vec::new(),
            set_for_stone,
            tilt_deg: effects.c_axis_tilt_deg,
            azimuth_deg: effects.c_axis_azimuth_deg,
            second,
            active: None,
            note: "",
            axis_angle_deg: None,
        };
    };
    let biaxial = material.biaxial_delta_beta_alpha.is_some();
    let note = if set_for_stone && second.is_none() && needs_second_axis_note(material) {
        SECOND_AXIS_NOTE
    } else {
        ""
    };
    let axis_angle_deg =
        effective_axes(effects, material).map(|axes| angle_to_table_normal_deg(axes.gamma));
    AxisSection {
        offers: AxisOffers {
            available: true,
            biaxial,
            width_preset_available: width_azimuth.is_some(),
        },
        biaxial_text: biaxial_axes_text(material).unwrap_or_default(),
        active: active_preset(effects, width_azimuth, presets),
        color_presets: presets.to_vec(),
        set_for_stone,
        tilt_deg: effects.c_axis_tilt_deg,
        azimuth_deg: effects.c_axis_azimuth_deg,
        second,
        note,
        axis_angle_deg,
    }
}

/// Why a Crystal Axis edit was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisEditError {
    /// The material has no crystal axis to orient (an isotropic material).
    NoAxis,
    /// The width direction of the design is not known yet: Along the Width needs a solved
    /// stone.
    NoWidth,
    /// That orientation is not available for this material: no such preset, or the material is
    /// not biaxial.
    Unavailable,
}

impl AxisEditError {
    /// The sentence shown for the refusal.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::NoAxis => "This material has no crystal axis to orient.",
            Self::NoWidth => "Solve the design first: the width of the stone is not known yet.",
            Self::Unavailable => "That orientation is not available for this material.",
        }
    }
}

/// Rounds to six decimals, so a saved angle stays stable.
fn round6(value: f64) -> f64 {
    (value * 1e6).round() / 1e6
}

/// `degrees` limited to `0..=max`; a value that is not a number counts as `0`.
const fn clamp_degrees(degrees: f64, max: f64) -> f64 {
    if degrees.is_finite() {
        degrees.clamp(0.0, max)
    } else {
        0.0
    }
}

/// Switches the axis on for this stone, starting from the material's own axis.
///
/// The angle controls take the angles of `material.c_axis`, so the picture does not jump.
/// Unchanged when the axis is already set for this stone; the stored Second Axis turn stays.
///
/// # Errors
///
/// [`AxisEditError::NoAxis`] when the material is isotropic.
pub fn set_for_this_stone(
    effects: &StoneRenderEffects,
    material: &GemMaterial,
) -> Result<StoneRenderEffects, AxisEditError> {
    if !has_crystal_axis(material) {
        return Err(AxisEditError::NoAxis);
    }
    if effects.c_axis_override_enabled {
        return Ok(*effects);
    }
    let axis = CrystalAxis::from_direction(material.c_axis.as_dvec3());
    let mut next = *effects;
    next.c_axis_override_enabled = true;
    next.c_axis_tilt_deg = round6(clamp_degrees(axis.tilt_deg(), 90.0));
    next.c_axis_azimuth_deg = round6(clamp_degrees(axis.azimuth_deg(), 360.0));
    Ok(next)
}

/// Switches the axis off for this stone (As Material): the stone keeps its material's axis
/// again. The stored angles and turn stay, as the controls keep them.
#[must_use]
pub const fn as_material(effects: &StoneRenderEffects) -> StoneRenderEffects {
    StoneRenderEffects {
        c_axis_override_enabled: false,
        ..*effects
    }
}

/// Sets the Crystal Axis angles and switches the axis on for this stone; the Second Axis turn
/// stays. The angles are clamped to the sliders' ranges (tilt `0..=90`, azimuth `0..=360`).
///
/// # Errors
///
/// [`AxisEditError::NoAxis`] when the material is isotropic.
pub fn with_angles(
    effects: &StoneRenderEffects,
    material: &GemMaterial,
    tilt_deg: f64,
    azimuth_deg: f64,
) -> Result<StoneRenderEffects, AxisEditError> {
    if !has_crystal_axis(material) {
        return Err(AxisEditError::NoAxis);
    }
    let mut next = *effects;
    next.c_axis_override_enabled = true;
    next.c_axis_tilt_deg = round6(clamp_degrees(tilt_deg, 90.0));
    next.c_axis_azimuth_deg = round6(clamp_degrees(azimuth_deg, 360.0));
    Ok(next)
}

/// A geometry preset: sets the Crystal Axis angles and switches the axis on for this stone.
/// The Second Axis is left alone.
///
/// # Errors
///
/// [`AxisEditError::NoAxis`] when the material is isotropic; [`AxisEditError::NoWidth`] for
/// [`AxisPreset::AlongTheWidth`] without a measured width direction.
pub fn with_geometry_preset(
    effects: &StoneRenderEffects,
    material: &GemMaterial,
    preset: AxisPreset,
    width_azimuth: Option<f64>,
) -> Result<StoneRenderEffects, AxisEditError> {
    if !has_crystal_axis(material) {
        return Err(AxisEditError::NoAxis);
    }
    let Some((tilt_deg, azimuth_deg)) = preset.angles(width_azimuth) else {
        return Err(if preset == AxisPreset::AlongTheWidth {
            AxisEditError::NoWidth
        } else {
            AxisEditError::Unavailable
        });
    };
    with_angles(effects, material, tilt_deg, azimuth_deg)
}

/// The color-named preset at `index` of `presets`, the material's already worked-out color
/// presets ([`color_presets`](pleochroma_cut_core::color_presets)): sets the Crystal Axis
/// and the Second Axis together without integrating the spectra again.
///
/// # Errors
///
/// [`AxisEditError::NoAxis`] when the material is isotropic; [`AxisEditError::Unavailable`]
/// when `presets` has no entry at `index`.
pub fn with_color_preset_from(
    effects: &StoneRenderEffects,
    material: &GemMaterial,
    presets: &[ColorPreset],
    index: usize,
) -> Result<StoneRenderEffects, AxisEditError> {
    if !has_crystal_axis(material) {
        return Err(AxisEditError::NoAxis);
    }
    let Some(preset) = presets.get(index).copied() else {
        return Err(AxisEditError::Unavailable);
    };
    let mut next = with_angles(
        effects,
        material,
        preset.orientation.axis.tilt_deg(),
        preset.orientation.axis.azimuth_deg(),
    )?;
    let turn = preset.orientation.second_turn_deg.unwrap_or(0.0);
    next.c_axis_second_azimuth_deg = Some(round6(clamp_degrees(turn, 180.0)));
    Ok(next)
}

/// Sets or clears the Second Axis of a biaxial stone.
///
/// `Some(turn)` sets the turn (clamped to a half turn, `0..=180`), `None` is Not Set, which
/// leaves the material's own completion. The stored Crystal Axis setting stays; the Second
/// Axis counts only while the axis is set for this stone ([`second_turn`]).
///
/// # Errors
///
/// [`AxisEditError::NoAxis`] when the material is isotropic, and [`AxisEditError::Unavailable`]
/// when it is uniaxial.
pub fn with_second_axis(
    effects: &StoneRenderEffects,
    material: &GemMaterial,
    turn: Option<f64>,
) -> Result<StoneRenderEffects, AxisEditError> {
    if !has_crystal_axis(material) {
        return Err(AxisEditError::NoAxis);
    }
    if material.biaxial_delta_beta_alpha.is_none() {
        return Err(AxisEditError::Unavailable);
    }
    let mut next = *effects;
    next.c_axis_second_azimuth_deg = turn.map(|degrees| round6(clamp_degrees(degrees, 180.0)));
    Ok(next)
}

#[cfg(test)]
mod tests;
