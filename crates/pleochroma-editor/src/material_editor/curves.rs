//! The Gem Material Editor's Per-Axis Curves section: the curves of the rays of a
//! non-isotropic material, typed as Sellmeier or Cauchy coefficients.
//!
//! The state of a dialog is a [`CurvesForm`]: the Simple | Curves mode, the model kind of
//! each curve and its coefficient texts.
//!
//! The coefficient fields, their readout and the validation are the Dispersion section's own
//! ([`super::dispersion`]): a curve typed here is accepted exactly when the same text would be
//! accepted there. [`CurvesForm::resolve`] turns the form into the per-axis dispersion a save
//! stores, [`seeded`] is the Cauchy fit the section starts a curve from when Curves is switched
//! on, [`readout_line`] is the readout under the fields and [`set_save_blocker`] turns an
//! unusable curve into the Save blocker. The labels are constants here, so every front end
//! draws the same texts; each dialog hands the data to Slint through its own glue.

use pleochroma::optics::{dispersion::DispersionModel, materials::OpticalCharacter};
use pleochroma_cut_core::{
    material::{PerAxisDispersion, per_axis_dispersion_from_json, per_axis_dispersion_to_json},
    native::dispersion_model_from_json,
};

use crate::material_editor::{
    dispersion::{FIELD_COUNT, ModelKind, Readout, cauchy_seed_texts, prefill_for},
    form::{Keep, MaterialForm, is_biaxial, optical_character_from_index},
    optics::{SaveBlocker, SaveBlockers},
};

/// How many curves the section holds: the extraordinary ray (uniaxial) or alpha, then gamma
/// (biaxial).
pub const CURVES: usize = 2;

/// The names of the two rays a biaxial material can describe, in the "Curve For" combo's
/// order: the alpha ray (lowest index) and the gamma ray (highest index).
pub const CURVE_FOR_LABELS: [&str; 2] = ["Alpha Ray (Lowest Index)", "Gamma Ray (Highest Index)"];

/// The one ray a uniaxial material's curve describes, drawn in place of the "Curve For" combo.
pub const EXTRAORDINARY_RAY: &str = "Extraordinary Ray";

/// The sentence a biaxial material shows while one of its two curves cannot be used.
pub const BIAXIAL_NOTE: &str =
    "A biaxial stone needs both the alpha and the gamma curve. Pick the other one with Curve For.";

/// What the section holds right now, in the shape Save needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurvesForm {
    /// The Curves mode is on (the Simple mode stores no curve).
    pub on: bool,
    /// The model-combo index of each curve.
    pub kinds: [i32; CURVES],
    /// The coefficient field texts of each curve, [`FIELD_COUNT`] each.
    pub texts: [Vec<String>; CURVES],
}

impl Default for CurvesForm {
    fn default() -> Self {
        Self {
            on: false,
            kinds: [ModelKind::Cauchy.index(); CURVES],
            texts: [
                vec![String::new(); FIELD_COUNT],
                vec![String::new(); FIELD_COUNT],
            ],
        }
    }
}

/// The model of one curve from its combo index and field texts, or `None` when the fields do
/// not make a usable model (the Dispersion section's own checks).
#[must_use]
pub fn curve_model(kind: i32, texts: &[String]) -> Option<DispersionModel> {
    let kind = ModelKind::from_index(kind)?;
    let readout = Readout::new(kind, texts);
    if !readout.valid {
        return None;
    }
    dispersion_model_from_json(&readout.model_json)
}

impl CurvesForm {
    /// The section as a stored row opens it: the Curves mode on the stored curves, or the
    /// Simple mode for a row with none (or text that reads as none).
    #[must_use]
    pub fn from_stored(text: Option<&str>) -> Self {
        let Some(curves) = text.and_then(per_axis_dispersion_from_json) else {
            return Self::default();
        };
        let models = match curves {
            PerAxisDispersion::Uniaxial(e) => vec![e],
            PerAxisDispersion::Biaxial([alpha, gamma]) => vec![alpha, gamma],
        };
        let mut form = Self {
            on: true,
            ..Self::default()
        };
        for (slot, stored_model) in models.iter().enumerate() {
            let prefill = prefill_for(Some(stored_model));
            form.kinds[slot] = prefill.kind;
            form.texts[slot] = prefill.texts;
        }
        form
    }

