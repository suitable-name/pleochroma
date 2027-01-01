//! Internal mode conversion at polished interfaces and isolated checks of the legacy relabel draw.

use super::super::{
    super::{
        NUM_CHANNELS,
        camera::{FacetFinish, Ray},
        environment::LightingPreset,
        intersect::build_plane_soa,
        refraction::{
            DirectionMatch, ExitSplitCtx, R_UNPOL_SELECT_MIN, build_ray_wavelength_cache,
            compute_bounce_refraction_geometry, context::ExitCollect,
        },
        sampling::{FRESNEL_BRANCH_STREAM, hash_u32, unit_draw},
        scattering::NeeContext,
        surface::GroundParams,
        uniaxial_fresnel::{self, UniaxialFrame},
    },
    TraceRay, TraceRequest,
    bounce::{
        BounceEvent, BounceRayState, ModeCoupling, apply_internal_mode_coupling, dispatch_bounce,
    },
    inner::{TraceSwitches, build_ray_material_context, trace_spectral_ray_inner},
};
use crate::{
    geometry::{
        cuts::StandardGemCuts,
        tool::{PreparedTools, StoneGeometry},
    },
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
        UniaxialFrame::build(k_hat, normal, c_axis, cos_i),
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
            ModeCoupling {
                ctx: &ctx,
                is_biaxial: false,
                current_plane_normal: Vec3::X,
                new_k: Vec3::NEG_Z,
                stokes: &stokes,
                exact_p_o: Some(p_o_exact),
            },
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
///
/// The geometry of this row lies far from the heuristic share (see
/// `the_mode_coupling_tests_include_a_geometry_far_from_the_heuristic_share`), so a bounce that
/// ignored `exact_p_o` and used the heuristic fails the frequency check here.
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
            ModeCoupling {
                ctx: &ctx,
                is_biaxial: false,
                current_plane_normal: Vec3::X,
                new_k: Vec3::NEG_Z,
                stokes: &stokes,
                exact_p_o: Some(best_p_o),
            },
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

/// The geometry of the strongly biased row (the sweep's most skewed incidence angle
/// of Zircon) has an exact ordinary share at least 0.2 away from the share the heuristic draws
/// without `exact_p_o`; both numbers are in the failure text. Were the two close, the exact-share
/// tests could not tell the closed form from the heuristic.
#[test]
fn the_mode_coupling_tests_include_a_geometry_far_from_the_heuristic_share() {
    let lambdas = [589.3f32; NUM_CHANNELS];
    let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
    let ctx = build_ray_material_context(&zircon, lambdas, 0, true);
    let n_o = zircon.dispersion.evaluate(589.3);
    let n_e = zircon.extraordinary_index_at(589.3, n_o);
    let c_axis = Vec3::new(0.4, 0.5, 0.767_2).normalize();
    let mut p_o_exact = 0.5f32;
    let mut best_skew = 0.0f32;
    let steps: u16 = 4000;
    for i in 0..=steps {
        let ang = 20.0f32.mul_add(f32::from(i) / f32::from(steps), 20.0);
        let (_, _, frame) = frame_for(ang, c_axis);
        let sol = uniaxial_fresnel::internal_solve(n_o, n_o, n_e, c_axis, &frame, true);
        let ord_pow = sol.r_o.norm_sqr() * sol.flux_ro;
        let ext_pow = sol.r_e.norm_sqr() * sol.flux_re;
        let p_o = ord_pow / (ord_pow + ext_pow).max(1e-12);
        if (p_o - 0.5).abs() > best_skew {
            best_skew = (p_o - 0.5).abs();
            p_o_exact = p_o;
        }
    }
    let stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let trials = 20_000u32;
    let mut extraordinary = 0u32;
    for seed in 0..trials {
        extraordinary += u32::from(apply_internal_mode_coupling(
            ModeCoupling {
                ctx: &ctx,
                is_biaxial: false,
                current_plane_normal: Vec3::X,
                new_k: Vec3::NEG_Z,
                stokes: &stokes,
                exact_p_o: None,
            },
            seed,
            7,
        ));
    }
    let heuristic_share = 1.0 - f64::from(extraordinary) / f64::from(trials);
    let distance = (f64::from(p_o_exact) - heuristic_share).abs();
    assert!(
        distance >= 0.2,
        "the exact share p_o_exact={p_o_exact} is only {distance} from the heuristic share \
         {heuristic_share}"
    );
}

/// A polished trace must be identical for each seed when toggling the legacy relabel switch.
/// Physical conversion in Zircon is exercised directly in the internal-boundary tests below.
#[test]
fn polished_render_ignores_the_legacy_relabel_switch() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
    let diamond = GemMaterial::by_name("Diamond").expect("Diamond must be a built-in material");
    assert!(zircon.birefringence_delta.abs() > 0.01);
    assert_eq!(diamond.birefringence_delta.to_bits(), 0.0f32.to_bits());

    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.18, -1.0, 0.07).normalize(),
    };
    let env = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    for material in [&zircon, &diamond] {
        let mut saw_radiance = false;
        for seed in 1000..1256 {
            let hero_rand = crate::optics::raytracer::unit_from_u32(hash_u32(seed));
            let request = TraceRequest::new(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: 12,
                    environment: env,
                    rng_seed: seed,
                    hero_rand,
                },
                StoneGeometry::planes_only(&planes),
                &plane_soa,
                PreparedTools::none(),
                &[],
            );
            let trace = |enable_relabel| {
                trace_spectral_ray_inner(
                    request,
                    material,
                    TraceSwitches::branching(enable_relabel, true, false),
                    (None, None),
                )
            };
            let on = trace(true);
            let off = trace(false);
            assert!(on.is_finite(), "seed {seed}: non-finite radiance {on:?}");
            saw_radiance |= on.max_element() > 0.0;
            assert_eq!(
                on.to_array().map(f32::to_bits),
                off.to_array().map(f32::to_bits),
                "seed {seed}: a polished bounce already resolved the outgoing mode"
            );
        }
        assert!(
            saw_radiance,
            "the trace must return light from the environment"
        );
    }
}

