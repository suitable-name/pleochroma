//! Independent CPU references and observed production GPU coverage for both exit estimators.

use glam::{DVec3, Vec3};
use pleochroma::{
    optics::raytracer::Estimator,
    renderer::gpu::{
        GpuContext, GpuFrameRenderer, GpuFrameScene,
        frame::{
            FrameExecution, FramePath, GpuPipelineKind, SortedSwitch, classify_material,
            material_class,
        },
    },
};

use crate::summary::DispatchEvidence;
#[cfg(test)]
use crate::summary::{
    Recorder, record_check_observed, record_diagnostic, record_dispatch,
    record_frame_renderer_adapter, record_required_skip,
};

#[cfg(test)]
mod draws_tests;
#[cfg(test)]
mod evidence_tests;
mod gates;
mod qualification;
mod samples;
mod trace;
mod validation;

pub use qualification::run_exit_collection_qualification;
use gates::{BATCHES, BATCHES_U32, PIXELS, SIZE, SPP_PER_BATCH};
#[cfg(test)]
use gates::{PIXELS_U32, Site, Verdict};
use trace::{View, catalogue_material, exit_scene};
#[cfg(test)]
use trace::cpu_frame;

struct GpuMean {
    mean: Vec<DVec3>,
    paired: Vec<DVec3>,
    evidence: DispatchEvidence,
    batches: Vec<FrameExecution>,
}

fn gpu_batch(
    renderer: &mut GpuFrameRenderer,
    scene: &GpuFrameScene<'_>,
    estimator: Estimator,
    class: u32,
    start: u32,
    label: &str,
) -> Result<(Vec<DVec3>, FrameExecution), String> {
    let mut execution = FrameExecution::default();
    let mut accum = vec![Vec3::ZERO; PIXELS];
    renderer
        .accumulate_observed(scene, &[], start, SPP_PER_BATCH, &mut accum, &mut execution)
        .map_err(|error| format!("{label}: {error}"))?;
    gates::validate_execution(
        execution.chunks(),
        &FramePath::Megakernel,
        class,
        estimator,
        PIXELS * SPP_PER_BATCH as usize,
    )
    .map_err(|error| format!("{label}: {error}"))?;
    let frame: Vec<_> = accum
        .into_iter()
        .map(|value| value.as_dvec3() / f64::from(SPP_PER_BATCH))
        .collect();
    gates::validate_frame(&frame, label)?;
    Ok((frame, execution))
}

fn gpu_frame(
    renderer: &mut GpuFrameRenderer,
    scene: &GpuFrameScene<'_>,
    estimator: Estimator,
    class: u32,
) -> Result<GpuMean, String> {
    renderer.set_estimator(Some(estimator));
    let mut mean = vec![DVec3::ZERO; PIXELS];
    let mut paired = Vec::new();
    let mut chunks = 0;
    let mut tuples = 0;
    let mut first = None;
    let mut batches = Vec::with_capacity(BATCHES);
    for batch in 0..BATCHES_U32 {
        let start = batch * SPP_PER_BATCH;
        let label = format!("GPU {estimator:?}, batch {batch}");
        let (frame, execution) = gpu_batch(renderer, scene, estimator, class, start, &label)?;
        for chunk in execution.chunks() {
            chunks += 1;
            tuples += chunk.tuples;
            first.get_or_insert_with(|| chunk.clone());
        }
        batches.push(execution);
        for (sum, &value) in mean.iter_mut().zip(&frame) {
            *sum += value / BATCHES as f64;
        }
        if batch == 0 {
            paired = frame;
        }
    }
    let first = first.ok_or_else(|| "no GPU dispatch observed".to_owned())?;
    let evidence = DispatchEvidence {
        first,
        chunks,
        tuples,
        samples_per_pixel: BATCHES_U32 * SPP_PER_BATCH,
    };
    Ok(GpuMean {
        mean,
        paired,
        evidence,
        batches,
    })
}

