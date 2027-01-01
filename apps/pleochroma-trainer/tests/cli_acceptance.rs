//! Subprocess acceptance tests for the shipped headless entry points.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Output},
    thread,
    time::{Duration, Instant},
};

use pleochroma_ai::{
    env::OBS_LAYOUT_VERSION,
    model::{CHECKPOINT_SCHEMA_VERSION, Checkpoint, ModelTier, TrainingMode},
};
use serde_json::Value;
use tempfile::{NamedTempFile, TempDir};

const TRAINER: &str = env!("CARGO_BIN_EXE_pleochroma-trainer-cli");
const PROBE: &str = env!("CARGO_BIN_EXE_pleochroma-throughput-probe");
const TIMEOUT: Duration = Duration::from_mins(15);
const POLL: Duration = Duration::from_millis(25);
const STATS: &str = "telemetry.json";
const WEIGHTS: &str = "weights.ckpt.json";
const PROGRESS: &str = "telemetry.json.progress.json";
const EVALUATIONS: &str = "telemetry-evaluations.json";
const COVERAGE: &str = "telemetry.coverage.json";
const POINTER: &str = "weights.latest.json";
const RUN: &str = "weights.run";
const OUTPUTS: [&str; 7] = [
    STATS,
    WEIGHTS,
    PROGRESS,
    EVALUATIONS,
    COVERAGE,
    "weights.ckpt-iter1.json",
    POINTER,
];

fn isolated_dir() -> TempDir {
    tempfile::tempdir().unwrap()
}

fn command(binary: &str, root: &Path) -> Command {
    let mut command = Command::new(binary);
    command.current_dir(root).envs(
        [
            "HOME",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "XDG_STATE_HOME",
            "XDG_CACHE_HOME",
            "LOCALAPPDATA",
            "APPDATA",
            "USERPROFILE",
            "TMPDIR",
            "TMP",
            "TEMP",
        ]
        .map(|variable| (variable, root)),
    );
    command
}

fn trainer(root: &Path) -> Command {
    let mut command = command(TRAINER, root);
    command.arg("--no-update-check");
    command
}

fn fixture(root: &Path, iterations: usize) -> Command {
    let mut command = trainer(root);
    command.args([
        "--fixture",
        "--device",
        "cpu",
        "--tier",
        "s",
        "--workers",
        "2",
        "--batch-size",
        "16",
        "--mini-batch",
        "8",
        "--epochs",
        "1",
        "--updates-per-round",
        "1",
        "--validation-every",
        "1",
        "--iterations",
        &iterations.to_string(),
        "--validation-designs",
        "1",
        "--label-every",
        "2",
        "--seed",
        "42",
        "--save-stats",
        STATS,
        "--save-weights",
        WEIGHTS,
    ]);
    command
}

fn resume(root: &Path) -> Command {
    let mut command = trainer(root);
    command.args(["--resume", RUN]);
    command
}

/// Logs go to files so a noisy child cannot block on a full pipe while the test waits.
struct Process {
    child: Child,
    stdout: NamedTempFile,
    stderr: NamedTempFile,
    deadline: Instant,
}

impl Process {
    fn start(command: &mut Command, root: &Path) -> Self {
        let stdout = NamedTempFile::new_in(root).unwrap();
        let stderr = NamedTempFile::new_in(root).unwrap();
        let child = command
            .stdout(stdout.reopen().unwrap())
            .stderr(stderr.reopen().unwrap())
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {command:?}: {error}"));
        Self {
            child,
            stdout,
            stderr,
            deadline: Instant::now() + TIMEOUT,
        }
    }

    fn output(&self, status: ExitStatus) -> Output {
        Output {
            status,
            stdout: fs::read(self.stdout.path()).unwrap(),
            stderr: fs::read(self.stderr.path()).unwrap(),
        }
    }

    fn check_deadline(&mut self) {
        if Instant::now() >= self.deadline {
            let _ = self.child.kill();
            let status = self.child.wait().unwrap();
            panic!("child timed out: {:?}", self.output(status));
        }
    }

