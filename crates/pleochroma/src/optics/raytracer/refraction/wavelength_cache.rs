//! Builds the per-sample [`RayWavelengthCache`].

use super::{
    context::{RayMaterialContext, RayWavelengthCache},
    geometry::per_channel_ordinary_indices,
};
use crate::optics::{
    birefringence::{AbsorptionTensor3, BiaxialIndicatrix},
    materials::GemMaterial,
    raytracer::{NUM_CHANNELS, absorption::spectral_absorption_x8, zoned::PreparedZoneKernels},
    tables::OpticsTableSet,
};
use glam::Vec3;
use std::sync::Arc;

/// Builds [`RayWavelengthCache`] once per sample. A zoned material builds its zone kernels for
/// this one cache; a frame tracing many samples uses [`build_ray_wavelength_cache_prepared`].
pub(in crate::optics::raytracer) fn build_ray_wavelength_cache(
    ctx: &RayMaterialContext,
) -> RayWavelengthCache {
    build_ray_wavelength_cache_prepared(ctx, None)
}

/// [`build_ray_wavelength_cache`] with the frame's shared zone kernels: `prepared` (built from
/// `ctx.material`'s zoning, see `zoned::PreparedZoneKernels`) is cloned into the cache instead of
/// rebuilding the kernels, so only the wavelength-dependent tensors are built per sample. Ignored
/// by a material without zones.
pub(in crate::optics::raytracer) fn build_ray_wavelength_cache_prepared(
    ctx: &RayMaterialContext,
    prepared: Option<&Arc<PreparedZoneKernels>>,
) -> RayWavelengthCache {
    build_ray_wavelength_cache_tabled(ctx, prepared, None)
}

/// [`build_ray_wavelength_cache_prepared`] that also carries the render's optics lookup tables
/// (`optics::tables`) in the cache. With `None` it is that function, bit for bit.
#[expect(
    clippy::similar_names,
    reason = "alpha_o_ch/alpha_e_ch are the established ordinary/extraordinary absorption names"
)]
pub(in crate::optics::raytracer) fn build_ray_wavelength_cache_tabled(
    ctx: &RayMaterialContext,
    prepared: Option<&Arc<PreparedZoneKernels>>,
    tables: Option<&Arc<OpticsTableSet>>,
) -> RayWavelengthCache {
    let material = ctx.material;

    // `n_o_ch` never depends on `theta_c`; the effective-extraordinary half is
    // `theta_c`-dependent, so it is computed fresh every bounce by
    // `per_channel_effective_extraordinary_indices` from this cached `n_o_ch` and is
    // not evaluated here at all.
    let n_o_ch = per_channel_ordinary_indices(ctx);
    // Per-sample constants, read by every bounce. An isotropic material never reads a slot but
    // the hero's.
    let n_e_ch: [f32; NUM_CHANNELS] = std::array::from_fn(|k| {
        if ctx.is_anisotropic || k == ctx.hero_idx {
            material.extraordinary_index_at(ctx.lambdas[k], n_o_ch[k])
        } else {
            n_o_ch[k]
        }
    });

    let biaxial_ch = biaxial_indicatrices(material, &ctx.lambdas);
    let hero_indicatrix = biaxial_ch[ctx.hero_idx];
    let is_biaxial = hero_indicatrix.is_some();

    let abs_o = &material.absorption.o_ray;
    let abs_e = &material.absorption.e_ray;
    let abs_beta = material.absorption.beta_ray.as_deref();
    let alpha_o_ch: [f32; NUM_CHANNELS] = spectral_absorption_x8(abs_o, &ctx.lambdas);
    let alpha_e_ch: [f32; NUM_CHANNELS] = spectral_absorption_x8(abs_e, &ctx.lambdas);
    let alpha_beta_ch: [Option<f32>; NUM_CHANNELS] = if is_biaxial {
        abs_beta.map_or([None; NUM_CHANNELS], |bands| {
            spectral_absorption_x8(bands, &ctx.lambdas).map(Some)
        })
    } else {
        [None; NUM_CHANNELS]
    };
    let tensor_ch = channel_tensor_array(
        &alpha_o_ch,
        &alpha_e_ch,
        &alpha_beta_ch,
        ctx.c_axis,
        material.alpha_axis,
    );

    let colorless = tensor_ch.iter().all(|tensor| tensor.alpha == Vec3::ZERO);

    RayWavelengthCache {
        n_o_ch,
        n_e_ch,
        colorless,
        hero_indicatrix,
        biaxial_ch,
        tensor_ch,
        zoned: crate::optics::raytracer::zoned::build_zoned_cache(ctx, is_biaxial, prepared),
        tables: tables.cloned(),
    }
}

