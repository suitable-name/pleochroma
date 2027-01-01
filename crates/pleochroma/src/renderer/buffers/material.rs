//! Material encoding for the GPU buffers.
//!
//! [`DispersionParams`] (one dispersion curve) and [`GpuGemMaterial`]
//! (a full `optics::materials::GemMaterial`), plus their `encode` constructors and the
//! discriminant modules ([`dispersion_model_type`]/[`band_shape`]/[`crystal_system`]/
//! [`optical_character`]) both sides must agree on.

use core::mem::offset_of;

use crate::optics::{
    absorption::{AbsorptionBand, BandShape},
    dispersion::DispersionModel,
    materials::{CrystalSystem, GemMaterial, OpticalCharacter},
    raytracer::scattering::hg::{clamped_asymmetry, clamped_sigma_s},
};

use super::zoning::GpuZoneDecline;

/// One dispersion curve (`optics::dispersion::DispersionModel`), GPU-encoded.
///
/// `model_type` selects the interpretation of `param_a`/`param_b`:
/// - `0` (Sellmeier1 `{b1, c1}`): `param_a[0] = b1`, `param_b[0] = c1`.
/// - `1` (Sellmeier3 `{b: [f32;3], c: [f32;3]}`): `param_a[0..3] = b`, `param_b[0..3] = c`.
/// - `2` (Cauchy `{a, b, c}`): `param_a[0..3] = [a, b, c]`.
///
/// `c_axis_and_birefringence.xyz` is `GemMaterial::c_axis`; `.w` is
/// `GemMaterial::birefringence_delta`. `biaxial_delta_beta_alpha` /
/// `has_biaxial_delta` mirror `GemMaterial::biaxial_delta_beta_alpha: Option<f32>`
/// (`has_biaxial_delta != 0` <=> `Some`).
///
/// # Layout
///
/// The field after `model_type` needs 16-byte alignment (every `param_*`/
/// `c_axis_and_birefringence` field is a `vec4<f32>`), so `_pad_after_model_type`
/// reproduces WGSL's implicit 12-byte padding. `param_a` through
/// `c_axis_and_birefringence` pack back-to-back at 16 bytes each; the trailing three
/// scalars pack tightly, `_pad_tail` reproduces WGSL's 4-byte pad up to the next 16-byte
/// boundary, and `a_axis_and_flag` (a `vec4<f32>`) closes the struct at 96..112.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct DispersionParams {
    /// Model type.
    pub model_type: u32,
    _pad_after_model_type: [u32; 3],
    /// Param a.
    pub param_a: [f32; 4],
    /// Param b.
    pub param_b: [f32; 4],
    /// Param c.
    pub param_c: [f32; 4],
    /// C axis and birefringence.
    pub c_axis_and_birefringence: [f32; 4],
    /// Is anisotropic.
    pub is_anisotropic: u32,
    /// Biaxial delta beta alpha.
    pub biaxial_delta_beta_alpha: f32,
    /// Has biaxial delta.
    pub has_biaxial_delta: u32,
    _pad_tail: f32,
    /// `.xyz` is `GemMaterial::alpha_axis` (the `n_alpha` principal direction of a biaxial
    /// material) and `.w` is `1.0` when it is set; all zero otherwise. The kernels read it only
    /// through `biaxial_axes`, where flag `0` selects the arbitrary completion.
    pub a_axis_and_flag: [f32; 4],
}

const _: () = {
    assert!(offset_of!(DispersionParams, model_type) == 0);
    assert!(offset_of!(DispersionParams, param_a) == 16);
    assert!(offset_of!(DispersionParams, param_b) == 32);
    assert!(offset_of!(DispersionParams, param_c) == 48);
    assert!(offset_of!(DispersionParams, c_axis_and_birefringence) == 64);
    assert!(offset_of!(DispersionParams, is_anisotropic) == 80);
    assert!(offset_of!(DispersionParams, biaxial_delta_beta_alpha) == 84);
    assert!(offset_of!(DispersionParams, has_biaxial_delta) == 88);
    assert!(offset_of!(DispersionParams, _pad_tail) == 92);
    assert!(offset_of!(DispersionParams, a_axis_and_flag) == 96);
    assert!(size_of::<DispersionParams>() == 112);
};

