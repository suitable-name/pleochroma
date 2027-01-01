//! The exit-collection estimator ([`crate::optics::raytracer::Estimator::ExitCollection`]).
//!
//! - `exit_collection_keeps_the_mean_within_a_percent`: collected against branching, on the same
//!   rays, for five materials at 8 and 32 bounces.
//! - `exit_collection_white_furnace_returns_the_environment`: a colorless stone in a uniform
//!   environment returns that environment, which proves the spectral-MIS weight of a leaf.
//! - `branching_estimator_is_bit_identical_to_the_unprepared_entry`: the switch off changes
//!   nothing, and the prepared entry is wired to the switch.
//! - `a_stone_with_tools_declines_exit_collection_bit_for_bit`: a stone with tools runs the
//!   branching estimator on every engine, so asking the processor for collection changes no bit.
//! - `the_cpu_and_the_gpu_decline_the_same_scenes` (the `gpu` feature): the processor and
//!   `GpuTransportParams::with_estimator` agree on which scenes collect.
//! - The variance and efficiency table lives in `exit_collection_table_tests`.

use super::super::{
    super::{
        camera::{Camera, Ray},
        environment::EnvironmentSource,
        estimator::Estimator,
        intersect::build_plane_soa,
        sampling::hash_u32,
        surface::{FacetSurface, SurfaceScene},
    },
    PathTermination, PreparedMaterial, TraceRay, TraceRequest,
    inner::{TraceExtras, TraceSwitches, trace_spectral_ray_inner_geom_events_surface_prepared},
    trace_spectral_ray_prepared, trace_spectral_ray_with_finish_soa_geom,
};
use crate::{
    geometry::{
        cuts::StandardGemCuts,
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{LightingPreset, materials::GemMaterial},
    renderer::env_map::EnvironmentMap,
};
use glam::Vec3;

/// A stone, its environment and the bounce cap of one test scene.
pub(super) struct Stone<'a> {
    pub(super) planes: &'a [GpuFacetPlane],
    pub(super) plane_soa: &'a crate::simd::PlanesSoA32,
    pub(super) material: &'a GemMaterial,
    pub(super) environment: EnvironmentSource<'a>,
    pub(super) max_bounces: u32,
}

/// What a traced sample reports besides its XYZ: the loop iterations it ran.
pub(super) struct Traced {
    pub(super) xyz: Vec3,
    pub(super) segments: u32,
}

/// Traces one sample through the shared bounce loop with an explicit estimator request.
///
/// `nee` is passed explicitly (an HDR map would switch it on by itself), `collect` asks for exit
/// collection. The iteration count is the termination bounce plus one, or the cap on a `HitCap`.
pub(super) fn trace(
    stone: &Stone<'_>,
    ray: Ray,
    ids: (u32, f32),
    nee: bool,
    collect: bool,
) -> Traced {
    let (seed, hero_rand) = ids;
    let mut termination = (stone.max_bounces, PathTermination::HitCap);
    let estimator = if collect {
        Estimator::ExitCollection
    } else {
        Estimator::Branching
    };
    let xyz = trace_spectral_ray_inner_geom_events_surface_prepared(
        TraceRequest::new(
            TraceRay {
                initial_ray: ray,
                max_bounces: stone.max_bounces,
                environment: stone.environment,
                rng_seed: seed,
                hero_rand,
            },
            StoneGeometry::planes_only(stone.planes),
            stone.plane_soa,
            crate::geometry::tool::PreparedTools::none(),
            &[],
        ),
        stone.material,
        TraceSwitches::branching(true, true, nee).with_estimator(estimator),
        TraceExtras::IDEAL,
        (None, Some(&mut termination), None),
    );
    let segments = match termination.1 {
        PathTermination::HitCap => termination.0,
        _ => termination.0 + 1,
    };
    Traced { xyz, segments }
}

/// The seed and hero draw of sample `i` of a salted stream.
fn hashed_ids(salt: u32, i: u32) -> (u32, f32) {
    let seed = hash_u32(salt ^ hash_u32(i));
    (
        seed,
        crate::optics::raytracer::unit_from_u32(hash_u32(seed)),
    )
}

/// Mean and standard error of the mean of `v`.
fn mean_and_se(v: &[f64]) -> (f64, f64) {
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0);
    (mean, (var / n).sqrt())
}

