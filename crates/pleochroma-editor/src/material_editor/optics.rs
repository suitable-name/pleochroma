//! The material editor's optics validity check, its Save-blocking reasons and the Simple-mode
//! hint condition, shared by both dialogs.
//!
//! [`optics_problem`] gives the sentence for a contradictory crystal-character and
//! birefringence combination, [`index_problem`] the one for an index the dispersion curve
//! cannot have, and [`optics_message`] the dialog's choice between them. [`save_blocked_reason`]
//! gives the reason Save is unavailable from the stable checks a dialog keeps as
//! [`SaveBlockers`], in the dialog's own order; the checks of live state (a running
//! calculation, a draft error, an optics problem) are the caller's.

use crate::{
    material::{custom_material_name_problem, is_reserved_material_label},
    material_editor::form::{MaterialForm, SYSTEM_NOT_RECORDED},
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::material::biaxial_character_from_deltas;

/// Why a refractive index and a dispersion cannot be saved together, `None` when they can: the
/// curve the renderer builds from them must have exactly this index.
#[must_use]
pub fn index_problem(refractive_index: f32, dispersion: f32) -> Option<&'static str> {
    if !refractive_index.is_finite() || !dispersion.is_finite() || dispersion < 0.0 {
        return Some(
            "The refractive index and the dispersion must be numbers, the dispersion not below 0.",
        );
    }
    if refractive_index <= 1.0 {
        return Some("The refractive index must be above 1.");
    }
    let curve =
        GemMaterial::new_custom("", refractive_index, dispersion, 0.0, [0.0; 3]).dispersion;
    let raised = (curve.n_d() - refractive_index).abs() > 0.0001;
    (raised || curve.validate().is_err()).then_some(
        "This refractive index is too low for this dispersion. Raise the refractive index or \
         lower the dispersion.",
    )
}

/// The sentence a dialog shows for its optics: [`index_problem`] first, for a form without
/// coefficients (`simple`), then [`optics_problem`]. `None` when they are valid.
#[must_use]
pub fn optics_message(
    simple: bool,
    refractive_index: f32,
    dispersion: f32,
    character_index: i32,
    birefringence: f32,
    delta_beta_alpha: f32,
) -> Option<&'static str> {
    simple
        .then(|| index_problem(refractive_index, dispersion))
        .flatten()
        .or_else(|| optics_problem(character_index, birefringence, delta_beta_alpha))
}

/// Why `character_index`'s optical character and the two typed numbers contradict each other,
/// as the dialog's sentence; `None` when they are valid.
///
/// Indices follow the material editor's optical-character combo: 0 Isotropic, 1 Uniaxial(+),
/// 2 Uniaxial(-), 3 Biaxial(+), 4 Biaxial(-). Isotropic needs zero birefringence; a uniaxial
/// sign must match the sign of the birefringence; biaxial needs positive birefringence and a
/// delta above zero and at most the birefringence.
#[must_use]
pub fn optics_problem(
    character_index: i32,
    birefringence: f32,
    delta_beta_alpha: f32,
) -> Option<&'static str> {
    match character_index {
        0 if birefringence.abs() < 0.0001 => None,
        0 => Some("Isotropic requires zero birefringence (\u{394}n = 0)."),
        1 if birefringence > 0.0001 => None,
        1 => Some("Uniaxial (+) requires positive birefringence (\u{394}n > 0)."),
        2 if birefringence < -0.0001 => None,
        2 => Some("Uniaxial (\u{2212}) requires negative birefringence (\u{394}n < 0)."),
        _ if birefringence <= 0.0001 => {
            Some("Biaxial requires positive birefringence (\u{394}n > 0).")
        }
        _ if biaxial_character_from_deltas(
            f64::from(delta_beta_alpha),
            f64::from(birefringence),
        )
        .is_some() =>
        {
            None
        }
        _ => Some(
            "n\u{03b2} \u{2212} n\u{03b1} must be above 0 and at most the birefringence. \
             If it is 0, the stone has one optic axis: choose Uniaxial (+).",
        ),
    }
}

/// Why a specific gravity cannot be saved, for a dialog that draws its field.
pub const SPECIFIC_GRAVITY_SENTENCE: &str =
    "The specific gravity must be a number above 0 and up to 30.";

/// Why Save is unavailable for one of the dialog's stable checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveBlocker {
    /// The Color Pattern window is still open.
    PatternWindowOpen,
    /// The Per-Axis Curves section holds a curve that cannot be used.
    CurvesUnusable,
    /// The Play-of-Color section's longest color is shorter than its shortest.
    StructureRangeInverted,
    /// The refractive-index coefficients cannot be used.
    CoefficientsUnusable,
}

/// The name the dialog holds and the stable checks that block Save.
///
/// The blockers are a list rather than one flag per reason, and `set` keeps each blocker on
/// or off, so the dialog can push every check it holds and [`save_blocked_reason`] answers in
/// the dialog's order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveBlockers {
    /// The material's name as typed.
    pub name: String,
    on: Vec<SaveBlocker>,
}

impl SaveBlockers {
    /// Sets `blocker` on or off.
    pub fn set(&mut self, blocker: SaveBlocker, on: bool) {
        let present = self.on.contains(&blocker);
        if on && !present {
            self.on.push(blocker);
        } else if !on && present {
            self.on.retain(|&entry| entry != blocker);
        }
    }

    /// Whether `blocker` is set.
    #[must_use]
    pub fn has(&self, blocker: SaveBlocker) -> bool {
        self.on.contains(&blocker)
    }
}

/// The sentence why Save is unavailable from `blockers`, or `None` when they allow it.
///
/// The reasons come in the dialog's order: the open pattern window first, then the name
/// (blank, a reserved entry of the material list, or otherwise refused by
/// [`custom_material_name_problem`]: a built-in's name), then the per-axis curves, the
/// Play-of-Color range and the refractive-index coefficients.
#[must_use]
pub fn save_blocked_reason(blockers: &SaveBlockers) -> Option<&'static str> {
    if blockers.has(SaveBlocker::PatternWindowOpen) {
        return Some("Close the Color Pattern window first.");
    }
    if blockers.name.trim().is_empty() {
        return Some("Give the material a name first.");
    }
    if is_reserved_material_label(blockers.name.trim()) {
        return Some("This name is reserved. Pick another name.");
    }
    if custom_material_name_problem(&blockers.name).is_some() {
        return Some("This is the name of a built-in material. Pick another name.");
    }
    if blockers.has(SaveBlocker::CurvesUnusable) {
        return Some(
            "The per-axis curves cannot be used yet. The Per-Axis Curves section says why.",
        );
    }
    if blockers.has(SaveBlocker::StructureRangeInverted) {
        return Some(
            "The Play-of-Color section needs its longest color to be at least its shortest.",
        );
    }
    if blockers.has(SaveBlocker::CoefficientsUnusable) {
        return Some(
            "The refractive-index coefficients cannot be used yet. The section above says why.",
        );
    }
    None
}

/// Whether the form holds a setting that Simple mode hides off its default: a birefringence,
/// a recorded crystal system or an optical character other than Isotropic.
#[must_use]
pub fn advanced_in_use(form: &MaterialForm) -> bool {
    form.birefringence.abs() > 0.0001
        || form.crystal_system_index != SYSTEM_NOT_RECORDED
        || form.optical_character_index != 0
}
