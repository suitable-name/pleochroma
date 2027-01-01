//! The cache diagnostics of the bench sapphire (a child of `tests_shade_residual`): the position
//! view, the diagnosis of one cached position and the two ignored tests that print it.

use std::collections::BTreeMap;

use glam::Vec3;

use super::{
    paired::PAIRED_CUTOFF,
    report::{BranchTally, print_branches, print_differences, print_totals, print_tree_comparison},
};
use crate::{
    geometry::tool::StoneGeometry,
    optics::raytracer::{
        EnvironmentSource, PixelRotations, Ray, apply_von_kries_white_balance,
        environment::{StudioLights, environment_white_balance, sample_environment_channels},
        integrate_channels_to_xyz, pixel_rotations, sample_draws,
        surface::SurfaceScene,
        transport::{
            PreparedMaterial, TraceRay, TraceRequest,
            reference::trace_spectral_ray_reference_prepared,
            trace_spectral_ray_attributed_prepared, wrapped_hero_wavelengths,
        },
    },
    renderer::{
        frame_scene::{FrameScene, StoneExtras},
        path_cache::{
            BuildSettings, CacheOptions, DISPERSION_GATE_BG, ExitRecord, PathCacheFrame,
            PositionRef, Shader, TraceKit,
            build::{Tree, principal_alphas},
            layout::tile_rect,
            record::{COMB_LEN, COMB_NM, DispersionShift},
            signature::fold_sig,
            tests_support::{MAX_BOUNCES, Rig, SIZE, centre_ray},
        },
        whitted::CUTOFF,
    },
};

/// Samples over which a record's kept mean is taken.
const DIAGNOSTIC_KEPT_SAMPLES: u32 = 4096;

/// Tracer samples through each position's own ray.
const DIAGNOSTIC_TRACE_SAMPLES: u32 = 65_536;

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

/// What the diagnostic reads besides the cache.
struct Diagnosis<'s, 'a> {
    scene: &'s FrameScene<'a>,
    rig: &'s Rig,
    prepared: &'s PreparedMaterial<'a>,
    shader: Shader<'s, 'a>,
    kit: TraceKit<'s, 'a>,
    studio: Option<StudioLights>,
    white_balance: Option<Vec3>,
    /// Samples over which a record's kept mean is taken.
    kept_samples: u32,
    /// Tracer samples through each position's own ray.
    trace_samples: u32,
    /// Single-wavelength reference samples through each position's own ray.
    exact_samples: u32,
}

impl<'s, 'a> Diagnosis<'s, 'a> {
    /// The shader, the kit (built with `cutoff`) and the studio lights of a frame, built as the cache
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
        let studio = environment.studio_lights();
        let white_balance = match environment {
            EnvironmentSource::Studio { .. } => Some(environment_white_balance(environment)),
            EnvironmentSource::HdrMap { .. } => None,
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
            )
            .expect("the rig's material is one the cache traces"),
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
        let shift = DispersionShift::new(self.prepared.material());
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
            let alphas = principal_alphas(self.prepared.material(), &COMB_NM);
            print_tree_comparison(record, &shift, trees, &alphas);
        }
    }

    /// Traces one tree per comb slot through the position's ray, each pruned by its own hero
    /// channel.
    fn comb_trees(&self, ray: Ray) -> Vec<Tree> {
        (0..COMB_LEN)
            .map(|slot| self.kit.trace_pruned_by_own_bin(ray, slot))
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
                TraceRequest::new(
                    TraceRay {
                        initial_ray: view.ray,
                        max_bounces: self.scene.max_bounces,
                        environment: self.scene.environment,
                        rng_seed: draws.seed,
                        hero_rand: draws.hero_rand,
                    },
                    StoneGeometry::planes_only(self.scene.planes),
                    &self.rig.soa,
                    crate::geometry::tool::PreparedTools::none(),
                    self.scene.facet_finishes,
                )
                .with_studio_lights(self.studio.as_ref()),
                self.prepared,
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
                TraceRequest::new(
                    TraceRay {
                        initial_ray: view.ray,
                        max_bounces: self.scene.max_bounces,
                        environment: self.scene.environment,
                        rng_seed: draws.seed,
                        hero_rand: draws.hero_rand,
                    },
                    StoneGeometry::planes_only(self.scene.planes),
                    &self.rig.soa,
                    crate::geometry::tool::PreparedTools::none(),
                    self.scene.facet_finishes,
                )
                .with_studio_lights(self.studio.as_ref()),
                self.prepared,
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
    let frame = PathCacheFrame::new(&scene, &rig.soa, StoneExtras::plain(), options)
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
