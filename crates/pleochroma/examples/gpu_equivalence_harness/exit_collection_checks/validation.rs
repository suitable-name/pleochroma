//! A separate hardware acquisition for matched draws and independent convergence.

#[cfg(test)]
use glam::DVec3;
use serde_json::{Value, json};

use super::{FrameExecution, SPP_PER_BATCH, material_class, gates::{Gate, Verdict}};
#[cfg(test)]
use super::{
    BATCHES, BATCHES_U32, Estimator, GpuContext, GpuFrameRenderer, GpuFrameScene,
    GpuMean, GpuPipelineKind, PIXELS, PIXELS_U32, SIZE, SortedSwitch, View,
    catalogue_material, classify_material, exit_scene, gpu_batch, gpu_frame,
    median_relative_xyz, reference_seed_root, gates,
    trace::{fixed_cpu_frame, independent_cpu_frames},
};

mod evidence;
pub(super) mod replicates;
#[cfg(test)]
use evidence::{Capture, Probe};

const GPU_WINDOW_SAMPLES: u32 = 1 << 24;
pub(super) const STONE_PIXELS: usize = 600;
// These GPU schedule roots are fixed before acquisition. CPU roots are the legacy salts.
pub(super) const SCENES: [(&str, u32, [u64; 2]); 2] = [
    (
        "Diamond", material_class::ISOTROPIC, [0x243f_6a88_85a3_08d3, 0x1319_8a2e_0370_7344],
    ),
    (
        "Zircon", material_class::UNIAXIAL, [0xa409_3822_299f_31d0, 0x082e_fa98_ec4e_6c89],
    ),
];

#[cfg(test)]
fn gpu_starts(seed: u64) -> [u32; BATCHES] {
    let mut state = seed;
    std::array::from_fn(|_| next_gpu_start(&mut state))
}

fn next_gpu_start(state: &mut u64) -> u32 {
    // SplitMix64. Its high 16 bits select one of 65536 aligned blocks without modulo bias.
    // Repeated blocks are allowed: the schedule is sampled with replacement.
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^= mixed >> 31;
    let [high, low, ..] = mixed.to_be_bytes();
    u32::from(u16::from_be_bytes([high, low])) * SPP_PER_BATCH
}

#[cfg(test)]
fn cpu_salts(root: u32) -> Vec<u32> {
    (0..BATCHES_U32).map(|batch| root ^ (batch * PIXELS_U32)).collect()
}

fn dispatch(start: u32, execution: &FrameExecution) -> Value {
    // All chunks have passed the class, route, estimator and exact tuple checks.
    let chunks = execution.chunks();
    let first = &chunks[0];
    let chunk_tuples: Vec<usize> = chunks.iter().map(|chunk| chunk.tuples).collect();
    json!({
        "start": start,
        "samples_per_pixel": SPP_PER_BATCH,
        "path": format!("{:?}", first.path),
        "pipeline_class": first.pipeline_class,
        "estimator": format!("{:?}", first.estimator),
        "tuples": chunk_tuples.iter().sum::<usize>(),
        "chunk_tuples": chunk_tuples,
    })
}

#[cfg(test)]
struct IndependentGpu {
    frames: Vec<Vec<DVec3>>,
    dispatches: Vec<Value>,
}

#[cfg(test)]
fn independent_gpu_frames(
    renderer: &mut GpuFrameRenderer,
    scene: &GpuFrameScene<'_>,
    estimator: Estimator,
    class: u32,
    starts: &[u32; BATCHES],
) -> Result<IndependentGpu, String> {
    renderer.set_estimator(Some(estimator));
    let mut frames = Vec::with_capacity(BATCHES);
    let mut dispatches = Vec::with_capacity(BATCHES);
    for (batch, &start) in starts.iter().enumerate() {
        let label = format!("GPU {estimator:?}, randomized batch {batch}, offset {start}");
        let (frame, execution) = gpu_batch(renderer, scene, estimator, class, start, &label)?;
        dispatches.push(dispatch(start, &execution));
        frames.push(frame);
    }
    Ok(IndependentGpu { frames, dispatches })
}

struct Report {
    verdict: Verdict,
    details: Value,
}

#[cfg(test)]
fn print_gates(label: &str, phase: &str, result: Result<[Gate; 4], String>) -> Report {
    let gates = match result {
        Ok(gates) => gates,
        Err(error) => {
            println!("{label}.{phase}: gate evaluation failed: {error}");
            return Report { verdict: Verdict::Fail, details: json!({ "error": error }) };
        }
    };
    print_measured_gates(label, phase, &gates)
}