fn dispatch_evidence(executions: &[FrameExecution]) -> Option<DispatchEvidence> {
    let first = executions.first()?.chunks().first()?.clone();
    let mut evidence = DispatchEvidence { first, chunks: 0, tuples: 0, samples_per_pixel: 0 };
    for execution in executions {
        append_dispatch(&mut evidence, execution);
    }
    Some(evidence)
}

fn append_dispatch(evidence: &mut DispatchEvidence, execution: &FrameExecution) {
    let chunks = execution.chunks();
    evidence.chunks += chunks.len();
    evidence.tuples += chunks.iter().map(|chunk| chunk.tuples).sum::<usize>();
    evidence.samples_per_pixel += SPP_PER_BATCH;
}

fn megakernel_renderer(ctx: &GpuContext) -> Result<GpuFrameRenderer, String> {
    let mut renderer = GpuFrameRenderer::with_context(ctx.clone()).map_err(|why| why.to_string())?;
    renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
    renderer.set_stage_ends(Some(Vec::new()));
    renderer.set_sorted(SortedSwitch::Off);
    Ok(renderer)
}

const fn reference_seed_root(estimator: Estimator) -> u32 {
    match estimator {
        Estimator::Branching => 0x6C38_85A7,
        Estimator::ExitCollection => 0x9E37_79B9,
    }
}

#[cfg(test)]
struct EstimatorComparison {
    paired_gpu: Vec<DVec3>,
    paired_cpu: Vec<DVec3>,
    passed: bool,
}

#[cfg(test)]
fn report_estimator(
    rec: &mut Recorder,
    bench: &mut Bench,
    scene: &GpuFrameScene<'_>,
    name: &str,
    stone: &[bool],
    estimator: Estimator,
    class: u32,
) -> Result<EstimatorComparison, String> {
    let label = format!("{name}.{estimator:?}");
    let gpu = gpu_frame(&mut bench.renderer, scene, estimator, class)?;
    let GpuMean {
        mean,
        paired,
        evidence,
        ..
    } = gpu;
    record_dispatch(rec, &format!("{label}.dispatch"), evidence);

    let root = reference_seed_root(estimator);
    // Each batch/pixel gets a different randomization of the low-discrepancy sampler.
    // The GPU stream is a fixed quadrature; disjoint offsets alone do not randomize it.
    let reference = (0..BATCHES_U32)
        .map(|batch| cpu_frame(scene, estimator, Some(root ^ (batch * PIXELS_U32))))
        .collect::<Result<Vec<_>, _>>()?;
    let paired_cpu = cpu_frame(scene, estimator, None)?;
    // Kept before the gates run, so a refused frame set is still there to examine.
    let kept = bench.capture.write(
        name,
        estimator,
        root,
        &samples::Frames {
            gpu_mean: &mean,
            gpu_paired: &paired,
            cpu_paired: &paired_cpu,
            reference: &reference,
            stone,
        },
    );
    if let Err(error) = &kept {
        record_check_observed(rec, &format!("{label}.samples"), 1, Some(false), error);
    }
    let passed = record_gates(
        rec,
        &label,
        root,
        (paired.as_slice(), paired_cpu.as_slice()),
        &gates::accuracy(&mean, &reference, stone)?,
    ) && kept.is_ok();
    Ok(EstimatorComparison {
        paired_gpu: paired,
        paired_cpu,
        passed,
    })
}

/// The production renderer under test and where its raw frames go.
#[cfg(test)]
struct Bench {
    renderer: GpuFrameRenderer,
    capture: samples::Capture,
}

