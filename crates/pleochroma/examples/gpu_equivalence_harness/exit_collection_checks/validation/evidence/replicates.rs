//! Immutable acquisition and stage receipts for the fresh paired confirmation.

use std::{collections::BTreeMap, fs, io::Read as _, path::Path};

use glam::DVec3;
use pleochroma::optics::raytracer::Estimator;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::{digest_hex, encode, store, write_new};
use crate::exit_collection_checks::{gates::{PIXELS, SIZE_U32, SPP_PER_BATCH}, samples};

const STAGES: [usize; 8] = [32, 64, 128, 256, 512, 1024, 2048, 4096];
const CASES: usize = samples::PROBES.len();
const LAST: usize = STAGES[7];
const WINDOW: u32 = 1 << 24;

pub(in super::super) struct Plan<'a> {
    pub(in super::super) stone: &'a str,
    pub(in super::super) estimator: Estimator,
    pub(in super::super) starts: &'a [u32],
    pub(in super::super) mask: &'a [bool],
}

pub(in super::super) struct Batch<'a> {
    pub(in super::super) probe: usize,
    pub(in super::super) index: usize,
    pub(in super::super) start: u32,
    pub(in super::super) cpu: &'a [DVec3],
    pub(in super::super) gpu: &'a [DVec3],
    pub(in super::super) dispatch: Value,
}

pub(in super::super) struct Capture {
    evidence: super::Capture,
    plan_hash: String,
    starts: [Vec<u32>; CASES],
    batches: [Vec<String>; CASES],
    sealed: [usize; CASES],
    terminal: [Option<Value>; CASES],
    stages: BTreeMap<String, String>,
}

impl Capture {
    pub(in super::super) fn requested() -> bool {
        std::env::var_os(super::OUTPUT).is_some()
    }