fn print_measured_gates(label: &str, phase: &str, gates: &[Gate; 4]) -> Report {
    let verdict = if gates.iter().any(|gate| gate.verdict == Verdict::Fail) {
        Verdict::Fail
    } else if gates.iter().any(|gate| gate.verdict == Verdict::Inconclusive) {
        Verdict::Inconclusive
    } else {
        Verdict::Pass
    };
    let details = gates.each_ref().map(|gate| {
        let witness = gate.witness;
        println!(
            "{label}.{phase}.{}: {:?} ({} comparisons) {}",
            gate.id, gate.verdict, gate.comparisons, gate.observations,
        );
        json!({
            "id": gate.id,
            "comparisons": gate.comparisons,
            "status": format!("{:?}", gate.verdict),
            "observations": gate.observations,
            "witness": {
                "site": format!("{:?}", witness.site),
                "component": witness.component,
                "gpu": witness.observed,
                "cpu": witness.reference,
                "cpu_half_width": witness.half_width,
            },
        })
    });
    Report { verdict, details: json!(details) }
}

#[cfg(test)]
struct ProbeVerdicts {
    first_batch: Verdict,
    fixed: Verdict,
    convergence: Verdict,
    capture: Result<(), String>,
}

#[cfg(test)]
struct Measured {
    verdicts: ProbeVerdicts,
    gpu: Vec<DVec3>,
    cpu: Vec<DVec3>,
}

#[cfg(test)]
struct Plan<'a> {
    name: &'a str,
    estimator: Estimator,
    class: u32,
    gpu_root: u64,
    scene: GpuFrameScene<'a>,
    stone: &'a [bool],
}

#[cfg(test)]
fn measure(
    renderer: &mut GpuFrameRenderer, capture: &Capture, plan: &Plan<'_>,
) -> Result<Measured, String> {
    let Plan { name, estimator, class, gpu_root, scene, stone } = *plan;
    let label = format!("{name}.{estimator:?}");
    let starts = gpu_starts(gpu_root);
    let cpu_root = reference_seed_root(estimator);
    let salts = cpu_salts(cpu_root);
    println!(
        "{label}: GPU root {gpu_root:#018x}, starts {starts:?}; CPU root {cpu_root:#010x}, salts {salts:?}"
    );
    let GpuMean { mean, paired, evidence, batches } = gpu_frame(renderer, &scene, estimator, class)?;
    println!(
        "{label}: fixed dispatch {:?}, class {:#04x}, {:?}, {} chunks, {} tuples, {} spp",
        evidence.first.path, evidence.first.pipeline_class, evidence.first.estimator,
        evidence.chunks, evidence.tuples, evidence.samples_per_pixel,
    );
    let (fixed_cpu, paired_cpu) = fixed_cpu_frame(&scene, estimator)?;
    let first_batch = print_gates(
        &label, "first_batch", gates::matched_accuracy(&paired, &paired_cpu, stone),
    );
    let fixed = print_gates(&label, "fixed", gates::matched_accuracy(&mean, &fixed_cpu, stone));
    let independent = independent_gpu_frames(renderer, &scene, estimator, class, &starts)?;
    let references = independent_cpu_frames(&scene, estimator, &salts)?;
    let convergence = print_gates(
        &label, "convergence", gates::convergence(&independent.frames, &references, stone),
    );
    let fixed_dispatch: Vec<_> = (0..BATCHES_U32)
        .zip(&batches)
        .map(|(batch, execution)| dispatch(batch * SPP_PER_BATCH, execution))
        .collect();
    let details = json!({
        "gpu_root": format!("{gpu_root:#018x}"),
        "cpu_root": cpu_root,
        "gpu_window_samples": GPU_WINDOW_SAMPLES,
        "gpu_schedule": "SplitMix64 high 16 bits, aligned 256-spp blocks with replacement",
        "fixed_dispatch": fixed_dispatch,
        "independent_dispatch": independent.dispatches,
        "first_batch_gates": first_batch.details,
        "fixed_gates": fixed.details,
        "convergence_gates": convergence.details,
    });
    let capture = capture.write(&Probe {
        stone: name, estimator, fixed_gpu: &mean, fixed_cpu: &fixed_cpu,
        paired_gpu: &paired, paired_cpu: &paired_cpu,
        independent_gpu: &independent.frames, independent_cpu: &references,
        gpu_starts: &starts, cpu_salts: &salts, mask: stone, details,
    });
    let verdicts = ProbeVerdicts {
        first_batch: first_batch.verdict, fixed: fixed.verdict, convergence: convergence.verdict,
        capture,
    };
    Ok(Measured { verdicts, gpu: mean, cpu: fixed_cpu })
}