    fn finish(mut self) -> Output {
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return self.output(status);
            }
            self.check_deadline();
            thread::sleep(POLL);
        }
    }

    #[cfg(unix)]
    fn stop_during_rollout(&mut self, root: &Path) {
        let path = root.join(PROGRESS);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                panic!(
                    "trainer exited before its live rollout: {:?}",
                    self.output(status)
                );
            }
            if let Ok(bytes) = fs::read(&path)
                && let Ok(progress) = serde_json::from_slice::<Value>(&bytes)
                && progress["status"] == "running"
                && progress["phase"] == "streaming imitation rollout"
                && progress["iteration"] == 1
            {
                // This phase starts after the CLI has installed the stop handlers. Address
                // only the child spawned by this test and request a single clean stop.
                let signal = Command::new("kill")
                    .args(["-s", "TERM", &self.child.id().to_string()])
                    .status()
                    .unwrap();
                assert!(signal.success(), "signal failed: {signal}");
                return;
            }
            self.check_deadline();
            thread::sleep(POLL);
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn run(command: &mut Command, root: &Path) -> Output {
    Process::start(command, root).finish()
}

fn expect_status(output: &Output, code: i32) -> (&str, &str) {
    let stdout = std::str::from_utf8(&output.stdout).unwrap();
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        !stderr.lines().any(|line| line.starts_with("info: ")),
        "{stderr}"
    );
    (stdout, stderr)
}

fn json(root: &Path, relative: &str) -> Value {
    let path = root.join(relative);
    let bytes = fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_slice(&bytes)
        .unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

fn artifacts(root: &Path, names: &[&str]) -> Vec<Vec<u8>> {
    names
        .iter()
        .map(|name| {
            fs::read(root.join(name)).unwrap_or_else(|error| panic!("read {name}: {error}"))
        })
        .collect()
}

fn children_with_prefix(root: &Path, prefix: &str) -> Vec<PathBuf> {
    fs::read_dir(root)
        .unwrap()
        .map(Result::unwrap)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(prefix))
        .map(|entry| entry.path())
        .collect()
}

fn assert_completed(root: &Path, output: &Output, iterations: usize) {
    let (stdout, _) = expect_status(output, 0);
    let completion = format!(
        "Training complete: {iterations} iterations, {} steps",
        iterations * 16
    );
    let summary = stdout
        .find(&completion)
        .unwrap_or_else(|| panic!("no completion summary: {stdout}"));
    let weights = stdout.find("Checkpoint written to ").unwrap();
    let telemetry = stdout.find("Telemetry written to ").unwrap();
    assert!(weights < telemetry && telemetry < summary, "{stdout}");
    let progress = json(root, PROGRESS);
    assert_eq!(progress["status"], "completed", "{progress}");
    assert_eq!(progress["phase"], "finished", "{progress}");
    assert_eq!(progress["iteration"], iterations, "{progress}");
}

fn assert_checkpoint(root: &Path, iterations: u64) -> Checkpoint {
    let checkpoint = Checkpoint::load(&root.join(WEIGHTS), OBS_LAYOUT_VERSION).unwrap();
    assert_eq!(checkpoint.schema_version, CHECKPOINT_SCHEMA_VERSION);
    assert_eq!(checkpoint.obs_layout_version, OBS_LAYOUT_VERSION);
    assert_eq!(checkpoint.mode, TrainingMode::Retarget);
    assert_eq!(checkpoint.tier, ModelTier::Small);
    assert_eq!(checkpoint.iteration, iterations);
    assert_eq!(checkpoint.seed, 42);
    checkpoint
}

