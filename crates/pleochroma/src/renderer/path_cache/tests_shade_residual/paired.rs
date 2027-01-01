//! The paired completion tests (a child of `tests_shade_residual`): at every cached position the
//! cache's kept part plus its completion has the mean of the path tracer through the position's
//! ray, on colored, dispersive and birefringent stones.

use glam::Vec3;

use crate::{
    geometry::tool::StoneGeometry,
    optics::{
        materials::GemMaterial,
        raytracer::{
            EnvironmentSource, pixel_rotations, sample_draws,
            surface::SurfaceScene,
            transport::{PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_prepared},
        },
    },
    renderer::{
        frame_scene::{FrameScene, StoneExtras},
        path_cache::{
            BuildSettings, CacheOptions, DISPERSION_GATE_BG, PathCacheFrame, SampleParts,
            build::dispersion_b_minus_g, layout::tile_rect, shade::pick_position,
            tests_support::Rig,
        },
        test_stats::{assert_z_stats, smooth_environment},
    },
};

/// A colored stone of a dispersion above the gate: every branch is a per-bin record, a branch is
/// pruned in the bins that absorb it, and the hero of a completion sample can lie in any bin. The
/// completed frame must still have the tracer's mean.
#[test]
fn the_completion_is_unbiased_on_a_deeply_colored_dispersive_stone() {
    // A long absorbing path: the branches near the cutoff are recorded in the bins that transmit
    // and absorbed far below the cutoff in the others.
    let mut material = GemMaterial::new_custom(
        "cache test colored moissanite-like",
        2.65,
        0.07,
        0.043,
        [0.3, 0.6, 0.9],
    );
    material.absorption_path_scale *= 8.0;
    assert!(
        dispersion_b_minus_g(&material) > DISPERSION_GATE_BG,
        "every branch must be a per-bin record"
    );
    assert_paired_completion(material, (10, 6, 192), "colored dispersive");
}

/// Cutoff of the paired completion tests: coarse, so most positions complete on every sample
/// (`p = min(1, 8 r)`) and dropped branches sit next to kept ones (mode twins, per-bin
/// neighbours), where a wrong cover decision would show.
pub(super) const PAIRED_CUTOFF: f32 = 0.02;

/// A pixel whose Y z score reaches this size in the first run is run again on fresh samples.
const SCREEN_Z: f64 = 3.0;

/// Each confirmation stage of a screened pixel draws this many times the first run's samples.
const CONFIRM_FACTORS: [u32; 3] = [16, 256, 4096];

/// The largest size a counted pixel score may have: a confirmation stage that reaches it is
/// followed by the next stage.
const CONFIRM_LIMIT: f64 = 5.0;

/// Running sums of a stream of paired differences, per XYZ component.
#[derive(Default)]
struct Paired {
    n: f64,
    sum: [f64; 3],
    squares: [f64; 3],
}

impl Paired {
    /// Adds one difference.
    fn add(&mut self, d: Vec3) {
        self.n += 1.0;
        for (i, v) in d.to_array().into_iter().enumerate() {
            let v = f64::from(v);
            self.sum[i] += v;
            self.squares[i] = v.mul_add(v, self.squares[i]);
        }
    }

    /// What the differences of component `i` say about their mean against zero.
    ///
    /// A sum or square that is not finite is checked first, so no roundoff clamp hides it.
    fn score(&self, i: usize) -> Score {
        if !(self.sum[i].is_finite() && self.squares[i].is_finite()) {
            return Score::Invalid;
        }
        if self.n < 2.0 {
            return Score::Insufficient;
        }
        let mean = self.sum[i] / self.n;
        let variance =
            mean.mul_add(-mean, self.squares[i] / self.n).max(0.0) * self.n / (self.n - 1.0);
        let spread = (variance / self.n).sqrt();
        if spread > 0.0 {
            Score::Z(mean / spread)
        } else if mean.abs() > 0.0 {
            Score::Z(f64::INFINITY)
        } else {
            Score::Identical
        }
    }

    /// The score of Y, or an error when the differences of any component are not finite.
    fn luminance_score(&self, what: &str) -> Result<Score, String> {
        if (0..3).any(|i| self.score(i) == Score::Invalid) {
            return Err(format!(
                "{what}: a paired difference is not finite (sums {:?})",
                self.sum
            ));
        }
        Ok(self.score(1))
    }
}