#[cfg(test)]
#[derive(Default)]
struct Summary {
    measured: usize,
    matched: Vec<String>,
    convergence: Vec<String>,
    evidence: Vec<String>,
}

#[cfg(test)]
impl Summary {
    fn record(&mut self, label: &str, outcome: Result<&ProbeVerdicts, &str>) {
        let verdicts = match outcome {
            Ok(verdicts) => verdicts,
            Err(error) => {
                self.evidence.push(format!("{label}: acquisition failed: {error}"));
                self.matched.push(format!("{label}: acquisition incomplete"));
                self.convergence.push(format!("{label}: acquisition incomplete"));
                return;
            }
        };
        self.measured += 1;
        if verdicts.first_batch != Verdict::Pass || verdicts.fixed != Verdict::Pass {
            self.matched.push(format!(
                "{label}: first batch {:?}, full frame {:?}", verdicts.first_batch, verdicts.fixed,
            ));
        }
        if verdicts.convergence != Verdict::Pass {
            self.convergence.push(format!("{label}: {:?}", verdicts.convergence));
        }
        if let Err(error) = &verdicts.capture {
            self.evidence.push(format!("{label}: capture failed: {error}"));
        }
    }

    fn complete(&self) -> bool {
        self.measured == 2 * SCENES.len()
            && self.matched.is_empty()
            && self.convergence.is_empty()
            && self.evidence.is_empty()
    }
}

#[cfg(test)]
fn check_sensitivity(
    summary: &mut Summary, name: &str, stone: &[bool], pair: &[Result<Measured, String>; 2],
) {
    let [Ok(branch), Ok(collect)] = pair else {
        summary.matched.push(format!("{name}: estimator sensitivity could not be measured"));
        return;
    };
    let gpu = gates::sensitive(&branch.gpu, &collect.gpu, stone);
    let cpu = gates::sensitive(&branch.cpu, &collect.cpu, stone);
    let branch_error = median_relative_xyz(&branch.gpu, &branch.cpu, stone);
    let collect_error = median_relative_xyz(&collect.gpu, &collect.cpu, stone);
    let crossed = median_relative_xyz(&collect.gpu, &branch.cpu, stone);
    println!(
        "{name}: full fixed estimator sensitivity GPU {gpu}, CPU {cpu}; same-estimator median relative XYZ Branching {branch_error:.6?}, ExitCollection {collect_error:.6?}; crossed {crossed:.6?}"
    );
    if !gpu || !cpu {
        summary.matched.push(format!("{name}: estimator sensitivity GPU {gpu}, CPU {cpu}"));
    }
}

#[test]
#[ignore = "requires a physical GPU and an empty evidence directory"]
fn matched_frames_and_independent_convergence() {
    let context = GpuContext::acquire().expect("a physical GPU is required");
    let adapter = context.adapter.get_info();
    assert!(
        matches!(adapter.device_type, wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu),
        "a physical GPU is required: {adapter:?}"
    );
    println!("exit estimator validation build {}, adapter {adapter:?}", pleochroma::BUILD_ID);
    let capture = Capture::from_env(&adapter).expect("open a fresh evidence directory");
    let mut renderer = GpuFrameRenderer::with_context(context).expect("frame renderer");
    renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
    renderer.set_stage_ends(Some(Vec::new()));
    renderer.set_sorted(SortedSwitch::Off);
    println!(
        "observed renderer {}, stage ends {:?}; {SIZE}x{SIZE}, {STONE_PIXELS} stone pixels, {BATCHES} batches of {SPP_PER_BATCH} spp per stream",
        renderer.adapter_label(), renderer.stage_ends(),
    );
    let view = View::fixed();
    assert_eq!(view.stone.len(), PIXELS);
    assert_eq!(view.stone.iter().filter(|&&on| on).count(), STONE_PIXELS);
    let mut summary = Summary::default();

    for (name, kind, [branch_root, collect_root]) in SCENES {
        let material = catalogue_material(name);
        let pair = [(Estimator::Branching, branch_root), (Estimator::ExitCollection, collect_root)]
            .map(|(estimator, gpu_root)| {
                let label = format!("{name}.{estimator:?}");
                let result = material.as_ref().map_err(Clone::clone).and_then(|material| {
                    let class = classify_material(material);
                    if class & material_class::KIND_MASK != kind {
                        return Err(format!("expected material kind {kind:#04x}, got class {class:#04x}"));
                    }
                    let plan = Plan {
                        name, estimator, class, gpu_root, scene: exit_scene(&view, material),
                        stone: &view.stone,
                    };
                    measure(&mut renderer, &capture, &plan)
                });
                let verdicts = result.as_ref().map(|found| &found.verdicts).map_err(String::as_str);
                summary.record(&label, verdicts);
                result
            });
        check_sensitivity(&mut summary, name, &view.stone, &pair);
    }
    assert!(
        summary.complete(),
        "exit estimator validation incomplete ({} of {} probes acquired)\nmatched: {:?}\nindependent convergence: {:?}\nevidence or acquisition: {:?}",
        summary.measured, 2 * SCENES.len(), summary.matched, summary.convergence, summary.evidence,
    );
}

