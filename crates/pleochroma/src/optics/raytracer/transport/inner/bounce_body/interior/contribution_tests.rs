use super::{
    super::super::{TraceScene, TraceSwitches},
    *,
};
use crate::{
    geometry::{
        plane::GpuFacetPlane,
        tool::{PreparedTools, ToolPrimitive},
    },
    optics::{
        absorption::AbsorptionBand,
        fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        inclusions::{FamilyKind, InclusionSet, ResolvedFamily},
        materials::{AbsorptionUnit, GemMaterial},
        raytracer::{
            camera::Ray, environment::EnvironmentSource, estimator::Estimator,
            intersect::build_plane_soa, refraction::DirectionMatch, surface::SurfaceScene,
        },
    },
    renderer::env_map::EnvironmentMap,
};

struct Fixture {
    planes: Vec<GpuFacetPlane>,
    soa: crate::simd::PlanesSoA32,
    tools: PreparedTools,
    fluorescence: Fluorescence,
    map: EnvironmentMap,
}

impl Fixture {
    fn new() -> Self {
        let planes: Vec<_> = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .into_iter()
        .map(|normal| GpuFacetPlane::new(normal, -1.0))
        .collect();
        Self {
            soa: build_plane_soa(&planes),
            planes,
            tools: PreparedTools::empty(),
            fluorescence: Fluorescence::new(vec![FluorescentEmitter {
                excitation: vec![AbsorptionBand::new(450.5, 0.02, 30.0)],
                emission: vec![EmissionBand::new(650.0, 1.0, 1.0)],
                quantum_yield: 1.0,
            }]),
            map: EnvironmentMap::uniform(4, 2, [0.0, 0.0, 1.0]),
        }
    }

    fn trace<'a>(
        &'a self,
        material: &'a GemMaterial,
        seed: u32,
        nee: bool,
        split: &'a mut [f32; NUM_CHANNELS],
    ) -> PathState<'a> {
        let scene = TraceScene {
            planes: &self.planes,
            tools: &self.tools,
            plane_soa: &self.soa,
            facet_finishes: &[],
            ideal_surface: true,
            material,
            fluorescence: &self.fluorescence,
            max_bounces: 64,
            environment: EnvironmentSource::hdr(&self.map),
            surface_glare: 1.0,
            surface: SurfaceScene::IDEAL,
            zone_kernels: None,
            tables: None,
            studio_lights: None,
        };
        let switches = TraceSwitches {
            internal_mode_coupling: true,
            exit_splitting: self.fluorescence.is_empty(),
            nee,
            direction_match: DirectionMatch::default(),
            estimator: Estimator::Branching,
        };
        let ray = Ray {
            origin: Vec3::ZERO,
            dir: Vec3::X,
        };
        // The uniform half of the camera mixture, exactly 650 nm.
        let hero = if self.fluorescence.pseudo_extinction(650.0) > 0.0 {
            0.3375
        } else {
            0.675
        };
        let mut path = PathState::new(scene, ray, seed, hero, switches, split);
        if !self.fluorescence.is_empty() {
            assert_eq!(path.camera_lambdas[0], 650.0);
        }
        path.inside_gem = true;
        path
    }
}

fn material(oriented: bool, sigma: f32) -> GemMaterial {
    let mut m =
        GemMaterial::new_custom("slab", 1.0, 0.0, 0.0, [0.0; 3]).with_scattering(sigma, 0.0);
    m.absorption_unit = AbsorptionUnit::PerMm;
    m.absorption_path_scale = 2.0;
    if oriented {
        let needle = ResolvedFamily {
            kind: FamilyKind::Needle,
            dir: Vec3::Y,
            sigma: 0.5,
            p: 0,
            lobe: 0.2,
            rho: 0.4,
        };
        m = m.with_inclusions(InclusionSet::new(&[needle]));
    }
    m
}

fn scatter_at_rate(path: &mut PathState<'_>, rate: f32) -> Flow {
    let segment = FluorescenceSegment {
        segment_t: 0.7,
        sampling_rate: rate,
        vertex_t: None,
    };
    path.scatter_step(5, segment.segment_t, segment, &mut None)
}

