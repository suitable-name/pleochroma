//! A fresh, preregistered acquisition with CPU and GPU paired at every absolute block.

use std::{
    ops::Range,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use glam::DVec3;
use serde_json::{Value, json};

use super::{
    GPU_WINDOW_SAMPLES, SCENES, STONE_PIXELS, dispatch, next_gpu_start, print_measured_gates,
    evidence::replicates::{Batch, Capture, Plan as EvidencePlan},
};
use super::super::{
    DispatchEvidence, Estimator, GpuFrameRenderer, GpuFrameScene, PIXELS, SIZE, SPP_PER_BATCH,
    View, append_dispatch, catalogue_material, classify_material, dispatch_evidence, exit_scene,
    gates::{self, Gate, Verdict}, gpu_batch, material_class,
    trace::{PixelTracer, cpu_parts, paired_cpu_block},
};
#[cfg(test)]
use super::super::{GpuContext, megakernel_renderer};

const STAGES: [usize; 8] = [32, 64, 128, 256, 512, 1024, 2048, 4096];
const CAP: usize = STAGES[7];
const ROOTS: [u64; 4] = [
    0x4528_21e6_38d0_1377, 0xbe54_66cf_34e9_0c6c, 0xc0ac_29b7_c97c_50dd, 0x3f84_d5b5_b547_0917,
];

fn schedule(root: u64) -> Vec<u32> {
    let mut state = root;
    (0..CAP).map(|_| next_gpu_start(&mut state)).collect()
}

fn block_range(start: u32) -> Result<Range<u32>, String> {
    start.checked_add(SPP_PER_BATCH)
        .filter(|&end| end <= GPU_WINDOW_SAMPLES && start.is_multiple_of(SPP_PER_BATCH))
        .map(|end| start..end)
        .ok_or_else(|| format!("invalid aligned absolute sample block beginning at {start}"))
}

fn validate_pair(start: u32, gpu_start: u32, cpu: &Range<u32>) -> Result<(), String> {
    let scheduled = block_range(start)?;
    if gpu_start != start || *cpu != scheduled {
        return Err(format!("scheduled {scheduled:?}, GPU start {gpu_start}, CPU {cpu:?}"));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Decision {
    #[default]
    Continue,
    Pass,
    Fail,
    BudgetExhausted,
    AcquisitionError,
}

impl Decision {
    const fn at(cumulative: usize, verdict: Verdict) -> Self {
        match verdict {
            Verdict::Pass => Self::Pass,
            Verdict::Fail => Self::Fail,
            Verdict::Inconclusive if cumulative == CAP => Self::BudgetExhausted,
            Verdict::Inconclusive => Self::Continue,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Continue => "continue",
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::BudgetExhausted => "budget_exhausted",
            Self::AcquisitionError => "acquisition_error",
        }
    }
}

#[derive(Default)]
struct Frames {
    gpu: Vec<Vec<DVec3>>,
    cpu: Vec<Vec<DVec3>>,
    dispatch: Option<DispatchEvidence>,
}

struct Probe<'a> {
    stone: &'static str,
    estimator: Estimator,
    class: u32,
    scene: GpuFrameScene<'a>,
    starts: Vec<u32>,
    frames: Frames,
    decision: Decision,
    summary: Value,
    gates: Option<[Gate; 4]>,
    batches: usize,
}

impl Probe<'_> {
    fn label(&self) -> String {
        format!("{}.{:?}", self.stone, self.estimator)
    }

    fn next_blocks(&self, cumulative: usize) -> Option<Range<usize>> {
        (self.decision == Decision::Continue).then(|| self.frames.gpu.len()..cumulative)
    }

    fn record(
        &mut self,
        cumulative: usize,
        result: Result<[gates::Gate; 4], String>,
    ) {
        let label = self.label();
        let phase = format!("paired_{cumulative}");
        let (status, gates, error) = match result {
            Ok(gates) => {
                let report = print_measured_gates(&label, &phase, &gates);
                self.decision = Decision::at(cumulative, report.verdict);
                self.gates = Some(gates);
                (format!("{:?}", report.verdict), report.details, None)
            }
            Err(error) => {
                println!("{label}.{phase}: acquisition error: {error}");
                self.decision = Decision::AcquisitionError;
                self.gates = None;
                ("Error".to_owned(), json!([]), Some(error))
            }
        };
        let acquired = self.frames.gpu.len();
        self.batches = acquired;
        println!("{label}: {acquired}/{cumulative} paired blocks, {}", self.decision.name());
        self.summary = json!({
            "stone": self.stone,
            "estimator": format!("{:?}", self.estimator),
            "status": status,
            "decision": self.decision.name(),
            "batches": acquired,
            "gates": gates,
        });
        if let Some(error) = error {
            self.summary["error"] = json!(error);
        }
        if self.decision != Decision::Continue {
            self.frames.gpu = Vec::new();
            self.frames.cpu = Vec::new();
        }
    }
}

struct CpuBlock {
    range: Range<u32>,
    pixels: Vec<DVec3>,
}

type CpuResult = Result<CpuBlock, String>;
type CpuMessage = (usize, CpuResult);

fn stream_cpu(
    sender: &Sender<CpuMessage>,
    scene: &GpuFrameScene<'_>,
    estimator: Estimator,
    starts: &[u32],
    worker: usize,
    workers: usize,
) {
    let tracer = match PixelTracer::new(scene, estimator, None) {
        Ok(tracer) => tracer,
        Err(error) => {
            drop(sender.send((worker, Err(error))));
            return;
        }
    };
    // Assign adjacent starts to different workers so ordered writes can begin promptly.
    for index in (worker..starts.len()).step_by(workers) {
        let result = block_range(starts[index]).and_then(|range| {
            let pixels = paired_cpu_block(&tracer, range.clone())?;
            Ok(CpuBlock { range, pixels })
        });
        let failed = result.is_err();
        if sender.send((index, result)).is_err() || failed {
            break;
        }
    }
}

fn receive_cpu(
    receiver: &Receiver<CpuMessage>,
    pending: &mut [Option<CpuResult>],
    next: usize,
) -> CpuResult {
    while pending[next].is_none() {
        let (index, frame) = receiver.recv().map_err(|why| format!("missing CPU block {next}: {why}"))?;
        if index < next || index >= pending.len() || pending[index].is_some() {
            return Err(format!("unexpected or repeated CPU block index {index}, waiting for {next}"));
        }
        pending[index] = Some(frame);
    }
    pending[next].take().expect("the next block has arrived")
}

struct Acquire<'a> {
    probe: usize,
    first: usize,
    starts: &'a [u32],
    scene: &'a GpuFrameScene<'a>,
    estimator: Estimator,
    class: u32,
}