fn assert_telemetry(root: &Path) {
    let stats = json(root, STATS);
    assert_eq!(stats["algo"], "imitation");
    assert_eq!(stats["label_every"], 2);
    assert_eq!(stats["total_iterations"], 1);
    assert_eq!(stats["total_steps"], 16);
    assert_eq!(stats["holdout_lineage"], "shared_smoke_fixture");
    // P1-06 (subtask d235911e66e1d855): the shared smoke fixture suppresses the gap claim.
    assert!(stats["generalization_gap"].is_null());
    assert!(!stats["corpus_identity"].as_object().unwrap().is_empty());

    let history = stats["metrics_history"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["iteration"], 1);
    assert_eq!(history[0]["timing"]["steps"], 16);
    assert_eq!(history[0]["timing"]["complete"], true);

    let telemetry = &stats["telemetry"];
    assert_eq!(telemetry["revision"], 1);
    assert_ne!(telemetry["run_id"].as_str().unwrap().len(), 0);
    assert_update_ledger(&stats, 1);

    assert_eq!(
        children_with_prefix(root, "weights.ckpt-best-validation").len(),
        0
    );

    let evaluations = json(root, EVALUATIONS);
    let evaluations = evaluations.as_array().unwrap();
    assert_eq!(evaluations.len(), 1);
    let evaluation = &evaluations[0];
    assert_eq!(evaluation["kind"], "validation");
    assert_eq!(evaluation["iteration"], 1);
    assert!(evaluation["evaluation_revision"].as_u64().unwrap() > 0);
    assert_eq!(evaluation["cases"].as_array().unwrap().len(), 1);
    let observation = &evaluation["observation"];
    assert_eq!(observation, &telemetry["validation"]);
    assert_eq!(observation["requested_designs"], 1);
    assert_ne!(observation["weights"].as_str().unwrap().len(), 0);
}

fn assert_update_ledger(stats: &Value, iterations: usize) {
    let updates = stats["telemetry"]["updates"].as_array().unwrap();
    assert_eq!(updates.len(), iterations, "{updates:?}");
    for (rollout, update) in updates.iter().enumerate() {
        assert_eq!(update["rollout"], rollout);
        assert_eq!(update["adam_before"], rollout);
        assert_eq!(update["adam_after"], rollout + 1);
        assert!(update["imitation"].is_object(), "{update}");
    }
}

fn assert_recovery_layout(root: &Path) -> String {
    let pointer = json(root, POINTER);
    let latest = pointer["generation"].as_str().unwrap();
    let previous = pointer["previous"].as_str().unwrap();
    assert_ne!(latest, previous);
    assert_eq!(pointer["iteration"], 1);
    let run = root.join(RUN);
    let current = run.join(latest);
    let fallback = run.join(previous);
    let inventory = json(&current, "inventory.json");
    assert_eq!(inventory["schema"], 1);
    assert_eq!(inventory["phase"], "Complete");
    assert_eq!(inventory["bundle"]["files"], pointer["files"]);
    assert_eq!(inventory["previous"], pointer["previous_bundle"]);
    assert_eq!(
        inventory["identity"]["owner"]["stats"],
        root.join(STATS).to_str().unwrap()
    );
    assert_eq!(
        inventory["identity"]["owner"]["weights"],
        root.join(WEIGHTS).to_str().unwrap()
    );
    let files = pointer["files"].as_object().unwrap();
    assert_eq!(files.len(), 7);
    for (name, stamp) in files {
        assert_eq!(
            fs::metadata(current.join(name)).unwrap().len(),
            stamp["bytes"].as_u64().unwrap()
        );
        assert!(stamp["mul_rotate64"].is_u64(), "{stamp}");
        assert!(fallback.join(name).is_file(), "{name}");
    }
    assert_eq!(json(&current, "resume.json")["phase"], "Complete");
    assert!(fallback.join("inventory.json").is_file());
    assert!(!current.join("staging-owner.json").exists());
    assert_eq!(children_with_prefix(&run, "generation-").len(), 2);

    let validation = children_with_prefix(&run, "validation-v");
    assert_eq!(validation.len(), 1);
    let jobs = children_with_prefix(&validation[0], "job-");
    assert_eq!(jobs.len(), 1);
    assert!(jobs[0].join("identity.mpk").is_file());
    assert!(jobs[0].join("case-000000.mpk").is_file());
    let references = children_with_prefix(&run.join("reference-cases-v1"), "corpus-");
    assert_eq!(references.len(), 1);
    assert!(references[0].join("identity.mpk").is_file());
    latest.to_owned()
}