    /// The form from the raw values of a dialog's controls (`mode`: 0 Simple, 1 Curves;
    /// `kind_indices`: one per curve; `texts`: [`FIELD_COUNT`] per curve, curve 0 first).
    /// Missing entries read as the default.
    #[must_use]
    pub fn from_raw(mode: i32, kind_indices: &[i32], texts: &[String]) -> Self {
        let mut form = Self {
            on: mode == 1,
            ..Self::default()
        };
        for slot in 0..CURVES {
            if let Some(kind) = kind_indices.get(slot) {
                form.kinds[slot] = *kind;
            }
            form.texts[slot] = (0..FIELD_COUNT)
                .map(|i| {
                    texts
                        .get(slot * FIELD_COUNT + i)
                        .cloned()
                        .unwrap_or_default()
                })
                .collect();
        }
        form
    }

    /// This form with every curve holding [`FIELD_COUNT`] texts, the shape
    /// [`Self::from_raw`] reads from a dialog's controls.
    fn padded(mut self) -> Self {
        for texts in &mut self.texts {
            texts.resize(FIELD_COUNT, String::new());
        }
        self
    }

    /// The curves a material of `character` stores, or `None` for the Simple mode and for an
    /// isotropic material (it has one ray).
    ///
    /// # Errors
    ///
    /// The sentence for the toast when a curve the character needs is not a usable model.
    pub fn resolve(
        &self,
        character: OpticalCharacter,
    ) -> Result<Option<PerAxisDispersion>, String> {
        let curve = |slot: usize, name: &str| {
            curve_model(self.kinds[slot], &self.texts[slot]).ok_or_else(|| {
                format!(
                    "The {name} curve cannot be used. Check the Per-Axis Curves section and try again."
                )
            })
        };
        if !self.on {
            return Ok(None);
        }
        match character {
            OpticalCharacter::Isotropic => Ok(None),
            OpticalCharacter::UniaxialPositive | OpticalCharacter::UniaxialNegative => {
                curve(0, "extraordinary-ray").map(|e| Some(PerAxisDispersion::Uniaxial(e)))
            }
            OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative => {
                let alpha = curve(0, "alpha-ray")?;
                let gamma = curve(1, "gamma-ray")?;
                Ok(Some(PerAxisDispersion::Biaxial([alpha, gamma])))
            }
        }
    }
}

/// What a save does with the curves column of a dialog opened on the column `stored`, whose
/// controls hold `now` for a material of `character`.
///
/// A section still as [`CurvesForm::from_stored`] filled it, or left in the Simple mode it
/// opened in, keeps the stored text byte for byte, also text this build cannot read. Curves
/// that do not fit a changed optical character are resolved from the controls instead, as an
/// edited section is.
#[must_use]
pub fn curves_keep(
    now: CurvesForm,
    stored: Option<&str>,
    character: OpticalCharacter,
) -> Keep<CurvesForm> {
    let opened = CurvesForm::from_stored(stored);
    let untouched = now.clone().padded() == opened.clone().padded() || (!now.on && !opened.on);
    let fits = match stored.and_then(per_axis_dispersion_from_json) {
        None => true,
        Some(PerAxisDispersion::Uniaxial(_)) => matches!(
            character,
            OpticalCharacter::UniaxialPositive | OpticalCharacter::UniaxialNegative
        ),
        Some(PerAxisDispersion::Biaxial(_)) => matches!(
            character,
            OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative
        ),
    };
    if untouched && fits {
        Keep::Stored
    } else {
        Keep::Set(now)
    }
}

