//! The direction-match bound scan (a child of `tests_shade_residual`): the production tracer
//! against the exact single-wavelength tracer at five bounds, through the centre of pixel (8, 8).
//! The tests are ignored diagnostics.

use std::{
    io::Write,
    time::{Duration, Instant},
};

use glam::Vec3;

use crate::{
    geometry::tool::StoneGeometry,
    optics::{
        materials::GemMaterial,
        raytracer::{
            pixel_rotations,
            refraction::DirectionMatch,
            sample_draws,
            surface::SurfaceScene,
            transport::{
                PreparedMaterial, TraceRay, TraceRequest,
                reference::trace_spectral_ray_reference_prepared,
                trace_spectral_ray_prepared_with_direction_match,
            },
        },
    },
    renderer::{
        frame_scene::FrameScene,
        path_cache::tests_support::{MAX_BOUNCES, Rig, SIZE, centre_ray},
    },
};

/// Single-wavelength reference samples of the direction-match scan.
const SCAN_EXACT_SAMPLES: u32 = 8_000_000;

/// Production-tracer samples per bound of the direction-match scan.
const SCAN_SAMPLES: u32 = 2_000_000;

/// The squared direction-match bounds of the scan: 1.414 mrad (the default), 1.0, 0.707, 0.5 and
/// 0.354 mrad.
///
/// Below 0.354 mrad nothing changes on this stone, because no two comb wavelengths are that
/// close.
const SCAN_BOUNDS: [f32; 5] = [2.0e-6, 1.0e-6, 5.0e-7, 2.5e-7, 1.25e-7];

/// The sums of the X, Y and Z of a run of samples and of their squares.
#[derive(Default)]
struct ScanMoments {
    n: f64,
    sum: [f64; 3],
    squares: [f64; 3],
}

impl ScanMoments {
    /// Adds one sample of tristimulus `xyz`.
    fn add(&mut self, xyz: Vec3) {
        self.n += 1.0;
        let components = [f64::from(xyz.x), f64::from(xyz.y), f64::from(xyz.z)];
        for (axis, value) in components.into_iter().enumerate() {
            self.sum[axis] += value;
            self.squares[axis] = value.mul_add(value, self.squares[axis]);
        }
    }

    /// The mean X, Y and Z of every sample.
    fn mean(&self) -> [f64; 3] {
        self.sum.map(|sum| sum / self.n)
    }

    /// The standard deviation of one sample, per component.
    fn deviation(&self) -> [f64; 3] {
        let mean = self.mean();
        std::array::from_fn(|axis| {
            (-mean[axis])
                .mul_add(mean[axis], self.squares[axis] / self.n)
                .max(0.0)
                .sqrt()
        })
    }

    /// The standard error of the mean, per component.
    fn standard_error(&self) -> [f64; 3] {
        self.deviation().map(|deviation| deviation / self.n.sqrt())
    }
}

/// Writes a progress line to the error stream at most every 20 seconds, which the test harness
/// does not hold back until the test ends.
struct ScanHeartbeat {
    last: Instant,
}

impl ScanHeartbeat {
    /// A heartbeat counting from now.
    fn new() -> Self {
        Self {
            last: Instant::now(),
        }
    }

    /// Writes the stage and the sample index if 20 seconds have passed since the last line.
    fn beat(&mut self, stage: &str, index: u32) {
        if self.last.elapsed() < Duration::from_secs(20) {
            return;
        }
        self.last = Instant::now();
        let _ = writeln!(std::io::stderr().lock(), "scan {stage}: sample {index}");
    }
}

/// The moments of `samples` values of `trace`, called with the sample index.
fn scan_moments(
    stage: &str,
    samples: u32,
    heartbeat: &mut ScanHeartbeat,
    mut trace: impl FnMut(u32) -> Vec3,
) -> ScanMoments {
    let mut moments = ScanMoments::default();
    for sample in 0..samples {
        heartbeat.beat(stage, sample);
        moments.add(trace(sample));
    }
    moments
}

/// Prints one line of the direction-match scan for the squared bound `bound`.
///
/// The line holds the mean, its difference to the exact mean in percent and in combined standard
/// errors, and the per-sample standard deviation over `base_deviation`.
fn print_scan_line(
    bound: f32,
    moments: &ScanMoments,
    exact: &ScanMoments,
    base_deviation: [f64; 3],
) {
    let mrad = f64::from(bound).sqrt() * 1000.0;
    let (mean, reference) = (moments.mean(), exact.mean());
    let (error, reference_error) = (moments.standard_error(), exact.standard_error());
    let deviation = moments.deviation();
    let percent: [f64; 3] =
        std::array::from_fn(|axis| 100.0 * (mean[axis] - reference[axis]) / reference[axis]);
    let sigmas: [f64; 3] = std::array::from_fn(|axis| {
        (mean[axis] - reference[axis]) / error[axis].hypot(reference_error[axis])
    });
    let relative: [f64; 3] = std::array::from_fn(|axis| deviation[axis] / base_deviation[axis]);
    println!(
        "bound {bound:.4e} ({mrad:.3} mrad) mean ({:.6}, {:.6}, {:.6}) vs exact % ({:+.2}, {:+.2}, {:+.2}) in se ({:+.1}, {:+.1}, {:+.1}) sd vs default ({:.2}, {:.2}, {:.2})",
        mean[0],
        mean[1],
        mean[2],
        percent[0],
        percent[1],
        percent[2],
        sigmas[0],
        sigmas[1],
        sigmas[2],
        relative[0],
        relative[1],
        relative[2],
    );
}

