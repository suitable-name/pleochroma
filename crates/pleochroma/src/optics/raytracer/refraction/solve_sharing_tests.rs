//! The solves one interface needs are made once and carried through the bounce.
//!
//! The closed-form uniaxial events count their boundary solves through
//! `uniaxial_fresnel::frame::boundary_solves` (a per-thread test counter, one per solve). The hero's
//! extraordinary index comes from the per-sample cache, so `theta_c_for_bounce` takes it as an
//! argument and evaluates no dispersion curve.

use super::{
    DirectionMatch,
    context::{
        BounceRay, BounceState, ExitCollect, ExitEvent, ExitSplitCtx, RayMaterialContext, RngDraw,
        UniaxialBounceContext,
    },
    geometry::{BounceRefractionGeometry, compute_bounce_refraction_geometry, theta_c_for_bounce},
    uniaxial_entry::oracle::apply_uniaxial_entry_bounce,
    uniaxial_internal::{
        apply_uniaxial_internal_reflect_channels, apply_uniaxial_internal_reflect_solved,
        solve_hero_internal, solve_internal_channels, uniaxial_exit_leaf_intensities,
    },
    wavelength_cache::build_ray_wavelength_cache,
};
use crate::optics::{
    materials::GemMaterial,
    polarization::StokesVector,
    raytracer::{
        DEFAULT_HEAD_SHADOW_DEG, NUM_CHANNELS,
        environment::EnvironmentSource,
        uniaxial_fresnel::frame::{UniaxialFrame, boundary_solves},
    },
};
use glam::Vec3;

const LAMBDAS: [f32; NUM_CHANNELS] = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];

/// The number of channels as the counter's type.
fn channels() -> u32 {
    u32::try_from(NUM_CHANNELS).expect("eight channels")
}

/// A uniaxial dispersive stone with an optic axis off every facet frame, hero channel 2.
fn uniaxial_context(material: &GemMaterial) -> RayMaterialContext<'_> {
    RayMaterialContext {
        material,
        lambdas: LAMBDAS,
        hero_idx: 2,
        c_axis: Vec3::new(0.3, 0.8, 0.5).normalize(),
        is_anisotropic: true,
        enable_internal_mode_coupling: true,
    }
}

/// The geometry of one bounce of a uniaxial stone, with the closed-form frame it carries.
fn bounce_geometry(
    ctx: &RayMaterialContext<'_>,
    normal: Vec3,
    k_hat: Vec3,
    inside_gem: bool,
) -> BounceRefractionGeometry {
    let cache = build_ray_wavelength_cache(ctx);
    let geo = compute_bounce_refraction_geometry(ctx, &cache, normal, k_hat, inside_gem, true);
    assert!(
        geo.uniaxial_frame.is_some(),
        "test premise: a uniaxial stone carries the closed-form frame"
    );
    geo
}

/// The hero's extraordinary index is an argument of `theta_c_for_bounce`, read from the
/// per-sample cache by the caller, so no dispersion curve is evaluated per bounce. A seed that
/// differs from the material's own curve moves the angle; the cached one gives the same angle every
/// time.
#[test]
fn theta_c_reads_the_cached_extraordinary_index_it_is_given() {
    let rutile = GemMaterial::by_name("Rutile").expect("built-in material");
    let ctx = RayMaterialContext {
        c_axis: Vec3::Y,
        ..uniaxial_context(&rutile)
    };
    let cache = build_ray_wavelength_cache(&ctx);
    let (n_o, n_e) = (cache.n_o_ch[ctx.hero_idx], cache.n_e_ch[ctx.hero_idx]);
    assert!(
        n_e - n_o > 0.1,
        "test premise: Rutile is strongly birefringent"
    );

    let normal = Vec3::Z;
    let k_hat = Vec3::new(0.5, 0.2, -0.84).normalize();
    let cos_i = (-k_hat).dot(normal);
    let angle = |n_e_seed: f32| {
        let (sin_t, cos_t) =
            theta_c_for_bounce(&ctx, normal, k_hat, cos_i, false, false, (n_o, n_e_seed));
        [sin_t.to_bits(), cos_t.to_bits()]
    };
    let own = angle(n_e);
    assert_eq!(own, angle(n_e), "the cached seed gives one angle");
    assert_ne!(own, angle(n_o), "the e-index seed is read, not replaced");
    assert_ne!(
        own,
        angle(n_e + 0.1),
        "the e-index seed is read, not replaced"
    );
}

