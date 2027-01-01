//! A failed boundary field solve is a typed outcome that is counted, not an empty response.

use std::cell::Cell;

use glam::Vec3;

use super::{SolveOutcome, apply_crystal_bounce_with, evaluate_with};
use crate::optics::{
    materials::GemMaterial,
    polarization::StokesVector,
    raytracer::{
        DEFAULT_HEAD_SHADOW_DEG, FieldSolveFailures, NUM_CHANNELS,
        environment::EnvironmentSource,
        refraction::{
            BounceContext, BounceRay, BounceState, DirectionMatch, ExitEvent, ExitSplitCtx,
            PathModeState, RayMaterialContext, RngDraw,
            boundary::{BoundaryFailure, solve_crystal_boundary_checked},
            build_ray_wavelength_cache, compute_bounce_refraction_geometry,
        },
    },
};

const LAMBDAS: [f32; NUM_CHANNELS] = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];

/// The solver fails in the field solve for the call number `fail_at` (calls run in channel
/// order), and gives the real answer otherwise.
fn failing_at(
    fail_at: usize,
) -> impl Fn(
    super::BoundaryIncident,
    super::BoundaryCrystal,
) -> Result<super::BoundaryChannels, BoundaryFailure> {
    let calls = Cell::new(0usize);
    move |incident, crystal| {
        let call = calls.get();
        calls.set(call + 1);
        if call == fail_at {
            Err(BoundaryFailure::FieldSolve)
        } else {
            solve_crystal_boundary_checked(incident, crystal)
        }
    }
}

/// An exit-split context over an empty stone under the ring-lights studio, with the split
/// disabled and no failures counted, writing its split radiance into `split`.
fn ring_lights_exit_ctx<'a>(
    planes: &'a crate::simd::PlanesSoA32,
    split: &'a mut [f32; NUM_CHANNELS],
) -> ExitSplitCtx<'a> {
    ExitSplitCtx {
        plane_soa: planes,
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
        split_radiance: split,
        enabled: false,
        compat: [u8::MAX; NUM_CHANNELS],
        field_solve_failures: FieldSolveFailures::NONE,
        split_mis_weight: 1.0,
        rounded_edges: false,
        direction_match: DirectionMatch::default(),
        spectral_bases: LAMBDAS.map(crate::renderer::env_map::SpectralBasis::at),
    }
}

/// The boundary solver of one crystal bounce.
type Solve<'a> = dyn Fn(
        super::BoundaryIncident,
        super::BoundaryCrystal,
    ) -> Result<super::BoundaryChannels, BoundaryFailure>
    + 'a;

/// One crystal bounce of unpolarized unit light with `solve`: the failures it added to the
/// path, and every channel's Stokes vector and density after it.
fn bounce_with(
    bctx: &BounceContext<'_, '_>,
    ray: BounceRay,
    mode: PathModeState,
    solve: &Solve<'_>,
) -> (
    FieldSolveFailures,
    [StokesVector; NUM_CHANNELS],
    [f32; NUM_CHANNELS],
) {
    let planes = crate::simd::PlanesSoA32::from_normals_d(std::iter::empty(), 0);
    let mut split = [0.0f32; NUM_CHANNELS];
    let mut exit_ctx = ring_lights_exit_ctx(&planes, &mut split);
    let mut event = ExitEvent {
        exit: &mut exit_ctx,
        hit_point: Vec3::ZERO,
    };
    let mut stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let mut pdf = [1.0f32; NUM_CHANNELS];
    let mut state = BounceState {
        stokes: &mut stokes,
        path_pdf: &mut pdf,
        hero_mode: &mut None,
    };
    let draw = RngDraw {
        rng_seed: 7,
        bounce: 0,
    };
    let _ = apply_crystal_bounce_with(bctx, (ray, mode, draw), &mut state, &mut event, None, solve);
    (event.exit.field_solve_failures, stokes, pdf)
}

/// Every early return of the WGSL `crystal_boundary` says how the solve
/// ended, and the two kinds are told apart. Fails when a return hands back an unmarked empty
/// boundary.
#[test]
fn every_dropped_boundary_of_the_shader_is_marked() {
    let source =
        include_str!("../../../../renderer/shaders/transport_physics/07e_crystal_boundary.wgsl");
    let body = source
        .split_once("fn crystal_boundary(")
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .map(|(body, _)| body)
        .expect("the shader declares crystal_boundary");
    assert_eq!(
        body.matches("return crystal_dropped(CRYSTAL_INCIDENT_NOT_FINITE);")
            .count(),
        1
    );
    assert_eq!(
        body.matches("return crystal_dropped(CRYSTAL_SOLVE_FAILED);")
            .count(),
        2
    );
    // Rule C: a finite wave without incident flux is reflected into itself, not dropped. The
    // three marked returns, that one and the solved one: there is no other.
    assert_eq!(
        body.matches("return crystal_reflected_into_itself(")
            .count(),
        1
    );
    assert_eq!(body.matches("return ").count(), 5);
}