/// What the paired differences of one component say about their mean.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Score {
    /// A difference, a sum or a square is not finite.
    Invalid,
    /// Fewer than two values: nothing can be said.
    Insufficient,
    /// Every difference is zero.
    Identical,
    /// The z score of the mean.
    Z(f64),
}

/// What the paired decomposition accumulates over the frame.
#[derive(Default)]
struct PairedRun {
    /// `kept + completion - traced`: zero mean when the cover test is right.
    frame: Paired,
    /// `traced - stratified`: phase A's quadrature, printed only.
    quadrature: Paired,
    compared: u64,
    fired: u64,
    kept_y: f64,
    total_y: f64,
}

impl PairedRun {
    /// Prints the run's summary and asserts the rule of `assert_paired_completion_in`.
    ///
    /// A completion fired, every counted pixel score passes `assert_z_stats` at
    /// [`CONFIRM_LIMIT`], and the
    /// frame's z of each XYZ component over the first run is below 4.
    fn assert_rule(&self, pixel_zs: &[f64], confirmed_pixels: u32, label: &str) {
        let z_of = |p: &Paired| [0, 1, 2].map(|i| p.score(i));
        println!(
            "{label}: {} samples compared, {:.1} % fired, kept part is {:.1} % of the total Y; {confirmed_pixels} of {} pixels confirmed on fresh samples; frame z (X, Y, Z) {:?}, quadrature z {:?}",
            self.compared,
            100.0 * self.fired as f64 / self.compared.max(1) as f64,
            100.0 * self.kept_y / self.total_y.max(1e-12),
            pixel_zs.len(),
            z_of(&self.frame),
            z_of(&self.quadrature),
        );
        assert!(self.fired > 0, "{label}: no sample fired the completion");
        assert_z_stats(pixel_zs, CONFIRM_LIMIT, label);
        for (i, score) in z_of(&self.frame).into_iter().enumerate() {
            match score {
                Score::Z(z) => {
                    assert!(z.abs() < 4.0, "{label}: frame z of component {i} is {z}");
                }
                Score::Identical => {}
                Score::Invalid | Score::Insufficient => {
                    panic!("{label}: the frame's component {i} is {score:?}");
                }
            }
        }
    }
}

/// One sample of a paired pixel: the cache's parts, the trace through the position's ray and the
/// trace through the sample's own jittered ray. `None` when the cache has nothing for the pixel.
type PairedSample<'a> = &'a dyn Fn(u32) -> Option<(SampleParts, Vec3, Vec3)>;

/// The Y z score a pixel counts with under the staged rule, and whether it was confirmed.
///
/// The first run takes the samples `0..samples` and adds them to `run`. A score below
/// [`SCREEN_Z`] counts as it is. Otherwise the pixel is run again, stage by stage, on
/// `CONFIRM_FACTORS[k] * samples` fresh sample indices that follow those of every earlier run. A
/// stage whose Y score is below [`CONFIRM_LIMIT`] in size, or the last stage, ends the run and the
/// pixel counts with the Y score of that stage alone. Each stage prints one line naming `what`,
/// both scores and both means. `Ok(None)` when the first run has no score (too few values, or
/// every difference zero). A confirmation whose differences are all zero counts as zero.
///
/// An error for a difference that is not finite, in any component and any run, and for a
/// screened pixel a confirmation cannot judge.
fn paired_pixel_score(
    sample: PairedSample<'_>,
    samples: u32,
    run: &mut PairedRun,
    what: &str,
) -> Result<Option<(f64, bool)>, String> {
    let mut paired = Paired::default();
    for s in 0..samples {
        let Some((parts, traced, stratified)) = sample(s) else {
            continue;
        };
        paired.add(parts.total() - traced);
        run.frame.add(parts.total() - traced);
        run.quadrature.add(traced - stratified);
        run.compared += 1;
        run.fired += u64::from(parts.traced);
        run.kept_y += f64::from(parts.kept.y);
        run.total_y += f64::from(parts.total().y);
    }
    let Score::Z(z) = paired.luminance_score(what)? else {
        return Ok(None);
    };
    if z.abs() < SCREEN_Z {
        return Ok(Some((z, false)));
    }
    // The confirmation stages: fresh samples only, so no stage selects its own data.
    let mut from = samples;
    let mut confirmed = 0.0;
    for factor in CONFIRM_FACTORS {
        let to = from.saturating_add(samples.saturating_mul(factor));
        let mut confirm = Paired::default();
        let (mut cached_y, mut traced_y) = (0.0_f64, 0.0_f64);
        for s in from..to {
            let Some((parts, traced, _)) = sample(s) else {
                continue;
            };
            confirm.add(parts.total() - traced);
            cached_y += f64::from(parts.total().y);
            traced_y += f64::from(traced.y);
        }
        from = to;
        confirmed = match confirm.luminance_score(what)? {
            Score::Z(z) => z,
            Score::Identical => 0.0,
            Score::Insufficient | Score::Invalid => {
                return Err(format!(
                    "{what}: screened at z {z:.2}, but {} fresh samples cannot confirm it",
                    confirm.n
                ));
            }
        };
        println!(
            "{what}: screen z {z:.2} over {samples} samples, confirmation z {confirmed:.2} over {:.0} fresh samples (X, Y, Z: {:?}; mean Y cached {:.6}, traced {:.6})",
            confirm.n,
            [0, 1, 2].map(|i| confirm.score(i)),
            cached_y / confirm.n.max(1.0),
            traced_y / confirm.n.max(1.0),
        );
        if confirmed.abs() < CONFIRM_LIMIT {
            break;
        }
    }
    Ok(Some((confirmed, true)))
}

