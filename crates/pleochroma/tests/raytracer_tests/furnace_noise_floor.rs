//! Measures what the CPU white-furnace anchors' tolerances have to cover, so that they
//! can be set from measured runs instead of by hand.
//!
//! Each anchor in the default suite compares one furnace mean with the analytic radiance
//! at the tolerance of the anchor test's own constant, which this run derives. Every anchor
//! averages over the pixels whose primary ray enters the stone (`furnace_stone_run`), and is
//! measured the same way. Two things sit inside that tolerance. The first is
//! the bounce cap: a path still inside the gem when the cap is reached is dropped with
//! its energy, so a furnace traced at cap 12 or 16 reads low by a systematic fraction
//! (about one to two percent here), while the same scene at [`HIGH_CAP`] reads the
//! environment's radiance within noise. The second is the sampling noise at the anchor's
//! budget. A branch mis-weighted by a few percent hides inside the sum of the two.
//!
//! This run repeats every anchor's scene over [`SEEDS`] independent seeds at the anchor's
//! own cap and sample count, at 4 and 16 times that count, and once at [`HIGH_CAP`]. Per
//! level it prints the bias (the mean signed relative error over the seeds), the noise
//! (their standard deviation) and the worst single run; then the truncation loss (the
//! bias at the anchor's cap less the bias at the high cap), the cross-cap drift the
//! existing drift check would see, and the tolerance the measurements justify at the
//! anchor's own settings (`|bias| + 4 sigma`). It fails on four findings only: a measured
//! value that is not finite (or a negative noise), a bias
//! at the high cap beyond four standard errors, at every sample count measured at that cap
//! (a real energy error, not truncation),
//! noise that does not fall with the square root of the sample count (the extrapolation
//! would be invalid), or a tolerance of the anchor's test outside `[floor, 3 x floor]` of the
//! justified one (eight anchors, one per furnace test).
//!
//! The seed salts differ above the sample-index bits: the fixture combines the salt and
//! the sample index by exclusive-or, so salts that differed only in their low bits would
//! permute the samples' seeds instead of changing them, and every run would be the same.
//!
//! The concave anchor's gate is on the mean with the dropped exit-split energy added back,
//! which needs the counter that exists only when `debug_assertions` are on; a release run
//! without them skips that anchor and says so. The release run that measures it
//! therefore turns the assertions on with `RUSTFLAGS='-C debug-assertions=on'` (the counter
//! is compiled in, the optimiser still runs) and uses its own `CARGO_TARGET_DIR`, because
//! changed rustflags would otherwise rebuild the normal release target directory and rebuild it
//! again on the next ordinary run.
//!
//! Ignored by default (minutes in release, hours unoptimised). Run it with
//!
//! ```text
//! CARGO_TARGET_DIR=target/noise-floor RUSTFLAGS='-C debug-assertions=on' cargo test -p pleochroma --release --test raytracer_tests -- furnace_noise_floor --ignored --nocapture
//! ```

mod verdict;
mod verdict_tests;

use std::thread;

use glam::Vec3;
use pleochroma::{
    geometry::{GpuFacetPlane, StoneGeometry, cuts::StandardGemCuts},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            EnvironmentSource, FacetFinish, Ray, TraceRay, intersect_polyhedron, intersect_stone,
            refraction::exit_split_truncated_energy_take, trace_spectral_ray,
            trace_spectral_ray_geom, trace_spectral_ray_with_finish,
        },
    },
    renderer::env_map::EnvironmentMap,
};

