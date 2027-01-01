//! The Stone tab's Inclusions group: the rules shared by every front end.
//!
//! [`InclusionControls`] is what the group's controls hold. [`controls_for`],
//! [`effects_from_controls`], [`with_controls`] and [`choose_preset`] convert between the
//! controls and the design's [`InclusionEffects`], keeping the design's own `f64` value wherever
//! a control holds exactly its `f32` (so an unchanged control writes no history entry).
//! [`sheen_index`], [`sheen_from_index`], [`color_index`] and [`color_from_index`] name the
//! sheen and silk color choices.
//!
//! [`needs_second_axis`], [`preset_rows`], [`preset_rows_for`] and [`note_for`] are the facts the
//! group needs about the material: its presets, which of them wait for a Second Axis, and the
//! one plain sentence under the controls ([`NEEDS_SECOND_AXIS_NOTE`], [`NO_PRESET_NOTE`]).
//! [`own_family_count`] and [`own_families_text`] are the read-only line for a custom material's
//! own inclusion families.
//!
//! Every function is pure over the design's stone render effects ([`StoneRenderEffects`]) and
//! the resolved [`GemMaterial`]: no window, no clock and no thread, so the desktop, the Android
//! app and the browser share one rule.

use crate::{
    crystal_axis,
    stone_orientation::{orientation_override, oriented_for_effects},
    structure_card::{is_custom_name, keep_or, narrow},
};
use glam::Vec3;
use pleochroma::optics::{
    inclusions::{
        CrystalDir,
        catalogue::{self, PresetDef},
        spec::{DEFAULT_DENSITY, Sheen, SilkColor},
    },
    materials::GemMaterial,
};
use pleochroma_cut_core::{
    InclusionEffects, StoneRenderEffects, design::effects_spec::canonical_preset,
};

/// The note under the group while a preset waits for a Second Axis.
pub const NEEDS_SECOND_AXIS_NOTE: &str = "Cat's-Eye Silk needs a Second Axis. Set the Crystal Axis for this stone and set its Second Axis first.";

/// The note under the group for a material the catalogue has no preset for.
pub const NO_PRESET_NOTE: &str = "This material has no inclusion presets.";

/// How many inclusion families a custom material carries of its own (authored in the Material
/// Editor and stored on its row); 0 for a built-in, which gets its inclusions from the catalogue
/// presets only.
#[must_use]
pub fn own_family_count(material: &GemMaterial) -> usize {
    if !is_custom_name(&material.name) {
        return 0;
    }
    material
        .inclusions
        .as_ref()
        .map_or(0, |set| set.families().len())
}

/// The read-only line the Inclusions group shows for a material's own families, "" for none.
#[must_use]
pub fn own_families_text(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "Material's Own Inclusions (1 Family)".to_string(),
        n => format!("Material's Own Inclusions ({n} Families)"),
    }
}

/// What the Inclusions controls hold.
#[derive(Debug, Clone, PartialEq)]
pub struct InclusionControls {
    /// The preset, "" for none.
    pub preset: String,
    /// The density, `0.0..=1.0`; `0.35` is the catalogue strength.
    pub density: f32,
    /// Whether the Silk Turn is set.
    pub turn_set: bool,
    /// The Silk Turn in degrees about the c axis, read while `turn_set` is on.
    pub turn_deg: f32,
    /// 0 the preset's own, 1 Soft, 2 Sharp.
    pub sheen: i32,
    /// 0 the preset's own, 1 Grey, 2 Slightly Blue, 3 Blue.
    pub color: i32,
}

impl Default for InclusionControls {
    fn default() -> Self {
        Self {
            preset: String::new(),
            density: DEFAULT_DENSITY,
            turn_set: false,
            turn_deg: 0.0,
            sheen: 0,
            color: 0,
        }
    }
}

/// The control index of a sheen choice.
#[must_use]
pub const fn sheen_index(sheen: Option<Sheen>) -> i32 {
    match sheen {
        None => 0,
        Some(Sheen::Soft) => 1,
        Some(Sheen::Sharp) => 2,
    }
}

/// The sheen choice of a control index (anything unknown is the preset's own).
#[must_use]
pub const fn sheen_from_index(index: i32) -> Option<Sheen> {
    match index {
        1 => Some(Sheen::Soft),
        2 => Some(Sheen::Sharp),
        _ => None,
    }
}

/// The control index of a silk color choice.
#[must_use]
pub const fn color_index(color: Option<SilkColor>) -> i32 {
    match color {
        None => 0,
        Some(SilkColor::Grey) => 1,
        Some(SilkColor::SlightlyBlue) => 2,
        Some(SilkColor::Blue) => 3,
    }
}

/// The silk color choice of a control index (anything unknown is the preset's own).
#[must_use]
pub const fn color_from_index(index: i32) -> Option<SilkColor> {
    match index {
        1 => Some(SilkColor::Grey),
        2 => Some(SilkColor::SlightlyBlue),
        3 => Some(SilkColor::Blue),
        _ => None,
    }
}

/// The controls that show `effects`.
#[must_use]
pub fn controls_for(effects: Option<&InclusionEffects>) -> InclusionControls {
    let Some(effects) = effects else {
        return InclusionControls::default();
    };
    InclusionControls {
        preset: effects.preset.to_string(),
        density: narrow(effects.density),
        turn_set: effects.turn_deg.is_some(),
        turn_deg: effects.turn_deg.map_or(0.0, narrow),
        sheen: sheen_index(effects.sheen),
        color: color_index(effects.color),
    }
}

