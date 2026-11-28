//! Phase B beyond one position: the residual completion, the position choice, and whole frames.

use std::{
    collections::BTreeMap,
    io::Write,
    time::{Duration, Instant},
};

use glam::{Vec2, Vec3};

use super::{
    BuildSettings, CacheOptions, DISPERSION_GATE_BG, ExitRecord, PathCacheFrame, PositionRef,
    SampleParts, Shader, TraceKit,
    bounce::EventKind,
    build::{Leaf, PruneBy, Tree, dispersion_b_minus_g, principal_alphas},
    layout::tile_rect,
    record::{BIN_SHIFT, COMB_LEN, COMB_NM, DEPTH_LEN, DispersionShift, FLAG_GLARE, FLAG_PER_BIN},
    shade::{RESIDUAL_FLOOR, is_covered, pick_position},
    signature::{BRANCH_SIG_SEED, branch_step, fold_sig},
    tests_shade::{MAX_BOUNCES, SIZE, Stats, assert_z_stats, centre_ray, draw, smooth_environment},
    tests_support::{Rig, glass},
};
use crate::{
    geometry::tool::StoneGeometry,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            EnvironmentSource, PathEvents, PixelRotations, Ray, apply_von_kries_white_balance,
            cie_1931_cmf,
            environment::{environment_white_balance, sample_environment_channels},
            integrate_channels_to_xyz, pixel_rotations,
            refraction::DirectionMatch,
            sample_draws,
            surface::SurfaceScene,
            transport::{
                PreparedMaterial, reference::trace_spectral_ray_reference_prepared,
                trace_spectral_ray_attributed_prepared, trace_spectral_ray_prepared,
                trace_spectral_ray_prepared_with_direction_match, wrapped_hero_wavelengths,
            },
        },
        studio_rig::StudioRig,
    },
    renderer::{
        adaptive::ConvergenceMap,
        cpu_frame::{
            trace_live_tiles_surface_cached, trace_pixels_interleaved_surface,
            trace_pixels_interleaved_surface_cached,
        },
        env_map::{EnvironmentMap, rgb_to_spectral_radiance},
        frame_scene::FrameScene,
        whitted::CUTOFF,
    },
};

/// The XYZ a stone in a uniform environment of radiance `level` shows when it loses nothing.
fn furnace_target(level: f32) -> Vec3 {
    let mut target = Vec3::ZERO;
    for step in 0..=(780 - 380) {
        let lambda = 380.0_f32 + step as f32;
        target += cie_1931_cmf(lambda) * rgb_to_spectral_radiance([level; 3], lambda);
    }
    target / crate::color::cie1931::CIE_1931_Y_INTEGRAL_5NM
}

/// Kept energy plus the completed residual equals the light a white, non-absorbing stone receives.
#[test]
fn kept_plus_pruned_energy_is_the_unpruned_energy_through_phase_b() {
    const LEVEL: f32 = 2.5;
    const SAMPLES: u32 = 48;
    // 0.6 percent is lost to the bounce cap at 16 (the path tracer loses it too); the rest is
    // noise of the completion and the half-precision weights.
    const BOUNCES: u32 = 16;
    let rig = Rig::brilliant(glass());
    let map = EnvironmentMap::uniform(1, 1, [LEVEL; 3]);
    let environment = EnvironmentSource::hdr(&map);
    let scene = FrameScene {
        environment,
        ..rig.scene(SIZE, BOUNCES)
    };
    let prepared = PreparedMaterial::new(&rig.material);
    let shader = Shader::new(&scene, &rig.soa, prepared.clone());
    let kit = TraceKit::new(
        &rig.planes,
        &rig.soa,
        &prepared,
        (BOUNCES, CUTOFF),
        DISPERSION_GATE_BG,
    );

    let (mut kept, mut total) = (Stats::default(), Stats::default());
    let mut traced = 0_u32;
    let mut residual_positions = 0_u32;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let ray = centre_ray(&rig, (x, y));
            let output = kit.position(ray);
            residual_positions += u32::from(output.residual >= RESIDUAL_FLOOR);
            let reference = PositionRef {
                records: &output.records,
                residual: output.residual,
            };
            for i in 0..SAMPLES {
                let parts = shader.shade_position(reference, ray, draw(i, u32::from(x == y) + y));
                kept.add(parts.kept);
                total.add(parts.total());
                traced += u32::from(parts.traced);
            }
        }
    }
    assert!(
        residual_positions > 0,
        "some positions drop energy under the cutoff (otherwise nothing is tested)"
    );
    assert!(traced > 0, "the completion traced at least once");
    let target = furnace_target(LEVEL);
    for (component, goal) in target.to_array().into_iter().enumerate() {
        let goal = f64::from(goal);
        let kept_ratio = kept.mean(component) / goal;
        let total_ratio = total.mean(component) / goal;
        assert!(
            kept_ratio <= 1.005,
            "component {component}: the kept part alone is {kept_ratio}"
        );
        assert!(
            (total_ratio - 1.0).abs() < 0.025,
            "component {component}: kept + completion is {total_ratio} of the light received"
        );
    }
}

#[test]
fn the_completion_traces_only_above_the_floor_and_always_at_a_large_residual() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, MAX_BOUNCES);
    let prepared = PreparedMaterial::new(&rig.material);
    let shader = Shader::new(&scene, &rig.soa, prepared.clone());
    let kit = TraceKit::new(
        &rig.planes,
        &rig.soa,
        &prepared,
        (MAX_BOUNCES, CUTOFF),
        DISPERSION_GATE_BG,
    );
    let ray = centre_ray(&rig, (8, 8));
    let output = kit.position(ray);
    let below = PositionRef {
        records: &output.records,
        residual: 0.5 * RESIDUAL_FLOOR,
    };
    let large = PositionRef {
        records: &output.records,
        residual: 0.5,
    };
    for i in 0..200 {
        assert!(!shader.shade_position(below, ray, draw(i, 3)).traced);
        assert!(
            shader.shade_position(large, ray, draw(i, 3)).traced,
            "a residual of 0.5 always traces (probability min(1, 8 * 0.5))"
        );
    }
}

fn record_with(dir: Vec3, sig: [u32; 2], weight: f32) -> ExitRecord {
    ExitRecord::new(dir, Vec2::ZERO, [weight; 8], 0, fold_sig(sig))
}

fn events_of(dir: Option<Vec3>, sig: [u32; 2]) -> PathEvents {
    PathEvents {
        escaped_dir: dir,
        signature: sig,
        ..PathEvents::default()
    }
}