/// `model_type` discriminants for [`DispersionParams`]. They must match
/// `renderer/shaders/layout_echo.wgsl` and the shaders that evaluate dispersion.
pub mod dispersion_model_type {
    /// Identifier for sellmeier1.
    pub const SELLMEIER1: u32 = 0;
    /// Identifier for sellmeier3.
    pub const SELLMEIER3: u32 = 1;
    /// Identifier for cauchy.
    pub const CAUCHY: u32 = 2;
}

/// Hard cap on how many [`GpuAbsorptionBand`]s either eigenmode of a [`GpuGemMaterial`]
/// can carry.
///
/// `GemMaterial::absorption`'s `Vec<AbsorptionBand>` is unbounded on the CPU side, but a
/// GPU encoding needs a fixed-capacity array. `validate_scene` in
/// `apps/pleochroma-worker/src/validate/mod.rs` rejects a scene that would be truncated on
/// the GPU, so it never reaches the encoder.
///
/// 8 is above the band count of every built-in material (the widest, labradorite, has 5).
pub const MAX_ABSORPTION_BANDS: usize = 8;

/// One Gaussian absorption band (`optics::absorption::AbsorptionBand`), GPU-encoded.
///
/// # Layout
///
/// All four fields are 4-byte-aligned scalars (`shape` a `u32`), so this struct's WGSL
/// alignment is 4 (no vec3/vec4 field to trigger the usual pitfall) and its size is
/// exactly 16 bytes with no padding, matching Rust's natural layout. This is why
/// [`GpuGemMaterial`]'s band arrays are safe as plain `[GpuAbsorptionBand;
/// MAX_ABSORPTION_BANDS]` with no per-element padding: a storage buffer's array-stride
/// rule only requires a multiple of the element's own alignment (4), unlike a *uniform*
/// buffer's array, which would require a multiple of 16 -- [`GpuGemMaterial`] is bound
/// as storage specifically because of this.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuAbsorptionBand {
    /// Center nm.
    pub center_nm: f32,
    /// Width nm.
    pub width_nm: f32,
    /// Peak.
    pub peak: f32,
    /// Which domain this band is Gaussian in -- see [`band_shape`] for the
    /// discriminants, mirroring `optics::absorption::BandShape`.
    pub shape: u32,
}

const _: () = {
    assert!(offset_of!(GpuAbsorptionBand, center_nm) == 0);
    assert!(offset_of!(GpuAbsorptionBand, width_nm) == 4);
    assert!(offset_of!(GpuAbsorptionBand, peak) == 8);
    assert!(offset_of!(GpuAbsorptionBand, shape) == 12);
    assert!(size_of::<GpuAbsorptionBand>() == 16);
};

/// `optics::absorption::BandShape` discriminants for [`GpuAbsorptionBand::shape`].
///
/// Must match the `band.shape == 1u` branch of `spectral_absorption` in
/// `renderer/shaders/transport_physics/03_dispersion_absorption_frosted.wgsl`.
pub mod band_shape {
    /// Identifier for gaussian wavelength.
    pub const GAUSSIAN_WAVELENGTH: u32 = 0;
    /// Identifier for gaussian energy.
    pub const GAUSSIAN_ENERGY: u32 = 1;
}

/// `crystal_system` discriminants for [`GpuGemMaterial`].
///
/// Must match `renderer/shaders/layout_echo.wgsl`. The order is that of
/// `optics::materials::CrystalSystem`.
pub mod crystal_system {
    /// Identifier for cubic.
    pub const CUBIC: u32 = 0;
    /// Identifier for tetragonal.
    pub const TETRAGONAL: u32 = 1;
    /// Identifier for hexagonal.
    pub const HEXAGONAL: u32 = 2;
    /// Identifier for trigonal.
    pub const TRIGONAL: u32 = 3;
    /// Identifier for orthorhombic.
    pub const ORTHORHOMBIC: u32 = 4;
    /// Identifier for monoclinic.
    pub const MONOCLINIC: u32 = 5;
    /// Identifier for triclinic.
    pub const TRICLINIC: u32 = 6;
}
/// `optical_character` discriminants for [`GpuGemMaterial`].
///
/// Must match `renderer/shaders/layout_echo.wgsl`. The order is that of
/// `optics::materials::OpticalCharacter`.
pub mod optical_character {
    /// Identifier for isotropic.
    pub const ISOTROPIC: u32 = 0;
    /// Identifier for uniaxial positive.
    pub const UNIAXIAL_POSITIVE: u32 = 1;
    /// Identifier for uniaxial negative.
    pub const UNIAXIAL_NEGATIVE: u32 = 2;
    /// Identifier for biaxial positive.
    pub const BIAXIAL_POSITIVE: u32 = 3;
    /// Identifier for biaxial negative.
    pub const BIAXIAL_NEGATIVE: u32 = 4;
}

