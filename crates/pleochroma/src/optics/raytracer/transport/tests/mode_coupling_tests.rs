//! O<->e mode re-coupling at internal reflections.

use super::super::{
    super::{
        NUM_CHANNELS,
        camera::{FacetFinish, Ray},
        environment::{EnvironmentSource, LightingPreset},
        intersect::build_plane_soa,
        refraction::{
            BounceRefractionGeometry, DirectionMatch, ExitSplitCtx, RayMaterialContext,
            RayWavelengthCache, build_ray_wavelength_cache, compute_bounce_refraction_geometry,
            context::ExitCollect, poynting_dir_for_mode,
        },
        sampling::hash_u32,
        scattering::NeeContext,
        surface::GroundParams,
        uniaxial_fresnel::{self, UniaxialFrame},
    },
    bounce::{apply_internal_mode_coupling, dispatch_bounce},
    inner::{build_ray_material_context, trace_spectral_ray_inner},
};
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
    optics::{materials::GemMaterial, polarization::StokesVector},
};
use glam::Vec3;

/// Builds the same `(k_hat, normal, frame)` shape `uniaxial_fresnel`'s own tests
/// use (`normal = -Z`, incidence in the XZ plane) so a `UniaxialFrame` can be built
/// directly from an incidence angle and optic axis, without a full bounce/geometry
/// setup.
fn frame_for(ang_deg: f32, c_axis: Vec3) -> (Vec3, Vec3, UniaxialFrame) {
    let theta = ang_deg.to_radians();
    let cos_i = theta.cos();
    let sin_i = theta.sin();
    let k_hat = Vec3::new(sin_i, 0.0, cos_i);
    let normal = Vec3::new(0.0, 0.0, -1.0);
    (
        k_hat,
        normal,
        UniaxialFrame::build(k_hat, normal, c_axis, cos_i, sin_i),
    )
}

/// `apply_internal_mode_coupling`'s relabeling probability uses the exact
/// closed-form `uniaxial_fresnel::internal_solve` Poynting-weighted split
/// `p_o = R_o / (R_o + R_e)` when the caller supplies one, rather than the
/// polarization-projection heuristic.
///
/// Mechanism-level check: for a moderate, non-degenerate uniaxial internal-
/// reflection geometry (25 degrees incidence, c-axis tilted off both the facet
/// normal and the incidence plane), compute `p_o` directly from `internal_solve`'s
/// own `R_o`/`R_e`, then check the empirical draw frequency over many seeds
/// reproduces that value (not a hard-coded 0.5) within binomial sampling error.
#[test]
fn internal_mode_coupling_draw_matches_exact_closed_form_split() {
    let lambdas = [589.3f32; NUM_CHANNELS];
    let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
    let ctx = build_ray_material_context(&zircon, lambdas, 0, true);
    let n_o = zircon.dispersion.evaluate(589.3);
    let n_e = zircon.extraordinary_index_at(589.3, n_o);

    let c_axis = Vec3::new(0.4, 0.5, 0.767_2).normalize();
    let (_, _, frame) = frame_for(25.0, c_axis);
    let sol = uniaxial_fresnel::internal_solve(n_o, n_o, n_e, c_axis, &frame, true);
    let ord_pow = sol.r_o.norm_sqr() * sol.flux_ro;
    let ext_pow = sol.r_e.norm_sqr() * sol.flux_re;
    let p_o_exact = ord_pow / (ord_pow + ext_pow).max(1e-12);

    let stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let mut extraordinary_count = 0u32;
    let trials = 20_000u32;
    for seed in 0..trials {
        if apply_internal_mode_coupling(
            &ctx,
            false,
            Vec3::X,
            Vec3::NEG_Z,
            &stokes,
            Some(p_o_exact),
            seed,
            3,
        ) {
            extraordinary_count += 1;
        }
    }
    let frac = f64::from(extraordinary_count) / f64::from(trials);
    let expected = f64::from(1.0 - p_o_exact);
    // 4-sigma binomial tolerance plus a floor for f32-vs-f64 conversion noise.
    let tol = 4.0f64.mul_add(
        (expected * (1.0 - expected) / f64::from(trials)).sqrt(),
        0.005,
    );
    assert!(
        (frac - expected).abs() < tol,
        "draw frequency should match the exact closed-form split p_o_exact={p_o_exact} \
         (expected extraordinary frac={expected}), got {frac} over {trials} trials \
         (tol={tol})"
    );
}