/// The Cauchy fit the section starts a curve from when Curves is switched on, from the
/// dialog's own numbers.
///
/// The main index plus the birefringence seeds the extraordinary ray of a uniaxial material,
/// and the alpha ray (`n - delta`) and the gamma ray (`n - delta + birefringence`) of a
/// biaxial one, at the dialog's dispersion. Curve 1 of a uniaxial material is left blank.
#[must_use]
pub fn seeded(form: &MaterialForm) -> CurvesForm {
    let biaxial =
        optical_character_from_index(form.optical_character_index).is_some_and(is_biaxial);
    let seed = |index: f32| {
        let mut texts = cauchy_seed_texts(index, form.dispersion);
        texts.resize(FIELD_COUNT, String::new());
        texts
    };
    let alpha = form.refractive_index - form.biaxial_delta_beta_alpha;
    let first = if biaxial {
        alpha
    } else {
        form.refractive_index + form.birefringence
    };
    let mut texts = [
        vec![String::new(); FIELD_COUNT],
        vec![String::new(); FIELD_COUNT],
    ];
    texts[0] = seed(first);
    if biaxial {
        texts[1] = seed(alpha + form.birefringence);
    }
    CurvesForm {
        on: true,
        kinds: [ModelKind::Cauchy.index(); CURVES],
        texts,
    }
}

/// Each ray of the stored curves `text` in its own stored form, the first ray first; none for
/// text that reads as no curve.
fn rays(text: &str) -> Vec<Option<String>> {
    let models = match per_axis_dispersion_from_json(text) {
        None => Vec::new(),
        Some(PerAxisDispersion::Uniaxial(e)) => vec![e],
        Some(PerAxisDispersion::Biaxial([alpha, gamma])) => vec![alpha, gamma],
    };
    models
        .into_iter()
        .map(|model| per_axis_dispersion_to_json(&PerAxisDispersion::Uniaxial(model)))
        .collect()
}

/// Whether the curves a save writes hold a ray the cutter changed.
///
/// A ray counts when it is neither the one its fields were last filled with (`filled`) nor
/// the one the stored record held (`stored`). Only the rays `written` holds are compared: a
/// uniaxial material writes one, a biaxial one both.
pub(crate) fn any_ray_changed(written: &str, filled: &CurvesForm, stored: Option<&str>) -> bool {
    let stored_in_fields = CurvesForm::from_stored(stored);
    let stored = stored.map_or_else(Vec::new, rays);
    rays(written).iter().enumerate().any(|(slot, ray)| {
        let in_fields = |curves: &CurvesForm| {
            curve_model(curves.kinds[slot], &curves.texts[slot])
                .and_then(|model| per_axis_dispersion_to_json(&PerAxisDispersion::Uniaxial(model)))
        };
        stored.get(slot) != Some(ray)
            && in_fields(filled) != *ray
            && in_fields(&stored_in_fields) != *ray
    })
}

/// The readout line under a curve's fields: `nd {n_d}   ΔnF−C {delta}   Abbe Number {abbe}`,
/// from the curve's [`Readout`].
///
/// A combo index outside the model combo reads as Cauchy, as the desktop's live view does,
/// and an unusable curve shows the Readout's em dashes.
#[must_use]
pub fn readout_line(kind: i32, texts: &[String]) -> String {
    let kind = ModelKind::from_index(kind).unwrap_or(ModelKind::Cauchy);
    let readout = Readout::new(kind, texts);
    format!(
        "nd {}   \u{394}nF\u{2212}C {}   Abbe Number {}",
        readout.n_d, readout.delta, readout.abbe
    )
}

/// Sets [`SaveBlocker::CurvesUnusable`] on `blockers` for a dialog whose optical-character
/// combo shows `character_index`.
///
/// The `Err` sentence [`CurvesForm::resolve`] gives for a curve the character needs turns the
/// blocker on, and an `Ok` turns it off. [`Keep::Stored`] keeps the stored curves, which
/// never block.
pub fn set_save_blocker(
    keep: &Keep<CurvesForm>,
    character_index: i32,
    blockers: &mut SaveBlockers,
) {
    let character =
        optical_character_from_index(character_index).unwrap_or(OpticalCharacter::Isotropic);
    let unusable = match keep {
        Keep::Stored => false,
        Keep::Set(form) => form.resolve(character).is_err(),
    };
    blockers.set(SaveBlocker::CurvesUnusable, unusable);
}

#[cfg(test)]
mod tests;
