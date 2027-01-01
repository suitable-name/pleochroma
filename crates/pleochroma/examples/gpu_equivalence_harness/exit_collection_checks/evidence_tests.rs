//! How the exit-estimator evidence is reported and kept. No test here needs a
//! GPU; the measurement itself is the ignored test of the parent module.

use std::path::Path;

use glam::DVec3;
use pleochroma::{
    optics::raytracer::Estimator,
    renderer::gpu::frame::{FrameDispatch, FramePath},
};
use serde_json::Value;

use super::{
    gates::{self, BATCHES, Gate, PIXELS, SIZE, Site, Verdict},
    measure_on_physical_gpu, record_gates, samples,
};
use crate::summary::{
    DispatchEvidence, Recorder, RunHeader, group, record_check_observed, record_diagnostic,
    record_dispatch, record_required_skip, report_text, run_groups,
};

/// A frame with a bright 16 x 16 stone in the middle of the 32 x 32 image.
fn bright_stone() -> (Vec<DVec3>, Vec<bool>) {
    let stone: Vec<bool> = (0..PIXELS)
        .map(|p| (8..24).contains(&(p % SIZE)) && (8..24).contains(&(p / SIZE)))
        .collect();
    let frame = stone
        .iter()
        .map(|&on| {
            if on {
                DVec3::new(0.7, 1.0, 0.4)
            } else {
                DVec3::ZERO
            }
        })
        .collect();
    (frame, stone)
}

fn document(recorder: &Recorder, passed: bool) -> Value {
    serde_json::from_str(&report_text(
        recorder,
        &RunHeader {
            suite: "full",
            date: "2026-12-21",
            build_id: "fixture",
            adapter: "fixture",
            driver: "fixture",
            driver_info: "fixture",
            features: &[],
        },
        passed,
    ))
    .expect("the report is JSON")
}

/// One near-black pixel beyond the every-pixel budget fails `max_pixel_xyz`
/// and the group while the aggregate, quadrant and tail probes pass, and the probe names the
/// pixel and component. Fails when the worst pixel is hidden, the 1e-4 floor of the denominator
/// is widened, or the gate is dropped from the group's verdict.
#[test]
fn a_near_black_pixel_over_budget_stays_failed_beside_passing_aggregates() {
    let (bright, stone) = bright_stone();
    let dark = 16 * SIZE + 16;
    for (gpu_x, expected) in [(0.0, true), (0.001, false)] {
        let mut reference_frame = bright.clone();
        reference_frame[dark] = DVec3::ZERO;
        let mut gpu = reference_frame.clone();
        gpu[dark].x = gpu_x;
        let reference = vec![reference_frame.clone(); BATCHES];
        let results = gates::accuracy(&gpu, &reference, &stone).expect("complete frames");
        if !expected {
            let worst = results[3].witness;
            assert_eq!(worst.site, Site::Pixel(dark));
            assert_eq!(worst.component, 0);
            assert_eq!(worst.observed.to_bits(), 0.001_f64.to_bits());
            assert_eq!(worst.reference.to_bits(), 0.0_f64.to_bits());
        }
        let mut recorder = Recorder::new();
        let passed = run_groups(
            &mut recorder,
            vec![group("exit_collection", |rec| {
                Ok(record_gates(
                    rec,
                    "Diamond.Branching",
                    0x6C38_85A7,
                    (gpu.as_slice(), reference_frame.as_slice()),
                    &results,
                ))
            })],
        );
        assert_eq!(passed, expected);
        let report = document(&recorder, passed);
        let children = report["groups"][0]["children"].as_array().expect("probes");
        let statuses: Vec<_> = children
            .iter()
            .map(|child| (child["id"].as_str(), child["status"].as_str()))
            .collect();
        let last = if expected { "passed" } else { "failed" };
        assert_eq!(
            statuses,
            [
                (Some("Diamond.Branching.aggregate_xyz"), Some("passed")),
                (Some("Diamond.Branching.spatial_xyz"), Some("passed")),
                (Some("Diamond.Branching.tail"), Some("passed")),
                (Some("Diamond.Branching.max_pixel_xyz"), Some(last)),
            ]
        );
        let reason = children[3]["reason"].as_str().expect("observations");
        assert!(reason.contains("same draws at that pixel"), "{reason}");
        if !expected {
            assert!(reason.contains(&format!("Pixel({dark})")), "{reason}");
        }
    }
}

