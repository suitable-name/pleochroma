# Remote training throughput diagnostics

These diagnostics measure the production training and projection paths, and a separate optical
workload that does not depend on the trainer feeding it. They do not modify an existing run or its
checkpoints.

## Active built-in revisions

These values are recorded in the probe's initial metadata in every build, including a
CPU-only build. They identify the contracts compiled into the binary. The requested
device is in `args`, and the `backend_ready` event identifies the selected backend,
in `backend`. Its build provenance records the backend label for the pipeline and the
environment arithmetic route for the projection probe. The native execution snapshot and
per-case diagnostics identify CUDA work and CPU fallback. CPU and WGPU use CPU environment arithmetic. WGPU has a separate recovery
and validation route because it uses a different policy backend.

| Metadata field | Built-in value |
| --- | --- |
| `cuda_environment_math` | `cuda-env-v9` |
| `environment_contract_revision` | `2` |
| `imitation_objective_revision` | `6` |

The previous CUDA revision introduced the shifted biaxial Fresnel solve. The active
revision adds damped box-constrained QR with bound release and a separate witness
budget, requires proof-backed projection screens and uses synchronized authoritative
capture for retarget travel. It also uses binding-first solid face ownership, grouped
concave ray boundaries, geometry-scaled ray tolerances and required measured poses.
Accepted geometry continues to require the original CPU preservation certificate.
See [projection contracts](PROJECTION.md) for proof, budget and cache rules and
[imitation contracts](IMITATION.md) for loss, recovery and memory.

