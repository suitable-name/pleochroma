//! The numbers a library row is built from, and the ones its design-file snapshot writes.
//!
//! A row can hold numbers no material can have. [`LibraryMaterial::resolve`] replaces them once;
//! the material is built from what is left, and the snapshot writes the same, so a saved design
//! opens to the stone the library shows.

use super::{
    super::{ColorMode, CustomBuild, PerAxisDispersion, custom_base},
    LibraryMaterial, biaxial_character_from_deltas, crystal_system_from_name,
    optical_character_from_name,
};
use crate::native::{
    CustomMaterialSnapshot, dispersion_dto_from_json, dispersion_model_dto,
    dispersion_model_from_json,
};
use pleochroma::optics::{
    dispersion::DispersionModel,
    materials::{GemMaterial, MaterialProblem},
};

/// The numbers of a row that can be replaced.
pub(super) struct HeldNumbers {
    /// The stored dispersion model, or the curve that replaced an unusable one. `None` builds
    /// from the typed index and dispersion.
    curve: Option<DispersionModel>,
    /// Whether `curve` replaces what the row stores.
    curve_replaced: bool,
    /// The birefringence, zero when the typed one cannot be held.
    birefringence: f32,
    /// The per-axis curves, `None` when the stored ones cannot be held.
    pub(super) per_axis: Option<PerAxisDispersion>,
}

impl HeldNumbers {
    fn replace_curve(&mut self) {
        self.curve = Some(GemMaterial::diamond().dispersion);
        self.curve_replaced = true;
    }
}