use crate::{
    fixtures::{
        FurnaceHero, bruted_girdle_finishes, concave_groove_tools, furnace_stone_run_with_hero,
        uniform_furnace_target,
    },
    material_equivalence_finish::{
        FROSTED_ISOTROPIC_CAP, FROSTED_ISOTROPIC_SAMPLES_PER_PIXEL, FROSTED_ISOTROPIC_TOLERANCE,
    },
    white_furnace_energy_conservation::{
        BIREFRINGENT_ANALYTIC_TOLERANCE, BIREFRINGENT_CAP, BIREFRINGENT_CROSS_CAP_TOLERANCE,
        BIREFRINGENT_SAMPLES_PER_PIXEL, CONCAVE_CAP, CONCAVE_SAMPLES_PER_PIXEL, CONCAVE_TOLERANCE,
        CONCAVE_TRUNCATED_CEILING, FROSTED_BIREFRINGENT_CAP,
        FROSTED_BIREFRINGENT_SAMPLES_PER_PIXEL, FROSTED_BIREFRINGENT_TOLERANCE,
        FURNACE_ANCHOR_TESTS, POLISHED_ISOTROPIC_CAP, POLISHED_ISOTROPIC_SAMPLES_PER_PIXEL,
        POLISHED_ISOTROPIC_TOLERANCE, add_back_truncated_energy, polished_isotropic_material,
    },
    white_furnace_stone_anchors::{
        DISPERSIVE_LOSSLESS_SCATTERING_TOLERANCE, DISPERSIVE_SCATTERING_HERO,
        DISPERSIVE_SCATTERING_SAMPLES_PER_PIXEL, EDGE_ROUNDING_TOLERANCE,
        LOSSLESS_SCATTERING_TOLERANCE, STONE_ANCHOR_CAP, STONE_ANCHOR_SAMPLES_PER_PIXEL,
        dispersive_scattering_material, edge_rounding_material, lossless_scattering_material,
    },
};

use self::verdict::{Level, check, justified_tolerance, round_up, summarise};

/// Radiance of the uniform environment, as in every anchor.
const L0: f32 = 2.5;
/// Independent runs per level, each with its own seed salt and thread. Sixteen keeps the noise
/// estimate, which the ratio check uses, from scattering by chance.
const SEEDS: usize = 16;
/// Multiples of the anchor's own samples per pixel that are measured at its own cap.
const LADDER: [u32; 3] = [1, 4, 16];
/// A bounce cap at which the truncation loss is negligible.
const HIGH_CAP: u32 = 256;
/// Standard deviations of headroom a justified tolerance leaves above the bias.
const SIGMA: f32 = 4.0;

/// One furnace anchor of the default suite: its scene and the test that pins it.
struct Anchor {
    /// Short name for the report.
    name: &'static str,
    /// The default-suite test whose tolerance this measures.
    test_name: &'static str,
    /// That test's tolerance on the relative error.
    tolerance: f32,
    /// That test's samples per pixel.
    spp: u32,
    /// That test's hero draw.
    hero: FurnaceHero,
    /// That test's bounce cap.
    max_bounces: u32,
    /// The material.
    material: GemMaterial,
    /// Per-facet finishes, `None` for all polished.
    finishes: Option<Vec<FacetFinish>>,
    /// Whether the stone carries the table groove of the concave anchor.
    concave: bool,
}

/// A colorless, non-dispersive custom material with birefringence `delta`.
fn probe(name: &'static str, delta: f32) -> GemMaterial {
    GemMaterial::new_custom(name, 1.5, 0.0, delta, [0.0, 0.0, 0.0])
}