/// The sine of the wave-normal angle to the optic axis is exact on the axis and
/// accurate beside it. A wave normal along the axis gives `(0.0, 1.0)` bit for bit; at 1e-3 rad
/// from the axis the sine (computed from the cosine without inverse trigonometry, factored to
/// avoid the cancellation of `sqrt(1 - cos^2)`) is within 2 ULP of the f64 reference, and
/// `sin^2 + cos^2` is 1 within 2 ULP. The unfactored `sqrt(1 - cos * cos)` loses most of its bits
/// there, so the test fails on it.
#[test]
fn theta_c_is_exact_on_the_axis_and_accurate_beside_it() {
    let rutile = GemMaterial::by_name("Rutile").expect("built-in material");
    let ctx = RayMaterialContext {
        c_axis: Vec3::Y,
        ..uniaxial_context(&rutile)
    };
    let cache = build_ray_wavelength_cache(&ctx);
    let seed = (cache.n_o_ch[ctx.hero_idx], cache.n_e_ch[ctx.hero_idx]);
    let normal = Vec3::Z;
    // Inside the gem the angle is read directly from the tracked wave normal.
    let angle = |k_hat: Vec3| theta_c_for_bounce(&ctx, normal, k_hat, 0.5, true, false, seed);

    let on_axis = angle(ctx.c_axis);
    assert_eq!(
        [on_axis.0.to_bits(), on_axis.1.to_bits()],
        [0.0f32.to_bits(), 1.0f32.to_bits()],
        "on the axis the angle is exactly (0, 1)"
    );

    let offset = 1.0e-3_f32;
    let k_hat = Vec3::new(offset.sin(), offset.cos(), 0.0);
    let (sin_t, cos_t) = angle(k_hat);
    // The f64 reference of the very f32 wave normal that was passed in.
    let cos_ref = f64::from(k_hat.y);
    let sin_ref = ((1.0 - cos_ref) * (1.0 + cos_ref)).sqrt();
    let ulp = f64::from(f32::from_bits(sin_t.to_bits() + 1) - sin_t);
    assert!(
        (f64::from(sin_t) - sin_ref).abs() <= 2.0 * ulp,
        "sin {sin_t} against {sin_ref}, ulp {ulp}"
    );
    assert_eq!(f64::from(cos_t), cos_ref, "the cosine is |k . c|");
    let sin_sq = f64::from(sin_t).powi(2);
    let cos_sq = f64::from(cos_t).powi(2);
    let norm_error = (sin_sq + cos_sq - 1.0).abs();
    assert!(
        norm_error <= 2.0 * f64::from(f32::EPSILON),
        "sin^2 + cos^2 is off by {norm_error}"
    );
}

/// An exit context with no facets and no splitting: the entry event reads only its Stokes state.
fn exit_context<'a>(
    plane_soa: &'a crate::simd::PlanesSoA32,
    split_radiance: &'a mut [f32; NUM_CHANNELS],
) -> ExitSplitCtx<'a> {
    ExitSplitCtx {
        plane_soa,
        tools: crate::geometry::tool::PreparedTools::none(),
        environment: EnvironmentSource::Studio {
            preset: crate::optics::LightingPreset::RingLights,
            exposure: 1.0,
            light_yaw: 0.0,
            light_pitch: 0.85,
            backdrop: 0.0,
            surface_glare: 1.0,
            tray_shadow: None,
            tray_mirror: None,
            head_shadow_deg: DEFAULT_HEAD_SHADOW_DEG,
            sky_axis: Vec3::Y,
        },
        studio: None,
        observer: Vec3::ZERO,
        split_radiance,
        enabled: false,
        compat: [u8::MAX; NUM_CHANNELS],
        field_solve_failures: crate::optics::raytracer::FieldSolveFailures::NONE,
        split_mis_weight: 1.0,
        rounded_edges: false,
        direction_match: DirectionMatch::default(),
        spectral_bases: LAMBDAS.map(crate::renderer::env_map::SpectralBasis::at),
    }
}