#[test]
fn randomized_blocks_have_a_pinned_schedule_and_use_the_full_absolute_address_space() {
    let starts = gpu_starts(0);
    assert_eq!(&starts[..3], &[0xe2_2000, 0x6e_7800, 0x06_c400]);
    assert_eq!(starts, gpu_starts(0));
    assert_ne!(starts, gpu_starts(1));
    let consecutive: [u32; BATCHES] =
        std::array::from_fn(|batch| u32::try_from(batch).expect("32 blocks") * SPP_PER_BATCH);
    assert_ne!(starts, consecutive);
    assert_eq!(GPU_WINDOW_SAMPLES, 65_536 * SPP_PER_BATCH);
    for (_, _, roots) in SCENES {
        assert_ne!(gpu_starts(roots[0]), gpu_starts(roots[1]));
        for root in roots {
            for start in gpu_starts(root) {
                assert_eq!(start % SPP_PER_BATCH, 0);
                assert!(start + SPP_PER_BATCH <= GPU_WINDOW_SAMPLES);
            }
        }
    }
    assert_eq!(
        &cpu_salts(reference_seed_root(Estimator::Branching))[..3],
        &[0x6c38_85a7, 0x6c38_81a7, 0x6c38_8da7],
    );
}

#[test]
fn missing_cases_and_capture_errors_cannot_pass_even_with_good_numerics() {
    let good = ProbeVerdicts {
        first_batch: Verdict::Pass, fixed: Verdict::Pass, convergence: Verdict::Pass, capture: Ok(()),
    };
    let mut summary = Summary::default();
    for label in ["Diamond.Branching", "Diamond.ExitCollection", "Zircon.Branching"] {
        summary.record(label, Ok(&good));
    }
    assert!(!summary.complete(), "three passing cases cannot stand in for the fourth");
    summary.record("Zircon.ExitCollection", Err("partial dispatch"));
    assert!(!summary.complete());
    assert_eq!(summary.matched, ["Zircon.ExitCollection: acquisition incomplete"]);
    assert_eq!(summary.convergence, ["Zircon.ExitCollection: acquisition incomplete"]);

    let mut summary = Summary::default();
    let unwritten = ProbeVerdicts { capture: Err("receipt already exists".to_owned()), ..good };
    for label in ["Diamond.Branching", "Diamond.ExitCollection", "Zircon.Branching", "Zircon.ExitCollection"] {
        summary.record(label, Ok(&unwritten));
    }
    assert!(!summary.complete());
    assert_eq!(summary.measured, 4);
    assert_eq!(summary.evidence.len(), 4);
    assert!(summary.evidence[0].contains("receipt already exists"));
}

#[test]
fn observed_gpu_batch_refuses_missing_and_partial_megakernel_readback() {
    use pleochroma::renderer::gpu::frame::{FrameDispatch, FramePath};

    let expected = PIXELS * SPP_PER_BATCH as usize;
    let class = material_class::ISOTROPIC;
    let estimator = Estimator::Branching;
    let mut chunks = [FrameDispatch { path: FramePath::Megakernel, estimator, pipeline_class: class, tuples: expected }];
    let validate = |chunks: &[FrameDispatch]| {
        gates::validate_execution(chunks, &FramePath::Megakernel, class, estimator, expected)
    };
    assert!(validate(&[]).is_err());
    assert!(validate(&chunks).is_ok());
    chunks[0].tuples -= 1;
    assert!(validate(&chunks).is_err());
    chunks[0].tuples = expected;
    chunks[0].estimator = Estimator::ExitCollection;
    assert!(validate(&chunks).is_err());
}