/// The population variance of `v` and its standard error `sqrt((m4 - var^2) / n)`, from the fourth
/// central moment (the same estimate as `exit_splitting_tests::moments`; a heavy-tailed radiance
/// makes it the only honest scale for "did the variance change").
fn variance_and_se(v: &[f64]) -> (f64, f64) {
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let m2 = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
    let m4 = v.iter().map(|x| (x - mean).powi(4)).sum::<f64>() / n;
    (m2, (m2.mul_add(-m2, m4) / n).max(0.0).sqrt())
}

/// One XYZ component of `samples`, widened to `f64`.
fn component(samples: &[Vec3], axis: usize) -> Vec<f64> {
    samples.iter().map(|xyz| f64::from(xyz[axis])).collect()
}

/// Collected against branching, on the same rays: the Y variance must not grow beyond three standard
/// errors, and the XYZ means must agree within one percent plus
/// three and a half standard errors of their difference (the tolerance of the exit-splitting test:
/// both estimators ride a companion on the hero's path while its direction is within
/// `DIRECTION_MATCH_COS_TOL`, and they lean on that approximation differently).
///
/// Five materials, a studio rig (ring lights, so no next-event estimation), 8 and 32 bounces. The
/// two estimators truncate alike (an event earns its leaf only if the branching estimator could
/// have seen its escape within the cap), so the 8-bounce means must agree too.
///
/// Rutile is a heavy-tailed material (its Y variance is about 18 against a mean of
/// about 0.8), so at the base counts the standard error of its mean is not trustworthy: the
/// difference of the two means changed sign between rays and bounce limits and shrank with the
/// sample count like `1/sqrt(n)` (every difference under 1.5 standard errors at 16 times the
/// samples), which is noise, not bias. Rutile therefore draws `HEAVY_TAIL_SAMPLE_FACTOR` times
/// the samples of the other materials; the tolerance is unchanged.
#[test]
fn exit_collection_keeps_the_mean_within_a_percent() {
    const BRANCHING_SAMPLES: u32 = 12_000;
    const COLLECTED_SAMPLES: u32 = 3_000;
    /// The sample factor of a heavy-tailed material (Rutile), see the test's doc comment.
    const HEAVY_TAIL_SAMPLE_FACTOR: u32 = 4;
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let rays = [
        Ray {
            origin: Vec3::new(0.0, 2.5, 0.0),
            dir: Vec3::new(0.18, -1.0, 0.07).normalize(),
        },
        Ray {
            origin: Vec3::new(0.3, 2.5, -0.2),
            dir: Vec3::new(-0.1, -1.0, 0.2).normalize(),
        },
    ];
    for name in [
        "Diamond",
        "Synthetic Moissanite",
        "Zircon",
        "Sapphire",
        "Rutile",
    ] {
        let material = GemMaterial::by_name(name)
            .unwrap_or_else(|| panic!("{name} must be a built-in material"));
        let factor = if name == "Rutile" {
            HEAVY_TAIL_SAMPLE_FACTOR
        } else {
            1
        };
        for max_bounces in [8u32, 32] {
            let stone = Stone {
                planes: &planes,
                plane_soa: &plane_soa,
                material: &material,
                environment,
                max_bounces,
            };
            for (ray_idx, &ray) in (0u32..).zip(rays.iter()) {
                let salt = 0xEC00 + 17 * ray_idx + max_bounces;
                let branching: Vec<Vec3> = (0..BRANCHING_SAMPLES * factor)
                    .map(|i| trace(&stone, ray, hashed_ids(salt, i), false, false).xyz)
                    .collect();
                let collected: Vec<Vec3> = (0..COLLECTED_SAMPLES * factor)
                    .map(|i| trace(&stone, ray, hashed_ids(salt ^ 0x5555, i), false, true).xyz)
                    .collect();
                for (axis, tag) in ["X", "Y", "Z"].iter().enumerate() {
                    let (mean_b, se_b) = mean_and_se(&component(&branching, axis));
                    let (mean_c, se_c) = mean_and_se(&component(&collected, axis));
                    let se = se_b.hypot(se_c);
                    println!(
                        "exit collection -- {name}, {max_bounces} bounces, ray {ray_idx}, {tag}: \
                         branching {mean_b:.5}, collected {mean_c:.5}, diff {:+.3e} (se {se:.1e})",
                        mean_c - mean_b
                    );
                    assert!(
                        (mean_c - mean_b).abs() <= 3.5f64.mul_add(se, 0.01 * mean_b.abs()),
                        "{name}, {max_bounces} bounces, ray {ray_idx}: the collected {tag} mean \
                         {mean_c:.5} differs from the branching mean {mean_b:.5} by more than one \
                         percent plus 3.5 standard errors ({se:.1e})"
                    );
                }
                // Collection must not add luminance noise: the Y variance of the collected arm
                // exceeds the branching arm's by no more than three standard errors of the
                // difference of the two (independent) variance estimates.
                let (var_b, se_var_b) = variance_and_se(&component(&branching, 1));
                let (var_c, se_var_c) = variance_and_se(&component(&collected, 1));
                let se_var = se_var_b.hypot(se_var_c);
                println!(
                    "exit collection -- {name}, {max_bounces} bounces, ray {ray_idx}: Y variance \
                     branching {var_b:.4e}, collected {var_c:.4e} (se {se_var:.1e})"
                );
                assert!(
                    var_c - var_b <= 3.0 * se_var,
                    "{name}, {max_bounces} bounces, ray {ray_idx}: collection raised the Y \
                     variance from {var_b:.4e} to {var_c:.4e}, more than three standard errors \
                     ({se_var:.1e}) of the difference"
                );
            }
        }
    }
}