#[test]
fn scatter_deposit_has_one_inverse_survival_factor_even_if_continuation_dies() {
    let fixture = Fixture::new();
    for oriented in [false, true] {
        let material = material(oriented, 2.0);
        let mut observed = 0;
        for seed in 0..96 {
            let mut plain_split = [0.0; NUM_CHANNELS];
            let mut survive_split = [0.0; NUM_CHANNELS];
            let mut die_split = [0.0; NUM_CHANNELS];
            let mut plain = fixture.trace(&material, seed, true, &mut plain_split);
            let mut survive = fixture.trace(&material, seed, true, &mut survive_split);
            let mut die = fixture.trace(&material, seed, true, &mut die_split);
            plain.stokes = [StokesVector::unpolarized(0.1); NUM_CHANNELS];
            survive.stokes = plain.stokes;
            die.stokes = plain.stokes;
            plain.scatter_roulette_override = Some(0.0);
            survive.scatter_roulette_override = Some(0.0);
            die.scatter_roulette_override = Some(1.0);
            scatter_at_rate(&mut plain, 0.0);
            let kept = scatter_at_rate(&mut survive, 1.1);
            let killed = scatter_at_rate(&mut die, 1.1);
            if plain.nee_xyz.x <= 0.0 {
                continue;
            }
            assert!(matches!(kept, Flow::Next) && matches!(killed, Flow::Stop));
            assert_eq!(survive.current_ray.origin, die.current_ray.origin);
            assert_eq!(survive.nee_xyz, die.nee_xyz);
            let expected = (1.1 * 2.0 * survive.current_ray.origin.length()).exp();
            let measured = survive.nee_xyz.x / plain.nee_xyz.x;
            assert!(
                (measured / expected - 1.0).abs() < 3e-5,
                "{oriented}: {seed}, {measured} vs {expected}"
            );
            assert!(expected > 1.0);
            observed += 1;
        }
        assert!(
            observed > 10,
            "{oriented}: {observed} positive direct deposits"
        );
    }
}

fn shift(path: &mut PathState<'_>) {
    let rate = path.fluorescence_rate;
    assert!(matches!(
        path.fluorescence_vertex(0, 0.0, 0.0, rate, &mut None),
        Flow::Next
    ));
    assert!((path.lambdas[0] - 450.5).abs() < 0.12);
}

fn red_chromaticity(xyz: Vec3) {
    // Independently tabulated CIE 1931 2-degree observer row at 650 nm.
    let red = Vec3::new(0.2835, 0.1070, 0.0);
    assert!(xyz.x > 0.0 && xyz.y > 0.0);
    let normalized = xyz / xyz.element_sum();
    let expected = red / red.element_sum();
    assert!(
        (normalized - expected).abs().max_element() < 2e-6,
        "{xyz:?}"
    );
    assert!(xyz.z.abs() < 2e-7, "{xyz:?}");
}

#[test]
fn shifted_direct_and_escaped_contributions_use_the_camera_wavelength() {
    let mut fixture = Fixture::new();
    for oriented in [false, true] {
        let material = material(oriented, 2.0);
        let exposure_result = |fixture: &Fixture| {
            let mut direct = Vec3::ZERO;
            let mut escaped = Vec3::ZERO;
            for seed in 0..96 {
                let mut direct_split = [0.0; NUM_CHANNELS];
                let mut escaped_split = [0.0; NUM_CHANNELS];
                let mut d = fixture.trace(&material, seed, true, &mut direct_split);
                let mut e = fixture.trace(&material, seed, false, &mut escaped_split);
                shift(&mut d);
                shift(&mut e);
                scatter_at_rate(&mut d, 0.0);
                direct += d.nee_xyz;
                for bounce in 1..e.bounce_limit() {
                    if matches!(e.run_bounce(bounce, &mut None, &mut None), Flow::Stop) {
                        break;
                    }
                }
                escaped += e.finish();
            }
            (direct, escaped)
        };
        fixture.map = EnvironmentMap::uniform(4, 2, [0.0, 0.0, 1.0]);
        let (direct, escaped) = exposure_result(&fixture);
        red_chromaticity(direct);
        red_chromaticity(escaped);
        fixture.map = EnvironmentMap::uniform(4, 2, [0.0, 0.0, 2.0]);
        let (more_direct, more_escaped) = exposure_result(&fixture);
        assert!((more_direct.x / direct.x - 2.0).abs() < 5e-5);
        assert!((more_escaped.x / escaped.x - 2.0).abs() < 5e-5);
        fixture.map = EnvironmentMap::uniform(4, 2, [0.0, 0.0, 0.0]);
        assert_eq!(exposure_result(&fixture), (Vec3::ZERO, Vec3::ZERO));
    }
}