/// The verdicts of the recorded run (AMD Radeon 780M, RADV, Mesa 26.3.1), gates
/// in the order aggregate, quadrants, tail, every pixel: two failures and eight inconclusive
/// probes, 15 of 25 probes passed.
const RECORDED: [(&str, Estimator, [Verdict; 4]); 4] = {
    use Verdict::{Fail, Inconclusive, Pass};
    [
        (
            "Diamond",
            Estimator::Branching,
            [Pass, Pass, Inconclusive, Fail],
        ),
        (
            "Diamond",
            Estimator::ExitCollection,
            [Pass, Pass, Inconclusive, Inconclusive],
        ),
        (
            "Zircon",
            Estimator::Branching,
            [Inconclusive, Inconclusive, Inconclusive, Fail],
        ),
        (
            "Zircon",
            Estimator::ExitCollection,
            [Pass, Pass, Inconclusive, Inconclusive],
        ),
    ]
};

/// The four gates of `accuracy` with the recorded verdicts, so their ids come from production.
fn recorded_gates(verdicts: [Verdict; 4]) -> [Gate; 4] {
    let (bright, stone) = bright_stone();
    let mut results =
        gates::accuracy(&bright, &vec![bright.clone(); BATCHES], &stone).expect("complete frames");
    for (gate, verdict) in results.iter_mut().zip(verdicts) {
        gate.verdict = verdict;
    }
    results
}

/// Reports the recorded run again. `missing` names one gate probe that was not measured.
fn replay(rec: &mut Recorder, missing: Option<&str>) {
    let (bright, _) = bright_stone();
    record_diagnostic(
        rec,
        "exit_collection.preregistered_plan",
        PIXELS,
        "plan".to_owned(),
    );
    for (name, estimator, verdicts) in RECORDED {
        let label = format!("{name}.{estimator:?}");
        record_dispatch(
            rec,
            &format!("{label}.dispatch"),
            DispatchEvidence {
                first: FrameDispatch {
                    path: FramePath::Megakernel,
                    estimator,
                    pipeline_class: 0,
                    tuples: 1,
                },
                chunks: 1,
                tuples: 1,
                samples_per_pixel: 1,
            },
        );
        for gate in recorded_gates(verdicts) {
            let id = format!("{label}.{}", gate.id);
            if missing == Some(id.as_str()) {
                record_required_skip(rec, &id, "no GPU evidence");
            } else {
                record_gates(
                    rec,
                    &label,
                    0,
                    (bright.as_slice(), bright.as_slice()),
                    &[gate],
                );
            }
        }
        if estimator == Estimator::ExitCollection {
            record_check_observed(
                rec,
                &format!("{name}.estimator_sensitivity"),
                1,
                Some(true),
                "recorded",
            );
            record_diagnostic(
                rec,
                &format!("{name}.paired_and_crossed_xyz"),
                1,
                "recorded".to_owned(),
            );
        }
    }
}