#[test]
fn a_path_is_covered_by_a_record_of_its_branch_only() {
    let dir = Vec3::new(0.3, 0.8, -0.5).normalize();
    // The twin case: the same facets and events, the eigenmode after the second step differs.
    let first = branch_step(BRANCH_SIG_SEED, 4, EventKind::Transmit, false);
    let ordinary = branch_step(first, 9, EventKind::Reflect, false);
    let extraordinary = branch_step(first, 9, EventKind::Reflect, true);
    let other = branch_step(BRANCH_SIG_SEED, 2, EventKind::Reflect, false);
    let records = [
        record_with(dir, ordinary, 0.5),
        record_with(Vec3::X, other, 0.5),
    ];
    let hero = 560.0;
    assert!(is_covered(&records, hero, &events_of(Some(dir), ordinary)));
    // The same branch covers whatever the exit direction.
    assert!(is_covered(
        &records,
        hero,
        &events_of(Some(Vec3::Y), ordinary)
    ));
    // Another branch does not, even with the same direction and bounce count.
    assert!(!is_covered(
        &records,
        hero,
        &events_of(Some(dir), extraordinary)
    ));
    assert!(!is_covered(
        &records,
        hero,
        &events_of(Some(dir), BRANCH_SIG_SEED)
    ));
    // A path that returned no light has nothing to add.
    assert!(is_covered(&records, hero, &events_of(None, extraordinary)));
    // A merged record covers its branch whatever its stored weight at the hero wavelength: the
    // transmittance and the comb never decide the cover.
    let dead = [record_with(dir, ordinary, 0.0)];
    assert!(is_covered(&dead, hero, &events_of(Some(dir), ordinary)));
}

/// A per-bin record covers its branch for a hero in its bin only; a merged record, for every hero.
#[test]
fn a_per_bin_record_covers_its_branch_in_its_own_bin() {
    let dir = Vec3::new(0.3, 0.8, -0.5).normalize();
    let sig = branch_step(BRANCH_SIG_SEED, 4, EventKind::Transmit, false);
    let mut only_bin = [0.0; 8];
    only_bin[2] = 0.25;
    let per_bin = ExitRecord::new(
        dir,
        Vec2::ZERO,
        only_bin,
        FLAG_PER_BIN | (2 << BIN_SHIFT),
        fold_sig(sig),
    );
    let records = [per_bin];
    // 510 nm is in bin 2 (485 to 535 nm), 600 nm in bin 4.
    assert!(is_covered(&records, 510.0, &events_of(Some(dir), sig)));
    assert!(!is_covered(&records, 600.0, &events_of(Some(dir), sig)));
    let merged = [record_with(dir, sig, 0.25)];
    for hero in [400.0, 510.0, 600.0, 770.0] {
        assert!(is_covered(&merged, hero, &events_of(Some(dir), sig)));
    }
}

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

#[test]
fn glare_records_scale_with_the_surface_glare_of_the_environment() {
    // One glare record, nothing else: the kept part is the environment along it times the weight
    // times the glare scale, so halving the glare halves the kept light.
    let rig = Rig::brilliant(glass());
    let ray = centre_ray(&rig, (8, 8));
    let record = ExitRecord::new(
        Vec3::new(0.2, 0.9, 0.1).normalize(),
        Vec2::ZERO,
        [0.5; 8],
        FLAG_GLARE,
        0,
    );
    let kept_with = |glare: f32| {
        let environment = super::tests_shade::smooth_environment().with_surface_glare(glare);
        let scene = FrameScene {
            environment,
            ..rig.scene(SIZE, MAX_BOUNCES)
        };
        let shader = Shader::new(&scene, &rig.soa, PreparedMaterial::new(&rig.material));
        let reference = PositionRef {
            records: &[record],
            residual: 0.0,
        };
        shader.shade_position(reference, ray, draw(5, 1)).kept
    };
    let full = kept_with(1.0);
    let half = kept_with(0.5);
    assert!(full.y > 0.0);
    assert!(
        (half.y / full.y - 0.5).abs() < 1.0e-3,
        "{half:?} vs {full:?}"
    );
}

#[test]
fn the_position_choice_is_uniform_and_does_not_follow_the_sample_parity() {
    let count = 8;
    let (mut all, mut odd) = ([0_u32; 8], [0_u32; 8]);
    for sample in 0..8000_u32 {
        let position = pick_position(1234, sample, count);
        assert!(position < count);
        all[position] += 1;
        if sample % 2 == 1 {
            odd[position] += 1;
        }
    }
    for position in 0..count {
        assert!(
            (800..=1200).contains(&all[position]),
            "position {position} got {} of 8000",
            all[position]
        );
        assert!(
            (400..=600).contains(&odd[position]),
            "position {position} got {} of the 4000 odd samples",
            odd[position]
        );
    }
    assert_eq!(pick_position(9, 3, 1), 0);
}

fn cached_frame<'s, 'a>(scene: &'s FrameScene<'a>, rig: &'s Rig) -> PathCacheFrame<'s, 'a> {
    PathCacheFrame::new(
        scene,
        &rig.soa,
        (&[], Fluorescence::none(), SurfaceScene::IDEAL),
        CacheOptions::default(),
    )
    .expect("the glass stone is eligible")
}

fn luminance_sum(pixels: &[Vec3]) -> f64 {
    pixels.iter().map(|p| f64::from(p.y)).sum()
}

#[test]
fn a_cached_frame_has_the_same_mean_as_the_traced_frame() {
    let rig = Rig::brilliant(glass());
    let scene = FrameScene {
        environment: super::tests_shade::smooth_environment(),
        ..rig.scene(12, MAX_BOUNCES)
    };
    let extras = (&[][..], Fluorescence::none(), SurfaceScene::IDEAL);
    let cache = cached_frame(&scene, &rig);
    let cached = trace_pixels_interleaved_surface_cached(
        &scene,
        extras,
        &rig.soa,
        (0, 1),
        (0, 96),
        Some(&cache),
    );
    let traced = trace_pixels_interleaved_surface(&scene, extras, &rig.soa, 0, 1, 0, 384);
    let cached_mean = luminance_sum(&cached) / 96.0;
    let traced_mean = luminance_sum(&traced) / 384.0;
    let relative = (cached_mean - traced_mean).abs() / traced_mean;
    assert!(
        relative < 0.04,
        "frame luminance: cached {cached_mean}, traced {traced_mean} ({relative})"
    );
    assert!(cache.built_tiles() > 0);
}

