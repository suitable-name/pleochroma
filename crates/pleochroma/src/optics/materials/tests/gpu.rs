//! GPU material encoding tests: [`GpuGemMaterial::encode`] must place each CPU
//! material field in the slot the WGSL side reads it from.

use crate::{
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor, BandShape},
        dispersion::DispersionModel,
        materials::GemMaterial,
    },
    renderer::buffers::{
        GpuGemMaterial, GpuZoneDecline, MAX_ABSORPTION_BANDS, band_shape, crystal_system,
        dispersion_model_type, optical_character,
    },
};
use glam::Vec3;

/// A uniaxial material with every encoded field set to a value that is distinct from
/// every other field and from the zero default, so a swapped or dropped slot shows up.
fn probe_material() -> GemMaterial {
    let mut material = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in");
    material.dispersion = DispersionModel::Cauchy {
        a: 1.5,
        b: 0.01,
        c: 0.0,
    };
    material.birefringence_delta = 0.05;
    material.c_axis = Vec3::X;
    material.absorption = AbsorptionTensor::uniaxial(
        vec![
            AbsorptionBand::new(500.0, 10.0, 1.0),
            AbsorptionBand::new(600.0, 20.0, 2.0),
        ],
        vec![
            AbsorptionBand::new(510.0, 11.0, 1.5),
            AbsorptionBand::new(610.0, 21.0, 2.5),
            AbsorptionBand {
                center_nm: 700.0,
                width_nm: 300.0,
                peak: 3.5,
                shape: BandShape::GaussianEnergy,
            },
        ],
    );
    material
}

/// The ordinary and extraordinary band sets land in their own slot arrays with their own
/// counts (2 ordinary, 3 extraordinary), in order, with the shape discriminant carried and
/// every unused slot left at the zero-peak default; the optional third set stays absent.
#[test]
fn encode_places_the_o_and_e_band_sets_in_their_own_slots() {
    let gpu = GpuGemMaterial::encode(&probe_material());

    assert_eq!(gpu.o_ray_band_count, 2);
    assert_eq!(gpu.e_ray_band_count, 3);
    assert_eq!(gpu.reserved_120, 0);
    assert_eq!(gpu.has_beta_ray, 0);
    assert_eq!(gpu.beta_ray_band_count, 0);

    let o = &gpu.o_ray_bands;
    assert_eq!(
        (o[0].center_nm, o[0].width_nm, o[0].peak),
        (500.0, 10.0, 1.0)
    );
    assert_eq!(
        (o[1].center_nm, o[1].width_nm, o[1].peak),
        (600.0, 20.0, 2.0)
    );
    assert_eq!(o[0].shape, band_shape::GAUSSIAN_WAVELENGTH);
    assert_eq!(o[2].peak, 0.0, "slot past the count is an empty band");

    let e = &gpu.e_ray_bands;
    assert_eq!(
        (e[0].center_nm, e[0].width_nm, e[0].peak),
        (510.0, 11.0, 1.5)
    );
    assert_eq!(
        (e[1].center_nm, e[1].width_nm, e[1].peak),
        (610.0, 21.0, 2.5)
    );
    assert_eq!(
        (e[2].center_nm, e[2].width_nm, e[2].peak),
        (700.0, 300.0, 3.5)
    );
    assert_eq!(e[2].shape, band_shape::GAUSSIAN_ENERGY);
    assert_eq!(e[3].peak, 0.0, "slot past the count is an empty band");
}

/// The dispersion curve, crystal class, optical character and optic axis land in the
/// discriminant and parameter slots the shader decodes: Cauchy `(a, b, c)` in `param_a`,
/// the axis and birefringence packed as `[x, y, z, delta]`, tetragonal uniaxial-positive.
#[test]
fn encode_places_dispersion_axis_and_class_in_their_slots() {
    let gpu = GpuGemMaterial::encode(&probe_material());

    assert_eq!(gpu.dispersion.model_type, dispersion_model_type::CAUCHY);
    assert_eq!(gpu.dispersion.param_a, [1.5, 0.01, 0.0, 0.0]);
    assert_eq!(
        gpu.dispersion.c_axis_and_birefringence,
        [1.0, 0.0, 0.0, 0.05]
    );
    assert_eq!(gpu.dispersion.is_anisotropic, 1);
    assert_eq!(gpu.dispersion.has_biaxial_delta, 0);
    assert_eq!(gpu.crystal_system, crystal_system::TETRAGONAL);
    assert_eq!(gpu.optical_character, optical_character::UNIAXIAL_POSITIVE);
    assert_eq!(gpu.has_extraordinary_dispersion, 0);
}

/// The word at offset 120 of the material upload is a reserved zero for
/// a pleochroic, an isotropic and a beta-ray stone, the stored `is_pleochroic` bit does not reach
/// the bytes (the upload follows the band data only), and the next field keeps its offset. Fails
/// when the word carries the stored bit (1 for Sapphire and Tanzanite).
#[test]
fn the_material_upload_carries_no_pleochroism_flag() {
    let word = |material: &GemMaterial| -> [u8; 4] {
        let gpu = GpuGemMaterial::encode(material);
        let bytes = bytemuck::bytes_of(&gpu);
        [bytes[120], bytes[121], bytes[122], bytes[123]]
    };
    for name in ["Sapphire", "Diamond", "Tanzanite"] {
        let material = GemMaterial::by_name(name).expect("built-in");
        assert_eq!(word(&material), [0, 0, 0, 0], "{name}");
    }

    let sapphire = GemMaterial::by_name("Sapphire").expect("built-in");
    let mut flag_cleared = sapphire.clone();
    flag_cleared.absorption.is_pleochroic = false;
    assert_eq!(
        bytemuck::bytes_of(&GpuGemMaterial::encode(&flag_cleared)),
        bytemuck::bytes_of(&GpuGemMaterial::encode(&sapphire)),
        "the upload depends on the band data only"
    );

    assert_eq!(core::mem::offset_of!(GpuGemMaterial, o_ray_band_count), 124);
}