// Independently evaluate the blue-primary illuminant used by the fixture. The three
// terms are the published bump parameters of the HDR reconstruction, not calls to
// either production illuminant or the estimator under test.
fn blue_source(lambda: f64) -> f64 {
    let bump = |center, left, right| {
        let width = if lambda < center { left } else { right };
        let z: f64 = (lambda - center) / width;
        (-z * z / 2.0).exp()
    };
    1.260_904_8_f64.mul_add(
        bump(450.0, 25.2, 28.0),
        0.014_020_192_f64.mul_add(
            bump(540.0, 28.0, 28.0),
            0.017_712_66 * bump(635.0, 28.0, 39.2),
        ),
    )
}

fn excitation_reference() -> f64 {
    let sigma = f64::from(0.02_f32);
    let inverse_normalizer = (2.0 * std::f64::consts::PI).sqrt().recip();
    let step = 18.0 / 4096.0;
    (0..4096)
        .map(|i| {
            let z = (f64::from(i) + 0.5).mul_add(step, -9.0);
            let lambda = sigma.mul_add(z, 450.5);
            step * inverse_normalizer * (-z * z / 2.0).exp() * blue_source(lambda) * lambda / 650.0
        })
        .sum()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlabStart {
    Unshifted,
    FirstFlight,
    Shifted,
}

fn slab_sample(fixture: &Fixture, m: &GemMaterial, nee: bool, seed: u32, start: SlabStart) -> f64 {
    let mut split = [0.0; NUM_CHANNELS];
    let mut path = fixture.trace(m, seed, nee, &mut split);
    if start == SlabStart::Shifted {
        shift(&mut path);
    }
    let camera_weight = path.camera_weight;
    for bounce in u32::from(start == SlabStart::Shifted)..path.bounce_limit() {
        let flow = path.run_bounce(bounce, &mut None, &mut None);
        if bounce == 0 && start == SlabStart::FirstFlight {
            path.fluorescence_flags.armed = false;
        }
        if matches!(flow, Flow::Stop) {
            break;
        }
    }
    let xyz = path.finish();
    assert!(xyz.is_finite() && xyz.z.abs() < 2e-6, "{xyz:?}");
    // Remove the known camera importance and the tabulated 650 nm X response to
    // estimate the spectral radiance at that fixed observed wavelength.
    let xyz_norm = 400.0 / f64::from(crate::color::cie1931::CIE_1931_Y_INTEGRAL_5NM);
    f64::from(xyz.x) / (f64::from(camera_weight) * 0.2835 * xyz_norm)
}

fn compare_slab(
    fixture: &Fixture,
    material: &GemMaterial,
    nee: bool,
    start: SlabStart,
    expected: f64,
    tolerance: f64,
) {
    use crate::optics::raytracer::sampling::hash_u32;
    const BATCHES: u32 = 32;
    const SAMPLES: u32 = 4096;
    let mut sum = 0.0_f64;
    let mut squared = 0.0_f64;
    for batch in 0..BATCHES {
        let seed = hash_u32(0xA019_6F37_u32 ^ batch);
        let mean = (0..SAMPLES)
            .map(|i| {
                let ray_seed = hash_u32(seed ^ i.wrapping_mul(0x9E37_79B9));
                slab_sample(fixture, material, nee, ray_seed, start)
            })
            .sum::<f64>()
            / f64::from(SAMPLES);
        sum += mean;
        squared = mean.mul_add(mean, squared);
    }
    let count = f64::from(BATCHES);
    let mean = sum / count;
    let variance = (-sum).mul_add(mean, squared).max(0.0) / (count - 1.0);
    // Two-sided simultaneous 99% confidence for up to 24 fixed comparisons, df=31.
    let observed_error = 4.2_f64.mul_add((variance / count).sqrt(), (mean - expected).abs());
    assert!(
        observed_error < tolerance,
        "NEE {nee}, start {start:?}: {mean} vs {expected}, total error {observed_error}"
    );
}

#[test]
fn fluorescent_slab_matches_the_free_flight_and_emission_integrals() {
    let mut fixture = Fixture::new();
    let source = excitation_reference();
    let clear = material(false, 0.0);
    for peak in [0.0_f32, 0.01, 12.0, 25.0] {
        fixture.fluorescence = Fluorescence::new(vec![FluorescentEmitter {
            excitation: vec![AbsorptionBand::new(450.5, 0.02, peak)],
            emission: vec![EmissionBand::new(650.0, 1.0, 1.0)],
            quantum_yield: 1.0,
        }]);
        // The n=1 clear ray travels two absorption-length units to its first
        // boundary. Integrating a constant homogeneous emission kernel on this
        // interval gives mu * distance, independently of the capped proposal.
        let rate = f64::from(peak) * f64::from(0.02_f32) * 2.354_820_045;
        let expected = (2.0 * rate).mul_add(source, blue_source(650.0));
        let tolerance = match peak {
            0.0 => 2e-6,
            0.01 => 5e-4,
            _ => 0.025,
        };
        compare_slab(
            &fixture,
            &clear,
            false,
            SlabStart::Unshifted,
            expected,
            tolerance,
        );
    }

    // After a wavelength shift the uniform radiance solves conservative transport
    // for either phase function. With n=1 and zero absorption, scattering changes
    // only the paths, and NEE and continuation estimate the same fixed radiance.
    for oriented in [false, true] {
        let scattering = material(oriented, 0.6);
        for nee in [false, true] {
            compare_slab(
                &fixture,
                &scattering,
                nee,
                SlabStart::Shifted,
                source,
                0.025,
            );

            // The first-flight shift competes with the physical scatter rate along +X.
            // A Y-axis needle has sin(theta)=1 on that initial direction. Later flights
            // transport both source colors without shifting in this controlled slab.
            let sigma: f64 = if oriented { 1.1 } else { 0.6 };
            let rate = 25.0 * f64::from(0.02_f32) * 2.354_820_045;
            let source_length = -(-sigma).exp_m1() / sigma;
            let expected = (2.0 * rate * source_length).mul_add(source, blue_source(650.0));
            compare_slab(
                &fixture,
                &scattering,
                nee,
                SlabStart::FirstFlight,
                expected,
                0.025,
            );
        }
    }
}

/// An index-matched facet is a deterministic branch. The clear n=1 slab with a
/// zero-peak emitter has no random event, so every seed reads the same value; a selection
/// clamp (0.02 minimum) would reflect a few seeds and weight the rest by 1/0.98.
#[test]
fn an_index_matched_clear_slab_reads_one_value_for_every_seed() {
    use crate::optics::raytracer::sampling::hash_u32;
    let mut fixture = Fixture::new();
    fixture.fluorescence = Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(450.5, 0.02, 0.0)],
        emission: vec![EmissionBand::new(650.0, 1.0, 1.0)],
        quantum_yield: 1.0,
    }]);
    let clear = material(false, 0.0);
    let values: Vec<f64> = (0..512u32)
        .map(|i| slab_sample(&fixture, &clear, false, hash_u32(i), SlabStart::Unshifted))
        .collect();
    let first = values[0];
    assert!(first > 0.0, "the slab reads {first}");
    assert!(
        values
            .iter()
            .all(|value| value.to_bits() == first.to_bits()),
        "the seeds read different values: {values:?}"
    );
}

