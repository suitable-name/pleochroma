//! Qualification on fixed matched frames and fresh randomized paired CPU and GPU blocks.

use glam::DVec3;

use crate::summary::{
    DispatchEvidence, Recorder, record_check_observed, record_diagnostic, record_dispatch,
    record_frame_renderer_adapter, record_required_skip,
};

use super::{
    BATCHES_U32, Estimator, GpuContext, GpuFrameRenderer, GpuFrameScene, GpuMean, PIXELS,
    SIZE, SPP_PER_BATCH, View, catalogue_material, classify_material, dispatch_evidence, exit_scene,
    gates::{self, Gate, Verdict, PIXELS_U32},
    gpu_frame, material_class, median_relative_xyz, megakernel_renderer, reference_seed_root,
    samples::{self, Capture},
    trace::{fixed_cpu_frame, independent_cpu_frames},
    validation::{SCENES, STONE_PIXELS, replicates},
};

const GATES: [&str; 4] = ["aggregate_xyz", "spatial_xyz", "tail", "max_pixel_xyz"];
const FIXED_SPP: u32 = BATCHES_U32 * SPP_PER_BATCH;

fn record_phase(
    rec: &mut Recorder,
    label: &str,
    phase: &str,
    result: Result<[Gate; 4], String>,
) -> bool {
    match result {
        Ok(gates) => {
            let mut passed = true;
            for gate in gates {
                let status = match gate.verdict {
                    Verdict::Pass => Some(true),
                    Verdict::Fail => Some(false),
                    Verdict::Inconclusive => None,
                };
                passed &= record_check_observed(
                    rec, &format!("{label}.{phase}.{}", gate.id), gate.comparisons,
                    status, &gate.observations,
                );
            }
            passed
        }
        Err(error) => {
            for id in GATES {
                record_required_skip(rec, &format!("{label}.{phase}.{id}"), &error);
            }
            false
        }
    }
}

fn record_phase_dispatch(
    rec: &mut Recorder,
    id: &str,
    evidence: Option<DispatchEvidence>,
    spp: u32,
    estimator: Estimator,
) -> bool {
    let Some(evidence) = evidence else {
        record_required_skip(rec, id, "no complete GPU dispatch was observed");
        return false;
    };
    if spp == 0
        || evidence.samples_per_pixel != spp
        || evidence.tuples != PIXELS * spp as usize
        || evidence.chunks == 0
        || evidence.first.path != super::FramePath::Megakernel
        || evidence.first.estimator != estimator
    {
        return record_check_observed(
            rec, id, 0, Some(false), "incomplete or incorrect megakernel readback",
        );
    }
    record_dispatch(rec, id, evidence);
    true
}

struct FixedFrames {
    gpu: Vec<DVec3>,
    cpu: Vec<DVec3>,
    passed: bool,
}

fn keep_legacy(
    capture: &Capture,
    name: &str,
    scene: &GpuFrameScene<'_>,
    estimator: Estimator,
    gpu: &GpuMean,
    paired_cpu: &[DVec3],
    stone: &[bool],
) -> Result<(), String> {
    let root = reference_seed_root(estimator);
    let salts: Vec<_> = (0..BATCHES_U32).map(|batch| root ^ (batch * PIXELS_U32)).collect();
    let reference = independent_cpu_frames(scene, estimator, &salts)?;
    capture.write_immutable(name, estimator, root, &samples::Frames {
        gpu_mean: &gpu.mean, gpu_paired: &gpu.paired, cpu_paired: paired_cpu,
        reference: &reference, stone,
    })
}