#[test]
fn the_cached_live_pass_agrees_with_the_cached_full_frame_pass_and_its_odd_half() {
    let rig = Rig::brilliant(glass());
    let scene = FrameScene {
        environment: super::tests_shade::smooth_environment(),
        ..rig.scene(12, MAX_BOUNCES)
    };
    let extras = (&[][..], Fluorescence::none(), SurfaceScene::IDEAL);
    let cache = cached_frame(&scene, &rig);
    let live = ConvergenceMap::new(12, 12, 4).live_tiles();
    let pixels = 12 * 12;
    let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    trace_live_tiles_surface_cached(
        &scene,
        extras,
        &rig.soa,
        &live,
        (0, 6),
        (&mut sum, &mut half_b),
        Some(&cache),
    );

    let full = trace_pixels_interleaved_surface_cached(
        &scene,
        extras,
        &rig.soa,
        (0, 1),
        (0, 6),
        Some(&cache),
    );
    let mut odd = vec![Vec3::ZERO; pixels];
    for sample in (1..6).step_by(2) {
        let one = trace_pixels_interleaved_surface_cached(
            &scene,
            extras,
            &rig.soa,
            (0, 1),
            (sample, 1),
            Some(&cache),
        );
        for (acc, value) in odd.iter_mut().zip(one) {
            *acc += value;
        }
    }
    let bits = |pixels: &[Vec3]| -> Vec<[u32; 3]> {
        pixels
            .iter()
            .map(|p| p.to_array().map(f32::to_bits))
            .collect()
    };
    assert_eq!(bits(&sum), bits(&full));
    assert_eq!(bits(&half_b), bits(&odd));

    // Rendering again from the same cache, and from a fresh one, gives the same bytes.
    let again = trace_pixels_interleaved_surface_cached(
        &scene,
        extras,
        &rig.soa,
        (0, 1),
        (0, 6),
        Some(&cache),
    );
    let fresh = cached_frame(&scene, &rig);
    let other = trace_pixels_interleaved_surface_cached(
        &scene,
        extras,
        &rig.soa,
        (0, 1),
        (0, 6),
        Some(&fresh),
    );
    assert_eq!(bits(&full), bits(&again));
    assert_eq!(bits(&full), bits(&other));
}