/// Phase index and surface-normal direction of the extraordinary wave-normal ellipsoid.
/// The ordinary wave-normal sphere has a parallel energy direction.
fn mode_surface(k: Vec3, axis: Vec3, n_o: f32, n_e: f32, extraordinary: bool) -> (f32, Vec3) {
    if !extraordinary {
        return (n_o, k);
    }
    let parallel = k.dot(axis) * axis;
    let gradient = parallel / n_o.powi(2) + (k - parallel) / n_e.powi(2);
    (k.dot(gradient).sqrt().recip(), gradient.normalize())
}

#[derive(Clone, Copy)]
struct BranchOracle {
    power: [f32; 3],
    proposal: [f32; 3],
    incoming_index: f32,
    n_o: f32,
    n_e: f32,
}

/// The independent closed-form solver eliminates the outgoing air field before
/// matching the two reflected modes. Its crystal modes both propagate in these fixtures.
fn branch_oracle(
    material: &GemMaterial,
    frame: &UniaxialFrame,
    k_in: Vec3,
    incident_extraordinary: bool,
    air_open: bool,
    lambda: f32,
) -> BranchOracle {
    let n_o = material.dispersion.evaluate(lambda);
    let n_e = material.extraordinary_index_at(lambda, n_o);
    let axis = material.c_axis;
    let (incoming_index, _) = mode_surface(k_in, axis, n_o, n_e, incident_extraordinary);
    let tangential = incoming_index * frame.sin_i;
    assert_eq!(tangential < 1.0, air_open, "air dispersion support");
    assert!(
        tangential < n_o.min(n_e),
        "both crystal surfaces must have a propagating reflected mode"
    );
    let sol = uniaxial_fresnel::internal_solve(
        incoming_index,
        n_o,
        n_e,
        axis,
        frame,
        !incident_extraordinary,
    );
    let power = [
        sol.t_s
            .norm_sqr()
            .mul_add(sol.flux_ts, sol.t_p.norm_sqr() * sol.flux_tp)
            / sol.flux_inc,
        sol.r_o.norm_sqr() * sol.flux_ro / sol.flux_inc,
        sol.r_e.norm_sqr() * sol.flux_re / sol.flux_inc,
    ];
    let total = power.iter().sum::<f32>();
    assert!((total - 1.0).abs() <= 2e-6, "closed-form fluxes {power:?}");
    // A channel of exactly zero power (an evanescent air channel, or a dark
    // propagating one) gets no proposal mass and is not counted in the uniform share, so the
    // uniform part is spread over the channels that carry power.
    let open = power.map(|p| p > 0.0);
    let open_count = open.iter().filter(|&&is_open| is_open).count() as f32;
    let uniform = R_UNPOL_SELECT_MIN / open_count;
    let blend = |p| (1.0 - R_UNPOL_SELECT_MIN).mul_add(p / total, uniform);
    let proposal = std::array::from_fn(|i| if open[i] { blend(power[i]) } else { 0.0 });
    assert_eq!(power[0] > 0.0, air_open, "air support in the fixture");
    BranchOracle {
        power,
        proposal,
        incoming_index,
        n_o,
        n_e,
    }
}