/// The exact split matters where the heuristic is wrong. At an incidence angle between the
/// ordinary and extraordinary modes' own critical angles, one mode is in genuine TIR while the
/// other only partially reflects. That is the sharpest asymmetry `R_o`/`R_e` can produce, and the
/// heuristic, which never looks at either reflectance, cannot represent it. The angle is found by
/// a sweep rather than a hand-derived critical angle.
#[test]
fn internal_mode_coupling_draw_is_strongly_biased_near_a_modes_own_critical_angle() {
    let lambdas = [589.3f32; NUM_CHANNELS];
    let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
    let ctx = build_ray_material_context(&zircon, lambdas, 0, true);
    let n_o = zircon.dispersion.evaluate(589.3);
    let n_e = zircon.extraordinary_index_at(589.3, n_o);
    let c_axis = Vec3::new(0.4, 0.5, 0.767_2).normalize();

    let mut best_angle = 0.0f32;
    let mut best_p_o = 0.5f32;
    let mut best_skew = 0.0f32;
    let steps: u16 = 4000;
    for i in 0..=steps {
        let ang = 20.0f32.mul_add(f32::from(i) / f32::from(steps), 20.0);
        let (_, _, frame) = frame_for(ang, c_axis);
        let sol = uniaxial_fresnel::internal_solve(n_o, n_o, n_e, c_axis, &frame, true);
        let ord_pow = sol.r_o.norm_sqr() * sol.flux_ro;
        let ext_pow = sol.r_e.norm_sqr() * sol.flux_re;
        let p_o = ord_pow / (ord_pow + ext_pow).max(1e-12);
        let skew = (p_o - 0.5).abs();
        if skew > best_skew {
            best_skew = skew;
            best_angle = ang;
            best_p_o = p_o;
        }
    }
    assert!(
        best_skew > 0.45,
        "test premise: sweep should find a strongly asymmetric angle between the \
         two modes' own critical angles -- best found: angle={best_angle} \
         p_o={best_p_o} skew={best_skew}"
    );

    let stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let mut extraordinary_count = 0u32;
    let trials = 20_000u32;
    for seed in 0..trials {
        if apply_internal_mode_coupling(
            &ctx,
            false,
            Vec3::X,
            Vec3::NEG_Z,
            &stokes,
            Some(best_p_o),
            seed,
            7,
        ) {
            extraordinary_count += 1;
        }
    }
    let frac = f64::from(extraordinary_count) / f64::from(trials);
    let expected = f64::from(1.0 - best_p_o);
    let tol = 4.0f64.mul_add(
        (expected * (1.0 - expected) / f64::from(trials)).sqrt(),
        0.005,
    );
    assert!(
        (frac - expected).abs() < tol,
        "at angle={best_angle} (p_o_exact={best_p_o}), draw frequency should match \
         expected={expected}, got {frac} over {trials} trials (tol={tol})"
    );
}

/// Sums `samples` traces of `trace_spectral_ray_inner` over seeds `seed_base + i`, once with
/// `enable_internal_mode_coupling` on and once off, with the same seed both times. Returns
/// `(sum_with, sum_without)`. Shared by the Zircon test and its Diamond null check.
fn sum_with_and_without_mode_coupling(
    material: &GemMaterial,
    ray: Ray,
    planes: &[GpuFacetPlane],
    plane_soa: &crate::simd::PlanesSoA32,
    env: EnvironmentSource<'_>,
    samples: u32,
    seed_base: u32,
) -> (Vec3, Vec3) {
    let mut sum_with = Vec3::ZERO;
    let mut sum_without = Vec3::ZERO;
    for i in 0..samples {
        let seed = seed_base + i;
        let hero_rand = (hash_u32(seed) as f32) / 4_294_967_295.0;
        sum_with += trace_spectral_ray_inner(
            ray,
            planes,
            plane_soa,
            &[],
            material,
            12,
            env,
            seed,
            hero_rand,
            None,
            true,
            true,
            false,
            None,
        );
        sum_without += trace_spectral_ray_inner(
            ray,
            planes,
            plane_soa,
            &[],
            material,
            12,
            env,
            seed,
            hero_rand,
            None,
            false,
            true,
            false,
            None,
        );
    }
    (sum_with, sum_without)
}