/// The analytic XYZ of a uniform environment of radiance `l0`: the CMF-weighted spectral
/// reconstruction over 380..=780 nm, normalized by the CIE 1931 Y integral.
fn uniform_target(l0: f32) -> Vec3 {
    let mut target = Vec3::ZERO;
    for step in 0..=(780 - 380) {
        let lambda = 380.0f32 + step as f32;
        let spec = crate::renderer::env_map::rgb_to_spectral_radiance([l0, l0, l0], lambda);
        target += crate::optics::raytracer::cie_1931_cmf(lambda) * spec;
    }
    target / crate::color::cie1931::CIE_1931_Y_INTEGRAL_5NM
}

/// A colorless stone in a uniform environment returns that environment.
///
/// With every weight one the collected estimator is exact only if the leaf weights sum to one over
/// each channel's family: a wrong family count, a missed total-reflection exclusion or a leaf that
/// is added twice shows up here as a brightness error, not as noise. Three stones: non-dispersive,
/// dispersive (the families split at the entry) and dispersive plus uniaxial (the closed-form
/// entry and internal solves). The roulette's floor is unbiased, and at 64 bounces the truncation
/// loss is gone, so the tolerance is two percent plus four standard errors.
#[test]
fn exit_collection_white_furnace_returns_the_environment() {
    const L0: f32 = 2.5;
    const GRID: usize = 12;
    const SAMPLES_PER_PIXEL: u32 = 32;
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let env_map = crate::renderer::env_map::EnvironmentMap::uniform(1, 1, [L0, L0, L0]);
    let environment = EnvironmentSource::hdr(&env_map);
    let target = uniform_target(L0);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    for (label, dispersion, birefringence) in [
        ("non-dispersive", 0.0f32, 0.0f32),
        ("dispersive", 0.05, 0.0),
        ("dispersive and uniaxial", 0.05, 0.03),
    ] {
        let material = GemMaterial::new_custom(
            "EC furnace probe",
            1.76,
            dispersion,
            birefringence,
            [0.0; 3],
        );
        let stone = Stone {
            planes: &planes,
            plane_soa: &plane_soa,
            material: &material,
            environment,
            max_bounces: 64,
        };
        let mut samples = Vec::new();
        for iy in 0..GRID {
            for ix in 0..GRID {
                // The integer coordinate is the pixel centre (jitter 0), as in `cpu_frame`.
                let ray =
                    camera.generate_ray(ix as f32, iy as f32, GRID as f32, GRID as f32, 0.0, 0.0);
                for s in 0..SAMPLES_PER_PIXEL {
                    let pixel =
                        u32::try_from(iy * GRID + ix).expect("the grid has fewer than 2^32 pixels");
                    let ids = hashed_ids(0xF0A4_0000 ^ pixel, s);
                    // The map would switch next-event estimation on by itself; it stays off here.
                    samples.push(trace(&stone, ray, ids, false, true).xyz);
                }
            }
        }
        for (axis, tag) in ["X", "Y", "Z"].iter().enumerate() {
            let (mean, se) = mean_and_se(&component(&samples, axis));
            let truth = f64::from(target[axis]);
            println!(
                "exit collection furnace -- {label}, {tag}: mean {mean:.5}, target {truth:.5} \
                 (se {se:.1e})"
            );
            assert!(
                (mean - truth).abs() <= 4.0f64.mul_add(se, 0.02 * truth.abs()),
                "{label}: the collected {tag} mean {mean:.5} is not the environment {truth:.5} \
                 (standard error {se:.1e}): the leaf weights do not sum to one"
            );
        }
    }
}

