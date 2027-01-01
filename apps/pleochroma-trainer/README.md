# pleochroma-trainer

For operating measurements, see [throughput diagnostics](THROUGHPUT_DIAGNOSTICS.md).
The [A100 optimization blueprint](A100_OPTIMIZATION_BLUEPRINT.md) records the historical
baseline and paired experiments.

Standalone Slint GUI and headless CLI for training the two `pleochroma-ai` policies. Training is
not wired into the editor, web app, mobile app, or worker services. A trained checkpoint must be
integrated separately. The GUI and CLI share the trainer loop and model format.

For the optional Linux CPU/CUDA/WGPU profiling workflow, see [profile-guided builds](PGO.md).
The CLI's native `--pgo` workload exercises training, validation, checkpointing and recovery.

## Supported training device

The CPU backend works without an accelerator and WGPU is a separate neural backend.
Both use CPU environment physics. A100-80G (`sm_80`) is the supported native CUDA
training target. Checkpoint model files are portable. Recovery and validation also bind
the environment and policy routes.

- **Shape in PPO.** The score carries the configured shape objective. The default PPO reward
  adds zero separate silhouette-drift weight. Rejection costs, step costs, clipping and the
  terminal bonus still influence its return. The deployed horizon has zero successor value.
- **Imitation.** The [objective and replay guide](IMITATION.md) defines supported terms,
  optimizer cadence, zero-prediction baselines and migration behavior.
- **`--lr-floor <X>`** floors the learning-rate decay at a fraction of the peak rate for both
  algorithms (default `0` = decay to zero, the historical behavior; `0.1` keeps the late
  updates of a run alive). It is part of the recovery identity, so a resume cannot change it
  silently.
- **`--weight-decay <X>`** adds L2 decay to the shared Adam optimizer (both algorithms, default
  `0` = off). It is part of the recovery identity, so a resume cannot change it silently.