/// A solve with a non-finite incident wave (`NonFiniteIncident`) loses the
/// channel's light, so it is counted, and apart from the failed field solves. Fails when the
/// outcome is dropped from the count or filed as a failed solve.
#[test]
fn a_solve_of_a_non_finite_incident_wave_is_counted_apart() {
    let material = GemMaterial::new_custom("mode-resolved estimator", 1.6, 0.0, 0.6, [0.0; 3]);
    let ctx = RayMaterialContext {
        material: &material,
        lambdas: LAMBDAS,
        hero_idx: 2,
        c_axis: Vec3::Y,
        is_anisotropic: true,
        enable_internal_mode_coupling: true,
    };
    let cache = build_ray_wavelength_cache(&ctx);
    let (k_hat, normal) = (Vec3::Z, Vec3::NEG_Z);
    let geo = compute_bounce_refraction_geometry(&ctx, &cache, normal, k_hat, false, false);
    let bctx = BounceContext {
        ctx: &ctx,
        cache: &cache,
        geo: &geo,
    };
    let mode = PathModeState {
        current_plane_normal: Vec3::Y,
        inside_gem: false,
        is_extraordinary: false,
    };
    let evaluation = evaluate_with(&bctx, BounceRay { k_hat, normal }, mode, None, |_, _| {
        Err(BoundaryFailure::NonFiniteIncident)
    });
    let lost = evaluation.field_solve_failures();
    for k in 0..NUM_CHANNELS {
        assert_eq!(
            (lost.channel(k), lost.non_finite_incident_channel(k)),
            (0, 1),
            "channel {k}"
        );
    }
    assert_eq!(lost.total(), 8);
    assert!(!lost.is_clean());
}

/// Rule C: a wave without incident flux (in a render a companion color at a flat angle; here a
/// wave that leaves the normal's side) is reflected into itself in every channel: all of the
/// light stays and nothing is counted. Fails on a solver that answers `NonFiniteIncident` (every channel dark and counted).
#[test]
fn a_solve_without_incident_flux_keeps_its_light() {
    let material = GemMaterial::new_custom("mode-resolved estimator", 1.6, 0.0, 0.6, [0.0; 3]);
    let ctx = RayMaterialContext {
        material: &material,
        lambdas: LAMBDAS,
        hero_idx: 2,
        c_axis: Vec3::Y,
        is_anisotropic: true,
        enable_internal_mode_coupling: true,
    };
    let cache = build_ray_wavelength_cache(&ctx);
    let (k_hat, normal) = (Vec3::new(0.6, 0.0, -0.8), Vec3::NEG_Z);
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
    let (failures, stokes, pdf) = bounce_with(&bctx, ray, mode, &solve_crystal_boundary_checked);
    assert_eq!(failures, FieldSolveFailures::NONE);
    for k in 0..NUM_CHANNELS {
        assert!(
            (stokes[k].intensity() - 1.0).abs() <= 1e-6,
            "channel {k}: {:?}",
            stokes[k]
        );
        assert_eq!(pdf[k].to_bits(), 1.0f32.to_bits(), "channel {k}");
    }
}

/// A failed field solve of one channel gives that channel `FieldSolveFailed` (and only it), the
/// crystal bounce adds exactly that many to the thread's failure count, and the real solver at the
/// same pose reports none. With only an empty response for the channel and a
/// `tracing::warn!`, nothing downstream could tell the failure from an evanescent channel.
#[test]
fn an_injected_field_solve_failure_is_typed_and_counted() {
    let material = GemMaterial::new_custom("mode-resolved estimator", 1.6, 0.0, 0.6, [0.0; 3]);
    let ctx = RayMaterialContext {
        material: &material,
        lambdas: LAMBDAS,
        hero_idx: 2,
        c_axis: Vec3::Y,
        is_anisotropic: true,
        enable_internal_mode_coupling: true,
    };
    let cache = build_ray_wavelength_cache(&ctx);
    let (k_hat, normal) = (Vec3::Z, Vec3::NEG_Z);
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

    let evaluation = evaluate_with(&bctx, ray, mode, None, failing_at(ctx.hero_idx));
    for (k, outcome) in evaluation.outcomes.iter().enumerate() {
        let expected = if k == ctx.hero_idx {
            SolveOutcome::FieldSolveFailed
        } else {
            SolveOutcome::Solved
        };
        assert_eq!(*outcome, expected, "channel {k}");
    }
    assert!(
        evaluation.responses[ctx.hero_idx]
            .channels
            .iter()
            .all(Option::is_none)
    );
    let expected = {
        let mut failures = FieldSolveFailures::NONE;
        failures.record(ctx.hero_idx);
        failures
    };
    assert_eq!(evaluation.field_solve_failures(), expected);

    let run = |solve: &Solve<'_>| bounce_with(&bctx, ray, mode, solve);
    let (failures, _, _) = run(&failing_at(ctx.hero_idx));
    assert_eq!(failures, expected, "the injected failure is counted");
    let (clean_failures, clean_stokes, clean_pdf) = run(&solve_crystal_boundary_checked);
    assert_eq!(
        clean_failures,
        FieldSolveFailures::NONE,
        "the real solver fails nowhere here"
    );
    // A failed companion channel loses its own output only; every other
    // channel is bit for bit the clean one.
    let companion = 5;
    let (failures, stokes, pdf) = run(&failing_at(companion));
    assert_eq!(failures.total(), 1);
    assert_eq!(failures.channel(companion), 1);
    assert!(
        clean_stokes[companion].intensity() > 0.0,
        "the control carries light in that channel"
    );
    assert_eq!(stokes[companion].intensity().to_bits(), 0);
    for k in (0..NUM_CHANNELS).filter(|&k| k != companion) {
        assert_eq!(
            stokes[k].intensity().to_bits(),
            clean_stokes[k].intensity().to_bits(),
            "channel {k}"
        );
        assert_eq!(pdf[k].to_bits(), clean_pdf[k].to_bits(), "channel {k}");
    }
}