/// Measures the production tracer against the exact single-wavelength tracer at five
/// direction-match bounds, through the centre of pixel (8, 8) of the bench sapphire under Daylight.
///
/// Same rig, scene, prepared material, ray and draws as
/// `diagnose_the_bench_sapphire_daylight_centre_position`. The first line is the exact tracer's
/// mean X, Y, Z over [`SCAN_EXACT_SAMPLES`] samples with its standard error. Each following line
/// is one squared bound of [`SCAN_BOUNDS`] over [`SCAN_SAMPLES`] samples of the production
/// tracer: the bound, its angle in mrad, the mean, its difference to the exact mean in percent and
/// in combined standard errors, and the per-sample standard deviation relative to the first
/// (default) bound's. The square of that last ratio is the factor of samples a render needs for
/// the same noise.
///
/// Run it with
/// `cargo test -p pleochroma --lib -- --ignored measure_the_direction_match_bound_at_the_bench_sapphire_centre_position --nocapture`.
#[test]
#[ignore = "diagnostic: measures the production tracer against the exact one at five direction-match bounds"]
fn measure_the_direction_match_bound_at_the_bench_sapphire_centre_position() {
    scan_direction_match_bounds(crate::renderer::test_stats::bench_sapphire());
}

/// [`measure_the_direction_match_bound_at_the_bench_sapphire_centre_position`] on a diamond, which
/// disperses about two and a half times as much as the sapphire.
///
/// Run it with
/// `cargo test -p pleochroma --lib -- --ignored measure_the_direction_match_bound_on_a_diamond --nocapture`.
#[test]
#[ignore = "diagnostic: measures the production tracer against the exact one at five direction-match bounds"]
fn measure_the_direction_match_bound_on_a_diamond() {
    scan_direction_match_bounds(GemMaterial::diamond());
}

/// [`measure_the_direction_match_bound_at_the_bench_sapphire_centre_position`] on a zircon, a
/// strongly dispersing and strongly birefringent stone.
///
/// Run it with
/// `cargo test -p pleochroma --lib -- --ignored measure_the_direction_match_bound_on_a_zircon --nocapture`.
#[test]
#[ignore = "diagnostic: measures the production tracer against the exact one at five direction-match bounds"]
fn measure_the_direction_match_bound_on_a_zircon() {
    scan_direction_match_bounds(GemMaterial::by_name("Zircon").expect("Zircon is a built-in"));
}

/// The scan of the three tests above for `material`: the same rig, lighting, ray and draws.
fn scan_direction_match_bounds(material: GemMaterial) {
    use crate::renderer::test_stats::bench_daylight;
    let rig = Rig::brilliant(material);
    let scene = FrameScene {
        environment: bench_daylight(),
        ..rig.scene(SIZE, MAX_BOUNCES)
    };
    let prepared = PreparedMaterial::new(&rig.material);
    let ray = centre_ray(&rig, (8, 8));
    let pixel = 8 * SIZE + 8;
    let rot = pixel_rotations(pixel);
    let geom = StoneGeometry::planes_only(scene.planes);
    let mut heartbeat = ScanHeartbeat::new();
    let exact = scan_moments("exact", SCAN_EXACT_SAMPLES, &mut heartbeat, |sample| {
        let draws = sample_draws(pixel, sample, &rot);
        trace_spectral_ray_reference_prepared(
            TraceRequest::new(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: scene.max_bounces,
                    environment: scene.environment,
                    rng_seed: draws.seed,
                    hero_rand: draws.hero_rand,
                },
                geom,
                &rig.soa,
                crate::geometry::tool::PreparedTools::none(),
                scene.facet_finishes,
            ),
            &prepared,
            None,
            SurfaceScene::IDEAL,
            None,
        )
        .xyz
    });
    let (mean, error) = (exact.mean(), exact.standard_error());
    println!(
        "exact ({SCAN_EXACT_SAMPLES} samples) mean ({:.6}, {:.6}, {:.6}) se ({:.6}, {:.6}, {:.6})",
        mean[0], mean[1], mean[2], error[0], error[1], error[2]
    );
    assert!(mean[1] > 0.0, "the exact tracer's mean Y is {}", mean[1]);
    let mut base_deviation = None;
    for bound in SCAN_BOUNDS {
        let stage = format!("bound {bound:.4e}");
        let moments = scan_moments(&stage, SCAN_SAMPLES, &mut heartbeat, |sample| {
            let draws = sample_draws(pixel, sample, &rot);
            trace_spectral_ray_prepared_with_direction_match(
                TraceRequest::new(
                    TraceRay {
                        initial_ray: ray,
                        max_bounces: scene.max_bounces,
                        environment: scene.environment,
                        rng_seed: draws.seed,
                        hero_rand: draws.hero_rand,
                    },
                    geom,
                    &rig.soa,
                    crate::geometry::tool::PreparedTools::none(),
                    scene.facet_finishes,
                ),
                &prepared,
                SurfaceScene::IDEAL,
                DirectionMatch::Tolerance(bound),
            )
        });
        let base = *base_deviation.get_or_insert_with(|| moments.deviation());
        print_scan_line(bound, &moments, &exact, base);
    }
}
