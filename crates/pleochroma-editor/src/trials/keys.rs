//! Trial keys: the text a trial's figures are filed under, and the rule that tells whether
//! two keys describe figures scored under the same conditions.
//!
//! A trial key is the material's description ([`material_key`]), the render effects when any
//! are set, an optional optics stamp of a custom material ([`trial_key_with_optics`]), and the
//! orientation the stone renders with ([`key_with_axis`]). [`trial_key`] leaves the optics
//! stamp out; a front end without a material library files its figures under that key.
//!
//! [`mismatch`] names why a trial's figures are not comparable with the design now: another
//! material, other optics, other effects, or another Crystal Axis.

use pleochroma_cut_core::{
    CrystalOrientation, MaterialSelection, StoneRenderEffects, material::LibraryMaterial,
};
use pleochroma_solid::mesh_cache::fnv1a_64;
use std::fmt::Write as _;

/// The text a material is told apart by: its `Debug` form, which lists every field that
/// changes how a design scores.
#[must_use]
pub fn material_key(selection: &MaterialSelection) -> String {
    format!("{selection:?}")
}

/// Where a trial key's orientation part starts (see [`trial_key`]).
const AXIS_MARK: &str = ";caxis=";

/// The key trial figures are filed under.
///
/// It is [`material_key`], the effects part, and the orientation the stone renders with (the
/// design's own Crystal Axis when it is on, else the custom material's stored default,
/// `material_default`, which the caller resolves before anything is borrowed). Figures scored
/// in one orientation are never read as another's; a design with none of these keeps the plain
/// [`material_key`] text.
#[must_use]
pub fn trial_key(
    selection: &MaterialSelection,
    effects: &StoneRenderEffects,
    material_default: Option<CrystalOrientation>,
) -> String {
    trial_key_with_optics(selection, effects, material_default, None)
}

/// [`trial_key`] with the optics stamp of a custom material (`;optics=`).
///
/// The stamp is the digest of the library row of a custom material, so a material edited in
/// place under one name is another key and its scores are not read as those of another. `None`
/// for a built-in material, which keeps the plain [`trial_key`].
#[must_use]
pub fn trial_key_with_optics(
    selection: &MaterialSelection,
    effects: &StoneRenderEffects,
    material_default: Option<CrystalOrientation>,
    optics: Option<&str>,
) -> String {
    let mut key = material_key(selection);
    key.push_str(&effects_part(effects));
    if let Some(stamp) = optics {
        let _ = write!(key, "{OPTICS_MARK}{stamp}");
    }
    key_with_axis(&key, effects, material_default)
}

/// The Color Pattern and color zones a library stores beside a custom material's row.
#[derive(Debug, Clone, Copy, Default)]
pub struct StoredSections<'a> {
    /// The stored Color Pattern text.
    pub pattern_json: Option<&'a str>,
    /// The stored zoned absorption text.
    pub zoned_json: Option<&'a str>,
    /// Whether the zone geometry scales with the stone's width.
    pub zoning_relative: bool,
}