/// The anchors, with the caps, sample counts and tolerances their tests use.
///
/// Every number is read from the anchor tests' constants and material builders (the
/// edge-rounding and lossless-scattering anchors live in `tests/` too, so nothing is copied).
fn anchors(plane_count: usize) -> Vec<Anchor> {
    let frosted = || Some(bruted_girdle_finishes(plane_count));
    vec![
        Anchor {
            name: "birefringent",
            test_name: "birefringent_white_furnace_energy_conservation_holds",
            tolerance: BIREFRINGENT_ANALYTIC_TOLERANCE,
            spp: BIREFRINGENT_SAMPLES_PER_PIXEL,
            hero: FurnaceHero::Hashed,
            max_bounces: BIREFRINGENT_CAP,
            material: probe("birefringent furnace probe", 0.03),
            finishes: None,
            concave: false,
        },
        Anchor {
            name: "frosted girdle, birefringent",
            test_name: "frosted_girdle_birefringent_white_furnace_energy_conservation_holds",
            tolerance: FROSTED_BIREFRINGENT_TOLERANCE,
            spp: FROSTED_BIREFRINGENT_SAMPLES_PER_PIXEL,
            hero: FurnaceHero::Hashed,
            max_bounces: FROSTED_BIREFRINGENT_CAP,
            material: probe("frosted birefringent furnace probe", 0.03),
            finishes: frosted(),
            concave: false,
        },
        Anchor {
            name: "frosted girdle, isotropic",
            test_name: "frosted_girdle_white_furnace_energy_conservation_still_holds",
            tolerance: FROSTED_ISOTROPIC_TOLERANCE,
            spp: FROSTED_ISOTROPIC_SAMPLES_PER_PIXEL,
            hero: FurnaceHero::Hashed,
            max_bounces: FROSTED_ISOTROPIC_CAP,
            material: probe("frosted furnace probe", 0.0),
            finishes: frosted(),
            concave: false,
        },
        Anchor {
            name: "concave groove",
            test_name: "concave_fixture_white_furnace_energy_conservation_holds",
            tolerance: CONCAVE_TOLERANCE,
            spp: CONCAVE_SAMPLES_PER_PIXEL,
            hero: FurnaceHero::Hashed,
            max_bounces: CONCAVE_CAP,
            material: GemMaterial::new_custom(
                "Concave furnace probe",
                1.5,
                0.02,
                0.0,
                [0.0, 0.0, 0.0],
            ),
            finishes: None,
            concave: true,
        },
        Anchor {
            name: "edge rounding",
            test_name: "edge_rounding_white_furnace_energy_conservation_holds",
            tolerance: EDGE_ROUNDING_TOLERANCE,
            spp: STONE_ANCHOR_SAMPLES_PER_PIXEL,
            max_bounces: STONE_ANCHOR_CAP,
            hero: FurnaceHero::Hashed,
            material: edge_rounding_material(),
            finishes: None,
            concave: false,
        },
        Anchor {
            name: "lossless scattering",
            test_name: "lossless_scattering_white_furnace_energy_conservation_holds",
            tolerance: LOSSLESS_SCATTERING_TOLERANCE,
            spp: STONE_ANCHOR_SAMPLES_PER_PIXEL,
            max_bounces: STONE_ANCHOR_CAP,
            hero: FurnaceHero::Hashed,
            material: lossless_scattering_material(),
            finishes: None,
            concave: false,
        },
        Anchor {
            name: "polished isotropic",
            test_name: "polished_isotropic_white_furnace_energy_conservation_holds",
            tolerance: POLISHED_ISOTROPIC_TOLERANCE,
            spp: POLISHED_ISOTROPIC_SAMPLES_PER_PIXEL,
            hero: FurnaceHero::Hashed,
            max_bounces: POLISHED_ISOTROPIC_CAP,
            material: polished_isotropic_material(),
            finishes: None,
            concave: false,
        },
        Anchor {
            name: "dispersive scattering",
            test_name: "dispersive_lossless_scattering_white_furnace_energy_conservation_holds",
            tolerance: DISPERSIVE_LOSSLESS_SCATTERING_TOLERANCE,
            spp: DISPERSIVE_SCATTERING_SAMPLES_PER_PIXEL,
            hero: DISPERSIVE_SCATTERING_HERO,
            max_bounces: STONE_ANCHOR_CAP,
            material: dispersive_scattering_material(),
            finishes: None,
            concave: false,
        },
    ]
}