/// Records one probe per gate and returns whether all of them passed.
///
/// `paired` is `(GPU, CPU)` of the same production draws. A per-pixel gate adds both values at
/// its worst pixel: values that agree there while the gate fails against the randomized CPU
/// reference point at the sampling, values that differ point at the two estimators.
#[cfg(test)]
fn record_gates(
    rec: &mut Recorder,
    label: &str,
    root: u32,
    paired: (&[DVec3], &[DVec3]),
    gates: &[gates::Gate],
) -> bool {
    let mut passed = true;
    for gate in gates {
        let verdict = match gate.verdict {
            Verdict::Pass => Some(true),
            Verdict::Fail => Some(false),
            Verdict::Inconclusive => None,
        };
        let same_draws = match gate.witness.site {
            Site::Pixel(pixel) => {
                let component = gate.witness.component;
                format!(
                    "; same draws at that pixel: GPU {:.6e}, CPU {:.6e}",
                    paired.0[pixel][component], paired.1[pixel][component]
                )
            }
            Site::Stone | Site::Quadrant(_) => String::new(),
        };
        passed &= record_check_observed(
            rec,
            &format!("{label}.{}", gate.id),
            gate.comparisons,
            verdict,
            &format!(
                "{}; CPU root {root:#010x}, {BATCHES} batches, {SPP_PER_BATCH} spp each{same_draws}",
                gate.observations
            ),
        );
    }
    passed
}

fn median_relative_xyz(a: &[DVec3], b: &[DVec3], stone: &[bool]) -> [f64; 3] {
    std::array::from_fn(|component| {
        let mut differences: Vec<_> = a
            .iter()
            .zip(b)
            .zip(stone)
            .filter(|(_, on)| **on)
            .map(|((a, b), _)| {
                let (a, b) = (a[component], b[component]);
                (a - b).abs() / a.abs().max(b.abs()).max(1e-6)
            })
            .collect();
        differences.sort_by(f64::total_cmp);
        differences[differences.len() / 2]
    })
}

#[cfg(test)]
fn check_material(
    rec: &mut Recorder,
    bench: &mut Bench,
    name: &str,
    view: &View,
    expected_kind: u32,
) -> Result<bool, String> {
    let stone = view.stone.as_slice();
    let material = catalogue_material(name)?;
    let class = classify_material(&material);
    if class & material_class::KIND_MASK != expected_kind {
        return Err(format!(
            "{name}: classified as {class:#x}, expected kind {expected_kind:#x}"
        ));
    }
    let scene = exit_scene(view, &material);
    let mut observation = |estimator| match report_estimator(
        &mut *rec, bench, &scene, name, stone, estimator, class,
    ) {
        Ok(comparison) => Some(comparison),
        Err(error) => {
            let label = format!("{name}.{estimator:?}");
            record_check_observed(
                &mut *rec,
                &format!("{label}.observations"),
                0,
                Some(false),
                &error,
            );
            for check in ["aggregate_xyz", "spatial_xyz", "tail", "max_pixel_xyz"] {
                record_required_skip(
                    &mut *rec,
                    &format!("{label}.{check}"),
                    "required frame or reference unavailable",
                );
            }
            None
        }
    };
    let branching = observation(Estimator::Branching);
    let collection = observation(Estimator::ExitCollection);
    let (Some(branch), Some(collect)) = (branching, collection) else {
        record_required_skip(
            rec,
            &format!("{name}.estimator_sensitivity"),
            "both estimators are required",
        );
        return Ok(false);
    };
    let gpu_sensitive = gates::sensitive(&branch.paired_gpu, &collect.paired_gpu, stone);
    let cpu_sensitive = gates::sensitive(&branch.paired_cpu, &collect.paired_cpu, stone);
    let sensitive = record_check_observed(
        rec,
        &format!("{name}.estimator_sensitivity"),
        stone.iter().filter(|&&on| on).count(),
        Some(gpu_sensitive && cpu_sensitive),
        &format!(
            "same production draws: GPU sensitive={gpu_sensitive}, CPU sensitive={cpu_sensitive}"
        ),
    );
    let twin_branch = median_relative_xyz(&branch.paired_gpu, &branch.paired_cpu, stone);
    let twin_collect = median_relative_xyz(&collect.paired_gpu, &collect.paired_cpu, stone);
    let crossed = median_relative_xyz(&collect.paired_gpu, &branch.paired_cpu, stone);
    record_diagnostic(
        rec,
        &format!("{name}.paired_and_crossed_xyz"),
        stone.iter().filter(|&&on| on).count() * 3,
        format!(
            "same-draw median relative XYZ differences: branching {twin_branch:.4?}, collection {twin_collect:.4?}, crossed {crossed:.4?}"
        ),
    );
    Ok(branch.passed && collect.passed && sensitive)
}