/// The material's biaxial indicatrix at each wavelength; all `None` without a call when the
/// material is not biaxial.
fn biaxial_indicatrices(
    material: &GemMaterial,
    lambdas: &[f32; NUM_CHANNELS],
) -> [Option<BiaxialIndicatrix>; NUM_CHANNELS] {
    if material.biaxial_delta_beta_alpha.is_none() {
        return [None; NUM_CHANNELS];
    }
    std::array::from_fn(|k| material.biaxial_indicatrix(lambdas[k]))
}

/// The per-channel absorption tensors: a channel with a `beta` coefficient takes the biaxial
/// frame, every other the uniaxial one. Each frame is built once and given each channel's
/// coefficients.
fn channel_tensor_array(
    alpha_o: &[f32; NUM_CHANNELS],
    alpha_e: &[f32; NUM_CHANNELS],
    alpha_beta: &[Option<f32>; NUM_CHANNELS],
    c_axis: Vec3,
    alpha_axis: Option<Vec3>,
) -> [AbsorptionTensor3; NUM_CHANNELS] {
    let uniaxial_frame = AbsorptionTensor3::uniaxial(0.0, 0.0, c_axis);
    let biaxial_frame = alpha_beta
        .iter()
        .any(Option::is_some)
        .then(|| AbsorptionTensor3::biaxial_oriented(0.0, 0.0, 0.0, c_axis, alpha_axis));
    std::array::from_fn(|k| match (alpha_beta[k], biaxial_frame) {
        (Some(beta), Some(frame)) => frame.with_alpha(Vec3::new(alpha_o[k], beta, alpha_e[k])),
        _ => uniaxial_frame.with_alpha(Vec3::new(alpha_o[k], alpha_o[k], alpha_e[k])),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(material: &GemMaterial, c_axis: Vec3) -> RayMaterialContext<'_> {
        RayMaterialContext {
            material,
            lambdas: [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0],
            hero_idx: 0,
            c_axis,
            is_anisotropic: material.biaxial_delta_beta_alpha.is_some()
                || material.birefringence_delta != 0.0,
            enable_internal_mode_coupling: true,
        }
    }

    fn bits(tensor: &AbsorptionTensor3) -> ([u32; 3], [u32; 9]) {
        (
            tensor.alpha.to_array().map(f32::to_bits),
            tensor.axes.to_cols_array().map(f32::to_bits),
        )
    }

    /// Each channel's cached tensor is the per-channel constructor's, `alpha` and all nine axis
    /// components by bits; the indicatrices are the material's own, and absent unless biaxial.
    #[test]
    fn the_cache_tensors_equal_the_per_channel_constructors() {
        for name in ["Sapphire", "Diamond", "Tanzanite"] {
            let material = GemMaterial::by_name(name).expect("built-in material");
            let ctx = context(&material, material.c_axis);
            let cache = build_ray_wavelength_cache(&ctx);
            let alpha_o = spectral_absorption_x8(&material.absorption.o_ray, &ctx.lambdas);
            let alpha_e = spectral_absorption_x8(&material.absorption.e_ray, &ctx.lambdas);
            let biaxial = material.biaxial_delta_beta_alpha.is_some();
            let beta = material.absorption.beta_ray.as_deref().filter(|_| biaxial);
            let alpha_beta = beta.map(|bands| spectral_absorption_x8(bands, &ctx.lambdas));
            if name == "Tanzanite" {
                assert!(alpha_beta.is_some(), "Tanzanite is biaxial with beta bands");
            }
            for k in 0..NUM_CHANNELS {
                let expected = alpha_beta.map_or_else(
                    || AbsorptionTensor3::uniaxial(alpha_o[k], alpha_e[k], ctx.c_axis),
                    |beta| {
                        AbsorptionTensor3::biaxial_oriented(
                            alpha_o[k],
                            beta[k],
                            alpha_e[k],
                            ctx.c_axis,
                            material.alpha_axis,
                        )
                    },
                );
                assert_eq!(bits(&cache.tensor_ch[k]), bits(&expected), "{name} ch {k}");
                let reference = material.biaxial_indicatrix(ctx.lambdas[k]);
                assert_eq!(
                    cache.biaxial_ch[k].is_some(),
                    biaxial,
                    "{name} indicatrix presence, ch {k}"
                );
                if let (Some(got), Some(want)) = (cache.biaxial_ch[k], reference) {
                    let indices =
                        |i: &BiaxialIndicatrix| [i.n_alpha, i.n_beta, i.n_gamma].map(f32::to_bits);
                    assert_eq!(indices(&got), indices(&want), "{name} indices, ch {k}");
                    assert_eq!(
                        got.axes.to_cols_array().map(f32::to_bits),
                        want.axes.to_cols_array().map(f32::to_bits),
                        "{name} axes, ch {k}"
                    );
                }
            }
        }
    }
}