/// The optics stamp of a custom material: a digest of every optical field of its library
/// material, with its stored Color Pattern and color zones (`sections`), which move a score
/// too.
///
/// The index, dispersion and its model, birefringence, crystal system and character, biaxial
/// and per-axis dispersion, absorption and bands, color recipe, default axes, inclusions and
/// structure: any edit of these fields changes the stamp. The byte stream contains the six
/// plain floats, the optional floats, and the optional texts in field order below. Floats
/// use their little-endian bit representations. Optional fields start with a presence byte;
/// present text carries its little-endian byte length as a `u64`, then its UTF-8 bytes.
///
/// The stamp is stable across runs and builds. It is also part of the stored keys of cached
/// pictures and curves, so a change of this stream makes them outdated.
#[must_use]
pub fn optics_stamp(material: &LibraryMaterial<'_>, sections: StoredSections<'_>) -> String {
    let mut bytes = Vec::new();
    let floats = [
        material.refractive_index,
        material.dispersion,
        material.birefringence,
        material.absorption_rgb[0],
        material.absorption_rgb[1],
        material.absorption_rgb[2],
    ];
    for value in floats {
        bytes.extend_from_slice(&value.to_bits().to_le_bytes());
    }
    let optional_floats = [
        material.biaxial_delta_beta_alpha,
        material.c_axis_tilt_deg,
        material.c_axis_azimuth_deg,
        material.c_axis_second_azimuth_deg,
    ];
    for value in optional_floats {
        push_float(&mut bytes, value);
    }
    let texts = [
        material.crystal_system,
        material.optical_character,
        material.per_axis_dispersion_json,
        material.color_recipe_json,
        material.dispersion_model_json,
        material.absorption_bands_json,
        material.inclusion_families_json,
        material.structure_json,
    ];
    for text in texts {
        push_text(&mut bytes, text);
    }
    // A material with neither keeps the stamp its row alone gives.
    if sections.pattern_json.is_some() || sections.zoned_json.is_some() {
        push_text(&mut bytes, sections.pattern_json);
        push_text(&mut bytes, sections.zoned_json);
        bytes.push(u8::from(sections.zoning_relative));
    }
    format!("{:016x}", fnv1a_64(bytes))
}

fn push_float(bytes: &mut Vec<u8>, value: Option<f32>) {
    bytes.push(u8::from(value.is_some()));
    if let Some(value) = value {
        bytes.extend_from_slice(&value.to_bits().to_le_bytes());
    }
}

fn push_text(bytes: &mut Vec<u8>, text: Option<&str>) {
    bytes.push(u8::from(text.is_some()));
    if let Some(text) = text {
        let len = u64::try_from(text.len()).unwrap_or(u64::MAX);
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(text.as_bytes());
    }
}

/// The key of figures scored for a design with these facts.
///
/// It is [`trial_key_with_optics`], where `row_stamp` is the library's digest of a custom
/// material. A design that names no material and no index of its own is scored at `legacy_ri`,
/// the schedule's refractive index, so that index (its exact bits) is its optics stamp.
#[must_use]
pub fn scored_key(
    selection: &MaterialSelection,
    effects: &StoneRenderEffects,
    legacy_ri: f64,
    material_default: Option<CrystalOrientation>,
    row_stamp: Option<&str>,
) -> String {
    let unnamed = selection
        .name
        .as_deref()
        .is_none_or(|name| name.trim().is_empty());
    let index_stamp = (unnamed && selection.refractive_index_override.is_none())
        .then(|| format!("ri{:016x}", legacy_ri.to_bits()));
    trial_key_with_optics(
        selection,
        effects,
        material_default,
        row_stamp.or(index_stamp.as_deref()),
    )
}

/// The `;fx=` part of a trial key: the inclusion, play-of-color and abraded-edge choices of
/// `effects` (their `Debug` text), so figures scored with one are never read as those of another.
/// Empty while none of them is set, so a design that sets none keeps the plain material key.
fn effects_part(effects: &StoneRenderEffects) -> String {
    if effects.inclusions.is_none()
        && effects.structure.is_none()
        && !effects.edge_abrasion().active()
    {
        return String::new();
    }
    format!(
        ";fx={:?}/{:?}/{:?}",
        effects.inclusions, effects.structure, effects.edge_abrasion
    )
}

/// The material part of `key` with the orientation `effects` give the stone.
///
/// `key` is a [`material_key`] or a [`trial_key`] whose axis part is replaced. The orientation
/// is the design's own, else `material_default`: what a trial scored in its own orientation is
/// filed under.
#[must_use]
pub fn key_with_axis(
    key: &str,
    effects: &StoneRenderEffects,
    material_default: Option<CrystalOrientation>,
) -> String {
    let mut key = material_part(key).to_owned();
    if effects.c_axis_override_enabled {
        let effects = effects.sanitised();
        write_axis(
            &mut key,
            effects.c_axis_tilt_deg,
            effects.c_axis_azimuth_deg,
            effects.c_axis_second_azimuth_deg,
        );
    } else if let Some(default) = material_default {
        write_axis(
            &mut key,
            default.axis.tilt_deg(),
            default.axis.azimuth_deg(),
            default.second_turn_deg,
        );
    }
    key
}

