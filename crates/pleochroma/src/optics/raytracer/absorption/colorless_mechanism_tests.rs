//! A colorless stone takes the shortcut of the absorption path, which reads neither its
//! tensors nor an eigen direction.
//!
//! The bit-identity of the shortcut against the full evaluation is pinned by
//! `colorless_shortcut_tests` in the parent module. The two tests here pin the mechanism: the
//! cache of a colorless stone is given the tensors of a tinted one, so a path that still
//! evaluated them would dim the light, and the shortcut does not.

use super::*;
use crate::optics::{materials::GemMaterial, raytracer::refraction::build_ray_wavelength_cache};

const LAMBDAS: [f32; NUM_CHANNELS] = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];

fn context(material: &GemMaterial) -> RayMaterialContext<'_> {
    RayMaterialContext {
        material,
        lambdas: LAMBDAS,
        hero_idx: 0,
        c_axis: Vec3::Y,
        is_anisotropic: false,
        enable_internal_mode_coupling: true,
    }
}

/// The cache of a colorless stone with the absorption tensors of a tinted stone put in.
fn colorless_cache_with_tinted_tensors(
    clear: &GemMaterial,
    tinted: &GemMaterial,
) -> RayWavelengthCache {
    let mut cache = build_ray_wavelength_cache(&context(clear));
    assert!(cache.colorless, "test premise: the stone is colorless");
    let tinted_cache = build_ray_wavelength_cache(&context(tinted));
    assert!(!tinted_cache.colorless, "test premise: the stone is tinted");
    cache.tensor_ch = tinted_cache.tensor_ch;
    cache
}

/// The alphas of a colorless stone are zeros without a read of its tensors or an eigen
/// direction. Evaluated, the planted tensors would give a non-zero alpha in every channel.
#[test]
fn colorless_alphas_do_not_read_the_tensors() {
    let clear = GemMaterial::new_custom("clear probe", 1.62, 0.01, 0.0, [0.0, 0.0, 0.0]);
    let tinted = GemMaterial::new_custom("tinted probe", 1.62, 0.01, 0.0, [0.3, 0.6, 0.9]);
    let ctx = context(&clear);
    let cache = colorless_cache_with_tinted_tensors(&clear, &tinted);
    let k_hat = Vec3::new(0.3, -0.9, 0.2).normalize();

    let axes = AbsorptionAxes::of_solved(&ctx, &cache, k_hat, false, None);
    assert!(
        cache
            .tensor_ch
            .iter()
            .any(|tensor| axes.alpha(tensor) > 0.0),
        "test premise: the planted tensors absorb"
    );
    assert_eq!(
        channel_absorption_alphas_solved(&ctx, &cache, k_hat, false, None),
        [0.0; NUM_CHANNELS]
    );
}

/// A colorless stone leaves the Stokes vectors bit for bit as they were, whatever tensors
/// the cache holds, because `apply_absorption_solved` returns before the exponential.
#[test]
fn colorless_absorption_returns_before_any_evaluation() {
    let clear = GemMaterial::new_custom("clear probe", 1.62, 0.01, 0.0, [0.0, 0.0, 0.0]);
    let tinted = GemMaterial::new_custom("tinted probe", 1.62, 0.01, 0.0, [0.3, 0.6, 0.9]);
    let ctx = context(&clear);
    let cache = colorless_cache_with_tinted_tensors(&clear, &tinted);
    let k_hat = Vec3::new(0.3, -0.9, 0.2).normalize();
    let original = [StokesVector::new(0.7, 0.2, -0.1, 0.05); NUM_CHANNELS];

    let planted = channel_absorption_alphas_solved(
        &context(&tinted),
        &build_ray_wavelength_cache(&context(&tinted)),
        k_hat,
        false,
        None,
    );
    assert!(
        planted.iter().any(|&alpha| alpha * 1.3 > 1e-3),
        "test premise: the tinted stone dims the light"
    );

    let mut out = original;
    apply_absorption_solved(&ctx, &cache, (k_hat, false, None), 1.3, &mut out);
    let bits = |s: &StokesVector| [s.i, s.q, s.u, s.v].map(f32::to_bits);
    for (k, (got, want)) in out.iter().zip(&original).enumerate() {
        assert_eq!(bits(got), bits(want), "channel {k}");
    }
}