/// A full `optics::materials::GemMaterial`, GPU-encoded.
///
/// [`DispersionParams`] plus crystal/optical-character discriminants and both
/// eigenmodes' absorption band sets (flattened to [`MAX_ABSORPTION_BANDS`]-capacity
/// arrays with an explicit count).
///
/// # Layout
///
/// The offsets are pinned by the `offset_of!` assertions below and must match the WGSL
/// struct. `dispersion` occupies 0..112. `crystal_system` through `e_ray_band_count` are five
/// `u32`s at 112..132. Each band array holds [`MAX_ABSORPTION_BANDS`] [`GpuAbsorptionBand`]s of
/// 16 bytes: `o_ray_bands` at 132..260 and `e_ray_bands` at 260..388. The scattering and
/// rounding scalars sit at 388..400. Then come the third band set (400..536),
/// `absorption_path_scale` (536), the extraordinary-ray curve (540..592, padded to 16-byte
/// alignment), the zone table (592..3168, see `renderer::buffers::zoning`),
/// [`GpuBiaxialCurves`] (3168..3248) and the inclusion block (3248..3552).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuGemMaterial {
    /// Dispersion.
    pub dispersion: DispersionParams,
    /// Crystal system.
    pub crystal_system: u32,
    /// Optical character.
    pub optical_character: u32,
    /// Reserved, always zero. Keeps the following fields at their offsets.
    pub reserved_120: u32,
    /// O ray band count.
    pub o_ray_band_count: u32,
    /// E ray band count.
    pub e_ray_band_count: u32,
    /// O ray bands.
    pub o_ray_bands: [GpuAbsorptionBand; MAX_ABSORPTION_BANDS],
    /// E ray bands.
    pub e_ray_bands: [GpuAbsorptionBand; MAX_ABSORPTION_BANDS],
    /// Inclusion/subsurface scattering: mirrors
    /// `optics::materials::GemMaterial::scattering_sigma_s`/`scattering_g` as the CPU reads them
    /// (`clamped_sigma_s`, `clamped_asymmetry`: NaN becomes 0, the values are limited).
    pub scattering_sigma_s: f32,
    /// Scattering g.
    pub scattering_g: f32,
    /// Facet edge rounding: mirrors
    /// `optics::materials::GemMaterial::edge_rounding_radius` exactly.
    pub edge_rounding_radius: f32,
    /// Mirrors `AbsorptionTensor::beta_ray`'s presence (`beta_ray.is_some()`).
    /// `beta_ray_band_count`/`beta_ray_bands` are meaningless when this is 0;
    /// distinguishes "no third band set" from "a third band set with zero bands", same
    /// as `Option<Vec<AbsorptionBand>>` on the CPU side.
    pub has_beta_ray: u32,
    /// The third, `n_beta`, principal direction's absorption bands' count -- see
    /// `has_beta_ray`.
    pub beta_ray_band_count: u32,
    /// The third, `n_beta`, principal direction's absorption bands -- see
    /// `has_beta_ray`. Mirrors `o_ray_bands`/`e_ray_bands`'s fixed-capacity encoding.
    pub beta_ray_bands: [GpuAbsorptionBand; MAX_ABSORPTION_BANDS],
    /// Mirrors `GemMaterial::absorption_path_scale` -- every model-unit length entering
    /// Beer-Lambert absorption or the scattering estimator is multiplied by this before
    /// use, both in the CPU tracer and in `spectral_transport.wgsl`'s mirrored blocks.
    pub absorption_path_scale: f32,
    /// Whether `extraordinary_param_a`/`extraordinary_param_b` carry a genuine
    /// independent extraordinary-ray dispersion curve -- mirrors
    /// `uniaxial_extraordinary_dispersion.is_some()`. Zero means the shader falls back to
    /// the constant-offset approximation `n_o + birefringence_delta` -- see
    /// `spectral_transport.wgsl`'s `extraordinary_index_at`.
    pub has_extraordinary_dispersion: u32,
    /// The extraordinary-ray curve's [`DispersionModel`] variant, using the SAME
    /// [`dispersion_model_type`] discriminants as `dispersion.model_type`. Meaningless
    /// when `has_extraordinary_dispersion == 0`.
    pub extraordinary_model_type: u32,
    /// Explicit padding reproducing the implicit bytes WGSL inserts before
    /// `extraordinary_param_a` (a `vec4<f32>`) -- see this struct's Layout doc comment.
    _pad_before_extraordinary_params: [u32; 3],
    /// The extraordinary-ray curve's `param_a`, encoded like [`DispersionParams::param_a`].
    /// Meaningless when `has_extraordinary_dispersion == 0`.
    pub extraordinary_param_a: [f32; 4],
    /// The extraordinary-ray curve's `param_b`, encoded like [`DispersionParams::param_b`].
    /// Meaningless when `has_extraordinary_dispersion == 0`.
    pub extraordinary_param_b: [f32; 4],
    /// The zone table at offset 592. See `renderer::buffers::zoning`. All zero means unzoned.
    pub zones: super::zoning::GpuZoneTable,
    /// The per-axis refractive-index curves of a biaxial material, at offset 3168. All zero
    /// means the achromatic spreads.
    pub biaxial_curves: GpuBiaxialCurves,
    /// The oriented-inclusion block at offset 3248, last so that it can grow without moving
    /// the other fields. All zero means no inclusions.
    pub inclusions: super::inclusions::GpuInclusionBlock,
}

