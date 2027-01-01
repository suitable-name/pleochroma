//! Verify the report with a JSON parser independent of the harness writer.

use serde_json::Value;

use super::*;

const X_ID: &str = "Diamond, GENERIC vs specialised X";
const FURNACE_ID: &str = "NEE scattering, same estimator at cap 12";
const REQUIRED_ID: &str = "real hardware probe";

#[test]
fn report_tree_serializes_each_verdict_and_blocks_incomplete_groups() {
    for case in 0..6 {
        let mut recorder = Recorder::new();
        let passed = run_groups(
            &mut recorder,
            vec![group("scripted_accuracy", |rec| {
                record_check_observed(rec, X_ID, 16, Some(case != 1), "X only");
                record_check_observed(
                    rec,
                    FURNACE_ID,
                    640,
                    Some(case != 2),
                    "same estimator furnace",
                );
                match case {
                    3 => record_required_skip(rec, REQUIRED_ID, "adapter unavailable"),
                    4 => {
                        record_check_observed(
                            rec,
                            REQUIRED_ID,
                            1,
                            None,
                            "confidence interval exceeds the budget",
                        );
                    }
                    5 => {
                        record_check(rec, REQUIRED_ID, 0, true);
                    }
                    _ => {
                        record_check_observed(rec, REQUIRED_ID, 1, Some(true), "physical GPU");
                    }
                }
                Ok(true)
            })],
        );
        assert_eq!(passed, case == 0);
        let document: Value = serde_json::from_str(&recorder.to_json(
            &RunHeader {
                suite: "full",
                date: "2026-12-15",
                build_id: "fixture",
                adapter: "fixture",
                driver: "fixture",
                driver_info: "fixture",
                features: &[],
            },
            true,
        ))
        .unwrap();
        assert_eq!(document["passed"], case == 0);
        let groups = document["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["passed"], case == 0);
        assert_eq!(groups[0]["probe_count"], 3);
        assert_eq!(groups[0]["passed_probes"], if case == 0 { 3 } else { 2 });
        let children = groups[0]["children"].as_array().unwrap();
        assert_eq!(children.len(), 3);
        assert_eq!(
            children
                .iter()
                .map(|child| child["id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [X_ID, FURNACE_ID, REQUIRED_ID]
        );
        assert!(children.iter().all(|child| child["mandatory"] == true));
        let statuses = match case {
            1 => ["failed", "passed", "passed"],
            2 => ["passed", "failed", "passed"],
            3 => ["passed", "passed", "skipped"],
            4 => ["passed", "passed", "inconclusive"],
            5 => ["passed", "passed", "failed"],
            _ => ["passed"; 3],
        };
        for (child, status) in children.iter().zip(statuses) {
            assert_eq!(child["status"], status);
        }
        if case == 3 {
            assert_eq!(children[2]["reason"], "adapter unavailable");
            assert_eq!(document["qualified"], false);
        }
        if case == 5 {
            assert_eq!(children[2]["comparisons"], 0);
            assert_eq!(children[2]["reason"], "no comparisons");
        }
    }
}

fn furnace_fixture() -> FurnaceResult {
    FurnaceResult {
        analytic_target: glam::Vec3::ONE,
        cpu_mean: glam::Vec3::ONE,
        gpu_mean: glam::Vec3::ONE,
        cpu_relative_error: 0.0,
        gpu_relative_error: 0.0,
        cpu_standard_error: glam::Vec3::ZERO,
        gpu_standard_error: glam::Vec3::ZERO,
        cpu_gpu_z: [0.0; 3],
        total_cpu_samples: 320,
        total_gpu_samples: 320,
        gpu_components: None,
    }
}

fn image_fixture() -> ImageComparisonResult {
    ImageComparisonResult {
        width: 4,
        height: 4,
        cpu_samples_per_pixel: 8,
        gpu_samples_per_pixel: 8,
        mean_z: 0.0,
        stochastic_pixels: 16,
        other_channels: Vec::new(),
        over_3_sigma_count: 0,
        total_pixels: 16,
        over_3_sigma_expected: 0.0027,
        cluster_sizes: Vec::new(),
        max_abs_z: 0.0,
        max_abs_z_pixel: (0, 0),
        non_finite_samples: 0,
        failing_channels: Vec::new(),
    }
}

const IMAGE_ID: &str = "scripted image comparison";
const ULP_ID: &str = "scripted ULP comparison";

fn ulp_fixture(max_genuine_ulp: u32, max_raw_ulp: u32, passed: bool) -> UlpComparison<'static> {
    UlpComparison {
        tier: UlpTier::Tier2,
        label: ULP_ID,
        comparisons: 10,
        max_genuine_ulp,
        max_raw_ulp,
        exempted: usize::from(max_raw_ulp > max_genuine_ulp),
        budget: Some(64),
        passed,
    }
}

/// `record_furnace`, `record_image` and `record_ulp` each push their
/// mandatory probe, so a failing furnace, image or ULP comparison fails its group; an impossible
/// ULP tuple fails its probe with the invariant as the reason.
#[test]
fn record_furnace_image_and_ulp_each_push_a_mandatory_probe_that_decides_the_group() {
    for case in 0..6 {
        let mut recorder = Recorder::new();
        let passed = run_groups(
            &mut recorder,
            vec![group("scripted_records", |rec| {
                record_furnace(rec, FURNACE_ID, &furnace_fixture(), case != 1);
                record_image(rec, IMAGE_ID, &image_fixture(), case != 2);
                match case {
                    // Raw above genuine with the exemption count left at 0: impossible.
                    3 => record_ulp(
                        rec,
                        &UlpComparison {
                            exempted: 0,
                            ..ulp_fixture(5, 29, true)
                        },
                    ),
                    4 => record_ulp(rec, &ulp_fixture(29, 29, false)),
                    // Raw above genuine with one exempted comparison: a real accumulator tuple.
                    5 => record_ulp(rec, &ulp_fixture(5, 5000, true)),
                    _ => record_ulp(rec, &ulp_fixture(29, 29, true)),
                }
                Ok(true)
            })],
        );
        assert_eq!(passed, case == 0 || case == 5, "case {case}");
        let document: Value = serde_json::from_str(&recorder.to_json(
            &RunHeader {
                suite: "full",
                date: "2026-12-15",
                build_id: "fixture",
                adapter: "fixture",
                driver: "fixture",
                driver_info: "fixture",
                features: &[],
            },
            true,
        ))
        .unwrap();
        let children = document["groups"][0]["children"].as_array().unwrap();
        assert_eq!(
            children
                .iter()
                .map(|child| child["id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [FURNACE_ID, IMAGE_ID, ULP_ID]
        );
        assert!(children.iter().all(|child| child["mandatory"] == true));
        let failed = match case {
            1 => Some(0),
            2 => Some(1),
            3 | 4 => Some(2),
            _ => None,
        };
        for (index, child) in children.iter().enumerate() {
            let status = if failed == Some(index) {
                "failed"
            } else {
                "passed"
            };
            assert_eq!(child["status"], status, "case {case} child {index}");
        }
        assert_eq!(document["groups"][0]["passed"], case == 0 || case == 5);
        if case == 5 {
            // The exempted count the check derived reaches the JSON as non-zero.
            assert_eq!(document["ulp_checks"][0]["exempted"], 1);
            assert_eq!(document["ulp_checks"][0]["max_raw_ulp"], 5000);
        }
        if case == 3 {
            let reason = children[2]["reason"].as_str().unwrap();
            assert!(reason.starts_with("impossible ULP tuple"), "{reason}");
        }
    }
}

const X_MISS_ID: &str = "measured image comparison";

/// CPU and GPU samples of an 8 x 8 frame with 50 samples per pixel, equal except that the GPU's
/// X component is `x_shift` higher. Y and Z are the CPU's own values.
fn measured_image_samples(x_shift: f32) -> (Vec<glam::Vec3>, Vec<f32>) {
    let mut cpu = Vec::new();
    let mut gpu = Vec::new();
    for pixel in 0..64_usize {
        for sample in 0..50_usize {
            let value = 0.1_f32.mul_add(((sample * 7 + pixel * 3) % 5) as f32, 1.0);
            cpu.push(glam::Vec3::splat(value));
            gpu.extend_from_slice(&[value + x_shift, value, value]);
        }
    }
    (cpu, gpu)
}

/// An X-only miss measured by the production image comparison fails the image,
/// its group and the run. Fails when the image verdict drops X: the shifted run then reads
/// `passed` at every level. The shift of 0.05 against a per-sample spread of 0.14 over 50 samples
/// is about 1.8 standard errors on each of the 64 pixels, far over the mean z bound 5 / 8.
#[test]
fn an_x_only_image_miss_fails_the_image_its_group_and_the_run() {
    for (x_shift, expected) in [(0.0_f32, true), (0.05, false)] {
        let (cpu, gpu) = measured_image_samples(x_shift);
        let result = pleochroma::renderer::gpu::estimator_check::compute_image_comparison_result(
            8, 8, 50, 50, &cpu, &gpu,
        );
        let mut recorder = Recorder::new();
        let passed = run_groups(
            &mut recorder,
            vec![group("measured_image", |rec| {
                crate::common::report_image_comparison_material(rec, X_MISS_ID, &result);
                Ok(true)
            })],
        );
        assert_eq!(passed, expected, "shift {x_shift}");
        let document: Value = serde_json::from_str(&recorder.to_json(
            &RunHeader {
                suite: "full",
                date: "2026-12-21",
                build_id: "fixture",
                adapter: "fixture",
                driver: "fixture",
                driver_info: "fixture",
                features: &[],
            },
            true,
        ))
        .unwrap();
        let image = &document["image_comparisons"][0];
        let failing = if expected {
            serde_json::json!([])
        } else {
            serde_json::json!(["X"])
        };
        assert_eq!(image["failing_channels"], failing);
        assert_eq!(image["passed"], expected);
        let child = &document["groups"][0]["children"][0];
        assert_eq!(child["id"], X_MISS_ID);
        assert_eq!(child["status"], if expected { "passed" } else { "failed" });
        assert_eq!(document["groups"][0]["passed"], expected);
        assert_eq!(document["passed"], expected);
    }
}

/// A mandatory probe recorded by a joined worker thread decides its group,
/// although the group closure itself returns success. Fails when the worker records into a
/// recorder of its own: the child `worker probe` is then missing and the failing run passes. The
/// probe recorded on the calling thread keeps the group from failing for having no probe at all.
#[test]
fn a_probe_recorded_by_a_joined_worker_decides_its_group() {
    for worker_passes in [true, false] {
        let mut recorder = Recorder::new();
        let passed = run_groups(
            &mut recorder,
            vec![group("worker_group", |rec| {
                record_check(rec, "calling thread probe", 1, true);
                std::thread::scope(|scope| {
                    scope
                        .spawn(|| record_check(rec, "worker probe", 1, worker_passes))
                        .join()
                })
                .expect("the worker does not panic");
                Ok(true)
            })],
        );
        assert_eq!(passed, worker_passes);
        let document: Value = serde_json::from_str(&recorder.to_json(
            &RunHeader {
                suite: "full",
                date: "2026-12-21",
                build_id: "fixture",
                adapter: "fixture",
                driver: "fixture",
                driver_info: "fixture",
                features: &[],
            },
            true,
        ))
        .unwrap();
        let group = &document["groups"][0];
        assert_eq!(group["passed"], worker_passes);
        assert_eq!(group["panic"], Value::Null);
        assert_eq!(group["probe_count"], 2);
        assert_eq!(group["children"][1]["id"], "worker probe");
        assert_eq!(
            group["children"][1]["status"],
            if worker_passes { "passed" } else { "failed" }
        );
    }
}

#[test]
fn otherwise_passing_full_run_cannot_qualify_with_diagnostic_or_unverified_dependency() {
    // All recorded artifacts are held fixed. Only the diagnostic or verified bit changes.
    assert!(report_qualified("full", true, true, (false, true)));
    assert!(!report_qualified("full", true, true, (true, true)));
    assert!(!report_qualified("full", true, true, (false, false)));
    assert!(!report_qualified(
        "transport_regressions",
        true,
        true,
        (false, true)
    ));
}
