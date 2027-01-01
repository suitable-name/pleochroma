//! Reproducibility metadata: explicit configuration, corpus identity and host information.

use crate::{
    dataset::{DatasetSplit, DbDesignRecord},
    runner::RunConfig,
    throughput_args::Args,
};
use pleochroma_ai::{
    env::{CUDA_ENVIRONMENT_MATH, ENVIRONMENT_CONTRACT_REVISION},
    training::imitation::IMITATION_OBJECTIVE_REVISION,
};
use serde_json::{Value, json};

pub(super) fn initial(args: &Args) -> Value {
    json!({
        "schema_version": 3, "program": "pleochroma-throughput-probe",
        "package_version": env!("CARGO_PKG_VERSION"),
        "build_revision": option_env!("PLEOCHROMA_BUILD_REVISION").unwrap_or("unknown"),
        "build_dirty": option_env!("PLEOCHROMA_BUILD_DIRTY").unwrap_or("unknown"),
        "build_provenance": crate::provenance::BuildProvenance::current(None),
        "build_provenance_note": "build-script snapshot watches trainer/AI source inputs and resolved Git HEAD/ref/index; dirty is repository-wide status at that build, not a source-content fingerprint; runtime checkout does not identify binary contents",
        "runtime_source_checkout": runtime_source_checkout(),
        "cuda_feature": cfg!(feature = "cuda"), "started_utc": crate::stats::rfc3339_utc_now(),
        "args": args, "run_config": config(&args.config()), "validation_enabled": args.validation_designs.is_some(),
        "learning_rate_horizon_iterations": 300,
        "cuda_environment_math": CUDA_ENVIRONMENT_MATH,
        "environment_contract_revision": ENVIRONMENT_CONTRACT_REVISION,
        "imitation_objective_revision": IMITATION_OBJECTIVE_REVISION,
        "phase_snapshots": "sampled every 2 seconds; short phases may be absent; rollout forward and update durations come from production counters",
        "checkpoint_writes": false, "database_access": if args.database.as_os_str().is_empty() { "unused" } else { "read_only" },
        "host": {"os": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "available_parallelism": std::thread::available_parallelism().map_or(1, usize::from),
            "cpu_model": cpu_model(),
            "cuda_visible_devices": std::env::var("CUDA_VISIBLE_DEVICES").ok()},
        "timing": {"units": "host wall seconds unless field suffix says milliseconds",
            "gpu_utilization_measured": false, "heartbeat_interval_secs": 2,
            "update_schedule": "production overlap; optional explicit per-iteration sync measured separately",
            "update_attribution": "explicit-sync rows use the same iteration's completed update; production_reported_update retains the original lagged report; unsynchronized rows retain production attribution",
            "stage_timings": "host wall only; asynchronous execution and first-use compilation can spill into existing readbacks; compiler and GPU-kernel time are not isolated",
            "shape_policy": "tier and row buckets bounded by input layout and physical source-slice budget; dummy rows have zero tier and target masks; real row order is preserved",
            "warmup_boundary": "explicit update drain before the first measured iteration",
            "measurement_window": "measured iterations plus final update drain and intervening logging; optional deployment validation is timed separately",
            "projection": "attempt wall_ms includes the production result and required device readbacks; verification_wall_ms measures independent certification; active_wall_ms excludes phase observers; observer_wall_ms includes phase observation and durable logging",
            "projection_case_wall_secs": "from case entry through durable phase records, before writing the case result record",
            "diagnostic_io": "case records report case_start and projection_phase; summary journal_io covers all synced journal records, including heartbeats and the terminal event; formatting includes measured payload construction and serialization, queue wait measures journal lock acquisition, and write, flush and sync are measured separately",
            "pre_summary_wall_secs": "from run entry through operation and heartbeat drain and terminal journal sync, sampled before publishing summary.json",
            "finalization": "the terminal workload event precedes summary publication; a successful run emits a final stdout JSON line with total_wall_secs through summary flush and sync and separate summary_io timings",
            "soft_deadline": "checked between operations; cannot interrupt initialization or projection"}
    })
}