/// The `n_alpha` and `n_gamma` dispersion curves of a biaxial material
/// (`GemMaterial::biaxial_principal_dispersion`), GPU-encoded. 80 bytes.
///
/// `types` is `[alpha_type, gamma_type, has, 0]`: the two curves' [`dispersion_model_type`]
/// discriminants and the presence flag (`has != 0` <=> the material has curves AND is
/// biaxial, the condition the CPU reads them under). `alpha_a`/`alpha_b` and
/// `gamma_a`/`gamma_b` are the curves' parameters, encoded like
/// [`DispersionParams::param_a`]/[`DispersionParams::param_b`]. The middle index `n_beta` is
/// the material's own `dispersion`.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuBiaxialCurves {
    /// `[alpha_type, gamma_type, has, 0]`.
    pub types: [u32; 4],
    /// The `n_alpha` curve's `param_a`.
    pub alpha_a: [f32; 4],
    /// The `n_alpha` curve's `param_b`.
    pub alpha_b: [f32; 4],
    /// The `n_gamma` curve's `param_a`.
    pub gamma_a: [f32; 4],
    /// The `n_gamma` curve's `param_b`.
    pub gamma_b: [f32; 4],
}

impl GpuBiaxialCurves {
    /// The curves of `material`, all zero when it has none or is not biaxial.
    #[must_use]
    pub fn encode(material: &GemMaterial) -> Self {
        match material.biaxial_principal_dispersion {
            Some([alpha, gamma]) if material.biaxial_delta_beta_alpha.is_some() => {
                let (alpha_type, alpha_a, alpha_b) = encode_dispersion_model(&alpha);
                let (gamma_type, gamma_a, gamma_b) = encode_dispersion_model(&gamma);
                Self {
                    types: [alpha_type, gamma_type, 1, 0],
                    alpha_a,
                    alpha_b,
                    gamma_a,
                    gamma_b,
                }
            }
            _ => Self::default(),
        }
    }
}