/// The decisive measurement: render the same real Zircon material (strongly birefringent:
/// `birefringence_delta` above 0.01) at the same ray and seeds,
/// averaged over many samples, with internal mode coupling forced on vs. off. Any
/// nonzero, reproducible difference is caused by exactly one thing: whether the
/// eigenmode governing internal TIR/reflect bounces is re-rolled after entry.
#[test]
fn internal_mode_coupling_changes_zircon_render() {
    let planes = StandardGemCuts::standard_round_brilliant();
    // Built once, reused across every call below -- `planes` is fixed for this test.
    let plane_soa = build_plane_soa(&planes);
    let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
    assert!(
        zircon.birefringence_delta.abs() > 0.01,
        "test assumes Zircon is strongly birefringent"
    );

    // Oblique ray (not aligned with c_axis == Y), 12 max_bounces -- produces real
    // internal TIR trains.
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.18, -1.0, 0.07).normalize(),
    };
    let env = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let samples = 256u32;

    let (sum_with, sum_without) =
        sum_with_and_without_mode_coupling(&zircon, ray, &planes, &plane_soa, env, samples, 1000);
    let mean_with = sum_with / samples as f32;
    let mean_without = sum_without / samples as f32;
    let diff = (mean_with - mean_without).length();
    assert!(
        diff > 1e-4,
        "internal mode coupling should measurably change Zircon's rendered XYZ \
         (mean_with={mean_with:?}, mean_without={mean_without:?}, diff={diff})"
    );

    // Null check: the identical comparison for a CUBIC (isotropic) material must
    // show exactly zero difference, proving this is the `is_anisotropic` gate.
    let diamond = GemMaterial::by_name("Diamond").expect("Diamond must be a built-in material");
    let (sum_with_diamond, sum_without_diamond) =
        sum_with_and_without_mode_coupling(&diamond, ray, &planes, &plane_soa, env, samples, 1000);
    assert_eq!(
        sum_with_diamond, sum_without_diamond,
        "Diamond (cubic, is_anisotropic == false) must be bit-identical with the flag \
         either way -- the mechanism must not leak into isotropic materials"
    );
}

/// Runs one internal-reflection bounce per seed in `0..trials` from the wave normal `k_in` and
/// checks that each leaves the ray along the Poynting direction of the reflected wave normal.
/// Returns whether any seed relabeled the extraordinary mode as ordinary, and how many seeds left
/// the mode extraordinary.
fn run_recoupling_trials(
    ctx: &RayMaterialContext<'_>,
    cache: &RayWavelengthCache,
    geo: &BounceRefractionGeometry,
    normal: Vec3,
    k_in: Vec3,
    lambdas: &[f32; NUM_CHANNELS],
    trials: u32,
) -> (bool, u32) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let env = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let mut split_radiance = [0.0f32; NUM_CHANNELS];
    let mut exit_ctx = ExitSplitCtx {
        plane_soa: &plane_soa,
        tools: &[],
        environment: env,
        studio_rig: None,
        observer: Vec3::ZERO,
        split_radiance: &mut split_radiance,
        enabled: false,
        compat: [u8::MAX; NUM_CHANNELS],
        split_mis_weight: 1.0,
        direction_match: DirectionMatch::default(),
        spectral_bases: ctx.lambdas.map(crate::renderer::env_map::SpectralBasis::at),
    };
    let nee = NeeContext {
        environment: env,
        plane_soa: &plane_soa,
        tools: &[],
        enabled: false,
        edge_band: None,
    };
    let mut collected = [0.0f32; NUM_CHANNELS];
    let mut saw_relabel = false;
    let mut extraordinary_after = 0u32;
    for seed in 0..trials {
        let mut stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
        let mut path_pdf = [1.0f32; NUM_CHANNELS];
        let mut radiance = [0.0f32; NUM_CHANNELS];
        let mut current_ray = Ray {
            origin: Vec3::ZERO,
            dir: k_in,
        };
        let mut current_k = k_in;
        let mut inside_gem = true;
        let mut is_extraordinary = true;
        let mut collect = ExitCollect {
            active: false,
            credit: true,
            entry_leaf_scale: 1.0,
            collected: &mut collected,
        };
        dispatch_bounce(
            ctx,
            cache,
            geo,
            Vec3::ZERO,
            normal,
            k_in.cross(normal).normalize(),
            (FacetFinish::Polished, GroundParams::DEFAULT),
            seed,
            0,
            &mut stokes,
            &mut path_pdf,
            &mut exit_ctx,
            &mut current_ray,
            &mut current_k,
            &mut inside_gem,
            &mut is_extraordinary,
            nee,
            lambdas,
            &mut radiance,
            None,
            &mut collect,
        );
        let expected = poynting_dir_for_mode(ctx, geo, current_k, true, is_extraordinary);
        assert!(
            (current_ray.dir - expected).length() < 1e-6,
            "seed {seed}: S' {:?} must be the Poynting direction of k' {current_k:?} for \
             is_extraordinary={is_extraordinary} ({expected:?})",
            current_ray.dir
        );
        saw_relabel |= !is_extraordinary;
        extraordinary_after += u32::from(is_extraordinary);
    }
    (saw_relabel, extraordinary_after)
}