struct InternalBounceResult {
    branch: usize,
    wave: Vec3,
    ray: Ray,
    stokes: [StokesVector; NUM_CHANNELS],
    path_pdf: [f32; NUM_CHANNELS],
}

const PREFIX_PDF: [f32; NUM_CHANNELS] = [0.25, 0.5, 0.25, 0.5, 0.25, 0.5, 0.25, 0.5];
const INCIDENT_FLUX: f32 = 0.75;
const BOUNCE: u32 = 3;

fn dispatch_internal(
    event: &BounceEvent<'_>,
    exit: &mut ExitSplitCtx<'_>,
    k_in: Vec3,
    incident_extraordinary: bool,
) -> InternalBounceResult {
    let mut stokes = [StokesVector::unpolarized(INCIDENT_FLUX); NUM_CHANNELS];
    let mut path_pdf = PREFIX_PDF;
    let mut ray = Ray {
        origin: Vec3::ZERO,
        dir: k_in,
    };
    let mut wave = k_in;
    let mut inside = true;
    let mut extraordinary = incident_extraordinary;
    let carry = dispatch_bounce(
        event,
        BounceRayState {
            stokes: &mut stokes,
            path_pdf: &mut path_pdf,
            exit,
            current_ray: &mut ray,
            current_k: &mut wave,
            inside_gem: &mut inside,
            is_extraordinary: &mut extraordinary,
            hero_mode: &mut None,
            radiance: &mut [0.0; NUM_CHANNELS],
            collect: &mut ExitCollect {
                active: false,
                credit: true,
                entry_leaf_scale: 1.0,
                collected: &mut [0.0; NUM_CHANNELS],
            },
        },
    );
    assert!(carry.is_none());
    InternalBounceResult {
        branch: if inside {
            1 + usize::from(extraordinary)
        } else {
            0
        },
        wave,
        ray,
        stokes,
        path_pdf,
    }
}

/// Use the inverse RNG hash to pick an actual seed inside each interval of the
/// independent categorical proposal. Several positions exercise each branch
/// without estimates of frequencies or ambiguity at a floating-point boundary.
fn seed_in_interval(lower: f32, upper: f32, fraction: f32) -> u32 {
    let target_draw = fraction.mul_add(upper - lower, lower);
    let target_hash = crate::cast::f64_to_u32(f64::from(target_draw) * 4_294_967_296.0);
    let seed = inverse_hash_u32(target_hash) ^ hash_u32(BOUNCE ^ FRESNEL_BRANCH_STREAM);
    let draw = unit_draw(seed, BOUNCE, FRESNEL_BRANCH_STREAM);
    assert!((lower..upper).contains(&draw), "seed {seed}: draw={draw}");
    seed
}