const _: () = {
    assert!(offset_of!(GpuGemMaterial, dispersion) == 0);
    assert!(offset_of!(GpuGemMaterial, crystal_system) == 112);
    assert!(offset_of!(GpuGemMaterial, optical_character) == 116);
    assert!(offset_of!(GpuGemMaterial, reserved_120) == 120);
    assert!(offset_of!(GpuGemMaterial, o_ray_band_count) == 124);
    assert!(offset_of!(GpuGemMaterial, e_ray_band_count) == 128);
    assert!(offset_of!(GpuGemMaterial, o_ray_bands) == 132);
    assert!(offset_of!(GpuGemMaterial, e_ray_bands) == 260);
    assert!(offset_of!(GpuGemMaterial, scattering_sigma_s) == 388);
    assert!(offset_of!(GpuGemMaterial, scattering_g) == 392);
    assert!(offset_of!(GpuGemMaterial, edge_rounding_radius) == 396);
    assert!(offset_of!(GpuGemMaterial, has_beta_ray) == 400);
    assert!(offset_of!(GpuGemMaterial, beta_ray_band_count) == 404);
    assert!(offset_of!(GpuGemMaterial, beta_ray_bands) == 408);
    assert!(offset_of!(GpuGemMaterial, absorption_path_scale) == 536);
    assert!(offset_of!(GpuGemMaterial, has_extraordinary_dispersion) == 540);
    assert!(offset_of!(GpuGemMaterial, extraordinary_model_type) == 544);
    assert!(offset_of!(GpuGemMaterial, extraordinary_param_a) == 560);
    assert!(offset_of!(GpuGemMaterial, extraordinary_param_b) == 576);
    // The zone table is 2576 bytes (see `renderer::buffers::zoning`).
    assert!(offset_of!(GpuGemMaterial, zones) == 592);
    assert!(size_of::<GpuGemMaterial>() == 592 + 2576 + 80 + 304);
    // The biaxial curves follow the zone table; the inclusion block closes the struct.
    assert!(offset_of!(GpuGemMaterial, biaxial_curves) == 3168);
    assert!(offset_of!(GpuGemMaterial, inclusions) == 3248);
    assert!(size_of::<GpuGemMaterial>() == 3552);
    assert!(size_of::<GpuGemMaterial>().is_multiple_of(16));
    assert!(offset_of!(GpuBiaxialCurves, types) == 0);
    assert!(offset_of!(GpuBiaxialCurves, alpha_a) == 16);
    assert!(offset_of!(GpuBiaxialCurves, alpha_b) == 32);
    assert!(offset_of!(GpuBiaxialCurves, gamma_a) == 48);
    assert!(offset_of!(GpuBiaxialCurves, gamma_b) == 64);
    assert!(size_of::<GpuBiaxialCurves>() == 80);
};

/// Encodes a CPU `optics::materials::GemMaterial` into a [`GpuGemMaterial`] for upload.
///
/// Never a hand-copied duplicate of the material data: every field read here is the SAME
/// field `optics::raytracer::trace_spectral_ray` itself reads. `material.absorption.beta_ray`
/// (the optional third, trichroic band set) is encoded into
/// `has_beta_ray`/`beta_ray_band_count`/`beta_ray_bands`, consumed by the shader's
/// genuinely biaxial absorption path whenever `dispersion.has_biaxial_delta != 0`.
impl GpuGemMaterial {
    /// This is the production upload path (`gpu::frame`'s accumulate and async paths) as
    /// well as the self-test encoder.
    ///
    /// A material that [`GemMaterial::gpu_supported`] declines is not encodable: callers route
    /// it to the CPU before encoding. Use [`Self::try_encode`] to get the refusal as a value.
    ///
    /// # Panics
    ///
    /// Panics when a material violates the shared physics invariants or exceeds the GPU's
    /// supported absorption and scattering capabilities.
    #[must_use]
    pub fn encode(material: &GemMaterial) -> Self {
        Self::try_encode(material).unwrap_or_else(|decline| {
            panic!("a material the GPU declines cannot be encoded: {decline}")
        })
    }

