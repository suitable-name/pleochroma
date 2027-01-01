//! The Stone tab's Play-of-Color card (titled Schiller for labradorite): the rules shared
//! by the desktop and the browser.
//!
//! [`StructureControls`] is what the card's controls hold, and [`controls_for`],
//! [`effects_from_controls`], [`default_controls_for`], [`structure_edited`] and [`reseed`]
//! convert between the controls and the design's [`StructureEffects`]. [`pattern_index`],
//! [`pattern_from_index`], [`PATTERN_LABELS`] and the ranges name the card's choices and
//! limits. [`title_for`], [`OWN_STRUCTURE_TEXT`], [`has_own_structure`], [`card_shown`] and
//! [`ray_traced_note`] are the card's title, its read-only line for a custom material that
//! carries its own structure, whether it is offered, and the note shown while the view is
//! the Ray-Traced one.
//!
//! The seed lives in a control (as decimal text) so a Reseed and a commit share one path:
//! the commit reads the controls, whatever the design still holds. There is no clock: a
//! new card starts at `DEFAULT_SEED` and a Reseed draws the next seed from the current
//! one.

use pleochroma::optics::{
    inclusions::bragg::{
        DEFAULT_SEED, StructureKind, StructurePattern, StructureSpec, structure_kind,
    },
    materials::GemMaterial,
};
use pleochroma_cut_core::{StoneRenderEffects, StructureEffects};

/// The card's pattern labels, in its control order: index 0 Pinfire, 1 Harlequin, 2 Broad
/// Flash.
pub const PATTERN_LABELS: [&str; 3] = ["Pinfire", "Harlequin", "Broad Flash"];

/// The range of the patch size control, in model units.
pub const SIZE_RANGE: (f32, f32) = (0.01, 5.0);

/// The range of the two color range sliders, in nanometres.
pub const COLOR_RANGE_NM: (f32, f32) = (350.0, 900.0);

/// The step of the two color range sliders, in nanometres.
pub const COLOR_RANGE_STEP_NM: f32 = 5.0;

/// The range of the purity control.
pub const PURITY_RANGE: (f32, f32) = (0.01, 0.3);

/// The range of the coverage control.
pub const COVERAGE_RANGE: (f32, f32) = (0.0, 1.0);

/// The read-only line the card shows for a custom material's own structure.
pub const OWN_STRUCTURE_TEXT: &str = "Material's Own Play-of-Color";

/// What the Play-of-Color card's controls hold.
#[derive(Debug, Clone, PartialEq)]
pub struct StructureControls {
    /// Whether the structure is switched on.
    pub on: bool,
    /// 0 Pinfire, 1 Harlequin, 2 Broad Flash.
    pub pattern: i32,
    /// Whether the patch size follows the pattern's own cell size.
    pub size_auto: bool,
    /// The patch size in model units while `size_auto` is off.
    pub size: f32,
    /// The shortest normal-incidence Bragg wavelength, nanometres.
    pub low_nm: f32,
    /// The longest normal-incidence Bragg wavelength, nanometres.
    pub high_nm: f32,
    /// The relative bandwidth ("Color Purity").
    pub purity: f32,
    /// The fraction of domains that reflect ("Coverage").
    pub coverage: f32,
    /// The seed as decimal digits.
    pub seed: String,
}

impl Default for StructureControls {
    fn default() -> Self {
        Self {
            on: false,
            pattern: 1,
            size_auto: true,
            size: 0.2,
            low_nm: 440.0,
            high_nm: 680.0,
            purity: 0.05,
            coverage: 0.8,
            seed: DEFAULT_SEED.to_string(),
        }
    }
}

/// Whether `name` is a custom material's: not exactly a built-in's (`by_name` also matches a
/// built-in name inside a longer one, which would hide a custom material that starts with
/// one).
#[must_use]
pub fn is_custom_name(name: &str) -> bool {
    !GemMaterial::all_materials()
        .iter()
        .any(|built_in| built_in.name.eq_ignore_ascii_case(name))
}

/// A design value at the `f32` precision the controls use.
#[must_use]
pub fn narrow(value: f64) -> f32 {
    pleochroma::cast::f64_to_f32(value)
}

/// A value read off an `f32` control, rounded to six decimals like the design's stored
/// values.
fn round6(value: f32) -> f64 {
    (f64::from(value) * 1e6).round() / 1e6
}

/// The design value for a control reading `control`: `base` when the control holds exactly
/// `base` at `f32` precision, else the control's value rounded to six decimals.
#[must_use]
pub fn keep_or(base: Option<f64>, control: f32) -> f64 {
    match base {
        Some(base) if narrow(base).to_bits() == control.to_bits() => base,
        _ => round6(control),
    }
}

/// The control index of a pattern.
#[must_use]
pub const fn pattern_index(pattern: StructurePattern) -> i32 {
    match pattern {
        StructurePattern::Pinfire => 0,
        StructurePattern::Harlequin => 1,
        StructurePattern::BroadFlash => 2,
    }
}