/// `Branching` is the trace bit for bit, and the prepared entry is wired to the switch.
///
/// For an isotropic stone (Diamond) and a uniaxial one (Zircon) under a studio rig: the prepared
/// entry with `Estimator::Branching` equals the entry that takes no prepared material, on every
/// ray. With `Estimator::ExitCollection` it equals the shared bounce loop asked for collection
/// (so the switch reaches the loop), and it differs from branching on at least one ray (so the
/// request is not ignored).
#[test]
fn branching_estimator_is_bit_identical_to_the_unprepared_entry() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let geom = StoneGeometry {
        planes: &planes,
        tools: &[],
    };
    let bits = |v: Vec3| v.to_array().map(f32::to_bits);
    for name in ["Diamond", "Zircon"] {
        let material = GemMaterial::by_name(name)
            .unwrap_or_else(|| panic!("{name} must be a built-in material"));
        let branching = PreparedMaterial::new(&material).with_estimator(Estimator::Branching);
        let collecting = PreparedMaterial::new(&material).with_estimator(Estimator::ExitCollection);
        assert_eq!(branching.estimator(), Estimator::Branching);
        assert_eq!(collecting.estimator(), Estimator::ExitCollection);
        let stone = Stone {
            planes: &planes,
            plane_soa: &plane_soa,
            material: &material,
            environment,
            max_bounces: 12,
        };
        let mut collection_changed_a_ray = false;
        for i in 0..24u32 {
            let ids = hashed_ids(0x000B_171D, i);
            let ray = Ray {
                origin: Vec3::new(0.02f32.mul_add(i as f32, -0.2), 2.5, 0.01 * i as f32),
                dir: Vec3::new(0.01f32.mul_add(-(i as f32), 0.18), -1.0, 0.07).normalize(),
            };
            let request = TraceRequest::new(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: 12,
                    environment,
                    rng_seed: ids.0,
                    hero_rand: ids.1,
                },
                geom,
                &plane_soa,
                crate::geometry::tool::PreparedTools::none(),
                &[],
            );
            let prepared = |p: &PreparedMaterial<'_>| {
                trace_spectral_ray_prepared(request, p, None, SurfaceScene::IDEAL)
            };
            let unprepared = trace_spectral_ray_with_finish_soa_geom(request, &material, None);
            let off = prepared(&branching);
            assert_eq!(
                bits(off),
                bits(unprepared),
                "{name}, ray {i}: the branching estimator moved a bit"
            );
            let on = prepared(&collecting);
            assert_eq!(
                bits(on),
                bits(trace(&stone, ray, ids, false, true).xyz),
                "{name}, ray {i}: the prepared entry did not reach the collecting loop"
            );
            collection_changed_a_ray |= bits(on) != bits(off);
        }
        assert!(
            collection_changed_a_ray,
            "{name}: asking for exit collection changed no ray: the switch is ignored"
        );
    }
}

/// One class of test scene: a brilliant with or without a dimple cut into its table, with an ideal
/// or a rough facet, lit by a studio rig or an HDR map.
#[derive(Clone, Copy, Debug)]
struct SceneClass {
    with_tools: bool,
    rough: bool,
    hdr: bool,
}

#[cfg(feature = "gpu")]
impl SceneClass {
    /// The eight classes.
    fn all() -> impl Iterator<Item = Self> {
        (0..8u8).map(|n| Self {
            with_tools: n & 1 != 0,
            rough: n & 2 != 0,
            hdr: n & 4 != 0,
        })
    }
}

/// A small two-tone sky: bright above, dim and tinted below.
fn two_tone_sky() -> EnvironmentMap {
    let pixels = (0..8)
        .map(|n| {
            if n < 4 {
                [0.9, 1.0, 1.2]
            } else {
                [0.12, 0.08, 0.05]
            }
        })
        .collect();
    EnvironmentMap::from_rgb(4, 2, pixels).expect("self-consistent by construction")
}

/// Ray `i` of the decision tests: oblique rays across the table and the dimple.
fn table_ray(i: u32) -> Ray {
    Ray {
        origin: Vec3::new(
            0.02f32.mul_add(i as f32, -0.1),
            2.5,
            0.01f32.mul_add(i as f32, 0.05),
        ),
        dir: Vec3::new(0.01f32.mul_add(-(i as f32), 0.18), -1.0, 0.07).normalize(),
    }
}