/// Mean XYZ of one furnace run of `anchor` at `max_bounces` with `spp` samples per pixel
/// and the seed `salt`. Over stone pixels only (`furnace_stone_run`). The second value
/// is the truncated share the concave anchor added back (zero for the others).
fn furnace_mean(
    anchor: &Anchor,
    planes: &[GpuFacetPlane],
    env: &EnvironmentMap,
    max_bounces: u32,
    spp: u32,
    salt: u32,
) -> (Vec3, f64) {
    if anchor.concave {
        let tools = concave_groove_tools();
        let geom = StoneGeometry {
            planes,
            tools: &tools,
        };
        // The counter is per thread and this run stays on one, so reset it first.
        let _ = exit_split_truncated_energy_take();
        let run = furnace_stone_run_with_hero(
            spp,
            salt,
            anchor.hero,
            |ray| intersect_stone(ray, geom).map(|hit| hit.facet_idx),
            |ray, seed, hero| {
                trace_spectral_ray_geom(
                    TraceRay {
                        initial_ray: ray,
                        max_bounces,
                        environment: EnvironmentSource::hdr(env),
                        rng_seed: seed,
                        hero_rand: hero,
                    },
                    geom,
                    &anchor.material,
                    Fluorescence::none(),
                    None,
                )
            },
        );
        // The anchor's gate is on the mean with the dropped exit-split energy added back.
        return add_back_truncated_energy(
            run.mean,
            uniform_furnace_target(L0),
            run.samples,
            exit_split_truncated_energy_take(),
        );
    }
    let trace = |ray: Ray, seed: u32, hero: f32| {
        anchor.finishes.as_deref().map_or_else(
            || {
                trace_spectral_ray(
                    TraceRay {
                        initial_ray: ray,
                        max_bounces,
                        environment: EnvironmentSource::hdr(env),
                        rng_seed: seed,
                        hero_rand: hero,
                    },
                    planes,
                    &anchor.material,
                    None,
                )
            },
            |finishes| {
                trace_spectral_ray_with_finish(
                    TraceRay {
                        initial_ray: ray,
                        max_bounces,
                        environment: EnvironmentSource::hdr(env),
                        rng_seed: seed,
                        hero_rand: hero,
                    },
                    planes,
                    finishes,
                    &anchor.material,
                    None,
                )
            },
        )
    };
    let mean = furnace_stone_run_with_hero(
        spp,
        salt,
        anchor.hero,
        |ray| intersect_polyhedron(ray, planes).map(|hit| hit.facet_idx),
        trace,
    )
    .mean;
    (mean, 0.0)
}

/// Signed relative error of each component of `mean` against `target`.
fn relative_error(mean: Vec3, target: Vec3) -> [f32; 3] {
    let rel = |v: f32, t: f32| (v - t) / t.abs().max(1e-6);
    [
        rel(mean.x, target.x),
        rel(mean.y, target.y),
        rel(mean.z, target.z),
    ]
}

/// Runs `anchor` over the seeds at `max_bounces` and `spp`, one thread per seed, and
/// summarises the relative errors. The array of handles is built eagerly, so every run
/// starts before the first is joined.
fn measure(
    anchor: &Anchor,
    planes: &[GpuFacetPlane],
    env: &EnvironmentMap,
    target: Vec3,
    max_bounces: u32,
    spp: u32,
) -> Level {
    let runs: [([f32; 3], f64); SEEDS] = thread::scope(|scope| {
        let runs: [_; SEEDS] = std::array::from_fn(|seed| {
            // Above the sample-index bits, see the module doc.
            let salt =
                0x4E46_0000 ^ ((u32::try_from(seed).expect("a seed index fits in u32") + 1) << 16);
            scope.spawn(move || {
                let (mean, truncated) = furnace_mean(anchor, planes, env, max_bounces, spp, salt);
                (relative_error(mean, target), truncated)
            })
        });
        runs.map(|run| run.join().expect("a furnace run finishes"))
    });
    let errors: [[f32; 3]; SEEDS] = std::array::from_fn(|seed| runs[seed].0);
    let truncated = runs.iter().map(|run| run.1).sum::<f64>() / SEEDS as f64;
    summarise(&errors, truncated, max_bounces, spp)
}