/// Cutoff of the paired completion tests: coarse, so most positions complete on every sample
/// (`p = min(1, 8 r)`) and dropped branches sit next to kept ones (mode twins, per-bin
/// neighbours), where a wrong cover decision would show.
const PAIRED_CUTOFF: f32 = 0.02;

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

    /// The z score of the mean of component `i` against zero: `None` with fewer than two values or
    /// with no spread and a zero mean, infinite with no spread and a nonzero mean.
    fn z(&self, i: usize) -> Option<f64> {
        if self.n < 2.0 {
            return None;
        }
        let mean = self.sum[i] / self.n;
        let variance =
            mean.mul_add(-mean, self.squares[i] / self.n).max(0.0) * self.n / (self.n - 1.0);
        let spread = (variance / self.n).sqrt();
        if spread > 0.0 {
            Some(mean / spread)
        } else if mean.abs() > 0.0 {
            Some(f64::INFINITY)
        } else {
            None
        }
    }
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
        let z_of = |p: &Paired| [0, 1, 2].map(|i| p.z(i));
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
        for (i, z) in z_of(&self.frame).into_iter().enumerate() {
            if let Some(z) = z {
                assert!(z.abs() < 4.0, "{label}: frame z of component {i} is {z}");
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
/// both scores and both means. `None` when the first run has no score.
fn paired_pixel_score(
    sample: PairedSample<'_>,
    samples: u32,
    run: &mut PairedRun,
    what: &str,
) -> Option<(f64, bool)> {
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
    let z = paired.z(1)?;
    if z.abs() < SCREEN_Z {
        return Some((z, false));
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
        confirmed = confirm.z(1).unwrap_or(0.0);
        println!(
            "{what}: screen z {z:.2} over {samples} samples, confirmation z {confirmed:.2} over {:.0} fresh samples (X, Y, Z: {:?}; mean Y cached {:.6}, traced {:.6})",
            confirm.n,
            [0, 1, 2].map(|i| confirm.z(i)),
            cached_y / confirm.n.max(1.0),
            traced_y / confirm.n.max(1.0),
        );
        if confirmed.abs() < CONFIRM_LIMIT {
            break;
        }
    }
    Some((confirmed, true))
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
            ray,
            self.geom,
            &self.rig.soa,
            &[],
            &self.prepared,
            Fluorescence::none(),
            self.max_bounces,
            self.environment,
            seed,
            hero_rand,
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
    let frame = PathCacheFrame::new(
        &scene,
        &rig.soa,
        (&[], Fluorescence::none(), SurfaceScene::IDEAL),
        options,
    )
    .expect("the stone is eligible");
    let paired_trace = PairedTrace {
        rig: &rig,
        geom: StoneGeometry::planes_only(&rig.planes),
        prepared: PreparedMaterial::new(&rig.material),
        environment: scene.environment,
        max_bounces,
    };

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
                let parts = frame.shade_sample((x, y), s, &rot)?;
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
            if let Some((z, confirmed)) = paired_pixel_score(&sample, samples, &mut run, &what) {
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

/// Samples over which a record's kept mean is taken.
const DIAGNOSTIC_KEPT_SAMPLES: u32 = 4096;

/// Tracer samples through each position's own ray.
const DIAGNOSTIC_TRACE_SAMPLES: u32 = 65_536;

/// The most lines of the branch table of one position.
const DIAGNOSTIC_BRANCH_LINES: usize = 40;

/// The most lines of the kept-against-traced table of one position.
const DIAGNOSTIC_DIFFERENCE_LINES: usize = 12;

/// Tile size of the paired completion tests.
const DIAGNOSTIC_TILE: u32 = 8;

/// The pixels the diagnostic reads: the three that read the cache above the tracer.
const DIAGNOSTIC_PIXELS: [(u32, u32); 3] = [(3, 7), (2, 7), (7, 7)];

/// The cached position of a pixel: its records, residual and camera ray.
struct PositionView<'t> {
    records: &'t [ExitRecord],
    residual: f32,
    ray: Ray,
}

/// What the traced samples of one position add, per folded branch signature.
#[derive(Default)]
struct BranchTally {
    covered: u32,
    uncovered: u32,
    covered_sum: [f64; 3],
    covered_squares: [f64; 3],
    uncovered_sum: [f64; 3],
}

impl BranchTally {
    /// Adds one traced sample of tristimulus `xyz`.
    fn add(&mut self, covered: bool, xyz: Vec3) {
        let components = [f64::from(xyz.x), f64::from(xyz.y), f64::from(xyz.z)];
        if covered {
            self.covered += 1;
            for (axis, value) in components.into_iter().enumerate() {
                self.covered_sum[axis] += value;
                self.covered_squares[axis] = value.mul_add(value, self.covered_squares[axis]);
            }
        } else {
            self.uncovered += 1;
            for (axis, value) in components.into_iter().enumerate() {
                self.uncovered_sum[axis] += value;
            }
        }
    }

    /// The sum of the X, Y and Z of every sample of the branch.
    fn sum(&self) -> [f64; 3] {
        [
            self.covered_sum[0] + self.uncovered_sum[0],
            self.covered_sum[1] + self.uncovered_sum[1],
            self.covered_sum[2] + self.uncovered_sum[2],
        ]
    }
}

/// What the diagnostic reads besides the cache.
struct Diagnosis<'s, 'a> {
    scene: &'s FrameScene<'a>,
    rig: &'s Rig,
    prepared: &'s PreparedMaterial<'a>,
    shader: Shader<'s, 'a>,
    kit: TraceKit<'s, 'a>,
    studio: Option<StudioRig>,
    white_balance: Option<Vec3>,
    /// Samples over which a record's kept mean is taken.
    kept_samples: u32,
    /// Tracer samples through each position's own ray.
    trace_samples: u32,
    /// Single-wavelength reference samples through each position's own ray.
    exact_samples: u32,
}

impl<'s, 'a> Diagnosis<'s, 'a> {
    /// The shader, the kit (built with `cutoff`) and the studio rig of a frame, built as the cache
    /// builds them; `kept_samples`, `trace_samples` and `exact_samples` are the sample counts of
    /// the three means.
    fn new(
        scene: &'s FrameScene<'a>,
        rig: &'s Rig,
        prepared: &'s PreparedMaterial<'a>,
        cutoff: f32,
        (kept_samples, trace_samples, exact_samples): (u32, u32, u32),
    ) -> Self {
        let environment = scene.environment;
        let (studio, white_balance) = match environment {
            EnvironmentSource::Studio {
                light_yaw,
                light_pitch,
                ..
            } => (
                Some(StudioRig::new(light_yaw, light_pitch)),
                Some(environment_white_balance(environment)),
            ),
            EnvironmentSource::HdrMap { .. } => (None, None),
        };
        Self {
            scene,
            rig,
            prepared,
            shader: Shader::new(scene, &rig.soa, prepared.clone()),
            kit: TraceKit::new(
                &rig.planes,
                &rig.soa,
                prepared,
                (scene.max_bounces, cutoff),
                DISPERSION_GATE_BG,
            ),
            studio,
            white_balance,
            kept_samples,
            trace_samples,
            exact_samples,
        }
    }

    /// The luminance of the environment along `dir` at the comb of hero draw 0.5, white balanced,
    /// through the call the shader makes for a record.
    fn environment_y(&self, dir: Vec3, observer: Vec3) -> f32 {
        let lambdas = wrapped_hero_wavelengths::<COMB_LEN>(0.5);
        let radiance = sample_environment_channels(
            self.scene.environment,
            dir,
            &lambdas,
            self.studio.as_ref(),
            observer,
        );
        let xyz = integrate_channels_to_xyz(&radiance, &lambdas, &[1.0; COMB_LEN], 0);
        self.white_balance
            .map_or(xyz, |scale| apply_von_kries_white_balance(xyz, scale))
            .y
    }

    /// The mean X, Y and Z one record adds to a sample, over the first `kept_samples` draws of the
    /// pixel: the shader's own kept part of that record alone.
    fn kept_mean(&self, record: &ExitRecord, ray: Ray, draws: &[(u32, f32)]) -> [f64; 3] {
        let single = PositionRef {
            records: std::slice::from_ref(record),
            residual: 0.0,
        };
        let mut sum = [0.0_f64; 3];
        for &draw in draws {
            let kept = self.shader.shade_position(single, ray, draw).kept;
            sum[0] += f64::from(kept.x);
            sum[1] += f64::from(kept.y);
            sum[2] += f64::from(kept.z);
        }
        let samples = f64::from(self.kept_samples);
        [sum[0] / samples, sum[1] / samples, sum[2] / samples]
    }

    /// Prints one record of a position.
    ///
    /// The line holds kind, bounces, flags, signature, largest absorbed comb weight, the exit
    /// direction at 550 nm, for a merged record the direction at 410 nm and the angle between the
    /// two in degrees, the environment's luminance along the direction and the record's kept mean
    /// as X, Y and Z. For a merged record five more lines compare it with the per-wavelength
    /// `trees` (one per comb slot): the direction error, the weight ratio, the depth ratio, the
    /// absorbance of the leaf's own depths and the absorption ratio.
    fn print_record(
        &self,
        index: usize,
        record: &ExitRecord,
        ray: Ray,
        kept: [f64; 3],
        trees: &[Tree],
    ) {
        let kind = if record.is_per_bin() {
            format!("bin {}", record.bin())
        } else {
            "merged".to_owned()
        };
        let weight = self
            .kit
            .comb_weights(record)
            .into_iter()
            .fold(0.0_f32, f32::max);
        let shift = DispersionShift::new(self.prepared.material);
        let dir = if record.is_direct() {
            ray.dir
        } else {
            record.direction_at(550.0, &shift)
        };
        let environment = self.environment_y(dir, -ray.dir);
        let (bounces, flags, signature) = (record.bounces(), record.flags, record.signature);
        let blue = if record.is_per_bin() || record.is_direct() {
            String::new()
        } else {
            let at_410 = record.direction_at(410.0, &shift);
            let angle = dir.dot(at_410).clamp(-1.0, 1.0).acos().to_degrees();
            format!(
                " dir410 ({:+.3}, {:+.3}, {:+.3}) angle {angle:.4} deg",
                at_410.x, at_410.y, at_410.z
            )
        };
        println!(
            "  rec {index:3} {kind:<6} bounces {bounces:2} flags {flags:#07x} sig {signature:08x} wmax {weight:.4} dir550 ({:+.3}, {:+.3}, {:+.3}){blue} envY {environment:.4} kept (x, y, z) ({:.6}, {:.6}, {:.6})",
            dir.x, dir.y, dir.z, kept[0], kept[1], kept[2]
        );
        if !record.is_per_bin() && !record.is_direct() {
            let alphas = principal_alphas(self.prepared.material, &COMB_NM);
            print_tree_comparison(record, &shift, trees, &alphas);
        }
    }

    /// Traces one tree per comb slot through the position's ray, each pruned by its own hero
    /// channel.
    fn comb_trees(&self, ray: Ray) -> Vec<Tree> {
        (0..COMB_LEN)
            .map(|slot| self.kit.trace(ray, slot, PruneBy::Hero(slot)))
            .collect()
    }

    /// Traces `exact_samples` samples of the single-wavelength reference estimator through the
    /// position's ray, with the draws of the paired test, and tallies them like `trace_branches`.
    fn trace_exact(
        &self,
        view: &PositionView<'_>,
        pixel: u32,
        rot: &PixelRotations,
    ) -> BTreeMap<u32, BranchTally> {
        let mut tallies: BTreeMap<u32, BranchTally> = BTreeMap::new();
        for sample in 0..self.exact_samples {
            let draws = sample_draws(pixel, sample, rot);
            let exact = trace_spectral_ray_reference_prepared(
                view.ray,
                StoneGeometry::planes_only(self.scene.planes),
                &self.rig.soa,
                self.scene.facet_finishes,
                self.prepared,
                Fluorescence::none(),
                self.scene.max_bounces,
                self.scene.environment,
                draws.seed,
                draws.hero_rand,
                None,
                SurfaceScene::IDEAL,
                None,
            );
            let hero = wrapped_hero_wavelengths::<COMB_LEN>(draws.hero_rand)[0];
            let signature = fold_sig(exact.signature);
            let covered = view
                .records
                .iter()
                .any(|record| record.covers(signature, hero));
            tallies
                .entry(signature)
                .or_default()
                .add(covered, exact.xyz);
        }
        tallies
    }

    /// Traces `trace_samples` samples through the position's ray, with the draws of the
    /// paired test, and tallies them by folded branch signature and by cover.
    fn trace_branches(
        &self,
        view: &PositionView<'_>,
        pixel: u32,
        rot: &PixelRotations,
    ) -> BTreeMap<u32, BranchTally> {
        let mut tallies: BTreeMap<u32, BranchTally> = BTreeMap::new();
        for sample in 0..self.trace_samples {
            let draws = sample_draws(pixel, sample, rot);
            let (traced, events) = trace_spectral_ray_attributed_prepared(
                view.ray,
                StoneGeometry::planes_only(self.scene.planes),
                &self.rig.soa,
                self.scene.facet_finishes,
                self.prepared,
                Fluorescence::none(),
                self.scene.max_bounces,
                self.scene.environment,
                draws.seed,
                draws.hero_rand,
                SurfaceScene::IDEAL,
            );
            let hero = wrapped_hero_wavelengths::<COMB_LEN>(draws.hero_rand)[0];
            let signature = fold_sig(events.signature);
            let covered = view
                .records
                .iter()
                .any(|record| record.covers(signature, hero));
            tallies.entry(signature).or_default().add(covered, traced);
        }
        tallies
    }

    /// Prints everything the diagnostic knows about one cached position of a pixel.
    fn diagnose_position(
        &self,
        label: &str,
        view: &PositionView<'_>,
        (pixel, rot): (u32, &PixelRotations),
    ) {
        println!(
            "{label}: {} records, residual {:.6}",
            view.records.len(),
            view.residual
        );
        let draws: Vec<(u32, f32)> = (0..self.kept_samples)
            .map(|sample| {
                let draw = sample_draws(pixel, sample, rot);
                (draw.seed, draw.hero_rand)
            })
            .collect();
        let mut kept_by_signature: BTreeMap<u32, [f64; 3]> = BTreeMap::new();
        let mut kept_total = [0.0_f64; 3];
        let trees = self.comb_trees(view.ray);
        for (index, record) in view.records.iter().enumerate() {
            let kept = self.kept_mean(record, view.ray, &draws);
            self.print_record(index, record, view.ray, kept, &trees);
            let entry = kept_by_signature
                .entry(record.signature)
                .or_insert([0.0; 3]);
            for ((by_signature, total), value) in
                entry.iter_mut().zip(kept_total.iter_mut()).zip(kept)
            {
                *by_signature += value;
                *total += value;
            }
        }
        let tallies = self.trace_branches(view, pixel, rot);
        let exact = self.trace_exact(view, pixel, rot);
        let samples = (f64::from(self.trace_samples), f64::from(self.exact_samples));
        print_branches(&tallies, samples.0);
        print_differences(&kept_by_signature, (&tallies, &exact), samples);
        print_totals(kept_total, view.residual, (&tallies, &exact), samples);
    }

    /// Prints every cached position of pixel `(x, y)`.
    fn diagnose_pixel(&self, frame: &PathCacheFrame<'_, '_>, (x, y): (u32, u32)) {
        let size = self.scene.width;
        let index = frame.tile_of((x, y));
        let (x0, y0, x1, _) = tile_rect(size, size, DIAGNOSTIC_TILE, index);
        let local = (y - y0) as usize * (x1 - x0) as usize + (x - x0) as usize;
        let Some(tile) = frame.tile(index) else {
            println!("pixel ({x}, {y}): the tile is not built");
            return;
        };
        let positions = tile.pixel_positions(local);
        let pixel = y * size + x;
        let rot = pixel_rotations(pixel);
        for offset in 0..positions.len() {
            let at = sample_draws(pixel, u32::try_from(offset).expect("a small index"), &rot);
            let ray = self.rig.camera.generate_ray(
                x as f32,
                y as f32,
                size as f32,
                size as f32,
                at.jitter_x,
                at.jitter_y,
            );
            let position = positions.start + offset;
            let view = PositionView {
                records: tile.position_records(position),
                residual: tile.position_residual(position),
                ray,
            };
            let label = format!("pixel ({x}, {y}) position {offset} of {}", positions.len());
            self.diagnose_position(&label, &view, (pixel, &rot));
        }
    }
}

/// The leaf of `tree` with the folded branch signature `signature`, if the tree has one.
fn leaf_of(tree: &Tree, signature: u32) -> Option<&Leaf> {
    tree.leaves
        .iter()
        .find(|leaf| fold_sig(leaf.branch) == signature)
}

/// `value` with four decimals, or `-` where there is none.
fn four_decimals(value: Option<f32>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| format!("{value:.4}"))
}

/// `value` with five decimals, or `-` where there is none.
fn five_decimals(value: Option<f32>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| format!("{value:.5}"))
}

/// `numerator / denominator`, or `None` where the divisor is zero.
fn ratio(numerator: f32, denominator: f32) -> Option<f32> {
    (denominator != 0.0).then_some(numerator / denominator)
}

/// The absorption factor `exp(-depth . alphas)` of optical-depth coefficients `depth` at the
/// wavelength whose principal absorption coefficients are `alphas`: the operation order of
/// `ExitRecord::optical_depth`, which the shader's absorption follows.
#[expect(
    clippy::suboptimal_flops,
    reason = "plain operations, as in the record's own evaluation"
)]
fn absorption_factor(depth: &[f32; DEPTH_LEN], alphas: &[f32; DEPTH_LEN]) -> f32 {
    (-(depth[0] * alphas[0] + (depth[1] * alphas[1] + depth[2] * alphas[2]))).exp()
}