/// After a total internal reflection the ray travels along the Poynting direction of the
/// reflected wave normal `k'` for the mode the re-coupling left, not the mode the bounce began
/// with. A seed that relabels the extraordinary mode as ordinary must leave `S' == k'`; one that
/// keeps it extraordinary must leave the walked-off direction.
///
/// The same bounces also show that the bounce passes the closed-form share to the re-coupling: over
/// the seeds the fraction left extraordinary is `1 - p_o`, with `p_o = R_o / (R_o + R_e)` of the
/// hero's own `internal_solve` at this geometry.
#[test]
fn internal_reflection_energy_direction_follows_the_recoupled_mode() {
    let mut zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
    zircon.c_axis = Vec3::new(0.3, 0.8, 0.5).normalize();
    let lambdas = [589.3f32; NUM_CHANNELS];
    let ctx = build_ray_material_context(&zircon, lambdas, 0, true);
    let cache = build_ray_wavelength_cache(&ctx);

    // A wave normal 60 degrees off the facet normal, past both modes' critical angle.
    let normal = Vec3::NEG_Y;
    let k_in = Vec3::new(0.75, 0.5, 0.433_013).normalize();
    let geo = compute_bounce_refraction_geometry(&ctx, &cache, normal, k_in, true, true);
    assert!(
        geo.sin2_t > 1.0,
        "test premise: the hero is in total internal reflection"
    );

    let trials = 20_000u32;
    // The hero's share of the ordinary mode, as `apply_tir_bounce` forms it for an extraordinary
    // incident mode (`internal_solve` takes the incident mode as `!is_extraordinary`).
    let frame = geo
        .uniaxial_frame
        .expect("test premise: Zircon is uniaxial, so the closed-form frame exists");
    let hero = ctx.hero_idx;
    let sol = uniaxial_fresnel::internal_solve(
        geo.n1_ch[hero],
        geo.n_o_ch[hero],
        geo.n_e_ch[hero],
        ctx.c_axis,
        &frame,
        false,
    );
    let ord_pow = sol.r_o.norm_sqr() * sol.flux_ro;
    let ext_pow = sol.r_e.norm_sqr() * sol.flux_re;
    let p_o_exact = ord_pow / (ord_pow + ext_pow).max(1e-12);
    let (saw_relabel, extraordinary_after) =
        run_recoupling_trials(&ctx, &cache, &geo, normal, k_in, &lambdas, trials);
    assert!(
        saw_relabel,
        "test premise: some seed must relabel the extraordinary mode as ordinary"
    );

    let frac = f64::from(extraordinary_after) / f64::from(trials);
    let expected = f64::from(1.0 - p_o_exact);
    // 4-sigma binomial tolerance plus a floor for f32-vs-f64 conversion noise.
    let tol = 4.0f64.mul_add(
        (expected * (1.0 - expected) / f64::from(trials)).sqrt(),
        0.005,
    );
    assert!(
        (frac - expected).abs() < tol,
        "the bounce must draw the re-coupled mode from the closed-form share p_o={p_o_exact} \
         (expected extraordinary frac={expected}), got {frac} over {trials} trials (tol={tol})"
    );
}