/// A colored isotropic stone has no shortcut to the plain channel alpha. The alphas are the
/// midpoint of the two quadratic forms built from `AbsorptionAxes::of_solved`, bit for bit, and at least
/// one (direction, channel) pair differs from the plain eigen-absorption alpha, which is why the
/// kernel and the CPU compute the averaged form.
#[test]
fn a_colored_isotropic_stone_keeps_the_averaged_quadratic_forms() {
    let spinel = GemMaterial::by_name("Spinel").expect("Spinel must be a built-in material");
    let ctx = context(&spinel);
    let cache = build_ray_wavelength_cache(&ctx);
    assert!(!cache.colorless, "test premise: Spinel is colored");

    // A fixed golden-spiral grid of 96 unit wave normals over the sphere.
    let count = 96_u32;
    let golden = core::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    let mut pairs = 0_u32;
    let mut differing = 0_u32;
    for i in 0..count {
        let y = 1.0 - 2.0 * (i as f32 + 0.5) / count as f32;
        let y_sq = y * y;
        let ring = (1.0 - y_sq).sqrt();
        let phi = golden * i as f32;
        let k_hat = Vec3::new(ring * phi.cos(), y, ring * phi.sin()).normalize();

        let AbsorptionAxes::Unpolarized(eigen_a, eigen_b) =
            AbsorptionAxes::of_solved(&ctx, &cache, k_hat, false, None)
        else {
            panic!("an isotropic stone averages both eigen directions");
        };
        let got = channel_absorption_alphas_solved(&ctx, &cache, k_hat, false, None);
        for (k, tensor) in cache.tensor_ch.iter().enumerate() {
            let want = f32::midpoint(
                tensor.quadratic_form(eigen_a),
                tensor.quadratic_form(eigen_b),
            );
            assert_eq!(
                got[k].to_bits(),
                want.to_bits(),
                "direction {i} channel {k}"
            );
            let plain = tensor.alpha.x;
            assert_eq!(
                (plain.to_bits(), plain.to_bits()),
                (tensor.alpha.y.to_bits(), tensor.alpha.z.to_bits()),
                "test premise: Spinel has equal eigen-absorptions, channel {k}"
            );
            pairs += 1;
            differing += u32::from(got[k].to_bits() != plain.to_bits());
        }
    }
    assert_eq!(pairs, 768, "the loop runs over the whole grid");
    assert!(
        differing > 0,
        "none of the {pairs} (direction, channel) pairs differs from the plain alpha; the reason absorption.rs gives for having no shortcut would be false"
    );
}

/// The hero's extraordinary index of the absorption axes is the cached `n_e_ch[hero]`,
/// not a fresh dispersion evaluation. `zoned::segment_optical_depths` builds its axes through the
/// same `AbsorptionAxes::of_solved`, so this pins the zoned path too. The cache entry is moved far from
/// the material's own value; the axes follow it, and differ from the untouched cache's axes.
#[test]
fn absorption_axes_read_the_cached_extraordinary_index() {
    let quartz = GemMaterial::by_name("Quartz").expect("built-in material");
    let ctx = RayMaterialContext {
        is_anisotropic: true,
        ..context(&quartz)
    };
    let cache = build_ray_wavelength_cache(&ctx);
    assert!(
        cache.hero_indicatrix.is_none(),
        "test premise: a uniaxial stone"
    );
    let mut moved = build_ray_wavelength_cache(&ctx);
    moved.n_e_ch[ctx.hero_idx] = cache.n_o_ch[ctx.hero_idx] + 0.5;
    let k_hat = Vec3::new(0.5, -0.7, 0.3).normalize();

    let axes_of = |c: &RayWavelengthCache| {
        let AbsorptionAxes::Assigned(e_hat) = AbsorptionAxes::of_solved(&ctx, c, k_hat, true, None)
        else {
            panic!("a uniaxial stone reads the assigned mode's field direction");
        };
        e_hat
    };
    let expected = assigned_mode_e_field_uniaxial(
        k_hat,
        ctx.c_axis,
        true,
        moved.n_o_ch[ctx.hero_idx],
        moved.n_e_ch[ctx.hero_idx],
    );
    assert_eq!(axes_of(&moved), expected);
    assert!(
        axes_of(&moved).distance(axes_of(&cache)) > 1e-3,
        "test premise: the moved index changes the direction"
    );
}
