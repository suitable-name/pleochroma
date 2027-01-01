//! The gem materials the estimator self-tests render: the furnace anchor, Tier 3's
//! Spinel, and the uniaxial and biaxial built-ins that exercise each birefringent
//! code path (Zircon, Quartz, Tourmaline, Rutile, Alexandrite, Topaz, Tanzanite).

use crate::optics::{
    absorption::AbsorptionTensor,
    dispersion::DispersionModel,
    materials::{CrystalSystem, GemMaterial, OpticalCharacter},
};
use glam::Vec3;

/// The furnace anchor's gem: colorless (empty band set), non-dispersive
/// (`Cauchy { a, b: 0, c: 0 }` reduces to bare `a`), cubic (`birefringence_delta:
/// 0.0`).
///
/// `n = 1.5` gives genuine Fresnel reflection and total internal reflection.
#[must_use]
pub fn furnace_material() -> GemMaterial {
    GemMaterial {
        name: "Phase2 furnace anchor (colorless n=1.5 cubic)".to_string(),
        crystal_system: CrystalSystem::Cubic,
        optical_character: OpticalCharacter::Isotropic,
        dispersion: DispersionModel::Cauchy {
            a: 1.5,
            b: 0.0,
            c: 0.0,
        },
        birefringence_delta: 0.0,
        absorption: AbsorptionTensor::isotropic(vec![]),
        c_axis: Vec3::Y,
        biaxial_delta_beta_alpha: None,
        alpha_axis: None,
        scattering_sigma_s: 0.0,
        scattering_g: 0.0,
        edge_rounding_radius: 0.0,
        absorption_path_scale: 1.0,
        absorption_unit: crate::optics::materials::AbsorptionUnit::ModelUnit,
        zoning: None,
        inclusions: None,
        uniaxial_extraordinary_dispersion: None,
        biaxial_principal_dispersion: None,
    }
}

/// Tier 3's gem: the built-in "Spinel" (cubic, genuinely dispersive Sellmeier3,
/// genuinely absorbing via `legacy_rgb_bands`).
///
/// Exercises dispersion-driven spectral MIS and pleochroic absorption together, not
/// just the furnace's degenerate case.
///
/// # Panics
///
/// If `"Spinel"` is ever removed from `GemMaterial::all_materials()` -- self-test
/// scaffolding, not a real caller path.
#[must_use]
pub fn tier3_material() -> GemMaterial {
    GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.name == "Spinel")
        .expect("\"Spinel\" is a built-in cubic material in GemMaterial::all_materials()")
}

/// Zircon: largest birefringence in the built-in set (`birefringence_delta =
/// +0.0590`), positive uniaxial.
///
/// Exercises `theta_c` iteration, the ordinary/extraordinary eigenmode split, and
/// `extraordinary_poynting_dir`'s walk-off at the strongest birefringence this crate
/// ships.
///
/// # Panics
///
/// If `"Zircon"` is ever removed from `GemMaterial::all_materials()` -- see
/// [`tier3_material`] for the scaffolding rationale.
#[must_use]
pub fn zircon_material() -> GemMaterial {
    GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.name == "Zircon")
        .expect("\"Zircon\" is a built-in uniaxial material in GemMaterial::all_materials()")
}

/// Quartz, a built-in with a genuine independent extraordinary-ray dispersion curve.
///
/// That curve is `uniaxial_extraordinary_dispersion.is_some()`, Ghosh 1999 -- see that
/// field's doc; Amethyst, Citrine and Rutile set it too.
///
/// Exercises `extraordinary_index_at`'s genuine-curve branch end to end, unlike the
/// other uniaxial built-ins that only hit the constant-offset fallback.
///
/// # Panics
///
/// If `"Quartz"` is ever removed from `GemMaterial::all_materials()` -- see
/// [`tier3_material`] for the scaffolding rationale.
#[must_use]
pub fn quartz_material() -> GemMaterial {
    GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.name == "Quartz")
        .expect("\"Quartz\" is a built-in uniaxial material in GemMaterial::all_materials()")
}

/// Tourmaline: strongly negative uniaxial (`birefringence_delta = -0.0210`), opposite
/// Zircon's sign.
///
/// The two together exercise both branches of `effective_extraordinary_index`'s
/// `n_e > n_o` / `n_e < n_o` behaviour.
///
/// # Panics
///
/// If `"Tourmaline"` is ever removed from `GemMaterial::all_materials()` -- see
/// [`tier3_material`] for the scaffolding rationale.
#[must_use]
pub fn tourmaline_material() -> GemMaterial {
    GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.name == "Tourmaline")
        .expect("\"Tourmaline\" is a built-in uniaxial material in GemMaterial::all_materials()")
}

/// Rutile (full uniaxial Fresnel, Lekner 1991): this crate's most extreme
/// birefringence built-in (`birefringence_delta = +0.2957`).
///
/// Its closed-form Fresnel reflectance differs from the single-effective-index approximation
/// by ~15% (see the rutile divergence test in `uniaxial_fresnel::tests`). A CPU/GPU image
/// comparison here is the strongest Tier 3 check of the closed-form solve.
///
/// # Panics
///
/// If `"Rutile"` is ever removed from `GemMaterial::all_materials()` -- see
/// [`tier3_material`] for the scaffolding rationale.
#[must_use]
pub fn rutile_material() -> GemMaterial {
    GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.name == "Rutile")
        .expect("\"Rutile\" is a built-in uniaxial material in GemMaterial::all_materials()")
}

/// Alexandrite: genuinely biaxial with a full three-band-set (`beta_ray`) absorption
/// tensor.
///
/// Exercises `biaxial_wave_indices`/`biaxial_eigen_polarizations`/
/// `biaxial_mode_poynting_dir`/`biaxial_resolve_entry_mode` end to end, plus
/// `pleochroic_channel_alpha_biaxial`'s three-coefficient absorption path.
///
/// # Panics
///
/// If `"Alexandrite"` is ever removed from `GemMaterial::all_materials()` -- see
/// [`tier3_material`] for the scaffolding rationale.
#[must_use]
pub fn alexandrite_material() -> GemMaterial {
    GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.name == "Alexandrite")
        .expect("\"Alexandrite\" is a built-in biaxial material in GemMaterial::all_materials()")
}

/// Topaz: genuinely biaxial (three distinct principal indices) but still using the
/// two-band-set (`o_ray`/`e_ray`) absorption approximation (`beta_ray = None`).
///
/// Exercises the biaxial index path (mode-A/mode-B, walk-off) feeding the uniaxial
/// two-coefficient `pleochroic_channel_alpha`, the other `is_biaxial && has_beta_ray`
/// combination the megakernel must get right.
///
/// # Panics
///
/// If `"Topaz"` is ever removed from `GemMaterial::all_materials()` -- see
/// [`tier3_material`] for the scaffolding rationale.
#[must_use]
pub fn topaz_material() -> GemMaterial {
    GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.name == "Topaz")
        .expect("\"Topaz\" is a built-in biaxial material in GemMaterial::all_materials()")
}

/// Tanzanite: genuinely biaxial with its own three-band-set absorption tensor
/// (distinct values and sign/magnitude from Alexandrite).
///
/// A second trichroic material exercising the same code path with different data.
///
/// # Panics
///
/// If `"Tanzanite"` is ever removed from `GemMaterial::all_materials()` -- see
/// [`tier3_material`] for the scaffolding rationale.
#[must_use]
pub fn tanzanite_material() -> GemMaterial {
    GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.name == "Tanzanite")
        .expect("\"Tanzanite\" is a built-in biaxial material in GemMaterial::all_materials()")
}