fn assert_internal_direction(
    event: &BounceEvent<'_>,
    k_in: Vec3,
    result: &InternalBounceResult,
    oracle: BranchOracle,
) {
    let normal = event.normal;
    let wave = result.wave;
    let (index, energy) = if result.branch == 0 {
        assert!(result.ray.dir.dot(normal) < 0.0);
        (1.0, wave)
    } else {
        assert!(result.ray.dir.dot(normal) > 0.0);
        mode_surface(
            wave,
            event.ctx.c_axis,
            oracle.n_o,
            oracle.n_e,
            result.branch == 2,
        )
    };
    assert!(
        (result.ray.dir - energy).length() < 1e-6,
        "seed {}: branch {} must follow S(k, mode)={energy:?}, got {:?}",
        event.rng_seed,
        result.branch,
        result.ray.dir
    );
    if result.branch == 2 {
        // The walk-off of a reflected extraordinary wave is geometry: about
        // `|k.c| * (n_e^2 / n_o^2 - 1)` radians, small when the wave normal is nearly
        // perpendicular to the optic axis (this fixture's reflected normal is). The fixed floor
        // of 1e-3 sat at that size, so the floor is the independent oracle's own walk-off: the
        // fixture must have a measurable one, and the ray must carry at least half of it.
        let oracle_walk_off = (energy - wave).length();
        assert!(
            oracle_walk_off > 1e-4,
            "fixture premise: walk-off {oracle_walk_off}"
        );
        assert!(
            (result.ray.dir - wave).length() > 0.5 * oracle_walk_off,
            "missing extraordinary walk-off"
        );
    }
    let tangential = |k: Vec3| k - normal * k.dot(normal);
    let difference = index * tangential(wave) - oracle.incoming_index * tangential(k_in);
    assert!(
        difference.length() < 1e-6,
        "seed {}: tangential k differs by {difference:?}",
        event.rng_seed
    );
}

fn assert_internal_weights(
    result: &InternalBounceResult,
    oracles: &[BranchOracle; NUM_CHANNELS],
    seed: u32,
) {
    let branch = result.branch;
    let p_hero = oracles[0].proposal[branch];
    for (k, oracle) in oracles.iter().enumerate() {
        let prefix = PREFIX_PDF[k];
        let p_k = oracle.proposal[branch];
        assert!(
            (result.path_pdf[k] / prefix - p_k).abs() <= 2e-6,
            "seed {seed}, channel {k}, branch {branch}: expected proposal {p_k}, PDF {}",
            result.path_pdf[k]
        );
        let reconstructed = result.stokes[k].i * p_hero / INCIDENT_FLUX;
        assert!(
            (reconstructed - oracle.power[branch]).abs() <= 2e-6,
            "seed {seed}, channel {k}, branch {branch}: expected flux {}, got {reconstructed}",
            oracle.power[branch]
        );
    }
}

fn enumerate_internal_branches(
    material: &GemMaterial,
    k_in: Vec3,
    incident_extraordinary: bool,
    air_open: bool,
) -> [f32; 3] {
    let normal = Vec3::NEG_Y;
    let lambdas = [589.3, 588.3, 589.3, 588.3, 589.3, 588.3, 589.3, 588.3];
    let ctx = build_ray_material_context(material, lambdas, 0, true);
    let cache = build_ray_wavelength_cache(&ctx);
    let geo = compute_bounce_refraction_geometry(
        &ctx,
        &cache,
        normal,
        k_in,
        true,
        incident_extraordinary,
    );
    assert_eq!(
        geo.sin2_t <= 1.0,
        air_open,
        "test requires the stated air support"
    );
    let frame = UniaxialFrame::build(k_in, normal, ctx.c_axis, (-k_in).dot(normal));
    let oracles = lambdas.map(|lambda| {
        branch_oracle(
            material,
            &frame,
            k_in,
            incident_extraordinary,
            air_open,
            lambda,
        )
    });
    if air_open {
        assert!(
            (oracles[0].proposal[0] - oracles[1].proposal[0]).abs() > 2e-6,
            "the subcritical fixture needs distinct hero and companion proposals"
        );
    }

    let plane_soa = build_plane_soa(&[]);
    let env = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let spectral_bases = lambdas.map(crate::renderer::env_map::SpectralBasis::at);
    let nee = NeeContext {
        environment: env,
        plane_soa: &plane_soa,
        tools: PreparedTools::none(),
        enabled: false,
        edge_band: None,
        sun_key_dir: None,
        spectral_bases,
    };
    let mut exit = ExitSplitCtx {
        plane_soa: &plane_soa,
        tools: PreparedTools::none(),
        environment: env,
        studio: None,
        observer: Vec3::ZERO,
        split_radiance: &mut [0.0; NUM_CHANNELS],
        enabled: false,
        compat: [u8::MAX; NUM_CHANNELS],
        field_solve_failures: crate::optics::raytracer::FieldSolveFailures::NONE,
        split_mis_weight: 1.0,
        rounded_edges: false,
        direction_match: DirectionMatch::default(),
        spectral_bases,
    };
    let mut event = BounceEvent {
        ctx: &ctx,
        cache: &cache,
        geo: &geo,
        hit_point: Vec3::ZERO,
        normal,
        current_plane_normal: frame.s_axis,
        finish: FacetFinish::Polished,
        ground: GroundParams::DEFAULT,
        rng_seed: 0,
        bounce: BOUNCE,
        nee,
        lambdas: &lambdas,
        incoming_light_mis: None,
    };
    assert_every_branch_draw(
        &mut event,
        &mut exit,
        k_in,
        incident_extraordinary,
        air_open,
        &oracles,
    );
    oracles[0].power
}