#[test]
fn cli_and_probe_help_use_the_compiled_entry_points() {
    let temp = isolated_dir();
    let root = temp.path();
    let help = run(trainer(root).arg("--help"), root);
    let (stdout, stderr) = expect_status(&help, 0);
    for flag in [
        "--fixture",
        "--resume",
        "--recover-generation",
        "--no-update-check",
    ] {
        assert!(stdout.contains(flag), "{stdout}");
    }
    assert!(stderr.is_empty(), "{stderr}");

    let help = run(command(PROBE, root).arg("--help"), root);
    let (stdout, stderr) = expect_status(&help, 0);
    assert!(stdout.starts_with("pleochroma-throughput-probe"));
    assert!(stdout.contains("--scenario pipeline|projection"));
    assert!(stdout.contains("--max-seconds"));
    assert!(stderr.is_empty(), "{stderr}");
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn cli_refuses_invalid_arguments_and_conflicting_outputs() {
    let temp = isolated_dir();
    let root = temp.path();
    let bad_batch = run(
        trainer(root).args(["--fixture", "--batch-size", "15"]),
        root,
    );
    let (_, stderr) = expect_status(&bad_batch, 2);
    assert!(
        stderr.contains("--batch-size must be between 16 and 4096"),
        "{stderr}"
    );

    let bad_dataset = run(trainer(root).args(["--fixture", "--design-dir", "."]), root);
    let (_, stderr) = expect_status(&bad_dataset, 2);
    assert!(stderr.contains("--fixture cannot be combined"), "{stderr}");

    let sentinel: &[u8] = b"existing output that belongs to the caller";
    fs::write(root.join(STATS), sentinel).unwrap();
    let overlap = run(
        trainer(root).args(["--fixture", "--save-stats", STATS, "--save-weights", STATS]),
        root,
    );
    let (_, stderr) = expect_status(&overlap, 1);
    assert!(stderr.contains("conflicts with"), "{stderr}");
    assert_eq!(fs::read(root.join(STATS)).unwrap().as_slice(), sentinel);
    assert!(!root.join(PROGRESS).exists());
    assert!(!root.join(POINTER).exists());

    let missing = run(&mut resume(root), root);
    let (_, stderr) = expect_status(&missing, 1);
    assert!(stderr.contains("no recovery checkpoint"), "{stderr}");
}

#[test]
fn cli_warm_start_failure_publishes_failed_progress() {
    let temp = isolated_dir();
    let root = temp.path();
    let invalid_weights: &[u8] = b"{";
    fs::write(root.join("malformed.ckpt.json"), invalid_weights).unwrap();

    let failed = run(
        fixture(root, 1).args(["--warm-start", "malformed.ckpt.json"]),
        root,
    );
    let (stdout, stderr) = expect_status(&failed, 1);
    assert!(stdout.contains("Live progress: "), "{stdout}");
    assert!(!stdout.contains("Warm-started weights"), "{stdout}");
    assert!(!stdout.contains("Training complete:"), "{stdout}");
    assert!(stderr.contains("error: "), "{stderr}");
    assert_eq!(json(root, PROGRESS)["status"], "failed");
    assert_eq!(json(root, PROGRESS)["iteration"], 0);
    assert_eq!(
        fs::read(root.join("malformed.ckpt.json"))
            .unwrap()
            .as_slice(),
        invalid_weights,
    );
    for missing in [STATS, WEIGHTS, EVALUATIONS, POINTER] {
        assert!(!root.join(missing).exists(), "{missing}");
    }
}

#[test]
fn cpu_fixture_publishes_and_resumes_a_complete_run() {
    let temp = isolated_dir();
    let root = temp.path();
    let output = run(&mut fixture(root, 1), root);
    assert_completed(root, &output, 1);
    // P1-06 (subtask d235911e66e1d855): the CLI warns that the fixture shares its holdout design.
    let (_, stderr) = expect_status(&output, 0);
    assert!(
        stderr.contains("The smoke fixture shares its training and evaluation design."),
        "{stderr}"
    );
    assert_checkpoint(root, 1);
    assert_telemetry(root);
    let generation = assert_recovery_layout(&root.canonicalize().unwrap());
    let original = artifacts(root, &OUTPUTS);

    let duplicate = run(&mut fixture(root, 1), root);
    let (_, stderr) = expect_status(&duplicate, 1);
    assert!(
        stderr.contains("already has a recovery checkpoint"),
        "{stderr}"
    );

    let changed = run(resume(root).args(["--weight-decay", "0.01"]), root);
    let (_, stderr) = expect_status(&changed, 1);
    assert!(
        stderr.contains("--weight-decay cannot override a recovered run"),
        "{stderr}"
    );

    let completed = run(&mut resume(root), root);
    let (stdout, _) = expect_status(&completed, 0);
    assert!(stdout.contains("This run is already complete"), "{stdout}");
    assert!(!stdout.contains("Training complete:"), "{stdout}");
    assert_eq!(artifacts(root, &OUTPUTS), original);

    fs::remove_file(root.join(POINTER)).unwrap();
    let missing = run(&mut resume(root), root);
    let (_, stderr) = expect_status(&missing, 1);
    assert!(
        stderr.contains("Select a verified candidate with --recover-generation"),
        "{stderr}"
    );
    assert!(stderr.contains(&generation), "{stderr}");
    assert!(!root.join(POINTER).exists());

    let restored = run(
        resume(root).args(["--recover-generation", &generation]),
        root,
    );
    let (stdout, _) = expect_status(&restored, 0);
    assert!(stdout.contains("This run is already complete"), "{stdout}");
    assert_eq!(artifacts(root, &OUTPUTS), original);
}

#[cfg(unix)]
#[test]
#[ignore = "runs two CPU fixtures with shared smoke validation and sends SIGTERM to one child"]
fn cpu_fixture_resumes_a_signal_stop_with_exact_weights() {
    let clean = isolated_dir();
    let output = run(&mut fixture(clean.path(), 2), clean.path());
    assert_completed(clean.path(), &output, 2);
    let expected = assert_checkpoint(clean.path(), 2);
    assert_update_ledger(&json(clean.path(), STATS), 2);

    let interrupted = isolated_dir();
    let root = interrupted.path();
    let mut child = Process::start(&mut fixture(root, 2), root);
    child.stop_during_rollout(root);
    let stopped = child.finish();
    let (stdout, _) = expect_status(&stopped, 130);
    assert!(
        stdout.contains("Stopped by signal at iteration 1/2; recovery committed."),
        "{stdout}"
    );
    assert!(!stdout.contains("Training complete:"), "{stdout}");
    assert_eq!(json(root, PROGRESS)["status"], "stopped");
    assert!(!root.join(WEIGHTS).exists());

    let manifest = json(root, POINTER);
    let generation = manifest["generation"].as_str().unwrap();
    assert_eq!(
        json(&root.join(RUN).join(generation), "resume.json")["phase"],
        "ValidationPending"
    );
    let output = run(&mut resume(root), root);
    assert_completed(root, &output, 2);
    let (stdout, _) = expect_status(&output, 0);
    assert!(
        stdout.contains("Restored full training state at iteration 1/2"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Completing saved pending validation"),
        "{stdout}"
    );
    assert!(
        assert_checkpoint(root, 2) == expected,
        "resumed checkpoint differs from uninterrupted training"
    );
    let stats = json(root, STATS);
    assert_eq!(stats["total_steps"], 32);
    assert_update_ledger(&stats, 2);

    let clean_evaluations = json(clean.path(), EVALUATIONS);
    let resumed_evaluations = json(root, EVALUATIONS);
    assert_eq!(clean_evaluations.as_array().unwrap().len(), 2);
    assert_eq!(resumed_evaluations.as_array().unwrap().len(), 2);
    for index in 0..2 {
        assert_eq!(resumed_evaluations[index]["iteration"], index + 1);
        assert_eq!(
            resumed_evaluations[index]["observation"]["weights"],
            clean_evaluations[index]["observation"]["weights"]
        );
    }
}