/// An exit-collection entry event solves the entry boundary once per channel (the
/// hero's solve is reused by the reflect and the transmit loop), not the 17 solves of a hero pair
/// solved three times and every channel solved once for each loop.
#[test]
fn collected_uniaxial_entry_solves_each_channel_once() {
    let zircon = GemMaterial::by_name("Zircon").expect("built-in material");
    let ctx = uniaxial_context(&zircon);
    let normal = Vec3::Z;
    let k_hat = Vec3::new(0.3, 0.1, -1.0).normalize();
    let geo = bounce_geometry(&ctx, normal, k_hat, false);
    let frame = geo.uniaxial_frame.expect("checked by bounce_geometry");
    let ubctx = UniaxialBounceContext {
        ctx: &ctx,
        geo: &geo,
        frame: &frame,
    };

    let plane_soa = crate::simd::PlanesSoA32::from_normals_d(std::iter::empty(), 0);
    let mut split_radiance = [0.0f32; NUM_CHANNELS];
    let mut exit_ctx = exit_context(&plane_soa, &mut split_radiance);
    let mut exit_event = ExitEvent {
        exit: &mut exit_ctx,
        hit_point: Vec3::ZERO,
    };
    let mut stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let mut path_pdf = [1.0f32; NUM_CHANNELS];
    let mut state = BounceState {
        stokes: &mut stokes,
        path_pdf: &mut path_pdf,
        hero_mode: &mut None,
    };
    let mut collected = [0.0f32; NUM_CHANNELS];
    let mut collect = ExitCollect {
        active: true,
        // No leaf is credited, so the event reads no environment.
        credit: false,
        entry_leaf_scale: 1.0,
        collected: &mut collected,
    };

    let before = boundary_solves();
    let _ = apply_uniaxial_entry_bounce(
        &ubctx,
        BounceRay { k_hat, normal },
        RngDraw {
            rng_seed: 7,
            bounce: 0,
        },
        &mut state,
        &mut exit_event,
        Some(&mut collect),
    );
    assert_eq!(boundary_solves() - before, channels());
}

/// At a collected uniaxial interior event the seven companion channels are solved once
/// for the exit leaves and the reflect loop together, and a reflect-only event solves them once.
/// Sharing the solves does not change the reflect result.
#[test]
fn uniaxial_internal_event_solves_the_companions_once() {
    let zircon = GemMaterial::by_name("Zircon").expect("built-in material");
    let ctx = uniaxial_context(&zircon);
    let normal = Vec3::NEG_Y;
    let k_hat = Vec3::new(0.4, 0.9, 0.17).normalize();
    let geo = bounce_geometry(&ctx, normal, k_hat, true);
    let frame = geo.uniaxial_frame.expect("checked by bounce_geometry");
    let ubctx = UniaxialBounceContext {
        ctx: &ctx,
        geo: &geo,
        frame: &frame,
    };
    let original = [StokesVector::new(0.7, 0.2, -0.1, 0.05); NUM_CHANNELS];

    let before = boundary_solves();
    let (hero_solve, _) = solve_hero_internal(&ubctx, true);
    assert_eq!(boundary_solves() - before, 1, "the hero is solved once");
    let solves = solve_internal_channels(&ubctx, &hero_solve);
    assert_eq!(
        boundary_solves() - before,
        channels(),
        "the hero's solve is reused, the seven companions are solved"
    );

    // The exit leaves and the reflect loop read the solves in hand.
    let mut shared_stokes = original;
    let mut shared_pdf = [1.0f32; NUM_CHANNELS];
    let _ = uniaxial_exit_leaf_intensities(&ubctx, &solves, &shared_stokes);
    apply_uniaxial_internal_reflect_solved(
        &ubctx,
        hero_solve.r_branch,
        &solves,
        &mut BounceState {
            stokes: &mut shared_stokes,
            path_pdf: &mut shared_pdf,
            hero_mode: &mut None,
        },
    );
    assert_eq!(
        boundary_solves() - before,
        channels(),
        "the leaves and the reflect loop solve nothing more"
    );

    // The reflect-only event solves the companions once and gives the same state.
    let mut own_stokes = original;
    let mut own_pdf = [1.0f32; NUM_CHANNELS];
    let before_reflect = boundary_solves();
    apply_uniaxial_internal_reflect_channels(
        &ubctx,
        &hero_solve,
        &mut BounceState {
            stokes: &mut own_stokes,
            path_pdf: &mut own_pdf,
            hero_mode: &mut None,
        },
    );
    assert_eq!(boundary_solves() - before_reflect, channels() - 1);
    let bits = |s: &StokesVector| [s.i, s.q, s.u, s.v].map(f32::to_bits);
    for k in 0..NUM_CHANNELS {
        assert_eq!(bits(&own_stokes[k]), bits(&shared_stokes[k]), "channel {k}");
        assert_eq!(own_pdf[k].to_bits(), shared_pdf[k].to_bits(), "channel {k}");
    }
}