    /// Encodes `material` for upload.
    ///
    /// # Errors
    ///
    /// Returns the typed material or zone capability error. A band set above
    /// [`MAX_ABSORPTION_BANDS`] returns [`GpuZoneDecline::TooManyBands`].
    pub fn try_encode(material: &GemMaterial) -> Result<Self, GpuZoneDecline> {
        let crystal_system_val = match material.crystal_system {
            CrystalSystem::Cubic => crystal_system::CUBIC,
            CrystalSystem::Tetragonal => crystal_system::TETRAGONAL,
            CrystalSystem::Hexagonal => crystal_system::HEXAGONAL,
            CrystalSystem::Trigonal => crystal_system::TRIGONAL,
            CrystalSystem::Orthorhombic => crystal_system::ORTHORHOMBIC,
            CrystalSystem::Monoclinic => crystal_system::MONOCLINIC,
            CrystalSystem::Triclinic => crystal_system::TRICLINIC,
        };
        let optical_character_val = match material.optical_character {
            OpticalCharacter::Isotropic => optical_character::ISOTROPIC,
            OpticalCharacter::UniaxialPositive => optical_character::UNIAXIAL_POSITIVE,
            OpticalCharacter::UniaxialNegative => optical_character::UNIAXIAL_NEGATIVE,
            OpticalCharacter::BiaxialPositive => optical_character::BIAXIAL_POSITIVE,
            OpticalCharacter::BiaxialNegative => optical_character::BIAXIAL_NEGATIVE,
        };

        // A renderable zoned material uploads its BASE zone here (the zones follow in the
        // zone table); every other material uploads its own tensor.
        let (absorption, zones) = super::zoning::material_parts(material)?;

        let (o_ray_bands, o_ray_band_count) = encode_bands(&absorption.o_ray)?;
        let (e_ray_bands, e_ray_band_count) = encode_bands(&absorption.e_ray)?;
        let (beta_ray_bands, beta_ray_band_count) = absorption
            .beta_ray
            .as_deref()
            .map_or_else(|| Ok(empty_bands()), encode_bands)?;

        // None (most built-in materials) encodes to has_extraordinary_dispersion == 0 and an
        // all-zero curve the shader never reads.
        let (
            has_extraordinary_dispersion,
            extraordinary_model_type,
            extraordinary_param_a,
            extraordinary_param_b,
        ) = material.uniaxial_extraordinary_dispersion.map_or(
            (0u32, 0u32, [0.0f32; 4], [0.0f32; 4]),
            |e_dispersion| {
                let (model_type, param_a, param_b) = encode_dispersion_model(&e_dispersion);
                (1u32, model_type, param_a, param_b)
            },
        );

        Ok(Self {
            dispersion: DispersionParams::encode(material),
            crystal_system: crystal_system_val,
            optical_character: optical_character_val,
            reserved_120: 0,
            o_ray_band_count,
            e_ray_band_count,
            o_ray_bands,
            e_ray_bands,
            scattering_sigma_s: clamped_sigma_s(material.scattering_sigma_s),
            scattering_g: clamped_asymmetry(material.scattering_g),
            edge_rounding_radius: material.edge_rounding_radius,
            has_beta_ray: u32::from(absorption.beta_ray.is_some()),
            beta_ray_band_count,
            beta_ray_bands,
            absorption_path_scale: material.absorption_path_scale,
            has_extraordinary_dispersion,
            extraordinary_model_type,
            _pad_before_extraordinary_params: [0; 3],
            extraordinary_param_a,
            extraordinary_param_b,
            zones,
            biaxial_curves: GpuBiaxialCurves::encode(material),
            inclusions: super::inclusions::GpuInclusionBlock::encode(material),
        })
    }
}

/// Encodes one `optics::dispersion::DispersionModel` into its `(model_type, param_a,
/// param_b)` GPU representation -- shared by [`DispersionParams::encode`] (the
/// material's primary curve) and [`GpuGemMaterial::encode`] (the optional extraordinary
/// curve), so the two never independently drift on the mapping.
#[must_use]
const fn encode_dispersion_model(model: &DispersionModel) -> (u32, [f32; 4], [f32; 4]) {
    match *model {
        DispersionModel::Sellmeier1 { b1, c1 } => (
            dispersion_model_type::SELLMEIER1,
            [b1, 0.0, 0.0, 0.0],
            [c1, 0.0, 0.0, 0.0],
        ),
        DispersionModel::Sellmeier3 { b, c } => (
            dispersion_model_type::SELLMEIER3,
            [b[0], b[1], b[2], 0.0],
            [c[0], c[1], c[2], 0.0],
        ),
        DispersionModel::Cauchy { a, b, c } => {
            (dispersion_model_type::CAUCHY, [a, b, c, 0.0], [0.0; 4])
        }
    }
}

