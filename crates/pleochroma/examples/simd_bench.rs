//! Checksum-regression and timing micro-benchmark for the two CPU hot paths: the spectral
//! tracer (a fixed ray set through a Tourmaline round brilliant, 24 bounces) and the
//! meet-point solver (repeated full solves of one mid-size design). Prints wall
//! times, the detected SIMD dispatch level, and two CHECKSUMS that must never change
//! unless a numerical change is deliberate and re-baselined:
//!
//! - tracer: `rays::TRACER_CHECKSUM` -- checksum for a fixed ray set through Tourmaline
//!   (uniaxial), sensitive to any physics change in `optics::raytracer`/`simd`; re-baseline
//!   deliberately, never silently. The test step computes the same checksum over a shorter
//!   ray set (`tests/simd_bench_rays.rs`).
//! - solver mast checksum: [`SOLVER_CHECKSUM`]; it changes only with a deliberate solver
//!   numerics change
//!
//! Each checksum is compared with its pinned value, and the run exits with status 1 when one
//! differs. After a deliberate numerical change, run with `--rebaseline` to print the new values
//! (the run then exits 0) and update the constants. The tracer checksum is compared to 1e-6
//! relative and the solver's to 1e-8 relative, so a drift below those tolerances is not detected.
//!
//! Run before and after any change to `optics::raytracer`, `simd`, or
//! `geometry::meet_solver`. The timings are single runs, so use an otherwise idle machine.
//!
//! ```text
//! cargo run --profile probe -p pleochroma --example simd_bench
//! ```

use std::time::Instant;

use pleochroma_example_support::simd_bench_rays as rays;

use glam::Vec3;

/// The pinned solver mast checksum.
const SOLVER_CHECKSUM: f64 = 154.252_885_863;

/// Whether the tracer checksum matches the pinned one to the digits written down.
fn tracer_matches(checksum: Vec3) -> bool {
    rays::checksum_matches(checksum, rays::TRACER_CHECKSUM, rays::TRACER_TOLERANCE)
}

/// What a run measured.
struct Measured {
    /// The tracer checksum of the fixed ray set.
    tracer: Vec3,
    /// The solver's mast checksum; `None` when its design is not in the library.
    solver: Option<f64>,
}

fn main() {
    std::process::exit(run_main(std::env::args().skip(1), measure));
}

/// The program entry: `measure`s both hot paths, compares the checksums and returns the exit
/// status.
fn run_main(args: impl IntoIterator<Item = String>, measure: impl FnOnce() -> Measured) -> i32 {
    let rebaseline = args.into_iter().any(|arg| arg == "--rebaseline");
    println!("simd level: {:?}", pleochroma::simd::simd_level());
    verdict(rebaseline, &measure())
}

/// Runs and times both benchmarks.
fn measure() -> Measured {
    // ---- Tracer benchmark: fixed ray set, real material, deep bounces. ----
    let samples = rays::TRACER_SAMPLES;
    let start = Instant::now();
    let checksum = rays::tracer_checksum(samples);
    let tracer_elapsed = start.elapsed();
    println!(
        "tracer: {samples} samples in {tracer_elapsed:.2?} ({:.1} ns/sample), checksum {checksum:?}",
        tracer_elapsed.as_nanos() as f64 / f64::from(samples)
    );

    // ---- Solver benchmark: repeated full solves of a mid-size design. ----
    let Some(bench) = bench_design() else {
        println!(
            "solver: skipped (its design, Round Trichecker-12, comes from the design library)"
        );
        return Measured {
            tracer: checksum,
            solver: None,
        };
    };
    let schedule = pleochroma_formats::asc::parse_asc(&bench).expect("bench schedule parses");
    let mut tiers = pleochroma::geometry::meet_solver::meet_tier_inputs_from_asc(&schedule);
    for i in [0usize, 1, 2] {
        tiers[i].constraint = pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(
            schedule.tiers[i].mast,
        );
    }
    let solves = 40u32;
    let start = Instant::now();
    let mut mast_sum = 0.0f64;
    for _ in 0..solves {
        let meets =
            pleochroma::geometry::meet_solver::solve_meet_points(schedule.gear_teeth_abs(), &tiers);
        mast_sum += meets.iter().map(|s| s.mast).sum::<f64>();
    }
    let solver_elapsed = start.elapsed();
    println!(
        "solver: {solves} solves in {solver_elapsed:.2?} ({:.2} ms/solve), mast checksum {mast_sum:.9}",
        solver_elapsed.as_secs_f64() * 1000.0 / f64::from(solves)
    );

    Measured {
        tracer: checksum,
        solver: Some(mast_sum),
    }
}