/// Prints five lines for a merged record against the per-wavelength `trees` (one per comb slot).
///
/// `dir error deg` (five decimals) is the angle between the record's direction at each slot's
/// wavelength and the direction of the slot's leaf with the record's signature. `weight ratio` is
/// the record's stored weight of each slot over the absorption-free weight that slot's own tree
/// gives its own channel. `depth ratio` is the record's three optical-depth coefficients over the
/// leaf's, at the slots 0, 3 and 7. `absorbance own` is `-ln` of the absorption factor of the
/// leaf's own depths at each slot's wavelength, and `absorb ratio` the factor of the record's
/// stored depths over it. `alphas` are the material's principal absorption coefficients at the
/// comb wavelengths. `-` marks a missing leaf or a zero divisor.
fn print_tree_comparison(
    record: &ExitRecord,
    shift: &DispersionShift,
    trees: &[Tree],
    alphas: &[[f32; DEPTH_LEN]; COMB_LEN],
) {
    let leaves: Vec<Option<&Leaf>> = trees
        .iter()
        .map(|tree| leaf_of(tree, record.signature))
        .collect();
    let weights = record.weights();
    let depths = record.depths();
    let mut angles = Vec::new();
    let mut weight_ratios = Vec::new();
    let mut absorbances = Vec::new();
    let mut absorb_ratios = Vec::new();
    for (slot, &leaf) in leaves.iter().enumerate() {
        let own = leaf.map(|leaf| absorption_factor(&leaf.depth, &alphas[slot]));
        let stored = (-record.optical_depth(alphas[slot])).exp();
        absorbances.push(four_decimals(own.map(|own| 0.0 - own.ln())));
        absorb_ratios.push(five_decimals(own.and_then(|own| ratio(stored, own))));
        // The angle between two nearby unit vectors comes from the cross product in `f64`: the
        // `acos` of an `f32` dot product cannot resolve an angle below about 0.02 degrees.
        let angle = leaf.map(|leaf| {
            let ours = record.direction_at(COMB_NM[slot], shift);
            ours.as_dvec3()
                .cross(leaf.dir.as_dvec3())
                .length()
                .asin()
                .to_degrees()
        });
        angles.push(angle.map_or_else(|| "-".to_owned(), |angle| format!("{angle:.5}")));
        weight_ratios.push(four_decimals(
            leaf.and_then(|leaf| ratio(weights[slot], leaf.smooth[slot])),
        ));
    }
    let mut depth_ratios = Vec::new();
    for slot in [0_usize, 3, 7] {
        let values: Vec<String> = (0..depths.len())
            .map(|axis| {
                four_decimals(
                    leaves
                        .get(slot)
                        .copied()
                        .flatten()
                        .and_then(|leaf| ratio(depths[axis], leaf.depth[axis])),
                )
            })
            .collect();
        depth_ratios.push(format!("slot {slot} ({})", values.join(", ")));
    }
    println!("      dir error deg {}", angles.join(" "));
    println!("      weight ratio {}", weight_ratios.join(" "));
    println!("      depth ratio {}", depth_ratios.join(" "));
    println!("      absorbance own {}", absorbances.join(" "));
    println!("      absorb ratio {}", absorb_ratios.join(" "));
}

