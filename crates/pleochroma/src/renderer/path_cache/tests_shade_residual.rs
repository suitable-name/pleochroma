//! Phase B beyond one position: the residual completion, the position choice, and whole frames.
//!
//! The paired completion tests are in the child `paired`, the diagnostics in `diagnosis` (their
//! tables in `report`) and the direction-match scan in `scan`.

use glam::{Vec2, Vec3};

use super::{
    CacheOptions, DISPERSION_GATE_BG, ExitRecord, PathCacheFrame, PositionRef, Shader, TraceKit,
    bounce::EventKind,
    record::{BIN_SHIFT, FLAG_GLARE, FLAG_PER_BIN},
    shade::{RESIDUAL_FLOOR, is_covered, pick_position},
    signature::{BRANCH_SIG_SEED, branch_step, fold_sig},
    tests_support::{MAX_BOUNCES, Rig, SIZE, centre_ray, glass},
};
use crate::{
    optics::raytracer::{EnvironmentSource, PathEvents, cie_1931_cmf, transport::PreparedMaterial},
    renderer::{
        adaptive::ConvergenceMap,
        cpu_frame::{
            trace_live_tiles_surface_cached, trace_pixels_interleaved_surface,
            trace_pixels_interleaved_surface_cached,
        },
        env_map::{EnvironmentMap, rgb_to_spectral_radiance},
        frame_scene::{FrameScene, PixelPartition, SampleRange, StoneExtras},
        test_stats::{Stats, draw, smooth_environment},
        whitted::CUTOFF,
    },
};

mod diagnosis;
mod paired;
mod report;
mod scan;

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
    )
    .expect("the rig's material is one the cache traces");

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
    )
    .expect("the rig's material is one the cache traces");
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

/// A path is covered by a record of its branch only, and a merged record covers it whatever
/// its stored weight at the hero wavelength (also zero, as after an overflowing comb channel).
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

/// The glare scale is clamped once when the shader is built and used as it is, so the kept
/// part of a glare record follows the surface glare of the environment.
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
        let environment = smooth_environment().with_surface_glare(glare);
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
        StoneExtras::plain(),
        CacheOptions::default(),
    )
    .expect("the glass stone is eligible")
}

fn luminance_sum(pixels: &[Vec3]) -> f64 {
    pixels.iter().map(|p| f64::from(p.y)).sum()
}

/// The whole frame as one partition.
const WHOLE_FRAME: PixelPartition = PixelPartition {
    first_pixel: 0,
    stride: 1,
};

/// `count` samples from sample index `offset`.
const fn samples(offset: u32, count: u32) -> SampleRange {
    SampleRange { offset, count }
}

#[test]
fn a_cached_frame_has_the_same_mean_as_the_traced_frame() {
    let rig = Rig::brilliant(glass());
    let scene = FrameScene {
        environment: smooth_environment(),
        ..rig.scene(12, MAX_BOUNCES)
    };
    let extras = StoneExtras::plain();
    let cache = cached_frame(&scene, &rig);
    let cached = trace_pixels_interleaved_surface_cached(
        &scene,
        extras,
        &rig.soa,
        WHOLE_FRAME,
        samples(0, 96),
        Some(&cache),
    )
    .expect("a valid frame");
    let traced = trace_pixels_interleaved_surface(&scene, extras, &rig.soa, 0, 1, 0, 384)
        .expect("a valid frame");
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
        environment: smooth_environment(),
        ..rig.scene(12, MAX_BOUNCES)
    };
    let extras = StoneExtras::plain();
    let cache = cached_frame(&scene, &rig);
    let live = ConvergenceMap::new(12, 12, 4).live_tiles();
    let pixels = 12 * 12;
    let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    trace_live_tiles_surface_cached(
        &scene,
        extras,
        &rig.soa,
        &live,
        samples(0, 6),
        (&mut sum, &mut half_b),
        Some(&cache),
    )
    .expect("a valid frame");

    let full = trace_pixels_interleaved_surface_cached(
        &scene,
        extras,
        &rig.soa,
        WHOLE_FRAME,
        samples(0, 6),
        Some(&cache),
    )
    .expect("a valid frame");
    let mut odd = vec![Vec3::ZERO; pixels];
    for sample in (1..6).step_by(2) {
        let one = trace_pixels_interleaved_surface_cached(
            &scene,
            extras,
            &rig.soa,
            WHOLE_FRAME,
            samples(sample, 1),
            Some(&cache),
        )
        .expect("a valid frame");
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
        WHOLE_FRAME,
        samples(0, 6),
        Some(&cache),
    )
    .expect("a valid frame");
    let fresh = cached_frame(&scene, &rig);
    let other = trace_pixels_interleaved_surface_cached(
        &scene,
        extras,
        &rig.soa,
        WHOLE_FRAME,
        samples(0, 6),
        Some(&fresh),
    )
    .expect("a valid frame");
    assert_eq!(bits(&full), bits(&again));
    assert_eq!(bits(&full), bits(&other));
}