fn acquire_paired(
    renderer: &mut GpuFrameRenderer,
    capture: &mut Option<Capture>,
    frames: &mut Frames,
    request: &Acquire<'_>,
) -> Result<(), String> {
    let Acquire { probe, first, starts: offsets, scene, estimator, class } = *request;
    let workers = cpu_parts(offsets.len());
    renderer.set_estimator(Some(estimator));
    thread::scope(|scope| {
        let (send, receive) = mpsc::channel();
        let handles: Vec<_> = (0..workers).map(|worker| {
            let send = send.clone();
            scope.spawn(move || stream_cpu(&send, scene, estimator, offsets, worker, workers))
        }).collect();
        drop(send);
        let mut pending: Vec<_> = (0..offsets.len()).map(|_| None).collect();
        let result = offsets.iter().enumerate().try_for_each(|(local, &start)| {
            let index = first + local;
            let label = format!("GPU {estimator:?}, paired block {index}, offset {start}");
            let gpu_start = block_range(start)?.start;
            let (gpu, observed) = gpu_batch(renderer, scene, estimator, class, gpu_start, &label)?;
            let cpu = receive_cpu(&receive, &mut pending, local)?;
            validate_pair(start, gpu_start, &cpu.range)?;
            if let Some(capture) = capture.as_mut() {
                capture.write_batch(Batch {
                    probe, index, start, cpu: &cpu.pixels, gpu: &gpu, dispatch: dispatch(gpu_start, &observed),
                })?;
            }
            if let Some(total) = &mut frames.dispatch {
                append_dispatch(total, &observed);
            } else {
                frames.dispatch = dispatch_evidence(std::slice::from_ref(&observed));
            }
            frames.cpu.push(cpu.pixels);
            frames.gpu.push(gpu);
            Ok(())
        });
        // A failed side closes the stream so workers can stop after their current block.
        drop(receive);
        let mut panicked = false;
        for handle in handles {
            panicked |= handle.join().is_err();
        }
        result.and_then(|()| {
            if panicked { Err("a paired CPU trace worker panicked".to_owned()) } else { Ok(()) }
        })
    })
}