/// The pattern of a control index (anything unknown is Harlequin).
#[must_use]
pub const fn pattern_from_index(index: i32) -> StructurePattern {
    match index {
        0 => StructurePattern::Pinfire,
        2 => StructurePattern::BroadFlash,
        _ => StructurePattern::Harlequin,
    }
}

/// The card's title for `material_name`: Schiller for labradorite, Play-of-Color otherwise.
#[must_use]
pub fn title_for(material_name: &str) -> &'static str {
    match structure_kind(material_name) {
        Some(StructureKind::Labradorite) => "Schiller",
        _ => "Play-of-Color",
    }
}

/// Whether `material` is a custom material that carries a play-of-color structure of its own.
///
/// Such a structure is authored in the Material Editor with a kind it imitates. A built-in
/// gets its structure from the design's choice instead.
#[must_use]
pub fn has_own_structure(material: &GemMaterial) -> bool {
    is_custom_name(&material.name)
        && material
            .inclusions
            .as_ref()
            .is_some_and(|set| set.structure().is_some())
}

/// Whether the card is offered for `material_name` with `effects`.
///
/// It is offered for a built-in material that carries a structure, or a design whose
/// structure choice is switched on (so a saved choice stays editable). A custom material's
/// own structure is the card's separate read-only line ([`has_own_structure`]).
#[must_use]
pub fn card_shown(material_name: &str, effects: &StoneRenderEffects) -> bool {
    structure_kind(material_name).is_some() || effects.structure.is_some()
}

/// The controls that show `effects`: switched off for `None`, else every value of the choice.
#[must_use]
pub fn controls_for(effects: Option<&StructureEffects>) -> StructureControls {
    let Some(effects) = effects else {
        return StructureControls::default();
    };
    StructureControls {
        on: true,
        pattern: pattern_index(effects.pattern),
        size_auto: effects.size.is_none(),
        size: effects
            .size
            .map_or_else(|| effects.pattern.cell_size(), narrow),
        low_nm: narrow(effects.color_low_nm),
        high_nm: narrow(effects.color_high_nm),
        purity: narrow(effects.purity),
        coverage: narrow(effects.coverage),
        seed: effects.seed.to_string(),
    }
}

/// The controls switched on with `material_name`'s own default choice, or `None` for a
/// material without a structure.
#[must_use]
pub fn default_controls_for(material_name: &str) -> Option<StructureControls> {
    let spec = StructureSpec::default_for(material_name)?;
    Some(controls_for(Some(&StructureEffects::from_spec(&spec))))
}

/// The design's choice the controls stand for: `None` while switched off, else the choice
/// with the design's own values kept where the controls still hold them.
#[must_use]
pub fn effects_from_controls(
    controls: &StructureControls,
    base: Option<&StructureEffects>,
) -> Option<StructureEffects> {
    if !controls.on {
        return None;
    }
    let seed = controls
        .seed
        .trim()
        .parse::<u32>()
        .ok()
        .or_else(|| base.map(|b| b.seed))
        .unwrap_or(DEFAULT_SEED);
    Some(
        StructureEffects {
            pattern: pattern_from_index(controls.pattern),
            seed,
            size: (!controls.size_auto).then(|| keep_or(base.and_then(|b| b.size), controls.size)),
            color_low_nm: keep_or(base.map(|b| b.color_low_nm), controls.low_nm),
            color_high_nm: keep_or(base.map(|b| b.color_high_nm), controls.high_nm),
            purity: keep_or(base.map(|b| b.purity), controls.purity),
            coverage: keep_or(base.map(|b| b.coverage), controls.coverage),
        }
        .sanitised(),
    )
}

/// The controls after a change from `before` to `now` for `material_name`.
///
/// Switching the card on starts from the material's own default choice
/// ([`default_controls_for`]), so a stale pattern or range left from another material never
/// shows; any other change keeps `now` as read, and so does a material without a default.
#[must_use]
pub fn structure_edited(
    before: &StructureControls,
    now: StructureControls,
    material_name: &str,
) -> StructureControls {
    if now.on
        && !before.on
        && let Some(defaults) = default_controls_for(material_name)
    {
        return defaults;
    }
    now
}

/// `controls` with a new seed (the Reseed button): the next seed drawn from the current one,
/// every other value kept.
pub fn reseed(controls: &mut StructureControls) {
    let current = controls.seed.trim().parse::<u32>().unwrap_or(DEFAULT_SEED);
    controls.seed = StructureEffects::reseeded(current).to_string();
}

/// The note shown under the card while the view is the Ray-Traced one, which does not draw
/// it: "Ray-Traced ignores {title}. Switch to Path-Traced to see it."
#[must_use]
pub fn ray_traced_note(title: &str) -> String {
    format!("Ray-Traced ignores {title}. Switch to Path-Traced to see it.")
}

#[cfg(test)]
mod tests;