/// Records only the HEAD revision and a dirty flag, never paths, remote URLs, identities or
/// status entries. A relocated binary may have no source checkout; that is reported as
/// unavailable rather than borrowing the revision of an unrelated repository.
fn runtime_source_checkout() -> Value {
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .args(args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let revision = git(&["rev-parse", "HEAD"]).filter(|revision| {
        matches!(revision.len(), 40 | 64) && revision.bytes().all(|byte| byte.is_ascii_hexdigit())
    });
    let dirty = revision.as_ref().and_then(|_| {
        git(&["status", "--porcelain", "--untracked-files=normal"]).map(|status| !status.is_empty())
    });
    json!({"available": revision.is_some(), "revision": revision, "dirty": dirty})
}

fn cpu_model() -> Option<String> {
    if cfg!(target_os = "linux") {
        std::fs::read_to_string("/proc/cpuinfo")
            .ok()?
            .lines()
            .find_map(|line| {
                line.strip_prefix("model name")
                    .and_then(|tail| tail.split_once(':'))
                    .map(|(_, value)| value.trim().to_owned())
            })
    } else {
        std::env::var("PROCESSOR_IDENTIFIER").ok()
    }
}

fn config(cfg: &RunConfig) -> Value {
    json!({
        "mode": cfg.mode, "tier": cfg.tier, "device": cfg.device, "workers": cfg.workers,
        "effective_workers": cfg.effective_workers(), "rollout_size": cfg.rollout_size,
        "ppo": cfg.ppo, "corpus_mode": cfg.corpus_mode, "universal_spectrum": cfg.universal_spectrum,
        "fixed_target": cfg.fixed_target, "seed": cfg.seed,
        "validation_designs": cfg.validation_designs, "validation_every": cfg.validation_every,
        "max_step_deg": cfg.max_step_deg, "train_fidelity": format!("{:?}", cfg.train_fidelity),
        "full_fidelity_frac": cfg.full_fidelity_frac, "validation_fidelity": format!("{:?}", cfg.validation_fidelity),
        "objective_sweep": cfg.objective_sweep, "classical_budget": cfg.classical_budget,
        "algo": cfg.algo, "imitation": cfg.imitation, "label_every": cfg.label_every,
        "label_h_deg": cfg.label_h_deg, "label_capacity": cfg.label_capacity, "label_memory_mib": cfg.label_memory_mib,
        "explore_std": cfg.explore_std, "max_rejected_steps": cfg.max_rejected_steps,
        "line_search": cfg.line_search, "objectives": cfg.objectives,
        "same_material_frac": cfg.same_material_frac,
    })
}

pub(super) fn corpus(records: &[DbDesignRecord], split: &DatasetSplit) -> Value {
    let mut hash = crate::hash::FNV1A64_BASIS;
    for record in records {
        let id = record.id.to_le_bytes();
        for data in [
            id.as_slice(),
            record.title.as_bytes(),
            record.filename.as_bytes(),
            &record.asc_bytes,
        ] {
            for byte in (data.len() as u64).to_le_bytes().iter().chain(data) {
                hash = crate::hash::fnv1a64_round(hash, *byte);
            }
        }
    }
    json!({
        "records_fnv1a64": format!("{hash:016x}"), "record_count": records.len(),
        "coverage": split.coverage(), "loaded_entries": split.entries.len(), "train_indices": split.train,
        "validation_indices": split.val, "test_indices": split.test,
        "max_tiers": split.max_tiers, "split_seed": split.split_seed,
        "skipped": split.skipped.iter().map(|entry| json!({"title": entry.title, "reason": entry.reason})).collect::<Vec<_>>(),
    })
}

pub(super) fn entry(split: &DatasetSplit, index: usize) -> Value {
    let entry = &split.entries[index];
    json!({"index": index, "id": entry.id, "title": entry.title,
        "filename": entry.filename, "tiers": entry.design.tiers.len()})
}

#[cfg(test)]
mod tests {
    use super::{
        CUDA_ENVIRONMENT_MATH, DatasetSplit, DbDesignRecord, ENVIRONMENT_CONTRACT_REVISION,
        IMITATION_OBJECTIVE_REVISION, corpus, initial, json,
    };

    #[test]
    fn built_in_revisions_match_initial_metadata_and_the_guide() {
        let args = [
            "--design-dir",
            "designs",
            "--output",
            "new-output",
            "--device",
            "cpu",
        ]
        .map(str::to_owned);
        let args = crate::throughput_args::parse(&args).unwrap().unwrap();
        let metadata = initial(&args);
        let guide = include_str!("../THROUGHPUT_DIAGNOSTICS.md");
        for (field, expected) in [
            ("cuda_environment_math", json!(CUDA_ENVIRONMENT_MATH)),
            (
                "environment_contract_revision",
                json!(ENVIRONMENT_CONTRACT_REVISION),
            ),
            (
                "imitation_objective_revision",
                json!(IMITATION_OBJECTIVE_REVISION),
            ),
        ] {
            assert_eq!(metadata[field], expected, "{field}");
            let key = format!("| `{field}` | ");
            let value = expected
                .as_str()
                .map_or_else(|| expected.to_string(), str::to_owned);
            let row = format!("{key}`{value}` |");
            let mut rows = guide.lines().filter(|line| line.starts_with(&key));
            assert_eq!(rows.next(), Some(row.as_str()), "{field}");
            assert_eq!(rows.next(), None, "duplicate revision row for {field}");
        }
    }

    /// DOC-01: the model panel names only the selected mode's checkpoint, matching the exact-mode rule.
    #[test]
    fn model_panel_offers_only_the_selected_modes_checkpoint() {
        let panel = include_str!("../ui/panels/model-section.slint");
        assert!(panel.contains("\"Choose an Optimizer checkpoint for this mode.\""));
        assert!(panel.contains("\"Choose a Retarget checkpoint for this mode.\""));
        assert!(!panel.contains("Optimizer or Retarget"));
        assert!(!panel.contains("either mode"));
    }

    /// DOC-04: the README and CLI help state the ordered serial scale search and its counts.
    #[test]
    fn scheduling_guide_matches_the_ordered_search() {
        let readme = include_str!("../README.md");
        assert!(readme.contains("For usable scales `[1.0, 0.5, 0.25]`"));
        assert!(
            readme.contains(
                "Three scored refusals visit three scales and call the scorer three times"
            )
        );
        assert!(readme.contains("`speculative_evaluations` is zero"));
        assert!(!readme.contains("spare pool threads"));
        let help = crate::cli_args::HELP;
        assert!(help.contains("A single search tries scales serially."));
        assert!(help.contains("Scorer calls count only evaluations"));
    }

    #[test]
    fn corpus_digest_preserves_length_prefixes_and_little_endian_fields() {
        let record = DbDesignRecord {
            id: 0x0102_0304_0506_0708,
            title: "é".to_owned(),
            filename: "x.asc".to_owned(),
            asc_bytes: vec![0x00, 0xff],
        };
        let report = corpus(&[record], &DatasetSplit::fixture());
        assert_eq!(report["records_fnv1a64"], "d7a93df86e729a0a");
    }
}