fn advance(
    renderer: &mut GpuFrameRenderer,
    capture: &mut Option<Capture>,
    probes: &mut [Probe<'_>; 4],
    stone: &[bool],
    cumulative: usize,
) -> Result<Value, String> {
    for (index, probe) in probes.iter_mut().enumerate() {
        let Some(blocks) = probe.next_blocks(cumulative) else {
            continue;
        };
        println!("{}: acquiring pairs {blocks:?}", probe.label());
        let request = Acquire {
            probe: index, first: blocks.start, starts: &probe.starts[blocks],
            scene: &probe.scene, estimator: probe.estimator, class: probe.class,
        };
        let result = acquire_paired(renderer, capture, &mut probe.frames, &request)
            .and_then(|()| gates::paired_convergence(&probe.frames.gpu, &probe.frames.cpu, stone));
        probe.record(cumulative, result);
    }
    let cases: [Value; 4] = std::array::from_fn(|index| probes[index].summary.clone());
    if let Some(capture) = capture.as_mut() {
        capture.write_stage(cumulative, json!(cases))?;
    }
    Ok(json!({ "cumulative": cumulative, "cases": cases }))
}

fn final_reason(decisions: [Decision; 4]) -> &'static str {
    if decisions.contains(&Decision::AcquisitionError) || decisions.contains(&Decision::Continue) {
        "acquisition_error"
    } else if decisions.contains(&Decision::Fail) {
        "any_fail"
    } else if decisions.contains(&Decision::BudgetExhausted) {
        "budget_exhausted"
    } else {
        "all_pass"
    }
}

pub(in super::super) struct PairedOutcome {
    pub batches: usize,
    pub gates: Result<[Gate; 4], String>,
    pub dispatch: Option<DispatchEvidence>,
}

pub(in super::super) struct PairedRun {
    pub outcomes: [PairedOutcome; 4],
    pub history: Value,
    pub reason: &'static str,
}

pub(in super::super) fn is_look(batches: usize) -> bool {
    STAGES.contains(&batches)
}

pub(in super::super) fn capture_requested() -> bool {
    Capture::requested()
}