/// Draws every branch the hero proposes at three seeds of its interval and checks the draw.
fn assert_every_branch_draw(
    event: &mut BounceEvent<'_>,
    exit: &mut ExitSplitCtx<'_>,
    k_in: Vec3,
    incident_extraordinary: bool,
    air_open: bool,
    oracles: &[BranchOracle; NUM_CHANNELS],
) {
    let mut lower = 0.0;
    for (branch, probability) in oracles[0].proposal.into_iter().enumerate() {
        if probability == 0.0 {
            assert!(
                (branch == 0 && !air_open)
                    || oracles[0].power[branch].to_bits() == 0.0f32.to_bits(),
                "only an evanescent air channel or a channel of exactly zero power is omitted"
            );
            continue;
        }
        let upper = lower + probability;
        for fraction in [0.125, 0.5, 0.875] {
            event.rng_seed = seed_in_interval(lower, upper, fraction);
            let result = dispatch_internal(event, exit, k_in, incident_extraordinary);
            assert_eq!(
                result.branch, branch,
                "seed {}: incorrect draw",
                event.rng_seed
            );
            assert_internal_direction(event, k_in, &result, oracles[0]);
            assert_internal_weights(&result, oracles, event.rng_seed);
        }
        lower = upper;
    }
}

fn tilted_zircon() -> GemMaterial {
    let mut zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
    zircon.c_axis = Vec3::new(0.3, 0.8, 0.5).normalize();
    assert!(zircon.birefringence_delta.abs() > 0.01);
    zircon
}

/// Total internal reflection both preserves and converts an
/// extraordinary incident mode, with the proper energy direction for each.
#[test]
fn internal_reflection_energy_direction_follows_the_recoupled_mode() {
    let k_in = Vec3::new(0.75, 0.5, 0.433_013).normalize();
    let [_, ordinary, extraordinary] =
        enumerate_internal_branches(&tilted_zircon(), k_in, true, false);
    assert!(
        ordinary > 2e-6,
        "the ordinary channel must carry converted flux"
    );
    assert!(
        extraordinary > 2e-6,
        "the extraordinary channel must carry retained flux"
    );
}

/// A subcritical interface leaves both reflected crystal channels
/// and the transmitted air channel open. The extraordinary ray keeps its walk-off.
#[test]
fn sub_critical_internal_reflection_keeps_the_walk_off_of_the_final_mode() {
    let k_in = Vec3::new(0.4, 0.9, 0.17).normalize();
    let [air, ordinary, extraordinary] =
        enumerate_internal_branches(&tilted_zircon(), k_in, true, true);
    assert!(air > 2e-6 && ordinary > 2e-6 && extraordinary > 2e-6);
}

/// The optic axis, wave normal and facet normal share the XY plane. The ordinary
/// field points along Z and the extraordinary field lies in XY, so the two
/// boundary systems decouple. The dark extraordinary direction still propagates.
///
/// The dark channel has exactly zero power, so it gets no proposal mass (the
/// ordinary channel is drawn with probability 1). That is unbiased: every technique's `path_pdf`
/// factor is its own proposal of the chosen branch, so a technique that cannot draw the dark
/// branch also has weight 0 there, and a technique with flux in it draws it.
#[test]
fn dark_propagating_reflection_gets_no_proposal_and_carries_no_flux() {
    let mut zircon = tilted_zircon();
    zircon.c_axis = Vec3::new(0.3, 0.8, 0.0).normalize();
    let k_in = Vec3::new(0.75, 0.5, 0.0).normalize();
    let [_, ordinary, extraordinary] = enumerate_internal_branches(&zircon, k_in, false, false);
    assert!((ordinary - 1.0).abs() <= 2e-6);
    assert_eq!(extraordinary.to_bits(), 0.0f32.to_bits());
}