/// The three components of `sum` divided by `samples`.
fn mean_of(sum: [f64; 3], samples: f64) -> [f64; 3] {
    [sum[0] / samples, sum[1] / samples, sum[2] / samples]
}

/// The sum of the tallies' per-component sums picked by `pick`.
fn total_of(tallies: &BTreeMap<u32, BranchTally>, pick: fn(&BranchTally) -> [f64; 3]) -> [f64; 3] {
    let mut total = [0.0_f64; 3];
    for tally in tallies.values() {
        for (sum, value) in total.iter_mut().zip(pick(tally)) {
            *sum += value;
        }
    }
    total
}

/// Prints the branches of a position by the luminance they add, largest first; the means are X, Y
/// and Z over `samples` traced samples.
fn print_branches(tallies: &BTreeMap<u32, BranchTally>, samples: f64) {
    let mut rows: Vec<(u32, &BranchTally)> = tallies
        .iter()
        .map(|(&signature, tally)| (signature, tally))
        .collect();
    rows.sort_by(|a, b| b.1.sum()[1].total_cmp(&a.1.sum()[1]));
    for (signature, tally) in rows.iter().take(DIAGNOSTIC_BRANCH_LINES) {
        let (covered, uncovered) = (tally.covered, tally.uncovered);
        let mean = mean_of(tally.sum(), samples);
        println!(
            "  branch {signature:08x} samples {:6} covered {covered:6} not covered {uncovered:6} mean (x, y, z) ({:.6}, {:.6}, {:.6})",
            covered + uncovered,
            mean[0],
            mean[1],
            mean[2]
        );
    }
    if rows.len() > DIAGNOSTIC_BRANCH_LINES {
        let mut rest = [0.0_f64; 3];
        for row in rows.iter().skip(DIAGNOSTIC_BRANCH_LINES) {
            for (sum, value) in rest.iter_mut().zip(row.1.sum()) {
                *sum += value;
            }
        }
        let rest = mean_of(rest, samples);
        println!(
            "  ... {} more branches, mean (x, y, z) ({:.6}, {:.6}, {:.6})",
            rows.len() - DIAGNOSTIC_BRANCH_LINES,
            rest[0],
            rest[1],
            rest[2]
        );
    }
}

