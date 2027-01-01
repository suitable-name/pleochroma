//! Source facts of the examples, the benches and the manifest. The examples and benches cannot
//! be called from a test, so each test reads the source text and pins the mechanism in it. The parts
//! an example or bench shares with `pleochroma-example-support` are run here instead.

use std::cell::RefCell;

use glam::Vec3;
use pleochroma::optics::raytracer::{Estimator, PathTermination};
use pleochroma_example_support::{
    bench_walk::{FrameCall, run_case},
    bounce_histogram::{
        TerminationStats, histogram_report, instrumented_row, sample_draw, walk_row,
    },
};

/// The text of a file of this crate, relative to the crate root.
fn source(path: &str) -> String {
    let full = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&full)
        .unwrap_or_else(|e| panic!("reading {full}: {e}"))
        .replace("\r\n", "\n")
}

/// The text of `text` after the first occurrence of `marker`.
fn after<'a>(text: &'a str, marker: &str) -> &'a str {
    let at = text
        .find(marker)
        .unwrap_or_else(|| panic!("`{marker}` is missing"));
    &text[at..]
}

/// The studio cases of `tracer_cpu` run both estimators, so a regression of the
/// exit-collection path the applications run moves a number.
#[test]
fn tracer_cpu_times_the_exit_collection_estimator_of_the_applications() {
    let bench = source("benches/tracer_cpu.rs");
    for case in ["studio_isotropic_collect", "studio_uniaxial_collect"] {
        let body = after(&bench, &format!("fn {case}(bencher: divan::Bencher)"));
        let body = &body[..body.find("\n}\n").expect("the case ends")];
        assert!(
            body.contains("Estimator::APP_DEFAULT"),
            "{case} does not run the apps' estimator"
        );
    }
    assert!(bench.contains("set_default_estimator,"));
}

/// What the recorded run of one bench case did, in order.
#[derive(Debug, PartialEq, Eq)]
enum BenchStep {
    Selected(Estimator),
    Traced(FrameCall),
    /// The warm-up output that was checked: the number of the call that made it.
    Checked(usize),
}

/// The case selects its estimator, traces and checks one
/// warm-up, and each timed call then has its own first pixel and sample index. Fails when the
/// sample index stays the same, when the warm-up is timed or traced after the timed calls, or
/// when the estimator is selected late.
#[test]
fn tracer_cpu_varies_the_pixels_and_samples_per_iteration() {
    let log = RefCell::new(Vec::new());
    let mut calls = 0usize;
    run_case(
        Estimator::ExitCollection,
        |estimator| log.borrow_mut().push(BenchStep::Selected(estimator)),
        |call| {
            log.borrow_mut().push(BenchStep::Traced(call));
            calls += 1;
            calls
        },
        |&output| log.borrow_mut().push(BenchStep::Checked(output)),
        |timed| {
            for _ in 0..121 {
                timed();
            }
        },
    );
    let call = |first_pixel, sample_index| {
        BenchStep::Traced(FrameCall {
            first_pixel,
            stride: 120,
            sample_index,
            samples: 1,
        })
    };
    let log = log.into_inner();
    assert_eq!(log.len(), 3 + 121);
    assert_eq!(
        log[..3],
        [
            BenchStep::Selected(Estimator::ExitCollection),
            call(0, 0),
            BenchStep::Checked(1),
        ]
    );
    // The pixel wraps after the stride, the sample index never repeats.
    assert_eq!(log[3], call(1, 1));
    assert_eq!(log[4], call(2, 2));
    assert_eq!(log[3 + 118], call(119, 119));
    assert_eq!(log[3 + 119], call(0, 120));
    assert_eq!(log[3 + 120], call(1, 121));
    let indices: Vec<u32> = log[3..]
        .iter()
        .filter_map(|step| match step {
            BenchStep::Traced(traced) => Some(traced.sample_index),
            _ => None,
        })
        .collect();
    assert_eq!(indices, (1..=121).collect::<Vec<_>>());
    assert!(source("benches/tracer_cpu.rs").contains("walk::run_case("));
}

/// The row walk asks for every pixel and sample once, with that path's own
/// draws, and sums the paths per pixel.
#[test]
fn bounce_cost_walks_every_pixel_and_sample_once() {
    let mut asked = Vec::new();
    let row = walk_row(3, 2, 2, |path| {
        asked.push((path.x, path.y, path.sample, path.draw));
        Vec3::splat((path.x * 10 + path.sample) as f32)
    });
    let ids: Vec<(u32, u32, u32)> = asked.iter().map(|a| (a.0, a.1, a.2)).collect();
    assert_eq!(
        ids,
        [
            (0, 2, 0),
            (0, 2, 1),
            (1, 2, 0),
            (1, 2, 1),
            (2, 2, 0),
            (2, 2, 1),
        ]
    );
    // Row 2 of a 3 pixel wide frame holds pixels 6, 7 and 8.
    for (x, y, sample, draw) in asked {
        assert_eq!(draw, sample_draw(y * 3 + x, sample));
    }
    assert_ne!(sample_draw(6, 0), sample_draw(6, 1));
    assert_ne!(sample_draw(6, 0), sample_draw(7, 0));
    assert_eq!(row, [1.0, 21.0, 41.0].map(Vec3::splat));
}