/// The surface scene of `class`: the one `ground` facet when it is rough, else ideal.
fn class_surface(class: SceneClass, ground: &[FacetSurface]) -> SurfaceScene<'_> {
    SurfaceScene {
        facet_surfaces: if class.rough { ground } else { &[] },
        ..SurfaceScene::IDEAL
    }
}

/// The bits of 32 prepared traces of a Diamond brilliant of `class`, `estimator` requested.
fn class_traces(class: SceneClass, estimator: Estimator) -> Vec<[u32; 3]> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let dimple = [ToolPrimitive::ball(Vec3::new(0.25, 0.32, 0.1), 0.22)];
    let tools: &[ToolPrimitive] = if class.with_tools { &dimple } else { &[] };
    let geom = StoneGeometry {
        planes: &planes,
        tools,
    };
    let prepared_tools = crate::geometry::tool::PreparedTools::new(tools);
    let material = GemMaterial::by_name("Diamond").expect("Diamond is a built-in material");
    let prepared = PreparedMaterial::new(&material).with_estimator(estimator);
    let sky = two_tone_sky();
    let environment = if class.hdr {
        EnvironmentSource::hdr_at(&sky, 1.0)
    } else {
        LightingPreset::RingLights.studio(1.0, 0.85, 0.95)
    };
    let ground = [FacetSurface::ground(0.3, 1.0)];
    let surface = class_surface(class, &ground);
    (0..32u32)
        .map(|i| {
            let ids = hashed_ids(0x00C0_11EC, i);
            trace_spectral_ray_prepared(
                TraceRequest::new(
                    TraceRay {
                        initial_ray: table_ray(i),
                        max_bounces: 12,
                        environment,
                        rng_seed: ids.0,
                        hero_rand: ids.1,
                    },
                    geom,
                    &plane_soa,
                    &prepared_tools,
                    &[],
                ),
                &prepared,
                None,
                surface,
            )
            .to_array()
            .map(f32::to_bits)
        })
        .collect()
}

/// A stone with tools runs the branching estimator on every engine: asking the processor tracer
/// for exit collection changes no bit of any trace of it, as for every other declined scene. The
/// tools do change the picture, so the premise (the dimple is traced) holds.
#[test]
fn a_stone_with_tools_declines_exit_collection_bit_for_bit() {
    let concave = SceneClass {
        with_tools: true,
        rough: false,
        hdr: false,
    };
    assert_eq!(
        class_traces(concave, Estimator::ExitCollection),
        class_traces(concave, Estimator::Branching),
        "the processor tracer collected over a stone with tools"
    );
    let convex = SceneClass {
        with_tools: false,
        ..concave
    };
    assert_ne!(
        class_traces(concave, Estimator::Branching),
        class_traces(convex, Estimator::Branching),
        "the dimple changed no trace"
    );
}

/// The processor tracer and the GPU's `with_estimator` collect for exactly the same scenes: the
/// classes {convex, with tools} x {ideal surface, rough} x {studio rig, HDR map}. Only the convex,
/// ideal, studio-rig scene collects, so a hybrid frame never mixes the two estimators.
#[cfg(feature = "gpu")]
#[test]
fn the_cpu_and_the_gpu_decline_the_same_scenes() {
    use crate::renderer::buffers::{GpuSurfaceScene, GpuTransportParams, transport_env_mode};
    let ground = [FacetSurface::ground(0.3, 1.0)];
    for class in SceneClass::all() {
        let ideal_surface =
            GpuSurfaceScene::from_scene(&class_surface(class, &ground)).is_ideal_for_cpu();
        let env_mode = if class.hdr {
            transport_env_mode::HDR_MAP
        } else {
            transport_env_mode::STUDIO_RIG
        };
        let gpu = GpuTransportParams::new(
            1,
            8,
            0,
            env_mode,
            0.0,
            crate::renderer::buffers::StudioLight::new(6500.0, 1.0, 1.0, 0.0, 0.0),
            [1.0; 3],
        )
        .with_tool_count(u32::from(class.with_tools))
        .with_estimator(Estimator::ExitCollection, ideal_surface);
        let gpu_collects = gpu.estimator() == Estimator::ExitCollection;
        let cpu_collects = class_traces(class, Estimator::ExitCollection)
            != class_traces(class, Estimator::Branching);
        assert_eq!(
            cpu_collects, gpu_collects,
            "{class:?}: the engines disagree"
        );
        assert_eq!(
            cpu_collects,
            !class.with_tools && !class.rough && !class.hdr,
            "{class:?}: only the convex, ideal, studio-rig scene collects"
        );
    }
}