/// The closed-form frame is built from the context's optic axis (`ctx.c_axis`), the axis the
/// solver is called with, not from `material.c_axis`: a context whose two differ gets a frame
/// whose direction cosines are those of `ctx.c_axis`.
#[test]
fn uniaxial_frame_uses_the_context_optic_axis_not_the_material_one() {
    let zircon = GemMaterial::by_name("Zircon").expect("built-in material");
    let ctx = uniaxial_context(&zircon);
    assert!(
        ctx.c_axis.dot(zircon.c_axis) < 0.999,
        "test premise: the context axis differs from the material's"
    );
    let normal = Vec3::NEG_Y;
    let k_hat = Vec3::new(0.4, 0.9, 0.17).normalize();
    let geo = bounce_geometry(&ctx, normal, k_hat, true);
    let frame = geo.uniaxial_frame.expect("checked by bounce_geometry");
    let expected = UniaxialFrame::build(k_hat, normal, ctx.c_axis, geo.cos_i);
    assert_eq!(frame.alpha.to_bits(), expected.alpha.to_bits());
    assert_eq!(frame.beta.to_bits(), expected.beta.to_bits());
    assert_eq!(frame.gamma.to_bits(), expected.gamma.to_bits());
}

/// At a uniaxial interior reflect a channel past its own critical angle reflects all of its
/// energy, so its `path_pdf` factor is exactly 1 (as in the isotropic and TIR reflect paths) and is
/// not multiplied by the clamp maximum; a channel below its critical angle keeps its factor.
#[test]
fn uniaxial_reflect_leaves_the_path_pdf_of_a_channel_past_its_critical_angle_at_one() {
    let zircon = GemMaterial::by_name("Zircon").expect("built-in material");
    let ctx = uniaxial_context(&zircon);
    let mut geo = bounce_geometry(
        &ctx,
        Vec3::NEG_Y,
        Vec3::new(0.4, 0.9, 0.17).normalize(),
        true,
    );
    let frame = geo.uniaxial_frame.expect("checked by bounce_geometry");
    let past = 5;
    {
        let ubctx = UniaxialBounceContext {
            ctx: &ctx,
            geo: &geo,
            frame: &frame,
        };
        let (hero_solve, _) = solve_hero_internal(&ubctx, true);
        let solves = solve_internal_channels(&ubctx, &hero_solve);
        geo.sin2_t_ch = [0.5; NUM_CHANNELS];
        geo.sin2_t_ch[past] = 1.5;
        let ubctx = UniaxialBounceContext {
            ctx: &ctx,
            geo: &geo,
            frame: &frame,
        };
        let mut stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
        let mut path_pdf = [1.0f32; NUM_CHANNELS];
        apply_uniaxial_internal_reflect_solved(
            &ubctx,
            hero_solve.r_branch,
            &solves,
            &mut BounceState {
                stokes: &mut stokes,
                path_pdf: &mut path_pdf,
                hero_mode: &mut None,
            },
        );
        for (k, pdf) in path_pdf.iter().enumerate() {
            if k == past {
                assert_eq!(pdf.to_bits(), 1.0f32.to_bits(), "channel {k}");
            } else {
                assert!(*pdf < 1.0, "channel {k}: {pdf}");
            }
        }
    }
}