/// Misses, hits and capped paths land in their own bins, the misses stay out
/// of every displayed denominator, and a histogram without paths says so. Fails when a miss is
/// counted among the interior paths.
#[test]
fn bounce_cost_bins_known_paths_and_keeps_misses_out_of_the_ratios() {
    // Per path: two misses, escapes after 2 and 3 bounces, one roulette kill after 3 and one
    // path at the cap of 16.
    let script = [
        (0, PathTermination::Escaped),
        (0, PathTermination::Escaped),
        (2, PathTermination::Escaped),
        (3, PathTermination::Escaped),
        (3, PathTermination::RussianRoulette),
        (16, PathTermination::HitCap),
    ];
    let mut stats = TerminationStats::new(16);
    let mut next = script.into_iter();
    let row = instrumented_row(3, 0, 2, &mut stats, |_| {
        let (bounces, reason) = next.next().expect("six paths");
        (Vec3::ONE, bounces, reason)
    });
    assert_eq!(row, [Vec3::splat(2.0); 3]);
    let mut bins = [0u64; 17];
    (bins[0], bins[2], bins[3], bins[16]) = (2, 1, 2, 1);
    assert_eq!(stats.bounce_counts(), bins);
    assert_eq!((stats.total(), stats.first_test_misses()), (6, 2));

    let report = histogram_report(&stats, 16);
    for line in [
        "2 of 6 traced samples (33.33%) never hit the gem",
        "of the 4 paths that DID enter the gem",
        "escaped to environment                2 paths  ( 50.00%)",
        "killed by Russian roulette            1 paths  ( 25.00%)",
        "hit the bounce cap                    1 paths  ( 25.00%)",
        // (2 + 3 + 3 + 16) / 4 = 6; the second of four sorted counts is 3, the fourth 16.
        "mean=6.00  median=3  p95=16  max=16",
        "   8:  25.00%",
        "  16:  25.00%  (== the 'hit the bounce cap' row above",
    ] {
        assert!(report.contains(line), "`{line}` is missing in\n{report}");
    }

    let empty = histogram_report(&TerminationStats::new(16), 16);
    assert!(empty.contains("no path was traced"), "{empty}");
    let mut misses_only = TerminationStats::new(16);
    misses_only.record(0, PathTermination::Escaped);
    let misses_only = histogram_report(&misses_only, 16);
    assert!(
        misses_only.contains("1 of 1 traced samples (100.00%)"),
        "{misses_only}"
    );
    assert!(
        misses_only.contains("no path entered the gem"),
        "{misses_only}"
    );
    assert!(!misses_only.contains("NaN"), "{misses_only}");
}

/// The replica of the app's `PassBudget::commit` says it is one, the
/// 16-thread case says it runs 16 threads whatever the machine has, and the guide bench does not
/// call the index of 1.76 "diamond-like".
#[test]
fn bench_docs_state_what_the_benches_measure() {
    assert!(source("benches/guide_copy.rs").contains("REPLICA"));
    assert!(
        source("benches/diagnostic_image.rs")
            .contains("the case runs 16 threads whatever the machine has")
    );
    let guide = source("benches/guide_pass.rs");
    assert!(!guide.to_lowercase().contains("diamond-like"));
    assert!(guide.contains("1.76, a typical colored corundum or garnet"));
    // The forbidden spelling, built so that this file does not contain it.
    assert!(!guide.to_lowercase().contains(concat!("col", "our")));
}

/// The ratio to the cap-12 time is printed after the whole curve is measured, so no
/// row prints `NaN`; one untimed GPU dispatch precedes the timed curve; the misses of the first
/// test are counted when each path is recorded; the doc has no doubled word.
#[test]
fn bounce_cost_prints_every_ratio_warms_up_the_gpu_and_counts_misses_at_record_time() {
    let text = source("examples/bounce_cost.rs");
    let curve = after(&text, "fn run_cpu_curve(");
    let measured = curve
        .find("for &cap in &CPU_CAP_LIST")
        .expect("the curve loop");
    let baseline = curve.find("let baseline_12_ms").expect("the baseline");
    let printed = curve
        .find("for (cap, elapsed, luminance, mad, max_diff) in rows")
        .expect("rows");
    assert!(
        measured < baseline && baseline < printed,
        "the cap-12 baseline must be set after the loop that times every cap, before the rows print"
    );
    let gpu = after(&text, "fn run_gpu_curve(");
    assert!(
        gpu.find("renderer.accumulate(&warm_up").expect("warm-up")
            < gpu
                .find("for &cap in &GPU_CAP_LIST")
                .expect("timed GPU loop")
    );
    assert!(!text.contains("mean mean"));
}