fn cavity() -> Fixture {
    let mut fixture = Fixture::new();
    for plane in &mut fixture.planes {
        *plane = GpuFacetPlane::new(Vec3::from_array(plane.normal), -0.5);
    }
    fixture.soa = build_plane_soa(&fixture.planes);
    fixture.tools = PreparedTools::new(&[ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.1, 2.0)]);
    fixture.fluorescence = Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![],
        emission: vec![EmissionBand::new(650.0, 1.0, 1.0)],
        quantum_yield: 0.0,
    }]);
    fixture
}

fn cavity_material(alpha: f32, dispersion: f32) -> GemMaterial {
    use crate::optics::absorption::AbsorptionTensor;

    let mut material = GemMaterial::new_custom("cavity slab", 1.76, dispersion, 0.0, [0.0; 3]);
    material.absorption = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(650.0, 1.0, alpha)]);
    material
}

fn terminal_fraction(xyz: Vec3) -> f64 {
    let xyz_norm = 400.0 / f64::from(crate::color::cie1931::CIE_1931_Y_INTEGRAL_5NM);
    f64::from(xyz.x) / (blue_source(650.0) * 0.2835 * xyz_norm)
}

/// The one-dimensional reference has four labeled interfaces with a material or
/// air interval between each pair. Sum every transmit/reflect child through the
/// same maximum path depth, using the physical slab lengths.
fn cavity_tree(interval: usize, x: f64, right: bool, remaining: u32, alpha: f64) -> f64 {
    const FACES: [f64; 4] = [-0.5, -0.1, 0.1, 0.5];
    if remaining == 0 {
        return 0.0;
    }
    if (interval == 0 && !right) || (interval == 4 && right) {
        return 1.0;
    }
    let face = if right { interval } else { interval - 1 };
    let other = if right { interval + 1 } else { interval - 1 };
    let y = FACES[face];
    let attenuation = if interval == 1 || interval == 3 {
        (-alpha * (y - x).abs()).exp()
    } else {
        1.0
    };
    let transmission = 4.0 * 1.76 / 2.76_f64.powi(2);
    attenuation
        * (transmission.mul_add(
            cavity_tree(other, y, right, remaining - 1, alpha),
            (1.0 - transmission) * cavity_tree(interval, y, !right, remaining - 1, alpha),
        ))
}