/// Without a physical adapter nothing is measured and the group fails with a skipped probe.
/// Fails when a missing device measures, passes or leaves no record.
#[test]
fn a_missing_device_is_skipped_and_never_passes() {
    for physical in [false, true] {
        let mut recorder = Recorder::new();
        let mut measured = false;
        let passed = run_groups(
            &mut recorder,
            vec![group("exit_collection", |rec| {
                Ok(measure_on_physical_gpu(rec, physical, |rec| {
                    measured = true;
                    record_check_observed(rec, "measured", 1, Some(true), "measured")
                }))
            })],
        );
        assert_eq!((passed, measured), (physical, physical));
        let report = document(&recorder, passed);
        let probe = &report["groups"][0]["children"][0];
        let expected = if physical {
            ("measured", "passed")
        } else {
            ("real_gpu", "skipped")
        };
        assert_eq!(
            (probe["id"].as_str(), probe["status"].as_str()),
            (Some(expected.0), Some(expected.1))
        );
    }
}

/// Reads kept frames again and prints each gate beside the verdict of the recorded run. A new
/// acquisition is not the recorded one, so differences are shown with the device and build
/// rather than asserted.
#[test]
#[ignore = "manual: reads the sample folder named by PLEOCHROMA_EXIT_SAMPLES"]
fn kept_samples_are_evaluated_beside_the_recorded_verdicts() {
    let dir = std::env::var_os(samples::VARIABLE)
        .expect("PLEOCHROMA_EXIT_SAMPLES names the sample folder");
    let evaluated = samples::evaluate(Path::new(&dir)).expect("complete samples");
    for (sample, (stone, estimator, recorded)) in evaluated.iter().zip(RECORDED) {
        assert_eq!((sample.stone, sample.estimator), (stone, estimator));
        let header = &sample.header;
        println!(
            "{stone}.{estimator:?}: build {}, {}, {} {}",
            header.build_id, header.adapter, header.driver, header.driver_info
        );
        for (gate, then) in sample.gates.iter().zip(recorded) {
            println!(
                "  {}: {:?}, recorded {then:?}; {}",
                gate.id, gate.verdict, gate.observations
            );
        }
    }
}

/// The ids of `children` with `status`, in report order.
fn with_status<'a>(children: &'a [Value], status: &str) -> Vec<&'a str> {
    children
        .iter()
        .filter(|child| child["status"] == status)
        .filter_map(|child| child["id"].as_str())
        .collect()
}

/// Reporting the recorded run keeps all 25 probes by stone and estimator,
/// with 15 passed, the two every-pixel failures failed, the eight uncertain probes
/// inconclusive and the group failed; a probe without GPU evidence is skipped, never passed.
/// Fails when a probe is dropped, an inconclusive or skipped probe counts as passed, or a
/// failed probe no longer decides the group.
#[test]
fn the_recorded_run_keeps_every_probe_and_stays_failed() {
    for missing in [None, Some("Diamond.Branching.aggregate_xyz")] {
        let mut recorder = Recorder::new();
        let passed = run_groups(
            &mut recorder,
            vec![group("exit_collection", |rec| {
                replay(rec, missing);
                Ok(true)
            })],
        );
        assert!(!passed);
        let report = document(&recorder, true);
        assert_eq!(report["passed"], false);
        assert_eq!(report["qualified"], false);
        let exit = &report["groups"][0];
        assert_eq!(exit["probe_count"], 25);
        assert_eq!(
            exit["passed_probes"],
            if missing.is_none() { 15 } else { 14 }
        );
        let children = exit["children"].as_array().expect("probes");
        assert_eq!(
            with_status(children, "failed"),
            [
                "Diamond.Branching.max_pixel_xyz",
                "Zircon.Branching.max_pixel_xyz"
            ]
        );
        assert_eq!(
            with_status(children, "inconclusive"),
            [
                "Diamond.Branching.tail",
                "Diamond.ExitCollection.tail",
                "Diamond.ExitCollection.max_pixel_xyz",
                "Zircon.Branching.aggregate_xyz",
                "Zircon.Branching.spatial_xyz",
                "Zircon.Branching.tail",
                "Zircon.ExitCollection.tail",
                "Zircon.ExitCollection.max_pixel_xyz",
            ]
        );
        assert_eq!(
            with_status(children, "skipped"),
            missing.into_iter().collect::<Vec<_>>()
        );
    }
}