/// The design's choice the controls stand for: `None` for no preset (or one the catalogue does
/// not know), else the choice with the design's own values kept where the controls still hold
/// them.
#[must_use]
pub fn effects_from_controls(
    controls: &InclusionControls,
    base: Option<&InclusionEffects>,
) -> Option<InclusionEffects> {
    let preset = canonical_preset(&controls.preset)?;
    Some(
        InclusionEffects {
            preset,
            density: keep_or(base.map(|b| b.density), controls.density),
            turn_deg: controls
                .turn_set
                .then(|| keep_or(base.and_then(|b| b.turn_deg), controls.turn_deg)),
            sheen: sheen_from_index(controls.sheen),
            color: color_from_index(controls.color),
        }
        .sanitised(),
    )
}

/// Whether a preset's families run along the `n_alpha` direction, so they mean something only
/// once the stone's Second Axis is set.
#[must_use]
pub fn needs_second_axis(preset: &PresetDef) -> bool {
    preset
        .families
        .iter()
        .any(|family| family.dir == CrystalDir::AlphaAxis)
}

/// The presets offered for `material_name` with whether each one waits for a Second Axis.
#[must_use]
pub fn preset_rows(material_name: &str, second_axis_set: bool) -> Vec<(&'static str, bool)> {
    catalogue::presets_for(material_name)
        .iter()
        .map(|preset| (preset.name, needs_second_axis(preset) && !second_axis_set))
        .collect()
}

/// The presets offered for `material_name` with whether each one waits for a Second Axis, read
/// from `effects`.
///
/// The Second Axis counts only while the Crystal Axis is set for this stone
/// ([`crystal_axis::second_turn`]).
#[must_use]
pub fn preset_rows_for(
    effects: &StoneRenderEffects,
    material_name: &str,
) -> Vec<(&'static str, bool)> {
    preset_rows(material_name, crystal_axis::second_turn(effects).is_some())
}

/// The one plain sentence under the group: why a preset waits, that the material has none, or
/// that the saved preset is not one of this material's.
#[must_use]
pub fn note_for(rows: &[(&str, bool)], chosen: &str) -> &'static str {
    let chosen_row = rows
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(chosen));
    if rows.is_empty() {
        return if chosen.is_empty() {
            NO_PRESET_NOTE
        } else {
            "The saved inclusion preset is not one of this material's, so it is not drawn."
        };
    }
    if !chosen.is_empty() && chosen_row.is_none() {
        return "The saved inclusion preset is not one of this material's, so it is not drawn.";
    }
    if rows.iter().any(|(_, blocked)| *blocked) {
        return NEEDS_SECOND_AXIS_NOTE;
    }
    ""
}

/// `effects` with the Inclusions controls applied.
///
/// The controls set the preset and its density, whether the Silk Turn is set and its degrees,
/// the sheen and the silk color. A value the controls still hold keeps `effects`' own stored
/// precision, and no other field changes.
#[must_use]
pub fn with_controls(
    effects: &StoneRenderEffects,
    controls: &InclusionControls,
) -> StoneRenderEffects {
    StoneRenderEffects {
        inclusions: effects_from_controls(controls, effects.inclusions.as_ref()),
        ..*effects
    }
}

/// The effects after the inclusion preset `name` is chosen for `material_name`, or `None` when
/// the choice is blocked.
///
/// The result is `effects` with only `inclusions` rebuilt from the controls. A row that
/// [`preset_rows_for`] marks blocked waits for a Second Axis that is not set and changes
/// nothing; `""` clears the preset. With no current preset the controls start from
/// [`InclusionControls::default`] (the catalogue's own look); a switch between presets keeps the
/// density, turn, sheen and color already chosen.
#[must_use]
pub fn choose_preset(
    effects: &StoneRenderEffects,
    material_name: &str,
    name: &str,
) -> Option<StoneRenderEffects> {
    let mut controls = controls_for(effects.inclusions.as_ref());
    if name.is_empty() {
        controls.preset.clear();
    } else {
        let blocked = preset_rows_for(effects, material_name)
            .iter()
            .any(|(row, blocked)| *blocked && *row == name);
        if blocked {
            return None;
        }
        if controls.preset.is_empty() {
            controls = InclusionControls::default();
        }
        controls.preset = name.to_string();
    }
    Some(with_controls(effects, &controls))
}

/// The directions of the stone's inclusion families in the stone frame (unit vectors, either
/// sign).
///
/// They are what the "Show Silk Directions" overlay draws. Empty when no preset is on or the
/// preset resolves to nothing for the traced material. A random-needle family has no direction
/// and gives none.
#[must_use]
pub fn silk_directions(material: GemMaterial, effects: &StoneRenderEffects) -> Vec<Vec3> {
    let Some(spec) = effects.inclusion_spec() else {
        return Vec::new();
    };
    // The Second Axis the render passes as `scene_effects.inclusion_second_axis`: its alpha for a
    // stone that is not biaxial (a biaxial stone reads its own alpha from the oriented material).
    let second = if material.biaxial_delta_beta_alpha.is_some() {
        None
    } else {
        orientation_override(effects, &material).and_then(|(_, alpha)| alpha)
    };
    let oriented = oriented_for_effects(material, effects);
    spec.resolve(&oriented, second).map_or_default(|resolved| {
        resolved
            .set
            .families()
            .iter()
            .map(|family| family.dir)
            .filter(|dir| dir.length_squared() > 0.0)
            .collect()
    })
}

#[cfg(test)]
mod tests;