#[test]
fn crystal_collection_keeps_companion_exit_when_the_hero_is_totally_reflected() {
    use super::{
        apply_collect_bounce,
        context::{BounceContext, PathModeState},
    };

    let material = GemMaterial::new_custom("two-sided critical angle", 1.8, 0.0, 3e-5, [0.0; 3]);
    let ctx = RayMaterialContext {
        c_axis: Vec3::Y,
        is_anisotropic: crate::renderer::buffers::is_anisotropic(&material),
        ..uniaxial_context(&material)
    };
    assert!(
        ctx.is_anisotropic,
        "weak material takes the crystal transport path"
    );
    assert_eq!(
        crate::renderer::buffers::GpuGemMaterial::encode(&material)
            .dispersion
            .is_anisotropic,
        1
    );
    let mut cache = build_ray_wavelength_cache(&ctx);
    let other = (ctx.hero_idx + 1) % NUM_CHANNELS;
    cache.n_o_ch[other] = 1.55;
    cache.n_e_ch[other] = 1.550_03;
    let k_hat = Vec3::new(0.6, 0.0, 0.8);
    let normal = Vec3::NEG_Z;
    let geo = compute_bounce_refraction_geometry(&ctx, &cache, normal, k_hat, true, false);
    let bctx = BounceContext {
        ctx: &ctx,
        cache: &cache,
        geo: &geo,
    };
    let planes = crate::simd::PlanesSoA32::from_normals_d(std::iter::empty(), 0);
    let env = crate::renderer::env_map::EnvironmentMap::uniform(1, 1, [1.0; 3]);
    let mut split = [0.0; NUM_CHANNELS];
    let mut cx = exit_context(&planes, &mut split);
    cx.environment = EnvironmentSource::hdr(&env);
    let mut event = ExitEvent {
        exit: &mut cx,
        hit_point: Vec3::ZERO,
    };
    let mut stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let mut densities = [1.0; NUM_CHANNELS];
    let mut leaf = [0.0; NUM_CHANNELS];
    let (_, _, inside, update, _) = apply_collect_bounce(
        &bctx,
        BounceRay { k_hat, normal },
        PathModeState {
            current_plane_normal: Vec3::Y,
            inside_gem: true,
            is_extraordinary: false,
        },
        RngDraw {
            rng_seed: 7,
            bounce: 0,
        },
        &mut BounceState {
            stokes: &mut stokes,
            path_pdf: &mut densities,
            hero_mode: &mut None,
        },
        &mut event,
        &mut ExitCollect {
            active: true,
            credit: true,
            entry_leaf_scale: 1.0,
            collected: &mut leaf,
        },
    );
    let n2 = 1.55_f64;
    let cos_i = 0.8_f64;
    let sin_t = n2 * 0.6;
    let cos_t = (-sin_t).mul_add(sin_t, 1.0).sqrt();
    let r_p = (-n2).mul_add(cos_t, cos_i) / n2.mul_add(cos_t, cos_i);
    let expected = (-r_p).mul_add(r_p, 1.0)
        * f64::from(crate::renderer::env_map::rgb_to_spectral_radiance(
            [1.0; 3],
            LAMBDAS[other],
        ));
    assert!(inside && update.is_some());
    assert_eq!(leaf[ctx.hero_idx].to_bits(), 0);
    assert!((f64::from(leaf[other]) - expected).abs() <= 2e-6);
    assert!(
        leaf.iter()
            .enumerate()
            .all(|(k, &v)| k == other || v == 0.0)
    );
    assert!(densities[other] > 0.0 && densities[other] < 1.0);
}

fn normal_flux(n_o: f32, n_e: f32, q: f32) -> [f32; 3] {
    let r = |n: f32| ((n - 1.0) / (n + 1.0)).powi(2);
    let s = 1.0_f32.midpoint(q);
    let p = 1.0_f32.midpoint(-q);
    [
        s.mul_add(r(n_e), p * r(n_o)),
        p * (1.0 - r(n_o)),
        s * (1.0 - r(n_e)),
    ]
}

fn normal_proposal(n_o: f32, n_e: f32, collecting: bool) -> [f32; 3] {
    let [a, b, c] = normal_flux(n_o, n_e, 0.0);
    if collecting {
        [0.0, 0.98 * b / (b + c) + 0.01, 0.98 * c / (b + c) + 0.01]
    } else {
        [a, b, c].map(|p| 0.98_f32.mul_add(p, 0.02 / 3.0))
    }
}

/// The first seed below 4096 whose bounce-0 branch draw lies strictly inside `(below, above)`,
/// with a margin of 1e-5 on both sides.
fn seed_selecting(below: f32, above: f32) -> u32 {
    use crate::optics::raytracer::sampling::{FRESNEL_BRANCH_STREAM, unit_draw};

    (0..4096)
        .find(|&seed| {
            let draw = unit_draw(seed, 0, FRESNEL_BRANCH_STREAM);
            below + 1e-5 < draw && draw < above - 1e-5
        })
        .expect("nonzero probability has a seed")
}