/// A biaxial built-in sets the biaxial-delta flag of its GPU encoding.
#[test]
fn a_biaxial_built_in_sets_the_biaxial_delta_flag() {
    let alexandrite = GemMaterial::by_name("Alexandrite").expect("built-in");
    assert_eq!(
        GpuGemMaterial::encode(&alexandrite)
            .dispersion
            .has_biaxial_delta,
        1
    );
}

/// A custom material built from a Sellmeier or Cauchy model reaches the GPU buffer as that
/// model (`model_type` 0, 1 or 2 with its coefficients in `param_a` / `param_b`), not as the
/// flat Cauchy fit the plain refractive-index path builds.
#[test]
fn a_custom_material_with_a_dispersion_model_encodes_that_model() {
    let three_term = DispersionModel::Sellmeier3 {
        b: [1.039_612_2, 0.231_792_35, 1.010_469_4],
        c: [0.006_000_699, 0.020_017_914, 103.560_65],
    };
    let gpu = GpuGemMaterial::encode(&GemMaterial::new_custom_with_dispersion(
        "Probe 3", three_term, 0.0, [0.0; 3],
    ));
    assert_eq!(gpu.dispersion.model_type, dispersion_model_type::SELLMEIER3);
    assert_eq!(
        gpu.dispersion.param_a,
        [1.039_612_2, 0.231_792_35, 1.010_469_4, 0.0]
    );
    assert_eq!(
        gpu.dispersion.param_b,
        [0.006_000_699, 0.020_017_914, 103.560_65, 0.0]
    );

    let one_term = DispersionModel::Sellmeier1 { b1: 1.2, c1: 0.009 };
    let gpu = GpuGemMaterial::encode(&GemMaterial::new_custom_with_dispersion(
        "Probe 1", one_term, 0.0, [0.0; 3],
    ));
    assert_eq!(gpu.dispersion.model_type, dispersion_model_type::SELLMEIER1);
    assert_eq!(gpu.dispersion.param_a[0], 1.2);
    assert_eq!(gpu.dispersion.param_b[0], 0.009);

    let cauchy = DispersionModel::Cauchy {
        a: 1.7,
        b: 0.006,
        c: 0.0001,
    };
    let gpu = GpuGemMaterial::encode(&GemMaterial::new_custom_with_dispersion(
        "Probe C", cauchy, 0.0, [0.0; 3],
    ));
    assert_eq!(gpu.dispersion.model_type, dispersion_model_type::CAUCHY);
    assert_eq!(gpu.dispersion.param_a, [1.7, 0.006, 0.0001, 0.0]);
}

/// A band set longer than the GPU capacity is refused (never truncated, so the GPU never
/// renders fewer bands than the CPU), while a set of exactly [`MAX_ABSORPTION_BANDS`] encodes.
/// Fails when the over-long set is truncated with only a warning.
#[test]
fn encode_refuses_an_over_long_band_set_instead_of_truncating() {
    let bands = |n: usize| -> Vec<AbsorptionBand> {
        (0..n)
            .map(|i| AbsorptionBand::new((450 + 10 * i) as f32, 5.0, 1.0))
            .collect()
    };
    let mut material = probe_material();
    material.absorption = AbsorptionTensor::isotropic(bands(MAX_ABSORPTION_BANDS + 2));
    assert_eq!(
        GpuGemMaterial::try_encode(&material).err(),
        Some(GpuZoneDecline::TooManyBands)
    );
    assert!(!material.gpu_supported());

    material.absorption = AbsorptionTensor::isotropic(bands(MAX_ABSORPTION_BANDS));
    let gpu = GpuGemMaterial::try_encode(&material).expect("a full set fits");
    assert_eq!(gpu.o_ray_band_count as usize, MAX_ABSORPTION_BANDS);
    assert_eq!(gpu.e_ray_band_count as usize, MAX_ABSORPTION_BANDS);
    let last = &gpu.o_ray_bands[MAX_ABSORPTION_BANDS - 1];
    assert_eq!(
        last.center_nm,
        (450 + 10 * (MAX_ABSORPTION_BANDS - 1)) as f32
    );
}

/// The pipeline classifier runs before the `gpu_supported` routing check on some paths, so
/// it must give a class for a material the GPU declines (kind only, no feature bits) instead of
/// reaching the panic in `GpuGemMaterial::encode`. The probe is a uniaxial stone, so the class is
/// exactly the uniaxial kind with no feature bit and no tables bit. Fails (panics) on a
/// classifier that calls `encode`, and on one that lets a declined material carry feature bits.
#[cfg(feature = "gpu")]
#[test]
fn classifying_a_declined_material_gives_its_kind_and_no_feature_bits() {
    use crate::{
        optics::tables::OpticsTables,
        renderer::gpu::frame::{classify_material_with_tables, material_class},
    };

    let mut material = probe_material();
    material.absorption = AbsorptionTensor::isotropic(
        (0..MAX_ABSORPTION_BANDS + 2)
            .map(|i| AbsorptionBand::new((450 + 10 * i) as f32, 5.0, 1.0))
            .collect(),
    );
    assert!(!material.gpu_supported());
    let class = classify_material_with_tables(&material, OpticsTables::Off);
    assert_eq!(class & material_class::FEATURE_MASK, 0);
    assert_eq!(class, material_class::UNIAXIAL);
}