fn check_fixed(
    rec: &mut Recorder,
    renderer: &mut GpuFrameRenderer,
    capture: Option<&Capture>,
    name: &str,
    kind: u32,
    estimator: Estimator,
    view: &View,
) -> Option<FixedFrames> {
    let label = format!("{name}.{estimator:?}");
    let setup = catalogue_material(name).and_then(|material| {
        let class = classify_material(&material);
        if class & material_class::KIND_MASK == kind {
            Ok((material, class))
        } else {
            Err(format!("expected material kind {kind:#04x}, got class {class:#04x}"))
        }
    });
    let acquired = setup.and_then(|(material, class)| {
        let scene = exit_scene(view, &material);
        let gpu = gpu_frame(renderer, &scene, estimator, class)?;
        Ok((material, gpu))
    });
    let (material, gpu) = match acquired {
        Ok(acquired) => acquired,
        Err(error) => {
            record_required_skip(rec, &format!("{label}.first_batch.dispatch"), &error);
            record_required_skip(rec, &format!("{label}.dispatch"), &error);
            record_phase(rec, &label, "first_batch", Err(error.clone()));
            record_phase(rec, &label, "fixed", Err(error));
            return None;
        }
    };
    let mut passed = record_phase_dispatch(
        rec, &format!("{label}.first_batch.dispatch"),
        gpu.batches.get(..1).and_then(dispatch_evidence),
        SPP_PER_BATCH, estimator,
    );
    let scene = exit_scene(view, &material);
    let cpu = fixed_cpu_frame(&scene, estimator);
    let (full_cpu, paired_cpu) = match cpu {
        Ok(frames) => frames,
        Err(error) => {
            record_phase_dispatch(rec, &format!("{label}.dispatch"), Some(gpu.evidence), FIXED_SPP, estimator);
            record_phase(rec, &label, "first_batch", Err(error.clone()));
            record_phase(rec, &label, "fixed", Err(error));
            return None;
        }
    };
    let stone = &view.stone;
    passed &= record_phase(rec, &label, "first_batch", gates::matched_accuracy(&gpu.paired, &paired_cpu, stone));
    passed &= record_phase(rec, &label, "fixed", gates::matched_accuracy(&gpu.mean, &full_cpu, stone));
    if let Some(capture) = capture {
        let id = format!("{label}.legacy_capture");
        match keep_legacy(capture, name, &scene, estimator, &gpu, &paired_cpu, stone) {
            Ok(()) => record_diagnostic(rec, &id, 1, "kept the legacy-format comparison inputs".to_owned()),
            Err(error) => passed &= record_check_observed(rec, &id, 1, Some(false), &error),
        }
    }
    passed &= record_phase_dispatch(rec, &format!("{label}.dispatch"), Some(gpu.evidence), FIXED_SPP, estimator);
    Some(FixedFrames { gpu: gpu.mean, cpu: full_cpu, passed })
}

fn check_sensitivity(
    rec: &mut Recorder, name: &str, stone: &[bool], pair: &[Option<FixedFrames>; 2],
) -> bool {
    let id = |backend| format!("{name}.estimator_sensitivity.{backend}");
    let [Some(branch), Some(collection)] = pair else {
        for backend in ["gpu", "cpu"] {
            record_required_skip(rec, &id(backend), "both fixed estimator frames are required");
        }
        return false;
    };
    let compared = stone.iter().filter(|&&on| on).count();
    let gpu = record_check_observed(
        rec, &id("gpu"), compared, Some(gates::sensitive(&branch.gpu, &collection.gpu, stone)),
        "full fixed GPU frames distinguish Branching and ExitCollection",
    );
    let cpu = record_check_observed(
        rec, &id("cpu"), compared, Some(gates::sensitive(&branch.cpu, &collection.cpu, stone)),
        "full fixed CPU frames distinguish Branching and ExitCollection",
    );
    let branch_error = median_relative_xyz(&branch.gpu, &branch.cpu, stone);
    let collection_error = median_relative_xyz(&collection.gpu, &collection.cpu, stone);
    let crossed = median_relative_xyz(&collection.gpu, &branch.cpu, stone);
    record_diagnostic(rec, &format!("{name}.paired_and_crossed_xyz"), compared * 3, format!(
        "full fixed median relative XYZ differences: branching {branch_error:.6?}, collection {collection_error:.6?}, crossed {crossed:.6?}",
    ));
    gpu && cpu
}

fn verify_fixed(
    rec: &mut Recorder, renderer: &mut GpuFrameRenderer, view: &View, capture: Option<&Capture>,
) -> bool {
    let mut passed = true;
    for (name, kind, _) in SCENES {
        let pair = [Estimator::Branching, Estimator::ExitCollection].map(|estimator| {
            check_fixed(rec, renderer, capture, name, kind, estimator, view)
        });
        let sensitive = check_sensitivity(rec, name, &view.stone, &pair);
        passed &= sensitive && pair.iter().all(|probe| probe.as_ref().is_some_and(|probe| probe.passed));
    }
    passed
}