/// Tests the production megakernel on the same adapter as the other harness probes.
#[cfg(test)]
pub fn run_exit_collection_checks(rec: &mut Recorder, ctx: &GpuContext) -> bool {
    let mut renderer = match GpuFrameRenderer::with_context(ctx.clone()) {
        Ok(renderer) => renderer,
        Err(error) => {
            return record_check_observed(
                rec,
                "exit_collection.device",
                0,
                Some(false),
                &error.to_string(),
            );
        }
    };
    renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
    renderer.set_stage_ends(Some(Vec::new()));
    renderer.set_sorted(SortedSwitch::Off);
    record_frame_renderer_adapter(rec, renderer.adapter_label(), renderer.stage_ends());
    let view = View::fixed();
    let mut bench = Bench {
        renderer,
        capture: samples::Capture::from_env(&ctx.adapter.get_info()),
    };
    let mut all_passed = true;
    record_diagnostic(
        rec,
        "exit_collection.preregistered_plan",
        PIXELS,
        format!(
            "{SIZE}x{SIZE}, {} stone pixels, absolute mean XYZ floor 1e-4, relative budgets 2% aggregate, 5% quadrant, 10% at the 95th percentile, 25% every pixel; Bonferroni-adjusted Student t multiplier 8 on {BATCHES} CPU batches",
            view.stone.iter().filter(|&&on| on).count()
        ),
    );
    for (name, kind) in [
        ("Diamond", material_class::ISOTROPIC),
        ("Zircon", material_class::UNIAXIAL),
    ] {
        let passed = match check_material(&mut *rec, &mut bench, name, &view, kind) {
            Ok(passed) => passed,
            Err(error) => record_check_observed(
                &mut *rec,
                &format!("{name}.execution"),
                0,
                Some(false),
                &error,
            ),
        };
        all_passed &= passed;
    }
    all_passed
}

/// Measures on a physical adapter; any other one records a required skip and fails.
#[cfg(test)]
fn measure_on_physical_gpu(
    rec: &mut Recorder,
    physical: bool,
    measure: impl FnOnce(&mut Recorder) -> bool,
) -> bool {
    if physical {
        return measure(rec);
    }
    record_required_skip(
        rec,
        "real_gpu",
        "adapter did not identify itself as a physical GPU",
    );
    false
}

#[cfg(test)]
#[test]
#[ignore = "requires a physical GPU and the full preregistered exit-estimator sampling plan"]
fn exit_estimators_match_independent_xyz_cpu_references_on_observed_gpu() {
    let ctx = GpuContext::acquire().expect("an available GPU is required");
    let adapter = ctx.adapter.get_info();
    let adapter_label = format!(
        "{} ({:?}, {} {})",
        adapter.name, adapter.backend, adapter.driver, adapter.driver_info
    );
    let physical = matches!(
        adapter.device_type,
        wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
    );
    let mut recorder = Recorder::new();
    let passed = crate::summary::run_groups(
        &mut recorder,
        vec![crate::summary::group("exit_collection", |rec| {
            Ok(measure_on_physical_gpu(rec, physical, |rec| {
                run_exit_collection_checks(rec, &ctx)
            }))
        })],
    );
    crate::summary::emit_test_json(
        &recorder,
        &crate::summary::RunHeader {
            suite: "exit_collection",
            date: "test",
            build_id: pleochroma::BUILD_ID,
            adapter: &adapter_label,
            driver: &adapter.driver,
            driver_info: &adapter.driver_info,
            features: &[],
        },
        passed,
    );
    assert!(passed);
}