The environment contract revision covers policy coordinates, transitions and rewards
independently of CPU or CUDA score arithmetic. Recovery compares the semantic identities
of the run and its episodes. Validation references bind the
physics and policy route, fidelity and case identity, so old results remain historical.
Use `--relabel` to acknowledge discarding retained labels after an environment route
or contract change when resuming.
See [recovery](README.md#progress-artifacts-and-checkpoints) for what is retained.

## Historical bottleneck

In the archived v6 native A100 pipeline, projection and scheduling limited the optical
arrival rate. The [archived A100 run](A100_OPTIMIZATION_BLUEPRINT.md#baseline-on-the-native-a100-run)
records that workload and hardware. Reestablish the baseline on the current binary.
Service counters overlap across workers and nested calls, so compare counter differences
within one process and phase. Use elapsed wall clocks for throughput.

## Build on the remote machine

From the repository root, build **sequentially**. These commands use a single Cargo
build job and the same explicit target directory so the executable paths below are
unambiguous. They require the CUDA toolchain/runtime used for the existing trainer.

```sh
cargo build --release -j 1 \
  --manifest-path apps/pleochroma-trainer/Cargo.toml \
  --target-dir target/throughput-diagnostics \
  --features cuda --bin pleochroma-throughput-probe

cargo build --release -j 1 \
  --manifest-path crates/pleochroma-ai/Cargo.toml \
  --target-dir target/throughput-diagnostics \
  --features cuda --example optical_throughput
```

The standard-library Python collector runs already-built binaries. It uses
`nvidia-smi` for device-wide observations on GPU cases by default. Use
`--skip-nvidia-smi` to explicitly request a host-only collection.

## Native corpus and deployment validation

Run the probe directly to measure the trainer's directory loader and optional held-out
deployment pass. This example combines the library with supported files directly inside
`/notebooks/native-designs`. Omit `--database` to measure the directory alone. The collector
below uses a library, while the probe also supports the standalone directory lane.

```sh
target/throughput-diagnostics/release/pleochroma-throughput-probe \
  --database /notebooks/facet_diagrams.sqlite --design-dir /notebooks/native-designs \
  --output /notebooks/throughput-mixed-r1 --device cuda --workers 10 \
  --warmup 1 --iterations 3 --batch-size 256 --mini-batch 128 \
  --updates-per-round 16 --validation-designs 16
```

`metadata.json` records both input paths, requested device and effective training configuration.
The `dataset_complete` event records the combined record fingerprint, geometric coverage,
and train, validation and test indices. `summary.json` reports measured training steps per
second through the final update drain. The optional `deployment_validation` then records
its own `wall_secs`, selected validation indices, and complete deterministic report, including
`report.mean_deployed_score` from certified Full endpoint evaluation. Inspect
`report.failed` and each case's failure or adoption result alongside the cohort mean.
Use a new output directory for each workload. Omitting `--validation-designs` retains
the training-only timing. For a full-epoch workload, use `--updates-per-round 0`.

## CPU lane

Build `pleochroma-throughput-probe` with the command above and omit `--features cuda`
for a build without native CUDA. Pass `--device cpu` explicitly. The direct probe gives
a pipeline and a projection lane that do not require an accelerator.

```sh
target/throughput-diagnostics/release/pleochroma-throughput-probe \
  --design-dir /notebooks/native-designs --device cpu --scenario pipeline \
  --output /notebooks/probe-cpu-pipeline-r1 --warmup 1 --iterations 2

target/throughput-diagnostics/release/pleochroma-throughput-probe \
  --design-dir /notebooks/native-designs --device cpu --scenario projection \
  --output /notebooks/probe-cpu-projection-r1 --repeats 2 --max-step-deg 0.5
```

With `--entries I,J,...`, use distinct indices into the loaded corpus after skipped
records are removed. Get the membership from `dataset_complete.corpus`. The pipeline
takes only indices in `train_indices` and creates a new immutable training selection.
It preserves the validation/test splits and reports the selection in `pipeline_corpus`.
An index from validation or test is rejected. Projection accepts any loaded corpus index
and defaults to the first three training entries. Using holdout geometry for projection
diagnostics does not make it training input. The deliberately shared CLI smoke fixture is
an exception for plumbing verification and carries shared lineage.

## First collection on the A100

Use a fresh output directory and archive name. Isolate the device from other workloads when
collecting device-wide GPU evidence.

```sh
python3 apps/pleochroma-trainer/scripts/collect_throughput.py \
  --probe target/throughput-diagnostics/release/pleochroma-throughput-probe \
  --optics target/throughput-diagnostics/release/examples/optical_throughput \
  --database /notebooks/facet_diagrams.sqlite \
  --output /notebooks/throughput-a100-r1
```

The bundle retains reports and logs, including partial runs. It includes local paths,
corpus titles and filenames. The collector does not copy the database, model weights or
checkpoints. The cases run one at a time:

1. **CUDA pipeline:** fresh model M, imitation, retarget, seed 42. Each iteration has 256
   rollout steps, mini-batches of 128, up to 16 updates and labels every second step.
   Defaults are one warmup, two measured iterations and an explicit synchronization
   each iteration. The learning-rate schedule uses the 300-iteration horizon. Validation
   and checkpoint writes are omitted.
2. **Paired projection:** entries 69, 215 and 283 with matched explicit CPU and CUDA
   actions, two repeats and a 0.5-degree step limit under the Retarget preservation
   policy. These indices came from historical slow cases. Use `--entries` to change them,
   and verify resolved identities after any corpus change.
3. **CUDA optics capacity:** 4,096 independent requests per timing case at in-flight
   counts 1, 8, 32 and 128, with first-use timing, two warmed repeats and a
   mixed-fixture identity audit. The ticket count remains bounded by the selected
   in-flight limit.

The hard limit is `--timeout-seconds`, 31..86430 seconds per process from launch to
exit, including startup and finalization. It defaults to 1800. `--workload-seconds`
is the cooperative budget, 1..86400 seconds, and defaults to the hard limit minus 30.
The hard limit must allow at least 30 seconds beyond one cooperative interval.
The probe checks between operations. The optical plan uses 14 fresh cooperative intervals
(a cold first wave and two warmed runs at each of four depths, plus two identity cases).
One hard limit covers the entire optical process, so it can expire before a later interval
gets its full budget. A child already inside a native operation may exceed its soft limit.

The collector retains stdout/stderr, diagnostic events and `hardware.jsonl`. On POSIX
with `waitid` it stops its own process group. Elsewhere it stops and reaps the direct child.
Ctrl+C packages retained partial output. A deadline report identifies which limit fired.

## Comparisons after the first collection

A100-80G (`sm_80`) is the supported native CUDA training target. Record the CPU, driver,
device and workload before comparing warmed runs. Keep worker counts fixed for an arithmetic
comparison. A worker-count comparison can repeat the same fresh collection with
`--workers 9` and `--workers 27`.

`--include-cpu` adds a full CPU pipeline run using the same configuration. It can
be slow. The default targeted projection case already includes the CPU reference,
so a complete CPU pipeline is not required for the initial report.

For a longer warmed sample, use `--iterations 5 --warmup 1`. Warmup actually runs
training and changes the model; it is excluded from steady-state timing rather
than rolled back. Each fresh case starts from the configured seed. CUDA and CPU
training need not produce bitwise identical optimization trajectories.

## Interpreting the output

Collector schema 2 records planned argv and budgets in `host.json`. `result.json` in
each case and `collection.json` distinguish child exit, finalized output and telemetry.
`process_elapsed_seconds` ends at exit or the stop decision. `elapsed_seconds` also
includes cleanup, observation shutdown and output inspection.

- `process_status` records `exited_zero`, `exited_nonzero`, `timeout`, `interrupted`,
  `launch_failed` or `wait_failed`. `output_status` records `complete`, `failed`,
  `incomplete` or `soft_timeout`. Case status combines these as `completed`, `failed`,
  `timeout`, `soft_timeout`, `interrupted` or `incomplete_output`.
- Probe schema 3 summary failures use structured `failure_reason`, including
  `soft_timeout` and `heartbeat_logging_failed` when observed. A hard timeout belongs
  to the collector. A zero exit still needs a complete summary and the final
  `run_complete` stdout JSON record, with `status: complete`, `total_wall_secs` and
  `summary_io`. The summary's `pre_summary_wall_secs` ends before summary publication
  and includes the terminal journal sync. The stdout total includes summary flush and
  sync. `summary_io` reports formatting, queue wait, write, flush and sync for that one
  record. `journal_io` separately covers synchronized event and heartbeat records.
- Optics completion requires a schema 1 `run` header and a final `complete`/`passed`
  JSONL record. A `deadline` event identifies the cooperative optic timeout. Its
  scalar-versus-batched audit compares two CUDA paths. CPU/CUDA agreement requires the
  separate reference comparisons.
- Process observations require two fully populated Linux `/proc` samples and a usable CPU
  rate. CPU 100% is one logical CPU. GPU cases require at least one usable `nvidia-smi`
  observation with all queried fields. GPU metrics are device-wide and brief kernels can
  finish between samples. Per-source states include `complete`, `failed`, `partial`,
  `unsupported`, `disabled` and `not_applicable`. Inspect attempts, usable/full samples
  and telemetry errors. CPU-only cases require process observations. Host-only GPU-case
  collections omit device evidence by explicit request.
- Collector exit 0 requires all cases to exit successfully, finalize and provide
  requested evidence. Exit 1 indicates missing requested evidence or a failed case.
  Exit 2 identifies invalid invocation or bundle creation failure.
  `requested_evidence_complete` and `full_device_evidence_complete` distinguish a fully
  observed device collection from a host-only one.
- `total_tasks: 0` means the staged total is unknown. Human output shows
  `completed/unknown`. Compare wall spans and per-phase deltas before interpreting
  overlapping service counters. A targeted projection inherits the imported design.
  The live pipeline complements it by measuring evolved episodes.
- The optical capacity fixture does not measure full training, model convergence,
  every material, or full-fidelity validation. Successful execution cannot establish
  production readiness by itself.

## Acceptance checks

Run the applicable numerical, recovery and scheduler tests before timing. Use the same
corpus, seed and workloads for each measured comparison on the chosen hardware. Inspect:

- No accepted candidate violates original meet constraints or requested bounds.
  Unsupported networks retain explicit CPU fallback; supported projection misses
  do not enter CPU rescue. Miss reasons stay visible.
- Zero CUDA failures and no unexplained CPU optical fallbacks. Gate call counts
  and service time should fall on the troublesome designs without using an unsafe
  residual-only threshold to reject potentially valid moves.
- At least two **completed measured iterations** after warmup. A timed-out case
  cannot serve as a steady-state baseline. Keep its partial events and report the timeout rather
  than treating missing summaries as zero elapsed work.
- Lower wall time to completed rollout/update boundaries with the same settings.
  Compare per-phase counter differences; nested or concurrent service seconds must
  not be converted into percentages of elapsed time.
- Useful optical batching when multiple candidates are ready, fewer scheduling
  stalls, and bounded host/device memory. High GPU memory allocation or utilization
  alone is not success; do not enlarge batches solely to occupy 80 GB.
- Recovery resumes a valid committed boundary. Environment changes invalidate derived
  labels under the relabel policy. Failed rollouts preserve the last committed generation.

See the README for the full CPU/CUDA tests and strict Clippy commands. Additional
focused coverage for these changes is:

```sh
cargo test -j 1 --manifest-path crates/pleochroma-ai/Cargo.toml --lib training::
cargo test -j 1 --manifest-path apps/pleochroma-trainer/Cargo.toml --bin pleochroma-trainer-cli pool::
cargo test -j 1 --manifest-path apps/pleochroma-trainer/Cargo.toml --bin pleochroma-trainer-cli recovery::
cargo test -j 1 --manifest-path apps/pleochroma-trainer/Cargo.toml --bin pleochroma-trainer-cli rollout_stream::
```

## Tests for the diagnostic tools

The collector tests do not launch training or require CUDA:

```sh
python3 -m unittest discover -s apps/pleochroma-trainer/scripts -p 'test_collect_throughput.py' -v
```

The following filters exercise the diagnostic contracts, gate-counter attribution,
bounded-direction reproducer, CLI/output safety and optical accounting. They do not
start the benchmark binaries' main functions. Run the commands sequentially and
separately from timing collection:

```sh
cargo test -j 1 --manifest-path crates/pleochroma-ai/Cargo.toml \
  --target-dir target/throughput-diagnostics --features cuda --lib \
  env::projection_benchmark::tests -- --test-threads=1

cargo test -j 1 --manifest-path crates/pleochroma-ai/Cargo.toml \
  --target-dir target/throughput-diagnostics --features cuda --lib \
  gpu_geometry::projection_diagnostics::tests -- --test-threads=1

cargo test -j 1 --manifest-path crates/pleochroma-ai/Cargo.toml \
  --target-dir target/throughput-diagnostics --features cuda --lib \
  diagnostic_active_bound -- --test-threads=1

cargo test -j 1 --manifest-path crates/pleochroma-ai/Cargo.toml \
  --target-dir target/throughput-diagnostics --features cuda \
  --example optical_throughput -- --test-threads=1

cargo test -j 1 --manifest-path apps/pleochroma-trainer/Cargo.toml \
  --target-dir target/throughput-diagnostics --features cuda \
  --bin pleochroma-throughput-probe throughput_ -- --test-threads=1
```

The `diagnostic_active_bound` fixture shows why scaling an unconstrained direction can
collapse. The bounded-QR tests exercise re-solving the free subspace and sequential
activation beyond six coordinates. These focused tests complement the numerical CUDA
parity suite in the trainer README.

## Cold shapes and update attribution

Backend/model construction is reported separately as `initialization_wall_secs`.
First-use compilation can span submission and readback phases. Rollout diagnostics cover
validation, view construction, packing/upload, forward submission, bundled readback and
unpacking. Imitation uses direct source slices, with separate packing, forward/loss,
readback and backward/optimizer timings. Opt-in memory instrumentation can synchronize
phase boundaries, so collect it separately from ordinary throughput timing.

Rollout and imitation bucket tiers and rows within checked shape limits. Imitation slices
oversized logical mini-batches instead of reducing the optimizer batch. Padding gets zero
tier and target masks. See [source bytes and replay ownership](IMITATION.md#source-tensors-and-replay-memory)
for the budget, logical denominators and measured scopes.

Probe schema 3 distinguishes update attribution. With
`--sync-every-iteration`, the row's update metrics and zero-based update identifier
refer to the update completed by that sync. `production_reported_update` preserves
the original lagged production report. Without explicit sync, the row keeps that
production lag and says `update_attribution: production_install_lag`. Use the
recorded applied Adam counts for update rates. Attempted batches can include
refusals, nonfinite batches or batches without support.
`sync_complete.installed_update`, `warmup_drained_update`, `final_drained_update`
and `final_stats` retain the completed update after a drain, including the last
update when no following rollout exists to report it. Sync wait time remains a
separate wall duration and must not be added to the update thread duration as
independent work.

Build metadata (`build_provenance`) records a build-script Git revision and
dirty-state snapshot, with `unknown` when Git/explicit build provenance is
unavailable. It also records the DEP-01 numerical-stack fields: `lockfile_fnv1a64`
(FNV-1a 64 of the build's `Cargo.lock`), `locked_numerical_versions` (locked
versions of the shared numerical packages), `rustc`, `target`, `features` (`gui`,
`cuda`) and `resolved_backend` (the backend selected by the run or probe); each
optional field is null when the build script could not obtain it. Release builders
can supply `PLEOCHROMA_BUILD_REVISION` (full SHA) and `PLEOCHROMA_BUILD_DIRTY`
(`true`, `false` or `unknown`). Trainer/dependency source inputs and Git's resolved
HEAD, current ref, index and existing packed refs are watched; the full `.git`
directory is not. Dirty state is a repository-wide snapshot at that build, rather
than a cryptographic source fingerprint or proof about later checkout changes.
`runtime_source_checkout` separately reports the original source checkout when
available; it does not prove the contents of an already built binary. Metadata
contains no Git paths, remotes, status entries or user identity. Compatibility is
claimed through the weight schema gates, the `burn_recovery` version gates with
the parameter-id round trip, and pinned geometry reference results on the aligned
numerical stack (Burn 0.22.1, CubeCL 0.11.4, WGPU/Naga 30.0.2); cross-stack
numerical identity against the old 0.22.0/0.11.0/30.0.1 stack is not independently
re-verified in-tree. These timing and packing diagnostics provide no CPU/CUDA
numerical-parity guarantee; retain the numerical and independent-validation
comparisons when assessing parity.

## Geometry and rollout admission

See [projection contracts](PROJECTION.md) for the active proof, certification, bounded
deferred work and cache eligibility. In the archived A100 run, optical batches were often
small while line-trial and original-gate work accumulated. The independent optical workload
exercises queue depths without depending on trainer arrivals. Use each workload's own elapsed
boundary.

When resuming a `ValidationPending` checkpoint, that generation remains pending until
validation finishes. With 16 designs and the seven-objective sweep, progress counts 112 cases.
A matching completed journal case is reused before entering the work pool. New validation
journals can also restore completed passes, episode steps and teacher-search work. An older
incomplete case with no intermediate record starts creating those records on its next run.
The active route, exact case identity and journal version determine which records can be reused.

### Incremental validation recovery

Training generations still contain the model, optimizer, replay and rollout state.
Validation progress is written separately, so saving a teacher probe never rewrites
the replay buffer or publishes a different training generation.

| Journal record | When it is published | Recovery state |
| --- | --- | --- |
| Baseline | Once the case has a valid environment, before its passes | Exact episode snapshot and measured baseline |
| Pass reset (step zero) | At the start of each new pass | Initial episode, pilot and RNG |
| Model, deployment, sampled or noise step | At the next successful step boundary after two seconds have elapsed since the previous publication | Accepted design, evaluation values, pilot and RNG, counts and accumulated timing |
| Oracle step | At every successful oracle step boundary | Exact episode and accounting for the next teacher search |
| Terminal pass step | At every successful terminal boundary, regardless of the interval | Final episode and complete pass result in one record |
| Teacher search for one oracle step | At its first snapshot, then at snapshot boundaries after two seconds have elapsed since the previous teacher publication for that step | Cumulative tier probes and gradient/rescue candidates, including refusals |
| Completed validation case | After the case produces its result | Original ordered result, including its requested passes or classified design failure |

The two-second interval is a batching threshold checked at safe boundaries. A long
step, probe, candidate or publication can take longer. The last teacher snapshot
can also be batched. The required oracle step record carries that step's result and
accounting once the action has been applied. There is no two-second bound on lost
work. Recovery resumes from the latest validated records, replaying any work left
outside them.

The progress sidecar's `validation_cases` lists each case's `phase`, one-based
`case` index and dataset `entry`. Its `result_completed` and `result_durable`
fields track the entire case. Each `passes` entry shows a `completed` and a
`durable` position, with a step count and a `terminal` flag. For the latest
observed journaled teacher search, `teacher` reports its one-based oracle step,
`completed_units` and `durable_units`. A null durable position means a successful
publication or validated restore has yet to confirm one. A reused complete case
already has a result record and needs no pass-by-pass restore. The console shows
positions for the case it is displaying. The sidecar is periodic diagnostic data,
and recovery reads the journal directly.

Partial records are versioned and bound to the exact evaluation identity. Before
replacement, the writer flushes the temporary file. Publication uses atomic
replacement and synchronizes the directory on Unix. A reported write error leaves
the displayed durable position unchanged. If an error occurs after replacement,
reopening the journal can find a newer valid record than the displayed position.
Recovery ignores unfinished temporary files and reports corrupt or incompatible
records.

The `reference-cases-v1` directory beside the iteration journals stores independent
case identities. A changed model can reuse a completed noise/oracle reference when
the design, material/context, seed, scoring fidelity, search settings and environment
revision still match. One failed case does not discard other cases' durable
references. The existing complete-cohort cache remains compatible. Per-case
`oracle_reference_cached` and `noise_reference_cached` distinguish partial cache
reuse; report-wide cached flags mean every successful case reused that reference.

Validation restoration explicitly uses validation fidelity, including when training
uses another fidelity. Geometry and meet-preservation acceptance checks remain
unchanged. Snapshots contain portable logical state; CUDA handles, pending kernels
and driver allocations are rebuilt, never deserialized. An interrupted probe or
candidate absent from the latest teacher record is retried. Parallel completions
can be combined in one cumulative snapshot, and search decisions reduce in
canonical order. Scoped cancellation is observed at safe boundaries. It stops
further publication when observed before a write, and any in-flight atomic write
can finish. A graceful CLI signal still waits for the current committed iteration
boundary. An immediate exit resumes from the records present when the run reopens.
The policy worker is only initialized if a pending model or sampled pass still
needs inference; reference-only continuation avoids that cold policy setup.
Step timing retains elapsed time at completed step boundaries. Work time inside
an interrupted step is not reconstructed from saved teacher units, so timings
across interrupted runs are diagnostic. Recovery restores saved scores, RNG state,
counts and search results. The policy runs on the selected backend, where numeric
outputs can vary with the batch shape.

This does not introduce background validation: a `ValidationPending` generation
still completes its pending validation before training advances. Persistence avoids
repeating completed work; it does not remove calculations that have not finished.
Keep the complete recovery directory, including validation and reference journals,
when moving a run to another machine. The `--device cuda --resume <prefix>` command
and existing training checkpoint format are unchanged.

Verify interruption/reopening at pass, step and teacher boundaries,
stochastic RNG continuation, changed identity/fidelity refusal, per-case reference
reuse across changed model weights, and legacy completed-case compatibility before
relying on unattended recovery. Compare scores, selected actions and evaluation
counts, not wall-clock durations. Cross-backend floating-point equivalence is not
promised.

Shared staged-work admission lets a busy stream borrow unused capacity,
while reserving admission for other registered idle streams. Total pending work remains
bounded by 128. Per-slot sample quotas, real-sample selection and checkpoint
boundaries are unchanged. A round still waits for its slowest unfinished quota;
allowing faster designs to steal those samples would bias the training data.
`rollout_scheduling` reports the inference stages and the final tail, including a
histogram by coordinator-observed slots with steps remaining. Those observations
include event-delivery delays and final respawn drain; they are not CPU utilization.

Run the ignored CUDA safety regressions before timing:

```sh
cargo test -j 1 --manifest-path crates/pleochroma-ai/Cargo.toml \
  --target-dir target/throughput-diagnostics --features cuda --lib \
  gpu_geometry::prefilter_tests -- --ignored --test-threads=1

cargo test -j 1 --manifest-path crates/pleochroma-ai/Cargo.toml \
  --target-dir target/throughput-diagnostics --features cuda --lib \
  gpu_geometry::projection_tests -- --ignored --test-threads=1
```

Then run the training, recovery, scheduler and diagnostic tests listed above and rebuild both
throughput executables. A comparison uses the same database, seed, sample counts and training
parameters as the previous collection. Check that accepted moves still pass independent preservation
validation, CUDA failures remain zero, and completed measured iterations improve. Do not increase
minibatches or worker counts in that comparison: it would obscure the effect of the change.