/// The multiplicative inverse of the odd `a` modulo `2^32` (Newton's iteration).
fn inverse_mod_2_32(a: u32) -> u32 {
    let mut inv = a;
    for _ in 0..5 {
        inv = inv.wrapping_mul(2u32.wrapping_sub(a.wrapping_mul(inv)));
    }
    inv
}

/// The `x` with `hash_u32(x) == y`: `hash_u32` is a bijection (two odd multiplications and two
/// xor-shifts), so each step is undone in reverse order.
fn inverse_hash_u32(y: u32) -> u32 {
    let mut x = y;
    x ^= x >> 16;
    x = x.wrapping_mul(inverse_mod_2_32(0xc2b2_ae35));
    x ^= x >> 13;
    x ^= x >> 26;
    x.wrapping_mul(inverse_mod_2_32(0x85eb_ca6b))
}

/// The top hash (`u32::MAX`, whose plain quotient is exactly `1.0`) converts to
/// `LARGEST_BELOW_ONE`, so the mode-coupling draw never selects the extraordinary mode when the
/// ordinary share is 1.0, the case where the reflected extraordinary mode carries no flux.
#[test]
fn the_top_draw_never_selects_a_mode_that_carries_no_flux() {
    use super::super::super::sampling::{
        LARGEST_BELOW_ONE, MODE_COUPLING_STREAM, discrete_draw, unit_draw,
    };
    let bounce = 3;
    let seed = inverse_hash_u32(u32::MAX) ^ hash_u32(bounce ^ MODE_COUPLING_STREAM);
    assert_eq!(hash_u32(inverse_hash_u32(0x1234_5678)), 0x1234_5678);
    assert_eq!(discrete_draw(seed, bounce, MODE_COUPLING_STREAM), u32::MAX);
    assert_eq!(
        unit_draw(seed, bounce, MODE_COUPLING_STREAM).to_bits(),
        LARGEST_BELOW_ONE.to_bits(),
        "test premise: the top hash converts to the largest value below one, not 1.0"
    );
    let lambdas = [589.3f32; NUM_CHANNELS];
    let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
    let ctx = build_ray_material_context(&zircon, lambdas, 0, true);
    let stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let pick = |p_o: f32| {
        apply_internal_mode_coupling(
            ModeCoupling {
                ctx: &ctx,
                is_biaxial: false,
                current_plane_normal: Vec3::X,
                new_k: Vec3::NEG_Z,
                stokes: &stokes,
                exact_p_o: Some(p_o),
            },
            seed,
            bounce,
        )
    };
    assert!(
        !pick(1.0),
        "a share of 1.0 for the ordinary mode leaves no flux for the extraordinary one"
    );
    assert!(
        pick(0.5),
        "the largest draw still selects it when it carries flux"
    );
}

/// The entry-mode choice of the refraction code (`uniaxial_entry.rs`, `dispatch.rs`) uses
/// the same `[0, 1)` draw. The largest draw (`LARGEST_BELOW_ONE`) must pick the extraordinary
/// mode when the ordinary share is 0 (the ordinary mode carries no flux) and never when it is 1.
#[test]
fn the_top_entry_draw_never_selects_an_ordinary_mode_without_flux() {
    use super::super::super::sampling::{LARGEST_BELOW_ONE, split_selects_extraordinary};
    let top = LARGEST_BELOW_ONE;
    assert!(
        split_selects_extraordinary(top, 0.0),
        "an ordinary share of 0 leaves no flux for the ordinary mode"
    );
    assert!(split_selects_extraordinary(0.0, 0.0));
    assert!(!split_selects_extraordinary(top, 1.0));
    assert!(!split_selects_extraordinary(0.0, 1.0));
    assert!(split_selects_extraordinary(0.2, 0.5));
    assert!(!split_selects_extraordinary(0.7, 0.5));
    assert!(
        !split_selects_extraordinary(top, 0.5),
        "the largest draw still selects the ordinary mode when it carries flux"
    );
}