#[test]
fn cavity_continuation_matches_an_independent_short_path_tree() {
    use crate::optics::raytracer::sampling::hash_u32;
    let fixture = cavity();
    for (alpha, depth) in [(0.0, 4), (0.32, 4), (0.32, 3)] {
        let m = cavity_material(alpha, 0.0);
        let mut sum = 0.0_f64;
        let mut squares = 0.0_f64;
        for batch in 0..32_u32 {
            let seed = hash_u32(0xC406_1735 ^ batch);
            let mut batch_sum = 0.0;
            for i in 0..4096_u32 {
                let ray_seed = hash_u32(seed ^ i.wrapping_mul(0x9E37_79B9));
                let mut split = [0.0; NUM_CHANNELS];
                let mut state = fixture.trace(&m, ray_seed, false, &mut split);
                state.current_ray.origin = Vec3::new(-0.4, 0.0, 0.0);
                state.scene.max_bounces = depth;
                for bounce in 0..depth {
                    if matches!(state.run_bounce(bounce, &mut None, &mut None), Flow::Stop) {
                        break;
                    }
                }
                batch_sum += terminal_fraction(state.finish());
            }
            let mean = batch_sum / 4096.0;
            sum += mean;
            squares = mean.mul_add(mean, squares);
        }
        let mean = sum / 32.0;
        let expected = cavity_tree(1, -0.4, true, depth, f64::from(alpha));
        let variance = (-sum).mul_add(mean, squares).max(0.0) / 31.0;
        let uncertainty = 3.5 * (variance / 32.0).sqrt();
        assert!(
            (mean - expected).abs() + uncertainty < 0.012,
            "depth {depth}, alpha {alpha}: {mean} vs {expected}, CI radius {uncertainty}"
        );
    }
}

#[test]
fn cavity_mis_carry_follows_transmits_and_drops_on_reflection() {
    let fixture = cavity();
    let m = cavity_material(0.32, 0.0);
    let mut transmitted = 0;
    let mut reflected = 0;
    for seed in 0..48 {
        let mut split = [0.0; NUM_CHANNELS];
        let mut state = fixture.trace(&m, seed, true, &mut split);
        state.current_ray.origin = Vec3::new(-0.4, 0.0, 0.0);
        let phase_pdf = 0.2;
        state.pending_light_mis = Some(LightMis::Scatter {
            pdf: phase_pdf,
            dir: Vec3::X,
        });
        let mut crosses = 0;
        for bounce in 0..3 {
            let initial_side = state.inside_gem;
            assert!(matches!(
                state.run_bounce(bounce, &mut None, &mut None),
                Flow::Facet | Flow::Next
            ));
            if initial_side == state.inside_gem {
                assert!(state.pending_light_mis.is_none());
                reflected += 1;
                break;
            }
            assert!(matches!(state.pending_light_mis,
                Some(LightMis::Scatter { pdf, dir }) if pdf.to_bits() == phase_pdf.to_bits() && dir == Vec3::X));
            crosses += 1;
        }
        if crosses == 3 {
            assert!(matches!(
                state.run_bounce(3, &mut None, &mut None),
                Flow::Stop
            ));
            let light_pdf = crate::optics::raytracer::environment::environment_nee_pdf(
                state.scene.environment,
                None,
                Vec3::X,
            );
            let throughput = (-0.32_f64 * 0.7).exp();
            let expected = throughput * f64::from(phase_pdf / (phase_pdf + light_pdf));
            assert!((terminal_fraction(state.finish()) - expected).abs() < 1e-5);
            transmitted += 1;
        }
    }
    assert!(transmitted > 4 && reflected > 0);
}