/// One line of the kept-against-traced table: a signature, the kept mean, the traced covered mean
/// and its standard error.
struct DifferenceRow {
    signature: u32,
    kept: [f64; 3],
    traced: [f64; 3],
    error: [f64; 3],
    exact: [f64; 3],
    exact_error: [f64; 3],
}

/// The covered mean of a branch tally over `samples` samples and its standard error.
fn covered_mean_and_error(tally: &BranchTally, samples: f64) -> ([f64; 3], [f64; 3]) {
    let mean = mean_of(tally.covered_sum, samples);
    let mut error = [0.0_f64; 3];
    for (axis, slot) in error.iter_mut().enumerate() {
        let variance = mean[axis]
            .mul_add(-mean[axis], tally.covered_squares[axis] / samples)
            .max(0.0);
        *slot = (variance / samples).sqrt();
    }
    (mean, error)
}

impl DifferenceRow {
    /// The kept mean minus the traced covered mean, per component.
    fn difference(&self) -> [f64; 3] {
        [
            self.kept[0] - self.traced[0],
            self.kept[1] - self.traced[1],
            self.kept[2] - self.traced[2],
        ]
    }

    /// The kept mean minus the exact covered mean, per component.
    fn difference_to_exact(&self) -> [f64; 3] {
        [
            self.kept[0] - self.exact[0],
            self.kept[1] - self.exact[1],
            self.kept[2] - self.exact[2],
        ]
    }

    /// The largest absolute difference of any component.
    fn largest(&self) -> f64 {
        self.difference()
            .into_iter()
            .map(f64::abs)
            .fold(0.0, f64::max)
    }
}

/// Prints the kept mean of every covered signature against both tracers.
///
/// The first line per signature is the kept mean against the traced covered mean and its standard
/// error as X, Y and Z, the largest absolute difference of any component first. A second line
/// gives the exact (single-wavelength) covered mean, the kept mean minus it and its standard
/// error. `tallies` are the production tracer's and the reference tracer's tallies, `samples`
/// their sample counts.
fn print_differences(
    kept: &BTreeMap<u32, [f64; 3]>,
    (tallies, exact_tallies): (&BTreeMap<u32, BranchTally>, &BTreeMap<u32, BranchTally>),
    (samples, exact_samples): (f64, f64),
) {
    let empty = BranchTally::default();
    let mut rows: Vec<DifferenceRow> = kept
        .iter()
        .map(|(&signature, &kept_mean)| {
            let tally = tallies.get(&signature).unwrap_or(&empty);
            let (traced, error) = covered_mean_and_error(tally, samples);
            let exact_tally = exact_tallies.get(&signature).unwrap_or(&empty);
            let (exact, exact_error) = covered_mean_and_error(exact_tally, exact_samples);
            DifferenceRow {
                signature,
                kept: kept_mean,
                traced,
                error,
                exact,
                exact_error,
            }
        })
        .collect();
    rows.sort_by(|a, b| b.largest().total_cmp(&a.largest()));
    for row in rows.iter().take(DIAGNOSTIC_DIFFERENCE_LINES) {
        let (kept, traced, error) = (row.kept, row.traced, row.error);
        let difference = row.difference();
        println!(
            "  cover {:08x} kept ({:.6}, {:.6}, {:.6}) traced covered ({:.6}, {:.6}, {:.6}) difference ({:+.6}, {:+.6}, {:+.6}) stderr ({:.6}, {:.6}, {:.6})",
            row.signature,
            kept[0],
            kept[1],
            kept[2],
            traced[0],
            traced[1],
            traced[2],
            difference[0],
            difference[1],
            difference[2],
            error[0],
            error[1],
            error[2]
        );
        let (exact, exact_error) = (row.exact, row.exact_error);
        let to_exact = row.difference_to_exact();
        println!(
            "        exact ({:.6}, {:.6}, {:.6}) kept - exact ({:+.6}, {:+.6}, {:+.6}) exact stderr ({:.6}, {:.6}, {:.6})",
            exact[0],
            exact[1],
            exact[2],
            to_exact[0],
            to_exact[1],
            to_exact[2],
            exact_error[0],
            exact_error[1],
            exact_error[2]
        );
    }
}

/// Prints the totals of a position as X, Y and Z: kept, traced covered, traced not covered and the
/// completion, over `samples` traced samples; a second line gives the reference tracer's covered
/// and not covered totals over `exact_samples` samples and `kept + completion` against its total.
fn print_totals(
    kept: [f64; 3],
    residual: f32,
    (tallies, exact_tallies): (&BTreeMap<u32, BranchTally>, &BTreeMap<u32, BranchTally>),
    (samples, exact_samples): (f64, f64),
) {
    let covered = mean_of(total_of(tallies, |t| t.covered_sum), samples);
    let uncovered = mean_of(total_of(tallies, |t| t.uncovered_sum), samples);
    // The completion fires with probability p and keeps the sample over p, so its mean is the
    // traced mean of the paths no record covers, when the position completes at all.
    let completion = if residual >= RESIDUAL_FLOOR {
        uncovered
    } else {
        [0.0; 3]
    };
    let with_completion = [
        kept[0] + completion[0],
        kept[1] + completion[1],
        kept[2] + completion[2],
    ];
    let traced = [
        covered[0] + uncovered[0],
        covered[1] + uncovered[1],
        covered[2] + uncovered[2],
    ];
    println!(
        "  totals kept ({:.6}, {:.6}, {:.6}) traced covered ({:.6}, {:.6}, {:.6}) traced not covered ({:.6}, {:.6}, {:.6}) completion ({:.6}, {:.6}, {:.6}); kept + completion ({:.6}, {:.6}, {:.6}) against traced ({:.6}, {:.6}, {:.6})",
        kept[0],
        kept[1],
        kept[2],
        covered[0],
        covered[1],
        covered[2],
        uncovered[0],
        uncovered[1],
        uncovered[2],
        completion[0],
        completion[1],
        completion[2],
        with_completion[0],
        with_completion[1],
        with_completion[2],
        traced[0],
        traced[1],
        traced[2]
    );
    let exact_covered = mean_of(total_of(exact_tallies, |t| t.covered_sum), exact_samples);
    let exact_uncovered = mean_of(total_of(exact_tallies, |t| t.uncovered_sum), exact_samples);
    let exact = [
        exact_covered[0] + exact_uncovered[0],
        exact_covered[1] + exact_uncovered[1],
        exact_covered[2] + exact_uncovered[2],
    ];
    println!(
        "  exact totals covered ({:.6}, {:.6}, {:.6}) not covered ({:.6}, {:.6}, {:.6}); kept + completion ({:.6}, {:.6}, {:.6}) against exact ({:.6}, {:.6}, {:.6})",
        exact_covered[0],
        exact_covered[1],
        exact_covered[2],
        exact_uncovered[0],
        exact_uncovered[1],
        exact_uncovered[2],
        with_completion[0],
        with_completion[1],
        with_completion[2],
        exact[0],
        exact[1],
        exact[2]
    );
}