/// What a paired trace needs besides the cache.
struct PairedTrace<'a> {
    rig: &'a Rig,
    geom: StoneGeometry<'a>,
    prepared: PreparedMaterial<'a>,
    environment: EnvironmentSource<'a>,
    max_bounces: u32,
}

impl PairedTrace<'_> {
    /// One ordinary path-tracer sample through `ray` with the draws of `seed` and `hero_rand`.
    fn trace(&self, ray: crate::optics::raytracer::Ray, (seed, hero_rand): (u32, f32)) -> Vec3 {
        trace_spectral_ray_prepared(
            TraceRequest::new(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: self.max_bounces,
                    environment: self.environment,
                    rng_seed: seed,
                    hero_rand,
                },
                self.geom,
                &self.rig.soa,
                crate::geometry::tool::PreparedTools::none(),
                &[],
            ),
            &self.prepared,
            None,
            SurfaceScene::IDEAL,
        )
    }
}

/// Asserts that, at every cached position of a `size` x `size` frame of `material`, the cache's
/// kept part plus its completion has the mean of the path tracer through the position's ray.
///
/// The identity: `kept + completion - traced` has mean `kept - E[traced * covered]`, because the
/// fire draw is independent of the trace's draws. It is zero exactly when the cover test removes
/// from the traced sample what the records hold. `samples` samples are shaded per pixel at the
/// coarse `PAIRED_CUTOFF`.
///
/// The difference is not low-noise: the kept part sums every record, while the traced sample
/// follows one branch drawn with its probability. A small lamp's branch is drawn only a handful of
/// times per pixel, so a pixel's z is a skewed t-statistic that can be large without any bias. The
/// rule is therefore staged. A pixel whose Y z score stays below [`SCREEN_Z`] counts with that
/// score. A pixel that reaches it is run again on fresh samples (the sample indices after those of
/// every earlier run, so no run selects its own data), stage by stage, on the first run's
/// `samples` times each of [`CONFIRM_FACTORS`]. It counts with the score of the first stage below
/// [`CONFIRM_LIMIT`] in size, or of the last stage, alone: a bias grows with the square root of
/// the sample count, while a rarely drawn branch, drawn often enough, gives a Gaussian score.
/// Every counted score goes through `assert_z_stats` at [`CONFIRM_LIMIT`], and the frame's z of
/// each XYZ component over the first run must stay below 4. The quadrature term (position ray
/// against the sample's own jittered ray) is printed only: it is phase A's.
fn assert_paired_completion_in(
    material: GemMaterial,
    environment: EnvironmentSource<'_>,
    (size, max_bounces, samples): (u32, u32, u32),
    label: &str,
) {
    const TILE: u32 = 8;
    let rig = Rig::brilliant(material);
    let scene = FrameScene {
        environment,
        ..rig.scene(size, max_bounces)
    };
    let options = CacheOptions {
        settings: BuildSettings {
            tile: TILE,
            k_max: 8,
            cutoff: PAIRED_CUTOFF,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    let frame = PathCacheFrame::new(&scene, &rig.soa, StoneExtras::plain(), options)
        .expect("the stone is eligible");
    let paired_trace = PairedTrace {
        rig: &rig,
        geom: StoneGeometry::planes_only(&rig.planes),
        prepared: PreparedMaterial::new(&rig.material),
        environment: scene.environment,
        max_bounces,
    };

    let shader = frame
        .current_shader(
            &scene,
            &rig.soa,
            StoneExtras::plain(),
            &paired_trace.prepared,
        )
        .expect("the cache serves its own scene");
    let mut run = PairedRun::default();
    let mut pixel_zs = Vec::new();
    let mut confirmed_pixels = 0_u32;
    for y in 0..size {
        for x in 0..size {
            let index = frame.tile_of((x, y));
            let (x0, y0, x1, _) = tile_rect(size, size, TILE, index);
            let local = (y - y0) as usize * (x1 - x0) as usize + (x - x0) as usize;
            let Some(tile) = frame.tile(index) else {
                continue;
            };
            let count = tile.pixel_positions(local).len();
            if count == 0 {
                continue;
            }
            let pixel = y * size + x;
            let rot = pixel_rotations(pixel);
            let sample = |s: u32| -> Option<(SampleParts, Vec3, Vec3)> {
                let parts = frame.shade_sample(&shader, (x, y), s, &rot)?;
                let at = sample_draws(
                    pixel,
                    u32::try_from(pick_position(pixel, s, count)).expect("a small index"),
                    &rot,
                );
                let ray_at = |jx: f32, jy: f32| {
                    rig.camera
                        .generate_ray(x as f32, y as f32, size as f32, size as f32, jx, jy)
                };
                let draws = sample_draws(pixel, s, &rot);
                let traced = paired_trace.trace(
                    ray_at(at.jitter_x, at.jitter_y),
                    (draws.seed, draws.hero_rand),
                );
                let stratified = paired_trace.trace(
                    ray_at(draws.jitter_x, draws.jitter_y),
                    (draws.seed, draws.hero_rand),
                );
                Some((parts, traced, stratified))
            };
            let what = format!("{label}: pixel ({x}, {y}) with {count} positions");
            let score = paired_pixel_score(&sample, samples, &mut run, &what)
                .unwrap_or_else(|error| panic!("{error}"));
            if let Some((z, confirmed)) = score {
                pixel_zs.push(z);
                confirmed_pixels += u32::from(confirmed);
            }
        }
    }
    run.assert_rule(&pixel_zs, confirmed_pixels, label);
}

/// [`assert_paired_completion_in`] under the smooth test environment.
fn assert_paired_completion(material: GemMaterial, dimensions: (u32, u32, u32), label: &str) {
    assert_paired_completion_in(material, smooth_environment(), dimensions, label);
}

/// The benchmark sapphire under its Daylight studio: kept part plus completion
/// has the tracer's mean on a colored stone. A transmittance that is off by a percent moves every
/// pixel the same way and shows as a frame z far beyond 4; the small lamps make single pixels
/// heavy-tailed, which the confirmation stages of `paired_pixel_score` answer.
#[test]
fn the_completion_is_unbiased_at_every_cached_position_of_a_colored_sapphire() {
    use crate::renderer::test_stats::{bench_daylight, bench_sapphire};
    assert_paired_completion_in(
        bench_sapphire(),
        bench_daylight(),
        (16, 8, 256),
        "bench sapphire, Daylight",
    );
}

/// The colored sapphire under the smooth test environment (see the note on the equivalence
/// test of the same name in `tests_shade`).
#[test]
fn the_completion_is_unbiased_at_every_cached_position_of_a_colored_sapphire_under_smooth_light() {
    use crate::renderer::test_stats::bench_sapphire;
    assert_paired_completion(bench_sapphire(), (16, 8, 256), "bench sapphire, smooth");
}

/// The completion is unbiased at every cached position of a sapphire-like (uniaxial) stone,
/// edge positions included.
#[test]
fn the_completion_is_unbiased_at_every_cached_position_of_a_birefringent_stone() {
    assert_paired_completion(
        GemMaterial::new_custom("cache test sapphire-like", 1.768, 0.0106, 0.008, [0.0; 3]),
        (16, 8, 256),
        "sapphire-like",
    );
}

/// The same for a moissanite-like stone, where every branch is a per-bin record.
#[test]
fn the_completion_is_unbiased_at_every_cached_position_of_a_dispersive_birefringent_stone() {
    let material =
        GemMaterial::new_custom("cache test moissanite-like", 2.65, 0.07, 0.043, [0.0; 3]);
    assert!(
        dispersion_b_minus_g(&material) > DISPERSION_GATE_BG,
        "every branch must be a per-bin record"
    );
    assert_paired_completion(material, (10, 6, 192), "moissanite-like");
}

/// The score of a synthetic pixel: the cached part and the traced value of sample `s`.
fn score_of(pair: &dyn Fn(u32) -> (Vec3, Vec3)) -> Result<Option<(f64, bool)>, String> {
    let sample = |s: u32| -> Option<(SampleParts, Vec3, Vec3)> {
        let (kept, traced) = pair(s);
        let parts = SampleParts {
            kept,
            residual: Vec3::ZERO,
            traced: true,
            lost: crate::optics::raytracer::FieldSolveFailures::NONE,
        };
        Some((parts, traced, traced))
    };
    let mut run = PairedRun::default();
    paired_pixel_score(&sample, 8, &mut run, "synthetic")
}

/// Finite pairs are judged by their spread; identical ones have no score and a
/// biased one reaches the limit.
#[test]
fn finite_pairs_are_told_apart() {
    let one = Vec3::ONE;
    assert_eq!(score_of(&|_| (one, one)), Ok(None), "identical pairs");
    let varying = |s: u32| {
        let sign = if s.is_multiple_of(2) { 0.5 } else { -0.5 };
        (one + Vec3::splat(sign), one)
    };
    assert_eq!(score_of(&varying), Ok(Some((0.0, false))));
    let biased = score_of(&|_| (Vec3::splat(2.0), one)).expect("finite");
    assert_eq!(biased, Some((f64::INFINITY, true)));
}

/// One value that is not finite fails the pixel, in X or Z with a healthy Y,
/// on the cached side and on the traced side. Fails when the variance clamp or a missing score
/// swallows it.
#[test]
fn a_nonfinite_component_on_either_side_is_an_error() {
    let one = Vec3::ONE;
    let bad = [
        Vec3::new(f32::NAN, 1.0, 1.0),
        Vec3::new(1.0, 1.0, f32::INFINITY),
        Vec3::new(f32::NEG_INFINITY, 1.0, 1.0),
    ];
    for value in bad {
        let cached = score_of(&|s| (if s == 3 { value } else { one }, one));
        assert!(cached.is_err(), "cached {value:?}: {cached:?}");
        let traced = score_of(&|s| (one, if s == 3 { value } else { one }));
        assert!(traced.is_err(), "traced {value:?}: {traced:?}");
    }
}

/// A value that is not finite only among the fresh confirmation samples fails
/// the pixel. Fails when a confirmation without a score counts as zero.
#[test]
fn a_nan_in_the_confirmation_is_an_error() {
    let one = Vec3::ONE;
    // Samples 0 to 7 are the biased first run; sample 8 opens the confirmation.
    let score = score_of(&|s| {
        let cached = if s == 8 {
            Vec3::new(2.0, f32::NAN, 2.0)
        } else {
            Vec3::splat(2.0)
        };
        (cached, one)
    });
    assert!(score.is_err(), "{score:?}");
}

/// A screened pixel whose confirmation has fewer than two samples is not
/// confirmed. Fails when it counts as zero.
#[test]
fn too_few_confirmation_samples_are_an_error() {
    let sample = |s: u32| -> Option<(SampleParts, Vec3, Vec3)> {
        (s <= 8).then(|| {
            let parts = SampleParts {
                kept: Vec3::splat(2.0),
                residual: Vec3::ZERO,
                traced: true,
                lost: crate::optics::raytracer::FieldSolveFailures::NONE,
            };
            (parts, Vec3::ONE, Vec3::ONE)
        })
    };
    let mut run = PairedRun::default();
    let score = paired_pixel_score(&sample, 8, &mut run, "synthetic");
    assert!(score.is_err(), "{score:?}");
}