fn verify_paired(
    rec: &mut Recorder, result: Result<replicates::PairedRun, String>,
) -> bool {
    let run = match result {
        Ok(run) => run,
        Err(error) => {
            for (name, estimator) in samples::PROBES {
                let label = format!("{name}.{estimator:?}");
                record_required_skip(rec, &format!("{label}.paired_dispatch"), &error);
                record_phase(rec, &label, "paired", Err(error.clone()));
            }
            return false;
        }
    };
    record_diagnostic(
        rec, "exit_collection.paired.history", run.outcomes.len(), run.history.to_string(),
    );
    let mut passed = run.reason == "all_pass";
    for ((name, estimator), outcome) in samples::PROBES.into_iter().zip(run.outcomes) {
        let label = format!("{name}.{estimator:?}");
        let spp = if replicates::is_look(outcome.batches) {
            u32::try_from(outcome.batches).expect("paired budget fits u32") * SPP_PER_BATCH
        } else {
            0
        };
        passed &= record_phase_dispatch(rec, &format!("{label}.paired_dispatch"), outcome.dispatch, spp, estimator);
        passed &= record_phase(rec, &label, "paired", outcome.gates);
    }
    passed
}

pub fn run_exit_collection_qualification(rec: &mut Recorder, ctx: &GpuContext) -> bool {
    let adapter = ctx.adapter.get_info();
    if !matches!(adapter.device_type, wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu) {
        record_required_skip(rec, "exit_collection.real_gpu", "the adapter is not a physical GPU");
        return false;
    }
    let mut renderer = match megakernel_renderer(ctx) {
        Ok(renderer) => renderer,
        Err(error) => {
            record_required_skip(rec, "exit_collection.device", &error);
            return false;
        }
    };
    record_frame_renderer_adapter(rec, renderer.adapter_label(), renderer.stage_ends());
    let view = View::fixed();
    if view.stone.len() != PIXELS || view.stone.iter().filter(|&&pixel| pixel).count() != STONE_PIXELS {
        record_required_skip(rec, "exit_collection.mask", "the canonical stone mask is unavailable");
        return false;
    }
    record_diagnostic(rec, "exit_collection.preregistered_plan", PIXELS, format!(
        "{SIZE}x{SIZE}, {STONE_PIXELS} stone pixels, first {SPP_PER_BATCH} and full {FIXED_SPP} matched spp plus fresh randomized paired blocks, absolute mean XYZ floor 1e-4; relative budgets 2% aggregate, 5% quadrant, 10% at the 95th percentile, 25% every pixel",
    ));
    let capture = Capture::live(&adapter);
    if let Err(error) = &capture {
        record_check_observed(rec, "exit_collection.legacy_capture", 1, Some(false), error);
    }
    let fixed = verify_fixed(rec, &mut renderer, &view, capture.as_ref().ok().and_then(Option::as_ref));
    let paired = verify_paired(rec, replicates::run(&mut renderer, &view, &adapter, replicates::capture_requested()));
    fixed && paired && capture.is_ok()
}

#[test]
#[ignore = "requires a physical GPU and the full fixed and randomized paired exit-estimator qualification"]
fn exit_estimators_qualify_on_observed_gpu() {
    use crate::summary::{RunHeader, emit_test_json, group, report_text, run_groups};
    use std::io::Write as _;

    let ctx = GpuContext::acquire().expect("a physical GPU is required");
    let adapter = ctx.adapter.get_info();
    let adapter_label = format!(
        "{} ({:?}, backend={:?}, vendor={:#06x}, device={:#06x}, driver={} {})",
        adapter.name, adapter.device_type, adapter.backend, adapter.vendor, adapter.device,
        adapter.driver, adapter.driver_info,
    );
    let features: Vec<String> = ctx.adapter.features().iter_names().map(|(name, _)| name.to_owned()).collect();
    let mut recorder = Recorder::new();
    let passed = run_groups(&mut recorder, vec![group("exit_collection", |rec| {
        Ok(run_exit_collection_qualification(rec, &ctx))
    })]);
    let header = RunHeader {
        suite: "exit_collection_qualification",
        date: "test",
        build_id: pleochroma::BUILD_ID,
        adapter: &adapter_label,
        driver: &adapter.driver,
        driver_info: &adapter.driver_info,
        features: &features,
    };
    emit_test_json(&recorder, &header, passed);
    if let Some(path) = std::env::var_os("PLEOCHROMA_EXIT_QUALIFICATION_REPORT") {
        let path = std::path::PathBuf::from(path);
        let document = report_text(&recorder, &header, passed);
        std::fs::File::create_new(&path).and_then(|mut file| {
            file.write_all(document.as_bytes())?;
            file.sync_all()
        }).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    }
    assert!(passed, "the exit-collection qualification did not pass");
}