pub(in super::super) fn run(
    renderer: &mut GpuFrameRenderer,
    view: &View,
    adapter: &wgpu::AdapterInfo,
    keep: bool,
) -> Result<PairedRun, String> {
    if !matches!(adapter.device_type, wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu) {
        return Err(format!("a physical GPU is required: {adapter:?}"));
    }
    if view.stone.len() != PIXELS || view.stone.iter().filter(|&&on| on).count() != STONE_PIXELS {
        return Err("the paired protocol needs the full canonical stone mask".to_owned());
    }
    let catalog = [catalogue_material(SCENES[0].0)?, catalogue_material(SCENES[1].0)?];
    let estimators = [Estimator::Branching, Estimator::ExitCollection];
    let mut probes: [_; 4] = std::array::from_fn(|index| {
        let (stone, _, _) = SCENES[index / 2];
        let material = &catalog[index / 2];
        Probe {
            stone, estimator: estimators[index % 2], class: classify_material(material),
            scene: exit_scene(view, material), starts: schedule(ROOTS[index]), frames: Frames::default(),
            decision: Decision::Continue, summary: Value::Null, gates: None, batches: 0,
        }
    });
    for (index, probe) in probes.iter().enumerate() {
        let (name, kind, _) = SCENES[index / 2];
        if probe.class & material_class::KIND_MASK != kind {
            return Err(format!("{name}: expected material kind {kind:#04x}, got class {:#04x}", probe.class));
        }
    }
    let predeclared = std::array::from_fn(|index| EvidencePlan {
        stone: probes[index].stone,
        estimator: probes[index].estimator,
        starts: &probes[index].starts,
        mask: &view.stone,
    });
    let plan = json!({
        "algorithm": "SplitMix64",
        "roots": ROOTS.map(|root| format!("{root:#018x}")),
        "window_samples": GPU_WINDOW_SAMPLES,
        "samples_per_block": SPP_PER_BATCH,
        "with_replacement": true,
        "stages": STAGES,
    });
    println!("confirmatory paired agreement plan: {plan}");
    let mut capture = keep.then(|| Capture::begin(adapter, &predeclared, plan.clone())).transpose()?;
    println!(
        "renderer {}, {}x{}, {STONE_PIXELS} stone pixels, stage ends {:?}, paired {SPP_PER_BATCH} spp blocks, looks {STAGES:?}",
        renderer.adapter_label(), SIZE, SIZE, renderer.stage_ends(),
    );
    let mut looks = Vec::new();
    for cumulative in STAGES {
        looks.push(advance(renderer, &mut capture, &mut probes, &view.stone, cumulative)?);
        if probes.iter().all(|probe| probe.decision != Decision::Continue) {
            break;
        }
    }
    let reason = final_reason(probes.each_ref().map(|probe| probe.decision));
    if let Some(capture) = capture.as_ref() {
        capture.finish(reason)?;
    }
    let outcomes = probes.map(|probe| PairedOutcome {
        batches: probe.batches,
        gates: probe.gates.ok_or_else(|| {
            probe.summary["error"].as_str().unwrap_or("the probe has no terminal gates").to_owned()
        }),
        dispatch: probe.frames.dispatch,
    });
    Ok(PairedRun { outcomes, history: json!({ "plan": plan, "looks": looks, "reason": reason }), reason })
}

#[test]
#[ignore = "requires a physical GPU, a fresh evidence directory and the fixed paired schedule"]
fn randomized_agreement() {
    let context = GpuContext::acquire().expect("a physical GPU is required");
    let adapter = context.adapter.get_info();
    println!(
        "confirmatory paired agreement, build {}, source {}, adapter {adapter:?}",
        pleochroma::BUILD_ID, pleochroma::SOURCE_HASH,
    );
    let mut renderer = megakernel_renderer(&context).expect("frame renderer");
    let PairedRun { history, reason, .. } = run(&mut renderer, &View::fixed(), &adapter, true)
        .expect("record the paired measurement");
    assert_eq!(reason, "all_pass", "paired agreement ended at {reason}: {history}");
}

#[test]
fn the_confirmatory_schedule_pins_each_case_and_allows_redrawing_a_block() {
    let starts = ROOTS.map(schedule);
    let positions = starts.each_ref().map(|case| [case[0], case[31], case[CAP - 1]]);
    assert_eq!(
        positions,
        [
            [8_314_368, 6_557_184, 175_360],
            [1_495_296, 16_754_688, 13_900_288],
            [8_654_080, 6_563_072, 836_096],
            [4_823_040, 5_224_960, 9_605_120],
        ],
    );
    for case in starts {
        assert_eq!(case.len(), CAP);
        assert!(case.iter().all(|&start| block_range(start).is_ok()));
        let unique: std::collections::BTreeSet<_> = case.into_iter().collect();
        assert!(unique.len() < CAP, "a repeated draw must not be discarded");
    }
    assert!(block_range(1).is_err());
    assert!(block_range(GPU_WINDOW_SAMPLES).is_err());
    assert_eq!(block_range(GPU_WINDOW_SAMPLES - SPP_PER_BATCH), Ok(
        GPU_WINDOW_SAMPLES - SPP_PER_BATCH..GPU_WINDOW_SAMPLES,
    ));
}