#[test]
fn empty_emitter_scene_matches_the_unshifted_clear_slab_with_or_without_nee() {
    let mut fixture = Fixture::new();
    fixture.fluorescence = Fluorescence::default();
    let m = material(false, 0.0);
    for seed in 0..16 {
        let run = |nee| {
            let mut split = [0.0; NUM_CHANNELS];
            let mut state = fixture.trace(&m, seed, nee, &mut split);
            assert!(!state.fluorescence_flags.on);
            let observed = state.camera_lambdas;
            for bounce in 0..state.bounce_limit() {
                if matches!(state.run_bounce(bounce, &mut None, &mut None), Flow::Stop) {
                    break;
                }
            }
            assert_eq!(state.lambdas, observed);
            state.finish()
        };
        assert_eq!(run(false), run(true));
    }
}

#[test]
fn an_unoccluded_dispersive_split_uses_the_same_angular_weight_as_the_hero() {
    let mut fixture = Fixture::new();
    fixture.fluorescence = Fluorescence::default();
    let m = cavity_material(0.0, 0.14);
    let direction = Vec3::new(0.98, 0.0, 0.2).normalize();
    let phase_pdf = 0.2;
    let mut observed = false;
    for seed in 0..32 {
        let mut no_carry = [0.0; NUM_CHANNELS];
        let mut with_carry = [0.0; NUM_CHANNELS];
        let mut p = fixture.trace(&m, seed, false, &mut no_carry);
        let mut q = fixture.trace(&m, seed, true, &mut with_carry);
        for state in [&mut p, &mut q] {
            state.current_ray.dir = direction;
            state.current_k = direction;
        }
        // The support of this actual single exit is also checked with the production
        // shadow path solver in the dispersive probe regression.
        q.pending_light_mis = Some(LightMis::Scatter {
            pdf: phase_pdf,
            dir: direction,
        });
        p.run_bounce(0, &mut None, &mut None);
        q.run_bounce(0, &mut None, &mut None);
        if p.exit_split_ctx
            .split_radiance
            .iter()
            .all(|energy| *energy == 0.0)
        {
            continue;
        }
        let light_pdf = crate::optics::raytracer::environment::environment_nee_pdf(
            q.scene.environment,
            None,
            direction,
        );
        let weight = phase_pdf / (phase_pdf + light_pdf);
        for (&unweighted, &weighted) in p
            .exit_split_ctx
            .split_radiance
            .iter()
            .zip(q.exit_split_ctx.split_radiance.iter())
        {
            assert!((-unweighted).mul_add(weight, weighted).abs() < 2e-6);
        }
        assert!(matches!(p.run_bounce(1, &mut None, &mut None), Flow::Stop));
        assert!(matches!(q.run_bounce(1, &mut None, &mut None), Flow::Stop));
        assert!((q.finish() - p.finish() * weight).abs().max_element() < 3e-6);
        observed = true;
        break;
    }
    assert!(observed, "a channel must take an actual exit split");
}

#[test]
fn two_cavity_reentries_retain_full_escape_weight_beyond_the_shadow_cap() {
    let mut fixture = cavity();
    fixture.tools = PreparedTools::new(&[
        ToolPrimitive::cylinder(Vec3::new(-0.22, 0.0, 0.0), Vec3::Z, 0.07, 2.0),
        ToolPrimitive::cylinder(Vec3::new(0.22, 0.0, 0.0), Vec3::Z, 0.07, 2.0),
    ]);
    let m = cavity_material(0.32, 0.0);
    let mut reached = false;
    for seed in 0..96 {
        let mut split = [0.0; NUM_CHANNELS];
        let mut state = fixture.trace(&m, seed, true, &mut split);
        state.current_ray.origin = Vec3::new(-0.45, 0.0, 0.0);
        let mut transmits = 0;
        for bounce in 0..5 {
            let initial_side = state.inside_gem;
            state.run_bounce(bounce, &mut None, &mut None);
            if state.inside_gem == initial_side {
                break;
            }
            assert!(state.pending_light_mis.is_none());
            transmits += 1;
        }
        if transmits != 5 {
            continue;
        }
        // All five transmissions precede roulette, and the next step is a miss.
        assert!(matches!(
            state.run_bounce(5, &mut None, &mut None),
            Flow::Stop
        ));
        let expected = (-0.32_f64 * 0.67).exp();
        assert!((terminal_fraction(state.finish()) - expected).abs() < 1e-5);
        reached = true;
        break;
    }
    assert!(reached, "a real path must cross both cavities and escape");
}