#[test]
fn crystal_entry_estimators_use_the_selected_flux_and_each_wavelengths_proposal() {
    use super::{
        apply_collect_bounce, apply_partial_fresnel_bounce,
        context::{BounceContext, PathModeState},
    };

    let material = GemMaterial::new_custom("mode-resolved estimator", 1.6, 0.0, 0.6, [0.0; 3]);
    let ctx = RayMaterialContext {
        c_axis: Vec3::Y,
        ..uniaxial_context(&material)
    };
    let mut cache = build_ray_wavelength_cache(&ctx);
    let other = (ctx.hero_idx + 1) % NUM_CHANNELS;
    cache.n_o_ch[other] = 1.45;
    cache.n_e_ch[other] = 1.91;
    let k_hat = Vec3::Z;
    let normal = Vec3::NEG_Z;
    let geo = compute_bounce_refraction_geometry(&ctx, &cache, normal, k_hat, false, false);
    let bctx = BounceContext {
        ctx: &ctx,
        cache: &cache,
        geo: &geo,
    };
    let ray = BounceRay { k_hat, normal };
    let mode = PathModeState {
        current_plane_normal: Vec3::Y,
        inside_gem: false,
        is_extraordinary: false,
    };
    let planes = crate::simd::PlanesSoA32::from_normals_d(std::iter::empty(), 0);
    let env = crate::renderer::env_map::EnvironmentMap::uniform(1, 1, [1.0; 3]);
    let q = 0.4;
    for collecting in [false, true] {
        let hero_p = normal_proposal(1.6, 2.2, collecting);
        let other_p = normal_proposal(1.45, 1.91, collecting);
        for chosen in usize::from(collecting)..3 {
            let below: f32 = hero_p[..chosen].iter().sum();
            let above = below + hero_p[chosen];
            let seed = seed_selecting(below, above);
            let mut split = [0.0; NUM_CHANNELS];
            let mut cx = exit_context(&planes, &mut split);
            cx.environment = EnvironmentSource::hdr(&env);
            let mut exit = ExitEvent {
                exit: &mut cx,
                hit_point: Vec3::ZERO,
            };
            let mut stokes = [StokesVector::new(1.0, q, 0.0, 0.0); NUM_CHANNELS];
            let mut pdf = [1.0; NUM_CHANNELS];
            pdf[other] = 0.5;
            let mut leaf = [0.0; NUM_CHANNELS];
            let mut state = BounceState {
                stokes: &mut stokes,
                path_pdf: &mut pdf,
                hero_mode: &mut None,
            };
            let rng = RngDraw {
                rng_seed: seed,
                bounce: 0,
            };
            let (_, _, inside, update, _) = if collecting {
                apply_collect_bounce(
                    &bctx,
                    ray,
                    mode,
                    rng,
                    &mut state,
                    &mut exit,
                    &mut ExitCollect {
                        active: true,
                        credit: true,
                        entry_leaf_scale: 1.0,
                        collected: &mut leaf,
                    },
                )
            } else {
                apply_partial_fresnel_bounce(&bctx, ray, mode, rng, &mut state, &mut exit)
            };
            assert_eq!(inside, chosen > 0);
            assert_eq!(update, (chosen > 0).then_some(chosen == 2));
            assert!((pdf[ctx.hero_idx] - hero_p[chosen]).abs() <= 2e-6);
            assert!((-0.5_f32).mul_add(other_p[chosen], pdf[other]).abs() <= 2e-6);
            let physical = normal_flux(1.45, 1.91, q);
            assert!((stokes[other].i - physical[chosen] / hero_p[chosen]).abs() <= 2e-6);
            if collecting {
                let spec =
                    crate::renderer::env_map::rgb_to_spectral_radiance([1.0; 3], LAMBDAS[other]);
                assert!(
                    (-(spec * physical[0]))
                        .mul_add(8.0 / 7.5, leaf[other])
                        .abs()
                        <= 2e-6
                );
            } else {
                assert!(leaf.iter().all(|&value| value == 0.0));
            }
        }
    }
}