#[cfg(test)]
fn synthetic_dispatch(estimator: Estimator, spp: u32) -> DispatchEvidence {
    use pleochroma::renderer::gpu::frame::FrameDispatch;

    DispatchEvidence {
        first: FrameDispatch {
            path: super::FramePath::Megakernel,
            estimator,
            pipeline_class: material_class::ISOTROPIC,
            tuples: PIXELS,
        },
        chunks: spp as usize,
        tuples: PIXELS * spp as usize,
        samples_per_pixel: spp,
    }
}

#[test]
fn required_exit_dispatches_refuse_missing_short_and_wrong_estimator_work() {
    let mut rec = Recorder::new();
    let estimator = Estimator::Branching;
    assert!(!record_phase_dispatch(&mut rec, "missing", None, FIXED_SPP, estimator));
    assert!(!record_phase_dispatch(
        &mut rec, "short", Some(synthetic_dispatch(estimator, SPP_PER_BATCH)), FIXED_SPP, estimator,
    ));
    assert!(!record_phase_dispatch(
        &mut rec, "estimator", Some(synthetic_dispatch(Estimator::ExitCollection, FIXED_SPP)),
        FIXED_SPP, estimator,
    ));
    assert!(record_phase_dispatch(
        &mut rec, "complete", Some(synthetic_dispatch(estimator, FIXED_SPP)), FIXED_SPP, estimator,
    ));
}

#[test]
fn paired_history_is_observational_but_a_missing_or_inconclusive_terminal_gate_blocks() {
    let view = View::fixed();
    let frame = vec![DVec3::ONE; PIXELS];
    let expected = ["passed", "inconclusive", "skipped"];
    for (index, wanted) in expected.into_iter().enumerate() {
        let mut outcomes = samples::PROBES.map(|(_, estimator)| replicates::PairedOutcome {
            batches: 64,
            gates: gates::matched_accuracy(&frame, &frame, &view.stone),
            dispatch: Some(synthetic_dispatch(estimator, 64 * SPP_PER_BATCH)),
        });
        if index == 1 {
            outcomes[0].gates.as_mut().expect("gates")[3].verdict = Verdict::Inconclusive;
        } else if index == 2 {
            outcomes[0].gates = Err("missing paired measurements".to_owned());
        }
        let mut rec = Recorder::new();
        let passed = crate::summary::run_groups(&mut rec, vec![crate::summary::group("exit_collection", |rec| {
            Ok(verify_paired(rec, Ok(replicates::PairedRun {
                reason: "all_pass", outcomes,
                history: serde_json::json!({ "looks": [{ "cumulative": 32, "status": "Inconclusive" }] }),
            })))
        })]);
        assert_eq!(passed, index == 0);
        let header = crate::summary::RunHeader {
            suite: "exit_collection_qualification", date: "test", build_id: pleochroma::BUILD_ID,
            adapter: "fixture", driver: "fixture", driver_info: "fixture", features: &[],
        };
        let report: serde_json::Value =
            serde_json::from_str(&crate::summary::report_text(&rec, &header, passed)).expect("summary JSON");
        let children = report["groups"][0]["children"].as_array().expect("exit probes");
        let history = children.iter().find(|row| row["id"] == "exit_collection.paired.history").expect("history");
        assert_eq!(history["mandatory"], false);
        assert!(history["reason"].as_str().expect("history reason").contains("Inconclusive"));
        let terminal = children.iter().find(|row| row["id"] == "Diamond.Branching.paired.max_pixel_xyz")
            .expect("terminal probe");
        assert_eq!(terminal["mandatory"], true);
        assert_eq!(terminal["status"], wanted);
    }
}