/// `effects` with the Crystal Axis choice of `now`: what a trial is scored with when "Re-score
/// Trials" scores it under the axis of the design now. Everything else stays the trial's.
#[must_use]
pub const fn with_axis_of(
    effects: &StoneRenderEffects,
    now: &StoneRenderEffects,
) -> StoneRenderEffects {
    StoneRenderEffects {
        c_axis_override_enabled: now.c_axis_override_enabled,
        c_axis_tilt_deg: now.c_axis_tilt_deg,
        c_axis_azimuth_deg: now.c_axis_azimuth_deg,
        c_axis_second_azimuth_deg: now.c_axis_second_azimuth_deg,
        ..*effects
    }
}

/// Appends the orientation part of a trial key.
fn write_axis(key: &mut String, tilt: f64, azimuth: f64, second: Option<f64>) {
    let _ = write!(key, "{AXIS_MARK}{tilt:.2}/{azimuth:.2}");
    if let Some(second) = second {
        let _ = write!(key, "/{second:.2}");
    }
}

/// The axis part of a trial key (`;caxis=...`), empty when the key names none: what tells a
/// trial that differs only in its orientation from one of another material.
#[must_use]
pub fn axis_part(key: &str) -> &str {
    key.find(AXIS_MARK).map_or("", |at| &key[at..])
}

/// The [`material_key`] part of a [`trial_key`] (the whole key when it names no axis): what the
/// Baseline's figures, which are scored in the Baseline's own orientation, are matched by.
#[must_use]
pub fn material_part(key: &str) -> &str {
    key.find(AXIS_MARK).map_or(key, |at| &key[..at])
}

/// Where the effects part of a trial key starts (see `effects_part`).
const FX_MARK: &str = ";fx=";

/// Where the optics stamp of a trial key starts (see [`trial_key_with_optics`]).
const OPTICS_MARK: &str = ";optics=";

/// The text of `key` from `mark` to the next mark of the key (or its end); empty without `mark`.
fn segment<'a>(key: &'a str, mark: &str) -> &'a str {
    let key = material_part(key);
    let Some(at) = key.find(mark) else {
        return "";
    };
    let rest = &key[at..];
    let end = [FX_MARK, OPTICS_MARK]
        .iter()
        .filter(|other| **other != mark)
        .filter_map(|other| {
            rest[mark.len()..]
                .find(other)
                .map(|found| found + mark.len())
        })
        .min()
        .unwrap_or(rest.len());
    &rest[..end]
}

/// Why the figures of a trial keyed `trial` are not comparable with a design keyed `current`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mismatch {
    /// Another material (its selection text differs).
    Material,
    /// The same material with other inclusion, structure or abrasion effects.
    Effects,
    /// The same custom material, edited in place (or a design that names none, scored at
    /// another refractive index): other optics.
    Optics,
    /// The same material and effects under another Crystal Axis. "Re-score Trials" scores the
    /// trial under the axis of the design now, which clears it.
    Axis,
}

/// The reason two trial keys are not comparable, `None` when they are the same.
///
/// This is the one rule behind the table's grey cells, the detail's note and the re-score
/// offer. The material, the optics and the effects come before the axis.
#[must_use]
pub fn mismatch(trial: &str, current: &str) -> Option<Mismatch> {
    if material_part(trial) == material_part(current) {
        return (axis_part(trial) != axis_part(current)).then_some(Mismatch::Axis);
    }
    let base = |key: &str| {
        let key = material_part(key);
        [FX_MARK, OPTICS_MARK]
            .iter()
            .filter_map(|mark| key.find(*mark))
            .min()
            .unwrap_or(key.len())
    };
    let (trial_base, current_base) = (
        &material_part(trial)[..base(trial)],
        &material_part(current)[..base(current)],
    );
    Some(if trial_base != current_base {
        Mismatch::Material
    } else if segment(trial, OPTICS_MARK) != segment(current, OPTICS_MARK) {
        Mismatch::Optics
    } else {
        Mismatch::Effects
    })
}