/// Compares what was measured with the pins, or prints the new pins of a `--rebaseline` run.
/// Returns the exit status.
fn verdict(rebaseline: bool, measured: &Measured) -> i32 {
    let checksum = measured.tracer;
    let tracer_ok = tracer_matches(checksum);
    let solver_ok = measured
        .solver
        .map(|sum| (sum - SOLVER_CHECKSUM).abs() <= 1e-8 * SOLVER_CHECKSUM);
    let matches: Vec<bool> = std::iter::once(tracer_ok).chain(solver_ok).collect();
    let code = rays::exit_code_for(rebaseline, &matches);
    if rebaseline {
        let solver = measured
            .solver
            .map_or_else(String::new, |sum| format!(", SOLVER_CHECKSUM = {sum:.9}"));
        println!(
            "re-baseline: TRACER_CHECKSUM = Vec3::new({}, {}, {}){solver}",
            checksum.x, checksum.y, checksum.z
        );
        return code;
    }
    println!("checksums compared: {} of 2", matches.len());
    if code != 0 {
        let word = |ok: bool| if ok { "ok" } else { "CHANGED" };
        let solver = solver_ok.map_or("not measured", word);
        eprintln!(
            "simd_bench: CHECKSUM MISMATCH (tracer {}, solver {solver}): expected tracer {:?} \
             and solver {SOLVER_CHECKSUM:.9}. A numerical change that is deliberate is re-baselined \
             with --rebaseline.",
            word(tracer_ok),
            rays::TRACER_CHECKSUM,
        );
    }
    code
}

/// The "Bench design" design: the five tiers of PC 45.149 Round Trichecker-12 (Fred W. Van Sant,
/// facetdiagrams.org), read from the design library, under its own header and with a table
/// tier added. `None` without the library (see `pleochroma_vault::test_designs`).
fn bench_design() -> Option<String> {
    use pleochroma_vault::test_designs::{self, TestDesign};
    let text = test_designs::asc(TestDesign::RoundTrichecker12)?;
    let tiers = test_designs::pick_lines(
        &text,
        &[
            "a -41.000000",
            "a -90.000000",
            "a 29.730000",
            "a 25.000000",
            "a 10.000000",
        ],
    )?;
    Some(format!(
        "GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\nH Bench design\n{tiers}a 0.000000 0.44000000 n T\n"
    ))
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use pleochroma_example_support::{
        child_process::{self, ChildRun},
        simd_bench_rays as rays,
    };

    use super::{Measured, SOLVER_CHECKSUM, run_main};

    const PINNED: Option<f64> = Some(SOLVER_CHECKSUM);

    /// The program entry of the child process, with a scripted measurement; does nothing in a
    /// normal test run.
    #[test]
    fn child_process_entry() {
        let Some(scenario) = child_process::scenario() else {
            return;
        };
        let shifted = rays::TRACER_CHECKSUM * 1.01;
        let (tracer, solver): (Vec3, Option<f64>) = match scenario.as_str() {
            "match" => (rays::TRACER_CHECKSUM, PINNED),
            "solver-shifted" => (rays::TRACER_CHECKSUM, Some(SOLVER_CHECKSUM * 1.01)),
            "no-design" => (rays::TRACER_CHECKSUM, None),
            "no-design-shifted" => (shifted, None),
            _ => (shifted, PINNED),
        };
        let args = (scenario == "--rebaseline").then(|| scenario.clone());
        std::process::exit(run_main(args, || Measured { tracer, solver }));
    }

    fn child(scenario: &str, directory: Option<&std::path::Path>) -> ChildRun {
        child_process::run("tests::child_process_entry", scenario, directory)
            .expect("the child starts")
    }

    /// The process exits 0 when every compared checksum matches and says how
    /// many were compared, one of two when the solver's design is missing. Fails when the
    /// count is wrong or a match exits with another status.
    #[test]
    fn matching_checksums_exit_zero_and_say_how_many_were_compared() {
        for (scenario, compared) in [("match", "2 of 2"), ("no-design", "1 of 2")] {
            let run = child(scenario, None);
            assert_eq!(run.status, Some(0), "{scenario}: {}", run.stderr);
            assert!(
                run.stdout
                    .contains(&format!("checksums compared: {compared}")),
                "{scenario}: {}",
                run.stdout
            );
            assert!(
                !run.stderr.contains("MISMATCH"),
                "{scenario}: {}",
                run.stderr
            );
        }
    }

    /// A checksum that differs ends the process with status 1 and names which
    /// one, also without the solver's design. Fails when the entry ignores the comparison.
    #[test]
    fn a_checksum_mismatch_exits_one_and_names_the_changed_one() {
        for (scenario, reason) in [
            ("tracer-shifted", "(tracer CHANGED, solver ok)"),
            ("solver-shifted", "(tracer ok, solver CHANGED)"),
            ("no-design-shifted", "(tracer CHANGED, solver not measured)"),
        ] {
            let run = child(scenario, None);
            assert_eq!(run.status, Some(1), "{scenario}: {}", run.stderr);
            assert!(run.stderr.contains(reason), "{scenario}: {}", run.stderr);
        }
    }

    /// `--rebaseline` exits 0 on changed checksums, prints the new values and
    /// writes no file into its working directory.
    #[test]
    fn a_rebaseline_run_exits_zero_prints_the_pins_and_writes_nothing() {
        let dir = std::env::temp_dir().join(format!(
            "pleochroma_simd_bench_rebaseline_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("the directory can be created");
        let run = child("--rebaseline", Some(&dir));
        let written = std::fs::read_dir(&dir).expect("the directory").count();
        std::fs::remove_dir_all(&dir).expect("the directory can be removed");

        assert_eq!(run.status, Some(0), "{}", run.stderr);
        assert!(
            run.stdout
                .contains("re-baseline: TRACER_CHECKSUM = Vec3::new("),
            "{}",
            run.stdout
        );
        assert!(
            run.stdout.contains("SOLVER_CHECKSUM = 154.25"),
            "{}",
            run.stdout
        );
        assert!(!run.stderr.contains("MISMATCH"), "{}", run.stderr);
        assert_eq!(written, 0);
    }
}