/// `value`, or zero when it is not finite or is negative.
const fn non_negative_or_zero(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// `value`, or zero when it is not finite.
const fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// Whether `validate` refuses `material` for its refractive indices.
fn has_bad_indices(material: &GemMaterial) -> bool {
    matches!(
        material.validate(),
        Err(MaterialProblem::Birefringence | MaterialProblem::PrincipalIndices)
    )
}

/// Whether the dispersion curve of `material` fails without any offset or per-axis curve.
fn has_bad_base_curve(material: &GemMaterial) -> bool {
    has_bad_indices(&GemMaterial {
        birefringence_delta: 0.0,
        biaxial_delta_beta_alpha: None,
        uniaxial_extraordinary_dispersion: None,
        biaxial_principal_dispersion: None,
        ..material.clone()
    })
}

impl LibraryMaterial<'_> {
    /// Whether the typed refractive index and dispersion make a curve.
    ///
    /// `GemMaterial::new_custom` floors the index at 1 and turns a missing one into 1, so the
    /// typed index is checked itself as well as the curve.
    fn typed_curve_is_usable(&self) -> bool {
        self.refractive_index.is_finite()
            && self.refractive_index > 1.0
            && GemMaterial::new_custom(
                self.name,
                self.refractive_index,
                non_negative_or_zero(self.dispersion),
                0.0,
                [0.0; 3],
            )
            .dispersion
            .validate()
            .is_ok()
    }

    /// The row's numbers made safe, before the check over the whole band.
    fn safe_numbers(&self) -> HeldNumbers {
        let mut held = HeldNumbers {
            curve: self
                .dispersion_model_json
                .and_then(dispersion_model_from_json),
            curve_replaced: false,
            birefringence: finite_or_zero(self.birefringence),
            per_axis: self.per_axis_dispersion(),
        };
        if held.curve.is_none() && !self.typed_curve_is_usable() {
            tracing::warn!(
                name = self.name,
                "a library row's refractive index and dispersion are not usable; \
                 the curve of Diamond is used"
            );
            held.replace_curve();
        }
        held
    }

    /// The stored beta-alpha offset, when the optic-sign rule accepts it for `birefringence`.
    fn held_delta(&self, birefringence: f32) -> Option<f32> {
        self.biaxial_delta_beta_alpha.filter(|&delta| {
            biaxial_character_from_deltas(f64::from(delta), f64::from(birefringence)).is_some()
        })
    }

    /// The material of the row with the numbers `held`.
    fn build_from(&self, held: &HeldNumbers) -> GemMaterial {
        let base = custom_base(
            self.name,
            held.curve,
            self.refractive_index,
            non_negative_or_zero(self.dispersion),
            held.birefringence,
            self.absorption_rgb.map(non_negative_or_zero),
        );
        // A name that parses wins; without one, the stored delta is evidence of a biaxial
        // material and the optic-sign rule picks which of the two. The rule reads the safe
        // `f32` values, widened.
        let named = self.optical_character.and_then(optical_character_from_name);
        let from_delta = || {
            self.biaxial_delta_beta_alpha.and_then(|delta| {
                biaxial_character_from_deltas(f64::from(delta), f64::from(held.birefringence))
            })
        };
        // The stored delta is passed on only when the optic-sign rule accepts it, as a design
        // file's snapshot passes its own (`gem_material_from_custom_snapshot`). Where the two
        // sources still differ, this adapter keeps the row's reading: an active physics recipe
        // is the color mode's own test (the file's also knows an edited top-level color), and
        // the bands are read by the all-rows-usable rule.
        let physics = self
            .color_recipe_json
            .and_then(ColorMode::from_json)
            .filter(ColorMode::is_physics);
        CustomBuild {
            base,
            crystal_system: self.crystal_system.and_then(crystal_system_from_name),
            optical_character: named.or_else(from_delta),
            biaxial_delta: self.held_delta(held.birefringence),
            physics_tensor: physics.map(|mode| mode.resolve_tensor()),
            ray_bands: self.absorption_ray_bands(),
            bands: self.absorption_bands(),
            orientation: self.default_orientation(),
            per_axis: held.per_axis,
            families: self.inclusion_families(),
            structure: self.custom_structure(),
        }
        .build()
    }

    /// The numbers the row is built from, and the material they give.
    ///
    /// A principal index below 1 (or out of order) anywhere in the band is repaired in three
    /// steps that each stop once the material is sound, and the material is built again after
    /// each:
    ///
    /// 1. a base curve that fails on its own, with no offset and no per-axis curve, gives way
    ///    to the curve of Diamond;
    /// 2. stored per-axis curves that fail are dropped, so the constant offsets apply;
    /// 3. a birefringence that fails on the sound base curve reads as zero, and with it the
    ///    beta-alpha offset, which the optic-sign rule then rejects.
    ///
    /// The result of these steps is then checked whole (`finalize`).
    pub(super) fn resolve(&self) -> (HeldNumbers, GemMaterial) {
        let mut held = self.safe_numbers();
        let mut material = self.build_from(&held);
        if has_bad_indices(&material) && has_bad_base_curve(&material) {
            tracing::warn!(
                name = self.name,
                "a library row's dispersion curve is not physical over the whole band; \
                 the curve of Diamond is used"
            );
            held.replace_curve();
            material = self.build_from(&held);
        }
        let per_axis = material.uniaxial_extraordinary_dispersion.is_some()
            || material.biaxial_principal_dispersion.is_some();
        if per_axis && has_bad_indices(&material) {
            tracing::warn!(
                name = self.name,
                "a library row's per-axis curves are not physical; they are dropped"
            );
            held.per_axis = None;
            material = self.build_from(&held);
        }
        if has_bad_indices(&material) {
            tracing::warn!(
                name = self.name,
                "a library row's birefringence puts a principal index below 1; zero is used"
            );
            held.birefringence = 0.0;
            material = self.build_from(&held);
        }
        let (held, material, _) = self.finalize(held, material);
        (held, material)
    }

    /// The last check of what [`Self::resolve`] hands out.
    ///
    /// A `material` that passes `GemMaterial::validate` is returned as it is. Any other one is
    /// rejected: the row then reads with the curve of Diamond, no offset and no per-axis curve,
    /// and `held` says the same, so the snapshot writes what renders. The third value is the
    /// problem that caused the rejection.
    pub(super) fn finalize(
        &self,
        mut held: HeldNumbers,
        material: GemMaterial,
    ) -> (HeldNumbers, GemMaterial, Option<MaterialProblem>) {
        let Err(problem) = material.validate() else {
            return (held, material, None);
        };
        tracing::error!(
            name = self.name,
            %problem,
            "a library row's repaired material does not validate; the curve of Diamond is used"
        );
        held.replace_curve();
        held.birefringence = 0.0;
        held.per_axis = None;
        let mut fallback = self.build_from(&held);
        if fallback.validate().is_err() {
            // Something beside the numbers is at fault: the plain curve alone.
            fallback = custom_base(
                self.name,
                held.curve,
                self.refractive_index,
                0.0,
                0.0,
                [0.0; 3],
            );
        }
        (held, fallback, Some(problem))
    }

    /// A snapshot with the row's optics and color numbers: as typed where they are sound, and as
    /// the material holds them where `held` replaced them, so the file passes
    /// `check_custom_snapshot` and opens to the same stone.
    pub(super) fn snapshot_numbers(&self, held: &HeldNumbers) -> CustomMaterialSnapshot {
        let typed_index = self.refractive_index;
        let typed_dispersion = self.dispersion;
        // A stored or replacing curve carries its own index and dispersion, which stand in for
        // typed ones that are unusable or replaced.
        let (index, dispersion) = held.curve.map_or_else(
            || (typed_index, non_negative_or_zero(typed_dispersion)),
            |curve| {
                let index_is_sound =
                    !held.curve_replaced && typed_index.is_finite() && typed_index >= 1.0;
                let dispersion_is_sound =
                    !held.curve_replaced && typed_dispersion.is_finite() && typed_dispersion >= 0.0;
                (
                    if index_is_sound {
                        typed_index
                    } else {
                        curve.n_d()
                    },
                    if dispersion_is_sound {
                        typed_dispersion
                    } else {
                        curve.delta_f_c()
                    },
                )
            },
        );
        let model = if held.curve_replaced {
            held.curve.as_ref().map(dispersion_model_dto)
        } else {
            self.dispersion_model_json
                .and_then(dispersion_dto_from_json)
        };
        CustomMaterialSnapshot::new(
            f64::from(index),
            f64::from(dispersion),
            f64::from(held.birefringence),
            // A specific gravity of zero or less (or not a number) is not a recorded one.
            self.specific_gravity
                .filter(|sg| sg.is_finite() && *sg > 0.0)
                .map(f64::from),
            self.crystal_system.unwrap_or_default(),
            self.optical_character.unwrap_or_default(),
        )
        .with_biaxial_delta(self.held_delta(held.birefringence).map(f64::from))
        .with_body_color(Some(self.absorption_rgb.map(non_negative_or_zero)))
        .with_dispersion_model(model)
    }
}