/// The manifest comments name the example directories that read the sqlite
/// catalogue and the GPU harnesses.
#[test]
fn manifest_comments_name_the_example_directories() {
    let manifest = source("Cargo.toml");
    assert!(
        manifest.contains(
            "Used only by examples/meet_solver_validation/ and examples/meet_oracle_probe/"
        )
    );
    assert!(
        manifest.contains("`examples/gpu_equivalence_harness/` and `examples/gpu_golden_capture/`")
    );
    assert!(!manifest.contains("meet_solver_validation.rs"));
    assert!(!manifest.contains("gpu_equivalence_harness.rs"));
    // Fails when a directory the comments name is missing on disk.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    for directory in [
        "meet_solver_validation",
        "meet_oracle_probe",
        "gpu_equivalence_harness",
        "gpu_golden_capture",
    ] {
        assert!(
            root.join(directory).is_dir(),
            "the manifest names examples/{directory}/, which does not exist"
        );
    }
}

/// The unit tests of the two GPU example directories (`compare_buffers`,
/// `parse_meta`, the scene list, the summary helpers) belong to `cargo test` once the features
/// of the examples are on: both example targets set `test = true`. Without it a regression of
/// `compare_buffers` is not seen by the normal test command.
#[test]
fn gpu_example_unit_tests_run_under_cargo_test() {
    let manifest = source("Cargo.toml");
    for name in ["gpu_equivalence_harness", "gpu_golden_capture"] {
        let block = after(&manifest, &format!("[[example]]\nname = \"{name}\""));
        let block = &block[1..];
        let block = &block[..block.find("\n[[").expect("the next target")];
        assert!(
            block.lines().any(|line| line.trim() == "test = true"),
            "example {name} does not run its unit tests under cargo test"
        );
        assert!(block.contains("required-features"));
    }
}

/// Whether the manifest has an `[[example]]` block of this name with `test = true`.
fn example_has_test_target(manifest: &str, example: &str) -> bool {
    let name_line = format!("name = \"{example}\"");
    manifest.split("[[example]]").skip(1).any(|chunk| {
        let block = chunk.split("\n[").next().unwrap_or(chunk);
        let lines: Vec<&str> = block.lines().map(str::trim).collect();
        lines.contains(&name_line.as_str()) && lines.contains(&"test = true")
    })
}

/// Whether a test target compiles `file` (`examples/<name>/...` or `examples/<name>.rs`): its
/// example has `test = true`. A part that a `tests/*.rs` file also runs lives in the
/// `pleochroma-example-support` crate, not in the example's directory.
fn is_live(file: &str, manifest: &str) -> bool {
    let below = file.strip_prefix("examples/").expect("an example file");
    let first = below.split('/').next().expect("a path segment");
    let example = first.strip_suffix(".rs").unwrap_or(first);
    example_has_test_target(manifest, example)
}

/// Every `.rs` file below `dir` (relative to the crate root), in path order.
fn rust_files_below(dir: &str, out: &mut Vec<String>) {
    let full = format!("{}/{dir}", env!("CARGO_MANIFEST_DIR"));
    let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&full)
        .unwrap_or_else(|e| panic!("reading {full}: {e}"))
        .map(|entry| entry.expect("a directory entry").path())
        .collect();
    paths.sort();
    for path in paths {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a UTF-8 file name")
            .to_string();
        let relative = format!("{dir}/{name}");
        if path.is_dir() {
            rust_files_below(&relative, out);
        } else if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
        {
            out.push(relative);
        }
    }
}