/// Prints the records and the traced branches of the pixels where the bench sapphire's cache reads
/// above the tracer under the Daylight studio.
///
/// Same rig, material, environment, frame (16 x 16, 8 bounces) and cache settings as
/// `assert_paired_completion_in(bench_sapphire(), bench_daylight(), (16, 8, 256), ..)`. Run it with
/// `cargo test -p pleochroma --lib -- --ignored diagnose_the_bench_sapphire_daylight_pixels --nocapture`.
#[test]
#[ignore = "diagnostic: prints the records and the traced branches of three pixels"]
fn diagnose_the_bench_sapphire_daylight_pixels() {
    use crate::renderer::test_stats::{bench_daylight, bench_sapphire};
    let (size, max_bounces) = (16, 8);
    let rig = Rig::brilliant(bench_sapphire());
    let scene = FrameScene {
        environment: bench_daylight(),
        ..rig.scene(size, max_bounces)
    };
    let options = CacheOptions {
        settings: BuildSettings {
            tile: DIAGNOSTIC_TILE,
            k_max: 8,
            cutoff: PAIRED_CUTOFF,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    let frame = PathCacheFrame::new(
        &scene,
        &rig.soa,
        (&[], Fluorescence::none(), SurfaceScene::IDEAL),
        options,
    )
    .expect("the stone is eligible");
    let prepared = PreparedMaterial::new(&rig.material);
    let diagnosis = Diagnosis::new(
        &scene,
        &rig,
        &prepared,
        PAIRED_CUTOFF,
        (
            DIAGNOSTIC_KEPT_SAMPLES,
            DIAGNOSTIC_TRACE_SAMPLES,
            DIAGNOSTIC_TRACE_SAMPLES,
        ),
    );
    for pixel in DIAGNOSTIC_PIXELS {
        diagnosis.diagnose_pixel(&frame, pixel);
    }
}

/// Kept samples of the centre-position diagnostic: the difference to resolve is about one percent
/// of a branch.
const CENTRE_KEPT_SAMPLES: u32 = 200_000;

/// Traced samples of the centre-position diagnostic.
const CENTRE_TRACE_SAMPLES: u32 = 2_000_000;

/// Single-wavelength reference samples of the centre-position diagnostic: that estimator is
/// noisier per sample than the production one.
const CENTRE_EXACT_SAMPLES: u32 = 8_000_000;

/// Prints the records and the traced branches of the centre position of pixel (8, 8) of the bench
/// sapphire under the Daylight studio.
///
/// Same rig, material, environment, frame (16 x 16, 12 bounces), cutoff and position as the
/// equivalence tests of `tests_shade`. Run it with
/// `cargo test -p pleochroma --lib -- --ignored diagnose_the_bench_sapphire_daylight_centre_position --nocapture`.
/// Read the signatures whose kept mean is above their traced covered mean in X and Z but not in
/// Y: the angle between the 410 nm and the 550 nm direction of the merged records on those
/// branches tells the linear dispersion term (large angle) from the comb weights (small angle).
///
/// The `exact` lines are the single-wavelength reference estimator on its own, independent of the
/// production tracer's shared interior path: where kept and traced differ, the exact column says
/// which side is off. The per-record `dir error deg`, `weight ratio`, `depth ratio`,
/// `absorbance own` and `absorb ratio` lines compare a merged record with the per-wavelength trees
/// of the comb slots and show where a cache error sits: in the direction (angles above a few
/// thousandths of a degree) or in the weight (ratios away from 1). `absorbance own` says how much
/// the stone absorbs along the branch, and `absorb ratio` what the record's single set of depths
/// costs against the slot's own.
#[test]
#[ignore = "diagnostic: prints the records and the traced branches of the centre position of pixel (8, 8)"]
fn diagnose_the_bench_sapphire_daylight_centre_position() {
    use crate::renderer::test_stats::{bench_daylight, bench_sapphire};
    let rig = Rig::brilliant(bench_sapphire());
    let scene = FrameScene {
        environment: bench_daylight(),
        ..rig.scene(SIZE, MAX_BOUNCES)
    };
    let prepared = PreparedMaterial::new(&rig.material);
    let diagnosis = Diagnosis::new(
        &scene,
        &rig,
        &prepared,
        CUTOFF,
        (
            CENTRE_KEPT_SAMPLES,
            CENTRE_TRACE_SAMPLES,
            CENTRE_EXACT_SAMPLES,
        ),
    );
    let output = diagnosis.kit.position(centre_ray(&rig, (8, 8)));
    let view = PositionView {
        records: &output.records,
        residual: output.residual,
        ray: centre_ray(&rig, (8, 8)),
    };
    let pixel = 8 * SIZE + 8;
    let rot = pixel_rotations(pixel);
    diagnosis.diagnose_position("centre of pixel (8, 8)", &view, (pixel, &rot));
}

/// Single-wavelength reference samples of the direction-match scan.
const SCAN_EXACT_SAMPLES: u32 = 8_000_000;

/// Production-tracer samples per bound of the direction-match scan.
const SCAN_SAMPLES: u32 = 2_000_000;

/// The squared direction-match bounds of the scan: 1.414 mrad (the default), 1.0, 0.707, 0.5 and
/// 0.354 mrad.
///
/// Below 0.354 mrad nothing changes on this stone (0.354, 0.177 and 0.088 mrad give the same mean
/// and the same noise), because no two comb wavelengths are that close.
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
            ray,
            geom,
            &rig.soa,
            scene.facet_finishes,
            &prepared,
            Fluorescence::none(),
            scene.max_bounces,
            scene.environment,
            draws.seed,
            draws.hero_rand,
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
                ray,
                geom,
                &rig.soa,
                scene.facet_finishes,
                &prepared,
                Fluorescence::none(),
                scene.max_bounces,
                scene.environment,
                (draws.seed, draws.hero_rand),
                SurfaceScene::IDEAL,
                DirectionMatch::Tolerance(bound),
            )
        });
        let base = *base_deviation.get_or_insert_with(|| moments.deviation());
        print_scan_line(bound, &moments, &exact, base);
    }
}