#[test]
fn paired_cpu_blocks_retain_absolute_draws_and_reject_swapped_ranges() {
    let start = 2 * SPP_PER_BATCH;
    let other = GPU_WINDOW_SAMPLES - SPP_PER_BATCH;
    let range = block_range(start).expect("an aligned start");
    let high_range = block_range(other).expect("the last aligned block");
    assert!(validate_pair(start, start, &range).is_ok());
    assert!(validate_pair(start, other, &range).is_err());
    assert!(validate_pair(start, start, &high_range).is_err());
    assert!(validate_pair(start, start, &(range.start..range.end - 1)).is_err());

    let view = View::fixed();
    let material = catalogue_material("Diamond").expect("catalogue stone");
    let scene = GpuFrameScene { width: 3, height: 3, ..exit_scene(&view, &material) };
    let estimator = Estimator::Branching;
    let tracer = PixelTracer::new(&scene, estimator, None).expect("unsalted tracer");
    let ordinary = paired_cpu_block(&tracer, range).expect("absolute block");
    let last = paired_cpu_block(&tracer, high_range.clone()).expect("high absolute block");
    assert_ne!(ordinary, last);
    let pixel = tracer.pixel(4, high_range.clone(), |_, _| {}).expect("center pixel");
    assert_eq!(last[4].to_array().map(f64::to_bits), pixel.to_array().map(f64::to_bits));
    let salted = PixelTracer::new(&scene, estimator, Some(1)).expect("salted reference");
    assert!(paired_cpu_block(&salted, high_range).is_err());
}

#[test]
fn terminal_probes_keep_their_first_decision_and_cannot_turn_uncertainty_green() {
    assert_eq!(Decision::at(32, Verdict::Pass), Decision::Pass);
    assert_eq!(Decision::at(32, Verdict::Fail), Decision::Fail);
    assert_eq!(Decision::at(32, Verdict::Inconclusive), Decision::Continue);
    assert_eq!(Decision::at(CAP / 2, Verdict::Inconclusive), Decision::Continue);
    assert_eq!(Decision::at(CAP, Verdict::Inconclusive), Decision::BudgetExhausted);
    let view = View::fixed();
    let material = catalogue_material("Diamond").expect("catalogue stone");
    let mut probe = Probe {
        stone: "Diamond", estimator: Estimator::Branching, class: classify_material(&material),
        scene: exit_scene(&view, &material), starts: schedule(ROOTS[0]), frames: Frames::default(),
        decision: Decision::Continue, summary: Value::Null, gates: None, batches: 0,
    };
    assert_eq!(probe.next_blocks(32), Some(0..32));
    let uniform = vec![vec![DVec3::ONE; PIXELS]; 32];
    probe.frames.gpu.clone_from(&uniform);
    probe.frames.cpu = uniform;
    let gates = gates::paired_convergence(&probe.frames.gpu, &probe.frames.cpu, &view.stone);
    probe.record(32, gates);
    assert_eq!(probe.decision, Decision::Pass);
    assert_eq!(probe.summary["batches"], json!(32));
    assert_eq!(probe.next_blocks(64), None, "a passing probe must never draw a later block");
    assert_eq!(final_reason([Decision::Pass; 4]), "all_pass");
    assert_eq!(
        final_reason([Decision::Pass, Decision::Fail, Decision::Pass, Decision::BudgetExhausted]),
        "any_fail",
    );
    assert_eq!(
        final_reason([Decision::Pass, Decision::Continue, Decision::Pass, Decision::Pass]),
        "acquisition_error",
    );
    assert_eq!(
        final_reason([Decision::Pass, Decision::Pass, Decision::Pass, Decision::BudgetExhausted]),
        "budget_exhausted",
    );
}