/// The report line of one level.
fn describe(level: &Level) -> String {
    let [bx, by, bz] = level.bias;
    let [nx, ny, nz] = level.noise;
    let [wx, wy, wz] = level.worst;
    format!(
        "cap {:>3} spp {:>5}: bias ({bx:+.4}, {by:+.4}, {bz:+.4})  noise ({nx:.4}, {ny:.4}, \
         {nz:.4})  worst ({wx:.4}, {wy:.4}, {wz:.4})",
        level.max_bounces, level.spp
    )
}

/// The cross-cap drift tolerance the measurements justify: the largest difference of
/// the two levels' biases plus `SIGMA` times the noise of that difference.
fn justified_drift(own: &Level, high: &Level) -> f32 {
    round_up(
        (0..3)
            .map(|c| {
                SIGMA.mul_add(
                    own.noise[c].hypot(high.noise[c]),
                    (own.bias[c] - high.bias[c]).abs(),
                )
            })
            .fold(0.0, f32::max),
    )
}

/// The truncation loss of one component: the bias at the anchor's own cap less the bias at the
/// high cap. It is negative when the own cap reads low, which is what a dropped path does.
fn truncation_loss(own: f64, high: f64) -> f64 {
    own - high
}

/// Prints the summary lines of one anchor: truncation loss, cross-cap drift and the
/// justified tolerance.
fn report(anchor: &Anchor, own: &Level, high: &Level) {
    let [tx, ty, tz] =
        [0, 1, 2].map(|c| truncation_loss(f64::from(own.bias[c]), f64::from(high.bias[c])));
    println!(
        "    truncation loss at cap {}: ({tx:+.4}, {ty:+.4}, {tz:+.4})",
        anchor.max_bounces
    );
    println!(
        "    cross-cap drift to cap {HIGH_CAP}: the measurements justify {:.3} (the birefringent \
         anchor checks {BIREFRINGENT_CROSS_CAP_TOLERANCE:.3} today)",
        justified_drift(own, high)
    );
    println!(
        "    tolerance {:.3} today; the measurements justify {:.3}",
        anchor.tolerance,
        justified_tolerance(own)
    );
    if anchor.concave {
        println!(
            "    truncated fraction {:.6e} (mean over the seeds), ceiling {CONCAVE_TRUNCATED_CEILING:.6e}",
            own.truncated
        );
    }
}

/// The measurement of every furnace anchor: eight anchors, each tolerance
/// within `[floor, 3 x floor]` of the one its measurements justify.
#[test]
#[ignore = "a measurement over millions of samples: run it in release with --ignored \
            --nocapture, see the module doc"]