    pub(in super::super) fn begin(
        info: &wgpu::AdapterInfo,
        plans: &[Plan<'_>; CASES],
        schedule: Value,
    ) -> Result<Self, String> {
        let evidence = super::Capture::from_env(info)?;
        let first = fs::read_dir(&evidence.directory)
            .and_then(|mut items| items.next().transpose())
            .map_err(|why| format!("cannot inspect {}: {why}", evidence.directory.display()))?;
        if first.is_some() {
            return Err("the paired evidence directory must be empty before acquisition".to_owned());
        }
        let mask: Vec<_> = plans[0].mask.iter().copied().map(u8::from).collect();
        if mask.len() != PIXELS || !mask.contains(&1) {
            return Err("a nonempty full stone mask is required".to_owned());
        }
        let mut cases = Vec::new();
        for (index, (plan, expected)) in plans.iter().zip(samples::PROBES).enumerate() {
            if (plan.stone, plan.estimator) != expected || plan.mask != plans[0].mask {
                return Err(format!("probe {index} does not match the fixed plan"));
            }
            if plan.starts.len() != LAST || plan.starts.iter().any(|&start| {
                !start.is_multiple_of(SPP_PER_BATCH) || start > WINDOW - SPP_PER_BATCH
            }) {
                return Err(format!("probe {index} has an invalid block schedule"));
            }
            cases.push(json!({
                "stone": plan.stone, "estimator": format!("{:?}", plan.estimator),
                "starts": plan.starts,
            }));
        }
        let binary = binary_identity()?;
        let mut mask_file = BTreeMap::new();
        store(&evidence.directory, "stone.bin", &mask, &mut mask_file)?;
        let plan_hash = write_receipt(&evidence.directory.join("plan.json"), &json!({
            "schema": 1, "kind": "randomized_agreement_plan",
            "build_id": pleochroma::BUILD_ID, "adapter": &evidence.adapter, "binary": binary,
            "frame_size": [SIZE_U32, SIZE_U32],
            "frame_encoding": "interleaved XYZ, row-major, IEEE 754 little-endian f64",
            "samples_per_block": SPP_PER_BATCH, "stages": STAGES, "schedule": schedule,
            "mask": mask_file, "stone_pixels": mask.iter().filter(|&&value| value == 1).count(),
            "probes": cases,
        }))?;
        for (stone, estimator) in samples::PROBES {
            let folder = samples::folder_of(&evidence.directory, stone, estimator);
            fs::create_dir(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        }
        Ok(Self {
            evidence, plan_hash,
            starts: std::array::from_fn(|index| plans[index].starts.to_vec()),
            batches: std::array::from_fn(|_| Vec::new()),
            sealed: [0; CASES],
            terminal: std::array::from_fn(|_| None),
            stages: BTreeMap::new(),
        })
    }

    pub(in super::super) fn write_batch(&mut self, batch: Batch<'_>) -> Result<(), String> {
        let Some((stone, estimator)) = samples::PROBES.get(batch.probe).copied() else {
            return Err(format!("unknown probe {}", batch.probe));
        };
        let Some(&size) = STAGES.get(self.stages.len()) else {
            return Err("the acquisition stages are already complete".to_owned());
        };
        let receipts = &mut self.batches[batch.probe];
        if self.terminal[batch.probe].is_some() || batch.index != receipts.len() || batch.index >= size
            || self.starts[batch.probe].get(batch.index) != Some(&batch.start)
            || batch.cpu.len() != PIXELS || batch.gpu.len() != PIXELS
        {
            return Err(format!("unexpected acquisition for {stone}.{estimator:?} at {}", batch.index));
        }
        let folder = samples::folder_of(&self.evidence.directory, stone, estimator);
        let basename = format!("batch-{:04}", batch.index);
        let mut files = BTreeMap::new();
        for (side, frame) in [("cpu", batch.cpu), ("gpu", batch.gpu)] {
            store(&folder, &format!("{basename}.{side}.bin"), &encode(frame), &mut files)?;
        }
        let receipt = json!({
            "schema": 1, "plan_sha256": &self.plan_hash,
            "stone": stone, "estimator": format!("{estimator:?}"),
            "index": batch.index, "start": batch.start, "samples_per_pixel": SPP_PER_BATCH,
            "dispatch": batch.dispatch, "files": files,
        });
        receipts.push(write_receipt(&folder.join(format!("{basename}.json")), &receipt)?);
        Ok(())
    }

    pub(in super::super) fn write_stage(&mut self, size: usize, cases: Value) -> Result<(), String> {
        if STAGES.get(self.stages.len()) != Some(&size) {
            return Err(format!("unexpected cumulative stage {size}"));
        }
        let entries = cases.as_array().filter(|items| items.len() == CASES)
            .ok_or_else(|| "the stage needs one object per probe".to_owned())?;
        let mut terminal = self.terminal.clone();
        let mut batches = BTreeMap::new();
        for (probe, case) in entries.iter().enumerate() {
            if self.validate_case(probe, size, case)? {
                terminal[probe] = Some(case.clone());
            }
            let (stone, estimator) = samples::PROBES[probe];
            batches.insert(
                format!("{stone}.{estimator:?}"),
                &self.batches[probe][self.sealed[probe]..],
            );
        }
        let name = format!("stage-{size:04}.json");
        let digest = write_receipt(&self.evidence.directory.join(&name), &json!({
            "schema": 1, "plan_sha256": &self.plan_hash, "cumulative": size,
            "cases": cases, "new_batch_manifest_sha256": batches,
        }))?;
        self.stages.insert(name, digest);
        self.terminal = terminal;
        self.sealed = std::array::from_fn(|index| self.batches[index].len());
        Ok(())
    }

    fn validate_case(&self, probe: usize, size: usize, case: &Value) -> Result<bool, String> {
        if let Some(previous) = &self.terminal[probe] {
            return if previous == case && self.sealed[probe] == self.batches[probe].len() {
                Ok(true)
            } else {
                Err(format!("a terminal probe {probe} changed at stage {size}"))
            };
        }
        let (stone, estimator) = samples::PROBES[probe];
        let count = self.batches[probe].len();
        if case["stone"] != stone || case["estimator"] != format!("{estimator:?}") || case["batches"] != count {
            return Err(format!("probe {probe} has inconsistent receipt counts at stage {size}"));
        }
        let decision = case["decision"].as_str().unwrap_or_default();
        let status = case["status"].as_str().unwrap_or_default();
        if decision == "acquisition_error" && status == "Error"
            && case["error"].as_str().is_some_and(|why| !why.is_empty())
        {
            return Ok(true);
        }
        if count != size || case["gates"].as_array().is_none_or(|gates| gates.len() != 4) {
            return Err(format!("probe {probe} has incomplete acquisition at stage {size}"));
        }
        match (status, decision, size == LAST) {
            ("Pass", "pass", _) | ("Fail", "fail", _) | ("Inconclusive", "budget_exhausted", true) => Ok(true),
            ("Inconclusive", "continue", false) => Ok(false),
            _ => Err(format!("invalid decision for probe {probe} at stage {size}: {status}, {decision}")),
        }
    }

    pub(in super::super) fn finish(&self, reason: &str) -> Result<(), String> {
        if self.terminal.iter().any(Option::is_none) || self.stages.is_empty()
            || self.batches.iter().zip(self.sealed).any(|(batches, count)| batches.len() != count)
        {
            return Err("all probes and batches must have a recorded stage decision".to_owned());
        }
        let cases = self.terminal.iter().flatten();
        let decisions: Vec<_> = cases.clone().filter_map(|case| case["decision"].as_str()).collect();
        let expected = ["acquisition_error", "fail", "budget_exhausted"]
            .into_iter().find(|decision| decisions.contains(decision))
            .map_or("all_pass", |decision| if decision == "fail" { "any_fail" } else { decision });
        if reason != expected {
            return Err(format!("final reason {reason:?} disagrees with stage decisions {decisions:?}"));
        }
        write_receipt(&self.evidence.directory.join("manifest.json"), &json!({
            "schema": 1, "kind": "randomized_agreement_confirmation",
            "plan_sha256": &self.plan_hash, "stage_sha256": &self.stages,
            "reason": reason, "cases": cases.collect::<Vec<_>>(),
        }))?;
        Ok(())
    }
}

fn binary_identity() -> Result<Value, String> {
    let path = std::env::current_exe().map_err(|why| why.to_string())?;
    let mut stream = fs::File::open(&path).map_err(|why| format!("{}: {why}", path.display()))?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let size = stream.read(&mut buffer).map_err(|why| format!("{}: {why}", path.display()))?;
        if size == 0 {
            break;
        }
        digest.update(&buffer[..size]);
    }
    Ok(json!({"path": path, "sha256": digest_hex(digest.finalize().as_slice())?}))
}

fn write_receipt(path: &Path, value: &Value) -> Result<String, String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|why| why.to_string())?;
    write_new(path, &bytes)?;
    digest_hex(Sha256::digest(&bytes).as_slice())
}