impl DispersionParams {
    #[must_use]
    fn encode(material: &GemMaterial) -> Self {
        let (model_type, param_a, param_b) = encode_dispersion_model(&material.dispersion);

        let c_axis = material.c_axis;
        Self {
            model_type,
            _pad_after_model_type: [0; 3],
            param_a,
            param_b,
            param_c: [0.0; 4],
            c_axis_and_birefringence: [c_axis.x, c_axis.y, c_axis.z, material.birefringence_delta],
            is_anisotropic: u32::from(is_anisotropic(material)),
            biaxial_delta_beta_alpha: material.biaxial_delta_beta_alpha.unwrap_or(0.0),
            has_biaxial_delta: u32::from(
                is_anisotropic(material) && material.biaxial_delta_beta_alpha.is_some(),
            ),
            _pad_tail: 0.0,
            // Only a biaxial material carries a second direction; flag 0 is the arbitrary
            // completion `biaxial_axes` has always built.
            a_axis_and_flag: match material.alpha_axis {
                Some(a) if material.biaxial_delta_beta_alpha.is_some() => [a.x, a.y, a.z, 1.0],
                _ => [0.0; 4],
            },
        }
    }
}

/// Whether the CPU tracer and GPU material upload use the crystal boundary response.
/// Independent dispersion curves can split the indices away from their nominal wavelength.
#[must_use]
pub fn is_anisotropic(material: &GemMaterial) -> bool {
    material.crystal_system != CrystalSystem::Cubic
        && (material.birefringence_delta != 0.0
            || material
                .biaxial_delta_beta_alpha
                .is_some_and(|delta| delta != 0.0)
            || material.uniaxial_extraordinary_dispersion.is_some()
            || material.biaxial_principal_dispersion.is_some())
}

/// The encoding of an absent band set (`material.absorption.beta_ray` is `None`): a zero count
/// and unused slots with `width_nm` 1.0, so none is a zero-width Gaussian (see [`encode_bands`]).
pub(super) const fn empty_bands() -> ([GpuAbsorptionBand; MAX_ABSORPTION_BANDS], u32) {
    (
        [GpuAbsorptionBand {
            center_nm: 0.0,
            width_nm: 1.0,
            peak: 0.0,
            shape: band_shape::GAUSSIAN_WAVELENGTH,
        }; MAX_ABSORPTION_BANDS],
        0,
    )
}

/// Encodes a `Vec<AbsorptionBand>` into a fixed [`MAX_ABSORPTION_BANDS`]-capacity array
/// plus its stored length.
///
/// # Errors
///
/// [`GpuZoneDecline::TooManyBands`] when the source has more bands than the GPU encoding can
/// hold: the GPU would render fewer bands than the CPU, so the set is rejected, never
/// truncated.
pub(super) fn encode_bands(
    bands: &[AbsorptionBand],
) -> Result<([GpuAbsorptionBand; MAX_ABSORPTION_BANDS], u32), GpuZoneDecline> {
    if bands.len() > MAX_ABSORPTION_BANDS {
        return Err(GpuZoneDecline::TooManyBands);
    }
    let mut out = [GpuAbsorptionBand {
        center_nm: 0.0,
        width_nm: 1.0,
        peak: 0.0,
        shape: band_shape::GAUSSIAN_WAVELENGTH,
    }; MAX_ABSORPTION_BANDS];
    for (slot, band) in out.iter_mut().zip(bands.iter()) {
        *slot = GpuAbsorptionBand {
            center_nm: band.center_nm,
            width_nm: band.width_nm,
            peak: band.peak,
            shape: match band.shape {
                BandShape::GaussianWavelength => band_shape::GAUSSIAN_WAVELENGTH,
                BandShape::GaussianEnergy => band_shape::GAUSSIAN_ENERGY,
            },
        };
    }
    Ok((
        out,
        u32::try_from(bands.len()).expect("the band count is at most MAX_ABSORPTION_BANDS"),
    ))
}