/// Every example file that holds unit tests is compiled by a test target, so a test of an
/// example cannot go dead again. A source scan is right here: which cargo target compiles a file
/// is a fact no test inside the file can report.
#[test]
fn every_example_file_with_unit_tests_is_compiled_by_a_test_target() {
    let manifest = source("Cargo.toml");
    let mut examples = Vec::new();
    rust_files_below("examples", &mut examples);
    let (mut seen, mut dead) = (Vec::new(), Vec::new());
    let mut by_manifest = 0_usize;
    for file in &examples {
        let text = source(file);
        let has_tests = ["#[cfg(test)]", "#[cfg(all(test", "#[test]"]
            .iter()
            .any(|marker| text.contains(marker));
        if !has_tests {
            continue;
        }
        seen.push(file.clone());
        if is_live(file, &manifest) {
            by_manifest += 1;
        } else {
            dead.push(file.clone());
        }
    }
    assert!(
        dead.is_empty(),
        "these example files hold unit tests that no test target compiles: give the example \
         `test = true` or move the tested part into pleochroma-example-support: {dead:?}"
    );
    assert!(seen.len() >= 10, "the scan saw only {} files", seen.len());
    assert!(by_manifest >= 1, "no file is live through `test = true`");
    for required in [
        "examples/meet_oracle_probe/main.rs",
        "examples/meet_oracle_probe/linalg.rs",
        "examples/meet_oracle_probe/analyze.rs",
        "examples/meet_oracle_probe/candidates.rs",
        "examples/meet_solver_validation/main.rs",
        "examples/meet_solver_validation/scoring.rs",
        "examples/meet_solver_validation/print_report.rs",
    ] {
        assert!(
            seen.iter().any(|file| file == required),
            "{required} not seen"
        );
    }
}

/// The decision of the guard, on literals.
#[test]
fn the_live_rule_follows_the_manifest() {
    let on = "[[example]]\nname = \"x\"\ntest = true\n";
    let off = "[[example]]\nname = \"x\"\ntest = false\n";
    let other = "[[example]]\nname = \"y\"\ntest = true\n";
    let a = "examples/x/a.rs";
    assert!(is_live(a, on));
    assert!(!is_live(a, off));
    assert!(!is_live(a, ""));
    assert!(!is_live(a, other));
    assert!(is_live("examples/x.rs", on));
}

/// The pure logic of the golden capture and of the harness summary lives in the
/// library, where the normal `cargo test` runs its tests, and the examples only re-export it, so
/// the logic cannot be forked back into a file no normal test run reaches.
#[test]
fn golden_capture_and_summary_logic_lives_in_the_library() {
    for (example, library) in [
        ("compare", "compare"),
        ("meta", "meta"),
        ("scenes", "scenes"),
    ] {
        let shim = source(&format!("examples/gpu_golden_capture/{example}.rs"));
        assert!(
            shim.contains(&format!(
                "pub use pleochroma::renderer::golden_capture::{library}::*;"
            )),
            "the example's {example}.rs does not re-export the library module"
        );
        assert!(shim.lines().count() < 10, "{example}.rs holds logic again");
        let lib = source(&format!("src/renderer/golden_capture/{library}.rs"));
        assert!(
            lib.contains("#[cfg(test)]\nmod tests {"),
            "{library} lost its tests"
        );
    }
    let compare = source("src/renderer/golden_capture/compare.rs");
    assert!(compare.contains("fn identical_buffers_are_exact()"));
    assert!(compare.contains("use crate::renderer::z_stats::"));
    let summary = source("examples/gpu_equivalence_harness/summary.rs");
    assert!(summary.contains("pub use pleochroma::renderer::harness_summary::"));
    assert!(!summary.contains("fn parse_cli("));
    assert!(source("src/renderer/harness_summary.rs").contains("fn parse_cli("));
    let renderer = source("src/renderer/mod.rs");
    for module in ["pub mod golden_capture;", "pub mod harness_summary;"] {
        assert!(renderer.contains(module), "renderer/mod.rs lost `{module}`");
    }
    // The statistics and the zoned stones the comparison and the scenes use are not gated.
    assert!(renderer.contains("pub mod z_stats;"));
    assert!(renderer.contains("pub mod zoned_cases;"));
}

/// The gallery takes both columns from the partitioned tracer over every available
/// core, reads the tap count from `RayOptions::default()` and says in the page text which
/// estimator the path-traced column runs. What the partitions trace and where the sums go is
/// observed in `whitted_gallery_partitions.rs`.
#[test]
fn whitted_gallery_traces_in_partitions_with_the_stated_estimator() {
    let text = source("examples/whitted_gallery.rs");
    for column in [
        "let workers = available_workers();",
        "let ray = ray_column(",
        "let path = path_column(",
    ] {
        assert!(text.contains(column), "the gallery lost `{column}`");
    }
    assert!(
        !text.contains("#[expect("),
        "a lint expectation is back in the gallery"
    );
    assert!(text.contains("const PATH_SAMPLES: u32 = 256;"));
    assert!(
        text.matches("PATH_SAMPLES").count() >= 4,
        "the sample count is a literal again"
    );
    assert!(text.contains("RayOptions::default().sanitized().aa_taps"));
    assert!(text.contains("exit collection (the estimator the applications run)"));
    assert!(text.contains("set_default_estimator(Estimator::APP_DEFAULT);"));
}