- **Bounded optical coalescing** for sparse Fast batches, from
  `PLEOCHROMA_AI_OPTICS_COALESCE_US` (default 250 µs, `0` disables the timed wait), and optional
  capacity overrides (`PLEOCHROMA_AI_OPTICS_SCRATCH_MIB`, `PLEOCHROMA_AI_OPTICS_MAX_CANDIDATES`).
  See [CUDA execution](#cuda-environment-execution-and-recovery) for queue ordering and limits.

## Tasks and data

The two tasks have distinct checkpoint identities: **Optimizer** changes tier angles while
scoring in the sampled source material; **Retarget** scores in a target material and applies the
retarget preservation policy. Retarget runs may include same-material episodes, but those are a
robustness mixture and do not certify cross-material capability. Loaders reject a checkpoint
whose mode, tier, or observation layout does not match.

Lower scores are better. The score is in objective points and combines optical quality,
available measured yield, tone goals and additive shape cost. Seven objective presets are
trainable: Balanced, Brilliance, Low Windowing, Low Extinction, Keep Weight, Lighten Dark
Rough, and Intensify Pale Rough. The two tone tasks use catalogue materials with real
absorption. Evaluation artifacts include each case's material, lighting and shape context.

The CLI reads the design library read-only through `DIAGRAM_DB_PATH`, or searches the working
directory and up to three parents for `facet_diagrams.sqlite`. It loads `.asc` and `.psdd`
attachments. `--design-dir PATH` loads the regular files directly inside a directory
(no recursion, no symbolic links; sibling files with the same stem share one ID) instead of the
library; add `--include-library` to use both. Native files keep their authored rough, physical
size, relations, dimensional targets, concave tools, crystal-axis effects, frosting and material
(an embedded custom material is restored; an unknown custom name is refused rather than replaced
by Diamond), and draft files are refused. Unrecognized inclusion/structure choices and crystal-axis
rules are reported as unsupported; an unrecognized active color variant requires a supported color
fallback. These declarations are not treated as missing material. Legacy ASC files receive an
inferred enclosing block.
In either format, an absent physical width receives one deterministic training width per record
from 4, 5.5, 7, 10 or 14 mm. An explicit width is never replaced. A native design with millimetre
targets but no physical width is refused: sampling that missing anchor would alter the intended
target geometry. The sampled width changes only the in-memory training context; source PSDD files,
rough geometry and meet constraints are not rewritten. Evaluation cases report `physical_size_mm`
and `physical_size_augmented`. Invalid, oversized or unrepresentable designs are
reported as skips (an observation capacity is exceeded by a tier with more than 128 index
positions, an angle relation of more than 32 nodes, more than 16 named-meet participants, more than
32 custom rough planes or more than eight concave tools). Each run writes a corpus coverage
sidecar next to `--save-stats` (`<stats-stem>.coverage.json`): ASC/native counts, geometric
families, tier bands, dimensional targets, native materials, authored versus augmented width counts,
material-sampling eligibility, per-split capability counts and analytical-scope notes of effects
the objective does not evaluate. Native format and material authorship are counted separately.
Retarget targets are drawn from every built-in material of the renderer's catalogue with a sampled
crystal frame. Explicit source material choices (including RI-only or color overrides), embedded
custom materials, and authored material-dependent context remain fixed. Empty native material
sections with default context use the same episode-seeded source mixture as ASC: 25% retain the
recorded refractive index and 75% sample a catalogue material and crystal frame. This source mixture
is separate from `--same-material-frac`, which chooses how often the retarget target equals that
episode's source. No mineral composition is inferred from a title or filename.
Records sharing an entry ID or normalized geometry are connected into one
group before train/validation/test assignment, preventing attachments or duplicate cuts from
crossing splits; the grouping key is a conservative geometric family that ignores tier order,
equivalent gears, uniform scale, rotation and reflection. Validation uses a fixed cohort stratified
by format, tier band, concavity and relation programs, always drawn from the validation split.
The split seed is recorded. `DatasetSplit` holds an immutable corpus revision and its
derived membership and family index. Clones share that revision. Corpus or selection changes
produce a new validated revision; entries and memberships cannot be changed in place.
`--fixture` deliberately shares a single design across splits and records shared smoke
lineage. It can exercise the pipeline and cannot promote a best-validation checkpoint.
Legacy histories with holdout exposure or unverified lineage cannot promote one either.

Each completed iteration's exported `diagnostics` records the distinct training entries that
actually supplied a step (`stepped_entries`) and their connected source/geometry families
(`stepped_families`). A rejected action still counts as a step. When an environment fails to
build, a step counts toward the replacement entry. In imitation mode, `fresh_label_entries`
counts entries whose fresh informative label survived insertion into replay. Cache hits do
not add label coverage, and subsequent evictions can change replay membership. PPO keeps
teacher probes as diagnostics, so its `fresh_label_entries` is zero. Counts restart each
round. Older telemetry reads as zero for these fields.

Use a fresh output prefix when switching to a native corpus, or for a native run that froze
unspecified materials or used the default physical size. Recovery refuses a
changed loaded corpus so saved episodes cannot silently resume under different material/size
semantics. `--warm-start` can reuse compatible model weights in a fresh run; normal `--resume`
still restores an unchanged run using its saved corpus path and settings.

## Training behavior

The model predicts seven sensitivity components per tier: windowing, extinction, brilliance loss,
yield loss, lighter-tone loss, deeper-tone loss, and shape distance. Unavailable labels are masked.
It also learns a zero-initialized per-tier action residual, so a useful verified move need not
be represented by a false derivative. The teacher compares its coordinate improvements with
gradient line-search candidates and, if all fail, tries at most eight additional coordinate/paired
attempts on two deterministically ranked tiers. This bounded search is not a global oracle.
A teacher search without a winner leaves the action label empty. A separately measured policy
proposal can then provide either a positive demonstration or a directional rejection. The
[imitation guide](IMITATION.md) documents the objective masks, denominators and recovery.
The observation includes the seven objective coefficients and the source/target material,
lighting, geometry, task and fidelity context. Both crates use the exported observation layout.

With `--algo imitation`, labelled states are appended to a bounded aggregate and optimized by
mini-batches. A positive `--updates-per-round` bounds optimizer work. With `0`, full epochs
traverse one immutable replay population. Source uploads can subdivide a logical mini-batch.
The update overlaps the next rollout, with replay writes waiting if the updater still holds
the read lease. With `--algo ppo`, the policy trains on scalar rollout rewards. `--label-every`
can request diagnostic teacher probes in PPO mode and those labels are outside its loss.

An unchanged episode state reuses its last measured teacher label instead of repeating the
finite-difference probes and oracle search. Reuse requires the exact same design, probe size,
and ordered line-search scales, within the same episode and scoring context. It changes neither
the label sampling schedule nor the targets; the policy action still runs through the full
meet-preservation and scoring path. The cache holds at most one label per slot and starts empty
when the slot gets a new episode. Reused labels add no simulator evaluations to telemetry.
Only fresh, informative labels are added to the imitation aggregate: repeatedly rejecting
actions at the same state do not fill replay with copies of that state. Cached labels
still contribute to teacher-request telemetry, so `labels_this_round` is not a count of new
replay entries. `diagnostics.labels_added` reports those entries separately.

Imitation training restarts an episode after eight consecutive rejected actions by default.
`--max-rejected-steps N` changes this sampling limit; zero disables it. Acceptance resets the
streak. This spends collection on new states rather than an entire episode stuck on one
design. Independently, the default deterministic deployment policy stops after eight
consecutive rejections. Episode progress affects its observations, so a longer deployment can
take a different action on the same retained geometry. The inference API allows zero to
disable the cutoff. PPO collection follows its environment horizon.

Environment slots are capped by rollout size and share one bounded Rayon pool. Ready slots,
teacher probe sides and independent candidates in teacher-label phases can run in parallel.
A policy step and its teacher work can overlap on a labelled slot. For a single policy scale
search or slope oracle, scales are tested serially to the first accepted move, with the same
order under spare or saturated pool capacity. Use `GemstoneRlEnv::step_scaled` and
`oracle_outcome` for direct callers of either environment. The obsolete `*_with` and
`*_adaptive` overloads are 0.13 compatibility bridges, with removal proposed for 0.14.
Flags are ignored and callbacks are never invoked. The staged compatibility overloads
also delegate to the ordered path.

For usable scales `[1.0, 0.5, 0.25]`, first-scale acceptance visits one scale and calls
the scorer once. Three scored refusals visit three scales and call the scorer three times.
A pre-score refusal or unchanged proposal still visits its scale but uses no new scorer call.
`attempted_scales` counts the logical visited prefix and `evaluations` counts actual
scorer calls in that prefix, including scorer failures. `speculative_evaluations` is zero.
An empty or unusable policy scale list falls back to one unit scale. The slope oracle returns
an empty outcome for such a list. Legacy step records can lack attempts and older counts can
have reached the historical reporting ceiling.

The banner and telemetry report configured workers, effective slots, actual pool width and
backend. Host measurements cover rollout forward, packing, updates and weight export.
Asynchronous device work can span their boundaries.

The scorer shares planar mesh construction and measurement and reuses carved meshes for
volume. A proposal that projects exactly onto the current stone reuses its known evaluation
and remains valid geometry; it still passes all gates and is not accepted as an improvement.
Teacher probes use the same coupled projection radius as real actions. A feasible identity
probe supplies a measured zero response rather than a missing derivative side.

Iteration records and stats include `diagnostics`: preservation failures (also included in
the legacy unsafe bucket), exact unchanged proposals, new replay labels, cached label requests,
and stalled episode restarts. Proposal diagnostics describe the accepted candidate or the
first attempted scale when all scales fail. Scale and scorer counters cover the work visited.

Training and diagnostic rollout fidelity are separate CLI settings. Checkpoint selection
always uses the host Fast policy and its certified Full endpoint. Validation uses a fixed cohort.
`--objective-sweep` evaluates each selected design under all seven named objectives. Coverage
reports show missing objectives and spectrum materials rather than implying that a small random
cohort covered every material. `--classical-baseline N` optionally runs the public coordinate
optimizer with a separate nominal per-design candidate budget (a candidate pair can exceed it),
task-appropriate retarget preservation,
and matching baseline material orientation/size, objective, shape, and lighting context. Core
search fixes absorption scale at that baseline and uses its own Fast-search/Full-ranking schedule;
AI episodes recalibrate size at each candidate and use their configured fidelity. The sidecar
records these comparator differences explicitly, and both endpoints are rescored by the same AI
evaluator at report fidelity. This is a comparator, not an identical-search benchmark.

Cases that actually run the teacher reference also record `oracle_final_score`,
`oracle_evaluations`, `oracle_steps`, and `oracle_seconds`. The count includes teacher probes,
search, and accepted-action replay, but excludes reset scoring; elapsed time includes reset. These fields remain null when only a cached mean oracle result is reused.

## Progress, artifacts, and checkpoints

During rollout/update the CLI reports the current phase, completed steps and tasks, fresh/reused
labels, and the oldest active task with its age. It reports at phase changes and every ten seconds
during longer work, and writes the same live snapshot to `<save-stats path>.progress.json` (for
example, `retarget_m_imitation.json.progress.json`). This small diagnostic file is available
before the first iteration completes; it is not a checkpoint and does not save the replay buffer.
TTY output keeps a bounded multi-line dashboard with the latest completed loss and acceptance
figures. Redirected output retains full iteration records and periodic live snapshots without
cursor-control sequences. Initialization and validation also retain their heartbeat messages.
The live phase follows the main thread. An imitation iteration may finish while its queued
update continues in the background. The update ledger attributes attempts and applied
Adam steps to the originating rollout and records the installed model and Adam generation.
A refusal, nonfinite batch or unsupported batch can be attempted without an applied step.
Measured zero loss is displayed as zero. Missing update, absent supervision, nonfinite data
and PPO report distinct availability states. Imported historical points retain their recorded
values and lack measurements their original writer did not collect.

The CLI saves a full recovery snapshot before training starts, at the `--save-every` cadence,
before and after validation, and before final evaluation. `--save-every 0` disables only the
regular cadence. Each snapshot synchronizes the pending neural update, then saves the model,
Adam moments, update counter, shuffle/sampling RNGs, reward normalization, labelled replay,
active episodes, rollout policy copy, corpus identity, configuration and accumulated telemetry.
The learning-rate schedule and original total iteration count continue unchanged.

For `--save-weights /notebooks/retarget_m_layout7.ckpt.json`, the stable recovery target is
`/notebooks/retarget_m_layout7`. A small `retarget_m_layout7.latest.json` manifest points to the
last fully committed generation inside `retarget_m_layout7.run/`; that generation contains the
`resume.json` run state and its model/optimizer/runner payloads. The latest two complete
independent, verified generations are retained before any safe retirement. Keep the
manifest and run directory together on persistent storage. The CLI reserves the canonical
destinations for statistics, checkpoints, journals and related artifacts and refuses
collisions with inputs or another writer.

After a remote restart, only this is needed:

```sh
./pleochroma-trainer-cli --no-update-check --device cuda \
  --resume /notebooks/retarget_m_layout7
```

`--resume /notebooks/retarget_m_layout7.latest.json` and the `.run` directory are accepted too.
The saved absolute database/directory/output paths are reused; `DIAGRAM_DB_PATH` need not be set
again. The corpus must still be available and unchanged. A resume accepts these overrides, and
prints each one it applies: `--device`, `--save-every`, and for imitation runs `--imitation-lr`
and `--max-grad-norm`. Changed training settings outside those overrides require a fresh
run. The saved semantic identity is authoritative. When a changed environment route or
contract would discard retained or slot-cached labels, pass `--relabel` to acknowledge the
discard for this invocation. The migration clears replay labels, slot label caches and oracle
cache, and records the counts in a persistent warning. It preserves compatible learned
weights, optimizer state, RNG, accepted episodes, iteration and learning-rate schedule.
The same route/contract change with no retained or cached labels can proceed without the
flag and still records the migration. For objective-only migrations see [imitation recovery](IMITATION.md#recovery-and-comparison).
Resuming iteration 20 of a 300-iteration run starts at 21 and stops at 300, with the
same validation and saving cadence. A pending validation or test evaluation is retried
before advancing. Resuming a completed run exits successfully
without training again. The dashboard also keeps the original iteration numbering.

Recovery restores the saved state at committed iteration boundaries: work since the last save
is repeated after a crash, and a partially completed rollout/update is not a checkpoint.
Adaptive GPU batch grouping can change floating-point reduction order even on the same device;
bitwise future trajectories are not promised across timing, CPU/CUDA/WGPU, hardware or drivers.
A snapshot is published only after its payload files are
written and flushed; interrupted saves do not replace the previously committed target. If the
latest generation fails verification, a verified independent previous generation can be
restored with a warning. A missing pointer produces verified candidates with their phase
and iteration. Select one with `--resume PREFIX --recover-generation NAME`. A malformed,
inaccessible or nonregular pointer is refused. Unverified staging, orphans, older journals
and unknown children are retained for inspection. Recovery reports when directory metadata
durability is unavailable on Windows.

To start from a copied recovery, reserve a new complete output set:

```sh
./pleochroma-trainer-cli --device cuda --resume /notebooks/copy/retarget_m_layout7 \
  --fork-stats /notebooks/copy/fork-stats.json \
  --fork-weights /notebooks/copy/fork-model.ckpt.json
```

The copied manifest and run directory must accompany each other. The fork validates
the original output identity and the new destinations and retains original provenance.

Ctrl-C (SIGINT) or SIGTERM stops a CLI run cleanly: the current iteration finishes, the state is
saved, and the process exits with code 130 and the `--resume` command to continue. A second
signal exits at once. Best-validation checkpoints are kept per validation identity
(`*-best-validation-v3.<identity hash>.json`), so a resume on another device never overwrites
the best model of the original one. Selection minimizes the complete held-out cohort's
mean certified Full endpoint score (`val_deployed_score`). Each case runs the default
Fast inference policy on the same host model and geometry as the editor, stops after
eight consecutive rejected steps, and keeps the starting
design unless the proposal scores strictly better at Full fidelity. Per-case records include
both Full scores and the deployment step and evaluation counts. A custom diagnostic
rollout fidelity, step size, line search or accelerator produces a separate trajectory. The diagnostic
scores and sampled, noise and oracle references keep their own fields. Older runs have
no deployed score and retain their previous best weights under their original identity.

The GUI approves a selected checkpoint against the active mode, tier, observation layout
and validated payload before enabling Load. Loading a checkpoint begins new optimizer,
statistics and training provenance for those weights. Confirming replaces unsaved weights,
including updates completed while the prompt was open. Pause drains already admitted work
and shows the acknowledged state. A running optimization or validation can finish at its
active boundary. If Save and Close fails to save, it reports the failure and keeps the window open.

Numbered model-only checkpoints remain available for inference and warm starts. The exact
`--save-weights` path receives final weights; when omitted, it defaults to `<save-stats stem>.ckpt.json`
in the statistics directory, with the same stable resume prefix. Statistics go to `--save-stats`, with per-design
validation/test results in `<stats-stem>-evaluations.json`.

Older model-only checkpoints cannot restore optimizer, replay or environment state. Use
`--warm-start PATH` with the desired training flags to begin a new run from those weights; its
iteration counter, optimizer, replay, RNG and reward scale start fresh. Choose new output names.
Model checkpoint schema 7 records the effective probe displacement used in the layout 7
observation. Schema 6 weights also load. For a schema 6 run with a custom probe size,
set `InferenceConfig::probe_scale_deg` explicitly. Otherwise inference uses its rollout
step limit, matching the trainer default. Schema 5 and earlier have incompatible embeddings. Do not alter schema or layout identifiers to force a load.

Replay rows retain each observation's global features and real tier tokens, omitting only zero
padding. `--label-capacity` limits the row count; `--label-memory-mib` limits retained host
payload and headers (default 512 MiB). For example, `--label-memory-mib 4096` allows a 4 GiB
host replay budget; choose it based on available system RAM. Actual row capacity depends on tier
counts. Eviction protects the newest quarter and selects deterministically among older rows, so
some older examples survive alongside recent ones. The eviction counter is saved for resume.

The [memory contract](IMITATION.md#source-tensors-and-replay-memory) defines the separate
64 MiB bounded snapshot rule, the shared full-epoch replay lease, the 32 MiB physical source
slice cap, and which host and device memory remains outside those accounts.

### Diagnosing a long first iteration

`--batch-size` counts environment steps, not neural samples. With 64 slots, 4096 steps and
`--label-every 2`, the first round requests 2048 labels before it queues its first optimizer
update. A fresh label tries up to two meet-preserving projections and optical evaluations per
free tier, followed by the verified-action search (gradient scales and up to eight rescue attempts
if none improves). Coordinate results are reused. Each projection can itself need many geometry
solves. With native CUDA, ray tracing, spectral absorption and batched meet residuals use the GPU;
authored solving and final preservation checks still use the CPU. WGPU retains CPU environment
physics. The 64 slots share the CPU pool shown in the banner; on a five-core allocation only five
pool tasks execute at a time.
`--updates-per-round` bounds neural training work, not label collection. Checkpoints scheduled
by `--save-every` require completed iterations, so increasing the save frequency cannot recover
an unfinished first rollout; the initial recovery snapshot restarts that rollout from its beginning.

For an initial diagnosis, use the same backend and corpus with a small workload and separate
artifact names. This checks progress, not model quality:

```sh
./pleochroma-trainer-cli --no-update-check --device wgpu \
  --algo imitation --mode retarget --tier m --iterations 2 \
  --workers 10 --batch-size 32 --mini-batch 16 --updates-per-round 2 \
  --label-every 2 --objectives mixed --same-material-frac 0.25 \
  --max-tiers 64 --seed 42 --train-fidelity fast \
  --validation-designs 1 --validation-every 2 --validation-fidelity fast \
  --save-every 1 --save-stats retarget_probe.json \
  --save-weights retarget_probe.ckpt.json
```

A growing probe completion count means simulator work is advancing. A persistent `device
forward` phase without a completed task points to the forward/host-readback path, which includes
cold kernel compilation. A long `wait for previous update` phase points to the update thread;
it does not by itself distinguish slow training, compilation, or a blocked backend. Retain the
live sidecar and terminal output if a task stops completing. Compare a separate run with
`--device cpu`, or explicit `--device cuda` when built with CUDA support. Native CUDA also accelerates the teacher's optical evaluations and supported projection residuals; WGPU does not. Once phase timings are available, increase collection and neural
batch sizes separately; the large examples below are workload choices, not throughput guarantees.

### Current training commands (layout 7 / schema 7)

Checkpoints of schema 5 and earlier cannot be warm-started into these larger embeddings.
Omit `--workers` initially: the default is three episode slots per available CPU core, all sharing
one bounded CPU pool (15 slots on five cores, 27 on nine). This is a starting configuration, not a
measured optimum. Native CUDA batches neural forwards, optical rays, spectral absorption and
supported meet residuals. Raising the slot count cannot eliminate the remaining CPU authoring
and preservation checks; inspect the execution counters before increasing workers.

For a corpus that covers authored constraints and custom materials, put solved native designs
in `/notebooks/native-designs` and combine them with the library below. The directory must exist;
files are read directly inside it. If you only have ASC, omit `--design-dir` and `--include-library`:
training works, but cannot learn native constraint/material cases absent from the corpus. Inspect
the generated coverage report rather than treating format support as evidence of actual coverage.

Retarget warm-up, with a checkpoint and statistics after each completed iteration:

```sh
DIAGRAM_DB_PATH=/notebooks/facet_diagrams.sqlite ./pleochroma-trainer-cli \
  --no-update-check --device cuda --algo imitation --mode retarget --tier m \
  --design-dir /notebooks/native-designs --include-library \
  --iterations 300 --batch-size 256 --mini-batch 128 --updates-per-round 16 \
  --label-every 2 --label-capacity 50000 --max-rejected-steps 8 \
  --objectives mixed --same-material-frac 0.25 --max-tiers 128 --seed 42 \
  --train-fidelity fast --full-fidelity-frac 0 \
  --validation-designs 16 --validation-every 20 --validation-fidelity fast \
  --objective-sweep --save-every 1 \
  --save-stats retarget_m_layout7.json --save-weights retarget_m_layout7.ckpt.json
```

Optimizer warm-up uses the same data and cadence, with a separate task/checkpoint:

```sh
DIAGRAM_DB_PATH=/notebooks/facet_diagrams.sqlite ./pleochroma-trainer-cli \
  --no-update-check --device cuda --algo imitation --mode optimizer --tier m \
  --design-dir /notebooks/native-designs --include-library \
  --iterations 300 --batch-size 256 --mini-batch 128 --updates-per-round 16 \
  --label-every 2 --label-capacity 50000 --max-rejected-steps 8 \
  --objectives mixed --max-tiers 128 --seed 42 \
  --train-fidelity fast --full-fidelity-frac 0 \
  --validation-designs 16 --validation-every 20 --validation-fidelity fast \
  --objective-sweep --save-every 1 \
  --save-stats optimizer_m_layout7.json --save-weights optimizer_m_layout7.ckpt.json
```

Fast labels evaluate a single pose. They do not teach the Full tilt objective merely because a
final report uses Full. `--full-fidelity-frac X` explicitly samples Full episodes while retaining
Fast ones; fidelity is an input feature, and each episode's labels and acceptance use that same
fidelity. The default is zero because Full evaluates 724 poses per objective evaluation. Even a
small fraction can dominate physics work and delay a synchronized round. `--train-fidelity full`
always uses Full, regardless of the fraction. Fast/Full mixtures suppress the pooled
train/validation gap because the underlying score averages are not directly comparable.

For deliberate Full fine-tuning after warm-up, use a small workload first. The following example
is for five CPU cores; change `--workers 5` to your actual allocation. This still may be expensive:

```sh
DIAGRAM_DB_PATH=/notebooks/facet_diagrams.sqlite ./pleochroma-trainer-cli \
  --no-update-check --device cuda --algo imitation --mode retarget --tier m \
  --design-dir /notebooks/native-designs --include-library \
  --warm-start retarget_m_layout7.ckpt.json --workers 5 \
  --iterations 100 --batch-size 16 --mini-batch 8 --updates-per-round 4 \
  --label-every 2 --label-capacity 50000 --objectives mixed \
  --same-material-frac 0.25 --max-tiers 128 --seed 42 \
  --train-fidelity full --validation-fidelity full \
  --validation-designs 4 --validation-every 20 \
  --eval-test --eval-fidelity full --save-every 1 \
  --save-stats retarget_m_layout7_full.json --save-weights retarget_m_layout7_full.ckpt.json
```

For optimizer fine-tuning, change `--mode`, the compatible `--warm-start` checkpoint and both output
names to optimizer. This fine-tuning command deliberately starts a new run: replay, optimizer and RNG states start anew.
Full validation and test diagnostics score every policy step at Full fidelity. These cases
also run the default host Fast policy and measure its certified Full endpoint for the deployment
metric. Automatic teacher references are limited to Fast validation. Final `--eval-test` visits the entire held-out
test split and can be lengthy. The four-design fine-tuning cohort above is only a progress check;
use a broader cohort for a quality assessment. Preserve the final test split for model selection's end.

### A100 runbook

The canonical order for a new A100 run, after
a standalone build from the repository root:

```sh
cargo build --release --manifest-path apps/pleochroma-trainer/Cargo.toml \
  --features cuda --bin pleochroma-trainer-cli
```

Use one training process on the device when collecting device-wide telemetry.
1. **Validate the device math.** Run the ignored CUDA parity suites listed under *Native CUDA*
   before a long run. Any numerical failure blocks the run.
2. **Baseline throughput.** Collect one fresh throughput archive with the same corpus, seed and
   workload used for the comparison; keep the archive with the run.
3. **Warm up (Fast).** Imitation, Fast fidelity, `--full-fidelity-frac 0`, mixed objectives: the
   warm-up command above. Inspect actual label, projection and optical batch work in the
   progress sidecar. Fast batches drain compatible queued work and can also use a short
   coalescing wait for arrivals. The upstream geometry arrival rate affects both paths.
4. **Justify quality.** Add `--classical-baseline 64` and compare the learned endpoint against the
   classical coordinate-search result on the fixed validation cohort. This comparison, not the
   training loss, is the primary quality number.
5. **Fine-tune (Full).** Warm-start from step 3, run a small Full-fidelity workload (the command
   above), and evaluate the held-out test split once at the end.
6. **Record.** Keep `<stats>.progress.json`, the evaluation artifacts and the throughput archive
   together; they are the evidence a result should be judged on.

Changing `--weight-decay` changes the recovery identity and requires a fresh run.

The initial recovery checkpoint precedes the first rollout; subsequent checkpoints include
completed rollout/update boundaries. Ten-second diagnostic progress snapshots remain available
between checkpoints. Native files preserve their authored material; ASC episodes use the imported
index in one quarter of cases and real catalog materials in the rest. Mixed objectives include
continuous lighter/deeper tone weights and varied shape targets, not just seven isolated presets.

Source-level reviews of the training mathematics and the teacher, which are not empirical validation:
[Historical mathematical review](../../crates/pleochroma-ai/docs/training-math-review-2026-10-26.md) and
[representation and teacher review](../../crates/pleochroma-ai/docs/representation-review-2026-10-26.md).

## Native CUDA (Linux CLI)

CUDA is an explicit opt-in backend and does not participate in `--device auto`; Auto keeps its
existing WGPU-then-CPU behavior. `--device gpu` and `--device wgpu` select the existing WGPU
backend. Native CUDA explicitly targets CUDA device index 0 and requires the trainer's `cuda` Cargo feature, a matching NVIDIA driver, and
the CUDA toolkit/development environment used by the pinned `cudarc 0.19.10` and
`cubecl-cuda 0.11` dependencies. Ensure `nvcc` is on `PATH`; set `CUDA_PATH` when the toolkit is
installed in a nonstandard location. `cudarc` detects `nvcc --version` and has its own fallback
when `nvcc` is unavailable, so install the toolkit rather than relying on that fallback. The
CubeCL CUDA backend defaults to its bundled LLVM compiler path, which needs a C++ compiler at build
time but not a system LLVM installation. The CUDA toolkit and libdevice must remain available at
runtime: CubeCL searches `CUDA_PATH`, `/usr/local/cuda`, `/opt/cuda`, `/usr/lib/cuda`, and `/usr`
for `nvvm/libdevice/libdevice.10.bc`. Install the toolkit for both build and runtime, including
NVRTC (`libnvrtc`), which compiles the AI crate's native physics kernels. Native kernels target
the selected device's compute capability at runtime. The A100 (`sm_80`) is the supported
training target; other compute capabilities are untested. Math is precise (no fast-math
substitutions). CUDA performs neural updates, batched rollout/validation policy
forwards and PPO critic bootstraps, optical ray tracing and lighting classification, spectral
absorption, plane-pair pruning and feasible-vertex enumeration, tool-face clipping, and batched
meet-projection residuals. Exact authored mast solving and the original final preservation gate
still run on CPU; that gate includes its own arrangement and topology checks. Ordered vertex
deduplication, mesh rings, calipers, manufacturability checks, irregular concave splitting,
small correction solves and reporting also remain on CPU. The reported
device name, CLI banner, telemetry, tier changes, and update/rollout trainers retain the actual CUDA
backend label. Checkpoints remain backend-independent. The existing GUI
switch only selects between CPU and WGPU; CUDA is treated as GPU by the switch, so toggling from
CUDA moves to CPU. A successful device switch also changes environment execution. Crossing the
CUDA boundary retains accepted episode state and saved scores, clears arithmetic-specific replay
and partial PPO samples, and reports that change; a failed switch keeps the old run intact.

From `apps/pleochroma-trainer`, build the standalone CLI with CUDA enabled on a Linux CUDA host:

```sh
cargo build --release --features cuda --bin pleochroma-trainer-cli
```

Use the layout-7 commands above with the newly built executable. For PPO, select `--algo ppo`,
set `--label-every 0` unless teacher diagnostics are needed, and configure PPO epochs/mini-batches.
PPO does not train the teacher's sensitivity loss. An explicit CUDA choice fails on a missing
feature/runtime/device rather than silently selecting WGPU or CPU. Checkpoints are backend-independent.

Training quality should be assessed from fixed validation and final test cohorts, objective and
material coverage, per-case outcomes, component support, and the chosen endpoint fidelity. This
README sets no numeric success threshold; quality depends on the corpus, task mixture, fidelity,
and measured evaluation coverage.

The AI crate's embedded NVRTC kernels use device math built-ins and exact numeric constants,
without including host `math.h` or `float.h`. If the executable fails at startup with `could not open source file "math.h" (no directories in
search list)` even though NVRTC is installed, rebuild it: the training command is unchanged. Do not
add host C-library include paths to work around it.
NVIDIA documents the available built-ins in the
[NVRTC guide](https://docs.nvidia.com/cuda/archive/12.8.1/nvrtc/index.html#builtin-functions).


### CUDA environment execution and recovery

`--device cuda` enables the native environment services automatically; no additional training
flags are needed. They use the same device ordinal and primary CUDA context as the neural
backend. The implementation lives entirely in `pleochroma-ai` and `pleochroma-trainer`; it does
not route training through the application's rendering worker.

A bounded persistent optical worker combines ready Fast candidates. `PLEOCHROMA_AI_OPTICS_COALESCE_US`
sets the wait window after a Fast batch starts (default 250 µs, capped at 10,000 µs). With `0`, the
worker drains ready requests without waiting. With a positive window, it waits for an arrival only
when the queue is empty, using the remaining budget. A live Full request ends collection and runs
after the current batch and before later queue entries. Cancelled requests count toward the inspection
limit, which is the effective Fast capacity. Host scheduling can extend collection past the target.
Optical diagnostics report the configured window and cumulative wall time for collection, timed
receives and receive overruns. Neural mini-batch size and rollout size remain explicit settings.

Fast batch and Full pose-tile limits depend on the device and effective scratch budget.
`PLEOCHROMA_AI_OPTICS_MAX_CANDIDATES` sets the Fast ceiling (default 128, accepted from 16
through 256; other values are refused with a diagnostic).
Ray and memory limits can lower the effective capacity. Tone work uses chunks of at most 128
candidates. `PLEOCHROMA_AI_OPTICS_SCRATCH_MIB` accepts 68 through 8192 MiB (default 512). The
effective budget is capped at one eighth of free VRAM. Service startup requires an effective
budget of at least 68 MiB.
Planar and concave rays use separate compiled entry points, so ordinary faceted stones do not
pay for the CSG intersection stack. CUDA classifies lighting and reduces mode counts on-device;
Full scoring reads back five values per pose, including counts distinguishing a measured
dark result from a missing measurement. Every requested Full sweep pose and the face-up
pose must be measured. Face-up tone paths remain resident through
histogram/principal-path compaction, Gaussian absorption-band evaluation and spectral attenuation.
Only metadata and final spectra return to the host for the existing CIE conversion.

The solid service prunes plane pairs on CUDA, scans the surviving work and enumerates only
surviving-pair triples in bounded tiles. Ordered compaction retains canonical triple order and
provenance. It caches tool-face meshes and plane-only widths, including the quantized width used
by the analytical ray fan. Mesh measurement reuses those vertices instead of enumerating the
same arrangement again. Tool-face polygon clipping runs on CUDA; dynamic concave splitting and
visibility remain a counted CPU stage.

Projection reuses immutable episode networks and evaluates prepared residual batches.
Candidate preparation uses the bounded CPU pool. Only exact evidence can bypass a CPU gate
on a refusal, and every accepted output retains the original CPU certificate for its exact
candidate. See [projection contracts](PROJECTION.md) for proof, deferred work and cache rules.

`<save-stats path>.progress.json` includes an `environment` object. Its `optics` counters report
ray launches, rays, completed requests, queue/active counts and mean/max Fast batch size, alongside
the queried device details and calculated capacity limits. Its `solid` counters report GPU
arrangements, tiles, surviving triples, readback/scratch bytes, width/tool cache hits and CPU
concave fallback reasons. Its `geometry` counters distinguish CUDA residual probes and interval
refusals, CPU authoring probes, CPU projection fallbacks, unsupported-network reasons, original
gate calls/time and certificate-cache hits. The terminal progress view also summarizes the CUDA
work and CPU preservation checks. Service timings are cumulative host wall times and may overlap;
they are **not GPU utilization or CUDA event measurements**. Device/compiler/numeric
failures stop the run; only explicitly unsupported inputs may use the counted CPU reference.

The A100 runs the f64 residual and directed-rounding interval calculations alongside its
optics and neural work. A benchmark on this device includes the separately measured CPU
preservation work and GPU service activity. Record the actual launch widths, phase timings and
elapsed boundaries before attributing a performance difference to worker count or batching.

Recovery command:

```sh
./pleochroma-trainer-cli --device cuda --resume /notebooks/retarget_m_layout7
```

The [active built-in revisions](THROUGHPUT_DIAGNOSTICS.md#active-built-in-revisions)
identify the CUDA arithmetic, the environment contract and the imitation objective.
Validation caches and completed-case journals also bind the policy backend and exact
evaluation identity. New route directories preserve incompatible older journals.
Matching completed validation cases are restored before pending policy inference.
See [incremental validation recovery](THROUGHPUT_DIAGNOSTICS.md#incremental-validation-recovery)
for durable and completed work. Validate the CUDA path on the intended device before
relying on parity or comparing throughput.

From the repository root, run the following sequentially on the A100. The native
fixtures are ignored by default, so `--include-ignored` is intentional. These cover optical
counts, continuous tone tolerances, Full tilt ordering, scratch reuse, cancellation, solid meshes
and widths, canonical triples, projection bounds and the original meet-preservation gate.
The trainer suite covers evaluation, recovery and PPO bootstrap selection.

```sh
cargo test --manifest-path crates/pleochroma-ai/Cargo.toml --features cuda --lib gpu_optics:: -- --include-ignored --test-threads=1
cargo test --manifest-path crates/pleochroma-ai/Cargo.toml --features cuda --lib gpu_solid:: -- --include-ignored --test-threads=1
cargo test --manifest-path crates/pleochroma-ai/Cargo.toml --features cuda --lib gpu_geometry:: -- --include-ignored --test-threads=1
cargo test --manifest-path crates/pleochroma-ai/Cargo.toml --features cuda --lib env:: -- --test-threads=1
cargo test --manifest-path apps/pleochroma-trainer/Cargo.toml --features cuda --bin pleochroma-trainer-cli
cargo test --manifest-path apps/pleochroma-trainer/Cargo.toml --features cuda --bin pleochroma-trainer-cli device_migration_tests:: -- --include-ignored --test-threads=1
```

Also check the CPU configuration and lint both standalone crates before deployment:

```sh
cargo test --manifest-path crates/pleochroma-ai/Cargo.toml --lib
cargo clippy --manifest-path crates/pleochroma-ai/Cargo.toml --all-targets --all-features -- -D warnings
cargo clippy --manifest-path apps/pleochroma-trainer/Cargo.toml --all-targets --all-features -- -D warnings
```

Only after these pass, resume with the newly built CUDA CLI. Check that `environment.optics`,
`environment.solid` and `environment.geometry` counters advance, inspect fallback reasons, and retain the next
progress/statistics files for comparing phase times. A quiet GPU during exact geometry work is
possible; a CUDA label alone does not show how much work reached the accelerator. Do not infer
speedup from kernel-launch counts or reduce worker counts without that measurement.

### Projection, rollout and historical comparisons

For matched CPU and CUDA tests against the same corpus and an independent optical
workload, see [throughput diagnostics](THROUGHPUT_DIAGNOSTICS.md). Projection
certification, cache eligibility and deferred work are specified in [projection contracts](PROJECTION.md).
Earlier CUDA revisions remain useful when reading their own archives. The prior shifted
Fresnel solve improved arithmetic near weak birefringence. Its revision identifies the
old replay and validation results. A filename such as `retarget_m_cuda_v2` is a path.
The runtime's actual execution route and contract determine recovery compatibility.

Each slot holds its own seeded random stream, fixed quota and at most one step in flight.
Results enter replay in canonical slot and step order. Independent stages share up to 128
admissions and a busy stream can borrow spare capacity. Completed teacher probes hold small
values. A round waits for its last unfinished quota. Teacher cadence is per slot and staggered,
with phases advancing on committed steps. Historical scalar pass counts migrate with a
warning because past attempts cannot be reconstructed. See the [archived A100 run](A100_OPTIMIZATION_BLUEPRINT.md#baseline-on-the-native-a100-run)
for historical phase measurements.

### References and validation
Validation selects distinct connected design families before additional material
contexts. Reports distinguish entries, families, and objective cases. Imitation
validation includes zero-mean exploration with the sampled policy's noise scale,
mask, projection, line search, and episode limit. This model-independent reference
and the oracle are cached only with complete paired endpoints and matching
contexts. Per-case output includes sampled/noise endpoints, model accepted steps,
rejection reasons, and action RMS. Reference timings marked cached describe the
original reference computation, not time spent in the current validation pass.
Generalization-gap eligibility counts families rather than repeated objective
cases. It is a stratified diagnostic, not an unbiased population estimate.

Best weights use the `best-validation-v3` filename prefix and include a validation identity
hash. A changed cohort, backend or scoring revision starts a separate best-score comparison.
Evaluation revision 5 can reuse an exact historical revision 4 reference only when
the verified identity and a conservative travel-envelope proof establish equivalent
behavior. Otherwise, new records use the current identity. Earlier evaluation records
remain in history. Compare deterministic held-out improvements
with sampled, zero-mean and oracle improvements when assessing changes to the learner.

For a comparable A100-80G run, keep M, 256 rollout steps, mini-batches of 128 and 16
updates. Increase replay to
`--label-capacity 50000 --label-memory-mib 4096` on a host with sufficient RAM.
This is a 4 GiB host replay budget, not a GPU allocation. Checkpoints can become
larger and take longer to write. Keep automatic workers initially; extra rollout
slots or a larger model do not remove CPU certification costs. Only increase the
minibatch after warmed measurements show update work delaying the next iteration.

The regression tests cover deferred certification, imported slack and numeric plateaus, loss
gradients and masks, compact replay and recovery, family coverage and reference-cache validity.
Run the validation commands above before deployment and collect a new throughput archive with the
same corpus and seed.