fn furnace_noise_floor_and_the_tolerances_it_justifies() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let env = EnvironmentMap::uniform(1, 1, [L0, L0, L0]);
    let target = uniform_furnace_target(L0);
    let mut findings = Vec::new();
    for anchor in anchors(planes.len()) {
        if anchor.concave && !cfg!(debug_assertions) {
            // The dropped-energy counter exists only with debug assertions, so a release mean
            // would carry the uncorrected truncation, a different quantity than the gate.
            pleochroma_vault::test_designs::report_skip(&format!(
                "furnace_noise_floor [{}]: its gate needs the exit-split counter, which exists only with \
                 debug assertions. Run the release build with RUSTFLAGS='-C debug-assertions=on' \
                 and its own CARGO_TARGET_DIR (see the module doc)",
                anchor.name
            ));
            continue;
        }
        println!(
            "[{}] pins `{}` at tolerance {:.3} with cap {} and {} spp",
            anchor.name, anchor.test_name, anchor.tolerance, anchor.max_bounces, anchor.spp
        );
        let levels: Vec<Level> = LADDER
            .iter()
            .map(|&multiple| {
                measure(
                    &anchor,
                    &planes,
                    &env,
                    target,
                    anchor.max_bounces,
                    anchor.spp * multiple,
                )
            })
            .collect();
        let high = measure(&anchor, &planes, &env, target, HIGH_CAP, anchor.spp);
        for level in levels.iter().chain([&high]) {
            println!("    {}", describe(level));
        }
        report(&anchor, &levels[0], &high);
        check(&anchor, &levels, &high, &mut findings);
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

/// The names of the furnace tests of `source`: a `#[test]` function whose name holds
/// `white_furnace_energy_conservation` and ends in `holds`.
fn furnace_test_names(source: &str) -> Vec<String> {
    let mut after_test = false;
    let mut names = Vec::new();
    for line in source.lines().map(str::trim) {
        if line == "#[test]" {
            after_test = true;
        } else if let Some(rest) = line.strip_prefix("fn ") {
            let name = rest.split('(').next().unwrap_or_default();
            if after_test
                && name.contains("white_furnace_energy_conservation")
                && name.ends_with("holds")
            {
                names.push(name.to_string());
            }
            after_test = false;
        } else if line.starts_with('}') {
            after_test = false;
        }
    }
    names
}

/// Every furnace test of the two furnace files has exactly one anchor in
/// `anchors()` and one row of `FURNACE_ANCHOR_TESTS`, and the anchor's tolerance is the row's
/// constant (bit for bit), so a furnace test added without an anchor, or an anchor with a
/// copied tolerance, turns this red.
#[test]
fn every_furnace_test_has_a_noise_floor_anchor_with_its_own_tolerance() {
    let mut found: Vec<String> = [
        include_str!("white_furnace_energy_conservation.rs"),
        include_str!("white_furnace_stone_anchors.rs"),
        include_str!("material_equivalence_finish.rs"),
    ]
    .into_iter()
    .flat_map(furnace_test_names)
    .collect();
    found.sort();
    let mut listed: Vec<String> = FURNACE_ANCHOR_TESTS
        .iter()
        .map(|(name, _)| (*name).to_string())
        .collect();
    listed.sort();
    assert!(found.len() >= 8, "only {} furnace tests found", found.len());
    assert_eq!(
        found, listed,
        "the furnace tests and FURNACE_ANCHOR_TESTS differ"
    );
    let planes = StandardGemCuts::standard_round_brilliant();
    let anchors = anchors(planes.len());
    assert_eq!(
        anchors.len(),
        FURNACE_ANCHOR_TESTS.len(),
        "one anchor per row"
    );
    for (name, tolerance) in FURNACE_ANCHOR_TESTS {
        let anchor = anchors
            .iter()
            .find(|anchor| anchor.test_name == name)
            .unwrap_or_else(|| panic!("`{name}` has no anchor"));
        assert_eq!(
            anchor.tolerance.to_bits(),
            tolerance.to_bits(),
            "`{name}`: the anchor's tolerance is not the test's constant"
        );
    }
}

/// The truncation loss is the bias at the anchor's cap less the bias at the high
/// cap, negative when the own cap reads low and positive when it reads high.
#[test]
fn truncation_loss_is_the_gap_between_the_caps() {
    assert!(
        (truncation_loss(-0.012, 0.0) + 0.012).abs() < 1e-12,
        "a low own cap is a negative loss"
    );
    assert!(
        (truncation_loss(-0.012, -0.002) + 0.010).abs() < 1e-12,
        "the loss is measured from the high cap's bias, not from zero"
    );
    assert!(
        (truncation_loss(0.003, -0.001) - 0.004).abs() < 1e-12,
        "a high own cap is positive"
    );
    assert!(
        truncation_loss(0.007, 0.007).abs() < 1e-12,
        "equal caps lose nothing"
    );
}

/// The module doc names the way to measure the concave anchor (the release run with
/// `debug-assertions=on`, since the exit-split counter exists only with debug assertions), and
/// the skip message says the same.
#[test]
fn the_module_doc_names_the_debug_assertions_run() {
    let source = include_str!("furnace_noise_floor.rs");
    let doc: String = source
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        doc.contains("RUSTFLAGS='-C debug-assertions=on'") && doc.contains("CARGO_TARGET_DIR"),
        "the module doc must give the release run with debug assertions and its own target dir"
    );
    let skip = source
        .lines()
        .skip_while(|line| !line.contains("its gate needs the exit-split"))
        .take(3)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        skip.contains("debug-assertions=on"),
        "the skip message must name the debug-assertions run"
    );
}
